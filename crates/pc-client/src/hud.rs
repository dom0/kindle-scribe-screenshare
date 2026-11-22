//! The diagnostic HUD (F12): what the viewer measures about the link, and
//! what the Kindle reports in `Stats`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use protocol::{Message, PingEcho, Stats};

/// Points in the kB/s graph: one a second, the last minute.
pub const HISTORY: usize = 60;

/// Shared between the connection thread and the UI.
#[derive(Default)]
pub struct Hud {
    /// Off at every start (F12): it shows in the shared window.
    pub visible: bool,
    /// Last `Stats` from the Kindle; kept, greyed, while disconnected.
    pub kindle: Option<Stats>,
    pub rates: Option<LinkRates>,
    pub rtt: Option<Duration>,
    /// kB/s, oldest first.
    pub history: VecDeque<f32>,
    /// First battery reading of this run of the app, for the session drain.
    pub session_start: Option<(u8, Instant)>,
}

impl Hud {
    /// A new session: the link figures start over, the Kindle's stay.
    pub fn new_session(&mut self) {
        self.rates = None;
        self.rtt = None;
        self.history.clear();
    }

    pub fn push_rates(&mut self, rates: LinkRates) {
        self.rates = Some(rates);
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(rates.kbytes_per_s);
    }
}

/// The link over the last measuring window (about a second).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkRates {
    /// Frames that carried at least one tile.
    pub updates_per_s: f32,
    /// Everything received, 1 kB = 1000 bytes.
    pub kbytes_per_s: f32,
    pub tiles_per_update: Option<f32>,
    /// Raw tile pixels / tile bytes on the wire.
    pub compression: Option<f32>,
}

/// Counts what arrives; `roll` turns it into rates about once a second.
pub struct LinkMeter {
    start: Instant,
    bytes: u64,
    tile_wire: u64,
    tile_raw: u64,
    tiles: u32,
    updates: u32,
    tiles_in_frame: u32,
}

impl LinkMeter {
    pub fn new(now: Instant) -> LinkMeter {
        LinkMeter { start: now, bytes: 0, tile_wire: 0, tile_raw: 0, tiles: 0, updates: 0, tiles_in_frame: 0 }
    }

    /// One message received, `wire_len` bytes with its framing.
    pub fn message(&mut self, msg: &Message, wire_len: usize) {
        self.bytes += wire_len as u64;
        match msg {
            Message::Tile(tile) => {
                self.tile_wire += wire_len as u64;
                self.tile_raw += u64::from(tile.w) * u64::from(tile.h);
                self.tiles += 1;
                self.tiles_in_frame += 1;
            }
            Message::FrameEnd { .. } => {
                if self.tiles_in_frame > 0 {
                    self.updates += 1;
                }
                self.tiles_in_frame = 0;
            }
            _ => {}
        }
    }

    /// The rates since the last roll, once at least a second has passed.
    pub fn roll(&mut self, now: Instant) -> Option<LinkRates> {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed < Duration::from_secs(1) {
            return None;
        }
        let secs = elapsed.as_secs_f32();
        let rates = LinkRates {
            updates_per_s: self.updates as f32 / secs,
            kbytes_per_s: self.bytes as f32 / 1000.0 / secs,
            tiles_per_update: (self.updates > 0).then(|| self.tiles as f32 / self.updates as f32),
            compression: (self.tile_wire > 0).then(|| self.tile_raw as f32 / self.tile_wire as f32),
        };
        *self = LinkMeter { tiles_in_frame: self.tiles_in_frame, ..LinkMeter::new(now) };
        Some(rates)
    }
}

/// Numbers the pings and remembers when the last few left.
#[derive(Default)]
pub struct PingClock {
    next: u32,
    sent: VecDeque<(u32, Instant)>,
}

impl PingClock {
    const KEEP: usize = 8;

    pub fn next(&mut self, now: Instant) -> u32 {
        let seq = self.next;
        self.next = self.next.wrapping_add(1);
        if self.sent.len() == Self::KEEP {
            self.sent.pop_front();
        }
        self.sent.push_back((seq, now));
        seq
    }

    /// Round trip of an echoed ping: time since it left, minus the time the
    /// daemon held it. `None` for a ping no longer remembered.
    pub fn rtt(&mut self, echo: PingEcho, now: Instant) -> Option<Duration> {
        let &(_, sent) = self.sent.iter().find(|(seq, _)| *seq == echo.seq)?;
        let hold = Duration::from_micros(u64::from(echo.hold_us));
        Some(now.saturating_duration_since(sent).saturating_sub(hold))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{Tile, write_message};

    fn wire_len(msg: &Message) -> usize {
        let mut bytes = Vec::new();
        write_message(&mut bytes, msg).unwrap();
        bytes.len()
    }

    #[test]
    fn link_meter_rates_after_one_second() {
        let t0 = Instant::now();
        let mut meter = LinkMeter::new(t0);
        let tile = Message::Tile(Tile { x: 0, y: 0, w: 64, h: 64, pixels: vec![255; 64 * 64] });
        let end = Message::FrameEnd { seq: 0 };
        let mut bytes = 0;
        for _ in 0..2 {
            for _ in 0..3 {
                meter.message(&tile, wire_len(&tile));
                bytes += wire_len(&tile);
            }
            meter.message(&end, wire_len(&end));
            bytes += wire_len(&end);
        }
        meter.message(&end, wire_len(&end)); // a heartbeat: not an update
        bytes += wire_len(&end);
        let rates = meter.roll(t0 + Duration::from_secs(1)).expect("a second passed");
        assert_eq!(rates.updates_per_s, 2.0);
        assert_eq!(rates.tiles_per_update, Some(3.0));
        assert!(rates.compression.is_some_and(|c| c > 10.0), "{rates:?}");
        assert_eq!(rates.kbytes_per_s, bytes as f32 / 1000.0);
        let quiet = meter.roll(t0 + Duration::from_secs(2)).unwrap();
        assert_eq!((quiet.updates_per_s, quiet.tiles_per_update, quiet.compression), (0.0, None, None));
    }

    #[test]
    fn link_meter_waits_a_second() {
        let t0 = Instant::now();
        let mut meter = LinkMeter::new(t0);
        assert_eq!(meter.roll(t0 + Duration::from_millis(500)), None);
    }

    #[test]
    fn ping_clock_rtt_subtracts_hold() {
        let t0 = Instant::now();
        let mut clock = PingClock::default();
        assert_eq!(clock.next(t0), 0);
        assert_eq!(clock.next(t0 + Duration::from_secs(1)), 1);
        let rtt = clock.rtt(PingEcho { seq: 0, hold_us: 5000 }, t0 + Duration::from_millis(40));
        assert_eq!(rtt, Some(Duration::from_millis(35)));
    }

    #[test]
    fn ping_clock_unknown_seq_is_none() {
        let t0 = Instant::now();
        let mut clock = PingClock::default();
        clock.next(t0);
        assert_eq!(clock.rtt(PingEcho { seq: 42, hold_us: 0 }, t0), None);
        // Only the last few pings are remembered.
        for i in 1..20 {
            clock.next(t0 + Duration::from_secs(i));
        }
        assert_eq!(clock.rtt(PingEcho { seq: 0, hold_us: 0 }, t0 + Duration::from_secs(30)), None);
    }

    #[test]
    fn ping_clock_never_negative() {
        let t0 = Instant::now();
        let mut clock = PingClock::default();
        clock.next(t0);
        let rtt = clock.rtt(PingEcho { seq: 0, hold_us: 100_000 }, t0 + Duration::from_millis(40));
        assert_eq!(rtt, Some(Duration::ZERO));
    }
}
