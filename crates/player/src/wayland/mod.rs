//! Short questions to the compositor, each over a connection of its own: which graphics card draws
//! the desktop, and which monitors there are.

mod card;
mod monitors;

pub use card::Card;
pub use monitors::{Facts, monitors};
