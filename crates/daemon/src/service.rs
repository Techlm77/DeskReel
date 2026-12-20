//! What the service decides. No process is started and nobody is called here: events go in, and
//! what is to be done comes out, so every rule can be tested without a desktop.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use deskreel_core::message::{Desk, FromPlayer, Job, PlasmaScreen, Report, ToPlayer};
use deskreel_core::pause::end_in;
use deskreel_core::restart::{Next, Restarts};
use deskreel_core::settings::Settings;
use deskreel_core::status::State;
use deskreel_core::wallpaper::{Fit, Kind};

/// Plasma's monitors report one after the other. Waiting a moment makes one player of them.
const GATHER: Duration = Duration::from_millis(250);

/// The old film may go when the new one is on the screen; Plasma needs a few pictures' time to
/// change over.
const CHANGE_OVER: Duration = Duration::from_millis(700);

#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    Start {
        id: u64,
        job: Job,
    },
    Tell {
        id: u64,
        word: ToPlayer,
    },
    End {
        id: u64,
    },
    /// Tell Plasma's wallpaper what its monitor shows.
    Show {
        monitor: String,
        owner: String,
        what: Shown,
    },
    /// Something the window shows has changed.
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Film { node: u32, width: u32, height: u32 },
    Picture,
    Nothing,
}

/// A monitor of Plasma's, as its wallpaper described it.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub width: u32,
    pub height: u32,
    pub file: PathBuf,
    pub fit: Fit,
    pub kind: Kind,
    pub hidden: bool,
    /// The bus name of the Plasma that owns it.
    pub owner: String,
}

#[derive(Debug)]
struct Player {
    id: u64,
    job: Job,
    started: Duration,
    streams: BTreeMap<String, Shown>,
    /// What it was last told about hidden monitors.
    hidden: BTreeMap<String, bool>,
    paused: bool,
    /// Its first pictures are on the monitors.
    shown: bool,
}

#[derive(Debug, Default)]
pub struct Service {
    pub settings: Settings,
    /// Plasma draws the desktop, so its own wallpaper asks for the pictures.
    pub plasma: bool,
    screens: BTreeMap<String, Screen>,
    /// When the monitors last changed.
    moved: Option<Duration>,
    now: Option<Player>,
    next: Option<Player>,
    /// Players that go as soon as their time has come.
    leaving: Vec<(u64, Duration)>,
    count: u64,
    restarts: Restarts,
    /// After a crash: not before this time, and whether without the graphics card's decoder.
    again: Option<(Duration, bool)>,
    /// A job that cannot be done, and why. It is not tried again until something changes.
    failed: Option<(Job, String)>,
    locked: bool,
    hidden_since: Option<Duration>,
    pub last_report: Option<Report>,
}

impl Service {
    pub fn new(settings: Settings, plasma: bool) -> Self {
        Service { settings, plasma, ..Service::default() }
    }

    pub fn state(&self) -> (State, String) {
        let moving = if self.settings.paused { State::Paused } else { State::Playing };
        if let Some((job, words)) = &self.failed {
            // one file of several can be wrong, and the others play on
            let others = self.now.as_ref().is_some_and(|p| p.shown && p.job.desk == job.desk);
            return (if others { moving } else { State::Trouble }, words.clone());
        }
        let something =
            if self.plasma { !self.screens.is_empty() } else { self.settings.on && !self.settings.is_empty() };
        (if something { moving } else { State::Nothing }, String::new())
    }

    /// What was chosen last is on the monitors. Plasma shows still pictures itself, at once.
    pub fn is_up(&self) -> bool {
        match (&self.next, &self.now) {
            (Some(_), _) => false,
            (None, Some(player)) => player.shown,
            (None, None) => !self.screens.is_empty() && self.screens.values().all(|s| s.kind == Kind::Picture),
        }
    }

    /// Nothing is shown and nobody wants anything: the service itself can go.
    pub fn is_idle(&self) -> bool {
        self.now.is_none()
            && self.next.is_none()
            && self.screens.is_empty()
            && (self.plasma || !self.settings.on || self.settings.is_empty())
    }

    pub fn screens(&self) -> &BTreeMap<String, Screen> {
        &self.screens
    }

    /// The user chose something, so old failures do not count any more.
    pub fn chosen(&mut self) {
        self.failed = None;
        self.again = None;
        self.restarts.forget();
    }

