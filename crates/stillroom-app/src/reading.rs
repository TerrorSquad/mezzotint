//! Reading a gallery: the viewer's mode (one picture, a two-page spread, a vertical strip), the spreads' pairs and
//! the strip's layout. Pure maths: the viewer and `strip_view` draw what these say.

use serde::{Deserialize, Serialize};

/// How the viewer shows the pictures (Single, Spread, Strip): core's, since each gallery's place remembers it.
pub use stillroom_core::places::ViewMode as Mode;

/// The View menu's two switches for a spread, saved under `spread` in `prefs.json`.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SpreadPrefs {
    /// The first picture (a book's cover) is shown by itself, so the pages after it pair as printed.
    pub cover_alone: bool,
    /// Manga: the first page of a spread is on the right, and ← reads on.
    pub right_to_left: bool,
}

impl Default for SpreadPrefs {
    fn default() -> Self {
        SpreadPrefs {
            cover_alone: true,
            right_to_left: false,
        }
    }
}

/// The spreads of n pictures, in reading order: the first alone when `cover_alone`, then pairs; an odd last one
/// alone.
#[must_use]
pub fn spreads(n: usize, cover_alone: bool) -> Vec<(usize, Option<usize>)> {
    let count = if n == 0 {
        0
    } else {
        spread_of(n - 1, n, cover_alone) + 1
    };
    (0..count).map(|s| spread_pages(s, n, cover_alone)).collect()
}

/// Spread `s` of n pictures: its first page in reading order, and the second when it has one.
#[must_use]
pub fn spread_pages(s: usize, n: usize, cover_alone: bool) -> (usize, Option<usize>) {
    let first = if cover_alone { (2 * s).saturating_sub(1) } else { 2 * s };
    let paired = !(cover_alone && s == 0) && first + 1 < n;
    (first, paired.then_some(first + 1))
}

/// Which spread picture `i` of n is on (`spreads`' index).
#[must_use]
pub fn spread_of(i: usize, n: usize, cover_alone: bool) -> usize {
    let i = i.min(n.saturating_sub(1));
    if cover_alone && n > 0 { i.div_ceil(2) } else { i / 2 }
}

/// Each picture's top in a strip `width` px wide, then where the strip ends (so n + 1 values): each picture is
/// drawn at the strip's width, its height from its listed size (an unknown size, or a side of 0, is square), with
/// `gap` under it. In f64: a 50k-picture strip runs past 80 M px, where f32 steps are 8 px and small scrolls are lost.
#[must_use]
pub fn strip_offsets(sizes: &[Option<(u32, u32)>], width: f64, gap: f64) -> Vec<f64> {
    let mut out = Vec::with_capacity(sizes.len() + 1);
    let mut top = 0.0;
    out.push(top);
    for s in sizes {
        let h = match *s {
            Some((w, h)) if w > 0 && h > 0 => width * f64::from(h) / f64::from(w),
            _ => width,
        };
        top += h + gap;
        out.push(top);
    }
    out
}

/// The picture whose area holds the line `y` px down the strip (the gap under a picture is its own); the last one
/// past the end.
fn at(offsets: &[f64], y: f64) -> usize {
    let n = offsets.len().saturating_sub(1);
    offsets[..n].partition_point(|&t| t <= y).saturating_sub(1)
}

/// The picture whose area holds the line a third of the way down the screen: the strip's "current" picture. At
/// the strip's very end it is the last one, which short last pictures would otherwise never be.
#[must_use]
pub fn current(offsets: &[f64], scroll_top: f64, height: f64) -> usize {
    let max = max_scroll(offsets, height);
    if max > 0.0 && scroll_top >= max - 0.5 {
        return offsets.len() - 2;
    }
    at(offsets, scroll_top + height / 3.0)
}

/// The pictures on a screen `height` px tall scrolled to `scroll_top`.
#[must_use]
pub fn visible(offsets: &[f64], scroll_top: f64, height: f64) -> std::ops::Range<usize> {
    let n = offsets.len().saturating_sub(1);
    if n == 0 {
        return 0..0;
    }
    // a picture whose top is exactly at the screen's bottom isn't on it
    at(offsets, scroll_top)..(at(offsets, (scroll_top + height - 0.5).max(scroll_top)) + 1).min(n)
}

/// How far the strip scrolls: its end at the screen's bottom.
#[must_use]
pub fn max_scroll(offsets: &[f64], height: f64) -> f64 {
    (offsets.last().copied().unwrap_or(0.0) - height).max(0.0)
}

/// ← →: the top of the picture before or after the screen's top (the first one under it, or the last one above).
#[must_use]
pub fn step_top(offsets: &[f64], scroll_top: f64, forward: bool) -> Option<f64> {
    let tops = &offsets[..offsets.len().saturating_sub(1)];
    if forward {
        tops.iter().copied().find(|&t| t > scroll_top + 0.5)
    } else {
        tops.iter().copied().rev().find(|&t| t < scroll_top - 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::{Mode, SpreadPrefs};

    #[test]
    fn mode_cycles() {
        assert_eq!(Mode::Single.next().next().next(), Mode::Single);
        assert_eq!(Mode::Single.next(), Mode::Spread);
        assert_eq!(serde_json::to_value(Mode::Strip).unwrap(), "strip");
        let p: SpreadPrefs = serde_json::from_str("{}").unwrap();
        assert!(p.cover_alone && !p.right_to_left, "cover alone by default");
    }
}
