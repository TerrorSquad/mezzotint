//! One selection model for both grids, by id (a gallery's name, or (gallery, file)), never by index or tile state,
//! so it survives the progressive grid, relists and sorts at 50k. Plus the drag box's maths. Pure.

use gpui_kit::{Bounds, Pixels, Point, Size, point};
use indexmap::IndexSet;
use std::hash::Hash;

#[derive(Clone, Copy, Default, Debug)]
pub struct Mods {
    pub shift: bool,
    /// Ctrl / Cmd, or a plain click while selecting.
    pub toggle: bool,
}

#[derive(Debug, Clone)]
pub struct Selection<K: Clone + Eq + Hash> {
    picked: IndexSet<K>,
    /// Where a shift range starts: the item and where it was shown when clicked.
    anchor: Option<(K, usize)>,
}

impl<K: Clone + Eq + Hash> Default for Selection<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Clone + Eq + Hash> Selection<K> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            picked: IndexSet::new(),
            anchor: None,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.picked.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.picked.is_empty()
    }

    #[must_use]
    pub fn contains(&self, k: &K) -> bool {
        self.picked.contains(k)
    }

    /// In the order picked.
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.picked.iter()
    }

    /// Where the anchor is shown now: its old place when it's still there, else a scan (after a sort).
    fn anchor_at(&self, len: usize, key: &impl Fn(usize) -> K) -> Option<usize> {
        let (k, at) = self.anchor.as_ref()?;
        if *at < len && key(*at) == *k {
            return Some(*at);
        }
        (0..len).find(|&i| key(i) == *k)
    }

    /// `key(i)` is the shown item at i. shift: anchor..=at added; toggle: at flipped, anchor moved; neither: only at.
    /// A shift with no anchor (or one no longer shown) picks `at` alone.
    pub fn click(&mut self, at: usize, mods: Mods, len: usize, key: impl Fn(usize) -> K) {
        if at >= len {
            return;
        }
        if mods.shift
            && let Some(from) = self.anchor_at(len, &key)
        {
            let (lo, hi) = (from.min(at), from.max(at));
            self.picked.extend((lo..=hi).map(&key));
            return;
        }
        let k = key(at);
        if mods.toggle && !mods.shift {
            if !self.picked.shift_remove(&k) {
                self.picked.insert(k.clone());
            }
        } else {
            self.picked.clear();
            self.picked.insert(k.clone());
        }
        self.anchor = Some((k, at));
    }

    /// A drag box: the selection held when the drag began, plus `hits`.
    pub fn boxed(&mut self, began: &IndexSet<K>, hits: &[usize], key: impl Fn(usize) -> K) {
        self.picked.clone_from(began);
        self.picked.extend(hits.iter().map(|&i| key(i)));
    }

    /// All shown, or none when all were.
    pub fn all(&mut self, len: usize, key: impl Fn(usize) -> K) {
        if len > 0 && self.picked.len() == len && (0..len).all(|i| self.picked.contains(&key(i))) {
            self.clear();
        } else {
            self.picked = (0..len).map(key).collect();
        }
    }

    /// A right-click on a tile that isn't picked.
    pub fn only(&mut self, k: K, at: usize) {
        self.picked.clear();
        self.picked.insert(k.clone());
        self.anchor = Some((k, at));
    }

    pub fn clear(&mut self) {
        self.picked.clear();
        self.anchor = None;
    }

    /// After a relist, a sort or a search: bulk actions act on what is shown.
    pub fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        self.picked.retain(|k| keep(k));
        if self.anchor.as_ref().is_some_and(|(k, _)| !keep(k)) {
            self.anchor = None;
        }
    }

    /// `began` for `boxed`.
    #[must_use]
    pub fn snapshot(&self) -> IndexSet<K> {
        self.picked.clone()
    }
}

