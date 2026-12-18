//! The picture grids' layouts (ADR 0021), pure: squares, each picture at its own shape in a square cell, or
//! justified rows. Every layout is rows of one height, so the grid stays a `uniform_list` (no measuring, no rows of
//! different heights) and the 50k frame budget holds: a justified row is widened to the grid's width by cropping
//! its tiles a little (cover), never by making the row taller.
//!
//! The geometry (`Flow`) answers what the pointer is over, what a drag box touches and where a dragged tile would
//! land, for every layout alike.

use gpui_kit::{Point, point};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// Cropped square tiles (as before).
    #[default]
    Square,
    /// Square cells, each picture whole inside its own (contain, on the tile background).
    Shape,
    /// Rows of pictures at their own shape, widened to fill the row (a slight crop).
    Justified,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::Square, Layout::Shape, Layout::Justified];

    /// The word `prefs.json` and `views.json` hold.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Layout::Square => "square",
            Layout::Shape => "shape",
            Layout::Justified => "justified",
        }
    }

    /// A stored word; one this version doesn't know is none (the caller's default).
    #[must_use]
    pub fn from_name(word: &str) -> Option<Layout> {
        Layout::ALL.into_iter().find(|l| l.name() == word)
    }

    /// Its name in the View menu and Settings.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Layout::Square => "Squares",
            Layout::Shape => "Own shape",
            Layout::Justified => "Justified rows",
        }
    }
}

/// How much a justified row may be widened to fill the grid (the crop it costs); a row that would need more is left
/// ragged.
pub const MAX_STRETCH: f32 = 1.35;
/// The narrowest shape a justified tile takes (width over height): a thinner picture is cropped to it, so its tile
/// stays wide enough to point at.
pub const MIN_ASPECT: f32 = 0.25;

/// One row: the index of its first picture and each tile's width (its height is the grid's row height).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub start: usize,
    pub widths: Vec<f32>,
}

impl Row {
    #[must_use]
    pub fn end(&self) -> usize {
        self.start + self.widths.len()
    }
}

/// Squares (and Shape's cells) in a grid `width` wide: as many columns of about `tile` as fit with a `gap` before
/// each and one after the last, and the side they then take.
#[must_use]
#[allow(clippy::cast_precision_loss)] // a handful of columns
pub fn square(width: f32, tile: f32, gap: f32) -> (usize, f32) {
    let cols = crate::listing::columns(width - gap, tile + gap);
    (cols, ((width - gap) / cols as f32 - gap).max(1.))
}

/// The rows' height: Squares' and Shape's side, or `height` for justified rows.
#[must_use]
pub fn row_height(width: f32, height: f32, gap: f32, layout: Layout) -> f32 {
    match layout {
        Layout::Justified => height,
        Layout::Square | Layout::Shape => square(width, height, gap).1,
    }
}

/// Rows of one height. Square: today's columns. Shape: today's cells. Justified: as many pictures as fit at their
/// aspect, then the row widened by one factor to fill `width` (at most `MAX_STRETCH`; the last row isn't widened).
/// An unknown aspect is 1.0. Each tile has `gap` before it and the last one after it, so a full row's widths plus
/// its gaps are `width`. A picture wider than the grid has a row of its own, narrowed to fit.
#[must_use]
#[allow(clippy::cast_precision_loss)] // a row's handful of gaps
pub fn rows(aspects: &[f32], width: f32, height: f32, gap: f32, layout: Layout) -> Vec<Row> {
    if layout != Layout::Justified {
        let (cols, side) = square(width, height, gap);
        return (0..aspects.len())
            .step_by(cols)
            .map(|start| Row {
                start,
                widths: vec![side; cols.min(aspects.len() - start)],
            })
            .collect();
    }
    let room = |n: usize| (width - gap * (n + 1) as f32).max(1.);
    let mut out = Vec::new();
    let (mut start, mut natural, mut sum) = (0, Vec::new(), 0.);
    for (i, &a) in aspects.iter().enumerate() {
        let a = if a.is_finite() && a > 0. { a.max(MIN_ASPECT) } else { 1. };
        let w = a * height.max(1.);
        if !natural.is_empty() && sum + w > room(natural.len() + 1) {
            out.push(widened(start, std::mem::take(&mut natural), sum, room, MAX_STRETCH));
            (start, sum) = (i, 0.);
        }
        natural.push(w);
        sum += w;
    }
    if !natural.is_empty() {
        out.push(widened(start, natural, sum, room, 1.));
    }
    out
}

/// A row's natural widths scaled by one factor to fill its room, at most `most` (a lone picture too wide for the
/// grid is always narrowed to fit).
fn widened(start: usize, mut widths: Vec<f32>, sum: f32, room: impl Fn(usize) -> f32, most: f32) -> Row {
    let factor = (room(widths.len()) / sum).min(most);
    for w in &mut widths {
        *w *= factor;
    }
    Row { start, widths }
}

