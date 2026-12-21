//! Connects what the service decides with the world: the bus, the players, the files and Plasma.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use deskreel_core::message::{Report, ToPlayer};
use deskreel_core::monitor::{Monitor, MonitorName};
use deskreel_core::settings::Settings;
use deskreel_core::status::{MonitorStatus, State, Status};
use deskreel_core::wallpaper::{Kind, Wallpaper, kind_of_file};
use deskreel_core::{files, names};
use zbus::blocking::Connection;
use zbus::object_server::SignalEmitter;

use crate::bus::Control;
use crate::events::{Answer, Event, Reply};
use crate::package;
use crate::plasma::{self, Plasma};
use crate::players::Players;
use crate::service::{Do, Screen, Service, Shown};
use crate::{login, service};

/// How long Plasma may take to load the wallpaper after it was chosen.
const PLASMA_LOADS: Duration = Duration::from_secs(8);

/// How long the service stays when there is nothing to do, for a window that is open.
const IDLE: Duration = Duration::from_secs(30);

pub struct Host {
    connection: Connection,
    service: Service,
    players: Players,
    settings_file: PathBuf,
    began: Instant,
    /// Said once in the window, when there is nothing more important.
    words: String,
    away: BTreeSet<&'static str>,
    waiting_for_plasma: Option<Instant>,
    reports: Vec<Reply<Report>>,
    last_asked: Instant,
    over: bool,
}

impl Host {
    pub fn new(connection: Connection, events: Sender<Event>, settings_file: PathBuf) -> Self {
        let (settings, words) = Settings::load(&settings_file);
        Host {
            connection,
            service: Service::new(settings, plasma::is_here()),
            players: Players::new(events),
            settings_file,
            began: Instant::now(),
            words: words.unwrap_or_default(),
            away: BTreeSet::new(),
            waiting_for_plasma: None,
            reports: Vec::new(),
            last_asked: Instant::now(),
            over: false,
        }
    }

