//! The way to the service: start it when it is not there, ask, and hand back its words.

use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;

use deskreel_core::files;
use deskreel_core::names::{APP_ID, SERVICE_PROGRAM};
use deskreel_core::status::Status;
use zbus::Connection;
use zbus::fdo::DBusProxy;

#[zbus::proxy(
    interface = "io.github.Techlm77.DeskReel1",
    default_service = "io.github.Techlm77.DeskReel",
    default_path = "/io/github/Techlm77/DeskReel",
    gen_blocking = false
)]
pub trait Control {
    fn set(&self, file: &str, monitor: &str, fit: &str) -> zbus::Result<()>;
    fn clear(&self, monitor: &str) -> zbus::Result<()>;
    fn pause(&self) -> zbus::Result<()>;
    fn resume(&self) -> zbus::Result<()>;
    fn start(&self) -> zbus::Result<()>;
    fn stop(&self) -> zbus::Result<()>;
    fn remove(&self) -> zbus::Result<()>;
    fn start_at_login(&self, wanted: bool) -> zbus::Result<()>;
    fn status(&self) -> zbus::Result<String>;
    fn report(&self) -> zbus::Result<String>;
    #[zbus(signal)]
    fn changed(&self) -> zbus::Result<()>;
}

/// How long a program on the same computer may take to appear.
const APPEARS: Duration = Duration::from_secs(5);

/// The session bus. The words are for the user, as everywhere here.
pub async fn connect() -> Result<Connection, String> {
    Connection::session()
        .await
        .map_err(|_| "DeskReel needs a desktop session: there is no session bus here.".to_owned())
}

/// The service, started first if need be. So it never matters whether anything is running yet.
pub async fn control(connection: &Connection) -> Result<ControlProxy<'static>, String> {
    if !is_there(connection).await {
        start_program()?;
        let step = Duration::from_millis(30);
        let mut left = APPEARS;
        while !is_there(connection).await {
            if left.is_zero() {
                return Err("DeskReel's service does not start. “deskreeld” in a terminal shows why.".into());
            }
            async_io::Timer::after(step).await;
            left = left.saturating_sub(step);
        }
    }
    ControlProxy::new(connection).await.map_err(words)
}

pub async fn is_there(connection: &Connection) -> bool {
    let Ok(bus) = DBusProxy::new(connection).await else { return false };
    let Ok(name) = APP_ID.try_into() else { return false };
    bus.name_has_owner(name).await.unwrap_or(false)
}

pub async fn status(control: &ControlProxy<'_>) -> Result<Status, String> {
    let text = control.status().await.map_err(words)?;
    serde_json::from_str(&text)
        .map_err(|e| format!("The service is of another version ({e}). Please log out and in again."))
}

/// Start the service so that it stays when this program ends, and the terminal it came from too.
fn start_program() -> Result<(), String> {
    let mut command = Command::new(files::program(SERVICE_PROGRAM));
    command.stdin(Stdio::null()).stdout(Stdio::null());
    if std::env::var_os("DESKREEL_LOG").is_none() {
        command.stderr(Stdio::null());
    }
    // SAFETY: `setsid` is one of the few things that are allowed between fork and exec
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command
        .spawn()
        .map(drop)
        .map_err(|e| format!("DeskReel's service cannot be started ({e}). Please install DeskReel again."))
}

/// The service's own words, without what the bus puts around them.
pub fn words(error: zbus::Error) -> String {
    match error {
        zbus::Error::MethodError(_, Some(words), _) => words,
        zbus::Error::FDO(error) => match *error {
            zbus::fdo::Error::Failed(words) => words,
            zbus::fdo::Error::NoReply(_) => {
                "DeskReel's service has stopped while it was working. Please try again.".into()
            }
            other => other.to_string(),
        },
        zbus::Error::InputOutput(_) => "The connection to the desktop session has broken.".into(),
        other => other.to_string(),
    }
}
