//! Go back and Go forward (M46 decision 6): two trails of the screens visited, in memory only, stepped through by
//! `app.go_back` / `app.go_forward` (Alt+Left and Alt+Right, Cmd or Ctrl+[ and ]) and the mouse's side buttons
//! outside the viewer. A gallery comes back at its picture, Galleries with its scroll and picks; the viewer closes
//! first; a text field keeps its keys; a lock, the panic key and a narrowing view forget both trails.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Entity, Modifiers, MouseButton, NavigationDirection, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px,
};
use mezzotint_app::actions;
use mezzotint_app::app::{MezzotintApp, Screen, TRAIL_MAX};
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::pictures::PicturesView;
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    (view, cx)
}

/// alpha with 40 pictures, beta with 3.
fn library(dir: &Path, key: Option<&str>) -> PathBuf {
    common::library(dir, key, &[("alpha", 40), ("beta", 3)])
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |a, _| a.screen.clone())
}

fn go(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, to: Screen) {
    view.update(cx, |a, cx| a.go(to, cx));
    frames(cx);
}

fn run(cx: &mut VisualTestContext, id: &str) -> bool {
    let ran = cx.update(|window, cx| actions::run(id, window, cx));
    frames(cx);
    ran
}

fn back(cx: &mut VisualTestContext) {
    run(cx, "app.go_back");
}

fn forward(cx: &mut VisualTestContext) {
    run(cx, "app.go_forward");
}

fn trails(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> (usize, usize) {
    view.read_with(cx, |a, _| a.trail_lens())
}

fn pictures(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<PicturesView> {
    view.read_with(cx, |a, _| a.pictures.clone()).expect("a picture grid")
}

fn galleries(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<GalleriesView> {
    view.read_with(cx, |a, _| a.galleries.clone())
        .expect("the galleries grid")
}

/// A side button pressed over the window at `at`.
fn side_button(cx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>, dir: NavigationDirection) {
    cx.simulate_mouse_down(at, MouseButton::Navigate(dir), Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Navigate(dir), Modifiers::none());
    frames(cx);
}

#[gpui_kit::test]
fn back_and_forward_walk_the_screens(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    // by the keys, as the owner would
    cx.simulate_keystrokes("secondary-2");
    frames(cx);
    cx.simulate_keystrokes("secondary-3");
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Downloads);
    cx.simulate_keystrokes("alt-left");
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Starred);
    cx.simulate_keystrokes("secondary-[");
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    // nothing further back: it stays
    back(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    cx.simulate_keystrokes("alt-right");
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Starred);
    cx.simulate_keystrokes("secondary-]");
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Downloads);
    forward(cx);
    assert_eq!(screen(&view, cx), Screen::Downloads, "nothing further forward");
    assert_eq!(trails(&view, cx), (2, 0));
}

#[gpui_kit::test]
fn new_move_clears_forward(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    go(&view, cx, Screen::Starred);
    go(&view, cx, Screen::Downloads);
    back(cx);
    back(cx);
    assert_eq!(trails(&view, cx), (0, 2));
    go(&view, cx, Screen::Trash);
    assert_eq!(trails(&view, cx), (1, 0), "a new move forgets what Go forward had");
    forward(cx);
    assert_eq!(screen(&view, cx), Screen::Trash);
    back(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

#[gpui_kit::test]
fn back_keeps_galleries_scroll_and_selection(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..60).map(|i| format!("g{i:02}")).collect();
    let spec: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    let data = common::library(d.path(), None, &spec);
    let (view, cx) = open(cx, &data, d.path(), None);
    let grid = galleries(&view, cx);
    grid.update(cx, |g, cx| {
        g.set_selecting(true, cx);
        g.pick(1, cx);
    });
    let over = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(("gallery-card", 0usize)).bounds().center()
    });
    cx.simulate_event(ScrollEvent {
        position: over,
        delta: ScrollDelta::Pixels(point(px(0.), px(-600.))),
        ..Default::default()
    });
    frames(cx);
    // the first card drawn, and where
    let top = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            (0..60usize)
                .find_map(|i| window.try_find(("gallery-card", i)).map(|e| (i, e.bounds().top())))
                .expect("a card is drawn")
        })
    };
    let before = top(cx);
    assert!(before.0 > 0, "the grid scrolled: {before:?}");
    let picked = grid.read_with(cx, |g, _| g.selected.keys().cloned().collect::<Vec<_>>());
    assert_eq!(picked.len(), 1);
    go(&view, cx, Screen::Downloads);
    back(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    let again = galleries(&view, cx);
    assert_eq!(
        again.entity_id(),
        grid.entity_id(),
        "the same grid, kept across the move"
    );
    assert_eq!(top(cx), before, "the scroll stayed");
    assert_eq!(
        again.read_with(cx, |g, _| (g.selecting, g.selected.keys().cloned().collect::<Vec<_>>())),
        (true, picked),
        "the picks stayed"
    );
}

