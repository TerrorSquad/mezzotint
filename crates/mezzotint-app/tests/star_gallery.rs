//! A gallery's own star: by its card's star, the menu's Star and Unstar, `S` on the picks and a gallery's More,
//! each one undo step; Starred lists the starred galleries before the starred pictures; `starred:yes` finds them;
//! a hidden one shows there only while revealed; an encrypted library keeps it sealed.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::begin_frame;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::galleries::GalleriesView;
use mezzotint_core::edits::Edit;
use mezzotint_core::library::OpenLibrary;
use std::path::Path;
use std::sync::Arc;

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

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

/// Clicks the star on shown card `at` as a person does: the pointer comes over the card first, which shows an
/// unstarred star.
fn click_star(cx: &mut VisualTestContext, at: usize) {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.hover(("gallery-card", at), cx);
        window.render_frame(cx);
        window.click(("gallery-star", at), cx);
    });
    frames(cx);
}

/// Where element `id` was drawn, its top edge: None when it wasn't.
fn top(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> Option<f32> {
    let id = id.into();
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.try_find(id).map(|e| f32::from(e.bounds().origin.y))
    })
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    vars: &[(&str, &str)],
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut all = vec![("DATA_DIR", data.to_str().unwrap())];
    all.extend_from_slice(vars);
    let (view, cx) = start(cx, env(home, &all));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    view.update(cx, MezzotintApp::welcome_done);
    frames(cx);
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

fn grid(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<GalleriesView> {
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    view.read_with(cx, |a, _| a.galleries.clone()).unwrap()
}

/// The folder name of the gallery titled `title` (with a key it is only an id).
fn folder(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, title: &str) -> String {
    lib(view, cx)
        .every_gallery()
        .unwrap()
        .into_iter()
        .find(|g| g.title == title)
        .unwrap()
        .name
}

/// The titles of the starred galleries, sorted, as the library's marks say.
fn starred(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    let l = lib(view, cx);
    let marks = l.gallery_marks().unwrap();
    let mut t: Vec<String> = l
        .every_gallery()
        .unwrap()
        .into_iter()
        .filter(|g| marks.get(&g.name).is_some_and(|m| m.star))
        .map(|g| g.title)
        .collect();
    t.sort();
    t
}

/// Shown gallery `title`'s place in the Galleries grid.
fn shown_at(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, title: &str) -> usize {
    let g = grid(view, cx);
    g.read_with(cx, |g, _| {
        (0..g.shown.len()).find(|&i| g.list[g.shown[i]].title == title).unwrap()
    })
}

/// Picks the gallery titled `title` alone, the grid holding the keyboard.
fn pick(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, title: &str) {
    let at = shown_at(view, cx, title);
    let g = grid(view, cx);
    g.update_in(cx, |g, window, cx| {
        g.set_selecting(false, cx);
        g.start_selecting(window, cx);
        g.pick(at, cx);
    });
    frames(cx);
}

fn run(id: &str, cx: &mut VisualTestContext) -> bool {
    let ran = cx.update(|window, cx| mezzotint_app::actions::run(id, window, cx));
    frames(cx);
    ran
}

fn undo(cx: &mut VisualTestContext) {
    assert!(run("edit.undo", cx), "Undo runs");
}

#[gpui_kit::test]
fn star_by_card_menu_key_and_more_each_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let none: Vec<String> = Vec::new();

    // the card's star, then its undo
    let at = shown_at(&view, cx, "alpha");
    click_star(cx, at);
    assert_eq!(starred(&view, cx), ["alpha"], "the card's star");
    let g = grid(&view, cx);
    assert!(
        g.read_with(cx, |g, _| g.marks.get("alpha").is_some_and(|m| m.star)),
        "the card shows it"
    );
    undo(cx);
    assert_eq!(starred(&view, cx), none, "one undo");

    // the menu's Star, then Unstar, each showing only the half that applies
    pick(&view, cx, "beta");
    let rows = grid(&view, cx).read_with(cx, |g, _| g.menu_ids());
    assert!(
        rows.contains(&"selection.star") && !rows.contains(&"selection.unstar"),
        "{rows:?}"
    );
    assert!(run("selection.star", cx));
    assert_eq!(starred(&view, cx), ["beta"], "the menu's Star");
    pick(&view, cx, "beta");
    let rows = grid(&view, cx).read_with(cx, |g, _| g.menu_ids());
    assert!(
        rows.contains(&"selection.unstar") && !rows.contains(&"selection.star"),
        "{rows:?}"
    );
    undo(cx);
    assert_eq!(starred(&view, cx), none, "one undo");

    // S on the picks stars them, and again unstars them
    pick(&view, cx, "gamma");
    cx.simulate_keystrokes("s");
    frames(cx);
    assert_eq!(starred(&view, cx), ["gamma"], "S stars");
    undo(cx);
    assert_eq!(starred(&view, cx), none, "one undo");
    pick(&view, cx, "gamma");
    cx.simulate_keystrokes("s");
    frames(cx);
    cx.simulate_keystrokes("s");
    frames(cx);
    assert_eq!(starred(&view, cx), none, "S again unstars");

    // a gallery's More: Star gallery, then only Unstar gallery
    let alpha = folder(&view, cx, "alpha");
    view.update(cx, |a, cx| a.go(Screen::Gallery(alpha), cx));
    frames(cx);
    assert!(run("gallery.star", cx), "Star gallery in a gallery's More");
    assert_eq!(starred(&view, cx), ["alpha"]);
    assert!(!run("gallery.star", cx), "starred: only Unstar gallery");
    undo(cx);
    assert_eq!(starred(&view, cx), none, "one undo");
}

