//! Keeps films and desktop together: which films run, when they rest, and what is done when a
//! decoder fails.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use calloop::channel::Sender;
use deskreel_core::fit::{Size, size_needed};
use deskreel_core::message::{FilmReport, FromPlayer, Report, ToPlayer, to_line};
use deskreel_core::pause::{Rest, Step};

use crate::desk::layer::News;
use crate::desk::{Desk, Look, Wanted};
use crate::film::{Film, Frame, Needs, Order, Playing, Route, Said, Way, missing_decoder, ways};
use crate::usage;
use crate::wayland::Card;

/// A decoder that has not given a picture by then never will.
const FIRST_PICTURE: Duration = Duration::from_secs(5);

pub struct Player {
    desk: Desk,
    card: Card,
    software: bool,
    paused: bool,
    shows: Vec<Show>,
    /// Files that cannot be shown. The user has been told, and the others go on.
    broken: Vec<PathBuf>,
    said: Sender<Said>,
    began: Instant,
    told_up: bool,
    /// Why the player should end, if it should.
    pub over: Option<Over>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// Nobody needs the player any more.
    Done,
    /// The user has been told what is wrong, and starting again would not help.
    Hopeless,
}

/// A film and its decoder.
struct Show {
    file: PathBuf,
    film: Film,
    look: Look,
    ways: Vec<Way>,
    way: usize,
    run: u64,
    playing: Option<Playing>,
    /// The size its converted pictures have.
    size: Size,
    rest: Rest,
    step: Step,
    /// The newest picture, for a monitor that needs one while the film stands still.
    last: Option<Frame>,
    waiting_since: Option<Instant>,
    counts: Counts,
}

#[derive(Default)]
struct Counts {
    came: u64,
    last: Option<(Instant, Duration)>,
    longest: Duration,
    /// Pictures that the film's time says should have come.
    due: u64,
}

impl Counts {
    /// Count what should have come since the picture before, by the film's own time.
    fn count(&mut self, at: Duration, pace: Duration) {
        let now = Instant::now();
        self.came += 1;
        self.due += match self.last {
            Some((then, before)) => {
                self.longest = self.longest.max(now - then);
                (at.saturating_sub(before).as_secs_f64() / pace.as_secs_f64()).round().max(1.0) as u64
            }
            None => 1,
        };
        self.last = Some((now, at));
    }

    /// A rest is not a gap.
    fn rest(&mut self) {
        self.last = None;
    }
}

impl Player {
    pub fn new(desk: Desk, card: Card, software: bool, said: Sender<Said>) -> Self {
        Player {
            desk,
            card,
            software,
            paused: false,
            shows: Vec::new(),
            broken: Vec::new(),
            said,
            began: Instant::now(),
            told_up: false,
            over: None,
        }
    }

    pub fn desk(&mut self) -> &mut Desk {
        &mut self.desk
    }

    pub fn hear(&mut self, word: ToPlayer) {
        match word {
            ToPlayer::Pause(paused) => self.paused = paused,
            ToPlayer::Hidden { monitor, hidden } => {
                if let Desk::Plasma(desk) = &mut self.desk {
                    desk.set_hidden(&monitor, hidden);
                }
            }
            ToPlayer::Report => {
                let report = self.report();
                say(&FromPlayer::Report(report));
            }
        }
    }

    pub fn hear_film(&mut self, word: Said) {
        match word {
            Said::Frame { run, frame } => {
                let Some(n) = self.shows.iter().position(|s| s.run == run && s.playing.is_some()) else { return };
                let show = &mut self.shows[n];
                show.waiting_since = None;
                show.counts.count(frame.at, show.look.pace);
                if let Err(e) = self.desk.show(n, run, &frame, &show.look) {
                    self.next_way(n, &format!("{e:#}"));
                    return;
                }
                self.shows[n].last = Some(frame);
            }
            Said::Failed { run, words } => {
                if let Some(n) = self.shows.iter().position(|s| s.run == run && s.playing.is_some()) {
                    self.next_way(n, &words);
                }
            }
        }
    }

