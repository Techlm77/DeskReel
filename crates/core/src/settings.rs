//! What the user chose, kept in one small file.
//!
//! On Plasma the wallpaper itself is kept by Plasma, like any other; this file serves every other
//! desktop and whatever is not a wallpaper.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::files;
use crate::monitor::{Monitor, MonitorName, choice_for};
use crate::wallpaper::Wallpaper;

/// Raised only when an older DeskReel could not read the file any more.
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub version: u32,
    /// The wallpaper is wanted. "Stop" turns this off and keeps the choices.
    #[serde(default = "yes")]
    pub on: bool,
    #[serde(default)]
    pub paused: bool,
    /// Shown on every monitor that has no choice of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub everywhere: Option<Wallpaper>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monitor: Vec<MonitorChoice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorChoice {
    #[serde(flatten)]
    pub monitor: MonitorName,
    pub wallpaper: Wallpaper,
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings { version: VERSION, on: true, paused: false, everywhere: None, monitor: Vec::new() }
    }
}

impl Settings {
    /// Read the file. No file is a first start, not an error. A file that cannot be understood is
    /// put aside rather than overwritten: it may hold somebody's careful choices.
    pub fn load(file: &Path) -> (Settings, Option<String>) {
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return (Settings::default(), None),
            Err(e) => return (Settings::default(), Some(format!("The settings could not be read: {e}."))),
        };
        match toml::from_str::<Settings>(&text) {
            Ok(settings) if settings.version <= VERSION => (settings, None),
            _ => {
                let aside = file.with_extension("toml.unreadable");
                let _ = std::fs::rename(file, &aside);
                let words = format!("The settings could not be understood. They are kept in {}.", aside.display());
                (Settings::default(), Some(words))
            }
        }
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        let text = toml::to_string(self).map_err(io::Error::other)?;
        files::write_whole(file, text.as_bytes())
    }

    /// Nothing to show anywhere.
    pub fn is_empty(&self) -> bool {
        self.everywhere.is_none() && self.monitor.is_empty()
    }

    /// Choose a wallpaper for one monitor, or for all of them. "All" means all: a monitor's own
    /// choice from earlier would otherwise look as if the button did nothing.
    pub fn choose(&mut self, monitor: Option<MonitorName>, wallpaper: Wallpaper) {
        self.on = true;
        match monitor {
            None => {
                self.everywhere = Some(wallpaper);
                self.monitor.clear();
            }
            Some(monitor) => {
                self.monitor.retain(|c| c.monitor != monitor);
                self.monitor.push(MonitorChoice { monitor, wallpaper });
            }
        }
    }

    /// Take a choice back: a monitor's own, or every one.
    pub fn forget(&mut self, monitor: Option<&MonitorName>) {
        match monitor {
            None => {
                self.everywhere = None;
                self.monitor.clear();
            }
            Some(name) => self.monitor.retain(|c| c.monitor != *name),
        }
    }

    /// What this monitor shows.
    pub fn wallpaper_for(&self, monitor: &Monitor, all: &[Monitor]) -> Option<&Wallpaper> {
        choice_for(monitor, all, &self.monitor, |c| &c.monitor).map(|c| &c.wallpaper).or(self.everywhere.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::Folder;
    use crate::wallpaper::Fit;

    fn wallpaper(file: &str) -> Wallpaper {
        Wallpaper { file: file.into(), fit: Fit::Fill }
    }

    fn name(plug: &str) -> MonitorName {
        MonitorName { name: plug.into(), description: String::new() }
    }

    #[test]
    fn the_first_start_needs_no_file() {
        let folder = Folder::new("first-start");
        assert_eq!(Settings::load(&folder.0.join("settings.toml")), (Settings::default(), None));
        assert!(Settings::default().is_empty());
    }

    #[test]
    fn what_is_saved_is_read_again() {
        let folder = Folder::new("saved");
        let file = folder.0.join("deep/down/settings.toml");
        let mut settings = Settings::default();
        settings.choose(None, wallpaper("/a film.mp4"));
        settings.choose(Some(name("DP-1")), Wallpaper { file: "/b.png".into(), fit: Fit::Stretch });
        settings.save(&file).unwrap();
        assert_eq!(Settings::load(&file), (settings, None));
    }

    #[test]
    fn a_broken_file_is_kept_aside_and_said_so() {
        let folder = Folder::new("broken");
        let file = folder.0.join("settings.toml");
        std::fs::write(&file, "paused = perhaps").unwrap();
        let (settings, words) = Settings::load(&file);
        assert_eq!(settings, Settings::default());
        assert!(words.unwrap().contains("settings.toml.unreadable"));
        assert_eq!(std::fs::read_to_string(folder.0.join("settings.toml.unreadable")).unwrap(), "paused = perhaps");
    }

    #[test]
    fn a_file_from_a_newer_version_is_not_guessed_at() {
        let folder = Folder::new("newer");
        let file = folder.0.join("settings.toml");
        std::fs::write(&file, "version = 99").unwrap();
        assert!(Settings::load(&file).1.is_some());
    }

    #[test]
    fn choosing_for_all_replaces_what_single_monitors_had() {
        let mut settings = Settings::default();
        settings.choose(Some(name("DP-1")), wallpaper("/one.mp4"));
        settings.choose(None, wallpaper("/all.mp4"));
        let monitor = Monitor { name: "DP-1".into(), ..Default::default() };
        assert_eq!(settings.wallpaper_for(&monitor, &[]), Some(&wallpaper("/all.mp4")));
    }

    #[test]
    fn a_monitor_without_a_choice_shows_what_is_chosen_for_all() {
        let mut settings = Settings::default();
        settings.choose(None, wallpaper("/all.mp4"));
        settings.choose(Some(name("DP-1")), wallpaper("/one.mp4"));
        let (one, two) = (
            Monitor { name: "DP-1".into(), ..Default::default() },
            Monitor { name: "DP-2".into(), ..Default::default() },
        );
        assert_eq!(settings.wallpaper_for(&one, &[]), Some(&wallpaper("/one.mp4")));
        assert_eq!(settings.wallpaper_for(&two, &[]), Some(&wallpaper("/all.mp4")));
        settings.forget(Some(&name("DP-1")));
        assert_eq!(settings.wallpaper_for(&one, &[]), Some(&wallpaper("/all.mp4")));
        settings.forget(None);
        assert!(settings.is_empty());
    }
}
