//! Remember where I was and Surprise me (ADR 0020): a gallery's viewer leaves its place (picture and mode), the grid
//! opens there with the keyboard on it, Continue where I was opens the viewer there; places come only from a
//! gallery's own viewer, go with Clear what I've seen and are never written after a lock. Surprise me opens a random
//! gallery, Surprise mix plays ten shuffled, and this session's picks wait until every other gallery was picked.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::actions::{self, GALLERIES_MORE, GALLERY_MENU};
use mezzotint_app::app::{MezzotintApp, SEEN_EVERY, Screen};
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::pictures::{OpenViewer, PicturesView, PlaySource};
use mezzotint_app::reading::Mode;
use mezzotint_app::slideshow::Order;
use mezzotint_app::viewer::Viewer;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::places::Place;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn keys(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes(key);
    frames(cx);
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
    cx.update(|window, _| window.activate_window());
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

fn run(id: &str, cx: &mut VisualTestContext) -> bool {
    let ran = cx.update(|window, cx| actions::run(id, window, cx));
    frames(cx);
    ran
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |a, _| a.screen.clone())
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
}

/// A gallery's grid on screen, once listed.
fn gallery(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, name: &str) -> Entity<PicturesView> {
    view.update(cx, |a, cx| a.go(Screen::Gallery(name.into()), cx));
    frames(cx);
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    assert!(grid.read_with(cx, |g, _| !g.items.is_empty()), "listed");
    grid
}

fn galleries(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<GalleriesView> {
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    view.read_with(cx, |a, _| a.galleries.clone()).unwrap()
}

/// Galleries with `name` the only pick, the grid holding the keyboard.
fn pick_gallery(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, name: &str) -> Entity<GalleriesView> {
    let grid = galleries(view, cx);
    let at = grid
        .read_with(cx, |g, _| g.shown.iter().position(|&i| g.list[i].name == name))
        .unwrap();
    grid.update_in(cx, |g, window, cx| {
        g.start_selecting(window, cx);
        g.pick(at, cx);
    });
    frames(cx);
    grid
}

/// The viewer on screen: its picture's file and its mode.
fn viewing(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<(String, Mode)> {
    let v = view.read_with(cx, |a, _| a.viewer.clone())?;
    Some(v.read_with(cx, |v, _| (v.items[v.index].1.file.clone(), v.mode())))
}

#[gpui_kit::test]
fn continue_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 10), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = gallery(&view, cx, "alpha");
    let files: Vec<String> = grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.items[i].1.file.clone()).collect());
    assert_eq!(
        grid.read_with(cx, |g, _| g.cursor.clone()),
        None,
        "no place yet: the top"
    );
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 7, play: false }));
    frames(cx);
    let v = view.read_with(cx, |a, _| a.viewer.clone()).unwrap();
    v.update(cx, |v, cx| v.set_mode(Mode::Strip, cx));
    frames(cx);
    assert_eq!(viewing(&view, cx), Some((files[7].clone(), Mode::Strip)));
    keys(cx, "escape");
    assert_eq!(
        lib(&view, cx).place("alpha").unwrap(),
        Some(Place {
            file: files[7].clone(),
            mode: Mode::Strip
        }),
        "closing the viewer writes its place"
    );
    // open the gallery again: the grid at picture 7, with the keyboard on it
    galleries(&view, cx);
    let grid = gallery(&view, cx, "alpha");
    assert_eq!(
        grid.read_with(cx, |g, _| g.cursor.clone()),
        Some(("alpha".to_string(), files[7].clone()))
    );
    assert!(cx.update(|window, cx| grid.read(cx).focus.is_focused(window)));
    // Continue where I was: straight into the strip at 7
    let g = pick_gallery(&view, cx, "alpha");
    assert!(g.read_with(cx, |g, _| g.available("gallery.continue")));
    assert!(run("gallery.continue", cx));
    assert_eq!(screen(&view, cx), Screen::Gallery("alpha".into()));
    assert_eq!(viewing(&view, cx), Some((files[7].clone(), Mode::Strip)));
    keys(cx, "escape");
    // Enter on the grid opens the picture the keyboard is on
    galleries(&view, cx);
    gallery(&view, cx, "alpha");
    keys(cx, "enter");
    assert_eq!(viewing(&view, cx).map(|(f, _)| f), Some(files[7].clone()));
    keys(cx, "escape");
    // a gallery with no place: Continue isn't offered
    let g = pick_gallery(&view, cx, "beta");
    assert!(!g.read_with(cx, |g, _| g.available("gallery.continue")));
}

