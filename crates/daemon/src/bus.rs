//! The control interface, `io.github.Techlm77.DeskReel1` on the session bus.
//!
//! The window, the command line and Plasma's wallpaper all use it, and nothing else. It may only
//! grow: an older wallpaper must go on working with a newer service.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Sender;

use deskreel_core::files;
use deskreel_core::message::{Check, from_line};
use deskreel_core::monitor::Monitor;
use deskreel_core::names::PLAYER_PROGRAM;
use deskreel_core::wallpaper::{Fit, Wallpaper};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::{fdo, interface};

use crate::events::{Answer, Event, PlasmaWish, Reply};

pub struct Control {
    events: Sender<Event>,
}

impl Control {
    pub fn new(events: Sender<Event>) -> Self {
        Control { events }
    }

    /// Hand a question to the service and wait for its answer, without holding up the bus.
    /// `event` runs on a thread of its own, because it may have to look at a file or a monitor.
    async fn ask<T: Send + 'static>(
        &self,
        event: impl FnOnce(Reply<T>) -> Result<Event, (Reply<T>, String)> + Send + 'static,
    ) -> fdo::Result<T> {
        let (reply, answer) = Reply::new();
        let events = self.events.clone();
        std::thread::spawn(move || match event(reply) {
            Ok(event) => drop(events.send(event)),
            Err((reply, words)) => reply.send(Err(words)),
        });
        match answer.recv().await {
            Ok(answer) => answer.map_err(fdo::Error::Failed),
            Err(_) => Err(fdo::Error::Failed("DeskReel is just stopping.".into())),
        }
    }
}

#[interface(name = "io.github.Techlm77.DeskReel1")]
impl Control {
    /// Show `file` on a monitor, or on all of them when `monitor` is empty. `fit` is "fill",
    /// "fit" or "stretch".
    async fn set(&self, file: String, monitor: String, fit: String) -> fdo::Result<()> {
        self.ask(move |reply| match choice(&file, &monitor, &fit) {
            Ok((wallpaper, monitor, monitors)) => Ok(Event::Choose { wallpaper, monitor, monitors, reply }),
            Err(words) => Err((reply, words)),
        })
        .await
    }

    /// Take a monitor's own choice back, or every choice when `monitor` is empty.
    async fn clear(&self, monitor: String) -> fdo::Result<()> {
        self.ask(move |reply| {
            let monitors = monitors().unwrap_or_default();
            Ok(Event::Forget { monitor: Some(monitor).filter(|m| !m.is_empty()), monitors, reply })
        })
        .await
    }

    async fn pause(&self) -> fdo::Result<()> {
        self.ask(|reply| Ok(Event::Pause { paused: true, reply })).await
    }

    async fn resume(&self) -> fdo::Result<()> {
        self.ask(|reply| Ok(Event::Pause { paused: false, reply })).await
    }

    /// Show again what was chosen before `Stop`.
    async fn start(&self) -> fdo::Result<()> {
        self.ask(|reply| Ok(Event::Start { monitors: monitors().unwrap_or_default(), reply })).await
    }

    /// End the wallpaper and bring the desktop's own back. The choices are kept.
    async fn stop(&self) -> fdo::Result<()> {
        self.ask(|reply| Ok(Event::Stop { reply })).await
    }

    /// Like `Stop`, and delete everything DeskReel has written for this user.
    async fn remove(&self) -> fdo::Result<()> {
        self.ask(|reply| Ok(Event::Remove { reply })).await
    }

    async fn start_at_login(&self, wanted: bool) -> fdo::Result<()> {
        self.ask(move |reply| Ok(Event::StartAtLogin { wanted, reply })).await
    }

