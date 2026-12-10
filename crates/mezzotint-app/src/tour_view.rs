//! A guided tour on screen (ADR 0028, decision 2): a scrim over the window but the ringed control, Show me's own
//! ring (drawn by the root, never a second highlight) and a card beside it with the step's words, where the tour is,
//! Back, Next or Done, and Skip tour. The scrim takes every click, so a tour can't change the library; the card holds
//! the keyboard (Right and Enter go on, Left goes back, Tab goes round its buttons, Esc ends it through `app.back`).
//! Nothing moves: no animation. The tour itself lives on the app (`MezzotintApp::tour`), in memory only.

use crate::app::{MezzotintApp, Screen};
use crate::chrome;
use crate::showme::{self, NOT_ON_SCREEN};
use crate::tours::{self, Step, Tour};
use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, Bounds, Context, FocusHandle, FontWeight, Global, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Pixels, Point, Role, Size, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window, canvas, div, fill, point, px, rems,
};

/// The key context the card sets while it has the keyboard.
pub const TOUR: &str = "Tour";

/// Room between the card and the ring, and between the card and the window's edge.
pub const GAP: Pixels = px(12.);

/// A tour on screen. Memory only: nothing about it is saved, and it ends with the cover, a lock, the panic key, a
/// narrowing view and the window's close.
pub struct Touring {
    pub tour: &'static Tour,
    /// The steps this system shows (the ☰ step only where the menu is drawn).
    pub steps: Vec<&'static Step>,
    pub at: usize,
    /// The screen it began on: every way of ending it comes back here.
    pub start: Screen,
    /// What had the keyboard when it began, which has it again after.
    pub back: Option<FocusHandle>,
    /// The card's: it holds the keyboard while the tour shows.
    pub focus: FocusHandle,
    /// This step's control isn't drawn: the card says so, in Show me's words, and Next still works.
    pub missing: bool,
}

impl Touring {
    #[must_use]
    pub fn step(&self) -> &'static Step {
        self.steps[self.at]
    }

    #[must_use]
    pub fn last(&self) -> bool {
        self.at + 1 >= self.steps.len()
    }
}

/// Where the ring and the card were drawn in the last frame: the next frame places the card from them, and draws
/// once more when they moved (a step's control is found while its frame paints).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct TourDrawn {
    pub ring: Option<Bounds<Pixels>>,
    pub card: Option<Bounds<Pixels>>,
}

impl Global for TourDrawn {}

/// Where the card goes, pure: beside the ring on the first side with room for it (right, left, below, above), inside
/// the window and clear of the ring; with no side wide enough, below or above (where there is more room) and kept
/// in the window; with no ring, in the middle.
#[must_use]
pub fn card_at(ring: Option<Bounds<Pixels>>, card: Size<Pixels>, window: Size<Pixels>) -> Point<Pixels> {
    let (gap, cw, ch, ww, wh) = (
        f32::from(GAP),
        f32::from(card.width),
        f32::from(card.height),
        f32::from(window.width),
        f32::from(window.height),
    );
    // as far along as `v`, but inside the window (the top-left edge wins in a window too small for it)
    let clamp = |v: f32, len: f32, max: f32| v.min(max - len - gap).max(gap);
    let Some(r) = ring else {
        return point(px(((ww - cw) / 2.).max(gap)), px(((wh - ch) / 2.).max(gap)));
    };
    let (left, top, right, bottom) = (
        f32::from(r.left()),
        f32::from(r.top()),
        f32::from(r.right()),
        f32::from(r.bottom()),
    );
    let fits = |x: f32, y: f32| x >= gap && y >= gap && x + cw <= ww - gap && y + ch <= wh - gap;
    let beside_y = clamp(top, ch, wh);
    let along_x = clamp(left, cw, ww);
    let sides = [
        (right + gap, beside_y),
        (left - gap - cw, beside_y),
        (along_x, bottom + gap),
        (along_x, top - gap - ch),
    ];
    let (x, y) = sides.into_iter().find(|&(x, y)| fits(x, y)).unwrap_or_else(|| {
        if wh - bottom >= top {
            (along_x, clamp(bottom + gap, ch, wh))
        } else {
            (along_x, clamp(top - gap - ch, ch, wh))
        }
    });
    point(px(x), px(y))
}

/// The tour over the window: the scrim with the ring's box left clear, and the card. `None` with no tour.
pub fn overlay(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let t = app.tour.as_ref()?;
    let drawn = cx.try_global::<TourDrawn>().copied().unwrap_or_default();
    // until the card has been drawn once, a guess at its height: the next frame has the real one
    let size = drawn.card.map_or_else(
        || gpui_kit::size(rems(22.).to_pixels(window.rem_size()), px(220.)),
        |b| b.size,
    );
    let at = card_at(drawn.ring.filter(|_| !t.missing), size, window.viewport_size());
    let placed_from = (drawn.ring, drawn.card.map(|b| b.size));
    Some(
        div()
            .id("tour")
            .test_support()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            // the scrim takes every click and wheel: nothing under it acts while the tour shows
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(scrim(placed_from, cx))
            .child(card(t, at, window, cx))
            .into_any_element(),
    )
}

