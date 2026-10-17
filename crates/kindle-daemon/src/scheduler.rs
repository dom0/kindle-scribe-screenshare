//! Decides what to scan: a window around the pen at 30 Hz while it is in
//! use, the whole screen every 500 ms (active) or every second (idle), and
//! after a touch a cheap probe every 20 ms that turns a page change into an
//! immediate full scan (the Kindle redraws ~0.3 s after the finger, T8).

use std::time::{Duration, Instant};

use sender::Rect;

#[derive(Clone, Copy, Debug)]
pub struct SchedulerConfig {
    pub active_interval: Duration,
    pub full_interval_active: Duration,
    pub full_interval_idle: Duration,
    /// Stay active this long after the pen was last near or moving.
    pub active_hold: Duration,
    /// Pixels added around the pen positions to catch the ink.
    pub margin: usize,
    /// After a touch: probe the screen this often, for `sentinel_hold`.
    pub sentinel_interval: Duration,
    pub sentinel_hold: Duration,
    /// A second full scan this long after a probe saw a change.
    pub followup: Duration,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        SchedulerConfig {
            active_interval: Duration::from_millis(33),
            full_interval_active: Duration::from_millis(500),
            full_interval_idle: Duration::from_millis(1000),
            active_hold: Duration::from_secs(2),
            margin: 96,
            sentinel_interval: Duration::from_millis(20),
            sentinel_hold: Duration::from_secs(2),
            followup: Duration::from_millis(200),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Full,
    Window(Rect),
    /// Cheap check for a screen change (sampled rows); nothing is sent.
    Probe,
    Nothing,
}

pub struct Scheduler {
    cfg: SchedulerConfig,
    last_full: Option<Instant>,
    last_pen: Option<Instant>,
    /// Expanded rect of the last pen movement; ink may land after the pen
    /// moved on, so it is scanned again together with the next movement.
    last_rect: Option<Rect>,
    sentinel_until: Option<Instant>,
    full_now: bool,
    followup_at: Option<Instant>,
}

impl Scheduler {
    pub fn new(cfg: SchedulerConfig) -> Scheduler {
        Scheduler {
            cfg,
            last_full: None,
            last_pen: None,
            last_rect: None,
            sentinel_until: None,
            full_now: false,
            followup_at: None,
        }
    }

    fn in_sentinel(&self, now: Instant) -> bool {
        self.sentinel_until.is_some_and(|t| now < t)
    }

    /// A finger touched the screen: probe for a while. True if probing
    /// starts now (the caller resets its probe baseline).
    pub fn touched(&mut self, now: Instant) -> bool {
        let started = !self.in_sentinel(now);
        self.sentinel_until = Some(now + self.cfg.sentinel_hold);
        started
    }

    /// A probe saw the screen change: full scan now, and once more shortly
    /// after for redraws that land in two steps.
    pub fn probe_changed(&mut self, now: Instant) {
        self.full_now = true;
        self.followup_at = Some(now + self.cfg.followup);
    }

    /// The pen is near, or was near or moving less than `active_hold` ago.
    pub fn is_active(&self, now: Instant) -> bool {
        self.last_pen.is_some_and(|t| now.saturating_duration_since(t) < self.cfg.active_hold)
    }

    /// `pen_rect`: screen area the pen covered since the last call.
    pub fn plan(
        &mut self,
        now: Instant,
        pen_near: bool,
        pen_rect: Option<Rect>,
        need_full: bool,
        width: usize,
        height: usize,
    ) -> Plan {
        if pen_near || pen_rect.is_some() {
            self.last_pen = Some(now);
        }
        let active = self.is_active(now);
        let mut window = None;
        if !active {
            self.last_rect = None;
        } else if let Some(rect) = pen_rect {
            let grown = rect.expand_clamped(self.cfg.margin, width, height);
            window = Some(self.last_rect.map_or(grown, |last| last.union(grown)));
            self.last_rect = Some(grown);
        } else {
            window = self.last_rect;
        }
        let interval = if active { self.cfg.full_interval_active } else { self.cfg.full_interval_idle };
        let followup_due = self.followup_at.is_some_and(|t| now >= t);
        let full_due = need_full
            || self.full_now
            || followup_due
            || self.last_full.is_none_or(|t| now.saturating_duration_since(t) >= interval);
        if full_due {
            self.last_full = Some(now);
            self.full_now = false;
            if followup_due {
                self.followup_at = None;
            }
            return Plan::Full;
        }
        match window {
            Some(rect) if active => Plan::Window(rect),
            _ if self.in_sentinel(now) => Plan::Probe,
            _ => Plan::Nothing,
        }
    }

