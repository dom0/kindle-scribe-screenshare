//! Kindle-side sending pipeline: copy the screen into RAM, diff it in tiles,
//! send the changed tiles. Pure Rust, shared by the fake Kindle and the daemon.

mod frame;
mod tiles;

pub use frame::Frame;
pub use tiles::TileDiffer;
mod session;

pub use session::{Commands, FrameSource, RunConfig, Session, run, spawn_command_reader};
