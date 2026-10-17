//! Where and how the (cropped, rotated) Kindle image goes in the window.

use eframe::egui::{Pos2, Rect, pos2, vec2};
use protocol::Rotation;

/// Part of the Kindle screen to show, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// Parses `X,Y,W,H`.
pub fn parse_crop(s: &str) -> Result<Crop, String> {
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    let [x, y, w, h] = parts.as_slice() else {
        return Err(format!("crop must be X,Y,W,H, got {s:?}"));
    };
    let num = |v: &str| v.parse::<usize>().map_err(|_| format!("not a number in crop {s:?}: {v:?}"));
    let crop = Crop { x: num(x)?, y: num(y)?, w: num(w)?, h: num(h)? };
    if crop.w == 0 || crop.h == 0 {
        return Err(format!("crop width and height must be > 0, got {s:?}"));
    }
    Ok(crop)
}

/// Destination rectangle plus the texture coordinates of its corners, in the
/// order top-left, top-right, bottom-right, bottom-left.
#[derive(Debug, PartialEq)]
pub struct Placement {
    pub rect: Rect,
    pub uv: [Pos2; 4],
}

/// Fits the cropped image, rotated, into `avail` keeping its aspect ratio.
/// `None` when there is nothing sensible to draw (empty window or crop).
pub fn place(src_w: usize, src_h: usize, crop: Option<Crop>, rotation: Rotation, avail: Rect) -> Option<Placement> {
    if src_w == 0 || src_h == 0 || !(avail.width() > 0.0 && avail.height() > 0.0) {
        return None;
    }
    let c = crop.unwrap_or(Crop { x: 0, y: 0, w: src_w, h: src_h });
    let (x0, y0) = (c.x.min(src_w), c.y.min(src_h));
    let x1 = c.x.saturating_add(c.w).min(src_w);
    let y1 = c.y.saturating_add(c.h).min(src_h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let (cw, ch) = ((x1 - x0) as f32, (y1 - y0) as f32);
    let k = rotation.as_u8() as usize;
    let (dw, dh) = if k % 2 == 1 { (ch, cw) } else { (cw, ch) };
    let scale = (avail.width() / dw).min(avail.height() / dh);
    let rect = Rect::from_center_size(avail.center(), vec2(dw * scale, dh * scale));
    let (u0, u1) = (x0 as f32 / src_w as f32, x1 as f32 / src_w as f32);
    let (v0, v1) = (y0 as f32 / src_h as f32, y1 as f32 / src_h as f32);
    let corners = [pos2(u0, v0), pos2(u1, v0), pos2(u1, v1), pos2(u0, v1)];
    // k quarter turns clockwise: destination corner i shows source corner i - k.
    let uv = std::array::from_fn(|i| corners[(i + 4 - k) % 4]);
    Some(Placement { rect, uv })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 1000.0))
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn fits_portrait_in_square_window_centered() {
        let p = place(1860, 2480, None, Rotation::R0, square()).unwrap();
        assert!(close(p.rect.min.x, 125.0) && close(p.rect.max.x, 875.0), "{:?}", p.rect);
        assert!(close(p.rect.min.y, 0.0) && close(p.rect.max.y, 1000.0), "{:?}", p.rect);
    }

    #[test]
    fn r90_swaps_aspect() {
        let p = place(1860, 2480, None, Rotation::R90, square()).unwrap();
        assert!(close(p.rect.width(), 1000.0) && close(p.rect.height(), 750.0), "{:?}", p.rect);
    }

    #[test]
    fn uv_permutation_for_r90() {
        let p = place(1860, 2480, None, Rotation::R90, square()).unwrap();
        assert_eq!(p.uv, [pos2(0.0, 1.0), pos2(0.0, 0.0), pos2(1.0, 0.0), pos2(1.0, 1.0)]);
    }

    #[test]
    fn crop_maps_to_uv_subrect() {
        let crop = Crop { x: 0, y: 100, w: 1860, h: 2000 };
        let p = place(1860, 2480, Some(crop), Rotation::R0, square()).unwrap();
        assert!(close(p.uv[0].x, 0.0) && close(p.uv[0].y, 100.0 / 2480.0), "{:?}", p.uv);
        assert!(close(p.uv[2].y, 2100.0 / 2480.0), "{:?}", p.uv);
    }

    #[test]
    fn zero_sized_window_returns_none() {
        let empty = Rect::from_min_size(Pos2::ZERO, vec2(0.0, 0.0));
        let thin = Rect::from_min_size(Pos2::ZERO, vec2(0.0, 500.0));
        assert_eq!(place(1860, 2480, None, Rotation::R0, empty), None);
        assert_eq!(place(1860, 2480, None, Rotation::R0, thin), None);
    }

    #[test]
    fn parse_crop_valid_and_invalid() {
        assert_eq!(parse_crop("0,0,10,10"), Ok(Crop { x: 0, y: 0, w: 10, h: 10 }));
        for bad in ["1,2,3", "a,b,c,d", "0,0,0,10"] {
            assert!(parse_crop(bad).is_err(), "{bad:?} accepted");
        }
    }
}
