//! Read-only access to the Kindle framebuffer (`/dev/fb0`).
//!
//! The memory is uncached (report R2): it is only ever copied row by row
//! into a RAM `Frame`, never scanned in place.

use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use sender::{Frame, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FbGeometry {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    /// First row shown (panning); the visible image starts there.
    pub yoffset: usize,
    pub virtual_height: usize,
    /// `fb0/rotate`: 3 portrait, 1 flipped portrait, 2 landscape.
    pub rotate: u32,
}

/// Copies `rect` of the visible image from framebuffer memory `src` into
/// `dst` (same width, height and stride as `geo`), one row at a time. The
/// rect is clamped to the image and rows beyond `src` are skipped.
pub fn copy_rect(src: &[u8], geo: &FbGeometry, dst: &mut Frame, rect: Rect) {
    let rect = rect.clamp_to(geo.width.min(dst.width), geo.height.min(dst.height));
    if rect.is_empty() {
        return;
    }
    for y in rect.y..rect.y + rect.h {
        let start = (geo.yoffset + y) * geo.stride + rect.x;
        let Some(row) = src.get(start..start + rect.w) else {
            break;
        };
        let out = y * dst.stride + rect.x;
        dst.data[out..out + rect.w].copy_from_slice(row);
    }
}

/// Hash of one visible row in `row_step`: a cheap "did the screen change?"
/// check. Each row is copied to RAM before hashing (the memory is uncached).
pub fn sample_rows(src: &[u8], geo: &FbGeometry, row_step: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut row = Vec::with_capacity(geo.width);
    for y in (0..geo.height).step_by(row_step.max(1)) {
        let start = (geo.yoffset + y) * geo.stride;
        let Some(src_row) = src.get(start..start + geo.width) else {
            break;
        };
        row.clear();
        row.extend_from_slice(src_row);
        row.hash(&mut hasher);
    }
    hasher.finish()
}

/// `struct fb_var_screeninfo` from linux/fb.h: 40 `__u32` fields.
#[repr(C)]
struct VarScreenInfo([u32; 40]);

const FBIOGET_VSCREENINFO: u32 = 0x4600;
const XRES: usize = 0;
const YRES: usize = 1;
const YRES_VIRTUAL: usize = 3;
const YOFFSET: usize = 5;
const BITS_PER_PIXEL: usize = 6;
const ROTATE: usize = 34;

pub struct FbDevice {
    file: File,
    stride_path: PathBuf,
    map: *mut libc::c_void,
    map_len: usize,
    geometry: FbGeometry,
}

impl FbDevice {
    pub fn open(path: &Path) -> io::Result<FbDevice> {
        let file = File::open(path)?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("fb0");
        let stride_path = PathBuf::from(format!("/sys/class/graphics/{name}/stride"));
        let geometry = FbGeometry { width: 0, height: 0, stride: 0, yoffset: 0, virtual_height: 0, rotate: 0 };
        let mut dev = FbDevice { file, stride_path, map: std::ptr::null_mut(), map_len: 0, geometry };
        dev.refresh()?;
        Ok(dev)
    }

    pub fn geometry(&self) -> FbGeometry {
        self.geometry
    }

    /// Re-reads the geometry (it changes with the rotation) and remaps the
    /// memory when its size changes.
    pub fn refresh(&mut self) -> io::Result<FbGeometry> {
        let geo = self.read_geometry()?;
        let len = geo.stride * geo.virtual_height;
        if len != self.map_len {
            self.unmap();
            // SAFETY: read-only shared mapping of the framebuffer device.
            let map = unsafe {
                libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, self.file.as_raw_fd(), 0)
            };
            if map == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            self.map = map;
            self.map_len = len;
        }
        self.geometry = geo;
        Ok(geo)
    }

    pub fn copy_into(&self, dst: &mut Frame, rect: Rect) {
        if self.map.is_null() {
            return;
        }
        // SAFETY: the mapping is map_len bytes and stays valid until unmap.
        let src = unsafe { std::slice::from_raw_parts(self.map as *const u8, self.map_len) };
        copy_rect(src, &self.geometry, dst, rect);
    }

    /// The geometry as the driver reports it now, without remapping.
    pub fn current(&self) -> io::Result<FbGeometry> {
        self.read_geometry()
    }

    pub fn probe(&self, row_step: usize) -> u64 {
        if self.map.is_null() {
            return 0;
        }
        // SAFETY: the mapping is map_len bytes and stays valid until unmap.
        let src = unsafe { std::slice::from_raw_parts(self.map as *const u8, self.map_len) };
        sample_rows(src, &self.geometry, row_step)
    }

    fn read_geometry(&self) -> io::Result<FbGeometry> {
        let mut info = VarScreenInfo([0; 40]);
        // SAFETY: FBIOGET_VSCREENINFO fills one fb_var_screeninfo.
        let r = unsafe { libc::ioctl(self.file.as_raw_fd(), FBIOGET_VSCREENINFO as _, &mut info) };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
        let v = &info.0;
        if v[BITS_PER_PIXEL] != 8 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} bpp, expected 8", v[BITS_PER_PIXEL])));
        }
        let stride: usize = fs::read_to_string(&self.stride_path)?
            .trim()
            .parse()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("stride: {e}")))?;
        let geo = FbGeometry {
            width: v[XRES] as usize,
            height: v[YRES] as usize,
            stride,
            yoffset: v[YOFFSET] as usize,
            virtual_height: v[YRES_VIRTUAL] as usize,
            rotate: v[ROTATE],
        };
        if geo.stride < geo.width || geo.virtual_height < geo.yoffset + geo.height {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("inconsistent geometry {geo:?}")));
        }
        Ok(geo)
    }

    fn unmap(&mut self) {
        if !self.map.is_null() {
            // SAFETY: unmapping exactly what refresh mapped.
            unsafe { libc::munmap(self.map, self.map_len) };
            self.map = std::ptr::null_mut();
            self.map_len = 0;
        }
    }
}