#[gpui_kit::test]
fn back_to_gallery_keeps_its_tile(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    go(&view, cx, Screen::Gallery("alpha".into()));
    let grid = pictures(&view, cx);
    let file = grid.read_with(cx, |g, _| g.items[g.shown[30]].1.file.clone());
    grid.update(cx, |g, _| g.set_cursor(("alpha".into(), file.clone())));
    frames(cx);
    go(&view, cx, Screen::Downloads);
    back(cx);
    assert_eq!(screen(&view, cx), Screen::Gallery("alpha".into()));
    let grid = pictures(&view, cx);
    assert_eq!(
        grid.read_with(cx, |g, _| g.cursor.clone()),
        Some(("alpha".to_string(), file.clone())),
        "the keyboard is on the picture it was on"
    );
    // and forward and back again keeps it too
    forward(cx);
    assert_eq!(screen(&view, cx), Screen::Downloads);
    back(cx);
    assert_eq!(
        pictures(&view, cx).read_with(cx, |g, _| g.cursor.clone()),
        Some(("alpha".to_string(), file))
    );
}

#[gpui_kit::test]
fn back_in_viewer_closes_it_first(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    go(&view, cx, Screen::Gallery("beta".into()));
    cx.update(|window, cx| window.click(("picture-tile", 1usize), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()), "the viewer opened");
    cx.simulate_keystrokes("alt-left");
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.viewer.is_none()),
        "Go back closed the viewer"
    );
    assert_eq!(
        screen(&view, cx),
        Screen::Gallery("beta".into()),
        "and stayed on the gallery"
    );
    back(cx);
    assert_eq!(
        screen(&view, cx),
        Screen::Galleries,
        "the next Go back leaves the gallery"
    );
}

#[gpui_kit::test]
fn alt_left_in_a_text_field_moves_the_cursor(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    go(&view, cx, Screen::Starred);
    go(&view, cx, Screen::Galleries);
    let search = galleries(&view, cx).read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| {
        search.update(cx, |s, cx| {
            s.set_value("hello world".to_string(), window, cx);
            s.focus(window, cx);
        });
    });
    frames(cx);
    let at = search.read_with(cx, |s, _| s.cursor());
    cx.simulate_keystrokes("alt-left");
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries, "the field kept Alt+Left");
    assert_eq!(trails(&view, cx), (2, 0));
    if cfg!(target_os = "macos") {
        // a word to the left, the Mac's own use of the key
        assert!(search.read_with(cx, |s, _| s.cursor()) < at, "the cursor moved a word");
    }
    cx.simulate_keystrokes("alt-right");
    frames(cx);
    assert_eq!(trails(&view, cx), (2, 0), "and Alt+Right too");
}

/// Cmd/Ctrl+[ and ] in a single-line field stay the field's, as Alt+Left and Alt+Right do: no step (the field's
/// own outdent and indent pass them on, and Go back's binding is taken from fields).
#[gpui_kit::test]
fn secondary_brackets_in_a_text_field_stay_the_fields(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    go(&view, cx, Screen::Starred);
    go(&view, cx, Screen::Downloads);
    back(cx);
    go(&view, cx, Screen::Galleries);
    let before = trails(&view, cx);
    let search = galleries(&view, cx).read_with(cx, |g, _| g.search.clone());
    cx.update(|window, cx| {
        search.update(cx, |s, cx| {
            s.set_value("hello".to_string(), window, cx);
            s.focus(window, cx);
        });
    });
    frames(cx);
    for key in ["secondary-[", "secondary-]"] {
        cx.simulate_keystrokes(key);
        frames(cx);
        assert_eq!(screen(&view, cx), Screen::Galleries, "{key}: the field kept it");
        assert_eq!(trails(&view, cx), before, "{key}");
    }
    assert_eq!(search.read_with(cx, |s, _| s.value().to_string()), "hello");
    // out of the field the keys step again
    let root = view.read_with(cx, |a, _| a.root_focus());
    cx.update(|window, cx| root.focus(window, cx));
    frames(cx);
    cx.simulate_keystrokes("secondary-[");
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Starred);
}