/// A place whose picture is gone opens the grid at the top, with no cursor drawn and nothing for Enter.
#[gpui_kit::test]
fn place_of_a_gone_picture(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.read_with(cx, |a, _| {
        a.places.set(
            "alpha",
            &Place {
                file: "0123456789ab.png".into(),
                mode: Mode::Spread,
            },
        );
    });
    gallery(&view, cx, "alpha");
    keys(cx, "enter");
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()));
    let g = pick_gallery(&view, cx, "alpha");
    assert!(run("gallery.continue", cx));
    // the viewer opens at the first picture, in the place's mode
    let (file, mode) = viewing(&view, cx).unwrap();
    let first = lib(&view, cx).pictures("alpha").unwrap()[0].file.clone();
    assert_eq!((file, mode), (first, Mode::Spread));
    drop(g);
}

#[gpui_kit::test]
fn place_not_from_mixes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    galleries(&view, cx);
    assert!(run("galleries.play_all", cx));
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()));
    keys(cx, "space");
    keys(cx, "right");
    keys(cx, "escape");
    view.update(cx, |a, cx| a.go(Screen::Starred, cx));
    frames(cx);
    cx.executor().advance_clock(SEEN_EVERY);
    frames(cx);
    assert!(lib(&view, cx).places().unwrap().is_empty());
    assert!(view.read_with(cx, |a, _| a.places.get("alpha").is_none()
        && a.places.get("beta").is_none()));
}

#[gpui_kit::test]
fn places_cleared_with_seen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = gallery(&view, cx, "alpha");
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 1, play: false }));
    frames(cx);
    keys(cx, "escape");
    assert_eq!(lib(&view, cx).places().unwrap().len(), 1);
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Privacy, cx);
    });
    frames(cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("clear-seen", cx);
    });
    frames(cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("clear-seen-confirm", cx);
    });
    frames(cx);
    assert!(lib(&view, cx).places().unwrap().is_empty());
    assert!(view.read_with(cx, |a, _| a.places.get("alpha").is_none()));
    galleries(&view, cx);
    let grid = gallery(&view, cx, "alpha");
    assert_eq!(grid.read_with(cx, |g, _| g.cursor.clone()), None);
}

/// A lock writes no place, not even one a write was asked for just before, and keeps none in memory.
#[gpui_kit::test]
fn places_dropped_on_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    let name = lib(&view, cx).galleries().unwrap()[0].name.clone();
    let grid = gallery(&view, cx, &name);
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 1, play: false }));
    frames(cx);
    keys(cx, "right");
    view.update(cx, |app, cx| {
        app.flush_seen(cx);
        app.lock(cx);
    });
    let retiring = view.read_with(cx, |a, _| a.retiring());
    drop(retiring.settle());
    frames(cx);
    cx.executor().advance_clock(SEEN_EVERY);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()), "locked");
    assert!(!data.join("stillroom/places.json").exists(), "no place written");
    assert!(view.read_with(cx, |a, _| a.places.is_empty() && a.places.get(&name).is_none()));
}

/// A place written before survives a lock on disk and is known again after the next open.
#[gpui_kit::test]
fn places_read_at_open(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 3)]);
    {
        let lib = OpenLibrary::open(data.clone(), &|_| None, mezzotint_core::key::Key::parse(K1).ok()).unwrap();
        lib.sync().unwrap();
        let name = lib.galleries().unwrap()[0].name.clone();
        let file = lib.pictures(&name).unwrap()[2].file.clone();
        let w = mezzotint_core::places::PlaceWriter::default();
        w.set(
            &name,
            &Place {
                file,
                mode: Mode::Single,
            },
        );
        w.flush(&lib).unwrap();
    }
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    let name = lib(&view, cx).galleries().unwrap()[0].name.clone();
    let grid = gallery(&view, cx, &name);
    let third = grid.read_with(cx, |g, _| g.items[g.shown[2]].1.file.clone());
    assert_eq!(grid.read_with(cx, |g, _| g.cursor.clone()), Some((name, third)));
}

