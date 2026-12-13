//! Home (M46, decision 7): shelves built off the UI thread from the library's listings (so what is out of sight is on
//! none), empty shelves left out, a Continue card resuming its gallery, Show all searching Galleries, the Surprise me
//! card, the view let go at a lock, and Home as a start screen (Galleries while there are no galleries).
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::customise::StartScreen;
use mezzotint_app::home_view::{HomeView, MAX_CARDS, ShelfKind, shelves};
use mezzotint_app::prefs::Prefs;
use mezzotint_app::reading::Mode;
use mezzotint_core::edits::Edit;
use mezzotint_core::gallery::GallerySummary;
use mezzotint_core::places::Place;
use serde_json::json;
use std::collections::HashSet;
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

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        begin_frame(window);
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
    // the first run's welcome would cover the screens
    view.update(cx, MezzotintApp::welcome_done);
    frames(cx);
    (view, cx)
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |a, _| a.screen.clone())
}

/// Home on screen, its shelves built.
fn home(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<HomeView> {
    view.update(cx, |a, cx| a.go(Screen::Home, cx));
    frames(cx);
    let home = view.read_with(cx, |a, _| a.home.clone()).expect("Home's view");
    assert!(home.read_with(cx, |h, _| h.loaded), "built");
    home
}

/// Each shelf drawn and its galleries' folder names, in order.
fn shelf_names(home: &Entity<HomeView>, cx: &mut VisualTestContext) -> Vec<(ShelfKind, Vec<String>)> {
    home.read_with(cx, |h, _| {
        h.shelves
            .iter()
            .map(|s| (s.kind, s.galleries.iter().map(|g| g.name.clone()).collect()))
            .collect()
    })
}

/// Every folder name on any shelf.
fn on_home(home: &Entity<HomeView>, cx: &mut VisualTestContext) -> HashSet<String> {
    shelf_names(home, cx).into_iter().flat_map(|(_, n)| n).collect()
}

fn edit(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, e: Edit) {
    view.update(cx, |a, cx| a.apply_edit(e, cx));
    frames(cx);
}

fn place(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, gallery: &str, file: &str, mode: Mode) {
    view.read_with(cx, |a, _| {
        a.places.set(
            gallery,
            &Place {
                file: file.into(),
                mode,
            },
        );
    });
}

/// `gallery` looked at, written to disk.
fn see(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, gallery: &str) {
    view.update(cx, |a, cx| {
        a.seen.gallery(gallery);
        a.flush_seen(cx);
    });
    frames(cx);
}

fn first_file(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, gallery: &str, at: usize) -> String {
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    lib.pictures(gallery).unwrap()[at].file.clone()
}

fn summary(name: &str) -> GallerySummary {
    GallerySummary {
        name: name.into(),
        title: name.into(),
        count: 1,
        bytes: 1,
        cover: None,
        updated_at: None,
        tags: Vec::new(),
        note: None,
        sources: Vec::new(),
    }
}

/// Continue is the placed galleries, New the unseen, Recently added the rest, Starred the starred; each in the
/// listing's order, drawn with its heading and Show all, then the Surprise me card.
#[gpui_kit::test]
fn home_shelves_from_listings(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 2), ("gamma", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let alpha = first_file(&view, cx, "alpha", 0);
    place(&view, cx, "alpha", &alpha, Mode::Single);
    edit(&view, cx, Edit::GalleryStars(vec![("beta".into(), true)]));
    see(&view, cx, "gamma");
    let h = home(&view, cx);
    let listed: Vec<String> = view
        .read_with(cx, |a, _| a.library.clone())
        .unwrap()
        .galleries()
        .unwrap()
        .into_iter()
        .map(|g| g.name)
        .collect();
    let unseen: Vec<String> = listed.iter().filter(|n| *n != "gamma").cloned().collect();
    assert_eq!(
        shelf_names(&h, cx),
        [
            (ShelfKind::Continue, vec!["alpha".to_string()]),
            (ShelfKind::New, unseen),
            (ShelfKind::Recent, vec!["gamma".to_string()]),
            (ShelfKind::Starred, vec!["beta".to_string()]),
        ]
    );
    for id in [
        "home-shelf-continue",
        "home-shelf-new",
        "home-shelf-recent",
        "home-shelf-starred",
        "home-card-continue-0",
        "home-card-starred-0",
        "home-surprise",
        "home-show-all-new",
    ] {
        assert!(drawn(cx, id), "{id}");
    }
    assert!(!drawn(cx, "home-show-all-continue"), "no search says \"has a place\"");
    let text = painted(cx);
    for words in [
        "Home",
        "Continue",
        "New since you last looked",
        "Recently added",
        "Starred",
        "Surprise me",
    ] {
        assert!(text.iter().any(|t| t == words), "{words} in {text:?}");
    }
    // an edit builds the shelves again: unstarred, beta leaves Starred
    edit(&view, cx, Edit::GalleryStars(vec![("beta".into(), false)]));
    assert!(!shelf_names(&h, cx).iter().any(|(k, _)| *k == ShelfKind::Starred));
}

/// A hidden gallery is on no shelf in the usual view (placed and starred or not), shows while revealed, and goes
/// again under Safe mode, which wins over a reveal; its title is drawn nowhere.
#[gpui_kit::test]
fn hidden_gallery_never_on_home(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let alpha = first_file(&view, cx, "alpha", 0);
    place(&view, cx, "alpha", &alpha, Mode::Single);
    edit(&view, cx, Edit::GalleryStars(vec![("alpha".into(), true)]));
    edit(&view, cx, Edit::Hide(vec![("alpha".into(), true)]));
    let h = home(&view, cx);
    assert_eq!(on_home(&h, cx), HashSet::from(["beta".to_string()]), "usual");
    assert!(!painted(cx).iter().any(|t| t.contains("alpha")), "drawn nowhere");
    view.update(cx, |a, cx| a.set_reveal(true, cx));
    frames(cx);
    let h = home(&view, cx);
    assert!(on_home(&h, cx).contains("alpha"), "revealed");
    // Safe mode with beta safe: only beta, the reveal or not
    edit(&view, cx, Edit::Safe(vec![("beta".into(), true)]));
    view.update(cx, MezzotintApp::toggle_safe_mode);
    frames(cx);
    let h = home(&view, cx);
    assert_eq!(on_home(&h, cx), HashSet::from(["beta".to_string()]), "safe only");
    assert!(!painted(cx).iter().any(|t| t.contains("alpha")), "drawn nowhere");
}

/// Safe mode on: Home shows only the galleries marked safe; off again, all of them.
#[gpui_kit::test]
fn safe_mode_narrows_home(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    edit(&view, cx, Edit::Safe(vec![("gamma".into(), true)]));
    let h = home(&view, cx);
    assert_eq!(on_home(&h, cx).len(), 3);
    view.update(cx, MezzotintApp::toggle_safe_mode);
    frames(cx);
    let h = home(&view, cx);
    assert_eq!(on_home(&h, cx), HashSet::from(["gamma".to_string()]));
    view.update(cx, MezzotintApp::toggle_safe_mode);
    frames(cx);
    let h = home(&view, cx);
    assert_eq!(on_home(&h, cx).len(), 3, "wider again");
}

/// Recently added leaves out what New shows: a gallery is on one of them, never both; looking at one moves it.
#[gpui_kit::test]
fn recently_added_leaves_out_new(cx: &mut TestAppContext) {
    let all: Vec<GallerySummary> = ["a", "b", "c"].into_iter().map(summary).collect();
    let unseen = HashSet::from(["b".to_string()]);
    let s = shelves(&all, &unseen, Vec::new(), |_| false);
    let names = |k: ShelfKind| -> Vec<String> {
        s.iter()
            .find(|s| s.kind == k)
            .map_or_else(Vec::new, |s| s.galleries.iter().map(|g| g.name.clone()).collect())
    };
    assert_eq!(names(ShelfKind::New), ["b"]);
    assert_eq!(names(ShelfKind::Recent), ["a", "c"]);
    // at most MAX_CARDS a shelf
    let many: Vec<GallerySummary> = (0..20).map(|i| summary(&format!("g{i:02}"))).collect();
    let s = shelves(&many, &HashSet::new(), many.clone(), |_| true);
    assert!(s.iter().all(|s| s.galleries.len() == MAX_CARDS));
    // in the window
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    see(&view, cx, "alpha");
    let h = home(&view, cx);
    assert_eq!(
        shelf_names(&h, cx),
        [
            (ShelfKind::New, vec!["beta".to_string()]),
            (ShelfKind::Recent, vec!["alpha".to_string()]),
        ]
    );
    // beta looked at too, written: New goes, both are recently added
    see(&view, cx, "beta");
    assert_eq!(
        shelf_names(&h, cx).iter().map(|(k, _)| *k).collect::<Vec<_>>(),
        [ShelfKind::Recent]
    );
}

/// A shelf with nothing to show isn't drawn; a library with no galleries shows the empty state, whose button goes
/// to Galleries.
#[gpui_kit::test]
fn empty_shelves_left_out(cx: &mut TestAppContext) {
    assert!(shelves(&[], &HashSet::new(), Vec::new(), |_| true).is_empty());
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let h = home(&view, cx);
    assert_eq!(shelf_names(&h, cx), [(ShelfKind::New, vec!["alpha".to_string()])]);
    for id in ["home-shelf-continue", "home-shelf-recent", "home-shelf-starred"] {
        assert!(!drawn(cx, id), "{id}");
    }
    assert!(drawn(cx, "home-shelf-new") && drawn(cx, "home-surprise"));
}

/// A library with no galleries: Home shows the empty state, whose button goes to Galleries.
#[gpui_kit::test]
fn empty_library_home(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let empty = library(d.path(), None, &[]);
    let (view, cx) = open(cx, &empty, d.path(), &[]);
    let h = home(&view, cx);
    assert_eq!(shelf_names(&h, cx), []);
    let text = painted(cx);
    assert!(text.iter().any(|t| t == "Nothing here yet"), "{text:?}");
    assert!(!drawn(cx, "home-surprise"), "nothing to pick from");
    click(cx, "home-go-galleries");
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

/// A Continue card opens its gallery's viewer at its place, in its mode, as Continue where I was does.
#[gpui_kit::test]
fn continue_opens_at_place(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 4), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let file = first_file(&view, cx, "alpha", 2);
    place(&view, cx, "alpha", &file, Mode::Strip);
    home(&view, cx);
    click(cx, "home-card-continue-0");
    assert_eq!(screen(&view, cx), Screen::Gallery("alpha".into()));
    let viewer = view.read_with(cx, |a, _| a.viewer.clone()).expect("the viewer opens");
    let (at, mode) = viewer.read_with(cx, |v, _| (v.items[v.index].1.file.clone(), v.mode()));
    assert_eq!((at, mode), (file, Mode::Strip));
    assert!(view.read_with(cx, |a, _| a.home.is_none()), "let go off its screen");
}

fn search_text(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> String {
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    grid.read_with(cx, |g, cx| g.search.read(cx).value().to_string())
}

/// Show all goes to Galleries searched as the shelf says: `unseen`, `starred:yes`, nothing for Recently added.
#[gpui_kit::test]
fn show_all_sets_the_search(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    see(&view, cx, "alpha");
    edit(&view, cx, Edit::GalleryStars(vec![("beta".into(), true)]));
    for (shelf, want) in [("new", "unseen"), ("starred", "starred:yes"), ("recent", "")] {
        home(&view, cx);
        click(cx, format!("home-show-all-{shelf}"));
        assert_eq!(screen(&view, cx), Screen::Galleries, "{shelf}");
        assert_eq!(search_text(&view, cx), want, "{shelf}");
    }
    // Show all from New lists exactly the New shelf
    home(&view, cx);
    click(cx, "home-show-all-new");
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let shown: Vec<String> = grid.read_with(cx, |g, _| g.shown.iter().map(|&i| g.list[i].name.clone()).collect());
    assert_eq!(shown, ["beta"]);
}

/// The Surprise me card opens a gallery's grid, picked as `library.surprise` picks.
#[gpui_kit::test]
fn surprise_card_opens_a_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1), ("gamma", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    home(&view, cx);
    click(cx, "home-surprise");
    let Screen::Gallery(picked) = screen(&view, cx) else {
        panic!("a gallery's grid: {:?}", screen(&view, cx));
    };
    assert!(["alpha", "beta", "gamma"].contains(&picked.as_str()));
}

/// A lock lets Home and its covers go; leaving the screen does too.
#[gpui_kit::test]
fn home_let_go_at_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    let h = home(&view, cx);
    let held = (h.downgrade(), h.read_with(cx, |h, _| h.thumbs.downgrade()));
    drop(h);
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.library.is_none() && a.home.is_none()),
        "locked"
    );
    cx.run_until_parked();
    assert!(held.0.upgrade().is_none(), "Home is let go");
    assert!(held.1.upgrade().is_none(), "its covers are let go");
    // and off its screen, with the library open
    let d2 = tempfile::tempdir().unwrap();
    let plain = library(d2.path(), None, &[("beta", 1)]);
    view.update(cx, |a, cx| a.open(plain.clone(), cx));
    frames(cx);
    let h = home(&view, cx).downgrade();
    view.update(cx, |a, cx| a.go(Screen::Starred, cx));
    frames(cx);
    assert!(h.upgrade().is_none(), "let go off its screen");
}

