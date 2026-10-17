//! Raw pen coordinates → screen pixels for each framebuffer rotation
//! (measured on the device: report §4, tests T4/T6/T6b/T7).

use sender::Rect;

/// Maximum raw values of the digitizer axes (from `EVIOCGABS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PenRanges {
    pub max_x: i32,
    pub max_y: i32,
}

/// Screen pixel under the raw pen position, clamped to the screen.
/// `rotate` is `fb0/rotate`: 3 portrait, 1 flipped portrait, 2 landscape,
/// 0 the other landscape (not measured; by symmetry).
pub fn pen_to_screen(raw: (i32, i32), ranges: PenRanges, rotate: u32, width: usize, height: usize) -> (usize, usize) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let (mx, my) = (i64::from(ranges.max_x.max(1)), i64::from(ranges.max_y.max(1)));
    let x = i64::from(raw.0).clamp(0, mx);
    let y = i64::from(raw.1).clamp(0, my);
    let (w, h) = (width as i64, height as i64);
    let (sx, sy) = match rotate & 3 {
        3 => (x * w / mx, y * h / my),
        1 => ((mx - x) * w / mx, (my - y) * h / my),
        2 => ((my - y) * w / my, x * h / mx),
        _ => (y * w / my, (mx - x) * h / mx),
    };
    (sx.clamp(0, w - 1) as usize, sy.clamp(0, h - 1) as usize)
}

/// Screen rectangle covering a box of raw positions (corners included).
pub fn raw_box_to_rect(
    min: (i32, i32),
    max: (i32, i32),
    ranges: PenRanges,
    rotate: u32,
    width: usize,
    height: usize,
) -> Rect {
    let a = pen_to_screen(min, ranges, rotate, width, height);
    let b = pen_to_screen(max, ranges, rotate, width, height);
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    Rect { x: x0, y: y0, w: x1 - x0 + 1, h: y1 - y0 + 1 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sender::Rect;

    const RANGES: PenRanges = PenRanges { max_x: 15624, max_y: 20832 };

    #[test]
    fn portrait_maps_raw_to_pixels() {
        assert_eq!(pen_to_screen((136, 205), RANGES, 3, 1860, 2480), (16, 24));
        assert_eq!(pen_to_screen((7812, 10416), RANGES, 3, 1860, 2480), (930, 1240));
    }

    #[test]
    fn flipped_portrait_inverts_both_axes() {
        assert_eq!(pen_to_screen((15405, 20591), RANGES, 1, 1860, 2480), (26, 28));
        assert_eq!(pen_to_screen((296, 371), RANGES, 1, 1860, 2480), (1824, 2435));
    }

    #[test]
    fn landscape_swaps_axes() {
        assert_eq!(pen_to_screen((99, 20481), RANGES, 2, 2480, 1860), (41, 11));
        assert_eq!(pen_to_screen((160, 0), RANGES, 2, 2480, 1860), (2479, 19));
        assert_eq!(pen_to_screen((15356, 20391), RANGES, 2, 2480, 1860), (52, 1828));
    }

    #[test]
    fn pen_mapping_is_clamped_for_every_rotation() {
        for rotate in 0..=7u32 {
            let (w, h) = if rotate % 2 == 1 { (1860, 2480) } else { (2480, 1860) };
            for raw in [(-50, -50), (0, 0), (15624, 20832), (99999, 99999)] {
                let (x, y) = pen_to_screen(raw, RANGES, rotate, w, h);
                assert!(x < w && y < h, "rotate {rotate} raw {raw:?} -> ({x}, {y}) outside {w}x{h}");
            }
        }
    }

    #[test]
    fn raw_box_maps_to_screen_rect() {
        let rect = raw_box_to_rect((99, 20391), (15356, 20481), RANGES, 2, 2480, 1860);
        assert_eq!(rect, Rect { x: 41, y: 11, w: 12, h: 1818 });
    }
}
