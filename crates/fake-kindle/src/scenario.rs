//! Simulated Kindle Scribe screens. Scenario time advances 1/30 s per
//! captured frame, independent of the pacing, so runs are deterministic.

use protocol::{Battery, PenPhase, Rotation, Stats};
use sender::{Frame, FrameSource};

// Same geometry as the device (report §4).
const WIDTH: usize = 1860;
const HEIGHT: usize = 2480;
const STRIDE: usize = 1872;

const STEP_SECS: f64 = 1.0 / 30.0;

const LINE_GREY: u8 = 136;
const LINE_THICKNESS: usize = 2;
const FIRST_LINE_Y: usize = 120;
const LINE_GAP: usize = 110;

const PEN_SPEED: f64 = 300.0; // px/s along the line
const LEFT_MARGIN: f64 = 80.0;
const LINE_LENGTH: f64 = 1700.0;
const WAVE_AMPLITUDE: f64 = 25.0;
const WAVE_HZ: f64 = 3.0;
const WRITE_ABOVE_LINE: f64 = 40.0;
const STROKE: usize = 4;

// Handwriting comes in "words": the pen writes, then hovers (laser
// pointer) while it moves on without ink.
const WRITE_SECS: f64 = 1.0;
const HOVER_SECS: f64 = 0.5;

const PAGE_SECS: f64 = 3.0;
const ROTATE_SECS: f64 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Kind {
    /// Handwriting along the ruled lines.
    Writing,
    /// A different full page every 3 s.
    Pages,
    /// Handwriting, rotating between portrait and landscape every 4 s.
    Rotate,
}

pub struct Scenario {
    kind: Kind,
    frame: Frame,
    n: u64,
    page: Option<u64>,
    /// Pen distance (px) at which the current handwritten page started.
    page_start: f64,
    /// Last inked pen position and the line it was on.
    last_pen: Option<(f64, f64, usize)>,
    /// Pen reported with the frame (laser pointer).
    pointer: Option<(u16, u16, PenPhase)>,
    /// Battery reported to the viewer (fixed, set from the command line).
    pub battery: Option<Battery>,
}

impl Scenario {
    pub fn new(kind: Kind) -> Scenario {
        Scenario {
            kind,
            frame: Frame::new(WIDTH, HEIGHT, STRIDE, 255),
            n: 0,
            page: None,
            page_start: 0.0,
            last_pen: None,
            pointer: None,
            battery: None,
        }
    }

    fn time(&self) -> f64 {
        self.n as f64 * STEP_SECS
    }

    fn ruled_lines() -> impl Iterator<Item = usize> {
        (FIRST_LINE_Y..HEIGHT - LINE_THICKNESS).step_by(LINE_GAP)
    }

    fn draw_blank_page(&mut self) {
        self.frame.data.fill(255);
        for y in Self::ruled_lines() {
            self.frame.fill_rect(0, y, WIDTH, LINE_THICKNESS, LINE_GREY);
        }
    }

    fn step_writing(&mut self) {
        let t = self.time();
        if self.page.is_none() {
            self.draw_blank_page();
            self.page = Some(0);
        }
        let s = PEN_SPEED * t - self.page_start;
        let line = (s / LINE_LENGTH) as usize;
        let Some(line_y) = Self::ruled_lines().nth(line) else {
            // Page full: start a new one.
            self.page_start = PEN_SPEED * t;
            self.last_pen = None;
            self.draw_blank_page();
            return;
        };
        let x = LEFT_MARGIN + s % LINE_LENGTH;
        let y = line_y as f64 - WRITE_ABOVE_LINE
            + WAVE_AMPLITUDE * (2.0 * std::f64::consts::PI * WAVE_HZ * t).sin();
        let hovering = t % (WRITE_SECS + HOVER_SECS) >= WRITE_SECS;
        let phase = if hovering { PenPhase::Hover } else { PenPhase::Touching };
        self.pointer = Some((x.max(0.0) as u16, y.max(0.0) as u16, phase));
        if hovering {
            self.last_pen = None; // the next word starts a new stroke
            return;
        }
        let from = match self.last_pen {
            Some((px, py, pl)) if pl == line => (px, py),
            _ => (x, y), // pen lifted between lines: start a new stroke
        };
        self.draw_segment(from, (x, y));
        self.last_pen = Some((x, y, line));
    }

    fn draw_segment(&mut self, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).ceil().max(1.0) as usize;
        let half = (STROKE / 2) as f64;
        for i in 0..=steps {
            let f = i as f64 / steps as f64;
            let x = (x0 + (x1 - x0) * f - half).max(0.0) as usize;
            let y = (y0 + (y1 - y0) * f - half).max(0.0) as usize;
            self.frame.fill_rect(x, y, STROKE, STROKE, 0);
        }
    }

    fn step_pages(&mut self) {
        let page = (self.time() / PAGE_SECS) as u64;
        if self.page == Some(page) {
            return;
        }
        self.page = Some(page);
        self.draw_blank_page();
        let bx = 100 + (page as usize * 300) % 1300;
        let by = 300 + (page as usize * 500) % 1800;
        self.frame.fill_rect(bx, by, 400, 300, 0);
    }
}

impl FrameSource for Scenario {
    fn capture(&mut self) -> &Frame {
        match self.kind {
            Kind::Writing | Kind::Rotate => self.step_writing(),
            Kind::Pages => self.step_pages(),
        }
        self.n += 1;
        &self.frame
    }

    fn pointer(&self) -> Option<(u16, u16, PenPhase)> {
        self.pointer
    }

    fn battery(&self) -> Option<Battery> {
        self.battery
    }

    /// Plausible values (as read on the Kindle, 22/11/2026); the daemon's
    /// CPU and the ink delay move, so the HUD visibly updates.
    fn stats(&self) -> Option<Stats> {
        let wave = (self.n % 60) as u16;
        Some(Stats {
            cpu_total_permille: Some(100 + wave),
            cpu_daemon_permille: Some(20 + wave / 2),
            cpu_temp_decicelsius: Some(244),
            mem_available_kb: Some(489_688),
            wifi_dbm: Some(-66),
            battery_ma: Some(-161),
            battery_avg_ma: Some(-144),
            battery_mv: Some(4110),
            charge_mah: Some(2388),
            copy_window_us: Some(3000),
            copy_full_us: Some(45_000),
            ink_latency_ms: Some(30 + wave / 4),
            ping_echo: None,
        })
    }

    /// Rotation of the frame that the next `capture` returns.
    fn rotation(&self) -> Rotation {
        let landscape = self.kind == Kind::Rotate && (self.time() / ROTATE_SECS) as u64 % 2 == 1;
        if landscape { Rotation::R90 } else { Rotation::R0 }
    }
}