fn write_prefs(data: &Path, prefs: &serde_json::Value) {
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(data.join("mezzotint/prefs.json"), prefs.to_string()).unwrap();
}

/// Home as the start screen opens on Home, but on Galleries while the library has no galleries (its empty state
/// offers sample pictures and Import).
#[gpui_kit::test]
fn home_start_with_no_galleries_opens_galleries(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let empty = library(d.path(), None, &[]);
    write_prefs(&empty, &json!({"welcomed": true, "startScreen": {"kind": "home"}}));
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", empty.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()));
    assert_eq!(screen(&view, cx), Screen::Galleries, "no galleries: Galleries");
    let d2 = tempfile::tempdir().unwrap();
    let some = library(d2.path(), None, &[("alpha", 1)]);
    write_prefs(&some, &json!({"welcomed": true, "startScreen": {"kind": "home"}}));
    view.update(cx, |a, cx| a.open(some.clone(), cx));
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Home, "with galleries: Home");
}

/// `StartScreen::Home` is `{"kind":"home"}` in `prefs.json`, read and written; Settings › Start screen chooses it.
#[gpui_kit::test]
fn start_screen_home_round_trips_prefs(cx: &mut TestAppContext) {
    assert_eq!(
        serde_json::to_value(StartScreen::Home).unwrap(),
        json!({"kind": "home"})
    );
    let p: Prefs = serde_json::from_value(json!({"startScreen": {"kind": "home"}})).unwrap();
    assert_eq!(p.start_screen, StartScreen::Home);
    let back = serde_json::to_value(&p).unwrap();
    assert_eq!(back["startScreen"], json!({"kind": "home"}));
    assert_eq!(
        mezzotint_app::customise::start(&StartScreen::Home, None, |_| false),
        StartScreen::Home,
        "Home is always there (the no-galleries case is decided at open)"
    );
    // Settings chooses it, and The last screen I used remembers Home
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| a.set_start_screen(StartScreen::Last, cx));
    home(&view, cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.last_screen.clone()),
        Some(StartScreen::Home)
    );
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(8000.)));
    click(cx, "nav-settings");
    click(cx, "settings-cat-customise");
    click(cx, "start-home-pick");
    assert_eq!(
        view.read_with(cx, |a, _| a.prefs.start_screen.clone()),
        StartScreen::Home
    );
}