#[gpui_kit::test]
fn starred_lists_galleries_then_pictures(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let l = lib(&view, cx);
    let file = l.pictures("beta").unwrap()[0].file.clone();
    view.update(cx, |a, cx| {
        a.apply_edit(Edit::GalleryStars(vec![("alpha".into(), true)]), cx);
    });
    frames(cx);
    view.update(cx, |a, cx| {
        a.apply_edit(Edit::Stars(vec![("beta".into(), file, true)]), cx);
    });
    frames(cx);
    view.update(cx, |a, cx| a.go(Screen::Starred, cx));
    frames(cx);
    let card = top(cx, ("starred-gallery", 0usize)).expect("the starred gallery's card");
    assert!(top(cx, ("starred-gallery", 1usize)).is_none(), "one starred gallery");
    let tile = top(cx, ("picture-tile", 0usize)).expect("the starred picture");
    assert!(card < tile, "galleries first: card at {card}, picture at {tile}");
    let n = view.read_with(cx, |a, cx| a.pictures.as_ref().unwrap().read(cx).shown.len());
    assert_eq!(n, 1, "the starred pictures as before");
    // a click opens the gallery
    click(cx, ("starred-gallery", 0usize));
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Gallery("alpha".into())
    );
    // its star unstars it, and Starred lists pictures only
    view.update(cx, |a, cx| a.go(Screen::Starred, cx));
    frames(cx);
    click(cx, ("starred-gallery-star", 0usize));
    assert!(
        top(cx, ("starred-gallery", 0usize)).is_none(),
        "unstarred: gone from the row"
    );
    assert!(!l.gallery_marks().unwrap().get("alpha").is_some_and(|m| m.star));
}

#[gpui_kit::test]
fn starred_yes_searches_galleries(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| {
        a.apply_edit(
            Edit::GalleryStars(vec![("alpha".into(), true), ("gamma".into(), true)]),
            cx,
        );
    });
    frames(cx);
    let g = grid(&view, cx);
    g.update_in(cx, |g, window, cx| g.set_search("starred:yes", window, cx));
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    frames(cx);
    let mut shown: Vec<String> = g.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].title.clone()).collect());
    shown.sort();
    assert_eq!(shown, ["alpha", "gamma"]);
}

#[gpui_kit::test]
fn hidden_starred_shows_only_revealed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| {
        a.apply_edit(Edit::GalleryStars(vec![("alpha".into(), true)]), cx);
    });
    frames(cx);
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![("alpha".into(), true)]), cx));
    frames(cx);
    view.update(cx, |a, cx| a.go(Screen::Starred, cx));
    frames(cx);
    assert!(top(cx, ("starred-gallery", 0usize)).is_none(), "hidden: not on Starred");
    assert!(top(cx, "empty-starred").is_some(), "nothing starred shows");
    assert!(run("library.reveal_hidden", cx));
    view.update(cx, |a, cx| a.go(Screen::Starred, cx));
    frames(cx);
    assert!(top(cx, ("starred-gallery", 0usize)).is_some(), "revealed: on Starred");
    assert!(run("library.hide_again", cx));
    view.update(cx, |a, cx| a.go(Screen::Starred, cx));
    frames(cx);
    assert!(top(cx, ("starred-gallery", 0usize)).is_none(), "hidden again");
}

#[gpui_kit::test]
fn encrypted_star_roundtrip(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    let at = shown_at(&view, cx, "alpha");
    click_star(cx, at);
    assert_eq!(starred(&view, cx), ["alpha"]);
    let raw = std::fs::read(data.join("mezzotint/labels.json")).unwrap();
    assert!(mezzotint_core::sealed::is_sealed(&raw), "sealed with the key");
    let alpha = folder(&view, cx, "alpha");
    assert!(
        !raw.windows(alpha.len()).any(|w| w == alpha.as_bytes()),
        "no name in the clear"
    );
    // a lock and the key again: still starred
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(K1.to_string(), window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "unlocked");
    assert_eq!(starred(&view, cx), ["alpha"], "kept across a lock");
    undo_after_unlock_is_empty(&view, cx);
}

/// The undo list goes with a lock (memory only): the star stays, and a new star undoes as usual.
fn undo_after_unlock_is_empty(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let at = shown_at(view, cx, "beta");
    click_star(cx, at);
    assert_eq!(starred(view, cx), ["alpha", "beta"]);
    undo(cx);
    assert_eq!(starred(view, cx), ["alpha"]);
}
