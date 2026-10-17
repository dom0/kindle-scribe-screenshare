//! T8: how long after a finger swipe does the framebuffer change?
//! Read-only: touch opened O_RDONLY|O_NONBLOCK (no grab), framebuffer mapped
//! PROT_READ. Every 20 ms it hashes one row in 16 (~3 ms of copying) and logs
//! changes; touch down/up come from ABS_MT_TRACKING_ID. Runs for 30 s.

use std::collections::hash_map::DefaultHasher;
use std::fs::OpenOptions;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use kindle_daemon::fb::FbDevice;
use kindle_daemon::pen::{EVENT_SIZE, parse_events};
use sender::{Frame, Rect};

const EV_ABS: u16 = 3;
const ABS_MT_TRACKING_ID: u16 = 57;
const ROW_STEP: usize = 16;

fn main() -> std::io::Result<()> {
    let fb = FbDevice::open(Path::new("/dev/fb0"))?;
    let geo = fb.geometry();
    let mut frame = Frame::new(geo.width, geo.height, geo.stride, 255);
    let mut touch = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open("/dev/input/touch")?;
    let mut buf = vec![0u8; 64 * EVENT_SIZE];
    println!("# geometry {geo:?}; sampling 1 row in {ROW_STEP} every 20 ms for 30 s after the first touch");

    let sample = |frame: &mut Frame| -> u64 {
        let mut h = DefaultHasher::new();
        for y in (0..geo.height).step_by(ROW_STEP) {
            fb.copy_into(frame, Rect { x: 0, y, w: geo.width, h: 1 });
            frame.data[y * frame.stride..y * frame.stride + frame.width].hash(&mut h);
        }
        h.finish()
    };

    // Wait (up to 5 min) for the first touch, then record for 30 s.
    let waited = Instant::now();
    'wait: while waited.elapsed() < Duration::from_secs(300) {
        if let Ok(n) = touch.read(&mut buf)
            && n > 0
        {
            break 'wait;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("     0 first touch (recording starts)");
    let start = Instant::now();
    let ms = || start.elapsed().as_millis();
    let mut last_hash = sample(&mut frame);
    let mut next_sample = Instant::now();
    let mut fingers_down = 0i32;
    while start.elapsed() < Duration::from_secs(30) {
        loop {
            match touch.read(&mut buf) {
                Ok(n) if n > 0 => {
                    for ev in parse_events(&buf[..n]) {
                        if ev.kind == EV_ABS && ev.code == ABS_MT_TRACKING_ID {
                            if ev.value >= 0 {
                                fingers_down += 1;
                                println!("{:6} touch down", ms());
                            } else {
                                fingers_down = (fingers_down - 1).max(0);
                                println!("{:6} touch up", ms());
                            }
                        }
                    }
                }
                _ => break,
            }
        }
        if Instant::now() >= next_sample {
            let t0 = Instant::now();
            let h = sample(&mut frame);
            if h != last_hash {
                println!("{:6} fb change (sample took {} us)", ms(), t0.elapsed().as_micros());
                last_hash = h;
            }
            next_sample += Duration::from_millis(20);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("# done, fingers still down: {fingers_down}");
    Ok(())
}
