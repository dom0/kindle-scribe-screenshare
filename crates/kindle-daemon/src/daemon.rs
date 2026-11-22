//! The daemon loop: wait for the pen or the next deadline, plan, capture,
//! send. Generic over the screen and the pen so it runs on the PC in tests.

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use protocol::{PenPhase, Rotation, Stats};
use sender::{Commands, Frame, Rect, Region, Session, align_to_tiles, take_ping};

use crate::battery::read_battery;
use crate::fb::FbGeometry;
use crate::mapping::{PenRanges, pen_to_screen, raw_box_to_rect};
use crate::pen::PenTracker;
use crate::scheduler::{Plan, Scheduler, SchedulerConfig};
use crate::sysstats::SysStats;

pub trait Screen {
    /// Re-reads the geometry and remaps memory if needed.
    fn refresh(&mut self) -> io::Result<FbGeometry>;
    /// Cheap read of the current geometry (no remap), checked every tick.
    fn current(&mut self) -> io::Result<FbGeometry>;
    /// Hash of one row in `row_step`, to notice that the screen changed.
    fn probe(&self, row_step: usize) -> u64;
    fn copy_into(&self, dst: &mut Frame, rect: Rect);
}

pub trait PenInput {
    /// Waits up to `timeout`, returning early when pen events are pending.
    fn wait(&mut self, timeout: Duration) -> io::Result<()>;
    fn drain(&mut self, tracker: &mut PenTracker) -> io::Result<()>;
    /// True if a finger touched the screen since the last call.
    fn take_touch(&mut self) -> io::Result<bool> {
        Ok(false)
    }
}

/// A pen-down whose ink no scan found in this time inked nothing (eraser on
/// blank paper, a tap on a button): it must not time later, unrelated ink.
const INK_TIMEOUT: Duration = Duration::from_secs(1);

/// Rows skipped between two sampled rows when probing for a page change
/// (~3 ms per probe on the Kindle, T8).
const PROBE_ROW_STEP: usize = 16;

pub struct DaemonConfig {
    pub tile: usize,
    pub sched: SchedulerConfig,
    pub ranges: PenRanges,
    pub max_frames: Option<u64>,
    /// The battery's sysfs directory, if one was found.
    pub battery: Option<PathBuf>,
    /// How often the battery is read again.
    pub battery_interval: Duration,
    /// Where `/proc` and `/sys` are (tests point them at fake trees).
    pub proc_root: PathBuf,
    pub sys_root: PathBuf,
    /// Least time between two `Stats` while the client wants them.
    pub stats_interval: Duration,
}

/// Measurements of the loop itself, for the next `Stats`.
#[derive(Default)]
struct LoopTimes {
    copy_window_us: Option<u32>,
    copy_full_us: Option<u32>,
    /// When the pen last touched down, until a scan finds ink.
    ink_since: Option<Instant>,
    ink_total: Duration,
    ink_count: u32,
}

impl LoopTimes {
    fn ink_average_ms(&mut self) -> Option<u16> {
        let average = (self.ink_count > 0).then(|| self.ink_total / self.ink_count);
        (self.ink_total, self.ink_count) = (Duration::ZERO, 0);
        average.map(|d| u16::try_from(d.as_millis()).unwrap_or(u16::MAX))
    }
}

fn micros(d: Duration) -> Option<u32> {
    Some(u32::try_from(d.as_micros()).unwrap_or(u32::MAX))
}

