//! Collections on screen: the sidebar section, making one, adding galleries from the bar, opening it, taking one out,
//! renaming and deleting it, each undone with one press; and nothing of them before the library opens.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::begin_frame;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, Focusable as _, Modifiers, OperatingSystem, TestAppContext, VisualTestContext};
use mezzotint_app::actions::{AddToCollection, DeleteCollection, RenameCollection};
use mezzotint_app::app::Screen;
use mezzotint_app::galleries::GalleriesView;
use std::path::Path;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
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

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn pick(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    let m = match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => Modifiers::command(),
        _ => Modifiers::control(),
    };
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).bounds().center()
    });
    cx.simulate_click(at, m);
    frames(cx);
}

/// (name, galleries) of each collection in the file.
fn file(data: &Path) -> Vec<(String, Vec<String>)> {
    let raw = std::fs::read_to_string(data.join("collections.json")).unwrap_or_else(|_| "[]".into());
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    v.as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let galleries = c["galleries"].as_array().unwrap();
            (
                c["name"].as_str().unwrap().to_string(),
                galleries.iter().map(|g| g.as_str().unwrap().to_string()).collect(),
            )
        })
        .collect()
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_string()).collect()
}

fn card(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext, name: &str) -> (&'static str, usize) {
    let at = grid.read_with(cx, |g, _| g.shown.iter().position(|&i| g.list[i].name == name).unwrap());
    ("gallery-card", at)
}

fn shown(grid: &Entity<GalleriesView>, cx: &mut VisualTestContext) -> Vec<String> {
    let mut v: Vec<String> = grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect());
    v.sort();
    v
}

/// Undo then redo, checking the file at each.
fn undoes(cx: &mut VisualTestContext, data: &Path, before: &[(String, Vec<String>)]) {
    let after = file(data);
    let (u, r) = (secondary("z", cx), secondary("shift-z", cx));
    keys(cx, &u);
    assert_eq!(file(data), before, "undone");
    keys(cx, &r);
    assert_eq!(file(data), after, "redone");
}

#[gpui_kit::test]
fn collection_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    assert!(cx.debug_bounds("collections").is_some() || cx.update(|w, _| w.try_find("collections").is_some()));

    // make "Trips" with the + beside Collections
    click(cx, "collection-new");
    assert!(view.read_with(cx, |a, _| a.collection_naming.is_some()), "a name field");
    cx.simulate_input("Trips");
    keys(cx, "enter");
    assert_eq!(file(&data), [("Trips".to_string(), Vec::new())]);
    undoes(cx, &data, &[]);

    // add two galleries from the bar
    let before = file(&data);
    for name in ["alpha", "beta"] {
        let c = card(&grid, cx, name);
        pick(cx, c);
    }
    assert!(common::bulk_more(cx, "Add to collection…"));
    assert!(
        view.read_with(cx, |a, _| a.collection_picker.is_some()),
        "the picker opened"
    );
    click(cx, "collection-pick-0");
    assert_eq!(file(&data), [("Trips".to_string(), names(&["alpha", "beta"]))]);
    assert_eq!(
        view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
            .as_deref(),
        Some("Added 2 galleries to Trips")
    );
    undoes(cx, &data, &before);

    // open it from the sidebar: two cards, whatever was typed in Galleries' search before (review 2026-12-02)
    grid.update_in(cx, |g, window, cx| g.set_search("gamma", window, cx));
    frames(cx);
    assert_eq!(shown(&grid, cx), ["gamma"], "the search narrows Galleries");
    click(cx, "collection-0");
    let id = view.read_with(cx, |a, _| a.collections.as_ref().unwrap()[0].id.clone());
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Collection(id.clone())
    );
    assert_eq!(shown(&grid, cx), ["alpha", "beta"]);
    assert_eq!(grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string()), "");

    // take one out
    let before = file(&data);
    let c = card(&grid, cx, "alpha");
    pick(cx, c);
    assert!(common::bulk_more(cx, "Remove from collection"));
    assert_eq!(file(&data), [("Trips".to_string(), names(&["beta"]))]);
    assert_eq!(shown(&grid, cx), ["beta"]);
    undoes(cx, &data, &before);

    // rename
    let before = file(&data);
    cx.update(|window, cx| window.dispatch_action(Box::new(RenameCollection { id: id.clone() }), cx));
    frames(cx);
    let all = secondary("a", cx);
    keys(cx, &all);
    cx.simulate_input("Walks");
    keys(cx, "enter");
    assert_eq!(file(&data)[0].0, "Walks");
    undoes(cx, &data, &before);

    // delete: back on Galleries, its galleries stay
    let before = file(&data);
    cx.update(|window, cx| window.dispatch_action(Box::new(DeleteCollection { id: id.clone() }), cx));
    frames(cx);
    assert_eq!(file(&data), Vec::new());
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Galleries);
    assert_eq!(shown(&grid, cx), ["alpha", "beta", "gamma"]);
    undoes(cx, &data, &before);
}

