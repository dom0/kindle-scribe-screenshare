//! The Kindle's battery, read from sysfs.
//!
//! The Scribe lists two `Battery` supplies: `bd71827_bat` has the charge,
//! `bq256xx-battery` (the charger's view) has no `capacity` at all.

use std::io;
use std::path::{Path, PathBuf};

use protocol::Battery;

/// The first supply under `root` (by name) that is a battery with a readable charge.
pub fn find_battery(root: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root).ok()?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    dirs.sort();
    dirs.into_iter().find(|dir| {
        std::fs::read_to_string(dir.join("type")).is_ok_and(|t| t.trim() == "Battery") && read_battery(dir).is_ok()
    })
}

/// Charge and power state of the battery in `dir`. A missing `status`
/// reads as not charging; a charge above 100 (gauge calibration) as 100.
pub fn read_battery(dir: &Path) -> io::Result<Battery> {
    let capacity = std::fs::read_to_string(dir.join("capacity"))?;
    let percent: u8 = capacity
        .trim()
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("capacity not a number: {capacity:?}")))?;
    let status = std::fs::read_to_string(dir.join("status")).unwrap_or_default();
    // "Full" means on external power too: the cable is in.
    let charging = matches!(status.trim(), "Charging" | "Full");
    Ok(Battery { percent: percent.min(100), charging })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A fresh fake `/sys/class/power_supply` for one test.
    fn root(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/unit-tmp/battery").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// One power supply with the given attribute files (each ends in a newline, like sysfs).
    fn supply(root: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, value) in files {
            std::fs::write(dir.join(file), format!("{value}\n")).unwrap();
        }
        dir
    }

    /// The Kindle Scribe's supplies (22/11/2026): two `Battery` entries, one without a charge.
    fn scribe(root: &Path) -> PathBuf {
        supply(root, "bd71827_ac", &[("type", "Mains"), ("online", "0")]);
        let good = supply(root, "bd71827_bat", &[("type", "Battery"), ("capacity", "80"), ("status", "Discharging")]);
        supply(root, "bq256xx-battery", &[("type", "Battery")]);
        supply(root, "bq256xx-charger", &[("type", "USB"), ("status", "Discharging")]);
        good
    }

    #[test]
    fn picks_the_battery_with_capacity() {
        let r = root("picks");
        let good = scribe(&r);
        assert_eq!(find_battery(&r), Some(good.clone()));
        supply(&r, "aaa-battery", &[("type", "Battery")]);
        assert_eq!(find_battery(&r), Some(good));
    }

    #[test]
    fn no_battery_found() {
        let r = root("none");
        supply(&r, "bd71827_ac", &[("type", "Mains")]);
        assert_eq!(find_battery(&r), None);
        assert_eq!(find_battery(&r.join("missing")), None);
    }

    #[test]
    fn reads_percent_and_charging() {
        let r = root("reads");
        let bat = scribe(&r);
        assert_eq!(read_battery(&bat).unwrap(), Battery { percent: 80, charging: false });
        for (status, charging) in [("Charging", true), ("Full", true), ("Not charging", false), ("Discharging", false)] {
            std::fs::write(bat.join("status"), format!("{status}\n")).unwrap();
            assert_eq!(read_battery(&bat).unwrap().charging, charging, "status {status}");
        }
        std::fs::remove_file(bat.join("status")).unwrap();
        assert_eq!(read_battery(&bat).unwrap(), Battery { percent: 80, charging: false });
    }

    #[test]
    fn capacity_above_100_is_clamped() {
        let r = root("clamp");
        let bat = supply(&r, "bat", &[("type", "Battery"), ("capacity", "101"), ("status", "Charging")]);
        assert_eq!(read_battery(&bat).unwrap(), Battery { percent: 100, charging: true });
    }

    #[test]
    fn non_numeric_capacity_is_an_error() {
        let r = root("nan");
        let bat = supply(&r, "bat", &[("type", "Battery"), ("capacity", "abc")]);
        assert!(read_battery(&bat).is_err());
        assert_eq!(find_battery(&r), None);
    }
}
