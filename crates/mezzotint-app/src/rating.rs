//! Ratings and colour labels on screen (ADR 0017): a tile's stars and colour dot (plain elements, drawn only when
//! set, so an unlabelled grid looks as it did and a 50k grid adds nothing), the viewer's row of five, and the colour
//! picker over the galleries grid.

use crate::look;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{
    AnyElement, Context, ElementId, FocusHandle, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    px, rems,
};
use mezzotint_core::labels::{Colour, MAX_RATING};
use mezzotint_core::query::COLOURS;

/// "3 stars", "1 star": a rating's words (tooltips and the screen reader).
#[must_use]
pub fn stars_words(rating: u8) -> String {
    if rating == 1 {
        "1 star".into()
    } else {
        format!("{rating} stars")
    }
}

/// `rating` filled stars in a row, `size` each: a tile's rating. Nothing for no rating.
pub fn stars(id: impl Into<ElementId>, rating: u8, colour: Hsla, size: f32) -> Option<AnyElement> {
    (rating > 0).then(|| {
        div()
            .id(id)
            .flex()
            .flex_shrink_0()
            .items_center()
            .text_color(colour)
            .children((0..rating).map(|_| Icon::new(IconName::StarFill).size(px(size))))
            .test_support()
            .into_any_element()
    })
}

/// A colour label's dot, `size` across.
pub fn dot(id: impl Into<ElementId>, colour: Hsla, size: f32) -> AnyElement {
    div()
        .id(id)
        .flex_shrink_0()
        .size(px(size))
        .rounded_full()
        .bg(colour)
        .test_support()
        .into_any_element()
}

/// The viewer's five stars, filled up to `rating` (on its dark stage); a click on star `n` rates `n`, on the star
/// already the rating clears it.
pub fn star_row<V: 'static>(
    id: &'static str,
    rating: u8,
    rate: impl Fn(&mut V, u8, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let on = look::mark(look::STAR_RATED, true);
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_0p5()
        .children((1..=MAX_RATING).map(|n| {
            let rate = rate.clone();
            let filled = n <= rating;
            div()
                .id(SharedString::from(format!("{id}-{n}")))
                .cursor_pointer()
                .text_color(if filled { on } else { look::CHROME_MUTED })
                .hover(|s| s.text_color(look::CHROME_FG))
                .child(Icon::new(if filled { IconName::StarFill } else { IconName::Star }).size(px(16.)))
                .on_click(cx.listener(move |v, _, _, cx| {
                    cx.stop_propagation();
                    rate(v, if n == rating { 0 } else { n }, cx);
                }))
                .test_support()
        }))
        .test_support()
        .into_any_element()
}

/// The colour picker over the galleries grid: seven swatches and None, for `count` galleries (`current`: the one
/// label they share, if they share one). Esc or a click outside closes it.
pub fn picker<V: 'static>(
    count: usize,
    current: Option<Colour>,
    focus: &FocusHandle,
    pick: impl Fn(&mut V, Option<Colour>, &mut Window, &mut Context<V>) + Clone + 'static,
    close: impl Fn(&mut V, &mut Window, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let dark = theme.is_dark();
    let heading = if count == 1 {
        "Colour label".to_string()
    } else {
        format!("Colour label for {count} galleries")
    };
    let swatches = COLOURS.iter().map(|&(name, colour)| {
        let pick = pick.clone();
        let chosen = current == Some(colour);
        div()
            .id(SharedString::from(format!("colour-{name}")))
            .size(rems(2.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .border_2()
            .border_color(if chosen {
                theme.foreground
            } else {
                gpui_kit::transparent_black()
            })
            .hover(|s| s.border_color(theme.muted_foreground))
            .child(
                div()
                    .size(rems(1.375))
                    .rounded_full()
                    .bg(look::mark(look::label_pair(colour), dark)),
            )
            .tooltip({
                let word = capitalised(name);
                move |window, cx| gpui_kit::component::tooltip::Tooltip::new(word.clone()).build(window, cx)
            })
            .on_click(cx.listener(move |v, _, window, cx| pick(v, Some(colour), window, cx)))
            .test_support()
    });
    let none = {
        let pick = pick.clone();
        Button::new("colour-none")
            .label("None")
            .ghost()
            .on_click(cx.listener(move |v, _, window, cx| pick(v, None, window, cx)))
    };
    let (close_out, close_key) = (close.clone(), close);
    div()
        .id("colour-picker-backdrop")
        .absolute()
        .size_full()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, _, window, cx| {
                cx.stop_propagation();
                close_out(v, window, cx);
            }),
        )
        .flex()
        .items_start()
        .justify_center()
        .pt(rems(6.))
        .child(
            div()
                .id("colour-picker")
                .track_focus(focus)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(cx.listener(move |v, e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        close_key(v, window, cx);
                    }
                }))
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .rounded(theme.radius_lg)
                .bg(theme.popover)
                .text_color(theme.popover_foreground)
                .shadow_lg()
                .child(crate::chrome::section_title(heading, cx))
                .child(div().flex().items_center().gap_1().children(swatches).child(none))
                .test_support(),
        )
        .into_any_element()
}

/// "Red" for "red".
fn capitalised(word: &str) -> SharedString {
    let mut c = word.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
        .into()
}

/// Settings' **Clear what I've seen** asking first: Clear, or Cancel (Esc, a click outside).
pub fn clear_seen_dialog<V: 'static>(
    focus: &FocusHandle,
    answer: impl Fn(&mut V, bool, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let (out, key, no, yes) = (answer.clone(), answer.clone(), answer.clone(), answer);
    div()
        .id("clear-seen-backdrop")
        .absolute()
        .size_full()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                out(v, false, cx);
            }),
        )
        // in the middle of the window, as every other dialog, not over the Settings row it came from
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .child(
            div()
                .id("clear-seen-dialog")
                .track_focus(focus)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(cx.listener(move |v, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        key(v, false, cx);
                    }
                }))
                .w(rems(26.))
                .max_w_full()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(theme.popover_foreground)
                .shadow_lg()
                .child(crate::chrome::section_title("Clear what you've seen?", cx))
                .child(crate::chrome::text(
                    "Every gallery and picture shows as unseen again, and no gallery remembers where you were. This can't \
                     be undone.",
                ))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("clear-seen-cancel")
                                .label("Cancel")
                                .outline()
                                .on_click(cx.listener(move |v, _, _, cx| no(v, false, cx))),
                        )
                        .child(
                            Button::new("clear-seen-confirm")
                                .label("Clear")
                                .danger()
                                .on_click(cx.listener(move |v, _, _, cx| yes(v, true, cx))),
                        ),
                )
                .test_support(),
        )
        .into_any_element()
}