    /// When to plan again if no pen event arrives first.
    pub fn next_deadline(&self, now: Instant) -> Instant {
        if self.full_now {
            return now;
        }
        let mut deadline = if self.is_active(now) {
            now + self.cfg.active_interval
        } else {
            self.last_full.map_or(now, |t| t + self.cfg.full_interval_idle)
        };
        if self.in_sentinel(now) {
            deadline = deadline.min(now + self.cfg.sentinel_interval);
        }
        if let Some(followup) = self.followup_at {
            deadline = deadline.min(followup);
        }
        deadline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 1860;
    const H: usize = 2480;
    const PEN: Rect = Rect { x: 500, y: 600, w: 10, h: 10 };
    const PEN_WINDOW: Rect = Rect { x: 404, y: 504, w: 202, h: 202 };

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn first_plan_is_full() {
        let mut s = Scheduler::new(SchedulerConfig::default());
        assert_eq!(s.plan(Instant::now(), false, None, false, W, H), Plan::Full);
    }

    #[test]
    fn idle_without_pen_scans_full_every_second() {
        let mut s = Scheduler::new(SchedulerConfig::default());
        let t0 = Instant::now();
        assert_eq!(s.plan(t0, false, None, false, W, H), Plan::Full);
        assert_eq!(s.next_deadline(t0 + ms(10)), t0 + ms(1000));
        assert_eq!(s.plan(t0 + ms(500), false, None, false, W, H), Plan::Nothing);
        assert_eq!(s.plan(t0 + ms(1000), false, None, false, W, H), Plan::Full);
    }

    #[test]
    fn pen_movement_scans_window_with_margin() {
        let mut s = Scheduler::new(SchedulerConfig::default());
        let t0 = Instant::now();
        s.plan(t0, false, None, false, W, H);
        assert_eq!(s.plan(t0 + ms(10), true, Some(PEN), false, W, H), Plan::Window(PEN_WINDOW));
    }

    #[test]
    fn window_without_new_movement_repeats_last_window() {
        let mut s = Scheduler::new(SchedulerConfig::default());
        let t0 = Instant::now();
        s.plan(t0, false, None, false, W, H);
        s.plan(t0 + ms(10), true, Some(PEN), false, W, H);
        assert_eq!(s.plan(t0 + ms(43), true, None, false, W, H), Plan::Window(PEN_WINDOW));
    }

    #[test]
    fn active_mode_ticks_at_30hz_and_full_every_500ms() {
        let mut s = Scheduler::new(SchedulerConfig::default());
        let t0 = Instant::now();
        s.plan(t0, false, None, false, W, H);
        s.plan(t0 + ms(10), true, Some(PEN), false, W, H);
        assert_eq!(s.next_deadline(t0 + ms(10)), t0 + ms(43));
        assert_eq!(s.plan(t0 + ms(499), true, None, false, W, H), Plan::Window(PEN_WINDOW));
        assert_eq!(s.plan(t0 + ms(500), true, None, false, W, H), Plan::Full);
    }

    #[test]
    fn stays_active_for_hold_after_pen_leaves() {
        let cfg = SchedulerConfig { full_interval_active: ms(10_000), full_interval_idle: ms(10_000), ..Default::default() };
        let mut s = Scheduler::new(cfg);
        let t0 = Instant::now();
        s.plan(t0, false, None, false, W, H);
        s.plan(t0 + ms(10), true, Some(PEN), false, W, H);
        s.plan(t0 + ms(20), false, None, false, W, H);
        assert_eq!(s.plan(t0 + ms(1910), false, None, false, W, H), Plan::Window(PEN_WINDOW));
        assert_ne!(s.plan(t0 + ms(2110), false, None, false, W, H), Plan::Window(PEN_WINDOW));
    }

    fn quiet() -> SchedulerConfig {
        SchedulerConfig { full_interval_active: ms(10_000), full_interval_idle: ms(10_000), ..Default::default() }
    }

    #[test]
    fn touch_starts_sentinel_probing_every_20ms() {
        let mut s = Scheduler::new(quiet());
        let t0 = Instant::now();
        s.plan(t0, false, None, false, W, H);
        assert!(s.touched(t0 + ms(100)));
        assert!(!s.touched(t0 + ms(110)), "already probing");
        assert_eq!(s.next_deadline(t0 + ms(110)), t0 + ms(130));
        assert_eq!(s.plan(t0 + ms(130), false, None, false, W, H), Plan::Probe);
    }

    #[test]
    fn probe_change_triggers_full_now_and_followup() {
        let mut s = Scheduler::new(quiet());
        let t0 = Instant::now();
        s.plan(t0, false, None, false, W, H);
        s.touched(t0 + ms(100));
        s.probe_changed(t0 + ms(400));
        assert_eq!(s.next_deadline(t0 + ms(400)), t0 + ms(400));
        assert_eq!(s.plan(t0 + ms(400), false, None, false, W, H), Plan::Full);
        assert_eq!(s.plan(t0 + ms(500), false, None, false, W, H), Plan::Probe);
        assert_eq!(s.plan(t0 + ms(600), false, None, false, W, H), Plan::Full);
        assert_eq!(s.plan(t0 + ms(620), false, None, false, W, H), Plan::Probe);
    }

    #[test]
    fn sentinel_ends_after_hold() {
        let mut s = Scheduler::new(quiet());
        let t0 = Instant::now();
        s.plan(t0, false, None, false, W, H);
        s.touched(t0 + ms(100));
        assert_eq!(s.plan(t0 + ms(2050), false, None, false, W, H), Plan::Probe);
        assert_eq!(s.plan(t0 + ms(2150), false, None, false, W, H), Plan::Nothing);
    }

    #[test]
    fn need_full_forces_full() {
        let mut s = Scheduler::new(SchedulerConfig::default());
        let t0 = Instant::now();
        s.plan(t0, false, None, false, W, H);
        assert_eq!(s.plan(t0 + ms(10), false, None, true, W, H), Plan::Full);
    }
}