#[gpui_kit::test]
fn side_buttons_outside_viewer_go_back(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    go(&view, cx, Screen::Starred);
    go(&view, cx, Screen::Downloads);
    // over the Downloads box, then over the sidebar (on every screen)
    let at = cx.debug_bounds("downloads-box-text").unwrap().center();
    side_button(cx, at, NavigationDirection::Back);
    assert_eq!(screen(&view, cx), Screen::Starred);
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("sidebar").bounds().center()
    });
    side_button(cx, at, NavigationDirection::Forward);
    assert_eq!(screen(&view, cx), Screen::Downloads);
}

#[gpui_kit::test]
fn steps_wait_while_a_tour_runs(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    go(&view, cx, Screen::Starred);
    go(&view, cx, Screen::Downloads);
    back(cx);
    assert_eq!(trails(&view, cx), (1, 1));
    let start = actions::StartTour {
        id: "first-look".into(),
    };
    cx.update(|window, cx| window.dispatch_action(Box::new(start), cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.tour.is_some()), "the tour runs");
    let (on, trails_then) = (screen(&view, cx), trails(&view, cx));
    // by the key, and straight in (the side buttons' path), both
    back(cx);
    view.update_in(cx, |a, window, cx| {
        a.step_trail(true, window, cx);
        a.step_trail(false, window, cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.tour.is_some()), "the tour still runs");
    assert_eq!(screen(&view, cx), on, "no step under the tour");
    assert_eq!(trails(&view, cx), trails_then);
    // the tour ends where it began, adding nothing
    view.update(cx, |a, cx| a.end_tour(true, cx));
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Starred);
    assert_eq!(trails(&view, cx), (1, 1));
}

#[gpui_kit::test]
fn look_results_leave_the_trails_when_looks_turn_off(cx: &mut TestAppContext) {
    use mezzotint_app::looks_view::{Asked, LookResults};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    let results = std::sync::Arc::new(LookResults {
        asked: Asked::Colour([0, 0, 0]),
        hits: Vec::new(),
        still: 0,
    });
    go(&view, cx, Screen::Looks(results));
    go(&view, cx, Screen::Starred);
    go(&view, cx, Screen::Downloads);
    back(cx);
    assert_eq!(trails(&view, cx), (2, 1));
    view.update(cx, |a, cx| a.set_looks(true, cx));
    frames(cx);
    assert_eq!(trails(&view, cx), (2, 1), "turning looks on keeps them");
    view.update(cx, |a, cx| a.set_looks(false, cx));
    frames(cx);
    assert_eq!(trails(&view, cx), (1, 1), "the look results went, the rest stayed");
    back(cx);
    assert_eq!(
        screen(&view, cx),
        Screen::Galleries,
        "back skips past where the results were"
    );
}

#[gpui_kit::test]
fn viewer_side_buttons_still_step_pictures(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    go(&view, cx, Screen::Gallery("beta".into()));
    cx.update(|window, cx| window.click(("picture-tile", 1usize), cx));
    frames(cx);
    let viewer = view.read_with(cx, |a, _| a.viewer.clone()).expect("the viewer opened");
    let centre = cx.debug_bounds("viewer-stage").unwrap().center();
    side_button(cx, centre, NavigationDirection::Forward);
    assert_eq!(viewer.read_with(cx, |v, _| v.index), 2, "forward is the next picture");
    side_button(cx, centre, NavigationDirection::Back);
    side_button(cx, centre, NavigationDirection::Back);
    assert_eq!(viewer.read_with(cx, |v, _| v.index), 0, "back is the previous picture");
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()), "the viewer stays open");
    assert_eq!(screen(&view, cx), Screen::Gallery("beta".into()));
}