#[gpui_kit::test]
fn collections_need_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    // not sealed with the key: a read of it before unlock would fail loudly
    std::fs::write(
        data.join("collections.json"),
        r#"[{"id":"aaaaaaaa","name":"Trips","galleries":[]}]"#,
    )
    .unwrap();
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
    assert!(view.read_with(cx, |a, _| a.collections.is_none()), "nothing read");
    assert!(cx.update(|w, _| w.try_find("collections").is_none()), "no section");
    assert!(cx.update(|w, _| w.try_find("collection-new").is_none()));
    assert!(view.read_with(cx, |a, _| a.toast.is_none()), "no read failed either");
}

/// Add to collection… with the keyboard only: the picker takes the keyboard, Down and Enter add to a collection, Esc
/// closes it without touching the picks, and a key meant for the grid does nothing while it is up.
#[gpui_kit::test]
fn collection_picker_keyboard(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    click(cx, "collection-new");
    cx.simulate_input("Trips");
    keys(cx, "enter");
    click(cx, "collection-new");
    cx.simulate_input("Walks");
    keys(cx, "enter");
    let c = card(&grid, cx, "alpha");
    pick(cx, c);

    // Esc closes it; the pick stays, and the keyboard is back on the grid
    cx.update(|window, cx| window.dispatch_action(Box::new(AddToCollection), cx));
    frames(cx);
    let input = view.read_with(cx, |a, cx| {
        a.collection_picker.as_ref().unwrap().0.read(cx).input.clone()
    });
    assert!(
        cx.update(|window, cx| input.read(cx).focus_handle(cx).is_focused(window)),
        "the picker has the keyboard"
    );
    keys(cx, "delete");
    assert!(
        data.join("images/alpha").is_dir(),
        "Delete is the field's, not the grid's"
    );
    keys(cx, "escape");
    assert!(
        view.read_with(cx, |a, _| a.collection_picker.is_none()),
        "Esc closes it"
    );
    assert_eq!(grid.read_with(cx, |g, _| g.selected.len()), 1, "the pick stays");

    // Down, Down, Enter: the second collection
    cx.update(|window, cx| window.dispatch_action(Box::new(AddToCollection), cx));
    frames(cx);
    keys(cx, "down");
    keys(cx, "down");
    keys(cx, "enter");
    assert!(view.read_with(cx, |a, _| a.collection_picker.is_none()));
    assert_eq!(
        file(&data),
        [
            ("Trips".to_string(), Vec::new()),
            ("Walks".to_string(), names(&["alpha"]))
        ]
    );
}

/// A star doesn't read collections.json again; a change of the collections does.
#[gpui_kit::test]
fn collections_read_only_when_they_can_change(cx: &mut TestAppContext) {
    use mezzotint_core::edits::Edit;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    let file = std::fs::read_dir(data.join("images/alpha"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .find(|n| std::path::Path::new(n).extension().is_some_and(|e| e == "png"))
        .unwrap();
    let reads = view.read_with(cx, |a, _| a.collections_read);
    view.update(cx, |a, cx| {
        a.apply_edit(Edit::Stars(vec![("alpha".into(), file, true)]), cx);
    });
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.collections_read), reads, "a star: no read");
    click(cx, "collection-new");
    cx.simulate_input("Trips");
    keys(cx, "enter");
    assert!(view.read_with(cx, |a, _| a.collections_read) > reads);
}

/// New collection with the Collections section folded (from the palette or the menu bar) opens the section, so the
/// name field is drawn and Esc ends it; it used to open an unseen field Esc couldn't reach (found by the crawler).
#[gpui_kit::test]
fn new_collection_opens_a_folded_section(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    view.update(cx, |a, _| a.prefs.welcomed = true);
    frames(cx);
    view.update(cx, |a, cx| a.toggle_section("collections", cx));
    frames(cx);
    cx.update(|window, cx| assert!(mezzotint_app::actions::run("collections.new", window, cx)));
    frames(cx);
    assert!(
        !view.read_with(cx, |a, _| a.prefs.sidebar.is_collapsed("collections")),
        "the section opened"
    );
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.collection_naming.is_none()), "Esc ended it");
}

/// New collection over the viewer brings the sidebar back beside it, so the name field is drawn and Esc ends the
/// naming; it used to open an unseen field, and Esc closed the viewer under it (found by the crawler).
#[gpui_kit::test]
fn new_collection_over_the_viewer(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    view.update(cx, |a, _| a.prefs.welcomed = true);
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    click(cx, ("picture-tile", 0usize));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()), "the viewer is open");
    cx.update(|window, cx| assert!(mezzotint_app::actions::run("collections.new", window, cx)));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.sidebar_shown()), "the sidebar came back");
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.collection_naming.is_none()), "Esc ended it");
    assert!(
        view.read_with(cx, |a, _| a.viewer.is_some()),
        "and left the viewer open"
    );
}