fn gallery_names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("g{i:02}")).collect()
}

#[gpui_kit::test]
fn surprise_opens_a_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let names = gallery_names(3);
    let spec: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    let data = library(d.path(), None, &spec);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    galleries(&view, cx);
    assert!(run("library.surprise", cx));
    let Screen::Gallery(picked) = screen(&view, cx) else {
        panic!("a gallery's grid: {:?}", screen(&view, cx));
    };
    assert!(names.contains(&picked));
}

#[gpui_kit::test]
fn surprise_with_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    galleries(&view, cx);
    // with no gallery to pick from, neither is offered (the menu bar and the palette grey them out) and nothing opens
    for id in ["library.surprise", "library.surprise_mix"] {
        assert!(!run(id, cx), "{id} not offered");
        assert_eq!(screen(&view, cx), Screen::Galleries);
        assert_eq!(toast(&view, cx), None);
    }
}

#[gpui_kit::test]
fn surprise_respects_recent(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let names = gallery_names(4);
    let spec: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    let data = library(d.path(), None, &spec);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let mut picked = BTreeSet::new();
    for _ in 0..4 {
        galleries(&view, cx);
        assert!(run("library.surprise", cx));
        let Screen::Gallery(name) = screen(&view, cx) else {
            panic!("a gallery");
        };
        assert!(picked.insert(name), "this session's picks wait");
    }
    // every one picked: it picks again
    galleries(&view, cx);
    assert!(run("library.surprise", cx));
    assert!(matches!(screen(&view, cx), Screen::Gallery(_)));
}

#[gpui_kit::test]
fn surprise_mix_plays(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let names = gallery_names(12);
    let spec: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    let data = library(d.path(), None, &spec);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    galleries(&view, cx);
    assert!(run("library.surprise_mix", cx));
    let Screen::Play(PlaySource::Galleries(mix)) = screen(&view, cx) else {
        panic!("a mix plays: {:?}", screen(&view, cx));
    };
    assert_eq!(mix.iter().collect::<BTreeSet<_>>().len(), mezzotint_core::surprise::MIX);
    let v = view.read_with(cx, |a, _| a.viewer.clone()).expect("playing");
    assert!(v.read_with(cx, |v, _| v.playing && v.prefs.order == Order::Shuffle));
    // the owner's own order is left as it was
    assert_eq!(view.read_with(cx, |a, _| a.prefs.viewer.order), Order::Gallery);
}

/// Shuffle off and on again in a mix is the mix's own: the owner's saved order never changes, while a change of
/// speed is still theirs.
#[gpui_kit::test]
fn surprise_mix_keeps_owner_order(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let names = gallery_names(12);
    let spec: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    let data = library(d.path(), None, &spec);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| {
        let p = a.prefs.viewer;
        a.set_slide_prefs(
            mezzotint_app::slideshow::SlidePrefs {
                order: Order::Gallery,
                ..p
            },
            cx,
        );
    });
    galleries(&view, cx);
    assert!(run("library.surprise_mix", cx));
    let v = view.read_with(cx, |a, _| a.viewer.clone()).expect("playing");
    let owner = |cx: &mut VisualTestContext| view.read_with(cx, |a, _| a.prefs.viewer);
    v.update(cx, Viewer::toggle_shuffle);
    frames(cx);
    assert_ne!(
        v.read_with(cx, |v, _| v.prefs.order),
        Order::Shuffle,
        "the mix stops shuffling"
    );
    assert_eq!(owner(cx).order, Order::Gallery, "Shuffle off in a mix isn't saved");
    v.update(cx, Viewer::toggle_shuffle);
    frames(cx);
    assert_eq!(owner(cx).order, Order::Gallery, "nor on again");
    let before = owner(cx).interval;
    v.update(cx, |v, cx| v.change_speed(1, cx));
    frames(cx);
    assert_ne!(owner(cx).interval, before, "the speed is the owner's");
    assert_eq!(owner(cx).order, Order::Gallery);
}

