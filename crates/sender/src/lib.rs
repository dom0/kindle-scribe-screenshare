//! Kindle-side sending pipeline: copy the screen into RAM, diff it in tiles,
//! send the changed tiles. Pure Rust, shared by the fake Kindle and the daemon.

mod frame;
mod region;
mod tiles;

pub use frame::Frame;
pub use region::{Rect, Region};
pub use tiles::{TileDiffer, align_to_tiles};
mod session;

pub use session::{
    Commands, FrameSource, RunConfig, Session, run, spawn_client_watchdog, spawn_command_reader, take_ping_echo,
};
