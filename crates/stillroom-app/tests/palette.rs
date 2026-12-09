//! The palette over the window: what it finds, what Enter runs, and what it never shows (the library before it
//! opens, anything under the cover).
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, OperatingSystem, TestAppContext, VisualTestContext};
use stillroom_app::app::{Screen, StillroomApp};
use stillroom_app::palette::Entry;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn secondary(key: &str, cx: &mut VisualTestContext) -> String {
    match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => format!("cmd-{key}"),
        _ => format!("ctrl-{key}"),
    }
}

fn keys(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes(key);
    frames(cx);
}

fn typed(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_input(text);
    frames(cx);
}

fn open_palette(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) {
    let k = secondary("k", cx);
    keys(cx, &k);
    assert!(view.read_with(cx, |a, _| a.palette.is_some()), "the palette opened");
    cx.update(|window, _| assert!(window.try_find("palette").is_some(), "drawn"));
}

/// What the first row is, as its words.
fn first(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.palette.as_ref().and_then(|p| p.first().map(Entry::text)))
}

fn shown(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Vec<String> {
    view.read_with(cx, |a, _| {
        let p = a.palette.as_ref().unwrap();
        p.shown
            .iter()
            .flat_map(|(_, list)| list.iter().map(|&i| p.entries[i].text()))
            .collect()
    })
}

fn screen(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |a, _| a.screen.clone())
}

#[gpui_kit::test]
fn palette_finds_things(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("zanzibar", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);

    open_palette(&view, cx);
    typed(cx, "trash");
    assert_eq!(first(&view, cx).as_deref(), Some("Trash"), "Go to Trash first");
    keys(cx, "enter");
    assert_eq!(screen(&view, cx), Screen::Trash);
    assert!(view.read_with(cx, |a, _| a.palette.is_none()), "closed after running");

    open_palette(&view, cx);
    typed(cx, "quick");
    let topic = stillroom_app::help::topic("quick-hide").unwrap().title;
    assert!(shown(&view, cx).iter().any(|t| t == topic), "{:?}", shown(&view, cx));
    // Esc closes it and changes nothing
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.palette.is_none()));
    assert_eq!(screen(&view, cx), Screen::Trash);

    open_palette(&view, cx);
    typed(cx, "zanz");
    assert_eq!(first(&view, cx).as_deref(), Some("zanzibar"));
    keys(cx, "enter");
    assert_eq!(screen(&view, cx), Screen::Gallery("zanzibar".into()));

    // secondary-k closes it too, from its own search field
    open_palette(&view, cx);
    let k = secondary("k", cx);
    keys(cx, &k);
    assert!(view.read_with(cx, |a, _| a.palette.is_none()));
}

#[gpui_kit::test]
fn palette_before_unlock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(screen(&view, cx), Screen::KeyNeeded { .. }));
    open_palette(&view, cx);
    let (topics, galleries, library_actions) = view.read_with(cx, |a, _| {
        let entries = &a.palette.as_ref().unwrap().entries;
        (
            entries.iter().filter(|e| matches!(e, Entry::Topic(_))).count(),
            entries.iter().filter(|e| matches!(e, Entry::Gallery { .. })).count(),
            entries
                .iter()
                .filter(|e| matches!(e, Entry::Action(d) if d.id == "app.go_trash" || d.id == "app.go_starred"))
                .count(),
        )
    });
    assert!(topics > 5, "help is listed");
    assert_eq!(galleries, 0, "no gallery before the library opens");
    assert_eq!(library_actions, 0, "nor the library's actions");
    typed(cx, "alpha");
    assert!(!shown(&view, cx).iter().any(|t| t == "alpha"));
}

#[gpui_kit::test]
fn palette_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    open_palette(&view, cx);
    typed(cx, "alp");
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    cx.update(|window, _| {
        assert!(window.try_find("palette").is_none(), "only the cover is drawn");
    });
    assert!(view.read_with(cx, |a, _| a.palette.is_none()), "closed under the cover");
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    cx.update(|window, _| assert!(window.try_find("palette").is_none(), "still closed after"));
}

/// The palette opened with nothing holding the keyboard, then the cover: once it lifts the keyboard is back on the
/// screen (its grid), not left on the closed palette's field.
#[gpui_kit::test]
fn cover_over_palette_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    view.update_in(cx, |a, window, cx| {
        window.blur(cx);
        a.toggle_palette(window, cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.palette.as_ref().is_some_and(|p| p.back.is_none())));
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    let grid = view.read_with(cx, |a, cx| a.galleries.as_ref().unwrap().read(cx).focus.clone());
    cx.update(|window, _| assert!(grid.is_focused(window), "the grid has the keyboard again"));
}

/// A press outside the palette's card closes it and goes no further: the gallery card under it doesn't open.
#[gpui_kit::test]
fn palette_click_outside_closes_it(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    open_palette(&view, cx);
    let corner = cx.update(|window, _| {
        let b = window.find("palette").bounds();
        gpui_kit::point(b.origin.x - gpui_kit::px(4.), b.origin.y + gpui_kit::px(4.))
    });
    cx.simulate_click(corner, gpui_kit::Modifiers::none());
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.palette.is_none()), "closed");
    assert_eq!(screen(&view, cx), Screen::Galleries, "nothing under it was clicked");
    // a press inside the card (its search field, at the top) leaves it open
    open_palette(&view, cx);
    let inside = cx.update(|window, _| {
        let b = window.find("palette").bounds();
        gpui_kit::point(b.center().x, b.origin.y + gpui_kit::px(12.))
    });
    cx.simulate_click(inside, gpui_kit::Modifiers::none());
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.palette.is_some()), "still open");
}

/// Cmd/Ctrl+K then Return on an empty palette runs a harmless row, never Quit (the walk's finding), and the
/// search field has an accessible name.
#[gpui_kit::test]
fn empty_palette_return_is_harmless(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    open_palette(&view, cx);
    let top = view.read_with(cx, |a, _| match a.palette.as_ref().and_then(|p| p.first()) {
        Some(Entry::Action(d)) => d.id,
        _ => "",
    });
    assert!(!stillroom_app::palette::RISKY.contains(&top), "the first row is {top}");
    let names = cx.update(|window, cx| {
        gpui_kit::base::test_support::begin_frame(window);
        window.render_frame(cx);
        window
            .elements()
            .into_iter()
            .filter(|e| e.role() == Some(gpui_kit::Role::TextInput))
            .filter(|e| e.path().contains(&gpui_kit::ElementId::from("palette")))
            .map(|e| e.label().map(str::to_string))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        names,
        [Some(stillroom_app::palette_view::FIELD_NAME.to_string())],
        "the search field is named"
    );
}