/// A uniform grid's geometry, in the list's own coordinates: (0, 0) is the list's top-left on screen, and `scroll_y`
/// is how far it is scrolled down. Each tile has a `gap` before it on both axes (the grids' padding and gaps), so
/// tile i of an axis spans `gap + i * pitch .. (i + 1) * pitch`.
#[derive(Debug, Clone, Copy)]
pub struct GridGeom {
    pub columns: usize,
    /// A tile plus one gap.
    pub pitch: Size<f32>,
    pub gap: f32,
    pub scroll_y: f32,
    pub count: usize,
}

/// The tile index along one axis at `v`, and whether `v` is on the tile rather than in the gap before it.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // floored and non-negative
fn axis(v: f32, pitch: f32, gap: f32) -> Option<usize> {
    if !(v.is_finite() && pitch > 0.) || v < gap {
        return None;
    }
    let i = ((v - gap) / pitch).floor();
    (v - gap - i * pitch < pitch - gap).then_some(i as usize)
}

/// The tiles an axis span `lo..=hi` touches: first and last index (not clipped at the top end).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to non-negative first
fn span(lo: f32, hi: f32, pitch: f32, gap: f32) -> Option<(usize, usize)> {
    if !(lo.is_finite() && hi.is_finite() && pitch > 0.) || hi < gap {
        return None;
    }
    // the first tile whose end reaches lo; the last whose start is at or before hi
    let first = ((lo - pitch) / pitch).ceil().max(0.);
    let last = ((hi - gap) / pitch).floor();
    (last >= first).then_some((first as usize, last as usize))
}

#[must_use]
pub fn tile_at(g: &GridGeom, p: Point<f32>) -> Option<usize> {
    let col = axis(p.x, g.pitch.width, g.gap).filter(|&c| c < g.columns)?;
    let row = axis(p.y + g.scroll_y, g.pitch.height, g.gap)?;
    let i = row.checked_mul(g.columns)?.checked_add(col)?;
    (i < g.count).then_some(i)
}

/// The tiles the rectangle from `a` to `b` touches, in order; either drag direction.
#[must_use]
pub fn box_hits(g: &GridGeom, a: Point<f32>, b: Point<f32>) -> Vec<usize> {
    if g.columns == 0 {
        return Vec::new();
    }
    let Some((c0, c1)) = span(a.x.min(b.x), a.x.max(b.x), g.pitch.width, g.gap) else {
        return Vec::new();
    };
    let (y0, y1) = (a.y.min(b.y) + g.scroll_y, a.y.max(b.y) + g.scroll_y);
    let Some((r0, r1)) = span(y0, y1, g.pitch.height, g.gap) else {
        return Vec::new();
    };
    let c1 = c1.min(g.columns - 1);
    let r1 = r1.min(g.count.div_ceil(g.columns).saturating_sub(1));
    if c0 > c1 {
        return Vec::new();
    }
    (r0..=r1)
        .flat_map(|r| (c0..=c1).map(move |c| r * g.columns + c))
        .filter(|&i| i < g.count)
        .collect()
}

/// A point on screen in the list's own coordinates, from the list's top-left.
#[must_use]
pub fn local(at: Point<Pixels>, origin: Point<Pixels>) -> Point<f32> {
    point((at.x - origin.x).as_f32(), (at.y - origin.y).as_f32())
}

/// A drag box while the button is down: where it began (in the list's content, so it stays put while the list
/// scrolls), where the pointer is, and what was picked when it began.
#[derive(Debug, Clone)]
pub struct Boxing<K: Clone + Eq + Hash> {
    from: Point<f32>,
    to: Point<f32>,
    pub began: IndexSet<K>,
}

impl<K: Clone + Eq + Hash> Boxing<K> {
    #[must_use]
    pub fn new(at: Point<f32>, scroll_y: f32, began: IndexSet<K>) -> Self {
        Self {
            from: point(at.x, at.y + scroll_y),
            to: at,
            began,
        }
    }

    /// The pointer is at `at`: the tiles the box touches now.
    pub fn drag_to(&mut self, at: Point<f32>, g: &GridGeom) -> Vec<usize> {
        self.to = at;
        box_hits(g, point(self.from.x, self.from.y - g.scroll_y), at)
    }

