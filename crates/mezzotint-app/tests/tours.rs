//! M31 T9: guided tours (ADR 0028, decision 2). Every step's control is drawn where its step says, the card stays
//! in the window beside the ring, the scrim takes every click, the keys move through it, and every way of ending a
//! tour (Done, Skip tour, Esc, the cover, a lock, the panic key) leaves the window where it began.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::begin_frame;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext, point, px, size};
use mezzotint_app::actions::StartTour;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::help::Place;
use mezzotint_app::showme::{Anchors, Placed};
use mezzotint_app::thumbs::QaKnobs;
use mezzotint_app::tours::{MAX_STEPS, TOURS};
use std::path::Path;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            // the app isn't inside gpui-kit's Root, which would forget the last frame's text
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// A library with two galleries, open (keyed under K1 from `MEZZOTINT_KEY`, or plain), its engine started, with
/// Linux's ☰ menu drawn whatever the system (`QaKnobs::menu_button`), so the ☰ step is checked too.
fn open<'a>(cx: &'a mut TestAppContext, d: &Path, keyed: bool) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = library(d, keyed.then_some(K1), &[("alpha", 2), ("beta", 1)]);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if keyed {
        vars.push(("MEZZOTINT_KEY", K1));
    }
    let (view, cx) = start(cx, env(d, &vars));
    cx.update(|_, cx| {
        let mut knobs = cx.try_global::<QaKnobs>().cloned().unwrap_or_default();
        knobs.menu_button = Some(true);
        cx.set_global(knobs);
    });
    frames(cx);
    assert!(
        view.read_with(cx, |app, _| app.downloads_view.is_some()),
        "the engine started"
    );
    (view, cx)
}

fn start_tour(cx: &mut VisualTestContext, id: &str) {
    let action = StartTour { id: id.into() };
    cx.update(|window, cx| window.dispatch_action(Box::new(action), cx));
    frames(cx);
}

/// The tour on screen: its id and step, if one is.
fn touring(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<(&'static str, usize)> {
    view.read_with(cx, |app, _| app.tour.as_ref().map(|t| (t.tour.id, t.at)))
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |app, _| app.screen.clone())
}

fn placed(cx: &mut VisualTestContext, id: &str) -> Option<Placed> {
    cx.update(|_, cx| cx.try_global::<Anchors>().and_then(|a| a.placed.get(id).copied()))
}

fn ring(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.update(|_, cx| cx.try_global::<Anchors>().and_then(|a| a.ring))
}

fn window_box(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.update(|window, _| Bounds::new(point(px(0.), px(0.)), window.viewport_size()))
}

fn card(cx: &mut VisualTestContext) -> Option<Bounds<Pixels>> {
    cx.update(|window, _| window.try_find("tour-card").map(|e| e.bounds()))
}

trait FocusedIn {
    fn is_focused_in(&self, cx: &mut VisualTestContext) -> bool;
}

impl FocusedIn for gpui_kit::FocusHandle {
    fn is_focused_in(&self, cx: &mut VisualTestContext) -> bool {
        let handle = self.clone();
        cx.update(move |window, _| handle.is_focused(window))
    }
}

fn next(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.update(cx, MezzotintApp::tour_next);
    frames(cx);
}

/// Every tour through to its end on this library: each step on its place, its control drawn in the window and
/// ringed, nothing said missing.
fn targets(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> usize {
    let mut seen = 0;
    for t in TOURS {
        view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
        frames(cx);
        start_tour(cx, t.id);
        let steps = view.read_with(cx, |app, _| app.tour.as_ref().unwrap().steps.clone());
        assert_eq!(steps.len(), t.steps.len(), "{}: the ☰ step is drawn here", t.id);
        for (i, s) in steps.iter().enumerate() {
            let what = format!("{} step {} ({})", t.id, i + 1, s.anchor);
            assert_eq!(touring(view, cx), Some((t.id, i)), "{what}");
            let on = screen(view, cx);
            if s.place == Place::Gallery {
                assert!(matches!(on, Screen::Gallery(_)), "{what}: {on:?}");
            } else {
                assert_eq!(on, s.place.screen(), "{what}");
            }
            let p = placed(cx, s.anchor).unwrap_or_else(|| panic!("{what}: not drawn"));
            let window = window_box(cx);
            assert!(
                p.visible.size.width > px(0.)
                    && window.contains(&p.visible.origin)
                    && window.contains(&p.visible.bottom_right()),
                "{what}: at {p:?}"
            );
            assert!(ring(cx).is_some(), "{what}: ringed");
            assert!(
                view.read_with(cx, |app, _| !app.tour.as_ref().unwrap().missing),
                "{what}"
            );
            seen += 1;
            next(view, cx);
        }
        assert_eq!(touring(view, cx), None, "{}: Done ends it", t.id);
        assert_eq!(screen(view, cx), Screen::Galleries, "{}: back where it began", t.id);
    }
    seen
}

#[gpui_kit::test]
fn tour_targets_drawn(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    let all: usize = TOURS.iter().map(|t| t.steps.len()).sum();
    assert_eq!(targets(&view, cx), all);
}

#[gpui_kit::test]
fn tour_targets_drawn_keyed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), true);
    let all: usize = TOURS.iter().map(|t| t.steps.len()).sum();
    assert_eq!(targets(&view, cx), all);
}