    /// Bring everything in line with how things are now. Called after every event; returns how
    /// long nothing has to be done if no other event comes.
    pub fn settle(&mut self) -> Option<Duration> {
        if let Desk::Layer(desk) = &mut self.desk {
            desk.arrange();
        }
        for wanted in &self.desk.wanted() {
            self.open(wanted);
        }
        self.hear_desk();
        let wanted = self.desk.wanted();
        let now = self.began.elapsed();
        let mut wait: Option<Duration> = None;
        for n in 0..self.shows.len() {
            let Some(wanted) = wanted.iter().find(|w| w.file == self.shows[n].file) else {
                // its last monitor is gone
                self.rest(n, false);
                continue;
            };
            let next = self.settle_film(n, wanted, now);
            wait = [wait, next].into_iter().flatten().min();
        }
        if !self.told_up && self.desk.is_up() {
            self.told_up = true;
            say(&FromPlayer::Shown);
        }
        wait
    }

    fn settle_film(&mut self, n: usize, wanted: &Wanted, now: Duration) -> Option<Duration> {
        let pace = self.shows[n].look.pace;
        let seen = self.desk.seen(n, pace);
        let has_picture = self.desk.has_picture(n);
        let show = &mut self.shows[n];
        // a film that is paused from the start still has to show its first picture
        let moving = seen && (!self.paused || show.last.is_none() || !has_picture);
        let (mut step, mut wait) = show.rest.step(moving, now);
        if step == Step::LetGo && (show.last.is_none() || !self.desk.can_let_go()) {
            step = Step::Hold;
        }
        let size = needed(&show.film, wanted);
        let route = show.ways[show.way].route;
        if show.playing.is_some() && route != Route::Direct && size.width > show.size.width && self.desk.can_let_go() {
            // a larger monitor has come
            self.rest(n, true);
        }
        match step {
            Step::Play => {
                if self.shows[n].playing.is_none() {
                    self.start(n, size);
                } else if self.shows[n].step != Step::Play
                    && let Some(playing) = &self.shows[n].playing
                {
                    playing.hold(false);
                }
                let show = &mut self.shows[n];
                if let Some(since) = show.waiting_since {
                    let left = FIRST_PICTURE.saturating_sub(since.elapsed());
                    if left.is_zero() {
                        self.next_way(n, "no picture came");
                        wait = Some(Duration::ZERO);
                    } else {
                        wait = Some(left);
                    }
                }
            }
            Step::Hold => {
                if self.shows[n].step == Step::Play
                    && let Some(playing) = &self.shows[n].playing
                {
                    playing.hold(true);
                    self.desk.paused(n);
                    self.shows[n].counts.rest();
                }
            }
            Step::LetGo => self.rest(n, true),
        }
        self.shows[n].step = step;
        wait
    }

    /// End a film's decoder. `stays` says whether its last picture is still shown.
    fn rest(&mut self, n: usize, stays: bool) {
        let show = &mut self.shows[n];
        if let Some(playing) = show.playing.take() {
            playing.stop(&mut show.film);
            show.counts.rest();
            show.waiting_since = None;
            self.desk.run_ended(n, show.run);
            tracing::debug!("{}: the decoder is let go of", show.file.display());
        }
        if !stays {
            self.shows[n].last = None;
        }
    }

    fn open(&mut self, wanted: &Wanted) {
        if let Some(n) = self.shows.iter().position(|s| s.file == wanted.file) {
            self.desk.name_film(&wanted.file, n);
            return;
        }
        match self.show_for(&wanted.file) {
            Ok(show) => {
                self.shows.push(show);
                self.desk.name_film(&wanted.file, self.shows.len() - 1);
            }
            Err(e) => self.hopeless(&wanted.file, &format!("{e:#}")),
        }
    }

    fn show_for(&self, file: &Path) -> Result<Show> {
        let film = Film::open(file)?;
        let look = film.look();
        let needs = Needs {
            card: self.card.node.as_deref(),
            direct: self.desk.takes_direct(look.colours) && !self.layouts(Route::Direct).is_empty(),
            converted: !self.layouts(Route::Card).is_empty(),
            software: self.software,
        };
        let ways = ways(&film.caps, needs);
        if ways.is_empty() {
            return Err(anyhow!(missing_decoder(&film.caps)));
        }
        tracing::info!("{}: {}×{}, ways: {ways:?}", file.display(), film.size.width, film.size.height);
        Ok(Show {
            file: file.to_owned(),
            look,
            ways,
            way: 0,
            run: 0,
            playing: None,
            size: film.size,
            rest: Rest::default(),
            step: Step::Play,
            last: None,
            waiting_since: None,
            counts: Counts::default(),
            film,
        })
    }

