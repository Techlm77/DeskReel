//! What every part of DeskReel shares: plain data and rules.
//!
//! Nothing here talks to a compositor, a graphics card or the network, so the tests of this crate
//! run anywhere in a second. `tests/architecture.rs` keeps it that way.

pub mod files;
pub mod fit;
pub mod message;
pub mod monitor;
pub mod names;
pub mod pause;
pub mod restart;
pub mod settings;
pub mod status;
pub mod timeline;
pub mod wallpaper;
