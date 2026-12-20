//! What the service tells the window and the command line, as one JSON text over D-Bus. A text and
//! not a D-Bus structure, because it has to be able to grow without breaking anyone.

use serde::{Deserialize, Serialize};

use crate::monitor::Monitor;
use crate::wallpaper::Wallpaper;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Nothing is chosen.
    #[default]
    Nothing,
    Playing,
    Paused,
    /// Chosen, but it cannot be shown; `words` says why.
    Trouble,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    /// The wallpaper has arrived on the monitors, so that a command can wait for it.
    #[serde(default)]
    pub up: bool,
    /// For the user, when there is something to say.
    #[serde(default)]
    pub words: String,
    /// Plasma keeps the wallpaper and starts DeskReel by itself.
    #[serde(default)]
    pub plasma: bool,
    #[serde(default)]
    pub starts_at_login: bool,
    /// Something was chosen earlier and can be shown again.
    #[serde(default)]
    pub can_start: bool,
    #[serde(default)]
    pub monitors: Vec<MonitorStatus>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MonitorStatus {
    pub monitor: Monitor,
    #[serde(default)]
    pub wallpaper: Option<Wallpaper>,
}