#[gpui_kit::test]
fn trail_dropped_at_lock_panic_and_narrowing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1));
    let (view, cx) = open(cx, &data, d.path(), Some(K1));
    let walk = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        go(view, cx, Screen::Trash);
        go(view, cx, Screen::Starred);
        go(view, cx, Screen::Downloads);
        back(cx);
        let (b, f) = trails(view, cx);
        assert!(b > 0 && f == 1, "{b} back, {f} forward");
    };
    // a narrowing view (Hide again after a reveal)
    walk(&view, cx);
    view.update(cx, |a, cx| a.set_reveal(true, cx));
    frames(cx);
    assert_eq!(trails(&view, cx).1, 1, "a wider view keeps them");
    view.update(cx, |a, cx| a.set_reveal(false, cx));
    frames(cx);
    assert_eq!(trails(&view, cx), (0, 0), "a narrowing forgets them");
    // a lock, then the library opened again with its key
    walk(&view, cx);
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert_eq!(trails(&view, cx), (0, 0), "a lock forgets them");
    view.update_in(cx, |a, window, cx| {
        a.key_input()
            .update(cx, |i, cx| i.set_value(K1.to_string(), window, cx));
        a.unlock(window, cx);
    });
    frames(cx);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened again");
    assert_eq!(trails(&view, cx), (0, 0), "opening adds nothing");
    // the panic key
    walk(&view, cx);
    view.update(cx, MezzotintApp::panic);
    frames(cx);
    assert_eq!(trails(&view, cx), (0, 0), "the panic key forgets them");
}

#[gpui_kit::test]
fn trail_capped_at_50(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    // 60 moves: Starred, Downloads, Starred, …
    for i in 0..60 {
        let to = if i % 2 == 0 { Screen::Starred } else { Screen::Downloads };
        view.update(cx, |a, cx| a.go(to, cx));
    }
    frames(cx);
    assert_eq!(trails(&view, cx), (TRAIL_MAX, 0));
    for _ in 0..TRAIL_MAX + 5 {
        back(cx);
    }
    assert_eq!(trails(&view, cx), (0, TRAIL_MAX), "the oldest went first");
    // the oldest kept is the 11th screen left (Galleries, then Starred and Downloads by turns): Downloads
    assert_eq!(screen(&view, cx), Screen::Downloads);
}

#[gpui_kit::test]
fn excluded_screens_not_recorded(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    go(&view, cx, Screen::Starred);
    assert_eq!(trails(&view, cx), (1, 0));
    // a mix playing and the definition editor aren't steps: neither going there nor leaving
    go(&view, cx, Screen::Play(mezzotint_app::pictures::PlaySource::All));
    go(&view, cx, Screen::Downloads);
    assert_eq!(trails(&view, cx), (1, 0));
    go(&view, cx, Screen::SiteEditor(None));
    go(&view, cx, Screen::Sites);
    assert_eq!(trails(&view, cx), (1, 0));
    for s in [Screen::Problem("x".into()), Screen::Converting] {
        assert!(!mezzotint_app::app::on_trail(&s), "{s:?}");
    }
    back(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

/// A search stepped back to from another screen keeps where its **Back** goes and its list's sidebar row.
#[gpui_kit::test]
fn stepping_back_to_a_search_keeps_its_parent(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), None);
    go(&view, cx, Screen::Starred);
    go(&view, cx, Screen::Search("alpha".into()));
    let parent = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |a, _| (a.parent(), a.here().clone()))
    };
    assert_eq!(parent(&view, cx), (Some(Screen::Starred), Screen::Starred));
    go(&view, cx, Screen::Downloads);
    back(cx);
    assert_eq!(screen(&view, cx), Screen::Search("alpha".into()));
    assert_eq!(
        parent(&view, cx),
        (Some(Screen::Starred), Screen::Starred),
        "Back and the sidebar's row as before"
    );
    // and a gallery keeps its list's row
    go(&view, cx, Screen::Starred);
    go(&view, cx, Screen::Gallery("beta".into()));
    go(&view, cx, Screen::Trash);
    back(cx);
    assert_eq!(screen(&view, cx), Screen::Gallery("beta".into()));
    assert_eq!(view.read_with(cx, |a, _| a.here().clone()), Screen::Starred);
}

/// A library opening on its start screen (Home here) lands there without a step on the trails.
#[gpui_kit::test]
fn opening_on_the_start_screen_is_no_step(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(
        data.join("mezzotint/prefs.json"),
        r#"{ "welcomed": true, "startScreen": { "kind": "home" } }"#,
    )
    .unwrap();
    let (view, cx) = open(cx, &data, d.path(), None);
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Home);
    assert_eq!(trails(&view, cx), (0, 0), "Go back has nowhere to go");
}