/// The least the scrim dims: Mezzotint Light's `overlay` (5 % black) left the tour's scrim all but invisible
/// (review 2026-12-02), so a tour's clicks seemed to go nowhere for no reason.
pub const SCRIM_ALPHA: f32 = 0.3;

/// The scrim's colour: the theme's `overlay`, at least `SCRIM_ALPHA` opaque.
#[must_use]
pub fn scrim_colour(overlay: gpui_kit::Hsla) -> gpui_kit::Hsla {
    gpui_kit::Hsla {
        a: overlay.a.max(SCRIM_ALPHA),
        ..overlay
    }
}

/// The scrim: four quads round this frame's ring (painted just before it), the whole window without one. It notes
/// where the ring and the card were drawn, and draws once more when the card was placed from older ones.
fn scrim(
    placed_from: (Option<Bounds<Pixels>>, Option<Size<Pixels>>),
    cx: &mut Context<MezzotintApp>,
) -> impl IntoElement + use<> {
    let colour = scrim_colour(cx.theme().overlay);
    let app = cx.weak_entity();
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let ring = cx.try_global::<showme::Anchors>().and_then(|a| a.ring);
            match ring {
                Some(r) => {
                    let (l, t, rr, b) = (r.left(), r.top(), r.right(), r.bottom());
                    let (wl, wt, wr, wb) = (bounds.left(), bounds.top(), bounds.right(), bounds.bottom());
                    for q in [
                        Bounds::from_corners(point(wl, wt), point(wr, t)),
                        Bounds::from_corners(point(wl, b), point(wr, wb)),
                        Bounds::from_corners(point(wl, t), point(l, b)),
                        Bounds::from_corners(point(rr, t), point(wr, b)),
                    ] {
                        if q.size.width > px(0.) && q.size.height > px(0.) {
                            window.paint_quad(fill(q, colour));
                        }
                    }
                }
                None => window.paint_quad(fill(bounds, colour)),
            }
            let card = cx.try_global::<TourDrawn>().and_then(|d| d.card);
            cx.set_global(TourDrawn { ring, card });
            // the card was placed from an older ring or size: once more, from these
            if (ring, card.map(|b| b.size)) != placed_from {
                let app = app.clone();
                window.defer(cx, move |_, cx| {
                    let _ = app.update(cx, |_, cx| cx.notify());
                });
            }
        },
    )
    .absolute()
    .size_full()
}

/// The card at `at`: the step's title and where the tour is, its words (keys as bound now), Show me's words when its
/// control isn't drawn, then Skip tour, Back and Next (Done on the last). It holds the keyboard, Tab kept inside.
fn card(t: &Touring, at: Point<Pixels>, window: &mut Window, cx: &mut Context<MezzotintApp>) -> impl IntoElement {
    let step = t.step();
    let theme = cx.theme();
    // the card's own box, measured as it is laid out
    let measure = canvas(
        |bounds, _, cx: &mut App| {
            let mut d = cx.try_global::<TourDrawn>().copied().unwrap_or_default();
            d.card = Some(bounds);
            cx.set_global(d);
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full();
    let body = crate::actions::fill_keys(step.body, |id| crate::actions::keys_for(id, window));
    let head = div()
        .flex()
        .items_baseline()
        .justify_between()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(chrome::text(step.title)),
        )
        .child(
            div()
                .id("tour-progress")
                .test_support()
                .child(chrome::meta(tours::progress(t.at, t.steps.len()), cx)),
        );
    let buttons = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            chrome::button("tour-skip", crate::qa::Kind::Button)
                .label("Skip tour")
                .ghost()
                .small()
                .on_click(cx.listener(|app, _, _, cx| app.end_tour(true, cx))),
        )
        .child(div().flex_1())
        .child(
            chrome::button("tour-back", crate::qa::Kind::Button)
                .label("Back")
                .outline()
                .small()
                .disabled(t.at == 0)
                .on_click(cx.listener(|app, _, _, cx| app.tour_back(cx))),
        )
        .child(
            chrome::button("tour-next", crate::qa::Kind::Button)
                .label(if t.last() { "Done" } else { "Next" })
                .primary()
                .small()
                .on_click(cx.listener(|app, _, _, cx| app.tour_next(cx))),
        );
    div()
        .id("tour-card")
        .test_support()
        .role(Role::Dialog)
        .aria_label(step.title)
        .track_focus(&t.focus)
        .key_context(TOUR)
        .on_key_down(cx.listener(card_key))
        .absolute()
        .left(at.x)
        .top(at.y)
        .w(rems(22.))
        .max_w(window.viewport_size().width - GAP * 2.)
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(theme.border)
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .shadow_lg()
        .child(measure)
        .child(head)
        .child(TextView::markdown("tour-body", body).style(TextViewStyle::default()))
        .children(t.missing.then(|| {
            div()
                .id("tour-missing")
                .test_support()
                .child(chrome::meta(NOT_ON_SCREEN, cx))
        }))
        .child(buttons)
        .focus_trap("tour-card", &t.focus)
}

