//! The status shown at the right of the menu bar.

use eframe::egui::Color32;

use crate::connection::Status;

pub const GREEN: Color32 = Color32::from_rgb(0x2E, 0x7D, 0x32);
pub const YELLOW: Color32 = Color32::from_rgb(0xF9, 0xA8, 0x25);
pub const GREY: Color32 = Color32::from_rgb(0x9E, 0x9E, 0x9E);

/// Text and dot colour. No address here: the bar is part of the shared window.
pub fn status_badge(status: &Status, manual_disconnect: bool) -> (&'static str, Color32) {
    match (manual_disconnect, status) {
        (true, _) | (false, Status::Disconnected { .. }) => ("Disconnesso", GREY),
        (false, Status::Connected) => ("Connesso", GREEN),
        (false, Status::Connecting) => ("Connessione…", YELLOW),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn badge_for_each_status() {
        assert_eq!(status_badge(&Status::Connected, false), ("Connesso", GREEN));
        assert_eq!(status_badge(&Status::Connecting, false), ("Connessione…", YELLOW));
        let down = Status::Disconnected { retry_at: Instant::now(), reason: "x".into() };
        assert_eq!(status_badge(&down, false), ("Disconnesso", GREY));
    }

    #[test]
    fn manual_disconnect_shows_disconnected() {
        assert_eq!(status_badge(&Status::Connected, true), ("Disconnesso", GREY));
        assert_eq!(status_badge(&Status::Connecting, true), ("Disconnesso", GREY));
    }
}