/// The rows' geometry in the list's content: (0, 0) is its top-left, unscrolled. Row r spans `gap + r * pitch ..
/// (r + 1) * pitch` down (pitch = `height + gap`); in a row each tile has `gap` before it.
#[derive(Debug, Clone, Copy)]
pub struct Flow<'a> {
    pub rows: &'a [Row],
    pub height: f32,
    pub gap: f32,
}

impl Flow<'_> {
    fn pitch(&self) -> f32 {
        self.height + self.gap
    }

    /// How many pictures the rows hold.
    #[must_use]
    pub fn count(&self) -> usize {
        self.rows.last().map_or(0, Row::end)
    }

    /// The row holding picture `i` (the last row for one past the end).
    #[must_use]
    pub fn row_of(&self, i: usize) -> usize {
        self.rows
            .partition_point(|r| r.end() <= i)
            .min(self.rows.len().saturating_sub(1))
    }

    /// Each tile of row `r` with its left edge.
    fn tiles(&self, r: usize) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        let row = &self.rows[r];
        row.widths.iter().enumerate().scan(self.gap, move |x, (k, &w)| {
            let left = *x;
            *x += w + self.gap;
            Some((row.start + k, left, w))
        })
    }

    /// The row at `y`, and whether `y` is on its tiles rather than in the gap above them.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // floored and non-negative
    fn row_at(&self, y: f32) -> Option<usize> {
        let pitch = self.pitch();
        if !(y.is_finite() && pitch > 0.) || y < self.gap {
            return None;
        }
        let r = ((y - self.gap) / pitch).floor();
        (y - self.gap - r * pitch < self.height && (r as usize) < self.rows.len()).then_some(r as usize)
    }

    /// Picture `i`'s cell, `(left, top, width, height)` in content coordinates; none past the end.
    #[must_use]
    #[allow(clippy::cast_precision_loss)] // a row number
    pub fn tile_rect(&self, i: usize) -> Option<(f32, f32, f32, f32)> {
        if i >= self.count() {
            return None;
        }
        let r = self.row_of(i);
        let top = self.gap + r as f32 * self.pitch();
        self.tiles(r)
            .find(|&(k, _, _)| k == i)
            .map(|(_, left, w)| (left, top, w, self.height))
    }

    /// The picture under `p` (content coordinates).
    #[must_use]
    pub fn tile_at(&self, p: Point<f32>) -> Option<usize> {
        let r = self.row_at(p.y)?;
        self.tiles(r)
            .find(|&(_, left, w)| p.x >= left && p.x < left + w)
            .map(|(i, _, _)| i)
    }

    /// The pictures the rectangle from `a` to `b` touches, in order; either drag direction.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to non-negative first
    pub fn box_hits(&self, a: Point<f32>, b: Point<f32>) -> Vec<usize> {
        let (x0, x1, y0, y1) = (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
        let pitch = self.pitch();
        if ![x0, x1, y0, y1].iter().all(|v| v.is_finite()) || pitch <= 0. || self.rows.is_empty() || y1 < self.gap {
            return Vec::new();
        }
        // the first row whose bottom reaches y0, the last whose top is at or above y1
        let first = ((y0 - pitch) / pitch).ceil().max(0.) as usize;
        let last = (((y1 - self.gap) / pitch).floor() as usize).min(self.rows.len() - 1);
        if first > last {
            return Vec::new();
        }
        (first..=last)
            .flat_map(|r| self.tiles(r))
            .filter(|&(_, left, w)| left <= x1 && left + w >= x0)
            .map(|(i, _, _)| i)
            .collect()
    }

    /// Where a dragged tile would go: before the picture whose middle is right of the pointer in the row under it,
    /// as the index it is inserted before (`count` past the last row).
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // floored, clamped
    pub fn insert_slot(&self, p: Point<f32>) -> usize {
        let pitch = self.pitch();
        if !(pitch > 0. && p.y.is_finite()) {
            return 0;
        }
        let r = ((p.y - self.gap / 2.) / pitch).floor().max(0.) as usize;
        if r >= self.rows.len() {
            return self.count();
        }
        let before = self.tiles(r).take_while(|&(_, left, w)| left + w / 2. < p.x).count();
        self.rows[r].start + before
    }

    /// Where the insertion line for `slot` is drawn (content coordinates): its top-left and height. A slot at the
    /// start of a row (but the first) is drawn at the end of the row before, where the tile would land beside it.
    #[must_use]
    #[allow(clippy::cast_precision_loss)] // a grid's rows
    pub fn slot_line(&self, slot: usize) -> (Point<f32>, f32) {
        if self.rows.is_empty() {
            return (point(self.gap / 2., self.gap), self.height);
        }
        let mut r = self.row_of(slot);
        if r > 0 && self.rows[r].start == slot {
            r -= 1;
        }
        let x = self
            .tiles(r)
            .take_while(|&(i, _, _)| i < slot)
            .fold(self.gap / 2., |x, (_, _, w)| x + w + self.gap);
        (point(x, self.gap + r as f32 * self.pitch()), self.height)
    }
}
