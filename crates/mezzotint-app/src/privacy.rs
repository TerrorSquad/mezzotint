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
    jiff::ZonedDateTime::now().strftime("%H:%M").to_string()
}

/// The cover's one line under the clock: how to lift it, nothing of the library (no name, no count). The key is
/// named (`actions::key_name`); on screen it is a keycap between the words.
#[must_use]
pub fn cover_hint(keys: &str) -> String {
    match keys.split_whitespace().next() {
        Some(key) => format!("Press {} to show Mezzotint", crate::actions::key_name(key)),
        None => "Choose Hide now again to show Mezzotint".into(),
    }
}

/// What the window shows while hidden: the plain background, a small clock and the quiet hint that lifts it (`keys`:
/// quick-hide's keys now, the first drawn as a keycap and named, so a backtick isn't a speck), and nothing of the
/// library.
pub fn cover(keys: &str, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let hint = match keys.split_whitespace().next() {
        Some(key) => div()
            .flex()
            .items_center()
            .gap_1p5()
            .child(crate::chrome::text("Press"))
            // the keycap in the cover's own muted ink, edge and letters alike: the cover paints nothing but the
            // background and muted text (`cover_is_neutral_in_both_themes`)
            .child(
                crate::chrome::keycap(key, cx)
                    .border_color(theme.muted_foreground)
                    .text_color(theme.muted_foreground)
                    .id("cover-key")
                    .test_support(),
            )
            .child(crate::chrome::text("to show Mezzotint")),
        None => div().child(crate::chrome::text(cover_hint(keys))),
    };
    div()
        .id("cover")
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .items_center()
        .justify_center()
        .bg(theme.background)
        .text_color(theme.muted_foreground)
        .child(div().text_size(rems(2.)).child(clock()))
        .child(div().id("cover-hint").text_sm().child(hint))
        // findable by UI tests (a no-op in the app's own build)
        .test_support()
}

/// Thumbnail blur for one grid or strip: with it on, a tile shows its 20 px placeholder unless the pointer is over
/// it, inside the window, and the window is in front. One rule for every place thumbnails are drawn.
pub struct Reveal {
    pub blur: bool,
    /// The item under the pointer, as GPUI last said.
    hovered: Option<usize>,
    /// The pointer left the window. GPUI then says "not hovered", but its next frame says "hovered" again from the
    /// last position it saw, so blur also checks this, cleared by the next move inside the window.
    pointer_out: bool,
    /// Blur also returns while another window is in front.
    window_active: bool,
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
        }
    }

    pub fn set_active(&mut self, active: bool) {
        self.window_active = active;
    }

    /// GPUI's hover report for item `i`; true when the view must draw again.
    pub fn hover(&mut self, i: usize, over: bool) -> bool {
        if over {
            self.hovered = Some(i);
        } else if self.hovered == Some(i) {
            self.hovered = None;
        }
        self.blur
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
