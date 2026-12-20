//! Where DeskReel keeps its few files, and how it writes them.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::names::APP_ID;

/// A folder of the user, from its XDG variable or from the home folder.
fn folder(variable: &str, below_home: &str) -> PathBuf {
    match std::env::var_os(variable) {
        // the specification: a path that is not absolute is to be ignored
        Some(path) if Path::new(&path).is_absolute() => PathBuf::from(path),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into())).join(below_home),
    }
}

pub fn config() -> PathBuf {
    folder("XDG_CONFIG_HOME", ".config")
}

pub fn data() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share")
}

pub fn state() -> PathBuf {
    folder("XDG_STATE_HOME", ".local/state")
}

pub fn settings_file() -> PathBuf {
    config().join("deskreel/settings.toml")
}

/// The wallpapers Plasma had before DeskReel, so that they can be put back.
pub fn plasma_before_file() -> PathBuf {
    state().join("deskreel/plasma-before.json")
}

/// The one file that makes DeskReel start at login.
pub fn autostart_file() -> PathBuf {
    config().join(format!("autostart/{APP_ID}.desktop"))
}

/// Lets Plasma wake the service when DeskReel is its wallpaper.
pub fn bus_service_file() -> PathBuf {
    data().join(format!("dbus-1/services/{APP_ID}.service"))
}

/// Where a user's own Plasma wallpapers are.
pub fn plasma_package() -> PathBuf {
    data().join(format!("plasma/wallpapers/{APP_ID}"))
}

/// Write a file in one go: a full disk or a power cut leaves the old one, never half a file.
pub fn write_whole(file: &Path, content: &[u8]) -> io::Result<()> {
    let folder = file.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(folder)?;
    let mut name = file.file_name().unwrap_or_default().to_owned();
    name.push(format!(".new-{}", std::process::id()));
    let new = folder.join(name);
    let written = std::fs::File::create(&new).and_then(|mut f| {
        f.write_all(content)?;
        f.sync_all()
    });
    written.and_then(|()| std::fs::rename(&new, file)).inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

/// One of DeskReel's own programs: next to the running one, so that the parts of a build that was
/// never installed find each other, and otherwise wherever the system keeps programs.
pub fn program(name: &str) -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(name)));
    beside.filter(|path| path.is_file()).unwrap_or_else(|| PathBuf::from(name))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder for one test, gone when the test ends.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("deskreel-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn writing_replaces_the_file_and_leaves_nothing_else() {
        let folder = Folder::new("write");
        let file = folder.0.join("a/b.txt");
        write_whole(&file, b"one").unwrap();
        write_whole(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(folder.0.join("a")).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let folder = Folder::new("failed-write");
        let file = folder.0.join("taken");
        std::fs::create_dir_all(file.join("child")).unwrap();
        assert!(write_whole(&file, b"x").is_err());
        assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 1);
    }
}
