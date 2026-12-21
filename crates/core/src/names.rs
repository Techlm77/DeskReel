//! The names the parts know each other by. They are written down once, here, because a plug-in of
//! one version has to find a service of another.

/// The application's id, its D-Bus name and the id of its Plasma wallpaper.
pub const APP_ID: &str = "io.github.Techlm77.DeskReel";

/// Where the control interface lives on the session bus.
pub const OBJECT_PATH: &str = "/io/github/Techlm77/DeskReel";

/// The control interface. It only ever grows: nothing is renamed or taken away, so that a Plasma
/// wallpaper from an older package goes on working with a newer service.
pub const INTERFACE: &str = "io.github.Techlm77.DeskReel1";

/// The service's and the player's program names, looked for next to whoever starts them.
pub const SERVICE_PROGRAM: &str = "deskreeld";
pub const PLAYER_PROGRAM: &str = "deskreel-player";
