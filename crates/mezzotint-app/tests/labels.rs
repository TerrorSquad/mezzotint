//! Ratings, colour labels and what was seen on screen (ADR 0017): the number keys over picks and in the viewer, one
//! undo per press, the colour picker, seen marks written every 30 s and never after a lock, Clear what I've seen
//! asking first, and none of it under the cover.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, OperatingSystem, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, SEEN_EVERY, Screen};
use mezzotint_app::downloads::Retiring;
use mezzotint_app::galleries::GalleriesView;
use mezzotint_app::pictures::{OpenViewer, PicturesView};
use mezzotint_core::labels::Colour;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::query::parse;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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

fn keys(cx: &mut VisualTestContext, key: &str) {
    cx.simulate_keystrokes(key);
    frames(cx);
}

fn undo_key(cx: &mut VisualTestContext) -> &'static str {
    match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => "cmd-z",
        _ => "ctrl-z",
    }
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn drawn(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().map(|t| t.text().to_string()).collect()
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
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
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

/// Galleries with `name` the only pick, the grid holding the keyboard; its place on screen.
fn pick_gallery(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, name: &str) -> usize {
    let grid = galleries(view, cx);
    let at = grid
        .read_with(cx, |g, _| g.shown.iter().position(|&i| g.list[i].name == name))
        .unwrap();
    grid.update_in(cx, |g, window, cx| {
        g.start_selecting(window, cx);
        g.pick(at, cx);
    });
    frames(cx);
    at
}

fn names(lib: &OpenLibrary, query: &str) -> BTreeSet<String> {
    lib.galleries_matching(&parse(query).unwrap(), &jiff::ZonedDateTime::now())
        .unwrap()
        .into_iter()
        .collect()
}

fn advance(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(SEEN_EVERY);
    frames(cx);
}

#[gpui_kit::test]
fn rate_pictures_with_keys(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = gallery(&view, cx, "alpha");
    grid.update_in(cx, PicturesView::pick_all);
    frames(cx);
    keys(cx, "4");
    let lib = lib(&view, cx);
    let ratings = lib.picture_ratings().unwrap();
    assert_eq!(ratings.len(), 3, "{ratings:?}");
    assert!(ratings.values().all(|&r| r == 4));
    assert_eq!(toast(&view, cx).as_deref(), Some("Rated 3 pictures"));
    for at in 0..3usize {
        assert!(drawn(cx, ("tile-rating", at)), "tile {at} shows its stars");
    }
    let undo = undo_key(cx);
    keys(cx, undo);
    assert!(
        lib.picture_ratings().unwrap().is_empty(),
        "one undo takes all three back"
    );
    assert!(!drawn(cx, ("tile-rating", 0usize)));
}

/// The same picture picked in two galleries (one file name, so one rating) is rated once and counted once.
#[gpui_kit::test]
fn rate_same_picture_twice_counts_once(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library_painted(d.path(), None, &[("alpha", 2), ("beta", 1)], &|i, _| {
        image::RgbImage::from_pixel(9 + u32::try_from(i).unwrap(), 6, image::Rgb([10, 20, 30]))
    });
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| a.go(Screen::Search("site:example.com".into()), cx));
    frames(cx);
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    assert_eq!(
        grid.read_with(cx, |g, _| g.items.len()),
        3,
        "one picture is in both galleries"
    );
    grid.update_in(cx, PicturesView::pick_all);
    frames(cx);
    keys(cx, "4");
    assert_eq!(lib(&view, cx).picture_ratings().unwrap().len(), 2);
    assert_eq!(toast(&view, cx).as_deref(), Some("Rated 2 pictures"));
}

/// The number keys type in a text field: the search box gets the digit, nothing is rated.
#[gpui_kit::test]
fn rating_keys_type_in_fields(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    pick_gallery(&view, cx, "alpha");
    let grid = galleries(&view, cx);
    grid.update_in(cx, GalleriesView::focus_search);
    frames(cx);
    keys(cx, "4 l");
    let text = grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string());
    assert_eq!(text, "4l");
    assert!(lib(&view, cx).gallery_labels().unwrap().is_empty());
    assert!(view.read_with(cx, |a, _| a.colour_picker.is_none()));
}

