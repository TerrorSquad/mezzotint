//! The plain viewer (M48, ADR 0042): a picture opened from the file manager shows on its own over whatever the window
//! shows, always dark, holding no library and writing nothing; its folder is listed and read off the UI thread;
//! **Import this folder** opens Import with it; a lock, the panic key and a closed window take it.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::actions;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::loose_viewer::LooseViewer;
use mezzotint_app::panic::Panic;
use mezzotint_app::zoom::Fit;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frame(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(TestWindowExt::render_frame);
    }
    cx.run_until_parked();
}

/// A folder outside the library: `a.png`, `b.png` and `c.png` (each a few pixels of its own colour), and a text file
/// that isn't a picture.
fn folder(root: &Path) -> PathBuf {
    let dir = root.join("pictures");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, v) in [("a.png", 40u8), ("b.png", 120), ("c.png", 200)] {
        image::RgbaImage::from_pixel(64, 48, image::Rgba([v, v, v, 255]))
            .save(dir.join(name))
            .unwrap();
    }
    std::fs::write(dir.join("notes.txt"), b"not a picture").unwrap();
    std::fs::canonicalize(dir).unwrap()
}

/// The home folder the window runs with, beside the library.
fn home(root: &Path) -> PathBuf {
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    home
}

/// The window on a library of one gallery (keyed with `key`), opened and settled.
fn open<'a>(
    cx: &'a mut TestAppContext,
    d: &tempfile::TempDir,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = common::library(d.path(), key, &[("alpha", 3)]);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap().to_string())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k.to_string()));
    }
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (view, cx) = start(cx, env(&home(d.path()), &vars));
    frame(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

/// `path` handed over as a later launch hands it: a `file://` line through `receive`.
fn launch(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, path: &Path) {
    let url = url::Url::from_file_path(path).unwrap().to_string();
    let a = mezzotint_app::send::parse_args(&[url]);
    assert_eq!(a.open.as_deref(), Some(path));
    view.update_in(cx, |app, window, cx| app.receive(a, window, cx));
    frame(cx);
}

fn loose(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<Entity<LooseViewer>> {
    view.read_with(cx, |a, _| a.loose.clone())
}

fn shown(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<LooseViewer> {
    loose(view, cx).expect("the plain viewer is open")
}

/// The file on screen's name and "i of n", as the bar draws them.
fn at(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> (String, String) {
    let l = shown(view, cx);
    l.read_with(cx, |l, _| {
        let (i, n) = l.place();
        let name = l.path().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        (name, format!("{} of {n}", i + 1))
    })
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    frame(cx);
}

/// Every text the last frame painted.
fn painted(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn drawn(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_string()).is_some())
}

#[gpui_kit::test]
fn opens_at_the_picture_with_its_count(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    launch(&view, cx, &dir.join("b.png"));
    assert_eq!(
        at(&view, cx),
        ("b.png".into(), "2 of 3".into()),
        "the text file isn't listed"
    );
    let l = shown(&view, cx);
    assert_eq!(l.read_with(cx, |l, _| l.shown()), Some(true), "the picture is drawn");
    assert!(drawn(cx, "loose-viewer") && drawn(cx, "loose-count"));
    let label = cx.update(|window, _| window.find("loose-count").label().map(str::to_string));
    assert_eq!(label.as_deref(), Some("2 of 3"), "the count is read out");
    // and its neighbours are read ahead, once it is drawn
    assert_eq!(l.read_with(cx, |l, _| l.held()), 3);
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Galleries,
        "the screen waits under it"
    );
}

#[gpui_kit::test]
fn steps_through_the_folder_and_stops_at_the_ends(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    launch(&view, cx, &dir.join("b.png"));
    press(cx, "right");
    assert_eq!(at(&view, cx).1, "3 of 3");
    press(cx, "right");
    assert_eq!(at(&view, cx).1, "3 of 3", "no wrap past the last");
    press(cx, "home");
    assert_eq!(at(&view, cx), ("a.png".into(), "1 of 3".into()));
    press(cx, "left");
    assert_eq!(at(&view, cx).1, "1 of 3", "no wrap before the first");
    press(cx, "end");
    assert_eq!(at(&view, cx).1, "3 of 3");
    press(cx, "left");
    assert_eq!(at(&view, cx), ("b.png".into(), "2 of 3".into()));
    // the bar's buttons step as the keys do
    cx.update(|window, cx| window.click("loose-next", cx));
    frame(cx);
    assert_eq!(at(&view, cx).1, "3 of 3");
    cx.update(|window, cx| window.click("loose-prev", cx));
    frame(cx);
    assert_eq!(at(&view, cx).1, "2 of 3");
    // it holds the picture on screen and one each side, never more
    assert!(shown(&view, cx).read_with(cx, |l, _| l.held()) <= 3);
}

#[gpui_kit::test]
fn zoom_toggles_fit_and_actual(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    launch(&view, cx, &dir.join("a.png"));
    let l = shown(&view, cx);
    assert_eq!(l.read_with(cx, |l, _| l.fit()), Fit::Fit);
    assert!(
        l.read_with(cx, |l, _| l.scale()) > 1.0,
        "a small picture fitted to the window"
    );
    press(cx, "f");
    assert_eq!(l.read_with(cx, |l, _| l.fit()), Fit::Actual);
    assert!(
        (l.read_with(cx, |l, _| l.scale()) - 1.0).abs() < f32::EPSILON,
        "its own size"
    );
    cx.update(|window, cx| window.click("loose-zoom", cx));
    frame(cx);
    assert_eq!(l.read_with(cx, |l, _| l.fit()), Fit::Fit, "the button switches back");
}

#[gpui_kit::test]
fn unreadable_picture_says_so_and_steps_on(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    std::fs::write(dir.join("b.png"), b"this is not a png").unwrap();
    let (view, cx) = open(cx, &d, None);
    launch(&view, cx, &dir.join("b.png"));
    let l = shown(&view, cx);
    assert_eq!(l.read_with(cx, |l, _| l.shown()), Some(false));
    assert!(drawn(cx, "loose-problem"));
    let text = painted(cx);
    assert!(text.contains(mezzotint_app::loose_viewer::CANT_SHOW), "{text}");
    press(cx, "right");
    assert_eq!(at(&view, cx).1, "3 of 3", "the steps still work");
    assert_eq!(l.read_with(cx, |l, _| l.shown()), Some(true));
    assert!(!drawn(cx, "loose-problem"));
}

/// Every file under `root`: its bytes and modified time.
fn tree(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            let meta = std::fs::symlink_metadata(&p).unwrap();
            if meta.is_dir() {
                todo.push(p);
            } else if meta.is_file() {
                out.insert(p.clone(), (std::fs::read(&p).unwrap(), meta.modified().unwrap()));
            }
        }
    }
    out
}

