//! **New pictures** (M47 D2): the pictures not opened in the viewer yet with a file time in the last 30 days, through
//! the one evaluator (so what is out of sight is never there), its sidebar row and count, **Mark all as seen** (not an
//! edit) and **Go through one by one** from it.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, px, size};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::customise::{SidebarPrefs, all_sections};
use mezzotint_app::pictures::{PicturesView, Source};
use mezzotint_core::edits::Edit;
use mezzotint_core::library::OpenLibrary;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(gpui_kit::test::TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn drawn(cx: &mut VisualTestContext, id: &str) -> bool {
    let id = id.to_string();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

/// Waits until `done` holds of the app (counts and listings land off the UI thread).
fn until(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&MezzotintApp, &gpui_kit::App) -> bool,
) {
    for _ in 0..300 {
        frames(cx);
        if view.read_with(cx, |a, cx| done(a, cx)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("never: {what}");
}

fn write_prefs(data: &Path, prefs: &Value) {
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(data.join("mezzotint/prefs.json"), prefs.to_string()).unwrap();
}

/// The window on `data`, synced, its first count landed.
fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    vars: &[(&str, &str)],
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut all = vec![("DATA_DIR", data.to_str().unwrap())];
    all.extend_from_slice(vars);
    let (view, cx) = start(cx, env(home, &all));
    view.update(cx, |a, _| a.prefs.welcomed = true);
    // tall, so every sidebar row is on screen to find
    cx.simulate_resize(size(px(1280.), px(1600.)));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    until(&view, cx, "synced and counted", |a, cx| {
        !a.busy && a.new_pictures_count(cx).is_some()
    });
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

fn count(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<usize> {
    view.read_with(cx, MezzotintApp::new_pictures_count)
}

/// New pictures on screen, listed.
fn go_new(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<PicturesView> {
    view.update(cx, |a, cx| a.go(Screen::NewPictures, cx));
    until(view, cx, "listed", |a, cx| {
        a.pictures.as_ref().is_some_and(|p| {
            let p = p.read(cx);
            p.source == Source::NewPictures && !p.loading
        })
    });
    view.read_with(cx, |a, _| a.pictures.clone()).unwrap()
}

/// The grid's (gallery, file) rows, in order.
fn listed(grid: &Entity<PicturesView>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    grid.read_with(cx, |g, _| {
        g.items.iter().map(|(g, p)| (g.clone(), p.file.clone())).collect()
    })
}

/// Every picture the library lists in its order.
fn everything(lib: &OpenLibrary) -> Vec<(String, String)> {
    lib.play(None).unwrap().into_iter().map(|(g, p)| (g, p.file)).collect()
}

fn files_of(lib: &OpenLibrary, gallery: &str) -> Vec<String> {
    lib.pictures(gallery).unwrap().into_iter().map(|p| p.file).collect()
}

/// A plain library of freshly written pictures: every one is new, in library order.
#[gpui_kit::test]
fn lists_unseen_recent_pictures(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = go_new(&view, cx);
    let all = everything(&lib(&view, cx));
    assert_eq!(all.len(), 5);
    assert_eq!(listed(&grid, cx), all, "every picture, in library order");
    assert_eq!(count(&view, cx), Some(5));
    assert!(drawn(cx, "nav-new"));
    let title = view.read_with(cx, |_, cx| grid.read(cx).title.clone());
    assert_eq!(title, "New pictures");
    // its row is the current one, and stays so in a gallery opened from it; it is a step on the trails
    assert_eq!(view.read_with(cx, |a, _| a.here().clone()), Screen::NewPictures);
    assert!(mezzotint_app::app::on_trail(&Screen::NewPictures));
    view.update(cx, |a, cx| a.go(Screen::Gallery("beta".into()), cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.here().clone()), Screen::NewPictures);
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(mezzotint_app::actions::run("app.go_back", window, cx));
    });
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::NewPictures);
}

/// A picture opened in the viewer leaves the list (and the count) once what was seen is written.
#[gpui_kit::test]
fn opened_picture_leaves_after_flush(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = go_new(&view, cx);
    let first = listed(&grid, cx)[0].1.clone();
    // the viewer shows it: seen, still listed until written
    view.update(cx, |a, _| a.seen.picture(&first));
    frames(cx);
    assert_eq!(listed(&grid, cx).len(), 3, "not written yet");
    view.update(cx, |a, cx| a.flush_seen(cx));
    until(&view, cx, "it left", |_, cx| grid.read(cx).items.len() == 2);
    assert!(!listed(&grid, cx).iter().any(|(_, f)| *f == first));
    until(&view, cx, "the count follows", |a, cx| {
        a.new_pictures_count(cx) == Some(2)
    });
}

/// A picture whose file time is 40 days back isn't new, however unseen.
#[gpui_kit::test]
fn old_file_time_not_new(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let old = std::fs::read_dir(data.join("images/alpha"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "png"))
        .unwrap();
    let forty_days = SystemTime::now() - Duration::from_hours(40 * 24);
    std::fs::File::open(&old).unwrap().set_modified(forty_days).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = go_new(&view, cx);
    let name = old.file_name().unwrap().to_string_lossy().into_owned();
    let new = listed(&grid, cx);
    assert_eq!(new.len(), 2);
    assert!(!new.iter().any(|(_, f)| *f == name), "40 days old: not new");
    assert!(
        files_of(&lib(&view, cx), "alpha").contains(&name),
        "still in its gallery"
    );
    assert_eq!(count(&view, cx), Some(2));
}

/// A hidden gallery's pictures are on New pictures in no view that leaves it out: neither usually nor in Safe mode
/// (Safe mode shows no hidden gallery, even revealed). A reveal shows them, as on every listing.
#[gpui_kit::test]
fn hidden_gallery_pictures_never_new(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("secret", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| a.apply_edit(Edit::Hide(vec![("secret".into(), true)]), cx));
    until(&view, cx, "hidden, counted", |a, cx| {
        a.new_pictures_count(cx) == Some(2)
    });
    let grid = go_new(&view, cx);
    let galleries = |grid: &Entity<PicturesView>, cx: &mut VisualTestContext| {
        let mut g: Vec<String> = listed(grid, cx).into_iter().map(|(g, _)| g).collect();
        g.dedup();
        g
    };
    assert_eq!(galleries(&grid, cx), ["alpha"], "usual view");
    // revealed: shown, as everywhere the reveal shows them
    view.update(cx, |a, cx| a.set_reveal(true, cx));
    let grid = go_new(&view, cx);
    until(&view, cx, "revealed", |_, cx| grid.read(cx).items.len() == 4);
    // Safe mode wins over the reveal: the hidden gallery (safe or not) stays out
    view.update(cx, |a, cx| a.apply_edit(Edit::Safe(vec![("secret".into(), true)]), cx));
    until(&view, cx, "marked safe", |a, _| !a.undo.busy);
    view.update(cx, MezzotintApp::toggle_safe_mode);
    let grid = go_new(&view, cx);
    until(&view, cx, "safe only", |a, cx| {
        a.new_pictures_count(cx) == Some(0) && grid.read(cx).items.is_empty() && !grid.read(cx).loading
    });
}

/// Safe mode lists only the safe galleries' new pictures, and the count follows.
#[gpui_kit::test]
fn safe_mode_narrows_new_pictures(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    view.update(cx, |a, cx| a.apply_edit(Edit::Safe(vec![("alpha".into(), true)]), cx));
    until(&view, cx, "marked safe", |a, _| !a.undo.busy);
    let grid = go_new(&view, cx);
    assert_eq!(grid.read_with(cx, |g, _| g.items.len()), 5);
    view.update(cx, MezzotintApp::toggle_safe_mode);
    until(&view, cx, "narrowed", |a, cx| {
        a.new_pictures_count(cx) == Some(2)
            && a.pictures.as_ref().is_some_and(|p| {
                let p = p.read(cx);
                !p.loading && p.items.len() == 2 && p.items.iter().all(|(g, _)| g == "alpha")
            })
    });
}

/// The badge on the row says the count, the same number the list shows, and names it to a screen reader.
#[gpui_kit::test]
fn count_badge_matches_list(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert!(drawn(cx, "new-pictures-badge"));
    let grid = go_new(&view, cx);
    let n = listed(&grid, cx).len();
    assert_eq!(count(&view, cx), Some(n));
    let label = cx.update(|window, cx| {
        window.render_frame(cx);
        window.find("nav-new").label().map(str::to_string)
    });
    assert_eq!(label.as_deref(), Some(format!("New pictures, {n}").as_str()));
    // never drawn under quick-hide's cover
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(!drawn(cx, "new-pictures-badge") && !drawn(cx, "nav-new"), "covered");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(drawn(cx, "new-pictures-badge"));
    // nothing new: no badge, and the row reads plainly
    click(cx, "new-mark-seen");
    until(&view, cx, "counted 0", |a, cx| a.new_pictures_count(cx) == Some(0));
    assert!(!drawn(cx, "new-pictures-badge"));
    assert!(drawn(cx, "nav-new"), "the row stays");
}

/// A download that ends counts again: its pictures are new.
#[gpui_kit::test]
fn count_refreshes_after_download_ends(cx: &mut TestAppContext) {
    mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, std::sync::atomic::Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let settings = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "confirmMB": 0 });
    std::fs::write(data.join("test-downloads.json"), settings.to_string()).unwrap();
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1")]);
    assert_eq!(count(&view, cx), Some(1));
    view.update(cx, |a, cx| a.go(Screen::Downloads, cx));
    until(&view, cx, "the engine and its screen", |a, _| {
        a.downloads.is_some() && a.downloads_view.is_some()
    });
    let dl = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    dl.add(&[site.url("/g/arrive-3-800-0")]);
    assert!(dl.wait_idle(Duration::from_secs(30)), "{:?}", dl.snapshot());
    let screen = view.read_with(cx, |a, _| a.downloads_view.clone()).unwrap();
    screen.update(cx, mezzotint_app::downloads::DownloadsView::refresh);
    until(&view, cx, "counted again", |a, cx| a.new_pictures_count(cx) == Some(4));
    assert!(drawn(cx, "new-pictures-badge"));
}

