//! From a file to pictures: read it, decode it, and never come to an end.
//!
//! Nothing here knows about a desktop. What comes out is a [`Frame`]: a picture that stays on the
//! graphics card where it can, and in shared memory where it cannot.

mod decoders;
mod frame;
mod pipeline;
mod reader;

pub use decoders::{Needs, Route, Way, missing_decoder, ways};
pub use frame::{Frame, Layout, Memory, XRGB};
pub use pipeline::{Order, Playing, Said};
pub use reader::{Film, Turn};