/// Open, steps, zoom and close change no file anywhere: not the library (no thumbnail, `seen.json` or
/// `places.json`), not the config folder's `recent-libraries.json`, not the folder looked at.
#[gpui_kit::test]
fn writes_nothing_in_the_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    // a hand-off brings the window forward, and the window's first activation touches the index's -shm and -wal
    // files whatever arrived (the plain viewer opened directly, with no activation, writes nothing): it comes
    // forward first, and that and the open's own background work settle before the files are taken
    cx.update(|window, _| window.activate_window());
    let mut before = tree(d.path());
    for _ in 0..20 {
        frame(cx);
        let now = tree(d.path());
        if now == before {
            break;
        }
        before = now;
    }
    assert!(
        before.keys().any(|p| p.ends_with("recent-libraries.json")),
        "the recents file is among those watched"
    );
    launch(&view, cx, &dir.join("a.png"));
    for keys in ["right", "right", "f", "home", "end", "f"] {
        press(cx, keys);
    }
    press(cx, "escape");
    assert!(loose(&view, cx).is_none(), "Esc closes it");
    let after = tree(d.path());
    let changed: Vec<&PathBuf> = after
        .iter()
        .filter(|(p, v)| before.get(*p) != Some(*v))
        .map(|(p, _)| p)
        .chain(before.keys().filter(|p| !after.contains_key(*p)))
        .collect();
    assert!(changed.is_empty(), "written: {changed:?}");
}