    /// A monitor of Plasma's wants a wallpaper. False when another Plasma part has that monitor
    /// already (the lock screen can show the same wallpaper).
    pub fn attach(&mut self, name: &str, screen: Screen, now: Duration) -> bool {
        if let Some(old) = self.screens.get(name) {
            if old.owner != screen.owner {
                return false;
            }
            if old.file != screen.file || old.fit != screen.fit {
                self.chosen();
            }
        }
        self.plasma = true;
        let hidden = self.screens.get(name).is_some_and(|s| s.hidden);
        self.screens.insert(name.to_owned(), Screen { hidden, ..screen });
        self.moved = Some(now);
        true
    }

    /// What a monitor of Plasma's should show at the moment.
    pub fn shown(&self, name: &str) -> Option<(String, Shown)> {
        let screen = self.screens.get(name)?;
        let what = if screen.kind == Kind::Picture {
            Shown::Picture
        } else {
            let player = self.now.as_ref().into_iter().chain(&self.next);
            player.filter_map(|p| p.streams.get(name)).next_back().cloned().unwrap_or(Shown::Nothing)
        };
        Some((screen.owner.clone(), what))
    }

    pub fn detach(&mut self, name: &str, owner: &str, now: Duration) {
        if self.screens.get(name).is_some_and(|s| s.owner == owner) {
            self.screens.remove(name);
            self.moved = Some(now);
        }
    }

    /// A program has left the bus. If it was Plasma, its monitors went with it.
    pub fn left(&mut self, owner: &str, now: Duration) {
        let before = self.screens.len();
        self.screens.retain(|_, s| s.owner != owner);
        if self.screens.len() != before {
            self.moved = Some(now);
        }
    }

    pub fn set_hidden(&mut self, name: &str, owner: &str, hidden: bool) {
        if let Some(screen) = self.screens.get_mut(name).filter(|s| s.owner == owner) {
            screen.hidden = hidden;
        }
    }

    pub fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    pub fn heard(&mut self, id: u64, word: FromPlayer, now: Duration) -> Vec<Do> {
        let is_next = self.next.as_ref().is_some_and(|p| p.id == id);
        let Some(player) = [&mut self.now, &mut self.next].into_iter().flatten().find(|p| p.id == id) else {
            return vec![];
        };
        match word {
            FromPlayer::Shown if is_next => {
                player.shown = true;
                let old = std::mem::replace(&mut self.now, self.next.take());
                if let Some(old) = old {
                    self.leaving.push((old.id, now + if self.plasma { CHANGE_OVER } else { Duration::ZERO }));
                }
                vec![]
            }
            FromPlayer::Shown => {
                player.shown = true;
                vec![Do::Changed]
            }
            FromPlayer::Stream { monitor, node, serial: _, width, height } => {
                let what = Shown::Film { node, width, height };
                player.streams.insert(monitor.clone(), what.clone());
                let owner = self.screens.get(&monitor).map(|s| s.owner.clone()).unwrap_or_default();
                vec![Do::Show { monitor, owner, what }]
            }
            FromPlayer::Trouble { words } => {
                self.failed = Some((player.job.clone(), words));
                vec![Do::Changed]
            }
            FromPlayer::Report(report) => {
                self.last_report = Some(report);
                vec![]
            }
        }
    }

    /// A player's process has ended. `hopeless` is its own word that another try would not help.
    pub fn ended(&mut self, id: u64, hopeless: bool, now: Duration) -> Vec<Do> {
        self.leaving.retain(|(l, _)| *l != id);
        let player = match (&self.now, &self.next) {
            (Some(p), _) if p.id == id => self.now.take(),
            (_, Some(p)) if p.id == id => self.next.take(),
            // it was told to go
            _ => return vec![],
        };
        let Some(player) = player else { return vec![] };
        let mut list = vec![Do::Changed];
        if self.now.is_none() {
            // Plasma shows what was there before until the next player is ready
            for monitor in player.streams.keys() {
                if let Some(screen) = self.screens.get(monitor) {
                    list.push(Do::Show { monitor: monitor.clone(), owner: screen.owner.clone(), what: Shown::Nothing });
                }
            }
        }
        if hopeless {
            let words = "The wallpaper cannot be shown.".to_owned();
            self.failed.get_or_insert((player.job, words));
            return list;
        }
        match self.restarts.died(now.saturating_sub(player.started)) {
            Next::Again { after, software } => self.again = Some((now + after, software)),
            Next::GiveUp => {
                let words = "The player stopped working several times in a row, so DeskReel has stopped trying. \
                             Please choose the file again, or try another one.";
                let mut job = player.job;
                job.software = false;
                self.failed = Some((job, words.into()));
                self.again = None;
            }
        }
        list
    }

