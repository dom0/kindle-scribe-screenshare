/// An 8-bit grey screen image in RAM, laid out like the Kindle framebuffer:
/// `height` rows of `stride` bytes, of which the first `width` are visible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub data: Vec<u8>,
}

impl Frame {
    pub fn new(width: usize, height: usize, stride: usize, fill: u8) -> Frame {
        assert!(stride >= width, "stride {stride} < width {width}");
        Frame { width, height, stride, data: vec![fill; stride * height] }
    }

    pub fn pixel_mut(&mut self, x: usize, y: usize) -> &mut u8 {
        assert!(x < self.width && y < self.height, "pixel ({x}, {y}) outside the frame");
        &mut self.data[y * self.stride + x]
    }

    /// Fills a rectangle, clipped to the visible area (never the stride padding).
    pub fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, value: u8) {
        let x_end = x.saturating_add(w).min(self.width);
        let y_end = y.saturating_add(h).min(self.height);
        if x >= x_end {
            return;
        }
        for row in y..y_end {
            let start = row * self.stride;
            self.data[start + x..start + x_end].fill(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_rect_clips_to_visible_area() {
        let mut frame = Frame::new(4, 3, 6, 255);
        frame.fill_rect(2, 1, 10, 10, 0);
        for y in 0..3 {
            let row = &frame.data[y * 6..y * 6 + 6];
            let expected: &[u8] = if y == 0 { &[255; 6] } else { &[255, 255, 0, 0, 255, 255] };
            assert_eq!(row, expected, "row {y}");
        }
    }
}
