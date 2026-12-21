//! The Plasma wallpaper's files. They are kept inside this program, so that the two always match,
//! and are put into the user's own folder only when no package of the system brought them.

use std::io;
use std::path::{Path, PathBuf};

use deskreel_core::{files, names};

macro_rules! package_files {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../../../desktops/kde/package/", $name)))),*]
    };
}

const FILES: &[(&str, &str)] = package_files![
    "metadata.json",
    "contents/config/main.xml",
    "contents/code/cover.js",
    "contents/ui/config.qml",
    "contents/ui/Film.qml",
    "contents/ui/main.qml",
    "contents/ui/Service.qml",
    "contents/ui/Windows.qml",
];

fn system_has_it() -> bool {
    let folders = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    folders
        .split(':')
        .any(|folder| Path::new(folder).join("plasma/wallpapers").join(names::APP_ID).join("metadata.json").is_file())
}

/// Make sure that Plasma can find the wallpaper, and that the bus can start the service for it.
pub fn install(program: &Path) -> io::Result<()> {
    if !system_has_it() {
        write_into(&files::plasma_package())?;
        let service = format!("[D-BUS Service]\nName={}\nExec={}\n", names::APP_ID, program.display());
        let file = files::bus_service_file();
        if std::fs::read_to_string(&file).ok().as_deref() != Some(&service) {
            files::write_whole(&file, service.as_bytes())?;
        }
    }
    Ok(())
}

fn write_into(folder: &Path) -> io::Result<()> {
    for (name, content) in FILES {
        let file = folder.join(name);
        if std::fs::read(&file).ok().as_deref() != Some(content.as_bytes()) {
            files::write_whole(&file, content.as_bytes())?;
        }
    }
    Ok(())
}

/// Take everything away that `install` has written.
pub fn remove() -> Vec<PathBuf> {
    let (package, service) = (files::plasma_package(), files::bus_service_file());
    let mut gone = Vec::new();
    if std::fs::remove_dir_all(&package).is_ok() {
        gone.push(package);
    }
    if std::fs::remove_file(&service).is_ok() {
        gone.push(service);
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_of_the_package_is_in_the_program() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktops/kde/package");
        let mut there = Vec::new();
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    there.push(path.strip_prefix(&root).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        there.sort();
        let mut known: Vec<_> = FILES.iter().map(|(name, _)| (*name).to_owned()).collect();
        known.sort();
        assert_eq!(there, known);
    }
}