    /// Put everything in line: what to do now, and when to look again if nothing happens.
    pub fn settle(&mut self, now: Duration) -> (Vec<Do>, Option<Duration>) {
        let mut list = Vec::new();
        let mut wait: Option<Duration> = None;
        let mut look_at = |when: Duration| {
            let left = when.saturating_sub(now);
            wait = Some(wait.map_or(left, |w| w.min(left)));
        };

        self.leaving.retain(|(id, when)| {
            if *when <= now {
                list.push(Do::End { id: *id });
                return false;
            }
            look_at(*when);
            true
        });

        let hidden =
            self.plasma && !self.screens.is_empty() && (self.locked || self.screens.values().all(|s| s.hidden));
        self.hidden_since = if hidden { self.hidden_since.or(Some(now)) } else { None };
        let resting = match end_in(self.hidden_since, now) {
            Some(left) if left.is_zero() => true,
            Some(left) => {
                look_at(now + left);
                false
            }
            None => false,
        };

        let job = if resting { None } else { self.job() };
        match job {
            None => {
                for player in [self.now.take(), self.next.take()].into_iter().flatten() {
                    list.push(Do::End { id: player.id });
                }
            }
            Some(job) => {
                let gathered = self.moved.map(|m| m + GATHER).filter(|when| self.plasma && *when > now);
                let later = self.again.map(|(when, _)| when).filter(|when| *when > now).max(gathered);
                let software = self.again.is_some_and(|(_, software)| software);
                let job = Job { software, ..job };
                let same = |p: &Option<Player>| p.as_ref().is_some_and(|p| p.job.desk == job.desk);
                let failed = self.failed.as_ref().is_some_and(|(f, _)| f.desk == job.desk);
                let running = if self.next.is_some() { same(&self.next) } else { same(&self.now) };
                if !running && !failed {
                    match later {
                        Some(when) => look_at(when),
                        None => self.start(job, now, &mut list),
                    }
                } else if failed && self.next.is_none() && !same(&self.now) {
                    // the new choice cannot be shown: the old film does not stay as if it were it
                    if let Some(player) = self.now.take() {
                        list.push(Do::End { id: player.id });
                    }
                }
            }
        }
        self.tell_players(&mut list);
        (list, wait)
    }

    fn start(&mut self, job: Job, now: Duration, list: &mut Vec<Do>) {
        if let Some(player) = self.next.take() {
            list.push(Do::End { id: player.id });
        }
        self.count += 1;
        let id = self.count;
        let player = Player {
            id,
            job: job.clone(),
            started: now,
            streams: BTreeMap::new(),
            hidden: BTreeMap::new(),
            paused: false,
            shown: false,
        };
        // the old one stays until the new one can be seen
        if self.now.is_some() {
            self.next = Some(player)
        } else {
            self.now = Some(player)
        }
        list.push(Do::Start { id, job });
        list.push(Do::Changed);
    }

    /// What there is to play. `None` when nothing has to run: still pictures are Plasma's own work.
    fn job(&self) -> Option<Job> {
        let desk = if self.plasma {
            let films = self.screens.iter().filter(|(_, s)| s.kind == Kind::Film);
            let screens: Vec<_> = films
                .map(|(name, s)| PlasmaScreen {
                    name: name.clone(),
                    width: s.width,
                    height: s.height,
                    file: s.file.clone(),
                    fit: s.fit,
                })
                .collect();
            if screens.is_empty() {
                return None;
            }
            Desk::Plasma { screens }
        } else {
            if !self.settings.on || self.settings.is_empty() {
                return None;
            }
            let monitors = self.settings.monitor.iter().map(|c| (c.monitor.clone(), c.wallpaper.clone())).collect();
            Desk::Layer { everywhere: self.settings.everywhere.clone(), monitors }
        };
        Some(Job { desk, software: false })
    }

    fn tell_players(&mut self, list: &mut Vec<Do>) {
        let paused = self.settings.paused || self.locked;
        for player in [&mut self.now, &mut self.next].into_iter().flatten() {
            for (name, screen) in &self.screens {
                if player.hidden.get(name).copied().unwrap_or(false) != screen.hidden {
                    player.hidden.insert(name.clone(), screen.hidden);
                    let word = ToPlayer::Hidden { monitor: name.clone(), hidden: screen.hidden };
                    list.push(Do::Tell { id: player.id, word });
                }
            }
            if player.paused != paused {
                player.paused = paused;
                list.push(Do::Tell { id: player.id, word: ToPlayer::Pause(paused) });
            }
        }
    }

    /// The player that is on the screen.
    pub fn playing(&self) -> Option<u64> {
        self.now.as_ref().map(|p| p.id)
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
