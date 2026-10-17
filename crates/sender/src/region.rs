//! Rectangles of the screen and which part of a frame was refreshed.

/// A rectangle in screen pixels; `w == 0 || h == 0` is empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl Rect {
    pub fn full(width: usize, height: usize) -> Rect {
        Rect { x: 0, y: 0, w: width, h: height }
    }

    pub fn is_empty(self) -> bool {
        self.w == 0 || self.h == 0
    }

    pub fn union(self, other: Rect) -> Rect {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let x_end = (self.x + self.w).max(other.x + other.w);
        let y_end = (self.y + self.h).max(other.y + other.h);
        Rect { x, y, w: x_end - x, h: y_end - y }
    }

    /// Intersection with the `width` x `height` image.
    pub fn clamp_to(self, width: usize, height: usize) -> Rect {
        let x = self.x.min(width);
        let y = self.y.min(height);
        let x_end = self.x.saturating_add(self.w).min(width);
        let y_end = self.y.saturating_add(self.h).min(height);
        Rect { x, y, w: x_end - x, h: y_end - y }
    }

    /// Grown by `margin` on every side, then clamped to the image.
    pub fn expand_clamped(self, margin: usize, width: usize, height: usize) -> Rect {
        let x = self.x.saturating_sub(margin);
        let y = self.y.saturating_sub(margin);
        let x_end = self.x.saturating_add(self.w).saturating_add(margin);
        let y_end = self.y.saturating_add(self.h).saturating_add(margin);
        Rect { x, y, w: x_end - x, h: y_end - y }.clamp_to(width, height)
    }
}

/// Which part of a frame the source refreshed for this send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Nothing was captured: send only the `FrameEnd` heartbeat.
    Nothing,
    /// Only this rectangle (tile-aligned) is fresh.
    Rect(Rect),
    /// The whole frame is fresh.
    Full,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_union() {
        let a = Rect { x: 10, y: 10, w: 5, h: 5 };
        let b = Rect { x: 0, y: 20, w: 5, h: 5 };
        assert_eq!(a.union(b), Rect { x: 0, y: 10, w: 15, h: 15 });
    }

    #[test]
    fn rect_expand_clamped() {
        let r = Rect { x: 500, y: 600, w: 10, h: 10 };
        assert_eq!(r.expand_clamped(96, 1860, 2480), Rect { x: 404, y: 504, w: 202, h: 202 });
        let corner = Rect { x: 5, y: 5, w: 1, h: 1 };
        assert_eq!(corner.expand_clamped(96, 1860, 2480), Rect { x: 0, y: 0, w: 102, h: 102 });
    }
}
