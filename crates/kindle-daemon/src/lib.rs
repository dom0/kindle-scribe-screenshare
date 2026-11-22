//! Kindle-side daemon: reads the pen and the framebuffer, sends tiles.

pub mod mapping;
pub mod pen;
pub mod fb;
pub mod scheduler;
pub mod daemon;
pub mod device;
pub mod battery;
pub mod sysstats;
