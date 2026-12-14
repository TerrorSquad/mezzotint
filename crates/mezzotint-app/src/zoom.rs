//! The viewer's zoom and pan maths, pure so it's tested without a window. Positions are in the picture area's own
//! coordinates (its top-left is 0, 0); `offset` is where the picture's top-left lands.

use image::RgbaImage;

/// The most and least a picture is scaled by hand.
pub const MIN_SCALE: f32 = 0.05;
pub const MAX_SCALE: f32 = 16.0;
/// A wheel line in points, and how fast the wheel zooms per point: a notch (3 lines, about 100 points) is about 22%,
/// as a browser's wheel zoom at `exp(0.002 × deltaY)`.
pub const WHEEL_LINE: f32 = 33.0;
const WHEEL_RATE: f32 = 0.002;
/// How much of the picture stays on screen however far it's dragged.
const KEEP: f32 = 32.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fit {
    /// The whole picture, as large as it fits.
    #[default]
    Fit,
    /// The area covered, the picture cropped.
    Fill,
    /// One picture pixel per screen point.
    Actual,
}

impl Fit {
    /// F's cycle: fit, fill, 1:1.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Fit::Fit => Fit::Fill,
            Fit::Fill => Fit::Actual,
            Fit::Actual => Fit::Fit,
        }
    }
}

/// How the user has turned a picture in the viewer: mirrored left to right first, then turned clockwise by
/// `quarter_turns` (0 to 3). Memory only: never written anywhere.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Orient {
    pub quarter_turns: u8,
    pub mirrored: bool,
}

impl Orient {
    /// A quarter turn clockwise, as seen on screen.
    #[must_use]
    pub fn cw(self) -> Self {
        Orient {
            quarter_turns: (self.quarter_turns + 1) % 4,
            ..self
        }
    }

    #[must_use]
    pub fn ccw(self) -> Self {
        Orient {
            quarter_turns: (self.quarter_turns + 3) % 4,
            ..self
        }
    }

    /// Mirrored left to right as seen on screen (a mirror runs the turn the other way round).
    #[must_use]
    pub fn flip(self) -> Self {
        Orient {
            quarter_turns: (4 - self.quarter_turns) % 4,
            mirrored: !self.mirrored,
        }
    }

    /// The sides of a `wh` picture after this: swapped on odd quarter turns.
    #[must_use]
    pub fn dims(self, wh: (u32, u32)) -> (u32, u32) {
        if self.quarter_turns % 2 == 1 { (wh.1, wh.0) } else { wh }
    }
}