/// Right and Enter go on, Left goes back (not before the first step), Esc ends it.
#[gpui_kit::test]
fn tour_keys(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    start_tour(cx, "privacy");
    let press = |cx: &mut VisualTestContext, key: &str| {
        cx.simulate_keystrokes(key);
        frames(cx);
    };
    assert_eq!(touring(&view, cx), Some(("privacy", 0)));
    press(cx, "left");
    assert_eq!(touring(&view, cx), Some(("privacy", 0)), "nothing before the first");
    press(cx, "right");
    assert_eq!(touring(&view, cx), Some(("privacy", 1)));
    press(cx, "enter");
    assert_eq!(touring(&view, cx), Some(("privacy", 2)));
    assert_eq!(screen(&view, cx), Screen::Settings, "Blur thumbnails is on Settings");
    press(cx, "left");
    assert_eq!(touring(&view, cx), Some(("privacy", 1)));
    // keys bound everywhere wait while the card holds the keyboard
    press(cx, if cfg!(target_os = "macos") { "cmd-3" } else { "ctrl-3" });
    assert_eq!(touring(&view, cx), Some(("privacy", 1)));
    assert_eq!(screen(&view, cx), Screen::Galleries);
    press(cx, "escape");
    assert_eq!(touring(&view, cx), None);
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

/// Done, Skip tour and Esc each come back to the screen the tour began on, Help's Back with it.
#[gpui_kit::test]
fn tour_returns_to_start(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    // from Help's Tours, by its row, to the end
    view.update(cx, |app, cx| app.go(Screen::Trash, cx));
    view.update(cx, |app, cx| app.go(Screen::Help(Some("tours".into())), cx));
    frames(cx);
    cx.update(|window, cx| window.click("help-tour-download", cx));
    frames(cx);
    assert_eq!(touring(&view, cx), Some(("download", 0)));
    assert_eq!(screen(&view, cx), Screen::Downloads);
    while touring(&view, cx).is_some() {
        cx.update(|window, cx| window.click("tour-next", cx));
        frames(cx);
    }
    assert_eq!(screen(&view, cx), Screen::Help(Some("tours".into())));
    // Help's Back still leads where it did before the tour
    cx.update(|window, cx| window.click("help-back", cx));
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Trash);
    // Skip tour, from a later step on another screen
    start_tour(cx, "privacy");
    next(&view, cx);
    next(&view, cx);
    assert_eq!(screen(&view, cx), Screen::Settings);
    cx.update(|window, cx| window.click("tour-skip", cx));
    frames(cx);
    assert_eq!((touring(&view, cx), screen(&view, cx)), (None, Screen::Trash));
    // Esc, from a gallery's screen
    start_tour(cx, "organise");
    next(&view, cx);
    assert!(matches!(screen(&view, cx), Screen::Gallery(_)));
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert_eq!((touring(&view, cx), screen(&view, cx)), (None, Screen::Trash));
    assert!(view.read_with(cx, |app, _| app.ring.is_none() && !app.privacy_open));
}

/// The cover ends a tour in its own update, back where it began: nothing of it shows under the cover or after.
#[gpui_kit::test]
fn tour_ends_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    view.update(cx, |app, cx| app.go(Screen::Trash, cx));
    frames(cx);
    start_tour(cx, "privacy");
    next(&view, cx);
    next(&view, cx);
    view.update(cx, |app, cx| {
        app.toggle_hidden(cx);
        assert!(app.tour.is_none(), "gone in the cover's own update");
        assert_eq!(app.screen, Screen::Trash);
    });
    frames(cx);
    assert!(card(cx).is_none());
    // and not under the cover: a tour asked for there doesn't start
    start_tour(cx, "first-look");
    assert_eq!(touring(&view, cx), None);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(touring(&view, cx), None);
    assert!(card(cx).is_none());
}