#[gpui_kit::test]
fn import_this_folder_plans_import(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    launch(&view, cx, &dir.join("a.png"));
    assert!(drawn(cx, "loose-import") && !drawn(cx, "loose-no-library"));
    cx.update(|window, cx| window.click("loose-import", cx));
    frame(cx);
    assert!(loose(&view, cx).is_none(), "the viewer closes");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Import);
    let import = view.read_with(cx, |a, _| a.import.clone()).expect("Import's screen");
    let titles = import.read_with(cx, |v, _| v.plan.iter().map(|p| p.title.clone()).collect::<Vec<_>>());
    assert_eq!(titles, vec!["pictures".to_string()], "the picture's folder, planned");
    assert!(
        import.read_with(cx, |v, _| v.progress.is_none()),
        "nothing is copied until Import is pressed"
    );
    assert!(drawn(cx, "import-start"));
    // and by its key-less registry row, from the viewer
    launch(&view, cx, &dir.join("b.png"));
    let ran = cx.update(|window, cx| actions::run("loose.import", window, cx));
    frame(cx);
    assert!(ran && loose(&view, cx).is_none());
}

/// With no library open (the start screen) or a locked one, the bar says why in place of the button, and the
/// registry row isn't handled.
#[gpui_kit::test]
fn import_needs_an_open_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, vcx) = start(cx, env(&home(d.path()), &[]));
    frame(vcx);
    assert!(matches!(view.read_with(vcx, |a, _| a.screen.clone()), Screen::Start(_)));
    launch(&view, vcx, &dir.join("a.png"));
    assert!(drawn(vcx, "loose-no-library") && !drawn(vcx, "loose-import"));
    let text = painted(vcx);
    assert!(text.contains(mezzotint_app::loose_viewer::NO_LIBRARY), "{text}");
    assert!(!vcx.update(|window, cx| actions::run("loose.import", window, cx)));
    assert!(loose(&view, vcx).is_some(), "it stays open");
}

#[gpui_kit::test]
fn import_needs_an_unlocked_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, Some(K1));
    view.update(cx, MezzotintApp::lock);
    frame(cx);
    launch(&view, cx, &dir.join("a.png"));
    assert!(drawn(cx, "loose-no-library") && !drawn(cx, "loose-import"));
    assert!(!cx.update(|window, cx| actions::run("loose.import", window, cx)));
}

/// A lock (a full close of the library) and the panic key each take the viewer; a closed window too
/// (background.rs's `detach_lets_go`).
#[gpui_kit::test]
fn closed_by_lock_panic_and_close(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, Some(K1));
    launch(&view, cx, &dir.join("a.png"));
    let held = shown(&view, cx).downgrade();
    view.update(cx, MezzotintApp::lock);
    frame(cx);
    assert!(loose(&view, cx).is_none(), "the lock takes it");
    assert!(held.upgrade().is_none(), "let go");
    // the panic key, with it showing
    launch(&view, cx, &dir.join("a.png"));
    assert!(loose(&view, cx).is_some(), "it opens while locked");
    cx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
    frame(cx);
    assert!(loose(&view, cx).is_none(), "the panic key takes it");
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(loose(&view, cx).is_none(), "and it doesn't come back with the cover");
}

/// A picture waiting behind quick-hide's cover, or showing when the panic key is pressed, is never kept.
#[gpui_kit::test]
fn panic_drops_waiting_and_showing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    launch(&view, cx, &dir.join("a.png"));
    assert!(
        view.read_with(cx, |a, _| a.inbox.open.is_some()),
        "waiting behind the cover"
    );
    cx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
    frame(cx);
    assert!(
        view.read_with(cx, |a, _| a.inbox.open.is_none()),
        "the panic key drops it"
    );
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(loose(&view, cx).is_none(), "nothing opens as the cover comes down");
}

