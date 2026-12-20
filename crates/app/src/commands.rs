//! Does what was typed, and returns what is to be printed.

use std::path::Path;
use std::time::Duration;

use deskreel_core::status::{State, Status};

use crate::arguments::Command;
use crate::service::{self, ControlProxy, words};

pub fn run(command: Command) -> Result<String, String> {
    if command == Command::Version {
        return Ok(format!("DeskReel {}\n", env!("CARGO_PKG_VERSION")));
    }
    zbus::block_on(ask(command))
}

async fn ask(command: Command) -> Result<String, String> {
    let connection = service::connect().await?;
    let nothing = |()| String::new();
    if matches!(command, Command::Stop | Command::Pause) && !service::is_there(&connection).await && !plasma() {
        return Ok("DeskReel is not running.\n".into());
    }
    let control = service::control(&connection).await?;
    match command {
        Command::Set { file, monitor, fit } => {
            control.set(&whole_path(&file)?, &monitor, &fit).await.map_err(words)?;
            arrived(&control).await.map(nothing)
        }
        Command::Clear { monitor } => control.clear(&monitor).await.map(nothing).map_err(words),
        Command::Pause => control.pause().await.map(nothing).map_err(words),
        Command::Resume => control.resume().await.map(nothing).map_err(words),
        Command::Start => {
            control.start().await.map_err(words)?;
            arrived(&control).await.map(nothing)
        }
        Command::Stop => control.stop().await.map(nothing).map_err(words),
        Command::Login(wanted) => {
            control.start_at_login(wanted).await.map_err(words)?;
            Ok(if wanted { login_hint() } else { String::new() })
        }
        Command::Status => Ok(describe(&service::status(&control).await?)),
        Command::Monitors => {
            let status = service::status(&control).await?;
            Ok(status.monitors.iter().map(|m| format!("{}\t{}\n", m.monitor.name, m.monitor.description)).collect())
        }
        Command::Report => {
            let text = control.report().await.map_err(words)?;
            Ok(format!("DeskReel {} on {}\n{text}\n", env!("CARGO_PKG_VERSION"), desktop()))
        }
        Command::Remove => {
            control.remove().await.map_err(words)?;
            Ok("Your old wallpaper is back, and everything DeskReel had written for you is deleted.\n".into())
        }
        Command::Window | Command::Help | Command::Version => Ok(String::new()),
    }
}

/// Wait until the wallpaper is there. A file can be perfectly good and the desktop still not take
/// it; whoever typed the command wants to know that now.
async fn arrived(control: &ControlProxy<'_>) -> Result<(), String> {
    for _ in 0..40 {
        let status = service::status(control).await?;
        if status.state == State::Trouble || (status.up && !status.words.is_empty()) {
            return Err(status.words);
        }
        if status.up {
            break;
        }
        async_io::Timer::after(Duration::from_millis(150)).await;
    }
    Ok(())
}

fn desktop() -> String {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "an unknown desktop".into())
}

fn plasma() -> bool {
    desktop().split(':').any(|name| name == "KDE")
}

/// Some compositors do not read the folder where programs to start at login are listed.
fn login_hint() -> String {
    let line = match desktop().to_lowercase().as_str() {
        "sway" => "exec deskreeld --login",
        "hyprland" => "exec-once = deskreeld --login",
        "niri" => "spawn-at-startup \"deskreeld\" \"--login\"",
        _ => return String::new(),
    };
    format!(
        "{} starts programs at login from its own settings. If DeskReel does not start by itself, add this line there:\n  {line}\n",
        desktop()
    )
}

/// The service does not know in which folder this was typed.
fn whole_path(file: &str) -> Result<String, String> {
    let path = std::path::absolute(file).map_err(|e| format!("“{file}” cannot be found: {e}."))?;
    if !path.exists() {
        return Err(format!("There is no file {}.", path.display()));
    }
    path.into_os_string()
        .into_string()
        .map_err(|_| "The file's name cannot be read. Please give it a simpler name.".into())
}

pub fn describe(status: &Status) -> String {
    let mut text = match status.state {
        State::Nothing => "Nothing is shown.\n".to_owned(),
        State::Playing => "Playing.\n".into(),
        State::Paused => "Paused.\n".into(),
        State::Trouble => "Not shown.\n".into(),
    };
    if !status.words.is_empty() {
        text.push_str(&format!("{}\n", status.words));
    }
    for monitor in &status.monitors {
        let what = match &monitor.wallpaper {
            Some(w) => format!("{} ({})", file_name(&w.file), w.fit),
            None => "your own wallpaper".into(),
        };
        text.push_str(&format!("{}: {what}\n", monitor.monitor.name));
    }
    text.push_str(match (status.starts_at_login, status.plasma) {
        (true, true) => "Plasma starts it at login, as it is the wallpaper there.\n",
        (true, false) => "It starts at login.\n",
        (false, _) => "It does not start at login.\n",
    });
    text
}

pub fn file_name(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use deskreel_core::monitor::Monitor;
    use deskreel_core::status::MonitorStatus;
    use deskreel_core::wallpaper::{Fit, Wallpaper};

    #[test]
    fn the_status_reads_like_a_sentence() {
        let monitor = |name: &str, wallpaper| MonitorStatus {
            monitor: Monitor { name: name.into(), ..Default::default() },
            wallpaper,
        };
        let status = Status {
            state: State::Playing,
            monitors: vec![
                monitor("DP-1", Some(Wallpaper { file: "/films/sea.mp4".into(), fit: Fit::Fill })),
                monitor("DP-2", None),
            ],
            ..Status::default()
        };
        assert_eq!(
            describe(&status),
            "Playing.\nDP-1: sea.mp4 (fill)\nDP-2: your own wallpaper\nIt does not start at login.\n"
        );
    }

    #[test]
    fn a_file_that_is_not_there_is_said_before_anything_starts() {
        assert!(whole_path("/nowhere/film.mp4").unwrap_err().contains("/nowhere/film.mp4"));
    }
}
