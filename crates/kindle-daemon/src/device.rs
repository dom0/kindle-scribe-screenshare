//! The real devices behind `Screen` and `PenInput`.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

use sender::{Frame, Rect};

use crate::daemon::{PenInput, Screen};
use crate::fb::{FbDevice, FbGeometry};
use crate::mapping::PenRanges;
use crate::pen::{BTN_TOOL_PEN, BTN_TOUCH, EVENT_SIZE, PenState, PenTracker, parse_events};

impl Screen for FbDevice {
    fn refresh(&mut self) -> io::Result<FbGeometry> {
        FbDevice::refresh(self)
    }

    fn current(&mut self) -> io::Result<FbGeometry> {
        FbDevice::current(self)
    }

    fn copy_into(&self, dst: &mut Frame, rect: Rect) {
        FbDevice::copy_into(self, dst, rect)
    }
}

/// The digitizer, read-only and non-blocking; never grabbed, so the
/// Notebook keeps receiving the same events.
pub struct EvdevPen {
    file: File,
    buf: Vec<u8>,
    seeded: bool,
}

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

/// `_IOC(_IOC_READ, 'E', nr, size)`.
const fn eviocg(nr: u32, size: usize) -> u32 {
    (2 << 30) | ((size as u32) << 16) | ((b'E' as u32) << 8) | nr
}

impl EvdevPen {
    pub fn open(path: &Path) -> io::Result<EvdevPen> {
        let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path)?;
        Ok(EvdevPen { file, buf: vec![0; 64 * EVENT_SIZE], seeded: false })
    }

    fn absinfo(&self, code: u32) -> io::Result<InputAbsinfo> {
        let mut info = InputAbsinfo::default();
        let request = eviocg(0x40 + code, std::mem::size_of::<InputAbsinfo>());
        // SAFETY: EVIOCGABS fills one input_absinfo.
        let r = unsafe { libc::ioctl(self.file.as_raw_fd(), request as _, &mut info) };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info)
    }

    pub fn ranges(&self) -> io::Result<PenRanges> {
        Ok(PenRanges { max_x: self.absinfo(0)?.maximum, max_y: self.absinfo(1)?.maximum })
    }

    /// Current proximity, contact and position, read from the device
    /// (EVIOCGKEY and EVIOCGABS values; read-only, no grab).
    pub fn query_state(&self) -> io::Result<PenState> {
        let mut keys = [0u8; 96]; // KEY_MAX 0x2ff → 768 bits
        // SAFETY: EVIOCGKEY writes at most keys.len() bytes.
        let r = unsafe { libc::ioctl(self.file.as_raw_fd(), eviocg(0x18, keys.len()) as _, keys.as_mut_ptr()) };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        let down = |code: u16| keys[code as usize / 8] & (1 << (code % 8)) != 0;
        let (tool, touching) = (down(BTN_TOOL_PEN), down(BTN_TOUCH));
        let raw = (self.absinfo(0)?.value, self.absinfo(1)?.value);
        Ok(PenState { near: tool || touching, touching, raw })
    }
}

impl PenInput for EvdevPen {
    fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        let mut fd = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = timeout.as_millis().min(i32::MAX as u128) as libc::c_int;
        // SAFETY: one valid pollfd.
        let r = unsafe { libc::poll(&mut fd, 1, ms) };
        if r < 0 {
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
        Ok(())
    }

    fn drain(&mut self, tracker: &mut PenTracker) -> io::Result<()> {
        if !self.seeded {
            tracker.seed(self.query_state()?);
            self.seeded = true;
        }
        loop {
            match self.file.read(&mut self.buf) {
                Ok(0) => break,
                Ok(n) => {
                    for ev in parse_events(&self.buf[..n]) {
                        tracker.feed(ev);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        if tracker.take_resync() {
            tracker.seed(self.query_state()?);
        }
        Ok(())
    }
}