/// **Mark all as seen** empties the list and writes every file to `seen.json` at once, with no undo entry.
#[gpui_kit::test]
fn mark_all_seen_empties_and_writes_seen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = go_new(&view, cx);
    let files: Vec<String> = listed(&grid, cx).into_iter().map(|(_, f)| f).collect();
    assert!(drawn(cx, "new-go-through") && drawn(cx, "new-mark-seen"));
    let undo_before = view.read_with(cx, |a, _| a.undo.labels().0);
    click(cx, "new-mark-seen");
    assert_eq!(
        view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string())),
        Some("Marked 3 pictures as seen.".into())
    );
    until(&view, cx, "emptied", |a, cx| {
        a.new_pictures_count(cx) == Some(0) && grid.read(cx).items.is_empty() && !grid.read(cx).loading
    });
    assert!(drawn(cx, "empty-new-pictures"), "Nothing new");
    assert!(
        !drawn(cx, "new-go-through") && !drawn(cx, "new-mark-seen"),
        "nothing to act on"
    );
    let seen: Value = serde_json::from_slice(&std::fs::read(data.join("mezzotint/seen.json")).unwrap()).unwrap();
    let written: Vec<String> = seen["pictures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    for f in &files {
        assert!(written.contains(f), "{f} in seen.json");
    }
    assert_eq!(
        view.read_with(cx, |a, _| a.undo.labels().0),
        undo_before,
        "no undo entry"
    );
    // the pictures stay in their galleries
    assert_eq!(everything(&lib(&view, cx)).len(), 3);
}

