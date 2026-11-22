//! The diagnostic HUD (F12): what the viewer measures about the link, and
//! what the Kindle reports in `Stats`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eframe::egui::{Color32, FontId, Painter, Pos2, Rect, pos2, vec2};
use protocol::{Battery, Message, PingEcho, Stats};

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

/// One row of the HUD: a coloured label and its values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HudLine {
    pub label: &'static str,
    pub text: String,
}

const DASH: &str = "—";
const MINUS: char = '\u{2212}';

/// `value` formatted, or a dash: the units around it stay.
fn or_dash<T>(value: Option<T>, format: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| DASH.to_string(), format)
}

/// Decimal comma, as in Italian.
fn decimal(value: f32, places: usize) -> String {
    format!("{value:.places$}").replace('.', ",")
}

/// A real minus sign for negatives, `+` for positives.
fn signed(value: i32) -> String {
    match value {
        v if v < 0 => format!("{MINUS}{}", v.unsigned_abs()),
        v if v > 0 => format!("+{v}"),
        _ => "0".to_string(),
    }
}

fn duration_text(d: Duration) -> String {
    let minutes = d.as_secs() / 60;
    if minutes < 60 { format!("{minutes} min") } else { format!("{} h {} min", minutes / 60, minutes % 60) }
}

/// The HUD's rows; `battery` is the last `Battery` of this session.
pub fn hud_lines(hud: &Hud, battery: Option<Battery>, now: Instant) -> Vec<HudLine> {
    let k = hud.kindle.unwrap_or_default();
    let kindle = format!(
        "CPU {}%  demone {}%  {}°C  RAM {} MB",
        or_dash(k.cpu_total_permille, |p| ((p + 5) / 10).to_string()),
        or_dash(k.cpu_daemon_permille, |p| decimal(f32::from(p) / 10.0, 1)),
        or_dash(k.cpu_temp_decicelsius, |t| decimal(f32::from(t) / 10.0, 1)),
        or_dash(k.mem_available_kb, |kb| (kb / 1024).to_string()),
    );
    let mut batt = format!(
        "{}%  {} mA  {} V",
        or_dash(battery, |b| b.percent.to_string()),
        or_dash(k.battery_ma, signed),
        or_dash(k.battery_mv, |mv| decimal(mv as f32 / 1000.0, 2)),
    );
    // Time left at the average drain: only while discharging.
    if let (Some(charge), Some(avg)) = (k.charge_mah, k.battery_avg_ma)
        && avg < 0
    {
        let left = Duration::from_secs_f32(charge as f32 / avg.unsigned_abs() as f32 * 3600.0);
        let text = if left >= Duration::from_secs(3600) {
            format!("~{} h", (left.as_secs_f32() / 3600.0).round())
        } else {
            format!("~{}", duration_text(left))
        };
        batt.push_str(&format!("  {text}"));
    }
    if let (Some((start, since)), Some(b)) = (hud.session_start, battery) {
        let elapsed = now.saturating_duration_since(since);
        if elapsed >= Duration::from_secs(60) {
            let change = i32::from(b.percent) - i32::from(start);
            batt.push_str(&format!("  sessione {}% in {}", signed(change), duration_text(elapsed)));
        }
    }
    let r = hud.rates;
    let link = format!(
        "RTT {} ms  {} agg/s  {} kB/s",
        or_dash(hud.rtt, |d| d.as_millis().to_string()),
        or_dash(r, |r| format!("{:.0}", r.updates_per_s)),
        or_dash(r, |r| if r.kbytes_per_s < 10.0 { decimal(r.kbytes_per_s, 1) } else { format!("{:.0}", r.kbytes_per_s) }),
    );
    let tile = format!(
        "{}/agg  lz4 ×{}  copia {}/{} ms",
        or_dash(r.and_then(|r| r.tiles_per_update), |t| format!("{t:.0}")),
        or_dash(r.and_then(|r| r.compression), |c| decimal(c, 1)),
        or_dash(k.copy_window_us, |us| ((us + 500) / 1000).to_string()),
        or_dash(k.copy_full_us, |us| ((us + 500) / 1000).to_string()),
    );
    let line = |label, text| HudLine { label, text };
    vec![
        line("KINDLE", kindle),
        line("BATT", batt),
        line("WIFI", format!("{} dBm", or_dash(k.wifi_dbm, |d| signed(i32::from(d))))),
        line("LINK", link),
        line("TILE", tile),
        line("PENNA", format!("inchiostro {} ms", or_dash(k.ink_latency_ms, |ms| ms.to_string()))),
    ]
}

