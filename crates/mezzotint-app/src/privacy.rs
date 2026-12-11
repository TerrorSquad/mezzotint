//! Privacy on screen: the neutral window title and the quick-hide cover.

use crate::thumbs::{Thumbs, Tile};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, DispatchPhase, InteractiveElement as _, IntoElement, MouseExitEvent, MouseMoveEvent, ParentElement as _,
    Styled as _, TestSupportExt as _, WeakEntity, actions, canvas, div, rems,
};

/// The window title, always: a gallery's name never reaches the OS. There is no setting for it.
pub const TITLE: &str = "Mezzotint";

actions!(privacy, [QuickHide]);

/// The cover's clock text: local time, `HH:MM`.
#[must_use]
pub fn clock() -> String {
    // a fixed time in test builds, so the approved screenshots of the cover never change with the hour
    if cfg!(feature = "test-support") {
        return "12:00".into();
    }
    jiff::ZonedDateTime::now().strftime("%H:%M").to_string()
}

/// What the window shows while hidden: the plain background and a small clock, nothing else. No hint of the key
/// that lifts it, no name: a glance over the shoulder learns nothing, not even which program this is.
pub fn cover(cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .id("cover")
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.background)
        .text_color(theme.muted_foreground)
        .child(div().text_size(rems(2.)).child(clock()))
        // findable by UI tests (a no-op in the app's own build)
        .test_support()
}

/// Thumbnail blur for one grid or strip: with it on, a tile shows its 20 px placeholder unless the pointer is over
/// it, inside the window, and the window is in front. One rule for every place thumbnails are drawn.
#[allow(clippy::struct_excessive_bools)] // four independent facts about one pointer, not a state machine
pub struct Reveal {
    pub blur: bool,
    /// The item under the pointer, as GPUI last said.
    hovered: Option<usize>,
    /// The pointer left the window. GPUI then says "not hovered", but its next frame says "hovered" again from the
    /// last position it saw, so blur also checks this, cleared by the next move inside the window.
    pointer_out: bool,
    /// Blur also returns while another window is in front.
    window_active: bool,
    /// Hover plays an animated tile (Play animations in grids, On hover): a change of hover draws again. With blur's
    /// reveal, the one per-tile hover state a grid keeps.
    pub track: bool,
}

impl Reveal {
    #[must_use]
    /// `window_active` is the window's state now; the activation observer keeps it up to date after.
    pub fn new(blur: bool, window_active: bool) -> Self {
        Reveal {
            blur,
            hovered: None,
            pointer_out: false,
            window_active,
            track: false,
        }
    }

    pub fn set_active(&mut self, active: bool) {
        self.window_active = active;
    }

    #[must_use]
    pub fn active(&self) -> bool {
        self.window_active
    }

    /// The item under the pointer, inside the window, in front.
    #[must_use]
    pub fn hovered(&self) -> Option<usize> {
        self.hovered.filter(|_| !self.pointer_out && self.window_active)
    }

    /// GPUI's hover report for item `i`; true when the view must draw again.
    pub fn hover(&mut self, i: usize, over: bool) -> bool {
        if over {
            self.hovered = Some(i);
        } else if self.hovered == Some(i) {
            self.hovered = None;
        }
        self.blur || self.track
    }

    /// Whether item `i` shows as it is: blur is off, or the pointer is over it, inside the window, in front.
    #[must_use]
    pub fn shows(&self, i: usize) -> bool {
        !self.blur || (self.hovered == Some(i) && !self.pointer_out && self.window_active)
    }

    /// What item `i` paints: the placeholder under blur, unless it is revealed.
    pub fn painted(&self, i: usize, thumbs: &mut Thumbs, gallery: &str, file: &str) -> Tile {
        let tile = thumbs.get(gallery, file);
        if !self.shows(i) && matches!(tile, Tile::Ready(_)) {
            // ponytail: a placeholder evicted while its full thumbnail stays shows an empty tile; the caps are
            // 20000 vs 1500, so this needs a very long scroll
            thumbs
                .placeholder(gallery, file)
                .map_or(Tile::Pending, Tile::Placeholder)
        } else {
            tile
        }
    }
}

/// Notes the pointer leaving the window and coming back (any move inside it, seen before the tiles see it).
/// `reveal` finds the view's `Reveal`.
pub fn pointer_watch<V: 'static>(view: WeakEntity<V>, reveal: fn(&mut V) -> &mut Reveal) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            let exit = view.clone();
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble {
                    let _ = exit.update(cx, |v, cx| {
                        reveal(v).pointer_out = true;
                        cx.notify();
                    });
                }
            });
            let moved = view.clone();
            window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    let _ = moved.update(cx, |v, cx| {
                        let r = reveal(v);
                        if r.pointer_out {
                            r.pointer_out = false;
                            cx.notify();
                        }
                    });
                }
            });
        },
    )
    .absolute()
    .size_0()
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock_is_hh_mm() {
        let c = super::clock();
        let b = c.as_bytes();
        assert!(
            c.len() == 5 && b[2] == b':' && c.bytes().filter(u8::is_ascii_digit).count() == 4,
            "{c}"
        );
    }
}
