use protocol::Tile;
use xxhash_rust::xxh3::xxh3_64;

use crate::Frame;

/// Splits the screen into a grid of square tiles and reports the ones whose
/// content changed since the previous call. Each tile's visible bytes are
/// copied into a scratch buffer and hashed there. `Frame` is already in RAM:
/// copying the uncached framebuffer into it, in row-sized blocks, is the
/// `FrameSource`'s job (`capture`), never the differ's.
pub struct TileDiffer {
    width: usize,
    height: usize,
    tile: usize,
    cols: usize,
    hashes: Vec<Option<u64>>,
    scratch: Vec<u8>,
}

impl TileDiffer {
    pub fn new(width: usize, height: usize, tile: usize) -> TileDiffer {
        assert!(tile > 0 && tile <= u16::MAX as usize, "bad tile size {tile}");
        let cols = width.div_ceil(tile);
        let rows = height.div_ceil(tile);
        TileDiffer {
            width,
            height,
            tile,
            cols,
            hashes: vec![None; cols * rows],
            scratch: Vec::with_capacity(tile * tile),
        }
    }

    /// Forgets every hash, so the next `diff` returns all tiles (a keyframe).
    pub fn reset(&mut self) {
        self.hashes.fill(None);
    }

    /// Changed tiles in row-major order; edge tiles are partial.
    pub fn diff(&mut self, frame: &Frame) -> Vec<Tile> {
        assert_eq!(
            (frame.width, frame.height),
            (self.width, self.height),
            "frame size differs from the differ's"
        );
        let mut changed = Vec::new();
        for (i, slot) in self.hashes.iter_mut().enumerate() {
            let x = (i % self.cols) * self.tile;
            let y = (i / self.cols) * self.tile;
            let w = self.tile.min(self.width - x);
            let h = self.tile.min(self.height - y);
            self.scratch.clear();
            for row in y..y + h {
                let start = row * frame.stride + x;
                self.scratch.extend_from_slice(&frame.data[start..start + w]);
            }
            let hash = xxh3_64(&self.scratch);
            if *slot != Some(hash) {
                *slot = Some(hash);
                changed.push(Tile {
                    x: x as u16,
                    y: y as u16,
                    w: w as u16,
                    h: h as u16,
                    pixels: self.scratch.clone(),
                });
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kindle_frame() -> Frame {
        Frame::new(1860, 2480, 1872, 255)
    }

    fn primed() -> (Frame, TileDiffer) {
        let frame = kindle_frame();
        let mut differ = TileDiffer::new(1860, 2480, 64);
        differ.diff(&frame);
        (frame, differ)
    }

    #[test]
    fn first_diff_covers_frame_exactly() {
        let tiles = TileDiffer::new(1860, 2480, 64).diff(&kindle_frame());
        assert_eq!(tiles.len(), 30 * 39);
        let area: usize = tiles.iter().map(|t| t.w as usize * t.h as usize).sum();
        assert_eq!(area, 1860 * 2480);
        let last = tiles.last().unwrap();
        assert_eq!((last.x, last.y, last.w, last.h), (1856, 2432, 4, 48));
    }

    #[test]
    fn unchanged_frame_yields_nothing() {
        let (frame, mut differ) = primed();
        assert!(differ.diff(&frame).is_empty());
    }

    #[test]
    fn single_pixel_change_yields_one_tile() {
        let (mut frame, mut differ) = primed();
        *frame.pixel_mut(100, 200) = 0;
        let tiles = differ.diff(&frame);
        assert_eq!(tiles.len(), 1);
        let t = &tiles[0];
        assert_eq!((t.x, t.y, t.w, t.h), (64, 192, 64, 64));
        assert_eq!(t.pixels[8 * 64 + 36], 0);
    }

    #[test]
    fn stride_padding_is_ignored() {
        let (mut frame, mut differ) = primed();
        frame.data[1865] = 0;
        assert!(differ.diff(&frame).is_empty());
    }

    #[test]
    fn reset_forces_keyframe() {
        let (frame, mut differ) = primed();
        differ.reset();
        assert_eq!(differ.diff(&frame).len(), 1170);
    }
}