    /// The pointer is at `at` (list coordinates, the list `scroll_y` down): the box's corners in the content's
    /// coordinates, for a geometry that has no scroll of its own (`grid_layout::Flow`).
    pub fn drag_to_content(&mut self, at: Point<f32>, scroll_y: f32) -> (Point<f32>, Point<f32>) {
        self.to = at;
        (self.from, point(at.x, at.y + scroll_y))
    }

    /// The box to draw, in the list's coordinates.
    #[must_use]
    pub fn rect(&self, scroll_y: f32) -> Bounds<f32> {
        let a = point(self.from.x, self.from.y - scroll_y);
        let b = self.to;
        Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x), a.y.max(b.y)))
    }
}

/// Where a dragged tile would go: the gap between tiles nearest the pointer, as the index it would be inserted
/// before (`count` past the last).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // floored, clamped
pub fn insert_slot(g: &GridGeom, p: Point<f32>) -> usize {
    if g.columns == 0 || !(g.pitch.width > 0. && g.pitch.height > 0.) {
        return 0;
    }
    let half = g.gap / 2.;
    let row = ((p.y + g.scroll_y - half) / g.pitch.height).floor().max(0.);
    // tile c's middle is at half + (c + 0.5) * pitch: left of it goes before c, right of it after
    let col = ((p.x - half) / g.pitch.width + 0.5).floor().clamp(0., g.columns as f32);
    (row as usize)
        .saturating_mul(g.columns)
        .saturating_add(col as usize)
        .min(g.count)
}

/// Where the insertion line for `slot` is drawn, in the list's coordinates: its top-left and height. A slot at
/// the start of a row (but the first) is drawn at the end of the row before, where the tile would land beside it.
#[must_use]
#[allow(clippy::cast_precision_loss)] // a grid's rows and columns
pub fn slot_line(g: &GridGeom, slot: usize) -> (Point<f32>, f32) {
    let cols = g.columns.max(1);
    let (row, col) = if slot > 0 && slot.is_multiple_of(cols) {
        (slot / cols - 1, cols)
    } else {
        (slot / cols, slot % cols)
    };
    let x = g.gap / 2. + col as f32 * g.pitch.width;
    let y = g.gap + row as f32 * g.pitch.height - g.scroll_y;
    (point(x, y), g.pitch.height - g.gap)
}

