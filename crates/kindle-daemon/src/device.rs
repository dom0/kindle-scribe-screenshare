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
use crate::pen::{EVENT_SIZE, PenTracker, parse_events};

impl Screen for FbDevice {
    fn refresh(&mut self) -> io::Result<FbGeometry> {
        FbDevice::refresh(self)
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
        Ok(EvdevPen { file, buf: vec![0; 64 * EVENT_SIZE] })
    }

    fn abs_max(&self, code: u32) -> io::Result<i32> {
        let mut info = InputAbsinfo::default();
        let request = eviocg(0x40 + code, std::mem::size_of::<InputAbsinfo>());
        // SAFETY: EVIOCGABS fills one input_absinfo.
        let r = unsafe { libc::ioctl(self.file.as_raw_fd(), request as _, &mut info) };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.maximum)
    }

    pub fn ranges(&self) -> io::Result<PenRanges> {
        Ok(PenRanges { max_x: self.abs_max(0)?, max_y: self.abs_max(1)? })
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
        loop {
            match self.file.read(&mut self.buf) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    for ev in parse_events(&self.buf[..n]) {
                        tracker.feed(ev);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }
}