#[gpui_kit::test]
fn every_action_dispatches(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = gallery(&view, cx, "alpha");
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 1, play: false }));
    frames(cx);
    keys(cx, "escape");
    pick_gallery(&view, cx, "alpha");
    assert!(run("gallery.continue", cx), "gallery.continue");
    assert!(view.read_with(cx, |a, _| a.viewer.is_some()));
    for id in ["library.surprise", "library.surprise_mix"] {
        galleries(&view, cx);
        assert!(run(id, cx), "{id}");
        assert_ne!(screen(&view, cx), Screen::Galleries, "{id} did something");
    }
}

#[test]
fn menu_ids_in_registry() {
    assert!(GALLERY_MENU.contains(&"gallery.continue"));
    assert!(GALLERIES_MORE.contains(&"library.surprise") && GALLERIES_MORE.contains(&"library.surprise_mix"));
    for id in [
        "gallery.continue",
        "library.surprise",
        "library.surprise_mix",
        "pictures.open",
    ] {
        let def = actions::find(id).unwrap_or_else(|| panic!("{id} in the registry"));
        if id != "pictures.open" {
            assert!(def.keys.is_empty(), "{id} has no default key");
        }
    }
}

/// Opens a viewer on alpha's picture 1 and closes it, so a place is set and its write is asked for.
fn leave_a_place(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let grid = gallery(view, cx, "alpha");
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 1, play: false }));
    frames(cx);
    keys(cx, "escape");
}

/// Quick-hide pressed while Surprise mix is still choosing: the result lands under the cover and does nothing.
#[gpui_kit::test]
fn surprise_mix_dropped_under_the_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let names = gallery_names(12);
    let spec: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    let data = library(d.path(), None, &spec);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    galleries(&view, cx);
    assert!(cx.update(|window, cx| actions::run("library.surprise_mix", window, cx)));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries, "nothing opened under the cover");
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()));
}

/// The same for Continue where I was: its viewer doesn't open under the cover.
#[gpui_kit::test]
fn continue_dropped_under_the_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 10), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    leave_a_place(&view, cx);
    pick_gallery(&view, cx, "alpha");
    assert!(cx.update(|window, cx| actions::run("gallery.continue", window, cx)));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.viewer.is_none()),
        "no viewer under the cover"
    );
}

/// A slideshow setting changed during a Surprise mix saves that one setting, not the mix's Shuffle.
#[gpui_kit::test]
fn mix_shuffle_never_saved(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let names = gallery_names(12);
    let spec: Vec<(&str, usize)> = names.iter().map(|n| (n.as_str(), 1)).collect();
    let data = library(d.path(), None, &spec);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    galleries(&view, cx);
    assert!(run("library.surprise_mix", cx));
    let v = view.read_with(cx, |a, _| a.viewer.clone()).expect("playing");
    v.update(cx, |v, cx| v.change_speed(-1, cx));
    frames(cx);
    assert_eq!(
        v.read_with(cx, |v, _| v.prefs.order),
        Order::Shuffle,
        "the mix still shuffles"
    );
    let saved = view.read_with(cx, |a, _| a.prefs.viewer);
    assert_eq!(saved.order, Order::Gallery, "the owner's order is left as it was");
    assert_eq!(saved.interval, 2000, "the change itself is saved");
}

/// Clear what I've seen while a write holds the flush guard: the write ends first, then Clear empties the file.
#[gpui_kit::test]
fn clear_waits_for_a_place_write(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let retiring = view.read_with(cx, |a, _| a.retiring());
    let (held, release) = std::sync::mpsc::channel::<()>();
    let (started, wait) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        let _flushing = retiring.flushing();
        started.send(()).unwrap();
        let _ = release.recv_timeout(std::time::Duration::from_millis(300));
    });
    wait.recv().unwrap();
    leave_a_place(&view, cx);
    view.update(cx, |a, cx| a.answer_clear_seen(true, cx));
    drop(held);
    holder.join().unwrap();
    frames(cx);
    drop(view.read_with(cx, |a, _| a.retiring()).settle());
    frames(cx);
    assert!(lib(&view, cx).places().unwrap().is_empty(), "Clear really cleared");
    assert!(view.read_with(cx, |a, _| a.places.is_empty()));
}