/// The order of `len` places after moving the places `moving` (in that order) to just before `slot`: the rest keep
/// their order. Places out of range are ignored.
#[must_use]
pub fn reordered(len: usize, moving: &[usize], slot: usize) -> Vec<usize> {
    let moving: Vec<usize> = moving.iter().copied().filter(|&i| i < len).collect();
    let mut rest: Vec<usize> = (0..len).filter(|i| !moving.contains(i)).collect();
    let slot = slot.min(len);
    let at = slot - moving.iter().filter(|&&i| i < slot).count();
    rest.splice(at..at, moving);
    rest
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{GridGeom, Mods, Selection, box_hits, tile_at};
    use gpui_kit::{point, size};

    const PLAIN: Mods = Mods {
        shift: false,
        toggle: false,
    };
    const TOGGLE: Mods = Mods {
        shift: false,
        toggle: true,
    };
    const SHIFT: Mods = Mods {
        shift: true,
        toggle: false,
    };

    fn picked(s: &Selection<usize>) -> Vec<usize> {
        let mut v: Vec<usize> = s.keys().copied().collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn click_table() {
        let id = |i: usize| i;
        let mut s = Selection::new();
        s.click(2, PLAIN, 10, id);
        assert_eq!(picked(&s), [2], "plain");
        s.click(4, PLAIN, 10, id);
        assert_eq!(picked(&s), [4], "plain picks only that one");
        s.click(6, TOGGLE, 10, id);
        assert_eq!(picked(&s), [4, 6], "toggle adds");
        s.click(8, SHIFT, 10, id);
        assert_eq!(picked(&s), [4, 6, 7, 8], "shift from the anchor (6) adds 6..=8");
        s.click(3, SHIFT, 10, id);
        assert_eq!(picked(&s), [3, 4, 5, 6, 7, 8], "shift backwards, anchor kept");
        s.click(6, TOGGLE, 10, id);
        assert_eq!(picked(&s), [3, 4, 5, 7, 8], "toggle off the anchor");
        s.click(4, SHIFT, 10, id);
        assert_eq!(
            picked(&s),
            [3, 4, 5, 6, 7, 8],
            "the anchor stays where it was toggled off"
        );
        s.click(99, PLAIN, 10, id);
        assert_eq!(picked(&s).len(), 6, "past the end: nothing");

        let mut s = Selection::new();
        s.click(5, SHIFT, 10, id);
        assert_eq!(picked(&s), [5], "shift with no anchor");
        s.click(7, SHIFT, 10, id);
        assert_eq!(picked(&s), [5, 6, 7], "that click set the anchor");

        // the anchor's item left the list (keys are 100 + i, then the list loses 105)
        let mut s = Selection::new();
        s.click(5, PLAIN, 10, |i| 100 + i);
        s.click(8, SHIFT, 9, |i| if i < 5 { 100 + i } else { 101 + i });
        assert_eq!(picked(&s), [109], "falls back to the clicked one alone");

        // a sort moved the anchor: the range starts where it is now
        let mut s = Selection::new();
        s.click(1, PLAIN, 10, |i| 100 + i);
        s.click(5, SHIFT, 10, |i| 109 - i); // reversed: 101 is now at 8
        assert_eq!(picked(&s), [101, 102, 103, 104]);
    }

    #[test]
    fn boxed_adds_to_began() {
        let mut s = Selection::new();
        s.click(1, PLAIN, 20, |i| i);
        let began = s.snapshot();
        s.boxed(&began, &[3, 4, 5, 6, 7], |i| i);
        assert_eq!(picked(&s), [1, 3, 4, 5, 6, 7]);
        s.boxed(&began, &[3, 4, 5, 6], |i| i);
        assert_eq!(picked(&s), [1, 3, 4, 5, 6], "shrinking the box drops 7");
    }

    #[test]
    fn retain_prunes_anchor() {
        let mut s = Selection::new();
        s.click(2, PLAIN, 10, |i| i);
        s.click(4, TOGGLE, 10, |i| i);
        s.retain(|k| *k != 4);
        assert_eq!(picked(&s), [2]);
        // the anchor (4) is gone: shift picks the clicked one alone
        s.click(6, SHIFT, 10, |i| i);
        assert_eq!(picked(&s), [6]);
    }

    #[test]
    fn all_and_only() {
        let mut s = Selection::new();
        s.all(3, |i| i);
        assert_eq!(picked(&s), [0, 1, 2]);
        s.all(3, |i| i);
        assert!(s.is_empty(), "none when all were");
        s.all(0, |i| i);
        assert!(s.is_empty());
        s.all(3, |i| i);
        s.only(7, 1);
        assert_eq!(picked(&s), [7]);
        s.clear();
        assert_eq!(s.len(), 0);
    }

    #[test]
    fn select_all_50k_is_linear() {
        let key = |i: usize| ("some-gallery-name".to_string(), format!("{i:012x}.jpg"));
        // the best of a few runs: the least disturbed by whatever else the machine is doing
        let best = |n: usize| {
            (0..3)
                .map(|_| {
                    let started = std::time::Instant::now();
                    let mut s = Selection::new();
                    s.all(n, key);
                    assert!((0..n).all(|i| s.contains(&key(i))));
                    assert_eq!(s.len(), n);
                    started.elapsed()
                })
                .min()
                .unwrap()
        };
        let (small, big) = (best(5_000), best(50_000));
        // ten times the items: about ten times the time when linear, a hundred when quadratic. A ratio, not a wall
        // time, so a slow debug build or a busy machine doesn't fail it; the floor keeps a tiny `small` from making
        // timer noise look quadratic.
        assert!(
            big <= small * 40 + std::time::Duration::from_millis(20),
            "5k took {small:?}, 50k took {big:?}"
        );
    }

    #[test]
    fn geom_table() {
        // 4 columns of 100 px tiles with a 10 px gap before each, 10 items
        let g = GridGeom {
            columns: 4,
            pitch: size(110., 110.),
            gap: 10.,
            scroll_y: 0.,
            count: 10,
        };
        assert_eq!(tile_at(&g, point(15., 15.)), Some(0));
        assert_eq!(tile_at(&g, point(5., 15.)), None, "left gap");
        assert_eq!(tile_at(&g, point(115., 50.)), None, "gap between columns");
        assert_eq!(tile_at(&g, point(125., 125.)), Some(5));
        assert_eq!(tile_at(&g, point(500., 15.)), None, "right of the last column");
        assert_eq!(
            tile_at(&g, point(235., 235.)),
            None,
            "row 2 col 2 is past the last item"
        );
        assert_eq!(tile_at(&g, point(15., 235.)), Some(8));
        assert_eq!(tile_at(&g, point(f32::NAN, 15.)), None);
        let scrolled = GridGeom { scroll_y: 110., ..g };
        assert_eq!(tile_at(&scrolled, point(15., 15.)), Some(4), "scrolled a row down");

        assert_eq!(box_hits(&g, point(50., 50.), point(160., 150.)), [0, 1, 4, 5]);
        assert_eq!(
            box_hits(&g, point(160., 150.), point(50., 50.)),
            [0, 1, 4, 5],
            "either direction"
        );
        assert_eq!(
            box_hits(&g, point(0., 0.), point(9., 400.)),
            Vec::<usize>::new(),
            "only the gap"
        );
        assert_eq!(
            box_hits(&g, point(112., 0.), point(118., 400.)),
            Vec::<usize>::new(),
            "a column gap"
        );
        assert_eq!(
            box_hits(&g, point(0., 230.), point(1000., 9000.)),
            [8, 9],
            "clipped to count and columns"
        );
        assert_eq!(box_hits(&scrolled, point(50., 50.), point(60., 60.)), [4], "scrolled");
        let empty = GridGeom { count: 0, ..g };
        assert_eq!(
            box_hits(&empty, point(0., 0.), point(1000., 1000.)),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn reorder_maths() {
        use super::{insert_slot, reordered, slot_line};
        assert_eq!(reordered(5, &[0], 3), [1, 2, 0, 3, 4], "the first after the third");
        assert_eq!(reordered(5, &[4], 0), [4, 0, 1, 2, 3]);
        assert_eq!(
            reordered(5, &[1, 3], 5),
            [0, 2, 4, 1, 3],
            "picks move together, in order"
        );
        assert_eq!(reordered(5, &[3, 1], 0), [3, 1, 0, 2, 4], "in the order given");
        assert_eq!(reordered(3, &[1], 1), [0, 1, 2], "dropped where it was");
        assert_eq!(reordered(3, &[1], 2), [0, 1, 2], "just after itself");
        assert_eq!(reordered(3, &[7], 0), [0, 1, 2], "out of range: nothing moves");
        // 3 columns of 100 px tiles with 10 px gaps: pitch 110, a tile at 10..110 on each axis
        let g = GridGeom {
            columns: 3,
            pitch: size(110., 110.),
            gap: 10.,
            scroll_y: 0.,
            count: 7,
        };
        let at = |x: f32, y: f32| insert_slot(&g, point(x, y));
        assert_eq!(at(20., 50.), 0, "left half of the first");
        assert_eq!(at(100., 50.), 1, "right half of the first");
        assert_eq!(at(340., 50.), 3, "past the last column: the row's end");
        assert_eq!(at(300., 160.), 6, "right half of the second row's third");
        assert_eq!(at(100., 600.), 7, "below the last: the end");
        assert_eq!(slot_line(&g, 0), (point(5., 10.), 100.));
        assert_eq!(
            slot_line(&g, 3).0,
            point(335., 10.),
            "a row's start drawn at the row before's end"
        );
        assert_eq!(slot_line(&g, 4).0, point(115., 120.));
    }
}