/// `img` turned and mirrored as `o` says.
#[must_use]
pub fn oriented(img: RgbaImage, o: Orient) -> RgbaImage {
    use image::imageops::{flip_horizontal, rotate90, rotate180, rotate270};
    let img = if o.mirrored { flip_horizontal(&img) } else { img };
    match o.quarter_turns % 4 {
        1 => rotate90(&img),
        2 => rotate180(&img),
        3 => rotate270(&img),
        _ => img,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct View {
    pub scale: f32,
    pub offset: (f32, f32),
}

#[allow(clippy::cast_precision_loss)] // picture sides are far below f32's exact range
fn size(image: (u32, u32)) -> (f32, f32) {
    (image.0 as f32, image.1 as f32)
}

/// How far past the area a fitted picture may be cropped to cover it: a picture whose shape is within a few points of
/// the stage's fills it, instead of leaving a sliver of stage at two edges.
const SNAP: f32 = 8.0;

/// The picture centred in `area`, scaled as `fit` says.
#[must_use]
pub fn fitted(fit: Fit, image: (u32, u32), area: (f32, f32)) -> View {
    let (w, h) = size(image);
    let scale = if w <= 0.0 || h <= 0.0 {
        1.0
    } else {
        match fit {
            Fit::Fit => {
                let (contain, cover) = ((area.0 / w).min(area.1 / h), (area.0 / w).max(area.1 / h));
                if w * cover - area.0 <= SNAP && h * cover - area.1 <= SNAP {
                    cover
                } else {
                    contain
                }
            }
            Fit::Fill => (area.0 / w).max(area.1 / h),
            Fit::Actual => 1.0,
        }
    };
    View {
        scale,
        offset: ((area.0 - w * scale) / 2.0, (area.1 - h * scale) / 2.0),
    }
}

/// Scaled by `factor` (clamped to [`MIN_SCALE`], [`MAX_SCALE`], or to the current scale when it's already past one)
/// about `cursor`: the picture point under it stays put.
#[must_use]
pub fn zoom_at(v: View, factor: f32, cursor: (f32, f32)) -> View {
    if v.scale <= 0.0 || !factor.is_finite() {
        return v;
    }
    // a fitted view already past a limit (a tiny picture fitted large) never jumps back to it
    let scale = (v.scale * factor).clamp(MIN_SCALE.min(v.scale), MAX_SCALE.max(v.scale));
    let r = scale / v.scale;
    View {
        scale,
        offset: (
            cursor.0 - (cursor.0 - v.offset.0) * r,
            cursor.1 - (cursor.1 - v.offset.1) * r,
        ),
    }
}

/// The zoom factor for a wheel turn of `dy` points. GPUI's delta is positive when scrolling up (a browser's deltaY
/// is the opposite), so up zooms in.
#[must_use]
pub fn wheel_factor(dy: f32) -> f32 {
    (dy * WHEEL_RATE).exp()
}

/// One axis of `pan`: at least `KEEP` points (or all of it, when smaller) of the picture stay in the area.
fn clamp_axis(offset: f32, side: f32, area: f32) -> f32 {
    let keep = KEEP.min(side).min(area);
    let (lo, hi) = (keep - side, area - keep);
    offset.clamp(lo.min(hi), hi.max(lo))
}

/// Moved by `d`, never so far that the picture leaves the area.
#[must_use]
pub fn pan(v: View, d: (f32, f32), image: (u32, u32), area: (f32, f32)) -> View {
    let (w, h) = size(image);
    View {
        scale: v.scale,
        offset: (
            clamp_axis(v.offset.0 + d.0, w * v.scale, area.0),
            clamp_axis(v.offset.1 + d.1, h * v.scale, area.1),
        ),
    }
}

/// A hand zoom carried from one picture to the next (Zoom when you move on: Keep): the same scale, and the point
/// under the area's centre in `from`, as a fraction of that picture, put under the centre in `to`; then clamped as
/// `pan` clamps, so some of the new picture is always on screen.
#[must_use]
pub fn carried(v: View, from: (u32, u32), to: (u32, u32), area: (f32, f32)) -> View {
    let ((fw, fh), (tw, th)) = (size(from), size(to));
    let centre = (area.0 / 2.0, area.1 / 2.0);
    // a side with no size gives no fraction: the middle of the picture
    let fraction = |c: f32, offset: f32, side: f32| {
        let f = if side > 0.0 && v.scale > 0.0 {
            (c - offset) / (side * v.scale)
        } else {
            0.5
        };
        if f.is_finite() { f } else { 0.5 }
    };
    let (fx, fy) = (fraction(centre.0, v.offset.0, fw), fraction(centre.1, v.offset.1, fh));
    let placed = View {
        scale: v.scale,
        offset: (centre.0 - fx * tw * v.scale, centre.1 - fy * th * v.scale),
    };
    pan(placed, (0.0, 0.0), to, area)
}

#[cfg(test)]
mod tests {
    use super::{Fit, KEEP, MAX_SCALE, MIN_SCALE, SNAP, View, WHEEL_LINE, carried, fitted, pan, wheel_factor, zoom_at};
    use proptest::prelude::{prop_assert, proptest};

    #[test]
    fn fitted_modes() {
        let area = (800.0, 600.0);
        // wide picture: fit by width, fill by height
        assert_eq!(
            fitted(Fit::Fit, (1600, 600), area),
            View {
                scale: 0.5,
                offset: (0.0, 150.0)
            }
        );
        assert_eq!(
            fitted(Fit::Fill, (1600, 600), area),
            View {
                scale: 1.0,
                offset: (-400.0, 0.0)
            }
        );
        assert_eq!(
            fitted(Fit::Actual, (400, 200), area),
            View {
                scale: 1.0,
                offset: (200.0, 200.0)
            }
        );
        // a small picture is enlarged to fit, as contain does
        assert_eq!(fitted(Fit::Fit, (400, 300), area).scale, 2.0);
        // nearly the stage's shape: covering crops 4 points a side rather than leaving a 5-point sliver at both edges
        let near = fitted(Fit::Fit, (1067, 800), (1077.0, 800.0));
        assert!((near.scale * 1067.0 - 1077.0).abs() < 1e-3, "{near:?}");
        assert!(near.offset.0.abs() < 1e-3 && near.offset.1 >= -SNAP / 2.0, "{near:?}");
        // a clearly different shape still fits whole
        assert_eq!(fitted(Fit::Fit, (1000, 800), (1077.0, 800.0)).scale, 1.0);
    }

    #[test]
    fn wheel_notch_zooms_about_22_percent() {
        let notch = wheel_factor(3.0 * WHEEL_LINE);
        assert!((notch - 1.219).abs() < 1e-3, "{notch}");
        assert!(
            (wheel_factor(-3.0 * WHEEL_LINE) * notch - 1.0).abs() < 1e-5,
            "down undoes up"
        );
    }

    #[test]
    fn fit_cycles() {
        assert_eq!(Fit::Fit.next(), Fit::Fill);
        assert_eq!(Fit::Fill.next(), Fit::Actual);
        assert_eq!(Fit::Actual.next(), Fit::Fit);
    }

    #[test]
    fn pan_is_clamped() {
        let v = View {
            scale: 1.0,
            offset: (0.0, 0.0),
        };
        let (image, area) = ((1000, 500), (800.0, 600.0));
        assert_eq!(
            pan(v, (10.0, 20.0), image, area).offset,
            (10.0, 20.0),
            "inside: as dragged"
        );
        // far right / down: 32 points stay at the left / top edge
        assert_eq!(pan(v, (5000.0, 5000.0), image, area).offset, (768.0, 568.0));
        // far left / up: 32 points stay at the right / bottom edge
        assert_eq!(pan(v, (-5000.0, -5000.0), image, area).offset, (-968.0, -468.0));
        // a picture smaller than 32 points stays whole
        let tiny = View {
            scale: 1.0,
            offset: (0.0, 0.0),
        };
        assert_eq!(pan(tiny, (-50.0, 900.0), (10, 10), area).offset, (0.0, 590.0));
    }

    #[test]
    fn zoom_is_clamped() {
        let v = View {
            scale: 1.0,
            offset: (0.0, 0.0),
        };
        assert_eq!(zoom_at(v, 1000.0, (0.0, 0.0)).scale, MAX_SCALE);
        assert_eq!(zoom_at(v, 0.0001, (0.0, 0.0)).scale, MIN_SCALE);
        let big = View {
            scale: 100.0,
            offset: (0.0, 0.0),
        };
        assert_eq!(
            zoom_at(big, 1.1, (0.0, 0.0)).scale,
            100.0,
            "past the limit: no further, but no jump back"
        );
        assert_eq!(zoom_at(big, 0.5, (0.0, 0.0)).scale, 50.0);
    }

    #[test]
    fn carried_keeps_the_centre_fraction() {
        let area = (800.0, 600.0);
        // zoomed 2x on a 1000x500 picture with its point (250, 125), a quarter in each way, at the centre (400, 300)
        let v = View {
            scale: 2.0,
            offset: (400.0 - 500.0, 300.0 - 250.0),
        };
        let c = carried(v, (1000, 500), (2000, 1000), area);
        assert_eq!(c.scale, 2.0, "the scale stays");
        // a quarter of 2000x1000 is (500, 250), at 2x 1000, 500 points in
        assert_eq!(c.offset, (400.0 - 1000.0, 300.0 - 500.0));
        // the same shape and size: nothing moves
        assert_eq!(carried(v, (1000, 500), (1000, 500), area), v);
        // a picture with no size yet: its middle, never NaN
        let none = carried(v, (0, 0), (1000, 500), area);
        assert_eq!(none.offset, (400.0 - 1000.0, 300.0 - 500.0));
    }

    proptest! {
        /// Whatever the two pictures, at least `KEEP` points of the new one (or all of it, when smaller) stay on
        /// screen, as `pan` keeps them.
        #[test]
        fn carried_stays_on_screen(
            scale in MIN_SCALE..MAX_SCALE,
            ox in -20000.0f32..20000.0,
            oy in -20000.0f32..20000.0,
            fw in 0u32..8000,
            fh in 0u32..8000,
            tw in 1u32..8000,
            th in 1u32..8000,
            aw in 100.0f32..3000.0,
            ah in 100.0f32..2000.0,
        ) {
            let c = carried(View { scale, offset: (ox, oy) }, (fw, fh), (tw, th), (aw, ah));
            prop_assert!((c.scale - scale).abs() < f32::EPSILON);
            #[allow(clippy::cast_precision_loss)]
            for (offset, side, area) in [(c.offset.0, tw as f32 * scale, aw), (c.offset.1, th as f32 * scale, ah)] {
                let keep = KEEP.min(side).min(area);
                let shown = (offset + side).min(area) - offset.max(0.0);
                prop_assert!(shown >= keep - 0.01, "{shown} < {keep}: {c:?}");
            }
        }

        #[test]
        fn zoom_at_keeps_point_under_cursor(
            scale in MIN_SCALE..MAX_SCALE,
            ox in -2000.0f32..2000.0,
            oy in -2000.0f32..2000.0,
            cx in 0.0f32..2000.0,
            cy in 0.0f32..1500.0,
            factor in 0.01f32..100.0,
        ) {
            let v = View { scale, offset: (ox, oy) };
            let point = ((cx - ox) / scale, (cy - oy) / scale);
            let z = zoom_at(v, factor, (cx, cy));
            prop_assert!((MIN_SCALE..=MAX_SCALE).contains(&z.scale));
            let landed = (z.offset.0 + point.0 * z.scale, z.offset.1 + point.1 * z.scale);
            prop_assert!((landed.0 - cx).abs() < 0.5 && (landed.1 - cy).abs() < 0.5, "{landed:?} vs {cx},{cy}");
        }
    }
}
