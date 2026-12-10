//! The vertical strip: every picture stacked at the stage's width, top to bottom, laid out from the listed sizes
//! (`reading::strip_offsets`) so laying out decodes nothing, and only the pictures on screen drawn. The viewer owns
//! one, scrolls it and hands it the decoded pictures.

use crate::look;
use crate::reading::{current, max_scroll, step_top, strip_offsets, visible};
use crate::viewer::image_size;
use gpui_kit::{Div, ParentElement as _, RenderImage, Styled as _, div, px};
use std::ops::Range;
use std::sync::Arc;

/// The space under each picture.
pub const GAP: f64 = 4.0;
/// ↓ and Page Down scroll this much of a screen: most of it, so a line of the last one stays in view.
pub const PAGE: f64 = 0.85;

/// The strip's layout and where it is scrolled to, in strip positions (the viewer's order).
#[derive(Default)]
pub struct Strip {
    /// `strip_offsets` at `width`: empty until laid out.
    offsets: Vec<f64>,
    width: f64,
    /// How far down the strip the screen's top is.
    scroll: f64,
    /// The screen's height at the last layout or scroll.
    height: f64,
    /// Laid out afresh: this picture's top goes to the screen's top.
    anchor: usize,
}

impl Strip {
    /// A strip not laid out yet, opening on picture `pos`.
    #[must_use]
    pub fn at(pos: usize) -> Strip {
        Strip {
            anchor: pos,
            ..Strip::default()
        }
    }

    #[must_use]
    pub fn laid_out(&self) -> bool {
        !self.offsets.is_empty()
    }

    #[must_use]
    pub fn offsets(&self) -> &[f64] {
        &self.offsets
    }

    #[must_use]
    pub fn width(&self) -> f64 {
        self.width
    }

    #[must_use]
    pub fn scroll(&self) -> f64 {
        self.scroll
    }

    /// Lays out for a screen `width` x `height` when its width changed (or nothing is laid out yet), keeping the
    /// current picture where it was on screen; `sizes` (the listed sizes, by position) is asked for only then. True
    /// when what is on screen may have changed: it laid out, or the screen's height changed.
    pub fn layout(&mut self, width: f32, height: f32, sizes: impl FnOnce() -> Vec<Option<(u32, u32)>>) -> bool {
        let (width, height) = (f64::from(width), f64::from(height));
        let taller = (self.height - height).abs() >= 0.5;
        self.height = height;
        if width <= 0.0 || (self.laid_out() && (self.width - width).abs() < 0.5) {
            self.clamp();
            return taller && self.laid_out();
        }
        // where the line a third of the way down is, as a share of its picture
        let keep = self.laid_out().then(|| {
            let cur = current(&self.offsets, self.scroll, height);
            let (top, end) = (self.offsets[cur], self.offsets[cur + 1]);
            (cur, (self.scroll + height / 3.0 - top) / (end - top).max(1.0))
        });
        self.offsets = strip_offsets(&sizes(), width, GAP);
        self.width = width;
        self.scroll = match keep {
            Some((cur, share)) if cur + 1 < self.offsets.len() => {
                let (top, end) = (self.offsets[cur], self.offsets[cur + 1]);
                top + share * (end - top) - height / 3.0
            }
            _ => self.offsets.get(self.anchor).copied().unwrap_or(0.0),
        };
        self.clamp();
        true
    }

    /// Lays out afresh on the next `layout`, opening on picture `pos` (the order or the pictures changed).
    pub fn reset(&mut self, pos: usize) {
        *self = Strip::at(pos);
    }

    fn clamp(&mut self) {
        self.scroll = self.scroll.clamp(0.0, max_scroll(&self.offsets, self.height));
    }

    pub fn scroll_to(&mut self, top: f64) {
        self.scroll = top;
        self.clamp();
    }

    pub fn scroll_by(&mut self, d: f64) {
        self.scroll_to(self.scroll + d);
    }

    /// Puts picture `pos`'s top at the screen's top (once laid out, else when it is).
    pub fn reveal(&mut self, pos: usize) {
        match self.offsets.get(pos) {
            Some(&top) if self.laid_out() => self.scroll_to(top),
            _ => self.anchor = pos,
        }
    }

    /// ← →: to the top of the previous or next picture.
    pub fn step(&mut self, forward: bool) {
        if let Some(top) = step_top(&self.offsets, self.scroll, forward) {
            self.scroll_to(top);
        }
    }

    /// Home End.
    pub fn end(&mut self, last: bool) {
        self.scroll_to(if last { f64::MAX } else { 0.0 });
    }

    /// The picture a third of the way down the screen.
    #[must_use]
    pub fn current(&self) -> usize {
        current(&self.offsets, self.scroll, self.height)
    }

    /// The pictures on screen.
    #[must_use]
    pub fn visible(&self) -> Range<usize> {
        visible(&self.offsets, self.scroll, self.height)
    }

    /// The pictures on screen, each with its decoded picture (`image` of its position) contained in its listed box
    /// (a picture its EXIF turns is drawn inside the box its listed size makes), or an empty panel while it decodes.
    /// `draw` makes the element that fills the picture's box (the viewer's `picture`).
    pub fn element(
        &self,
        image: impl Fn(usize) -> Option<Arc<RenderImage>>,
        draw: impl Fn(&Arc<RenderImage>) -> Div,
    ) -> Div {
        let pictures = self.visible().map(|pos| {
            let (top, end) = (self.offsets[pos], self.offsets[pos + 1]);
            // only what is on screen goes to f32: differences of a few thousand px
            #[allow(clippy::cast_possible_truncation)]
            let (sw, sh) = (self.width as f32, (end - top - GAP) as f32);
            #[allow(clippy::cast_possible_truncation)]
            let slot = div()
                .absolute()
                .left_0()
                .top(px((top - self.scroll) as f32))
                .w(px(sw))
                .h(px(sh));
            match image(pos) {
                Some(picture) => {
                    // contained: as large as fits the slot, in its middle
                    let (iw, ih) = image_size(&picture);
                    #[allow(clippy::cast_precision_loss)] // picture sides are far below f32's exact range
                    let (iw, ih) = (iw.max(1) as f32, ih.max(1) as f32);
                    let scale = (sw / iw).min(sh / ih);
                    let (w, h) = (iw * scale, ih * scale);
                    slot.child(
                        draw(&picture)
                            .absolute()
                            .left(px((sw - w) / 2.0))
                            .top(px((sh - h) / 2.0))
                            .w(px(w))
                            .h(px(h)),
                    )
                }
                None => slot.bg(look::PANEL),
            }
        });
        div().absolute().top_0().left_0().size_full().children(pictures)
    }
}
