//! Compare what you picked (M47 C3): 2 to 6 picked pictures side by side, zoomed and panned together, taken out one
//! at a time until the pick is left. Pure: the tiling and the list. One zoom state drives every tile (`compare.rs`'s
//! maths, per tile), so a wheel or drag over any of them moves them all the same. It has no clock.

use crate::compare::{Rect, fitted};
use crate::zoom::View;

/// The most pictures a survey holds (and keys 1 to 6 reach).
pub const MAX: usize = 6;

/// `n` equal cells in `area` (width, height) with `gap` between them, row-major: the column count (1..=n) that
/// makes the smallest drawn picture largest, each picture fitted whole in its cell by its aspect (width over
/// height; an unknown or bad one counts as square). On a tie, fewer columns.
#[must_use]
pub fn tiles(n: usize, area: (f32, f32), aspects: &[f32], gap: f32) -> Vec<Rect> {
    if n == 0 || area.0 <= 0.0 || area.1 <= 0.0 {
        return Vec::new();
    }
    let aspect = |i: usize| {
        aspects
            .get(i)
            .copied()
            .filter(|a| a.is_finite() && *a > 0.0)
            .unwrap_or(1.0)
    };
    #[allow(clippy::cast_precision_loss)] // at most six
    let cell = |cols: usize| {
        let rows = n.div_ceil(cols);
        (
            ((area.0 - gap * (cols - 1) as f32) / cols as f32).max(0.0),
            ((area.1 - gap * (rows - 1) as f32) / rows as f32).max(0.0),
        )
    };
    // the smallest picture's drawn area with `cols` columns
    let smallest = |cols: usize| {
        let (w, h) = cell(cols);
        (0..n)
            .map(|i| {
                let a = aspect(i);
                let fit = (w / a).min(h);
                fit * fit * a
            })
            .fold(f32::INFINITY, f32::min)
    };
    let mut best = 1;
    for cols in 2..=n {
        if smallest(cols) > smallest(best) {
            best = cols;
        }
    }
    let (w, h) = cell(best);
    #[allow(clippy::cast_precision_loss)]
    (0..n)
        .map(|i| {
            let (col, row) = (i % best, i / best);
            (col as f32 * (w + gap), row as f32 * (h + gap), w, h)
        })
        .collect()
}

/// The pictures being compared, by (gallery, file), in the grid's order; which are still in; the shared zoom.
#[derive(Debug, Clone, PartialEq)]
pub struct Survey {
    pub items: Vec<(String, String)>,
    pub left: Vec<bool>,
    pub view: View,
}

impl Survey {
    #[must_use]
    pub fn new(items: Vec<(String, String)>) -> Self {
        let left = vec![true; items.len()];
        Survey {
            items,
            left,
            view: fitted(),
        }
    }

    /// Takes picture `i` out of the comparison (never out of the library). The last one left stays: it is the pick.
    /// Returns whether it went.
    pub fn remove(&mut self, i: usize) -> bool {
        if i >= self.items.len() || !self.left[i] || self.one_left() {
            return false;
        }
        self.left[i] = false;
        true
    }

    /// The indices still in, in order.
    #[must_use]
    pub fn shown(&self) -> Vec<usize> {
        (0..self.items.len()).filter(|&i| self.left[i]).collect()
    }

    /// The pictures still in, in order.
    #[must_use]
    pub fn remaining(&self) -> Vec<(String, String)> {
        self.shown().into_iter().map(|i| self.items[i].clone()).collect()
    }

    /// The pictures taken out, in order.
    #[must_use]
    pub fn removed(&self) -> Vec<(String, String)> {
        (0..self.items.len())
            .filter(|&i| !self.left[i])
            .map(|i| self.items[i].clone())
            .collect()
    }

    #[must_use]
    pub fn one_left(&self) -> bool {
        self.left.iter().filter(|l| **l).count() == 1
    }

    /// What the bar says: "{k} of {n} left", or "1 left: the pick.".
    #[must_use]
    pub fn status(&self) -> String {
        if self.one_left() {
            "1 left: the pick.".to_string()
        } else {
            let k = self.left.iter().filter(|l| **l).count();
            format!("{k} of {} left", self.items.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Survey, tiles};

    fn cols(t: &[(f32, f32, f32, f32)]) -> usize {
        t.iter().filter(|r| r.1 == 0.0).count()
    }

    #[test]
    fn tiles_table() {
        // (n, area, columns): square pictures in a wide and a tall window
        for (n, area, want) in [
            (2, (1600.0, 800.0), 2),
            (3, (1600.0, 800.0), 3),
            (4, (1600.0, 800.0), 2),
            (5, (1600.0, 800.0), 3),
            (6, (1600.0, 800.0), 3),
            (2, (600.0, 1200.0), 1),
            (3, (600.0, 1200.0), 1),
            (4, (600.0, 1200.0), 2),
            (5, (600.0, 1200.0), 2),
            (6, (600.0, 1200.0), 2),
        ] {
            let t = tiles(n, area, &[], 8.0);
            assert_eq!(t.len(), n);
            assert_eq!(cols(&t), want, "{n} in {area:?}");
            for r in &t {
                assert!(
                    r.0 + r.2 <= area.0 + 0.01 && r.1 + r.3 <= area.1 + 0.01,
                    "{r:?} in {area:?}"
                );
            }
            // equal cells, row-major
            assert!(
                t.iter()
                    .all(|r| (r.2 - t[0].2).abs() < 1e-3 && (r.3 - t[0].3).abs() < 1e-3)
            );
            assert!(t.windows(2).all(|w| w[1].1 > w[0].1 || w[1].0 > w[0].0));
        }
        // wide pictures in a wide window stack rather than squeeze side by side
        assert_eq!(cols(&tiles(2, (1000.0, 800.0), &[3.0, 3.0], 0.0)), 1);
        assert_eq!(tiles(0, (100.0, 100.0), &[], 0.0), []);
        assert_eq!(tiles(2, (0.0, 100.0), &[], 0.0), []);
    }

    #[test]
    fn remove_and_remaining() {
        let id = |f: &str| ("g".to_string(), f.to_string());
        let mut s = Survey::new(vec![id("a"), id("b"), id("c")]);
        assert_eq!(s.status(), "3 of 3 left");
        assert!(s.remove(1));
        assert!(!s.remove(1), "already out");
        assert!(!s.remove(7), "no such picture");
        assert_eq!(s.remaining(), [id("a"), id("c")]);
        assert_eq!(s.removed(), [id("b")]);
        assert_eq!(s.status(), "2 of 3 left");
        assert!(s.remove(0));
        assert!(s.one_left());
        assert!(!s.remove(2), "the last one stays");
        assert_eq!(s.remaining(), [id("c")]);
        assert_eq!(s.status(), "1 left: the pick.");
    }
}