/// A `prefs.json` from before Home reads as it did: no start screen is Galleries, a chosen one stays, and a save
/// writes no Home it didn't have.
#[test]
fn old_prefs_start_screen_unchanged() {
    let none: Prefs = serde_json::from_value(json!({"welcomed": true})).unwrap();
    assert_eq!(none.start_screen, StartScreen::Galleries);
    let starred: Prefs = serde_json::from_value(json!({"startScreen": {"kind": "starred"}})).unwrap();
    assert_eq!(starred.start_screen, StartScreen::Starred);
    assert_eq!(
        serde_json::to_value(&starred).unwrap()["startScreen"],
        json!({"kind": "starred"})
    );
    assert!(!serde_json::to_string(&none).unwrap().contains("home"));
}

/// The shelves are built in a background task: the frame that opens Home draws before any listing runs, and the
/// shelves land after.
#[gpui_kit::test]
fn home_stays_off_ui_thread(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| a.go(Screen::Home, cx));
    // one frame, nothing run off the UI thread yet: the screen is up, its shelves not built
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
    });
    let h = view.read_with(cx, |a, _| a.home.clone()).expect("made with the frame");
    assert!(
        h.read_with(cx, |h, _| !h.loaded && h.shelves.is_empty()),
        "not built on the UI thread"
    );
    assert!(drawn(cx, "home-screen"), "the frame drew without them");
    frames(cx);
    assert!(
        h.read_with(cx, |h, _| h.loaded && !h.shelves.is_empty()),
        "built off it"
    );
}

