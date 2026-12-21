//! Where pictures go: onto the compositor's background layer, or to Plasma.

pub mod buffers;
pub mod canvas;
pub mod layer;
pub mod plasma;
pub mod windows;

use std::path::{Path, PathBuf};
use std::time::Duration;

use deskreel_core::fit::Size;
use deskreel_core::message::MonitorReport;
use deskreel_core::wallpaper::Fit;

use crate::film::{Frame, Turn};

/// What the desk has to know about a film to place it.
#[derive(Debug, Clone)]
pub struct Look {
    pub pixel_shape: f64,
    pub turn: Turn,
    pub pace: Duration,
    pub colours: Colours,
}

/// How a film's brightness and colour samples become red, green and blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Colours {
    pub matrix: Matrix,
    pub full_range: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Matrix {
    Bt601,
    Bt709,
    Bt2020,
}

/// A film some monitor wants, and how large.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    pub file: PathBuf,
    pub monitors: Vec<(Size, Fit)>,
}

/// The two kinds of desktop behind one face, so that the player does not have to ask which it is.
#[expect(clippy::large_enum_variant, reason = "there is only ever one of them, and it never moves")]
pub enum Desk {
    Layer(layer::LayerDesk),
    Plasma(plasma::PlasmaDesk),
}

impl Desk {
    pub fn wanted(&self) -> Vec<Wanted> {
        match self {
            Desk::Layer(desk) => desk.wanted(),
            Desk::Plasma(desk) => desk.wanted(),
        }
    }

    pub fn name_film(&mut self, file: &PathBuf, film: usize) {
        match self {
            Desk::Layer(desk) => desk.name_film(file, film),
            Desk::Plasma(desk) => desk.name_film(file, film),
        }
    }

    /// Whether the decoder's own pictures can be handed over as they are.
    pub fn takes_direct(&self, colours: Colours) -> bool {
        match self {
            Desk::Layer(desk) => desk.reads(colours),
            Desk::Plasma(_) => false,
        }
    }

    /// How many picture memories a film may use, where that matters.
    pub fn pictures(&self) -> Option<u32> {
        match self {
            Desk::Layer(_) => None,
            Desk::Plasma(_) => Some(plasma::PICTURES),
        }
    }

    /// Whether the decoder may be let go of while nobody looks. Plasma would have to learn all
    /// picture memories anew afterwards; there the service ends the whole player instead.
    pub fn can_let_go(&self) -> bool {
        matches!(self, Desk::Layer(_))
    }

    pub fn seen(&mut self, film: usize, pace: Duration) -> bool {
        match self {
            Desk::Layer(desk) => desk.seen(film, pace),
            Desk::Plasma(desk) => desk.seen(film),
        }
    }

    /// Whether a film has arrived where it can be seen, so that it may stand still.
    pub fn has_picture(&self, film: usize) -> bool {
        match self {
            // one picture is enough, and the player knows that itself
            Desk::Layer(_) => true,
            Desk::Plasma(desk) => desk.has_picture(film),
        }
    }

    pub fn give_up(&mut self, file: &Path) {
        match self {
            Desk::Layer(desk) => desk.give_up(file),
            Desk::Plasma(desk) => desk.give_up(file),
        }
    }

    /// Nothing is left to show.
    pub fn is_empty(&self) -> bool {
        match self {
            Desk::Layer(desk) => desk.is_empty(),
            Desk::Plasma(desk) => desk.is_empty(),
        }
    }

    pub fn show(&mut self, film: usize, run: u64, frame: &Frame, look: &Look) -> anyhow::Result<()> {
        match self {
            Desk::Layer(desk) => desk.show(film, run, frame, look, None),
            Desk::Plasma(desk) => desk.show(film, frame)?,
        }
        Ok(())
    }

    pub fn paused(&mut self, film: usize) {
        if let Desk::Layer(desk) = self {
            desk.paused(film);
        }
    }

    pub fn run_ended(&mut self, film: usize, run: u64) {
        match self {
            Desk::Layer(desk) => desk.run_ended(film, run),
            Desk::Plasma(desk) => desk.run_ended(film),
        }
    }

    /// The new wallpaper is where it belongs, so an older player is not needed any more.
    pub fn is_up(&self) -> bool {
        match self {
            Desk::Layer(desk) => desk.all_painted(),
            Desk::Plasma(desk) => desk.all_watched(),
        }
    }

    pub fn report(&mut self, pace: Duration) -> Vec<MonitorReport> {
        match self {
            Desk::Layer(desk) => desk.report(pace),
            Desk::Plasma(desk) => desk.report(),
        }
    }
}
