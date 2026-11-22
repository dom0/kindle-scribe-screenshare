//! System statistics for the client's HUD, read from /proc and /sys.
//! Plain file reads, no processes: cheap enough for once a second.

use std::path::{Path, PathBuf};

use protocol::Stats;

/// Reads the statistics; CPU loads need two samples (they are deltas).
pub struct SysStats {
    proc_root: PathBuf,
    sys_root: PathBuf,
    battery: Option<PathBuf>,
    previous: Option<CpuTimes>,
}

#[derive(Clone, Copy)]
struct CpuTimes {
    busy: u64,
    total: u64,
    daemon: u64,
    cores: u64,
}

impl SysStats {
    pub fn new(proc_root: PathBuf, sys_root: PathBuf, battery: Option<PathBuf>) -> SysStats {
        SysStats { proc_root, sys_root, battery, previous: None }
    }

    /// The system part of `Stats`: copy times, ink delay and the ping echo
    /// are the daemon loop's.
    pub fn sample(&mut self) -> Stats {
        let mut stats = Stats::default();
        let now = self.cpu_times();
        if let (Some(before), Some(now)) = (self.previous, now) {
            let total = now.total.saturating_sub(before.total);
            if total > 0 {
                let busy = now.busy.saturating_sub(before.busy);
                let daemon = now.daemon.saturating_sub(before.daemon);
                stats.cpu_total_permille = Some(permille(busy, total));
                // Of one core, like top: the daemon runs on one at a time.
                stats.cpu_daemon_permille = Some(permille(daemon * now.cores, total));
            }
        }
        self.previous = now;
        stats.cpu_temp_decicelsius = self.cpu_temp();
        stats.mem_available_kb = meminfo(&self.proc_root.join("meminfo"), "MemAvailable:");
        stats.wifi_dbm = wifi_dbm(&self.proc_root.join("net/wireless"));
        if let Some(bat) = &self.battery {
            let milli = |file: &str| read_number(&bat.join(file)).map(|v| v / 1000);
            stats.battery_ma = milli("current_now").and_then(|v| i32::try_from(v).ok());
            stats.battery_avg_ma = milli("current_avg").and_then(|v| i32::try_from(v).ok());
            stats.battery_mv = milli("voltage_now").and_then(|v| u32::try_from(v).ok());
            stats.charge_mah = milli("charge_now").and_then(|v| u32::try_from(v).ok());
        }
        stats
    }

    fn cpu_times(&self) -> Option<CpuTimes> {
        let stat = std::fs::read_to_string(self.proc_root.join("stat")).ok()?;
        let fields: Vec<u64> =
            stat.lines().next()?.strip_prefix("cpu ")?.split_whitespace().take(8).map(|f| f.parse().ok()).collect::<Option<_>>()?;
        if fields.len() < 5 {
            return None;
        }
        let total: u64 = fields.iter().sum();
        let busy = total.saturating_sub(fields[3] + fields[4]); // minus idle and iowait
        let cores = stat.lines().filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit)).count();
        // utime and stime are fields 14 and 15; the name before them may contain anything.
        let own = std::fs::read_to_string(self.proc_root.join("self/stat")).ok()?;
        let after_name: Vec<&str> = own.rsplit_once(')')?.1.split_whitespace().collect();
        let daemon = after_name.get(11)?.parse::<u64>().ok()? + after_name.get(12)?.parse::<u64>().ok()?;
        Some(CpuTimes { busy, total, daemon, cores: cores.max(1) as u64 })
    }

    /// The first thermal zone (by name) whose type mentions the CPU.
    fn cpu_temp(&self) -> Option<i16> {
        let mut zones: Vec<PathBuf> = std::fs::read_dir(self.sys_root.join("class/thermal"))
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("thermal_zone")))
            .collect();
        zones.sort();
        let zone = zones
            .iter()
            .find(|z| std::fs::read_to_string(z.join("type")).is_ok_and(|t| t.to_lowercase().contains("cpu")))?;
        let millidegrees = read_number(&zone.join("temp"))?;
        i16::try_from(millidegrees / 100).ok()
    }
}

fn permille(part: u64, whole: u64) -> u16 {
    u16::try_from(part * 1000 / whole).unwrap_or(u16::MAX)
}

fn read_number(path: &Path) -> Option<i64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn meminfo(path: &Path, key: &str) -> Option<u32> {
    let text = std::fs::read_to_string(path).ok()?;
    let line = text.lines().find(|l| l.starts_with(key))?;
    line[key.len()..].split_whitespace().next()?.parse().ok()
}

