//! The Kindle screen as last received, rebuilt from protocol messages.

use protocol::{Message, Rotation};

/// Region of the canvas changed since the UI last uploaded it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirtyRect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl DirtyRect {
    fn union(self, other: DirtyRect) -> DirtyRect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let x_end = (self.x + self.w).max(other.x + other.w);
        let y_end = (self.y + self.h).max(other.y + other.h);
        DirtyRect { x, y, w: x_end - x, h: y_end - y }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum CanvasError {
    /// A tile arrived before any geometry.
    NoGeometry,
    /// A tile does not fit the canvas (or its pixel count is wrong).
    OutOfBounds,
}

/// 8-bit grey image, `width * height` bytes without stride.
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub rotation: Rotation,
    pub pixels: Vec<u8>,
    /// Bumped whenever size or rotation change: the UI rebuilds its texture.
    pub generation: u64,
    has_geometry: bool,
    dirty: Option<DirtyRect>,
}

impl Canvas {
    pub fn new() -> Canvas {
        Canvas {
            width: 0,
            height: 0,
            rotation: Rotation::R0,
            pixels: Vec::new(),
            generation: 0,
            has_geometry: false,
            dirty: None,
        }
    }

    pub fn apply(&mut self, msg: &Message) -> Result<(), CanvasError> {
        match msg {
            Message::Geometry { width, height, rotation } => {
                let (width, height) = (*width as usize, *height as usize);
                if !self.has_geometry || (width, height) != (self.width, self.height) {
                    self.width = width;
                    self.height = height;
                    self.pixels = vec![255; width * height];
                    self.dirty = Some(DirtyRect { x: 0, y: 0, w: width, h: height });
                    self.generation += 1;
                } else if *rotation != self.rotation {
                    self.generation += 1;
                }
                self.rotation = *rotation;
                self.has_geometry = true;
            }
            Message::Tile(tile) => {
                if !self.has_geometry {
                    return Err(CanvasError::NoGeometry);
                }
                let (x, y, w, h) = (tile.x as usize, tile.y as usize, tile.w as usize, tile.h as usize);
                if x + w > self.width || y + h > self.height || tile.pixels.len() != w * h {
                    return Err(CanvasError::OutOfBounds);
                }
                if w == 0 || h == 0 {
                    return Ok(());
                }
                for (row, src) in tile.pixels.chunks_exact(w).enumerate() {
                    let start = (y + row) * self.width + x;
                    self.pixels[start..start + w].copy_from_slice(src);
                }
                let rect = DirtyRect { x, y, w, h };
                self.dirty = Some(self.dirty.map_or(rect, |d| d.union(rect)));
            }
            Message::Hello { .. } | Message::FrameEnd { .. } | Message::RequestKeyframe => {}
        }
        Ok(())
    }

    pub fn take_dirty(&mut self) -> Option<DirtyRect> {
        self.dirty.take()
    }
}

impl Default for Canvas {
    fn default() -> Self {
        Canvas::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::Tile;

    fn geometry(width: u16, height: u16, rotation: Rotation) -> Message {
        Message::Geometry { width, height, rotation }
    }

    fn tile(x: u16, y: u16, value: u8) -> Message {
        Message::Tile(Tile { x, y, w: 64, h: 64, pixels: vec![value; 64 * 64] })
    }

    fn canvas_128x64() -> Canvas {
        let mut canvas = Canvas::new();
        canvas.apply(&geometry(128, 64, Rotation::R0)).unwrap();
        canvas
    }

    #[test]
    fn geometry_allocates_white_canvas() {
        let mut canvas = canvas_128x64();
        assert_eq!((canvas.width, canvas.height), (128, 64));
        assert_eq!(canvas.pixels.len(), 8192);
        assert!(canvas.pixels.iter().all(|&p| p == 255));
        assert_eq!(canvas.generation, 1);
        assert_eq!(canvas.take_dirty(), Some(DirtyRect { x: 0, y: 0, w: 128, h: 64 }));
    }

    #[test]
    fn tile_writes_pixels_and_marks_dirty() {
        let mut canvas = canvas_128x64();
        canvas.take_dirty();
        canvas.apply(&tile(64, 0, 0)).unwrap();
        assert_eq!(canvas.pixels[64], 0);
        assert_eq!(canvas.pixels[63], 255);
        assert_eq!(canvas.pixels[63 * 128 + 127], 0);
        assert_eq!(canvas.take_dirty(), Some(DirtyRect { x: 64, y: 0, w: 64, h: 64 }));
    }

    #[test]
    fn dirty_is_union_and_cleared_on_take() {
        let mut canvas = canvas_128x64();
        canvas.take_dirty();
        canvas.apply(&tile(0, 0, 0)).unwrap();
        canvas.apply(&tile(64, 0, 0)).unwrap();
        assert_eq!(canvas.take_dirty(), Some(DirtyRect { x: 0, y: 0, w: 128, h: 64 }));
        assert_eq!(canvas.take_dirty(), None);
    }

    #[test]
    fn tile_before_geometry_is_rejected() {
        let mut canvas = Canvas::new();
        assert_eq!(canvas.apply(&tile(0, 0, 0)), Err(CanvasError::NoGeometry));
        assert_eq!(canvas.take_dirty(), None);
    }

    #[test]
    fn tile_out_of_bounds_is_rejected_and_ignored() {
        let mut canvas = canvas_128x64();
        canvas.take_dirty();
        assert_eq!(canvas.apply(&tile(100, 0, 0)), Err(CanvasError::OutOfBounds));
        assert!(canvas.pixels.iter().all(|&p| p == 255));
        assert_eq!(canvas.take_dirty(), None);
    }

    #[test]
    fn rotation_change_keeps_pixels_bumps_generation() {
        let mut canvas = canvas_128x64();
        canvas.apply(&tile(0, 0, 0)).unwrap();
        canvas.apply(&geometry(128, 64, Rotation::R90)).unwrap();
        assert_eq!(canvas.rotation, Rotation::R90);
        assert_eq!(canvas.generation, 2);
        assert_eq!(canvas.pixels[0], 0);
    }
}