const HUD_BACKGROUND: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 180);
const HUD_TEXT: Color32 = Color32::from_rgb(0xEE, 0xEE, 0xEE);
const HUD_DIM: Color32 = Color32::from_rgb(0x80, 0x80, 0x80);
const HUD_GRAPH: Color32 = Color32::from_rgb(0xE5, 0xA0, 0x0D);

/// Label colours, in the spirit of MangoHud.
fn label_color(label: &str) -> Color32 {
    match label {
        "KINDLE" => Color32::from_rgb(0x2E, 0x97, 0xCB),
        "BATT" => Color32::from_rgb(0xFF, 0x99, 0x00),
        "WIFI" => Color32::from_rgb(0x8B, 0xC3, 0x4A),
        "LINK" => Color32::from_rgb(0xC0, 0x7A, 0xF0),
        "TILE" => Color32::from_rgb(0x4D, 0xD0, 0xE1),
        _ => Color32::from_rgb(0xE5, 0x39, 0x35),
    }
}

/// The HUD box in the top left corner of `area`, with the kB/s graph
/// below the rows; `dim` greys everything (not connected). Returns the box.
pub fn draw_hud(painter: &Painter, area: Rect, lines: &[HudLine], history: &VecDeque<f32>, dim: bool) -> Rect {
    const PAD: f32 = 8.0;
    const GRAPH_HEIGHT: f32 = 24.0;
    let font = FontId::monospace(12.0);
    let layout = |text: String, color: Color32| painter.layout_no_wrap(text, font.clone(), if dim { HUD_DIM } else { color });
    let rows: Vec<_> = lines.iter().map(|l| (layout(l.label.to_string(), label_color(l.label)), layout(l.text.clone(), HUD_TEXT))).collect();
    let graph_label = layout("kB/s".to_string(), HUD_GRAPH);
    let label_width = rows.iter().map(|(l, _)| l.size().x).fold(graph_label.size().x, f32::max) + 10.0;
    let text_width = rows.iter().map(|(_, t)| t.size().x).fold(0.0, f32::max).max(240.0);
    let row_height = rows.first().map_or(14.0, |(l, _)| l.size().y);
    let size = vec2(label_width + text_width, row_height * rows.len() as f32 + 6.0 + GRAPH_HEIGHT);
    let origin = area.left_top() + vec2(PAD, PAD);
    let frame = Rect::from_min_size(origin, size).expand(PAD);
    painter.rect_filled(frame, 4.0, HUD_BACKGROUND);
    let mut y = origin.y;
    for (label, text) in rows {
        painter.galley(pos2(origin.x, y), label, HUD_TEXT);
        painter.galley(pos2(origin.x + label_width, y), text, HUD_TEXT);
        y += row_height;
    }
    y += 6.0;
    painter.galley(pos2(origin.x, y + (GRAPH_HEIGHT - row_height) / 2.0), graph_label, HUD_TEXT);
    let graph = Rect::from_min_size(pos2(origin.x + label_width, y), vec2(text_width, GRAPH_HEIGHT));
    let max = history.iter().copied().fold(1.0, f32::max);
    let bar = graph.width() / HISTORY as f32;
    // The newest point at the right edge.
    for (i, value) in history.iter().rev().enumerate() {
        let x = graph.right() - (i as f32 + 1.0) * bar;
        let top = graph.bottom() - graph.height() * (value / max).clamp(0.0, 1.0);
        let rect = Rect::from_min_max(Pos2::new(x, top), pos2(x + (bar - 1.0).max(1.0), graph.bottom()));
        painter.rect_filled(rect, 0.0, if dim { HUD_DIM } else { HUD_GRAPH });
    }
    frame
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
    use eframe::egui;
    use protocol::{Battery, Tile, write_message};

    fn wire_len(msg: &Message) -> usize {
        let mut bytes = Vec::new();
        write_message(&mut bytes, msg).unwrap();
        bytes.len()
    }

    fn full_hud(now: Instant) -> Hud {
        Hud {
            visible: true,
            kindle: Some(Stats {
                cpu_total_permille: Some(120),
                cpu_daemon_permille: Some(42),
                cpu_temp_decicelsius: Some(244),
                mem_available_kb: Some(493568),
                wifi_dbm: Some(-66),
                battery_ma: Some(-161),
                battery_avg_ma: Some(-144),
                battery_mv: Some(4110),
                charge_mah: Some(2388),
                copy_window_us: Some(3000),
                copy_full_us: Some(45000),
                ink_latency_ms: Some(45),
                ping_echo: None,
            }),
            rates: Some(LinkRates { updates_per_s: 12.0, kbytes_per_s: 85.0, tiles_per_update: Some(6.0), compression: Some(7.4) }),
            rtt: Some(Duration::from_millis(38)),
            history: VecDeque::new(),
            session_start: Some((83, now - Duration::from_secs(40 * 60))),
        }
    }

    const BATTERY: Option<Battery> = Some(Battery { percent: 80, charging: false });

    fn texts(lines: &[HudLine]) -> Vec<(&str, &str)> {
        lines.iter().map(|l| (l.label, l.text.as_str())).collect()
    }

    #[test]
    fn hud_lines_full() {
        let now = Instant::now();
        let lines = hud_lines(&full_hud(now), BATTERY, now);
        assert_eq!(
            texts(&lines),
            vec![
                ("KINDLE", "CPU 12%  demone 4,2%  24,4°C  RAM 482 MB"),
                ("BATT", "80%  −161 mA  4,11 V  ~17 h  sessione −3% in 40 min"),
                ("WIFI", "−66 dBm"),
                ("LINK", "RTT 38 ms  12 agg/s  85 kB/s"),
                ("TILE", "6/agg  lz4 ×7,4  copia 3/45 ms"),
                ("PENNA", "inchiostro 45 ms"),
            ]
        );
    }

    #[test]
    fn hud_lines_missing_values_show_dash() {
        let lines = hud_lines(&Hud::default(), None, Instant::now());
        assert_eq!(lines.len(), 6);
        for line in &lines {
            assert!(line.text.contains('—'), "{line:?}");
            // "lz4" is a name, not a value.
            assert!(!line.text.replace("lz4", "").chars().any(|c| c.is_ascii_digit()), "invented number: {line:?}");
        }
    }

    #[test]
    fn autonomy_only_when_discharging() {
        let now = Instant::now();
        let mut hud = full_hud(now);
        hud.kindle.as_mut().unwrap().battery_avg_ma = Some(500);
        hud.kindle.as_mut().unwrap().battery_ma = Some(520);
        let batt = &hud_lines(&hud, BATTERY, now)[1].text;
        assert!(!batt.contains('~'), "{batt}");
        assert!(batt.contains("+520 mA"), "{batt}");
    }

    #[test]
    fn session_shown_after_one_minute() {
        let now = Instant::now();
        let mut hud = full_hud(now);
        hud.session_start = Some((80, now - Duration::from_secs(30)));
        assert!(!hud_lines(&hud, BATTERY, now)[1].text.contains("sessione"));
        hud.session_start = Some((79, now - Duration::from_secs(75 * 60)));
        assert!(hud_lines(&hud, BATTERY, now)[1].text.ends_with("sessione +1% in 1 h 15 min"));
    }

    #[test]
    fn hud_text_renders_with_the_default_fonts() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();
        let font = egui::FontId::monospace(12.0);
        let now = Instant::now();
        let mut all: Vec<HudLine> = hud_lines(&full_hud(now), BATTERY, now);
        all.extend(hud_lines(&Hud::default(), None, now));
        for line in all {
            let text = format!("{} {}", line.label, line.text);
            let missing: String = text.chars().filter(|&c| !ctx.fonts_mut(|f| f.has_glyph(&font, c))).collect();
            assert!(missing.is_empty(), "{missing:?} would render as boxes in {text:?}");
        }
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