impl Drop for FbDevice {
    fn drop(&mut self) {
        self.unmap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geo(yoffset: usize, virtual_height: usize) -> FbGeometry {
        FbGeometry { width: 4, height: 3, stride: 6, yoffset, virtual_height, rotate: 3 }
    }

    fn visible_rows(frame: &Frame) -> Vec<Vec<u8>> {
        frame.data.chunks(frame.stride).map(|r| r[..frame.width].to_vec()).collect()
    }

    #[test]
    fn copy_rect_copies_rows_with_stride() {
        let src: Vec<u8> = (0..18).collect();
        let mut dst = Frame::new(4, 3, 6, 255);
        copy_rect(&src, &geo(0, 3), &mut dst, Rect { x: 1, y: 1, w: 2, h: 2 });
        assert_eq!(visible_rows(&dst), vec![vec![255; 4], vec![255, 7, 8, 255], vec![255, 13, 14, 255]]);
        assert!(dst.data.chunks(6).all(|r| r[4..] == [255, 255]), "padding touched");
    }

    #[test]
    fn copy_rect_respects_yoffset() {
        let src: Vec<u8> = (0..36).collect();
        let mut dst = Frame::new(4, 3, 6, 255);
        copy_rect(&src, &geo(3, 6), &mut dst, Rect { x: 0, y: 0, w: 4, h: 3 });
        assert_eq!(visible_rows(&dst)[0], vec![18, 19, 20, 21]);
    }

    #[test]
    fn sample_rows_sees_sampled_rows_only() {
        let geo = FbGeometry { width: 4, height: 4, stride: 6, yoffset: 0, virtual_height: 4, rotate: 3 };
        let mut src: Vec<u8> = (0..24).collect();
        let base = sample_rows(&src, &geo, 2);
        src[6] = 99; // row 1: not sampled with step 2
        assert_eq!(sample_rows(&src, &geo, 2), base);
        src[12] = 99; // row 2: sampled
        assert_ne!(sample_rows(&src, &geo, 2), base);
        src[16] = 77; // padding of row 2: never looked at
        let with_padding = sample_rows(&src, &geo, 2);
        src[16] = 0;
        assert_eq!(sample_rows(&src, &geo, 2), with_padding);
        let _ = sample_rows(&src[..10], &geo, 1); // short source: no panic
    }

    #[test]
    fn copy_rect_never_reads_past_source() {
        let src: Vec<u8> = (0..10).collect();
        let mut dst = Frame::new(4, 3, 6, 255);
        copy_rect(&src, &geo(0, 3), &mut dst, Rect { x: 0, y: 0, w: 100, h: 100 });
        assert_eq!(visible_rows(&dst), vec![vec![0, 1, 2, 3], vec![6, 7, 8, 9], vec![255; 4]]);
    }
}