#[gpui_kit::test]
fn rate_gallery_and_viewer(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let at = pick_gallery(&view, cx, "alpha");
    assert!(!drawn(cx, ("tile-rating", at)), "an unrated card has no stars");
    keys(cx, "3");
    let lib = lib(&view, cx);
    assert_eq!(lib.gallery_labels().unwrap().get("alpha"), Some(&(3, None)));
    assert_eq!(toast(&view, cx).as_deref(), Some("Rated 1 gallery"));
    assert!(drawn(cx, ("tile-rating", at)));
    assert_eq!(names(&lib, "rating:>=3"), BTreeSet::from(["alpha".to_string()]));

    let grid = gallery(&view, cx, "alpha");
    let file = grid.read_with(cx, |g, _| g.items[g.shown[0]].1.file.clone());
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 0, play: false }));
    frames(cx);
    assert!(!drawn(cx, "viewer-top-rating"));
    keys(cx, "5");
    assert_eq!(lib.picture_ratings().unwrap().get(&file), Some(&5));
    assert!(drawn(cx, "viewer-top-rating"), "the top bar shows it");
    keys(cx, "i");
    assert!(drawn(cx, "viewer-rating"), "the details show the row of five");
    // the star already the rating clears it
    click(cx, "viewer-rating-5");
    assert_eq!(lib.picture_ratings().unwrap().get(&file), None);
    keys(cx, "2");
    assert_eq!(lib.picture_ratings().unwrap().get(&file), Some(&2));
    // the zoom keys are secondary-0 and secondary-=: they leave the rating alone, and plain 0 still clears it
    keys(cx, "secondary-= secondary-0");
    assert_eq!(lib.picture_ratings().unwrap().get(&file), Some(&2));
    assert_eq!(view.read_with(cx, |a, _| a.prefs.appearance.zoom.get()), 100);
    keys(cx, "0");
    assert_eq!(lib.picture_ratings().unwrap().get(&file), None);
    assert_eq!(toast(&view, cx).as_deref(), Some("Cleared the rating of 1 picture"));
}

#[gpui_kit::test]
fn colour_label_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let at = pick_gallery(&view, cx, "alpha");
    keys(cx, "l");
    assert!(
        view.read_with(cx, |a, _| a.colour_picker.is_some()),
        "l opens the picker"
    );
    assert!(drawn(cx, "colour-picker"));
    // Esc closes it, nothing changed
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| a.colour_picker.is_none()));
    let lib = lib(&view, cx);
    assert!(lib.gallery_labels().unwrap().is_empty());
    keys(cx, "l");
    click(cx, "colour-red");
    assert!(view.read_with(cx, |a, _| a.colour_picker.is_none()), "a pick closes it");
    assert_eq!(
        lib.gallery_labels().unwrap().get("alpha"),
        Some(&(0, Some(Colour::Red)))
    );
    assert_eq!(names(&lib, "label:red"), BTreeSet::from(["alpha".to_string()]));
    assert_eq!(toast(&view, cx).as_deref(), Some("Labelled 1 gallery"));
    assert!(drawn(cx, ("tile-label", at)), "the card shows its dot");
    let undo = undo_key(cx);
    keys(cx, undo);
    assert!(lib.gallery_labels().unwrap().is_empty());
    assert!(!drawn(cx, ("tile-label", at)));
}

#[gpui_kit::test]
fn seen_recorded(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let lib = lib(&view, cx);
    assert_eq!(names(&lib, "unseen").len(), 2);
    let grid = gallery(&view, cx, "alpha");
    let files: Vec<String> = grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.items[i].1.file.clone()).collect());
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 0, play: false }));
    frames(cx);
    keys(cx, "right");
    let (galleries, pictures) = lib.seen().unwrap();
    assert!(
        galleries.is_empty() && pictures.is_empty(),
        "held in memory until the next write"
    );
    advance(cx);
    let (galleries, pictures) = lib.seen().unwrap();
    assert_eq!(galleries, BTreeSet::from(["alpha".to_string()]));
    assert_eq!(pictures, files[..2].iter().cloned().collect::<BTreeSet<_>>());
    assert_eq!(names(&lib, "unseen"), BTreeSet::from(["beta".to_string()]));
    // closing the viewer writes at once
    keys(cx, "right");
    keys(cx, "escape");
    assert!(lib.seen().unwrap().1.contains(&files[2]));
}

/// A lock writes nothing new: what was seen since the last write goes, even a write asked for just before.
#[gpui_kit::test]
fn lock_writes_no_seen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    let name = lib(&view, cx).galleries().unwrap()[0].name.clone();
    let grid = gallery(&view, cx, &name);
    grid.update(cx, |_, cx| cx.emit(OpenViewer { index: 0, play: false }));
    frames(cx);
    let seen_file = data.join("mezzotint/seen.json");
    assert!(!seen_file.exists());
    view.update_in(cx, |app, _, cx| {
        // a write asked for, then the lock before it runs
        app.flush_seen(cx);
        app.lock(cx);
    });
    let retiring = view.read_with(cx, |a, _| a.retiring());
    drop(retiring.settle());
    frames(cx);
    advance(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()), "locked");
    assert!(!seen_file.exists(), "nothing seen was written");
    assert!(view.read_with(cx, |a, _| a.seen.is_empty()));
}