    /// Everything the window shows, as JSON (`deskreel_core::status::Status`).
    async fn status(&self) -> fdo::Result<String> {
        let status = self.ask(|reply| Ok(Event::Status { monitors: monitors().unwrap_or_default(), reply })).await?;
        serde_json::to_string(&status).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// How the player is doing, as JSON (`deskreel_core::message::Report`).
    async fn report(&self) -> fdo::Result<String> {
        let report = self.ask(|reply| Ok(Event::Report { reply })).await?;
        serde_json::to_string(&report).map_err(|e| fdo::Error::Failed(e.to_string()))
    }

    /// For Plasma's wallpaper: this monitor, of this many real pixels, wants this file. Answers
    /// with the picture that was there before DeskReel; where the film's pictures are comes with
    /// the signal `Show`.
    async fn attach(
        &self,
        monitor: String,
        width: i32,
        height: i32,
        file: String,
        fit: String,
        #[zbus(header)] header: Header<'_>,
    ) -> fdo::Result<String> {
        let owner = owner(&header);
        self.ask(move |reply| {
            let screen = PlasmaWish {
                monitor,
                width: width.max(1) as u32,
                height: height.max(1) as u32,
                file: plain_path(&file),
                fit: fit.parse().unwrap_or_default(),
            };
            Ok(Event::Attach { screen, owner, monitors: monitors().unwrap_or_default(), reply })
        })
        .await
    }

    async fn detach(&self, monitor: String, #[zbus(header)] header: Header<'_>) {
        let _ = self.events.send(Event::Detach { monitor, owner: owner(&header) });
    }

    /// For Plasma's wallpaper: windows cover it, or do not any more.
    async fn set_hidden(&self, monitor: String, hidden: bool, #[zbus(header)] header: Header<'_>) {
        let _ = self.events.send(Event::Hidden { monitor, owner: owner(&header), hidden });
    }

    /// To Plasma's wallpaper: `what` is "film", "picture" or "nothing".
    #[zbus(signal)]
    pub async fn show(
        emitter: &SignalEmitter<'_>,
        monitor: &str,
        what: &str,
        node: u32,
        width: u32,
        height: u32,
    ) -> zbus::Result<()>;

    /// Something in `Status` is different.
    #[zbus(signal)]
    pub async fn changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

fn owner(header: &Header<'_>) -> String {
    header.sender().map(ToString::to_string).unwrap_or_default()
}

/// Plasma's file dialogs give addresses, people give paths.
fn plain_path(file: &str) -> PathBuf {
    PathBuf::from(file.strip_prefix("file://").unwrap_or(file))
}

/// Look at what the user wants before anything is changed.
fn choice(file: &str, monitor: &str, fit: &str) -> Answer<(Wallpaper, Option<String>, Vec<Monitor>)> {
    let fit: Fit = if fit.is_empty() { Fit::default() } else { fit.parse()? };
    let file = plain_path(file);
    if !file.is_absolute() {
        return Err("The file has to be given with its whole path.".into());
    }
    // a pipe or a device could be read for ever
    if std::fs::metadata(&file).is_ok_and(|about| !about.is_file() && !about.is_dir()) {
        return Err(format!("{} is not an ordinary file.", file.display()));
    }
    check(&file)?;
    let monitors = monitors()?;
    if !monitor.is_empty() && !monitors.iter().any(|m| m.name == monitor) {
        let names: Vec<_> = monitors.iter().map(|m| m.name.as_str()).collect();
        return Err(format!("There is no monitor called “{monitor}”. There is: {}.", names.join(", ")));
    }
    Ok((Wallpaper { file, fit }, Some(monitor.to_owned()).filter(|m| !m.is_empty()), monitors))
}

/// The player looks into the file, as it has all that is needed for that. If it crashes over it,
/// only that is lost.
fn check(file: &Path) -> Answer<()> {
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let output = Command::new(files::program(PLAYER_PROGRAM)).arg("--check").arg(file).output().map_err(no_player)?;
    match from_line::<Check>(&String::from_utf8_lossy(&output.stdout)) {
        Some(Check::Good { .. }) => Ok(()),
        Some(Check::Bad { words }) => Err(format!("“{name}” cannot be shown. {words}")),
        None => Err(format!("“{name}” cannot be shown. DeskReel stopped working while it looked at it.")),
    }
}

/// All monitors, from left to right.
pub fn monitors() -> Answer<Vec<Monitor>> {
    let output = Command::new(files::program(PLAYER_PROGRAM)).arg("--monitors").output().map_err(no_player)?;
    from_line(&String::from_utf8_lossy(&output.stdout)).ok_or_else(|| {
        let words = String::from_utf8_lossy(&output.stderr);
        let words = words.trim().rsplit("ERROR ").next().unwrap_or_default();
        words.split_once(": ").map_or(words, |(_, w)| w).trim().to_owned()
    })
}

fn no_player(error: std::io::Error) -> String {
    format!("DeskReel's player cannot be started ({error}). Please install DeskReel again.")
}