/// One picture marked seen reads "1 picture".
#[gpui_kit::test]
fn mark_one_seen_says_one_picture(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    go_new(&view, cx);
    click(cx, "new-mark-seen");
    assert_eq!(
        view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string())),
        Some("Marked 1 picture as seen.".into())
    );
}

/// **Go through one by one** on New pictures opens the viewer on every picture listed, with a pass.
#[gpui_kit::test]
fn go_through_from_new_pictures_opens_a_pass(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2), ("beta", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = go_new(&view, cx);
    let want = listed(&grid, cx);
    click(cx, "new-go-through");
    let v = view.read_with(cx, |a, _| a.viewer.clone()).expect("the viewer opened");
    let (pass, items) = v.read_with(cx, |v, _| {
        (
            v.pass.is_some(),
            v.items
                .iter()
                .map(|(g, p)| (g.clone(), p.file.clone()))
                .collect::<Vec<_>>(),
        )
    });
    assert!(pass, "with a pass");
    assert_eq!(items, want, "every picture listed, in its order");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::NewPictures);
}

/// In a sidebar that grows, New pictures' row joins with the first count above 0.
#[gpui_kit::test]
fn row_grows_with_first_count(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    write_prefs(&data, &json!({ "welcomed": true, "sidebar": { "grown": [] } }));
    let (view, cx) = open(cx, &data, d.path(), &[]);
    until(&view, cx, "grown", |a, _| a.prefs.sidebar.shows("nav.new"));
    assert!(drawn(cx, "nav-new") && drawn(cx, "new-pictures-badge"));
    // and with nothing new it doesn't
    let d2 = tempfile::tempdir().unwrap();
    let data2 = library(d2.path(), None, &[]);
    write_prefs(&data2, &json!({ "welcomed": true, "sidebar": { "grown": [] } }));
    view.update(cx, |a, cx| a.open(data2.clone(), cx));
    until(&view, cx, "the second counted", |a, cx| {
        !a.busy && a.library.is_some() && a.new_pictures_count(cx) == Some(0)
    });
    assert!(!view.read_with(cx, |a, _| a.prefs.sidebar.shows("nav.new")));
    assert!(!drawn(cx, "nav-new"));
}

