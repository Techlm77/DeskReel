//! Pictures for Plasma's own wallpaper, through PipeWire.
//!
//! Plasma draws its desktop itself, with icons and widgets on top, so a wallpaper has to be a part
//! of it. KDE's `PipeWireSourceItem`, which Plasma uses for window previews, shows a stream of
//! pictures without copying them and without any compiled code of ours inside Plasma. Each monitor
//! gets a stream of its own, all with the same picture memories: one film is decoded once.
//!
//! Two rules come from reading that item (`kpipewire`, `pipewiresourcestream.cpp`):
//! - it takes red-green-blue pictures only, so the video hardware converts them;
//! - it gives a picture back before it has drawn it. So a picture must not be written to again
//!   until newer ones have been shown: the last [`KEEP`] stay with us.

pub mod dark;
mod pods;
mod stream;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use deskreel_core::fit::Size;
use deskreel_core::message::{FromPlayer, MonitorReport, PlasmaScreen};
use pipewire as pw;

use super::Wanted;
use crate::film::Frame;
use stream::{Picture, Stream};

/// How many picture memories a film uses here. Enough for one being drawn, the ones that are kept
/// and one being written; each is as large as the monitor.
pub const PICTURES: u32 = 6;

/// How many of the newest pictures are not given back to the decoder yet.
const KEEP: usize = 3;

pub struct PlasmaDesk {
    screens: Vec<Screen>,
    films: HashMap<usize, Film>,
    core: pw::core::CoreRc,
    _listener: pw::core::Listener,
    broken: std::rc::Rc<std::cell::Cell<bool>>,
    main_loop: pw::main_loop::MainLoopRc,
}

struct Screen {
    wanted: PlasmaScreen,
    film: Option<usize>,
    /// Plasma says that nobody can see it.
    hidden: bool,
    /// Its monitor is switched off.
    dark: bool,
    stream: Option<Stream>,
}

#[derive(Default)]
struct Film {
    /// All picture memories, once each has been seen.
    pictures: Vec<Picture>,
    kept: VecDeque<Frame>,
    /// Not one of the known memories: shown nowhere, and that is a fault worth knowing.
    strange: u64,
}

impl PlasmaDesk {
    pub fn new(screens: Vec<PlasmaScreen>) -> Result<Self> {
        pw::init();
        let main_loop = pw::main_loop::MainLoopRc::new(None)?;
        let context = pw::context::ContextRc::new(&main_loop, None)?;
        let core = context.connect_rc(None).map_err(|_| {
            anyhow!("PipeWire does not answer. Plasma needs it for this wallpaper: please install and start it.")
        })?;
        let broken = std::rc::Rc::new(std::cell::Cell::new(false));
        let mark = broken.clone();
        let listener = core
            .add_listener_local()
            .error(move |id, _, code, words| {
                tracing::warn!("PipeWire: {words} ({code})");
                // an error of the connection itself, and not of one stream
                if id == pw::core::PW_ID_CORE {
                    mark.set(true);
                }
            })
            .register();
        let screens = screens
            .into_iter()
            .map(|wanted| Screen { wanted, film: None, hidden: false, dark: false, stream: None })
            .collect();
        Ok(PlasmaDesk { screens, films: HashMap::new(), core, _listener: listener, broken, main_loop })
    }

    pub fn main_loop(&self) -> &pw::main_loop::MainLoopRc {
        &self.main_loop
    }

    /// PipeWire has gone away; only a new player can help.
    pub fn is_broken(&self) -> bool {
        self.broken.get()
    }

    pub fn wanted(&self) -> Vec<Wanted> {
        let mut list: Vec<Wanted> = Vec::new();
        for screen in &self.screens {
            let size = (Size::new(screen.wanted.width, screen.wanted.height), screen.wanted.fit);
            match list.iter_mut().find(|w| w.file == screen.wanted.file) {
                Some(wanted) => wanted.monitors.push(size),
                None => list.push(Wanted { file: screen.wanted.file.clone(), monitors: vec![size] }),
            }
        }
        list
    }

    pub fn name_film(&mut self, file: &PathBuf, film: usize) {
        for screen in self.screens.iter_mut().filter(|s| s.wanted.file == *file) {
            screen.film = Some(film);
        }
    }

    pub fn set_hidden(&mut self, monitor: &str, hidden: bool) {
        for screen in self.screens.iter_mut().filter(|s| s.wanted.name == monitor) {
            screen.hidden = hidden;
        }
    }

