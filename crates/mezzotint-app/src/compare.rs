//! The compare view's maths (ADR 0024 decision 5), pure so it's tested without a window. One zoom state drives both
//! pictures: `view.scale` is the zoom over the fitted size (1 is fitted) and `view.offset` the picture point, in
//! normalized picture coordinates (0..1 each way), at the pane's centre. Two near copies of different sizes share it,
//! so a wheel or drag in either pane moves both the same. It has no clock: nothing here eases or animates.

use crate::zoom::View;

/// The most a compared picture is zoomed past its fitted size.
pub const MAX_ZOOM: f32 = 32.0;
/// How near an edge the split line may go: a sliver of each picture always shows.
const SPLIT_EDGE: f32 = 0.02;

/// Side by side, or one picture over the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    SideBySide,
    Overlay,
}

/// How Overlay shows the two: a split line you drag, or the right one faded over the left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overlay {
    #[default]
    Split,
    Fade,
}

/// A rectangle in a pane's own coordinates: x, y, width, height.
pub type Rect = (f32, f32, f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompareState {
    pub mode: Mode,
    pub overlay: Overlay,
    /// Where the split line is, across the left picture (0..1).
    pub split: f32,
    /// The right picture's opacity in Fade.
    pub fade: f32,
    pub view: View,
    /// Space is held: the other picture shows whole.
    pub blink: bool,
}

impl Default for CompareState {
    fn default() -> Self {
        CompareState {
            mode: Mode::SideBySide,
            overlay: Overlay::Split,
            split: 0.5,
            fade: 0.5,
            view: fitted(),
            blink: false,
        }
    }
}

/// The fitted view: no zoom, the picture's centre at the pane's.
#[must_use]
pub fn fitted() -> View {
    View {
        scale: 1.0,
        offset: (0.5, 0.5),
    }
}

impl CompareState {
    /// O: Side by side and Overlay in turn.
    pub fn toggle_mode(&mut self) {
        self.mode = match self.mode {
            Mode::SideBySide => Mode::Overlay,
            Mode::Overlay => Mode::SideBySide,
        };
        self.blink = false;
    }

    /// Split or Fade, which shows Overlay.
    pub fn set_overlay(&mut self, overlay: Overlay) {
        self.mode = Mode::Overlay;
        self.overlay = overlay;
    }

    /// Space pressed (`true`) or let go: the blink lasts only while it's held.
    pub fn hold(&mut self, held: bool) {
        self.blink = held;
    }

    /// The split line as drawn: with Space held the right picture shows whole.
    #[must_use]
    pub fn split_shown(&self) -> f32 {
        if self.blink { 0.0 } else { self.split }
    }

    /// The right picture's opacity as drawn: with Space held, the other one at 100 % (the less visible one).
    #[must_use]
    pub fn fade_shown(&self) -> f32 {
        match (self.blink, self.fade >= 0.5) {
            (false, _) => self.fade,
            (true, true) => 0.0,
            (true, false) => 1.0,
        }
    }
}

/// The split as a fraction of `rect` (its left and width) at pointer `x`, kept off the very edges.
#[must_use]
pub fn split_at(x: f32, rect: (f32, f32)) -> f32 {
    if rect.1 <= 0.0 {
        return 0.5;
    }
    ((x - rect.0) / rect.1).clamp(SPLIT_EDGE, 1.0 - SPLIT_EDGE)
}

/// `[` (down) and `]` (up): the fade by 10 %, on whole tenths, within 0..1.
#[must_use]
pub fn fade_step(fade: f32, up: bool) -> f32 {
    let tenths = (fade * 10.0).round() + if up { 1.0 } else { -1.0 };
    (tenths / 10.0).clamp(0.0, 1.0)
}

/// `point` in `rect`'s normalized coordinates (0..1 inside it).
#[must_use]
pub fn normalize(point: (f32, f32), rect: Rect) -> (f32, f32) {
    let (x, y, w, h) = rect;
    if w <= 0.0 || h <= 0.0 {
        return (0.5, 0.5);
    }
    ((point.0 - x) / w, (point.1 - y) / h)
}

/// Where a picture of `image` pixels is drawn in a `pane`: fitted whole, zoomed by `view.scale`, with
/// `view.offset`'s point at the pane's centre.
#[must_use]
pub fn pane_rect(view: View, image: (f32, f32), pane: (f32, f32)) -> Rect {
    if image.0 <= 0.0 || image.1 <= 0.0 {
        return (0.0, 0.0, pane.0, pane.1);
    }
    let fit = (pane.0 / image.0).min(pane.1 / image.1);
    let (w, h) = (image.0 * fit * view.scale, image.1 * fit * view.scale);
    (pane.0 / 2.0 - view.offset.0 * w, pane.1 / 2.0 - view.offset.1 * h, w, h)
}

/// Zoomed by `factor` about `cursor` in a pane: the picture point under it stays put. Never below fitted; at
/// fitted, centred again.
#[must_use]
pub fn zoom_about(view: View, factor: f32, cursor: (f32, f32), image: (f32, f32), pane: (f32, f32)) -> View {
    if !factor.is_finite() || factor <= 0.0 {
        return view;
    }
    let scale = (view.scale * factor).clamp(1.0, MAX_ZOOM);
    if scale <= 1.0 {
        return fitted();
    }
    let rect = pane_rect(view, image, pane);
    // the picture point under the pointer, and where the grown picture's corner lands to keep it there
    let under = normalize(cursor, rect);
    let grow = scale / view.scale;
    let size = (rect.2 * grow, rect.3 * grow);
    let corner = (cursor.0 - under.0 * size.0, cursor.1 - under.1 * size.1);
    View {
        scale,
        offset: (
            ((pane.0 / 2.0 - corner.0) / size.0).clamp(0.0, 1.0),
            ((pane.1 / 2.0 - corner.1) / size.1).clamp(0.0, 1.0),
        ),
    }
}

/// Dragged by `d` points in a pane: the picture moves with the pointer, its centre point staying on the picture.
#[must_use]
pub fn drag(view: View, d: (f32, f32), image: (f32, f32), pane: (f32, f32)) -> View {
    let (_, _, w, h) = pane_rect(view, image, pane);
    if w <= 0.0 || h <= 0.0 || view.scale <= 1.0 {
        return view;
    }
    View {
        scale: view.scale,
        offset: (
            (view.offset.0 - d.0 / w).clamp(0.0, 1.0),
            (view.offset.1 - d.1 / h).clamp(0.0, 1.0),
        ),
    }
}

/// How much the right picture is scaled to lie over the left at the left's drawn size (its width over the right's).
#[must_use]
pub fn scale_to_left(left: (u32, u32), right: (u32, u32)) -> f32 {
    if right.0 == 0 {
        return 1.0;
    }
    #[allow(clippy::cast_precision_loss)] // picture sides are far below f32's exact range
    let r = left.0 as f32 / right.0 as f32;
    r
}

/// "Right is 2× larger, scaled to match", or None when they're the same size (within 2 %).
#[must_use]
pub fn size_note(left: (u32, u32), right: (u32, u32)) -> Option<String> {
    let r = 1.0 / scale_to_left(left, right);
    if left.0 == 0 || (r - 1.0).abs() < 0.02 {
        return None;
    }
    let (times, word) = if r > 1.0 { (r, "larger") } else { (1.0 / r, "smaller") };
    let times = format!("{times:.1}");
    let times = times.strip_suffix(".0").unwrap_or(&times);
    Some(format!("Right is {times}\u{d7} {word}, scaled to match"))
}

#[cfg(test)]
mod tests {
    use super::{CompareState, Mode, Overlay, drag, fade_step, fitted, pane_rect, size_note, split_at, zoom_about};

    #[test]
    fn modes_and_blink() {
        let mut s = CompareState::default();
        assert_eq!(s.mode, Mode::SideBySide);
        s.toggle_mode();
        assert_eq!((s.mode, s.overlay), (Mode::Overlay, Overlay::Split));
        s.set_overlay(Overlay::Fade);
        assert_eq!(s.fade_shown(), 0.5);
        s.hold(true);
        assert_eq!(s.fade_shown(), 0.0, "the left whole");
        s.fade = 0.3;
        assert_eq!(s.fade_shown(), 1.0, "the right whole");
        assert_eq!(s.split_shown(), 0.0);
        s.hold(false);
        assert_eq!((s.fade_shown(), s.split_shown()), (0.3, 0.5));
    }

    #[test]
    fn pane_rect_fits_and_drag_is_kept_on_the_picture() {
        assert_eq!(
            pane_rect(fitted(), (200.0, 100.0), (400.0, 400.0)),
            (0.0, 100.0, 400.0, 200.0)
        );
        let v = zoom_about(fitted(), 2.0, (200.0, 200.0), (200.0, 100.0), (400.0, 400.0));
        assert_eq!(v.offset, (0.5, 0.5), "about the centre: still centred");
        let far = drag(v, (-10_000.0, 0.0), (200.0, 100.0), (400.0, 400.0));
        assert_eq!(far.offset.0, 1.0);
        assert_eq!(
            drag(fitted(), (50.0, 0.0), (200.0, 100.0), (400.0, 400.0)),
            fitted(),
            "fitted: no pan"
        );
        assert_eq!(zoom_about(v, 0.1, (0.0, 0.0), (200.0, 100.0), (400.0, 400.0)), fitted());
    }

    #[test]
    fn notes() {
        assert_eq!(
            size_note((100, 50), (200, 100)).as_deref(),
            Some("Right is 2\u{d7} larger, scaled to match")
        );
        assert_eq!(
            size_note((150, 50), (100, 33)).as_deref(),
            Some("Right is 1.5\u{d7} smaller, scaled to match")
        );
        assert_eq!(size_note((100, 50), (101, 50)), None);
        assert_eq!(split_at(5.0, (0.0, 0.0)), 0.5);
        assert_eq!(fade_step(0.0, false), 0.0);
    }
}