/// Quick-hide's cover hides it, and it is there again as the cover comes down.
#[gpui_kit::test]
fn covered_by_quick_hide(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    launch(&view, cx, &dir.join("b.png"));
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(
        !drawn(cx, "loose-viewer") && !drawn(cx, "loose-count"),
        "nothing of it under the cover"
    );
    assert!(loose(&view, cx).is_some(), "kept underneath");
    view.update(cx, MezzotintApp::toggle_hidden);
    frame(cx);
    assert!(drawn(cx, "loose-viewer"));
    assert_eq!(at(&view, cx).1, "2 of 3");
    // its keys still work: the keyboard is back in it
    press(cx, "right");
    assert_eq!(at(&view, cx).1, "3 of 3");
}

#[gpui_kit::test]
fn title_never_names_the_file(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    std::fs::rename(dir.join("b.png"), dir.join("SecretHoliday.png")).unwrap();
    let (view, cx) = open(cx, &d, None);
    launch(&view, cx, &dir.join("SecretHoliday.png"));
    assert_eq!(at(&view, cx).0, "SecretHoliday.png", "named in the window");
    for keys in ["left", "right", "f"] {
        press(cx, keys);
        cx.update(|window, _| assert!(!window.window_title().contains("Secret")));
    }
}

/// The folder is listed off the UI thread: a frame draws the picture asked for before its folder is read, and the
/// count follows once it is.
#[gpui_kit::test]
fn listing_off_ui_thread(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    let url = url::Url::from_file_path(dir.join("c.png")).unwrap().to_string();
    let a = mezzotint_app::send::parse_args(&[url]);
    view.update_in(cx, |app, window, cx| app.receive(a, window, cx));
    // one frame, no background work let run: the viewer is up, its folder not read yet
    cx.update(TestWindowExt::render_frame);
    let l = shown(&view, cx);
    assert!(
        !l.read_with(cx, |l, _| l.listed()),
        "the listing hasn't run on the UI thread"
    );
    assert!(drawn(cx, "loose-viewer") && !drawn(cx, "loose-count"));
    frame(cx);
    assert!(l.read_with(cx, |l, _| l.listed()));
    assert_eq!(at(&view, cx).1, "3 of 3");
}

/// Opened over a go-through pass with a mark, the pass waits underneath as it was; closing comes back to it, and
/// **Import this folder** is a move elsewhere the pass's card asks about first.
#[gpui_kit::test]
fn pass_stays_under_it(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    let alpha = view.read_with(cx, |a, cx| a.galleries.as_ref().unwrap().read(cx).list[0].name.clone());
    view.update(cx, |a, cx| a.go(Screen::Gallery(alpha), cx));
    frame(cx);
    for id in ["pictures.go_through", "viewer.set_aside"] {
        let ran = cx.update(|window, cx| {
            window.render_frame(cx);
            actions::run(id, window, cx)
        });
        assert!(ran, "{id}");
        frame(cx);
    }
    let marked = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |a, cx| {
            a.viewer
                .as_ref()
                .and_then(|v| v.read(cx).pass.as_ref().map(mezzotint_app::going_through::Pass::any))
        })
    };
    assert_eq!(marked(&view, cx), Some(true), "a pass with a mark");
    launch(&view, cx, &dir.join("a.png"));
    assert!(loose(&view, cx).is_some());
    press(cx, "right");
    press(cx, "escape");
    assert!(loose(&view, cx).is_none());
    assert_eq!(marked(&view, cx), Some(true), "the pass is as it was");
    let card = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |a, cx| a.viewer.as_ref().is_some_and(|v| v.read(cx).pass_card))
    };
    assert!(!card(&view, cx), "and its card unasked");
    // Import this folder: the card asks before anything leaves the pass, and the plain viewer waits under it
    launch(&view, cx, &dir.join("a.png"));
    cx.update(|window, cx| window.click("loose-import", cx));
    frame(cx);
    assert!(card(&view, cx), "the pass's card comes up");
    assert!(!drawn(cx, "loose-viewer"), "drawn over by nothing: the card shows");
    assert!(loose(&view, cx).is_some(), "the request isn't lost");
    assert!(matches!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Gallery(_)
    ));
    assert_eq!(marked(&view, cx), Some(true));
    // Keep going: the card goes, the plain viewer is back, and asking again asks again
    cx.update(|window, cx| window.click("pass-keep-going", cx));
    frame(cx);
    assert!(!card(&view, cx) && drawn(cx, "loose-viewer"));
    assert_eq!(at(&view, cx).0, "a.png", "where it was");
    // the pass settled (Forget the changes), Import this folder goes on to Import
    let v = view.read_with(cx, |a, _| a.viewer.clone()).unwrap();
    v.update(cx, mezzotint_app::viewer::Viewer::pass_forget);
    frame(cx);
    assert!(drawn(cx, "loose-viewer"));
    cx.update(|window, cx| window.click("loose-import", cx));
    frame(cx);
    assert!(loose(&view, cx).is_none());
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Import);
}

