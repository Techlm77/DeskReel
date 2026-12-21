//! DeskReel's service. It is small and always there while a wallpaper is wanted: it keeps the
//! choices, starts and watches the player, and is the one thing everybody talks to.
//!
//! Everything happens on one thread, one event after the other. The other threads only wait for
//! something (the bus, a player, the lock screen) and pass it on.

mod bus;
mod events;
mod host;
mod login;
mod package;
mod plasma;
mod players;
mod service;
mod watch;

use std::sync::mpsc;

use anyhow::{Context, Result};
use deskreel_core::{files, names};

fn main() -> std::process::ExitCode {
    let filter = tracing_subscriber::EnvFilter::try_from_env("DESKREEL_LOG").unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).with_writer(std::io::stderr).without_time().init();
    match run() {
        Ok(()) => 0.into(),
        Err(e) => {
            tracing::error!("{e:#}");
            1.into()
        }
    }
}

fn run() -> Result<()> {
    let at_login = std::env::args().any(|a| a == "--login");
    let (events, heard) = mpsc::channel();
    let connection = zbus::blocking::Connection::session().context("There is no session bus.")?;
    connection.object_server().at(names::OBJECT_PATH, bus::Control::new(events.clone()))?;
    let flags = zbus::fdo::RequestNameFlags::DoNotQueue;
    match connection.request_name_with_flags(names::APP_ID, flags.into()) {
        Ok(_) => {}
        Err(zbus::Error::NameTaken) => {
            tracing::info!("DeskReel's service is running already");
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    }
    watch::start(&connection, &events);
    let host = host::Host::new(connection, events, files::settings_file());
    host.run(&heard, at_login);
    Ok(())
}