/// A lock ends a tour: the library and its screens go, and Locked shows.
#[gpui_kit::test]
fn tour_ends_on_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), true);
    start_tour(cx, "download");
    assert!(touring(&view, cx).is_some());
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert_eq!(touring(&view, cx), None);
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { after_lock: true, .. }));
    assert!(card(cx).is_none());
}

/// The panic key ends a tour with its cover, back where it began.
#[gpui_kit::test]
fn tour_ends_on_panic(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    start_tour(cx, "download");
    assert_eq!(screen(&view, cx), Screen::Downloads);
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::panic::Panic), cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.hidden));
    assert_eq!((touring(&view, cx), screen(&view, cx)), (None, Screen::Galleries));
}

/// No tour before a library is open (Choose folder, Key needed) or after a lock.
#[gpui_kit::test]
fn tour_not_on_closed_screens(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // Choose folder
    let (view, cx) = start(cx, env(d.path(), &[]));
    frames(cx);
    assert!(matches!(screen(&view, cx), Screen::ChooseFolder { .. }));
    start_tour(cx, "first-look");
    view.update_in(cx, |app, window, cx| app.start_tour("first-look", window, cx));
    frames(cx);
    assert_eq!(touring(&view, cx), None);
    assert!(card(cx).is_none());
    // Key needed: a keyed library with no key
    let k = tempfile::tempdir().unwrap();
    let data = library(k.path(), Some(K1), &[("alpha", 1)]);
    view.update(cx, |app, cx| app.open(data, cx));
    frames(cx);
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    start_tour(cx, "privacy");
    view.update_in(cx, |app, window, cx| app.start_tour("privacy", window, cx));
    frames(cx);
    assert_eq!(touring(&view, cx), None);
}

/// Every step of every tour, at 1024 x 700 with Larger text: the card is wholly in the window and clear of the ring.
#[gpui_kit::test]
fn tour_card_on_screen(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, TextSize};
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    cx.simulate_resize(size(px(1024.), px(700.)));
    cx.update(|window, cx| {
        let look = Look {
            text_size: TextSize::Larger,
            ..Look::default()
        };
        look::apply(look, window.appearance(), cx);
    });
    frames(cx);
    for t in TOURS {
        start_tour(cx, t.id);
        while let Some((_, at)) = touring(&view, cx) {
            let what = format!("{} step {}", t.id, at + 1);
            let c = card(cx).unwrap_or_else(|| panic!("{what}: no card"));
            let window = window_box(cx);
            assert!(
                window.contains(&c.origin) && window.contains(&c.bottom_right()),
                "{what}: the card at {c:?} leaves {window:?}"
            );
            let r = ring(cx).unwrap_or_else(|| panic!("{what}: no ring"));
            assert!(!c.intersects(&r), "{what}: the card {c:?} covers the ring {r:?}");
            next(&view, cx);
        }
    }
}

/// The scrim takes every click: the sidebar and the grid under it do nothing while a tour shows.
#[gpui_kit::test]
fn tour_blocks_clicks(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    let centre =
        |cx: &mut VisualTestContext, id: &'static str| cx.update(|window, _| window.find(id).bounds().center());
    let trash = centre(cx, "nav-trash");
    let gallery = cx.update(|window, _| window.find(("gallery-card", 0usize)).bounds().center());
    start_tour(cx, "first-look");
    assert_eq!(touring(&view, cx), Some(("first-look", 0)));
    for at in [trash, gallery] {
        cx.simulate_click(at, Modifiers::none());
        frames(cx);
        assert_eq!(touring(&view, cx), Some(("first-look", 0)), "{at:?}");
        assert_eq!(screen(&view, cx), Screen::Galleries, "{at:?}");
        assert!(view.read_with(cx, |app, _| app.viewer.is_none()));
    }
    // the ringed control too: the scrim covers it, only its box is left clear to see
    let ringed = ring(cx).unwrap().center();
    cx.simulate_click(ringed, Modifiers::none());
    frames(cx);
    assert_eq!(touring(&view, cx), Some(("first-look", 0)));
    assert!(ring(cx).is_some(), "the ring stays through a click");
}