/// The card's keys: Right and Enter go on, Left goes back, Tab and Shift-Tab go round its buttons.
fn card_key(app: &mut MezzotintApp, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<MezzotintApp>) {
    match e.keystroke.key.as_str() {
        "right" | "enter" => app.tour_next(cx),
        "left" => app.tour_back(cx),
        "tab" => {
            if let Some(t) = &app.tour {
                tab_within(&t.focus, !e.keystroke.modifiers.shift, window, cx);
            }
        }
        _ => return,
    }
    cx.stop_propagation();
}

/// Tab (or Shift-Tab with `forward` false) to the next stop inside `card`, round its controls and never out to what
/// the scrim covers. gpui-kit's `Root` keeps Tab in the card's `focus_trap` too, and its binding comes first where
/// there is one; this holds the card where no `Root` handles Tab (a window built without one, the test harness).
pub fn tab_within(card: &FocusHandle, forward: bool, window: &mut Window, cx: &mut App) {
    let advance = if forward {
        Window::focus_next
    } else {
        Window::focus_prev
    };
    advance(window, cx);
    // the window's tab order once round at most: a stop seen twice means none inside the card was reachable
    let mut seen = Vec::new();
    while !card.contains_focused(window, cx) {
        let at = window.focused(cx);
        if seen.contains(&at) {
            card.focus(window, cx);
            return;
        }
        seen.push(at);
        advance(window, cx);
    }
}

/// Take a tour…'s card: one row per tour, a click (or Enter) starts it. Drawn over the screen like the cheat-sheet,
/// in its focus (`MezzotintApp::sheet_overlay`); Esc or a press outside closes it.
pub fn tours_card(
    focus: &FocusHandle,
    app: gpui_kit::WeakEntity<MezzotintApp>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let rows: Vec<AnyElement> = tours::TOURS
        .iter()
        .map(|t| {
            let id = t.id;
            chrome::pressable_row(gpui_kit::SharedString::from(format!("tour-{id}")), t.title, window, cx)
                .on_click(move |_, window, cx| {
                    window.dispatch_action(Box::new(crate::actions::StartTour { id: id.into() }), cx);
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(chrome::text(t.title))
                        .child(chrome::meta(t.blurb, cx)),
                )
                .into_any_element()
        })
        .collect();
    let theme = cx.theme();
    div()
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .child(
            div()
                .id("tours-card")
                .test_support()
                .track_focus(focus)
                .key_context(crate::actions::CHEAT_SHEET)
                .occlude()
                // a press outside closes it, and reaches nothing under it
                .on_mouse_down_out(move |_, _, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.tours_card = false;
                        cx.notify();
                    });
                    cx.stop_propagation();
                })
                .w(rems(30.))
                .max_w_full()
                .max_h_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_4()
                .p_6()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(theme.popover_foreground)
                .shadow_lg()
                .child(chrome::section_title("Tours"))
                .child(chrome::boxed_list(None, rows, cx)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{GAP, card_at};
    use gpui_kit::{Bounds, point, px, size};

    fn b(x: f32, y: f32, w: f32, h: f32) -> Bounds<gpui_kit::Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    /// The card sits on the first side with room, inside the window and clear of the ring; in the middle with none.
    #[test]
    fn card_beside_ring() {
        let window = size(px(1024.), px(700.));
        let card = size(px(360.), px(220.));
        let inside = |p: gpui_kit::Point<gpui_kit::Pixels>| {
            let c = Bounds::new(p, card);
            c.left() >= GAP && c.top() >= GAP && c.right() <= px(1024.) - GAP && c.bottom() <= px(700.) - GAP
        };
        // a sidebar row: to its right, level with it
        let row = b(8., 600., 200., 32.);
        let at = card_at(Some(row), card, window);
        assert_eq!(at.x, px(220.));
        assert!(inside(at) && !Bounds::new(at, card).intersects(&row), "{at:?}");
        // a wide box at the top: below it
        let wide = b(250., 60., 760., 150.);
        let at = card_at(Some(wide), card, window);
        assert_eq!(at.y, px(222.));
        assert!(inside(at) && !Bounds::new(at, card).intersects(&wide));
        // a wide row near the foot: above it
        let low = b(250., 560., 760., 50.);
        let at = card_at(Some(low), card, window);
        assert!(inside(at) && !Bounds::new(at, card).intersects(&low), "{at:?}");
        // no room anywhere: kept in the window
        let huge = b(0., 0., 1024., 700.);
        assert!(inside(card_at(Some(huge), card, window)));
        // no ring: the middle
        assert_eq!(card_at(None, card, window), point(px(332.), px(240.)));
    }
}
