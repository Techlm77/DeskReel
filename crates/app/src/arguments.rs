//! What can be typed after `deskreel`.

use deskreel_core::wallpaper::Fit;

pub const HELP: &str = "\
DeskReel shows videos and pictures as your desktop's background.

  deskreel                      open the window
  deskreel set FILE             show FILE on all monitors
      --monitor NAME            … or only on this one
      --fit fill|fit|stretch    fill the screen (as usual), show all of it, or stretch
  deskreel clear [--monitor NAME]   take the choice back
  deskreel pause, deskreel resume
  deskreel stop                 bring your old wallpaper back; the choice is kept
  deskreel start                show the choice again
  deskreel login on|off         start at login
  deskreel status               what is shown where
  deskreel monitors             the monitors' names
  deskreel report               how the player is doing, for a bug report
  deskreel remove               bring your old wallpaper back and delete everything DeskReel has
                                written for you
";

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Window,
    Help,
    Version,
    Set { file: String, monitor: String, fit: String },
    Clear { monitor: String },
    Pause,
    Resume,
    Stop,
    Start,
    Login(bool),
    Status,
    Monitors,
    Report,
    Remove,
}

pub fn read(words: &[String]) -> Result<Command, String> {
    let Some((first, rest)) = words.split_first() else { return Ok(Command::Window) };
    let mut rest = Rest::read(rest)?;
    let command = match first.as_str() {
        "help" | "--help" | "-h" => Command::Help,
        "version" | "--version" | "-V" => Command::Version,
        "set" => Command::Set {
            file: rest.plain("Which file? Type: deskreel set FILE")?,
            monitor: std::mem::take(&mut rest.monitor),
            fit: std::mem::take(&mut rest.fit),
        },
        "clear" => Command::Clear { monitor: std::mem::take(&mut rest.monitor) },
        "pause" => Command::Pause,
        "resume" | "play" => Command::Resume,
        "stop" => Command::Stop,
        "start" => Command::Start,
        "login" => match rest.plain("Type: deskreel login on, or: deskreel login off")?.as_str() {
            "on" => Command::Login(true),
            "off" => Command::Login(false),
            other => return Err(format!("“{other}” is neither on nor off.")),
        },
        "status" => Command::Status,
        "monitors" => Command::Monitors,
        "report" => Command::Report,
        "remove" => Command::Remove,
        other => return Err(format!("DeskReel does not know “{other}”.")),
    };
    rest.nothing_left()?;
    Ok(command)
}

/// The words after the command.
struct Rest {
    plain: Vec<String>,
    monitor: String,
    fit: String,
}

impl Rest {
    fn read(words: &[String]) -> Result<Self, String> {
        let mut rest = Rest { plain: Vec::new(), monitor: String::new(), fit: String::new() };
        let mut words = words.iter();
        while let Some(word) = words.next() {
            let (name, given) = match word.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value.to_owned())),
                _ => (word.as_str(), None),
            };
            let mut value =
                || given.clone().or_else(|| words.next().cloned()).ok_or(format!("{name} needs a word after it."));
            match name {
                "--monitor" | "-m" => rest.monitor = value()?,
                "--fit" | "-f" => rest.fit = value()?.parse::<Fit>()?.to_string(),
                // everything after it is a file, whatever it looks like
                "--" => rest.plain.extend(words.by_ref().cloned()),
                name if name.starts_with('-') && name.len() > 1 => {
                    return Err(format!("DeskReel does not know “{name}”."));
                }
                _ => rest.plain.push(word.clone()),
            }
        }
        Ok(rest)
    }

    fn plain(&mut self, missing: &str) -> Result<String, String> {
        if self.plain.is_empty() { Err(missing.to_owned()) } else { Ok(self.plain.remove(0)) }
    }

    fn nothing_left(&self) -> Result<(), String> {
        match (self.plain.first(), self.monitor.is_empty() && self.fit.is_empty()) {
            (Some(word), _) => Err(format!("“{word}” is one word too many. A name with spaces needs quotes.")),
            (None, false) => Err("--monitor and --fit do not belong to this command.".into()),
            (None, true) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_line(line: &[&str]) -> Result<Command, String> {
        read(&line.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn nothing_opens_the_window() {
        assert_eq!(read_line(&[]), Ok(Command::Window));
    }

    #[test]
    fn set_takes_its_options_in_any_order() {
        let wanted = Command::Set { file: "a film.mp4".into(), monitor: "DP-1".into(), fit: "stretch".into() };
        assert_eq!(read_line(&["set", "a film.mp4", "--monitor", "DP-1", "--fit", "stretch"]), Ok(wanted.clone()));
        assert_eq!(read_line(&["set", "--fit=Stretch", "-m", "DP-1", "a film.mp4"]), Ok(wanted));
    }

    #[test]
    fn a_file_may_begin_with_a_dash() {
        let wanted = Command::Set { file: "-a.mp4".into(), monitor: String::new(), fit: String::new() };
        assert_eq!(read_line(&["set", "--", "-a.mp4"]), Ok(wanted));
    }

    #[test]
    fn mistakes_are_explained() {
        for (line, part) in [
            (&["set"][..], "Which file"),
            (&["set", "a", "film.mp4"], "quotes"),
            (&["set", "a", "--fit", "zoom"], "fill, fit or stretch"),
            (&["set", "a", "--monitor"], "needs a word"),
            (&["login", "maybe"], "neither on nor off"),
            (&["pause", "--fit", "fit"], "do not belong"),
            (&["dance"], "does not know"),
        ] {
            let words = read_line(line).unwrap_err();
            assert!(words.contains(part), "{line:?}: {words}");
        }
    }

    #[test]
    fn every_command_is_in_the_help() {
        for word in
            ["set", "clear", "pause", "resume", "stop", "start", "login", "status", "monitors", "report", "remove"]
        {
            assert!(HELP.contains(&format!("deskreel {word}")), "{word}");
        }
    }
}