/// A write already under way when the lock comes still ends: `settle` (a lock's end) waits for it.
#[test]
fn settle_waits_for_a_seen_write() {
    let retiring = Arc::new(Retiring::default());
    let written = Arc::new(AtomicBool::new(false));
    let (started, wait) = std::sync::mpsc::channel();
    let writer = {
        let (retiring, written) = (retiring.clone(), written.clone());
        std::thread::spawn(move || {
            let _flushing = retiring.flushing();
            started.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            written.store(true, Ordering::SeqCst);
        })
    };
    wait.recv().unwrap();
    drop(retiring.settle());
    assert!(written.load(Ordering::SeqCst), "settle returned only after the write");
    writer.join().unwrap();
}

#[gpui_kit::test]
fn clear_seen_asks(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let lib = lib(&view, cx);
    gallery(&view, cx, "alpha");
    advance(cx);
    assert_eq!(names(&lib, "unseen"), BTreeSet::from(["beta".to_string()]));
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Privacy, cx);
    });
    frames(cx);
    click(cx, "clear-seen");
    assert!(view.read_with(cx, |a, _| a.clear_seen_ask), "it asks first");
    assert!(painted(cx).iter().any(|t| t == "Clear what you've seen?"));
    // Esc keeps everything
    keys(cx, "escape");
    assert!(view.read_with(cx, |a, _| !a.clear_seen_ask));
    assert_eq!(names(&lib, "unseen").len(), 1);
    click(cx, "clear-seen");
    click(cx, "clear-seen-confirm");
    assert!(view.read_with(cx, |a, _| !a.clear_seen_ask));
    assert_eq!(names(&lib, "unseen").len(), 2, "everything is unseen again");
    assert_eq!(lib.seen().unwrap(), (BTreeSet::new(), BTreeSet::new()));
    assert_eq!(toast(&view, cx).as_deref(), Some("Cleared what you've seen"));
}

#[gpui_kit::test]
fn labels_hidden_by_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let at = pick_gallery(&view, cx, "alpha");
    keys(cx, "4");
    keys(cx, "l");
    click(cx, "colour-blue");
    assert!(drawn(cx, ("tile-rating", at)) && drawn(cx, ("tile-label", at)));
    keys(cx, "l");
    assert!(drawn(cx, "colour-picker"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!drawn(cx, ("tile-rating", at)), "no stars under the cover");
    assert!(!drawn(cx, ("tile-label", at)), "no dot under the cover");
    assert!(!drawn(cx, "colour-picker"), "the picker closes under the cover");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.colour_picker.is_none()));
    // quick-hide drops what was seen since the last write
    gallery(&view, cx, "alpha");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    advance(cx);
    assert!(lib(&view, cx).seen().unwrap().0.is_empty());
}

/// A seen write refreshes what asks for `unseen`: the gallery just opened leaves an `unseen` grid, and Statistics
/// count it, without a new listing or screen.
#[gpui_kit::test]
fn seen_write_refreshes_unseen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let shown = |grid: &Entity<GalleriesView>, cx: &mut VisualTestContext| -> BTreeSet<String> {
        grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect())
    };
    let grid = galleries(&view, cx);
    grid.update_in(cx, |g, window, cx| g.set_search("unseen", window, cx));
    frames(cx);
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    frames(cx);
    assert_eq!(shown(&grid, cx).len(), 2);
    gallery(&view, cx, "alpha");
    let grid = galleries(&view, cx);
    assert_eq!(shown(&grid, cx).len(), 2, "held in memory until the next write");
    advance(cx);
    assert_eq!(shown(&grid, cx), BTreeSet::from(["beta".to_string()]));

    // Statistics open while a write lands
    gallery(&view, cx, "beta");
    view.update(cx, |a, cx| {
        a.open_settings(mezzotint_app::settings::Category::Statistics, cx);
    });
    frames(cx);
    let unseen = |cx: &mut VisualTestContext| {
        view.read_with(cx, |a, cx| {
            a.stats
                .as_ref()
                .and_then(|s| s.read(cx).stats.clone())
                .and_then(Result::ok)
                .map(|s| s.unseen)
        })
    };
    assert_eq!(unseen(cx), Some(1));
    advance(cx);
    assert_eq!(unseen(cx), Some(0));
}

/// Clear what I've seen gives the keyboard back when it is answered: Esc after it goes on leaving the picking it left
/// before (it stayed with the closed dialog, so the grid's Esc did nothing; found by the M32 crawler).
#[gpui_kit::test]
fn clear_seen_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = galleries(&view, cx);
    grid.update(cx, |g, cx| {
        g.set_selecting(true, cx);
        g.pick(0, cx);
    });
    frames(cx);
    cx.update(|window, cx| assert!(mezzotint_app::actions::run("settings.clear_seen", window, cx)));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.clear_seen_ask));
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(view.read_with(cx, |a, _| !a.clear_seen_ask), "Esc said no");
    assert!(grid.read_with(cx, |g, _| g.selecting), "one Esc, one thing closed");
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(!grid.read_with(cx, |g, _| g.selecting), "the next Esc left picking");
}
