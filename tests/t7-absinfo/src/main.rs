//! T7: exact axis ranges of the Kindle input devices (EVIOCGABS / EVIOCGNAME).
//! Read-only: opens the devices O_RDONLY and only issues query ioctls.

use std::fs::File;
use std::os::fd::AsRawFd;

#[repr(C)]
#[derive(Default)]
struct InputAbsinfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

/// _IOC(_IOC_READ, 'E', nr, size) with the generic Linux encoding (ARM too).
const fn ior(nr: u32, size: usize) -> u32 {
    (2 << 30) | ((size as u32) << 16) | ((b'E' as u32) << 8) | nr
}

const AXES: &[(u32, &str)] = &[
    (0x00, "ABS_X"),
    (0x01, "ABS_Y"),
    (0x18, "ABS_PRESSURE"),
    (0x19, "ABS_DISTANCE"),
    (0x1a, "ABS_TILT_X"),
    (0x1b, "ABS_TILT_Y"),
    (0x2f, "ABS_MT_SLOT"),
    (0x35, "ABS_MT_POSITION_X"),
    (0x36, "ABS_MT_POSITION_Y"),
];

fn main() {
    for path in ["/dev/input/stylus", "/dev/input/event4", "/dev/input/touch"] {
        let file = match File::open(path) {
            Ok(f) => f,
            Err(e) => {
                println!("{path}: {e}");
                continue;
            }
        };
        let fd = file.as_raw_fd();
        let mut name = [0u8; 128];
        // SAFETY: EVIOCGNAME writes at most name.len() bytes into the buffer.
        let n = unsafe { libc::ioctl(fd, ior(0x06, name.len()) as _, name.as_mut_ptr()) };
        let name = if n > 0 { String::from_utf8_lossy(&name[..n as usize - 1]).into_owned() } else { "?".into() };
        println!("== {path} ({name})");
        for &(code, label) in AXES {
            let mut info = InputAbsinfo::default();
            // SAFETY: EVIOCGABS fills one input_absinfo; it fails for absent axes.
            let r = unsafe {
                libc::ioctl(fd, ior(0x40 + code, std::mem::size_of::<InputAbsinfo>()) as _, &mut info)
            };
            if r == 0 && (info.minimum != 0 || info.maximum != 0) {
                println!(
                    "  {label:<18} min {:>6} max {:>6} fuzz {:>3} flat {:>3} res {:>4} (now {})",
                    info.minimum, info.maximum, info.fuzz, info.flat, info.resolution, info.value
                );
            }
        }
    }
}