/// Runs until `max_frames` sends, until the client closes stdin
/// (`commands.closed`) or until writing fails.
pub fn run_daemon<S: Screen, P: PenInput, W: Write>(
    screen: &mut S,
    pen: &mut P,
    mut out: W,
    commands: &Commands,
    cfg: &DaemonConfig,
) -> io::Result<()> {
    let mut geo = screen.refresh()?;
    let mut frame = Frame::new(geo.width, geo.height, geo.stride, 255);
    let mut session = Session::new(cfg.tile);
    let mut scheduler = Scheduler::new(cfg.sched);
    let mut tracker = PenTracker::new();
    let mut next_tick = Instant::now();
    let mut was_active = false;
    let mut last_phase = PenPhase::Far;
    let mut last_probe: Option<u64> = None;
    let mut last_battery_read: Option<Instant> = None;
    let mut sys = SysStats::new(cfg.proc_root.clone(), cfg.sys_root.clone(), cfg.battery.clone());
    let mut stats_wanted = false;
    let mut last_stats: Option<Instant> = None;
    let mut times = LoopTimes::default();
    let mut was_touching = false;
    let mut frames = 0u64;
    while cfg.max_frames.is_none_or(|max| frames < max) {
        if commands.closed.load(Ordering::SeqCst) {
            return Ok(());
        }
        if commands.keyframe.swap(false, Ordering::SeqCst) {
            session.request_keyframe();
        }
        let now = Instant::now();
        if now < next_tick {
            pen.wait(next_tick - now)?;
        }
        pen.drain(&mut tracker)?;
        // Pen down, timed as the events arrive (not at the next tick):
        // the start of the pen-to-ink delay.
        let touching = tracker.state().touching;
        if touching && !was_touching {
            times.ink_since = Some(Instant::now());
        }
        was_touching = touching;
        if pen.take_touch()? {
            // A finger: probe for a page change instead of waiting up to a
            // second for the next full scan.
            let now = Instant::now();
            if scheduler.touched(now) {
                last_probe = None;
            }
            next_tick = next_tick.min(scheduler.next_deadline(now));
        }
        // The pen reports ~360 times a second: between ticks its positions
        // only accumulate. A pen arriving while idle is served at once.
        let pen_arrived = tracker.state().near && !was_active;
        if Instant::now() < next_tick && !pen_arrived {
            continue;
        }
        let now = Instant::now();
        let pen_rect = tracker
            .take_raw_box()
            .map(|(min, max)| raw_box_to_rect(min, max, cfg.ranges, geo.rotate, geo.width, geo.height));
        // A rotation changes size and stride: never copy a window with the
        // old geometry, go straight to a full capture with the new one.
        let rotated = screen.current().map_or(true, |g| {
            (g.width, g.height, g.stride, g.rotate) != (geo.width, geo.height, geo.stride, geo.rotate)
        });
        let need_full = session.needs_full() || rotated;
        // Laser pointer: the position every tick while hovering, and one
        // message when the pen touches or leaves.
        let pen = tracker.state();
        let phase = match (pen.near, pen.touching) {
            (_, true) => PenPhase::Touching,
            (true, false) => PenPhase::Hover,
            (false, false) => PenPhase::Far,
        };
        if phase == PenPhase::Hover || phase != last_phase {
            let (x, y) = pen_to_screen(pen.raw, cfg.ranges, geo.rotate, geo.width, geo.height);
            session.set_pen(x as u16, y as u16, phase);
            last_phase = phase;
        }
        // The session sends it only when it changed; a failed read waits
        // for the next one.
        if let Some(dir) = &cfg.battery
            && last_battery_read.is_none_or(|t| now.saturating_duration_since(t) >= cfg.battery_interval)
        {
            last_battery_read = Some(now);
            if let Ok(battery) = read_battery(dir) {
                session.set_battery(battery);
            }
        }
        if times.ink_since.is_some_and(|t| now.saturating_duration_since(t) > INK_TIMEOUT) {
            times.ink_since = None;
        }
        // No file is read for the HUD until the client asks; the loop's own
        // timings are a few clock reads.
        let wanted = commands.want_stats.load(Ordering::SeqCst);
        if wanted && !stats_wanted {
            // Fresh CPU deltas and ink averages, not ones spanning the
            // time the HUD was off.
            sys = SysStats::new(cfg.proc_root.clone(), cfg.sys_root.clone(), cfg.battery.clone());
            times = LoopTimes::default();
            last_stats = None;
        }
        stats_wanted = wanted;
        if wanted && last_stats.is_none_or(|t| now.saturating_duration_since(t) >= cfg.stats_interval) {
            last_stats = Some(now);
            let stats = Stats {
                copy_window_us: times.copy_window_us,
                copy_full_us: times.copy_full_us,
                ink_latency_ms: times.ink_average_ms(),
                ..sys.sample()
            };
            session.set_stats(stats, take_ping(commands));
        }
        let plan = scheduler.plan(now, tracker.state().near, pen_rect, need_full, geo.width, geo.height);
        let sent = match plan {
            Plan::Full => {
                let fresh = screen.refresh()?;
                if (fresh.width, fresh.height, fresh.stride) != (geo.width, geo.height, geo.stride) {
                    frame = Frame::new(fresh.width, fresh.height, fresh.stride, 255);
                }
                geo = fresh;
                let started = Instant::now();
                screen.copy_into(&mut frame, Rect::full(geo.width, geo.height));
                times.copy_full_us = micros(started.elapsed());
                session.send(&frame, Rotation::R0, Region::Full, &mut out)?;
                true
            }
            Plan::Window(rect) => {
                let aligned = align_to_tiles(rect, cfg.tile, geo.width, geo.height);
                let started = Instant::now();
                screen.copy_into(&mut frame, aligned);
                times.copy_window_us = micros(started.elapsed());
                session.send(&frame, Rotation::R0, Region::Rect(aligned), &mut out)?;
                true
            }
            Plan::Probe => {
                let hash = screen.probe(PROBE_ROW_STEP);
                if last_probe.is_some_and(|previous| previous != hash) {
                    scheduler.probe_changed(now);
                }
                last_probe = Some(hash);
                false
            }
            Plan::Nothing => {
                session.send(&frame, Rotation::R0, Region::Nothing, &mut out)?;
                true
            }
        };
        let after = Instant::now();
        if sent {
            frames += 1;
            if session.last_sent_tiles() > 0
                && let Some(since) = times.ink_since.take()
            {
                times.ink_total += after.saturating_duration_since(since);
                times.ink_count += 1;
            }
        }
        was_active = scheduler.is_active(after);
        next_tick = scheduler.next_deadline(after);
    }
    Ok(())
}