/// The `level` of wlan0 in /proc/net/wireless. The Kindle prints it as an
/// unsigned byte (190 = −66 dBm); 0 means no signal information.
fn wifi_dbm(path: &Path) -> Option<i8> {
    let text = std::fs::read_to_string(path).ok()?;
    let line = text.lines().find_map(|l| l.trim_start().strip_prefix("wlan0:"))?;
    let level: i32 = line.split_whitespace().nth(2)?.trim_end_matches('.').parse().ok()?;
    let dbm = if level > 127 { level - 256 } else { level };
    if dbm == 0 { None } else { i8::try_from(dbm).ok() }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tree {
        root: PathBuf,
    }

    impl Tree {
        fn new(name: &str) -> Tree {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/unit-tmp/sysstats").join(name);
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            Tree { root }
        }

        fn write(&self, rel: &str, text: &str) {
            let path = self.root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn proc(&self) -> PathBuf {
            self.root.join("proc")
        }

        fn sys(&self) -> PathBuf {
            self.root.join("sys")
        }

        fn battery(&self) -> PathBuf {
            self.root.join("bat")
        }

        /// `/proc/stat` with two cores; `cpu` fields user nice system idle iowait irq softirq steal.
        fn proc_stat(&self, f: [u64; 8]) {
            let line = f.iter().map(u64::to_string).collect::<Vec<_>>().join(" ");
            self.write("proc/stat", &format!("cpu  {line} 0 0\ncpu0 {line} 0 0\ncpu1 {line} 0 0\nintr 1 2 3\n"));
        }

        /// `/proc/self/stat`; the name has a space and a parenthesis, like a hostile comm.
        fn self_stat(&self, utime: u64, stime: u64) {
            let text = format!("23186 (kindle d) aemon) S 1 1 1 0 -1 4194560 100 0 0 0 {utime} {stime} 0 0 20 0 1 0 12345\n");
            self.write("proc/self/stat", &text);
        }

        /// Everything as read on the Kindle (22/11/2026).
        fn kindle(&self) {
            self.proc_stat([277427, 12526, 205428, 4302707, 5275, 0, 4235, 0]);
            self.self_stat(100, 0);
            self.write("proc/meminfo", "MemTotal:         987532 kB\nMemFree:          314376 kB\nMemAvailable:     489688 kB\n");
            self.write(
                "proc/net/wireless",
                "Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE\n face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22\n wlan0: 0000    0.  190.    0.       0      0      0      0      0        0\n",
            );
            self.write("sys/class/thermal/thermal_zone0/type", "mtktscpu\n");
            self.write("sys/class/thermal/thermal_zone0/temp", "24400\n");
            self.write("sys/class/thermal/thermal_zone1/type", "bd71827_bat\n");
            self.write("sys/class/thermal/thermal_zone1/temp", "2200\n");
            self.write("bat/current_now", "-161000\n");
            self.write("bat/current_avg", "-144000\n");
            self.write("bat/voltage_now", "4110000\n");
            self.write("bat/charge_now", "2388000\n");
        }

        fn stats(&self) -> SysStats {
            SysStats::new(self.proc(), self.sys(), Some(self.battery()))
        }
    }

    #[test]
    fn first_sample_has_no_cpu() {
        let tree = Tree::new("first");
        tree.kindle();
        let s = tree.stats().sample();
        assert_eq!((s.cpu_total_permille, s.cpu_daemon_permille), (None, None));
    }

    #[test]
    fn second_sample_reports_cpu_deltas() {
        let tree = Tree::new("deltas");
        tree.kindle();
        let mut stats = tree.stats();
        stats.sample();
        // +1000 ticks in all, 250 of them busy; the daemon used 20.
        tree.proc_stat([277427 + 250, 12526, 205428, 4302707 + 750, 5275, 0, 4235, 0]);
        tree.self_stat(115, 5);
        let s = stats.sample();
        assert_eq!(s.cpu_total_permille, Some(250));
        assert_eq!(s.cpu_daemon_permille, Some(40), "20 ticks of one core out of 500");
    }

    #[test]
    fn reads_kindle_values() {
        let tree = Tree::new("kindle");
        tree.kindle();
        let s = tree.stats().sample();
        assert_eq!(s.cpu_temp_decicelsius, Some(244));
        assert_eq!(s.mem_available_kb, Some(489688));
        assert_eq!(s.wifi_dbm, Some(-66));
        assert_eq!(s.battery_ma, Some(-161));
        assert_eq!(s.battery_avg_ma, Some(-144));
        assert_eq!(s.battery_mv, Some(4110));
        assert_eq!(s.charge_mah, Some(2388));
        assert_eq!((s.copy_window_us, s.copy_full_us, s.ink_latency_ms, s.ping_echo), (None, None, None, None));
    }

    #[test]
    fn thermal_picks_cpu_zone() {
        let tree = Tree::new("thermal");
        tree.write("sys/class/thermal/thermal_zone0/type", "bd71827_bat\n");
        tree.write("sys/class/thermal/thermal_zone0/temp", "2200\n");
        tree.write("sys/class/thermal/thermal_zone1/type", "mtktscpu\n");
        tree.write("sys/class/thermal/thermal_zone1/temp", "31500\n");
        assert_eq!(tree.stats().sample().cpu_temp_decicelsius, Some(315));
    }

    #[test]
    fn wifi_down_is_none() {
        let tree = Tree::new("wifi");
        tree.write("proc/net/wireless", "h1\nh2\n wlan0: 0000    0.    0.    0.       0      0      0      0      0        0\n");
        assert_eq!(tree.stats().sample().wifi_dbm, None);
        tree.write("proc/net/wireless", "h1\nh2\n");
        assert_eq!(tree.stats().sample().wifi_dbm, None);
    }

    #[test]
    fn missing_files_leave_fields_empty() {
        let tree = Tree::new("empty");
        let mut stats = SysStats::new(tree.proc(), tree.sys(), None);
        stats.sample();
        assert_eq!(stats.sample(), Stats::default());
    }
}