/// Clear what I've seen on a library that never kept a place writes no `places.json`.
#[gpui_kit::test]
fn clear_without_places_writes_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| a.answer_clear_seen(true, cx));
    frames(cx);
    drop(view.read_with(cx, |a, _| a.retiring()).settle());
    assert!(!data.join("stillroom/places.json").exists());
}

/// Enter typed in a field doesn't open the picture the keyboard was on.
#[gpui_kit::test]
fn enter_in_the_search_box_opens_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 10)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    leave_a_place(&view, cx);
    galleries(&view, cx);
    let grid = gallery(&view, cx, "alpha");
    assert!(grid.read_with(cx, |g, _| g.cursor.is_some()));
    grid.update_in(cx, mezzotint_app::pictures::PicturesView::focus_search);
    frames(cx);
    let box_focused =
        cx.update(|window, cx| gpui_kit::Focusable::focus_handle(grid.read(cx).search.read(cx), cx).is_focused(window));
    assert!(box_focused, "the search box has the keyboard");
    keys(cx, "enter");
    assert!(
        view.read_with(cx, |a, _| a.viewer.is_none()),
        "Enter belonged to the box"
    );
}

/// A gallery taller than the window opens scrolled to its place.
#[gpui_kit::test]
fn grid_scrolls_to_its_place(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 300)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = gallery(&view, cx, "alpha");
    grid.update(cx, |_, cx| {
        cx.emit(OpenViewer {
            index: 280,
            play: false,
        });
    });
    frames(cx);
    keys(cx, "escape");
    galleries(&view, cx);
    let grid = gallery(&view, cx, "alpha");
    let file = grid.read_with(cx, |g, _| g.cursor.clone()).expect("a cursor").1;
    let tile = grid
        .read_with(cx, |g, _| g.shown.iter().position(|&i| g.items[i].1.file == file))
        .unwrap();
    assert!(tile > 250, "the place is far down: {tile}");
    let (bounds, window) = cx.update(|window, _| {
        (
            window.try_find(("picture-tile", tile)).map(|e| e.bounds()),
            window.viewport_size(),
        )
    });
    let bounds = bounds.expect("the place's tile is drawn, so the grid scrolled to it");
    assert!(bounds.origin.y >= gpui_kit::px(0.0) && bounds.bottom_right().y <= window.height);
}

/// Hide again while Continue where I was, Surprise me or Surprise mix is still on its way from a revealed hidden
/// gallery: nothing opens, then or when the next gallery lists (ADR 0019).
#[gpui_kit::test]
fn narrowing_drops_picks_and_continue(cx: &mut TestAppContext) {
    use mezzotint_core::edits::Edit;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("secret", 10), ("beta", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    // a place in secret, then secret hidden and revealed
    let grid = gallery(&view, cx, "secret");
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 1, play: false }));
    frames(cx);
    keys(cx, "escape");
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![("secret".into(), true)]), cx));
    frames(cx);
    let reveal = |view: &Entity<MezzotintApp>, on: bool, cx: &mut VisualTestContext| {
        view.update(cx, |a, cx| a.set_reveal(on, cx));
    };
    reveal(&view, true, cx);
    pick_gallery(&view, cx, "secret");
    assert!(cx.update(|window, cx| actions::run("gallery.continue", window, cx)));
    reveal(&view, false, cx);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()), "no viewer");
    assert_eq!(screen(&view, cx), Screen::Galleries);
    gallery(&view, cx, "beta");
    assert!(
        view.read_with(cx, |a, _| a.viewer.is_none()),
        "Continue's place opened no viewer in the next gallery"
    );
    for id in ["library.surprise", "library.surprise_mix"] {
        reveal(&view, true, cx);
        galleries(&view, cx);
        assert!(cx.update(|window, cx| actions::run(id, window, cx)));
        reveal(&view, false, cx);
        frames(cx);
        assert_eq!(screen(&view, cx), Screen::Galleries, "{id}: its pick landed nowhere");
        assert!(view.read_with(cx, |a, _| a.viewer.is_none()), "{id}: no viewer");
    }
}