    /// The picture layouts that the desktop takes from the graphics card.
    fn layouts(&self, route: Route) -> Vec<String> {
        match route {
            Route::Direct => self.card.spelled(&[b"NV12", b"P010"]),
            Route::Card => self.card.spelled(&[b"XR24"]),
            Route::Memory => Vec::new(),
        }
    }

    fn start(&mut self, n: usize, size: Size) {
        let run = self.shows.iter().map(|s| s.run).max().unwrap_or(0) + 1;
        let way = self.shows[n].ways[self.shows[n].way].clone();
        let layouts = self.layouts(way.route);
        let show = &mut self.shows[n];
        show.size = size;
        show.run = run;
        show.step = Step::Play;
        show.waiting_since = Some(Instant::now());
        let order = Order { run, way: &way, layouts: &layouts, size, pictures: self.desk.pictures() };
        match Playing::start(&mut show.film, &order, self.said.clone()) {
            Ok(playing) => {
                tracing::info!("{}: {way}", show.file.display());
                show.playing = Some(playing);
            }
            Err(e) => self.next_way(n, &format!("{e:#}")),
        }
    }

    /// The way in use does not work: take the next one.
    fn next_way(&mut self, n: usize, why: &str) {
        self.rest(n, true);
        let show = &mut self.shows[n];
        tracing::warn!("{}: {} does not work: {why}", show.file.display(), show.ways[show.way]);
        // what its pictures looked like says nothing about the next one's
        if show.way + 1 < show.ways.len() {
            show.way += 1;
            return;
        }
        let file = show.file.clone();
        self.hopeless(&file, "None of this computer's video decoders can play it. The file may be damaged.");
    }

    /// This file cannot be shown. Its monitors get their own wallpaper back, and the player goes
    /// when nothing else is left to show.
    fn hopeless(&mut self, file: &Path, words: &str) {
        if self.broken.iter().any(|f| f == file) {
            return;
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        say(&FromPlayer::Trouble { words: format!("“{name}” cannot be shown. {words}") });
        self.broken.push(file.to_owned());
        self.desk.give_up(file);
        if self.desk.is_empty() {
            self.over = Some(Over::Hopeless);
        }
    }

    fn hear_desk(&mut self) {
        let mut broken = Vec::new();
        match &mut self.desk {
            Desk::Layer(desk) => {
                for news in std::mem::take(&mut desk.news) {
                    match news {
                        News::Repaint { canvas, film } => {
                            if let Some((show, frame)) = self.shows.get(film).and_then(|s| Some((s, s.last.as_ref()?)))
                            {
                                desk.show(film, show.run, frame, &show.look, Some(canvas));
                            }
                        }
                        News::Broken { file, words } => broken.push((file, words)),
                    }
                }
            }
            Desk::Plasma(desk) => {
                for news in desk.news() {
                    say(&news);
                }
                if desk.is_broken() {
                    self.over = Some(Over::Done);
                }
            }
        }
        for (file, words) in broken {
            self.hopeless(&file, &words);
        }
    }

    fn report(&mut self) -> Report {
        let usage = usage::now();
        let films = self.shows.iter().map(|s| FilmReport {
            file: s.file.clone(),
            way: s.ways[s.way].to_string(),
            state: match (&s.playing, s.step) {
                (None, _) => "let go",
                (_, Step::Play) => "playing",
                _ => "held",
            }
            .into(),
            due: s.counts.due,
            came: s.counts.came,
            longest_gap_ms: s.counts.longest.as_secs_f64() * 1e3,
            pace_ms: s.look.pace.as_secs_f64() * 1e3,
        });
        let films = films.collect();
        let pace = self.shows.iter().map(|s| s.look.pace).max().unwrap_or_default();
        Report {
            seconds: self.began.elapsed().as_secs_f64(),
            processor_seconds: usage.processor.as_secs_f64(),
            memory_kib: usage.memory_kib,
            open_files: usage.open_files,
            films,
            monitors: self.desk.report(pace),
        }
    }
}

/// How large a converted picture has to be for the monitors that show the film.
fn needed(film: &Film, wanted: &Wanted) -> Size {
    let upright = film.upright();
    // square pixels, and even numbers as video hardware likes them
    let width = (f64::from(upright.width) * film.upright_pixel_shape() / 2.0).round() as u32 * 2;
    size_needed(Size::new(width.max(2), upright.height), 1.0, &wanted.monitors)
}

/// Tell the service. If it is gone there is nobody left to tell, and the end of our input says so
/// soon enough.
pub fn say(word: &FromPlayer) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(to_line(word).as_bytes()).and_then(|()| out.flush());
}
