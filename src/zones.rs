//! Pure geometry: turning column widths into screen rectangles.

pub const MAX_COLUMNS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn center_x(&self) -> i32 {
        self.x + self.w / 2
    }

    /// True when every edge is within `tolerance` pixels of `other`.
    pub fn is_close_to(&self, other: &Rect, tolerance: i32) -> bool {
        (self.x - other.x).abs() <= tolerance
            && (self.y - other.y).abs() <= tolerance
            && (self.x + self.w - other.x - other.w).abs() <= tolerance
            && (self.y + self.h - other.y - other.h).abs() <= tolerance
    }
}

pub fn validate_columns(columns: &[f64]) -> Result<(), String> {
    if columns.is_empty() || columns.len() > MAX_COLUMNS {
        return Err(format!("Use between 1 and {MAX_COLUMNS} widths."));
    }
    if columns.iter().any(|w| !(1.0..=10_000.0).contains(w)) {
        return Err("Each width must be 1 or more.".to_string());
    }
    Ok(())
}

/// Splits `area` into columns. Widths are relative, so they need not add up to 100.
/// `gap` is the space left around the outside and between neighbours.
pub fn split(area: Rect, columns: &[f64], gap: i32) -> Vec<Rect> {
    let total: f64 = columns.iter().sum();
    let (before, after) = (gap / 2, gap - gap / 2);
    let left = area.x + after;
    let width = f64::from(area.w - gap);
    let mut done = 0.0;
    let mut start = left;
    columns
        .iter()
        .map(|column| {
            done += column;
            let end = left + (width * done / total).round() as i32;
            let zone = Rect {
                x: start + before,
                y: area.y + gap,
                w: (end - start - gap).max(1),
                h: (area.h - 2 * gap).max(1),
            };
            start = end;
            zone
        })
        .collect()
}

/// Index of the zone whose middle is closest to `center_x`.
pub fn nearest(zones: &[Rect], center_x: i32) -> Option<usize> {
    (0..zones.len()).min_by_key(|&i| (zones[i].center_x() - center_x).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ULTRAWIDE: Rect = Rect { x: 0, y: 0, w: 5120, h: 1400 };

    #[test]
    fn splits_an_ultrawide_into_focus_layout() {
        let zones = split(ULTRAWIDE, &[25.0, 50.0, 25.0], 0);
        let spans: Vec<_> = zones.iter().map(|z| (z.x, z.w)).collect();
        assert_eq!(spans, [(0, 1280), (1280, 2560), (3840, 1280)]);
        assert!(zones.iter().all(|z| z.h == 1400));
    }

    #[test]
    fn columns_tile_exactly_when_widths_do_not_divide_evenly() {
        let area = Rect { x: -1921, y: 0, w: 1921, h: 1000 };
        let zones = split(area, &[1.0, 1.0, 1.0], 0);
        for pair in zones.windows(2) {
            assert_eq!(pair[0].x + pair[0].w, pair[1].x);
        }
        assert_eq!(zones[0].x, -1921);
        assert_eq!(zones[2].x + zones[2].w, 0);
    }

    #[test]
    fn gap_is_the_same_outside_and_between() {
        for gap in [1, 8, 9] {
            let zones = split(ULTRAWIDE, &[50.0, 50.0], gap);
            assert_eq!(zones[0].x, gap);
            assert_eq!(zones[1].x - (zones[0].x + zones[0].w), gap);
            assert_eq!(5120 - (zones[1].x + zones[1].w), gap);
            assert_eq!(zones[0].h, 1400 - 2 * gap);
        }
    }

    #[test]
    fn rejects_unusable_widths() {
        for bad in [&[][..], &[0.0, 100.0], &[-5.0, 5.0], &[f64::NAN], &[f64::INFINITY], &[1.0; 5]] {
            assert!(validate_columns(bad).is_err(), "{bad:?} should be rejected");
        }
        assert!(validate_columns(&[25.0, 50.0, 25.0]).is_ok());
    }

    #[test]
    fn finds_the_nearest_zone() {
        let zones = split(ULTRAWIDE, &[25.0, 50.0, 25.0], 0);
        assert_eq!(nearest(&zones, 100), Some(0));
        assert_eq!(nearest(&zones, 2600), Some(1));
        assert_eq!(nearest(&zones, 9000), Some(2));
        assert_eq!(nearest(&[], 0), None);
    }
}