/// Clear what I've seen takes Continue off Home at once (its places are gone: a card would open nothing), and New
/// fills again once the files are cleared.
#[gpui_kit::test]
fn clear_seen_rebuilds_home(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let file = first_file(&view, cx, "alpha", 0);
    place(&view, cx, "alpha", &file, Mode::Single);
    see(&view, cx, "beta");
    let h = home(&view, cx);
    assert!(shelf_names(&h, cx).iter().any(|(k, _)| *k == ShelfKind::Continue));
    view.update(cx, |a, cx| a.answer_clear_seen(true, cx));
    frames(cx);
    let kinds: Vec<ShelfKind> = shelf_names(&h, cx).into_iter().map(|(k, _)| k).collect();
    assert_eq!(kinds, [ShelfKind::New], "no Continue, and everything new again");
    assert!(!drawn(cx, "home-card-continue-0"));
}

/// Quick-hide's cover drops a place not yet written: Home goes with the cover and comes back without it.
#[gpui_kit::test]
fn cover_drops_a_pending_place_from_home(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let file = first_file(&view, cx, "alpha", 0);
    place(&view, cx, "alpha", &file, Mode::Single);
    let h = home(&view, cx);
    assert!(shelf_names(&h, cx).iter().any(|(k, _)| *k == ShelfKind::Continue));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.home.is_none()), "let go under the cover");
    assert!(!drawn(cx, "home-screen"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    let h = view
        .read_with(cx, |a, _| a.home.clone())
        .expect("back with the cover down");
    assert!(
        !shelf_names(&h, cx).iter().any(|(k, _)| *k == ShelfKind::Continue),
        "the dropped place isn't on Home"
    );
}

/// A place written before shows on Home as the library opens on it, whichever lands first: Home's first build or
/// the read of the places.
#[gpui_kit::test]
fn places_read_at_open_reach_home(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let lib = mezzotint_core::library::OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    lib.sync().unwrap();
    let file = lib.pictures("alpha").unwrap()[0].file.clone();
    drop(lib);
    write_prefs(&data, &json!({"welcomed": true, "startScreen": {"kind": "home"}}));
    std::fs::write(
        data.join("mezzotint/places.json"),
        json!({"galleries": {"alpha": {"file": file, "mode": "single"}}}).to_string(),
    )
    .unwrap();
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Home);
    let h = view.read_with(cx, |a, _| a.home.clone()).unwrap();
    assert_eq!(
        shelf_names(&h, cx).first(),
        Some(&(ShelfKind::Continue, vec!["alpha".to_string()]))
    );
}

/// Refreshes asked for together while a build runs build once more after it, not once each.
#[gpui_kit::test]
fn refreshes_coalesce(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let h = home(&view, cx);
    let before = h.read_with(cx, |h, _| h.builds);
    h.update(cx, |h, cx| {
        h.refresh(cx);
        h.refresh(cx);
        h.refresh(cx);
    });
    frames(cx);
    assert_eq!(h.read_with(cx, |h, _| h.builds), before + 2, "one now, one after it");
    assert!(h.read_with(cx, |h, _| h.loaded && !h.shelves.is_empty()));
}
