//! Everything that can happen to the service.

use std::path::PathBuf;

use deskreel_core::message::{FromPlayer, Report};
use deskreel_core::monitor::Monitor;
use deskreel_core::status::Status;
use deskreel_core::wallpaper::{Fit, Wallpaper};

/// An answer, or what went wrong in words for the user.
pub type Answer<T> = Result<T, String>;

/// Where an answer goes. Whoever asked may have given up meanwhile; that is no fault.
pub struct Reply<T>(async_channel::Sender<Answer<T>>);

impl<T> Reply<T> {
    pub fn new() -> (Self, async_channel::Receiver<Answer<T>>) {
        let (sender, receiver) = async_channel::bounded(1);
        (Reply(sender), receiver)
    }

    pub fn send(self, answer: Answer<T>) {
        let _ = self.0.try_send(answer);
    }
}

pub enum Event {
    /// The file has been looked at already and can be shown.
    Choose {
        wallpaper: Wallpaper,
        monitor: Option<String>,
        monitors: Vec<Monitor>,
        reply: Reply<()>,
    },
    Forget {
        monitor: Option<String>,
        monitors: Vec<Monitor>,
        reply: Reply<()>,
    },
    Pause {
        paused: bool,
        reply: Reply<()>,
    },
    Start {
        monitors: Vec<Monitor>,
        reply: Reply<()>,
    },
    Stop {
        reply: Reply<()>,
    },
    Remove {
        reply: Reply<()>,
    },
    Status {
        monitors: Vec<Monitor>,
        reply: Reply<Status>,
    },
    StartAtLogin {
        wanted: bool,
        reply: Reply<()>,
    },
    Report {
        reply: Reply<Report>,
    },

    /// Plasma's wallpaper on one monitor wants a file shown. The answer is the picture that was
    /// there before.
    Attach {
        screen: PlasmaWish,
        owner: String,
        monitors: Vec<Monitor>,
        reply: Reply<String>,
    },
    Detach {
        monitor: String,
        owner: String,
    },
    Hidden {
        monitor: String,
        owner: String,
        hidden: bool,
    },

    Player {
        id: u64,
        word: FromPlayer,
    },
    PlayerEnded {
        id: u64,
        hopeless: bool,
    },
    /// Nobody is looking, for the reason named: the screen is locked or the computer sleeps. Each
    /// reason ends on its own.
    Away {
        reason: &'static str,
        away: bool,
    },
    /// A program has left the session bus.
    Left(String),
    /// The bus itself has ended, and the session with it.
    BusGone,
}

pub struct PlasmaWish {
    pub monitor: String,
    pub width: u32,
    pub height: u32,
    pub file: PathBuf,
    pub fit: Fit,
}