    pub fn run(mut self, events: &Receiver<Event>, at_login: bool) {
        if at_login && !self.service.plasma && self.service.is_idle() {
            // the user pressed Stop, and that counts for the next login too
            return;
        }
        while !self.over {
            let wait = self.settle();
            match wait
                .map_or_else(|| events.recv().map_err(|_| RecvTimeoutError::Disconnected), |w| events.recv_timeout(w))
            {
                Ok(event) => self.hear(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            // what has piled up meanwhile belongs together
            while let Ok(event) = events.try_recv() {
                self.hear(event);
            }
        }
    }

    fn now(&self) -> Duration {
        self.began.elapsed()
    }

    fn settle(&mut self) -> Option<Duration> {
        let (list, mut wait) = self.service.settle(self.now());
        self.carry_out(list);
        let mut also = |left: Option<Duration>| wait = [wait, left].into_iter().flatten().min();
        also(self.players.look_after());
        if let Some(since) = self.waiting_for_plasma {
            let left = PLASMA_LOADS.saturating_sub(since.elapsed());
            if left.is_zero() {
                self.waiting_for_plasma = None;
                self.words = "Plasma has not loaded DeskReel's wallpaper. Please log out and in again once.".into();
                self.changed();
            }
            also(Some(left));
        }
        if self.service.is_idle() && self.waiting_for_plasma.is_none() {
            let left = IDLE.saturating_sub(self.last_asked.elapsed());
            if left.is_zero() {
                tracing::info!("there is nothing to do");
                self.over = true;
            }
            also(Some(left));
        }
        wait
    }

    fn carry_out(&mut self, list: Vec<Do>) {
        for what in list {
            match what {
                Do::Start { id, job } => self.players.start(id, &job),
                Do::Tell { id, word } => self.players.tell(id, &word),
                Do::End { id } => self.players.end(id),
                Do::Show { monitor, owner, what } => self.show(&monitor, &owner, &what),
                Do::Changed => self.changed(),
            }
        }
    }

    fn hear(&mut self, event: Event) {
        let now = self.now();
        match event {
            Event::Player { id, word } => {
                let list = self.service.heard(id, word, now);
                self.carry_out(list);
                if let Some(report) = self.service.last_report.take() {
                    self.reports.drain(..).for_each(|reply| reply.send(Ok(report.clone())));
                }
            }
            Event::PlayerEnded { id, hopeless } => {
                self.players.ended(id);
                let gone = "The player ended before it could report. Please try again.";
                self.reports.drain(..).for_each(|reply| reply.send(Err(gone.into())));
                let list = self.service.ended(id, hopeless, now);
                self.carry_out(list);
            }
            Event::Away { reason, away } => {
                if away {
                    self.away.insert(reason)
                } else {
                    self.away.remove(reason)
                };
                self.service.set_locked(!self.away.is_empty());
            }
            Event::Left(owner) => self.service.left(&owner, now),
            Event::BusGone => self.over = true,
            Event::Attach { screen, owner, monitors, reply } => {
                self.waiting_for_plasma = None;
                let name = screen.monitor.clone();
                let kind = kind_of_file(&screen.file).unwrap_or(Kind::Film);
                let screen = Screen {
                    width: screen.width,
                    height: screen.height,
                    file: screen.file,
                    fit: screen.fit,
                    kind,
                    hidden: false,
                    owner,
                };
                // DeskReel was picked in Plasma's settings, and no file yet
                let nothing_chosen = screen.file.as_os_str().is_empty();
                if nothing_chosen {
                    self.service.detach(&name, &screen.owner, now);
                }
                let taken = !nothing_chosen && self.service.attach(&name, screen, now);
                let monitor = monitors.iter().find(|m| m.name == name);
                let behind = monitor.map(|m| Plasma::connect().and_then(|p| p.picture_behind(m)));
                let behind = behind.and_then(Result::ok).unwrap_or_default();
                reply.send(Ok(behind.to_string_lossy().into_owned()));
                if taken && let Some((owner, what)) = self.service.shown(&name) {
                    self.show(&name, &owner, &what);
                }
                self.changed();
            }
            Event::Detach { monitor, owner } => {
                self.service.detach(&monitor, &owner, now);
                self.changed();
            }
            Event::Hidden { monitor, owner, hidden } => self.service.set_hidden(&monitor, &owner, hidden),
            Event::Status { monitors, reply } => {
                self.last_asked = Instant::now();
                reply.send(Ok(self.status(monitors)));
            }
            Event::Report { reply } => match self.service.playing() {
                Some(id) => {
                    self.reports.push(reply);
                    self.players.tell(id, &ToPlayer::Report);
                }
                None => reply.send(Err("No film is playing.".into())),
            },
            asked => self.hear_user(asked),
        }
    }

    /// What the user asked for. Each answer says whether it worked.
    fn hear_user(&mut self, event: Event) {
        self.last_asked = Instant::now();
        self.words.clear();
        match event {
            Event::Choose { wallpaper, monitor, monitors, reply } => {
                reply.send(self.choose(wallpaper, monitor.as_deref(), &monitors));
            }
            Event::Forget { monitor, monitors, reply } => reply.send(self.forget(monitor.as_deref(), &monitors)),
            Event::Pause { paused, reply } => {
                self.service.settings.paused = paused;
                reply.send(self.save());
            }
            Event::Start { monitors, reply } => {
                let done = if self.service.settings.is_empty() {
                    Err("Nothing has been chosen yet. Please choose a video or a picture.".into())
                } else {
                    self.service.settings.on = true;
                    self.service.settings.paused = false;
                    self.service.chosen();
                    self.save()
                        .and_then(|()| if self.service.plasma { self.choose_in_plasma(&monitors) } else { Ok(()) })
                };
                reply.send(done);
            }
            Event::Stop { reply } => reply.send(self.stop()),
            Event::Remove { reply } => reply.send(self.remove()),
            Event::StartAtLogin { wanted, reply } => {
                let done = login::set(wanted, &files::program(names::SERVICE_PROGRAM));
                reply.send(done.map_err(|e| format!("The autostart file could not be written: {e}.")));
            }
            _ => {}
        }
        self.changed();
    }

    fn save(&self) -> Answer<()> {
        self.service
            .settings
            .save(&self.settings_file)
            .map_err(|e| format!("Your choice could not be saved in {}: {e}.", self.settings_file.display()))
    }

    fn choose(&mut self, wallpaper: Wallpaper, monitor: Option<&str>, monitors: &[Monitor]) -> Answer<()> {
        let name = monitor.map(|name| named(name, monitors));
        self.service.settings.choose(name, wallpaper);
        self.service.settings.paused = false;
        self.service.chosen();
        self.save()?;
        if self.service.plasma { self.choose_in_plasma(monitors) } else { Ok(()) }
    }

    /// Plasma keeps its wallpaper itself, so tell it.
    fn choose_in_plasma(&mut self, monitors: &[Monitor]) -> Answer<()> {
        let program = std::env::current_exe().unwrap_or_else(|_| files::program(names::SERVICE_PROGRAM));
        package::install(&program).map_err(|e| format!("DeskReel's wallpaper could not be given to Plasma: {e}."))?;
        // so that the bus can start the service for Plasma from now on, not only after a new login
        if let Err(e) = zbus::blocking::fdo::DBusProxy::new(&self.connection).and_then(|bus| Ok(bus.reload_config()?)) {
            tracing::info!("the bus does not read its folders again: {e}");
        }
        let settings = &self.service.settings;
        let wanted: Vec<_> =
            monitors.iter().filter_map(|m| Some((m.clone(), settings.wallpaper_for(m, monitors)?.clone()))).collect();
        Plasma::connect()?.choose(&wanted)?;
        if self.service.screens().is_empty() {
            self.waiting_for_plasma = Some(Instant::now());
        }
        Ok(())
    }

    fn forget(&mut self, monitor: Option<&str>, monitors: &[Monitor]) -> Answer<()> {
        let name = monitor.map(|name| named(name, monitors));
        self.service.settings.forget(name.as_ref());
        self.service.chosen();
        self.save()?;
        if !self.service.plasma {
            return Ok(());
        }
        // a monitor without its own choice shows the one for all, if there is one
        match monitor.filter(|_| self.service.settings.everywhere.is_some()) {
            Some(_) => self.choose_in_plasma(monitors),
            None => match monitor {
                None => Plasma::connect()?.give_back(None),
                Some(name) => match monitors.iter().find(|m| m.name == name) {
                    Some(monitor) => Plasma::connect()?.give_back(Some(monitor)),
                    None => Err(format!("There is no monitor called “{name}”.")),
                },
            },
        }
    }

    fn stop(&mut self) -> Answer<()> {
        self.service.settings.on = false;
        let saved = self.save();
        if self.service.plasma {
            Plasma::connect()?.give_back(None)?;
        }
        saved
    }

    /// Delete everything DeskReel has written for this user. If Plasma does not answer, that is one
    /// more reason to take the wallpaper's files away: without them it can start again.
    fn remove(&mut self) -> Answer<()> {
        let stopped = self.stop();
        if stopped.is_ok() && self.service.plasma && Plasma::connect()?.in_use() {
            return Err(
                "Plasma still has DeskReel as its wallpaper. Please choose another one in its settings first.".into()
            );
        }
        package::remove();
        login::set(false, std::path::Path::new("")).map_err(|e| format!("The autostart file is still there: {e}."))?;
        for file in [self.settings_file.clone(), files::plasma_before_file()] {
            if let Some(folder) = file.parent().filter(|f| f.ends_with("deskreel")) {
                let _ = std::fs::remove_dir_all(folder);
            }
        }
        // nothing is written any more after this
        self.over = true;
        stopped.map_err(|words| {
            format!("DeskReel's files are deleted, but your old wallpaper is not back: {words} Please choose it in Plasma's settings.")
        })
    }

    fn status(&self, monitors: Vec<Monitor>) -> Status {
        let (mut state, mut words) = self.service.state();
        if words.is_empty() && !self.words.is_empty() {
            words.clone_from(&self.words);
            if state == State::Nothing {
                state = State::Trouble;
            }
        }
        let settings = &self.service.settings;
        let all = monitors.clone();
        let monitors = monitors.into_iter().map(|monitor| {
            let wallpaper = if self.service.plasma {
                let screen = self.service.screens().get(&monitor.name);
                screen.map(|s| Wallpaper { file: s.file.clone(), fit: s.fit })
            } else {
                settings.wallpaper_for(&monitor, &all).filter(|_| settings.on).cloned()
            };
            MonitorStatus { monitor, wallpaper }
        });
        Status {
            state,
            up: self.service.is_up(),
            words,
            plasma: self.service.plasma,
            starts_at_login: if self.service.plasma { !self.service.screens().is_empty() } else { login::starts() },
            can_start: !settings.is_empty(),
            monitors: monitors.collect(),
        }
    }

    fn emitter(&self) -> zbus::Result<SignalEmitter<'static>> {
        SignalEmitter::new(self.connection.inner(), names::OBJECT_PATH)
    }

    fn changed(&self) {
        let sent = self.emitter().and_then(|e| zbus::block_on(Control::changed(&e)));
        if let Err(e) = sent {
            tracing::debug!("telling of a change: {e}");
        }
    }

    /// Tell one Plasma what one of its monitors shows.
    fn show(&self, monitor: &str, owner: &str, what: &service::Shown) {
        let (word, node, width, height) = match what {
            Shown::Film { node, width, height } => ("film", *node, *width, *height),
            Shown::Picture => ("picture", 0, 0, 0),
            Shown::Nothing => ("nothing", 0, 0, 0),
        };
        let Ok(owner) = zbus::names::BusName::try_from(owner.to_owned()) else { return };
        let sent = self
            .emitter()
            .map(|e| e.set_destination(owner))
            .and_then(|e| zbus::block_on(Control::show(&e, monitor, word, node, width, height)));
        if let Err(e) = sent {
            tracing::warn!("telling Plasma about {monitor}: {e}");
        }
    }
}

fn named(name: &str, monitors: &[Monitor]) -> MonitorName {
    let known = monitors.iter().find(|m| m.name == name).map(MonitorName::of);
    known.unwrap_or_else(|| MonitorName { name: name.to_owned(), description: String::new() })
}