/// A `prefs.json` from before (no `grown`) shows the row with nothing new, with no badge.
#[gpui_kit::test]
fn old_prefs_show_the_row(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[]);
    write_prefs(&data, &json!({ "welcomed": true, "sidebar": { "widthRem": 14.5 } }));
    let (view, cx) = open(cx, &data, d.path(), &[]);
    assert_eq!(view.read_with(cx, |a, _| a.prefs.sidebar.grown.clone()), None);
    assert_eq!(count(&view, cx), Some(0));
    assert!(drawn(cx, "nav-new"));
    assert!(!drawn(cx, "new-pictures-badge"));
    // its row leads there
    click(cx, "nav-new");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::NewPictures);
    until(&view, cx, "listed", |a, cx| {
        a.pictures.as_ref().is_some_and(|p| !p.read(cx).loading)
    });
    assert!(drawn(cx, "empty-new-pictures"));
}

/// A saved order from before New pictures was a row puts it after Home, the rest in their saved order.
#[test]
fn saved_order_without_nav_new_puts_it_after_home() {
    let strings = |v: &[&str]| v.iter().map(ToString::to_string).collect::<Vec<_>>();
    let s = SidebarPrefs {
        order: strings(&["nav.trash", "nav.home", "nav.starred", "smart"]),
        ..SidebarPrefs::default()
    };
    let all = all_sections(&s);
    let home = all.iter().position(|id| *id == "nav.home").unwrap();
    assert_eq!(all[home + 1], "nav.new");
    let at = |id: &str| all.iter().position(|a| *a == id).unwrap();
    assert!(
        at("nav.trash") < at("nav.home") && at("nav.starred") < at("smart"),
        "the saved order kept: {all:?}"
    );
    assert_eq!(mezzotint_app::customise::group_of("nav.new"), Some("Library"));
    assert!(!mezzotint_app::customise::ALWAYS.contains(&"nav.new"), "it grows");
}

