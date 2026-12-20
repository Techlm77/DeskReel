//! What the service and the player say to each other, one JSON line at a time, over the player's
//! own standard input and output.
//!
//! A pipe and not the session bus: it is private, the player stays a little smaller, and above all
//! it breaks by itself. When the service is gone the player reads the end of its input and leaves,
//! and the desktop's own wallpaper is there again without anybody having to tidy up.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::monitor::{Monitor, MonitorName};
use crate::wallpaper::{Fit, Wallpaper};

/// What a player is started for. It never changes: another choice gets a new player, and the old
/// one goes when the new one can be seen. So nothing can pile up over many changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub desk: Desk,
    /// The graphics card's decoder has failed too often: do without.
    #[serde(default)]
    pub software: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Desk {
    /// Draw on the background layer of every monitor the compositor has, now and later.
    Layer { everywhere: Option<Wallpaper>, monitors: Vec<(MonitorName, Wallpaper)> },
    /// Offer the pictures to Plasma's wallpaper, one stream for each of its monitors.
    Plasma { screens: Vec<PlasmaScreen> },
}

/// A monitor that Plasma wants pictures for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlasmaScreen {
    pub name: String,
    /// In real pixels.
    pub width: u32,
    pub height: u32,
    pub file: PathBuf,
    pub fit: Fit,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToPlayer {
    Pause(bool),
    /// Plasma says that a monitor's wallpaper can or cannot be seen.
    Hidden {
        monitor: String,
        hidden: bool,
    },
    /// Answer with [`FromPlayer::Report`].
    Report,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FromPlayer {
    /// The first picture is where it belongs; an older player can go.
    Shown,
    /// Where Plasma finds a monitor's pictures.
    Stream {
        monitor: String,
        node: u32,
        serial: u64,
        width: u32,
        height: u32,
    },
    /// Something is wrong, in words for the user.
    Trouble {
        words: String,
    },
    Report(Report),
}

/// How the player is doing, for `deskreel report` and for the tests.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub seconds: f64,
    /// Processor time used so far.
    pub processor_seconds: f64,
    /// Memory that is this process's own share, in KiB.
    pub memory_kib: u64,
    pub open_files: usize,
    pub films: Vec<FilmReport>,
    pub monitors: Vec<MonitorReport>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FilmReport {
    pub file: PathBuf,
    /// The decoder and the way its pictures take.
    pub way: String,
    /// "playing", "held" or "let go".
    pub state: String,
    /// Pictures that should have come since the film last began or went on, and those that came.
    pub due: u64,
    pub came: u64,
    /// The longest wait between two pictures while playing, in milliseconds.
    pub longest_gap_ms: f64,
    pub pace_ms: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MonitorReport {
    pub name: String,
    pub hidden: bool,
    /// Pictures handed to the desktop, and what the compositor says became of them.
    pub handed: u64,
    pub shown: u64,
    pub dropped: u64,
    pub longest_gap_ms: f64,
}

/// What `deskreel-player --check FILE` finds out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Check {
    Good {
        width: u32,
        height: u32,
        way: String,
    },
    /// In words for the user, with what to do about it.
    Bad {
        words: String,
    },
}

/// What `deskreel-player --monitors` prints.
pub type Monitors = Vec<Monitor>;

pub fn to_line<T: Serialize>(message: &T) -> String {
    // these types hold nothing JSON cannot: only a path that is not Unicode can fail here, and
    // those are refused when they are chosen
    let mut line = serde_json::to_string(message).unwrap_or_else(|_| "null".into());
    line.push('\n');
    line
}

/// Read a line; `None` for one that an older or newer part does not know. It is skipped, so that
/// the parts can learn new words one at a time.
pub fn from_line<'a, T: Deserialize<'a>>(line: &'a str) -> Option<T> {
    serde_json::from_str(line.trim()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_survive_the_pipe_and_stay_on_one_line() {
        let job = Job {
            desk: Desk::Layer {
                everywhere: Some(Wallpaper { file: "/a\nfilm.mp4".into(), fit: Fit::Fit }),
                monitors: vec![(
                    MonitorName { name: "DP-1".into(), description: "x".into() },
                    Wallpaper { file: "/b".into(), fit: Fit::Fill },
                )],
            },
            software: true,
        };
        let line = to_line(&job);
        assert_eq!(line.matches('\n').count(), 1);
        assert_eq!(from_line::<Job>(&line), Some(job));
        let said = FromPlayer::Stream { monitor: "DP-1".into(), node: 7, serial: 99, width: 1920, height: 1080 };
        assert_eq!(from_line(&to_line(&said)), Some(said));
    }

    #[test]
    fn an_unknown_word_is_skipped() {
        assert_eq!(from_line::<ToPlayer>(r#"{"dance":true}"#), None);
        assert_eq!(from_line::<ToPlayer>("\"report\""), Some(ToPlayer::Report));
    }
}
