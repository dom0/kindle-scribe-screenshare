//! Pen state from raw evdev events of the digitizer.

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const SYN_DROPPED: u16 = 3;
pub const BTN_TOOL_PEN: u16 = 320;
pub const BTN_TOUCH: u16 = 330;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;

/// Kernel `struct input_event`: two `long`s of time, then type, code,
/// value. Not `libc::input_event`, whose `time_t` may be 64-bit under musl
/// while the Kindle's 32-bit kernel ABI uses `long`.
const TIME_BYTES: usize = 2 * std::mem::size_of::<libc::c_long>();
pub const EVENT_SIZE: usize = TIME_BYTES + 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputEvent {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

/// Whole events in `buf`; a trailing partial event is ignored.
pub fn parse_events(buf: &[u8]) -> Vec<InputEvent> {
    buf.as_chunks::<EVENT_SIZE>()
        .0
        .iter()
        .map(|e| InputEvent {
            kind: u16::from_ne_bytes([e[TIME_BYTES], e[TIME_BYTES + 1]]),
            code: u16::from_ne_bytes([e[TIME_BYTES + 2], e[TIME_BYTES + 3]]),
            value: i32::from_ne_bytes([e[TIME_BYTES + 4], e[TIME_BYTES + 5], e[TIME_BYTES + 6], e[TIME_BYTES + 7]]),
        })
        .collect()
}

/// The bytes the kernel would deliver for `ev` (time zero).
pub fn encode_event(ev: InputEvent) -> Vec<u8> {
    let mut out = vec![0u8; TIME_BYTES];
    out.extend(ev.kind.to_ne_bytes());
    out.extend(ev.code.to_ne_bytes());
    out.extend(ev.value.to_ne_bytes());
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PenState {
    /// The pen is in proximity (hovering or touching).
    pub near: bool,
    pub touching: bool,
    pub raw: (i32, i32),
}

type RawBox = ((i32, i32), (i32, i32));

/// Values seen in the current packet, applied at its `SYN_REPORT`.
#[derive(Clone, Copy, Debug, Default)]
struct Packet {
    tool: bool,
    touching: bool,
    raw: (i32, i32),
}

/// Applies events packet by packet (at each `SYN_REPORT`) and remembers the
/// box of positions seen while the pen was near. After `SYN_DROPPED` the
/// kernel lost events: the rest of that packet is discarded and the owner
/// must re-read the device state (`take_resync`, then `seed`).
pub struct PenTracker {
    state: PenState,
    pending: Packet,
    applied: Packet,
    raw_box: Option<RawBox>,
    discarding: bool,
    resync: bool,
}

impl PenTracker {
    pub fn new() -> PenTracker {
        PenTracker {
            state: PenState::default(),
            pending: Packet::default(),
            applied: Packet::default(),
            raw_box: None,
            discarding: false,
            resync: false,
        }
    }

    pub fn feed(&mut self, ev: InputEvent) {
        if self.discarding {
            if (ev.kind, ev.code) == (EV_SYN, SYN_REPORT) {
                self.discarding = false;
                self.resync = true;
                self.pending = self.applied;
            }
            return;
        }
        match (ev.kind, ev.code) {
            (EV_ABS, ABS_X) => self.pending.raw.0 = ev.value,
            (EV_ABS, ABS_Y) => self.pending.raw.1 = ev.value,
            (EV_KEY, BTN_TOOL_PEN) => self.pending.tool = ev.value != 0,
            (EV_KEY, BTN_TOUCH) => self.pending.touching = ev.value != 0,
            (EV_SYN, SYN_DROPPED) => self.discarding = true,
            (EV_SYN, SYN_REPORT) => self.apply(self.pending),
            _ => {}
        }
    }

    fn apply(&mut self, packet: Packet) {
        self.applied = packet;
        self.pending = packet;
        // A touching pen is near even if its proximity event was lost.
        self.state = PenState { near: packet.tool || packet.touching, touching: packet.touching, raw: packet.raw };
        if self.state.near {
            let (x, y) = self.state.raw;
            self.raw_box = Some(match self.raw_box {
                Some(((x0, y0), (x1, y1))) => ((x0.min(x), y0.min(y)), (x1.max(x), y1.max(y))),
                None => ((x, y), (x, y)),
            });
        }
    }

    /// Sets the state read from the device (at start, after `SYN_DROPPED`):
    /// the kernel does not replay key states to a new reader.
    pub fn seed(&mut self, state: PenState) {
        self.discarding = false;
        self.resync = false;
        self.apply(Packet { tool: state.near, touching: state.touching, raw: state.raw });
    }

    /// True once after events were dropped: the state must be re-read.
    pub fn take_resync(&mut self) -> bool {
        std::mem::take(&mut self.resync)
    }

    pub fn state(&self) -> PenState {
        self.state
    }

    /// Box (min, max) of raw positions seen near the screen since the last call.
    pub fn take_raw_box(&mut self) -> Option<RawBox> {
        self.raw_box.take()
    }
}

impl Default for PenTracker {
    fn default() -> Self {
        PenTracker::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: u16, code: u16, value: i32) -> InputEvent {
        InputEvent { kind, code, value }
    }

    fn feed(tracker: &mut PenTracker, events: &[InputEvent]) {
        let mut bytes = Vec::new();
        for e in events {
            bytes.extend(encode_event(*e));
        }
        for e in parse_events(&bytes) {
            tracker.feed(e);
        }
    }

    const NEAR: InputEvent = InputEvent { kind: 1, code: 320, value: 1 };
    const FAR: InputEvent = InputEvent { kind: 1, code: 320, value: 0 };
    const SYN: InputEvent = InputEvent { kind: 0, code: 0, value: 0 };

    #[test]
    fn tracker_reports_position_on_syn() {
        let mut t = PenTracker::new();
        feed(&mut t, &[NEAR, ev(3, 0, 1000), ev(3, 1, 2000), SYN]);
        assert_eq!(t.state(), PenState { near: true, touching: false, raw: (1000, 2000) });
    }

    #[test]
    fn tracker_box_covers_moves_since_last_take() {
        let mut t = PenTracker::new();
        feed(&mut t, &[NEAR, ev(3, 0, 1000), ev(3, 1, 2000), SYN, ev(3, 0, 1200), ev(3, 1, 1900), SYN]);
        assert_eq!(t.take_raw_box(), Some(((1000, 1900), (1200, 2000))));
        assert_eq!(t.take_raw_box(), None);
    }

    #[test]
    fn tracker_ignores_moves_while_far() {
        let mut t = PenTracker::new();
        feed(&mut t, &[FAR, ev(3, 0, 1000), ev(3, 1, 2000), SYN]);
        assert_eq!(t.take_raw_box(), None);
        assert!(!t.state().near);
    }

    #[test]
    fn syn_dropped_discards_until_report_and_requests_resync() {
        let mut t = PenTracker::new();
        feed(&mut t, &[NEAR, ev(3, 0, 1000), ev(3, 1, 2000), SYN]);
        t.take_raw_box();
        feed(&mut t, &[ev(0, 3, 0), ev(3, 0, 9000), FAR, SYN]);
        assert_eq!(t.state(), PenState { near: true, touching: false, raw: (1000, 2000) });
        assert_eq!(t.take_raw_box(), None);
        assert!(t.take_resync());
        assert!(!t.take_resync());
    }

    #[test]
    fn seed_sets_state_and_starts_the_box() {
        let mut t = PenTracker::new();
        t.seed(PenState { near: true, touching: false, raw: (300, 400) });
        assert_eq!(t.state(), PenState { near: true, touching: false, raw: (300, 400) });
        assert_eq!(t.take_raw_box(), Some(((300, 400), (300, 400))));
    }

    #[test]
    fn touch_implies_near() {
        let mut t = PenTracker::new();
        feed(&mut t, &[ev(1, 330, 1), ev(3, 0, 10), ev(3, 1, 20), SYN]);
        assert!(t.state().near && t.state().touching);
    }

    #[test]
    fn parse_events_ignores_trailing_partial_event() {
        let mut bytes = encode_event(NEAR);
        bytes.extend(encode_event(SYN));
        bytes.extend([1, 2, 3, 4, 5]);
        assert_eq!(parse_events(&bytes), vec![NEAR, SYN]);
    }
}