/// A lock lets the count go with the library: nothing of it is kept while locked.
#[gpui_kit::test]
fn count_let_go_at_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    assert_eq!(count(&view, cx), Some(2));
    let held = view.read_with(cx, |a, _| a.new_count.as_ref().unwrap().downgrade());
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.new_count.is_none()));
    assert_eq!(count(&view, cx), None);
    cx.run_until_parked();
    assert!(held.upgrade().is_none(), "let go");
    assert!(!drawn(cx, "new-pictures-badge"));
}

/// New pictures' text is fixed: no search box, no Filter, no Save.
#[gpui_kit::test]
fn no_search_box_on_new_pictures(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = go_new(&view, cx);
    grid.read_with(cx, |g, _| {
        assert!(g.source.scope().is_none() && g.save_place().is_none() && !g.search_shown());
    });
    assert!(!drawn(cx, "pictures-search") && !drawn(cx, "filter-toggle"));
    assert!(drawn(cx, "new-go-through"));
}

/// New pictures' toolbar fits the smallest window with Larger text: its two buttons, Play, the sort, View and More.
#[gpui_kit::test]
fn toolbar_fits_at_larger_text(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Look, TextSize};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    go_new(&view, cx);
    cx.simulate_resize(size(px(1024.), px(700.)));
    cx.update(|window, cx| {
        look::apply(
            Look {
                text_size: TextSize::Larger,
                ..Look::default()
            },
            window.appearance(),
            cx,
        );
    });
    frames(cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let width = window.viewport_size().width;
        let rem = window.rem_size();
        for id in [
            "new-go-through",
            "new-mark-seen",
            "slideshow",
            "picture-sort",
            "picture-view",
            "pictures-more",
        ] {
            let b = window.find(id).bounds();
            assert!(
                b.left() >= px(0.) && b.right() <= width,
                "{id} off screen: {b:?} in {width:?}"
            );
            assert!(b.size.width > rem * 1.2, "{id} squeezed: {b:?}");
        }
    });
}

/// **Mark all as seen** marks only what is shown: under Starred only, the starred pictures, the rest stay new.
#[gpui_kit::test]
fn mark_all_seen_marks_only_shown(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = go_new(&view, cx);
    let starred = listed(&grid, cx)[0].1.clone();
    lib(&view, cx).set_starred("alpha", &starred, true).unwrap();
    grid.update(cx, |g, cx| {
        g.load(cx);
        g.set_starred_only(true, cx);
    });
    until(&view, cx, "only the starred one shows", |_, cx| {
        let g = grid.read(cx);
        !g.loading && g.shown.len() == 1
    });
    click(cx, "new-mark-seen");
    until(&view, cx, "the other two stay new", |a, cx| {
        a.new_pictures_count(cx) == Some(2)
    });
    let seen: Value = serde_json::from_slice(&std::fs::read(data.join("mezzotint/seen.json")).unwrap()).unwrap();
    assert_eq!(seen["pictures"], json!([starred]));
}

/// The panic key lets the count go on a plain library too (it stays open under the cover); it counts again once the
/// cover comes down.
#[gpui_kit::test]
fn count_let_go_at_panic(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let held = view.read_with(cx, |a, _| a.new_count.as_ref().unwrap().downgrade());
    view.update(cx, MezzotintApp::panic);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some() && a.new_count.is_none()));
    cx.run_until_parked();
    assert!(held.upgrade().is_none(), "let go");
    view.update(cx, MezzotintApp::toggle_hidden);
    until(&view, cx, "counted again", |a, cx| a.new_pictures_count(cx) == Some(2));
}