/// A slideshow playing under it stops as it opens: nothing moves on (or is marked seen) behind the plain viewer.
#[gpui_kit::test]
fn pauses_a_slideshow_under_it(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    let alpha = view.read_with(cx, |a, cx| a.galleries.as_ref().unwrap().read(cx).list[0].name.clone());
    view.update(cx, |a, cx| a.go(Screen::Gallery(alpha), cx));
    frame(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frame(cx);
    let v = view.read_with(cx, |a, _| a.viewer.clone()).expect("the viewer");
    v.update(cx, |v, cx| v.set_playing(true, cx));
    frame(cx);
    assert!(v.read_with(cx, |v, _| v.playing), "playing");
    launch(&view, cx, &dir.join("a.png"));
    assert!(!v.read_with(cx, |v, _| v.playing), "stopped as the plain viewer opens");
    let at = v.read_with(cx, |v, _| v.index);
    cx.executor().advance_clock(std::time::Duration::from_secs(60));
    frame(cx);
    assert_eq!(v.read_with(cx, |v, _| v.index), at, "no tick moved it on");
}

/// A Lock key the owner bound works over the plain viewer, which the lock then takes.
#[gpui_kit::test]
fn bound_lock_key_works_over_it(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, Some(K1));
    cx.update(|_, cx| {
        cx.bind_keys([gpui_kit::KeyBinding::new("ctrl-alt-l", actions::LockNow, None)]);
    });
    launch(&view, cx, &dir.join("a.png"));
    press(cx, "ctrl-alt-l");
    assert!(
        view.read_with(cx, |a, _| a.library.is_none()
            && matches!(a.screen, Screen::KeyNeeded { after_lock: true, .. })),
        "locked"
    );
    assert!(loose(&view, cx).is_none(), "and the plain viewer went with it");
}

/// While a conversion runs (the Converting screen), the bar says to open a library in place of the button.
#[gpui_kit::test]
fn import_needs_no_conversion(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let data = crate::convert::half_converted(d.path());
    crate::convert::keychain(cx);
    let (view, cx) = start(cx, env(&home(d.path()), &[("DATA_DIR", data.to_str().unwrap())]));
    frame(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Converting);
    launch(&view, cx, &dir.join("a.png"));
    assert!(drawn(cx, "loose-no-library") && !drawn(cx, "loose-import"));
    assert!(!cx.update(|window, cx| actions::run("loose.import", window, cx)));
}

/// The panic key on a plain library (no lock step) still takes the plain viewer showing.
#[gpui_kit::test]
fn panic_on_a_plain_library_takes_it(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let dir = folder(d.path());
    let (view, cx) = open(cx, &d, None);
    launch(&view, cx, &dir.join("a.png"));
    let held = shown(&view, cx).downgrade();
    cx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
    frame(cx);
    assert!(
        view.read_with(cx, |a, _| a.library.is_some()),
        "a plain library stays open"
    );
    assert!(loose(&view, cx).is_none(), "the panic key takes it");
    assert!(held.upgrade().is_none(), "let go");
}
