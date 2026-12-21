//! Start at login: one file in the user's autostart folder, which is there or is not.

use std::io;
use std::path::Path;

use deskreel_core::files;

pub fn starts() -> bool {
    files::autostart_file().is_file()
}

pub fn set(wanted: bool, program: &Path) -> io::Result<()> {
    let file = files::autostart_file();
    if wanted {
        return files::write_whole(&file, entry(program).as_bytes());
    }
    match std::fs::remove_file(&file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn entry(program: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=DeskReel\nComment=Shows your video wallpaper\nExec={} --login\n\
         NoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
        quoted(&program.to_string_lossy())
    )
}

/// As the desktop entry specification wants a program's path: in quotes, with four characters
/// escaped for it, and the escapes escaped for the file itself.
pub fn quoted(path: &str) -> String {
    let mut text = String::from("\"");
    for c in path.chars() {
        match c {
            '\\' => text.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                text.push_str("\\\\");
                text.push(c);
            }
            '%' => text.push_str("%%"),
            _ => text.push(c),
        }
    }
    text.push('"');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_with_a_space_still_starts() {
        let text = entry(Path::new("/home/a b/deskreeld"));
        assert!(text.contains("Exec=\"/home/a b/deskreeld\" --login\n"), "{text}");
        assert_eq!(quoted("/a$b%c"), "\"/a\\\\$b%%c\"");
    }
}
