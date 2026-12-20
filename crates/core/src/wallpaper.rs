//! A wallpaper: a file, and how it fills the monitor.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// How a picture of one shape fills a monitor of another.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// Cover the whole monitor and cut off what is too much.
    #[default]
    Fill,
    /// Show the whole picture, with black bars where it does not reach.
    Fit,
    /// Cover the whole monitor by changing the picture's shape.
    Stretch,
}

impl Fit {
    pub const ALL: [Fit; 3] = [Fit::Fill, Fit::Fit, Fit::Stretch];
}

impl fmt::Display for Fit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Fit::Fill => "fill",
            Fit::Fit => "fit",
            Fit::Stretch => "stretch",
        })
    }
}

impl FromStr for Fit {
    type Err = String;

    fn from_str(word: &str) -> Result<Self, String> {
        Fit::ALL
            .into_iter()
            .find(|fit| fit.to_string() == word.to_lowercase())
            .ok_or_else(|| format!("“{word}” is not a way to fit a wallpaper. Use fill, fit or stretch."))
    }
}

/// What a monitor shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wallpaper {
    pub file: PathBuf,
    #[serde(default)]
    pub fit: Fit,
}

/// A still picture needs no player for long; a film does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Picture,
    Film,
}

/// The endings the window offers when it asks for a file. Others may still play: the player looks
/// into the file, it does not trust the name.
pub const PICTURE_ENDINGS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "bmp", "tiff"];
pub const FILM_ENDINGS: [&str; 9] = ["mp4", "m4v", "mov", "mkv", "webm", "avi", "ts", "ogv", "gif"];

/// Tell pictures from films by the first bytes. Names lie ("wallpaper.mp4" that is a picture), and
/// a wrong guess would end in an error nobody understands.
pub fn kind_of_bytes(start: &[u8]) -> Kind {
    let riff_webp = start.len() >= 16 && start.starts_with(b"RIFF") && &start[8..12] == b"WEBP";
    let picture = start.starts_with(b"\xff\xd8\xff")
        || start.starts_with(b"\x89PNG\r\n\x1a\n")
        || start.starts_with(b"II*\0")
        || start.starts_with(b"MM\0*")
        || (start.starts_with(b"BM") && start.len() > 14)
        || riff_webp;
    if picture { Kind::Picture } else { Kind::Film }
}

/// [`kind_of_bytes`] for a file on disk.
pub fn kind_of_file(file: &Path) -> std::io::Result<Kind> {
    use std::io::Read;
    let mut start = Vec::new();
    std::fs::File::open(file)?.take(64).read_to_end(&mut start)?;
    Ok(kind_of_bytes(&start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_to_fit_can_be_written_and_read_again() {
        for fit in Fit::ALL {
            assert_eq!(fit.to_string().parse::<Fit>().unwrap(), fit);
        }
        assert!("zoom".parse::<Fit>().unwrap_err().contains("fill, fit or stretch"));
    }

    #[test]
    fn a_file_is_known_by_its_content_and_not_by_its_name() {
        assert_eq!(kind_of_bytes(b"\xff\xd8\xff\xe0aaaaaaaaaaaa"), Kind::Picture);
        assert_eq!(kind_of_bytes(b"\x89PNG\r\n\x1a\n0000"), Kind::Picture);
        assert_eq!(kind_of_bytes(b"RIFF\0\0\0\0WEBPVP8 "), Kind::Picture);
        assert_eq!(kind_of_bytes(b"RIFF\0\0\0\0AVI LIST"), Kind::Film);
        assert_eq!(kind_of_bytes(b"\0\0\0 ftypisom\0\0\0\0"), Kind::Film);
        assert_eq!(kind_of_bytes(b""), Kind::Film);
    }
}