    pub fn set_dark(&mut self, monitor: &str, dark: bool) {
        for screen in self.screens.iter_mut().filter(|s| s.wanted.name == monitor) {
            screen.dark = dark;
        }
    }

    /// Whether anybody can see this film. A stream that Plasma has stopped is one nobody sees:
    /// the item stops it by itself when its desktop is not drawn.
    pub fn seen(&self, film: usize) -> bool {
        self.screens
            .iter()
            .filter(|s| s.film == Some(film) && !s.hidden && !s.dark)
            .any(|s| s.stream.as_ref().is_none_or(Stream::is_watched))
    }

    /// Plasma shows the film on every monitor that can be seen. The others get it when they are
    /// uncovered, and nobody should wait for that.
    pub fn all_watched(&self) -> bool {
        let mut seen = self.screens.iter().filter(|s| !s.hidden && !s.dark);
        seen.all(|s| s.stream.as_ref().is_some_and(Stream::was_watched))
    }

    /// Plasma has this film on every monitor that can be seen.
    pub fn has_picture(&self, film: usize) -> bool {
        let mut seen = self.screens.iter().filter(|s| s.film == Some(film) && !s.hidden && !s.dark);
        seen.all(|s| s.stream.as_ref().is_some_and(Stream::was_watched))
    }

    /// Offer a file nowhere any more; Plasma then shows what was there before.
    pub fn give_up(&mut self, file: &Path) {
        self.screens.retain(|s| s.wanted.file != file);
    }

    pub fn is_empty(&self) -> bool {
        self.screens.is_empty()
    }

    /// A decoder has failed and another one begins, with picture memories of its own. The streams
    /// are offered anew, and the service tells Plasma where.
    pub fn run_ended(&mut self, film: usize) {
        self.films.remove(&film);
        for screen in self.screens.iter_mut().filter(|s| s.film == Some(film)) {
            screen.stream = None;
        }
    }

    pub fn show(&mut self, film: usize, frame: &Frame) -> Result<()> {
        let state = self.films.entry(film).or_default();
        if state.pictures.len() < PICTURES as usize {
            return self.gather(film, frame);
        }
        if !state.pictures.iter().any(|p| p.id == frame.id) {
            state.strange += 1;
            return Ok(());
        }
        for screen in self.screens.iter_mut().filter(|s| s.film == Some(film)) {
            if let Some(stream) = &mut screen.stream {
                stream.show(frame);
            }
        }
        state.kept.push_back(frame.clone());
        while state.kept.len() > KEEP {
            state.kept.pop_front();
        }
        Ok(())
    }

    /// Plasma has to be told all the picture memories when it connects. The converter has exactly
    /// [`PICTURES`] of them, so holding on to each picture shows them all, one after the other.
    fn gather(&mut self, film: usize, frame: &Frame) -> Result<()> {
        let state = self.films.entry(film).or_default();
        if !state.pictures.iter().any(|p| p.id == frame.id) {
            state.pictures.push(Picture::of(frame)?);
        }
        state.kept.push_back(frame.clone());
        if state.pictures.len() < PICTURES as usize {
            return Ok(());
        }
        let newest = state.kept.pop_back();
        state.kept.clear();
        state.kept.extend(newest);
        for screen in self.screens.iter_mut().filter(|s| s.film == Some(film)) {
            let name = &screen.wanted.name;
            let stream =
                Stream::offer(&self.core, name, &state.pictures).with_context(|| format!("offering {name}"))?;
            screen.stream = Some(stream);
        }
        Ok(())
    }

    /// What there is to tell the service: where the streams are.
    pub fn news(&mut self) -> Vec<FromPlayer> {
        let mut news = Vec::new();
        for screen in &mut self.screens {
            let Some(stream) = &mut screen.stream else { continue };
            if let Some((node, serial)) = stream.tell() {
                let size = stream.size();
                news.push(FromPlayer::Stream {
                    monitor: screen.wanted.name.clone(),
                    node,
                    serial,
                    width: size.width,
                    height: size.height,
                });
            }
        }
        news
    }

    pub fn report(&self) -> Vec<MonitorReport> {
        self.screens
            .iter()
            .map(|s| {
                let mut report =
                    MonitorReport { name: s.wanted.name.clone(), hidden: s.hidden || s.dark, ..Default::default() };
                if let Some(stream) = &s.stream {
                    stream.report(&mut report);
                }
                if let Some(film) = s.film.and_then(|f| self.films.get(&f)) {
                    report.dropped += film.strange;
                }
                report
            })
            .collect()
    }
}
