//! Go to gallery: from a picture listed outside its gallery (Starred, a picture search, Play all and its viewer) to
//! the gallery's own grid, with the keyboard on that picture and its tile in view. Never offered on a gallery's own
//! grid, and never into a gallery out of sight.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{Entity, Modifiers, Role, TestAppContext, VisualTestContext};
use mezzotint_app::actions;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::pictures::{PicturesView, PlaySource};
use mezzotint_core::edits::Edit;
use std::path::Path;

const LABEL: &str = "Go to gallery";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

/// alpha with 60 pictures (the last starred, far down its grid) and beta with 3 (its first starred).
fn library(dir: &Path) -> (std::path::PathBuf, String, String) {
    let data = common::library(dir, None, &[("alpha", 60), ("beta", 3)]);
    let first = |g: &str, last: bool| {
        let meta: serde_json::Value =
            serde_json::from_slice(&std::fs::read(data.join("images").join(g).join("gallery.json")).unwrap()).unwrap();
        let files = meta["files"].as_array().unwrap();
        let f = if last { files.last() } else { files.first() };
        f.unwrap()["file"].as_str().unwrap().to_string()
    };
    let (a, b) = (first("alpha", true), first("beta", false));
    std::fs::write(data.join("images/alpha/starred.json"), format!("[\"{a}\"]")).unwrap();
    std::fs::write(data.join("images/beta/starred.json"), format!("[\"{b}\"]")).unwrap();
    (data, a, b)
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    (view, cx)
}

fn grid(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<PicturesView> {
    view.read_with(cx, |a, _| a.pictures.clone()).expect("a picture grid")
}

/// The tile showing `file` in the grid on screen.
fn tile_of(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, file: &str) -> usize {
    grid(view, cx).read_with(cx, |g, _| {
        g.shown
            .iter()
            .position(|&i| g.items[i].1.file == file)
            .expect("the picture is listed")
    })
}

fn menu_rows(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .find_all_by_role(Role::MenuItem)
            .iter()
            .filter_map(|e| e.label().map(str::to_string))
            .collect()
    })
}

fn right_click_tile(cx: &mut VisualTestContext, at: usize) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(("picture-tile", at), cx);
    });
    frames(cx);
}

fn click_menu_row(cx: &mut VisualTestContext, label: &str) {
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        window
            .find_all_by_role(Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some(label))
            .unwrap()
            .bounds()
            .center()
    });
    cx.simulate_click(at, Modifiers::none());
    frames(cx);
}

/// On `gallery`'s own grid with the keyboard on `file`, its tile wholly inside the list.
fn landed(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, gallery: &str, file: &str) {
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Gallery(gallery.into())
    );
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()), "the viewer closed");
    let g = grid(view, cx);
    assert_eq!(
        g.read_with(cx, |g, _| g.cursor.clone()),
        Some((gallery.to_string(), file.to_string())),
        "the keyboard is on the picture"
    );
    frames(cx);
    let at = tile_of(view, cx, file);
    let list = g.read_with(cx, |g, _| g.list_bounds());
    let tile = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(("picture-tile", at)).bounds()
    });
    assert!(
        tile.top() >= list.top() && tile.bottom() <= list.bottom(),
        "the tile is in view: {tile:?} in {list:?}"
    );
}

#[gpui_kit::test]
fn from_starred(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (data, a, _) = library(d.path());
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Starred, cx));
    frames(cx);
    let at = tile_of(&view, cx, &a);
    right_click_tile(cx, at);
    assert!(menu_rows(cx).iter().any(|r| r == LABEL), "offered on Starred");
    click_menu_row(cx, LABEL);
    landed(&view, cx, "alpha", &a);
}

#[gpui_kit::test]
fn from_a_picture_search(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (data, a, _) = library(d.path());
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Search("starred".into()), cx));
    frames(cx);
    let at = tile_of(&view, cx, &a);
    right_click_tile(cx, at);
    assert!(cx.update(|window, cx| actions::run("pictures.go_gallery", window, cx)));
    frames(cx);
    landed(&view, cx, "alpha", &a);
}

#[gpui_kit::test]
fn from_the_viewer_over_play_all(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (data, _, b) = library(d.path());
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Play(PlaySource::All), cx));
    frames(cx);
    let at = tile_of(&view, cx, &b);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("picture-tile", at), cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()), "the viewer is open");
    assert!(cx.update(|window, cx| actions::run("viewer.go_gallery", window, cx)));
    frames(cx);
    landed(&view, cx, "beta", &b);
}

#[gpui_kit::test]
fn not_offered_in_its_own_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (data, _, b) = library(d.path());
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Gallery("beta".into()), cx));
    frames(cx);
    let at = tile_of(&view, cx, &b);
    right_click_tile(cx, at);
    let rows = menu_rows(cx);
    assert!(!rows.is_empty(), "the menu is open");
    assert!(
        !rows.iter().any(|r| r == LABEL),
        "not drawn on a gallery's own grid: {rows:?}"
    );
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(!cx.update(|window, cx| actions::run("pictures.go_gallery", window, cx)));
    // nor in that gallery's viewer
    cx.simulate_keystrokes("escape");
    frames(cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(("picture-tile", at), cx);
    });
    frames(cx);
    let viewer = view.read_with(cx, |a, _| a.viewer.clone()).expect("the viewer is open");
    assert!(!viewer.read_with(cx, |v, _| v.menu_enabled("viewer.go_gallery")));
    assert!(!cx.update(|window, cx| actions::run("viewer.go_gallery", window, cx)));
}

#[gpui_kit::test]
fn never_into_a_hidden_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (data, _, b) = library(d.path());
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| {
        app.apply_edit(Edit::Hide(vec![("beta".into(), true)]), cx);
    });
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Starred, cx));
    frames(cx);
    let listed = grid(&view, cx).read_with(cx, |g, _| g.items.iter().any(|(g, _)| g == "beta"));
    assert!(
        !listed,
        "a hidden gallery's picture isn't listed, so nothing can go to it"
    );
    // a stale ask (a picture picked before the hide) lands on the usual "isn't available"
    view.update(cx, |app, cx| app.go_to_picture(("beta".into(), b.clone()), cx));
    frames(cx);
    let problem = grid(&view, cx).read_with(cx, |p, _| p.problem.clone());
    assert_eq!(problem.as_deref(), Some(mezzotint_app::out_of_sight::NOT_AVAILABLE));
}
