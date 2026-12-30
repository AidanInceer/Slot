//! Smooth rounded boxes, drawn straight into pixels.

use crate::scene::Area;

/// Pixels as 0x00RRGGBB, top row first.
pub struct Pixels<'a> {
    pub data: &'a mut [u32],
    pub width: usize,
}

/// How far a point is outside a rounded box; negative inside.
fn distance(x: f32, y: f32, at: Area, radius: f32) -> f32 {
    let dx = (x - (at.x + at.w / 2.0)).abs() - (at.w / 2.0 - radius);
    let dy = (y - (at.y + at.h / 2.0)).abs() - (at.h / 2.0 - radius);
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
}

/// The share of a pixel, from 0 to 1, that a rounded box covers.
pub fn coverage(x: usize, y: usize, at: Area, radius: f32) -> f32 {
    (0.5 - distance(x as f32 + 0.5, y as f32 + 0.5, at, radius)).clamp(0.0, 1.0)
}

fn blend(under: u32, over: u32, amount: f32) -> u32 {
    let mix = |shift: u32| {
        let (a, b) = ((under >> shift & 0xFF) as f32, (over >> shift & 0xFF) as f32);
        ((a + (b - a) * amount).round() as u32) << shift
    };
    mix(16) | mix(8) | mix(0)
}

impl Pixels<'_> {
    /// Areas are in real pixels. The outline is drawn inside the edge.
    pub fn rounded_box(&mut self, at: Area, radius: f32, fill: Option<u32>, outline: Option<(u32, f32)>) {
        let height = self.data.len().checked_div(self.width).unwrap_or(0);
        let radius = radius.clamp(0.0, at.w.min(at.h).max(0.0) / 2.0);
        let from = |v: f32| v.floor().max(0.0) as usize;
        let to = |v: f32, limit: usize| (v.ceil().max(0.0) as usize).min(limit);
        for y in from(at.y)..to(at.bottom(), height) {
            for x in from(at.x)..to(at.right(), self.width) {
                let outer = coverage(x, y, at, radius);
                if outer == 0.0 {
                    continue;
                }
                let pixel = &mut self.data[y * self.width + x];
                let inner = match outline {
                    Some((_, width)) => coverage(x, y, at.inset(width), (radius - width).max(0.0)),
                    None => outer,
                };
                if let Some(fill) = fill {
                    *pixel = blend(*pixel, fill, outer);
                }
                if let Some((color, _)) = outline {
                    *pixel = blend(*pixel, color, (outer - inner).max(0.0));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::area;

    #[test]
    fn draws_crisp_edges_and_smooth_corners() {
        let mut data = vec![0u32; 40 * 20];
        let mut pixels = Pixels { data: &mut data, width: 40 };
        pixels.rounded_box(area(4.0, 4.0, 30.0, 12.0), 6.0, Some(0xFF_FFFF), Some((0xFF_0000, 1.0)));
        let at = |x: usize, y: usize| data[y * 40 + x];
        assert_eq!(at(20, 10), 0xFF_FFFF);
        assert_eq!(at(20, 4), 0xFF_0000);
        assert_eq!(at(20, 3), 0);
        assert_eq!(at(4, 4), 0);
        assert_eq!((at(3, 10), at(34, 10)), (0, 0));
    }

    #[test]
    fn stays_inside_the_picture() {
        let mut data = vec![0u32; 100];
        let mut pixels = Pixels { data: &mut data, width: 10 };
        pixels.rounded_box(area(-20.0, -20.0, 100.0, 100.0), 4.0, Some(0x12_3456), None);
        pixels.rounded_box(area(50.0, 50.0, 5.0, 5.0), 4.0, Some(1), None);
        pixels.rounded_box(area(2.0, 2.0, 0.0, 0.0), 4.0, Some(1), None);
        assert!(data.iter().all(|&p| p == 0x12_3456));
    }
}
