//! Who may use what. The rules keep the service tiny, the player free of toolkits and a crash in
//! a graphics driver inside one process; DESIGN.md gives the reasons. They are read from the
//! manifests and the sources, so that breaking one is noticed here and not years later.

use std::path::{Path, PathBuf};

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The names under `[dependencies]` of a crate.
fn uses(name: &str) -> Vec<String> {
    let text = std::fs::read_to_string(crates().join(name).join("Cargo.toml")).unwrap();
    let list = text.split("[dependencies]").nth(1).unwrap().split("\n[").next().unwrap();
    let names = list.lines().filter_map(|l| l.split_once('=')).map(|(n, _)| n.trim().to_owned());
    names.filter(|n| !n.starts_with('#')).collect()
}

fn sources(folder: &Path) -> Vec<PathBuf> {
    let mut list = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            list.extend(sources(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            list.push(path);
        }
    }
    list
}

#[test]
fn the_core_is_plain_data_and_rules() {
    assert_eq!(uses("core"), ["serde", "serde_json", "toml"]);
}

#[test]
fn the_service_knows_no_pictures_and_no_widgets() {
    for name in uses("daemon") {
        let heavy = ["gst", "gtk", "adw", "wayland", "pipewire", "image"].iter().any(|h| name.starts_with(h));
        assert!(!heavy, "the service uses {name}");
    }
}

#[test]
fn the_player_knows_no_widgets_and_no_bus() {
    let names = uses("player");
    assert!(!names.iter().any(|n| ["gtk", "adw", "zbus"].contains(&n.as_str())), "{names:?}");
}

#[test]
fn the_window_only_talks_to_the_service() {
    let names = uses("app");
    assert!(!names.iter().any(|n| n.starts_with("gst") || n.starts_with("wayland") || n == "pipewire"), "{names:?}");
}

#[test]
fn no_part_uses_another_parts_insides() {
    for name in ["core", "player", "daemon", "app"] {
        let others: Vec<_> = uses(name).into_iter().filter(|n| n.starts_with("deskreel")).collect();
        assert_eq!(others, if name == "core" { vec![] } else { vec!["deskreel-core"] }, "{name}");
    }
}

/// Films know nothing of desktops, except the plain description they give of themselves.
#[test]
fn films_do_not_know_where_they_are_shown() {
    for file in sources(&crates().join("player/src/film")) {
        let text = std::fs::read_to_string(&file).unwrap();
        for line in text.lines().filter(|l| l.contains("crate::desk") || l.contains("crate::wayland")) {
            assert!(line.contains("crate::desk::{Colours, Look, Matrix}"), "{}: {line}", file.display());
        }
    }
}

#[test]
fn every_module_says_what_it_is_for_and_stays_readable() {
    for name in ["core", "player", "daemon", "app"] {
        for file in sources(&crates().join(name).join("src")) {
            let text = std::fs::read_to_string(&file).unwrap();
            assert!(text.starts_with("//!"), "{} does not say what it is for", file.display());
            assert!(text.lines().count() <= 600, "{} is too long to read", file.display());
        }
    }
}