/// The card holds the keyboard while the tour shows, and what had it before has it again after.
#[gpui_kit::test]
fn tour_focus_returns(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    // the keyboard in the galleries search
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::FocusSearch), cx));
    frames(cx);
    let before = cx
        .update(|window, cx| window.focused(cx))
        .expect("something has the keyboard");
    start_tour(cx, "first-look");
    let card_focused = view.update_in(cx, |app, window, cx| {
        app.tour.as_ref().unwrap().focus.contains_focused(window, cx)
    });
    assert!(card_focused && !before.is_focused_in(cx), "the card has the keyboard");
    // on to another screen and back out with Esc
    next(&view, cx);
    assert_eq!(screen(&view, cx), Screen::Downloads);
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert_eq!((touring(&view, cx), screen(&view, cx)), (None, Screen::Galleries));
    assert!(before.is_focused_in(cx), "back in the galleries search");
}

/// Tab and Shift-Tab go round the card's buttons (Skip tour, Back, Next) and never out to what the scrim covers, even
/// in a window without gpui-kit's `Root` (this harness), whose binding would otherwise keep Tab in the card.
#[gpui_kit::test]
fn tour_tab_stays_in_card(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    start_tour(cx, "first-look");
    next(&view, cx);
    for key in ["tab", "shift-tab"] {
        let mut stops = Vec::new();
        for _ in 0..7 {
            cx.simulate_keystrokes(key);
            frames(cx);
            let (inside, at) = view.update_in(cx, |app, window, cx| {
                let card = &app.tour.as_ref().unwrap().focus;
                (card.contains_focused(window, cx), window.focused(cx))
            });
            assert!(inside, "{key} left the card");
            if !stops.contains(&at) {
                stops.push(at);
            }
        }
        assert_eq!(stops.len(), 3, "{key} goes round Skip tour, Back and Next");
    }
    assert!(touring(&view, cx).is_some(), "Tab only moves the keyboard");
}

#[test]
fn tours_seven_steps_at_most() {
    assert_eq!(
        TOURS.iter().map(|t| t.id).collect::<Vec<_>>(),
        ["first-look", "download", "privacy", "organise"]
    );
    for t in TOURS {
        for menu in [false, true] {
            let n = t.steps_for(menu).len();
            assert!((2..=MAX_STEPS).contains(&n), "{}: {n} steps (menu {menu})", t.id);
        }
    }
    let first = mezzotint_app::tours::tour("first-look").unwrap();
    assert_eq!(first.steps_for(true).len(), 7, "the ☰ step where the menu is drawn");
    assert_eq!(first.steps_for(false).len(), 6);
}

/// The welcome's first button is Take the tour: it starts the first look and puts the welcome away for good.
#[gpui_kit::test]
fn welcome_offers_tour(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    assert!(view.read_with(cx, |app, _| app.welcome_shown()));
    let label = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("welcome-tour").label().map(str::to_string)
    });
    assert_eq!(label.as_deref(), Some("Take the tour"));
    cx.update(|window, cx| window.click("welcome-tour", cx));
    frames(cx);
    assert_eq!(touring(&view, cx), Some(("first-look", 0)));
    assert!(view.read_with(cx, |app, _| app.prefs.welcomed && !app.welcome_shown()));
    assert!(card(cx).is_some());
    // Done at the end: back on Galleries, the welcome gone
    while touring(&view, cx).is_some() {
        next(&view, cx);
    }
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert!(cx.update(|window, _| window.try_find("welcome").is_none()));
}

/// Review 2026-12-02 (`tour.png`): the scrim dims enough to see in both shipped themes; a darker overlay is kept.
#[test]
fn scrim_shows_in_both_themes() {
    use mezzotint_app::tour_view::{SCRIM_ALPHA, scrim_colour};
    let theme: serde_json::Value = serde_json::from_str(include_str!("../assets/theme.json")).unwrap();
    let overlays: Vec<&str> = theme["themes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["colors"]["overlay"].as_str().unwrap())
        .collect();
    assert_eq!(overlays.len(), 2, "{overlays:?}");
    for hex in overlays {
        let alpha = f32::from(u8::from_str_radix(&hex[7..9], 16).unwrap()) / 255.0;
        let shown = scrim_colour(gpui_kit::Hsla {
            h: 0.,
            s: 0.,
            l: 0.,
            a: alpha,
        });
        assert!(shown.a >= SCRIM_ALPHA, "{hex}");
    }
    let dark = gpui_kit::Hsla {
        h: 0.,
        s: 0.,
        l: 0.,
        a: 0.6,
    };
    assert_eq!(scrim_colour(dark), dark, "a theme's darker scrim stays");
}
