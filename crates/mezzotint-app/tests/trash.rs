//! The Trash screen (restore one, restore all, and undo them), the 30-day purge after an open, what a lock takes
//! with it, and the edit path around them: one edit at a time, the toast's Undo, the viewer's set-aside and menu.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, OperatingSystem, TestAppContext, VisualTestContext};
use mezzotint_app::actions;
use mezzotint_app::app::{MezzotintApp, PURGE_AFTER, Screen};
use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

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
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, _| texts(window).iter().map(|t| t.text().to_string()).collect())
}

fn now_ms() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap()
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> std::sync::Arc<OpenLibrary> {
    view.read_with(cx, |a, _| a.library.clone()).unwrap()
}

/// The first `n` pictures of `gallery`, as an edit's items.
fn pictures(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, gallery: &str, n: usize) -> Vec<(String, String)> {
    let lib = lib(view, cx);
    lib.pictures(gallery)
        .unwrap()
        .into_iter()
        .take(n)
        .map(|p| (gallery.to_string(), p.file))
        .collect()
}

fn edit(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, e: Edit) {
    view.update(cx, |a, cx| a.apply_edit(e, cx));
    frames(cx);
}

fn aside(data: &Path, (g, f): &(String, String)) -> bool {
    data.join("images").join(g).join(format!("{f}.deleted")).is_file()
}

fn trash_counts(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> (usize, usize) {
    let trash = view.read_with(cx, |a, _| a.trash.clone()).expect("the Trash screen");
    trash.read_with(cx, |t, _| {
        let l = t.list.as_ref().expect("read");
        (l.galleries.len(), l.pictures.len())
    })
}

#[gpui_kit::test]
fn trash_lists_and_restores(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let pic = pictures(&view, cx, "alpha", 1).remove(0);
    edit(&view, cx, Edit::SetAside(vec![pic.clone()]));
    edit(&view, cx, Edit::TrashGalleries(vec!["beta".into()]));
    assert!(aside(&data, &pic) && !data.join("images/beta").exists());

    let k = secondary("4", cx);
    keys(cx, &k);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Trash);
    assert_eq!(trash_counts(&view, cx), (1, 1));
    let texts = painted(cx);
    assert!(texts.iter().any(|t| t == "beta"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "alpha"), "the picture's gallery");
    assert_eq!(
        texts.iter().filter(|t| t.ends_with("Removed in 30 days")).count(),
        2,
        "{texts:?}"
    );

    // the gallery row's Restore, then the picture's (now the first row)
    click(cx, ("trash-restore", 0usize));
    assert!(data.join("images/beta").is_dir(), "the gallery is back");
    assert_eq!(trash_counts(&view, cx), (0, 1));
    click(cx, ("trash-restore", 0usize));
    assert!(!aside(&data, &pic), "the picture is back");
    assert_eq!(trash_counts(&view, cx), (0, 0));
    cx.update(|window, _| assert!(window.try_find("empty-trash").is_some(), "Nothing set aside."));
    // the empty Trash says what fills it, and that the 30 days end for good
    assert!(
        painted(cx).iter().any(|t| t.contains("deleted for good")),
        "{:?}",
        painted(cx)
    );

    let z = secondary("z", cx);
    keys(cx, &z);
    assert!(aside(&data, &pic), "undoing the restore sets it aside again");
    assert_eq!(trash_counts(&view, cx), (0, 1), "the list follows");
}

#[gpui_kit::test]
fn restore_all(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let pics = pictures(&view, cx, "alpha", 2);
    edit(&view, cx, Edit::SetAside(pics.clone()));
    edit(&view, cx, Edit::TrashGalleries(vec!["beta".into()]));
    view.update(cx, |a, cx| a.go(Screen::Trash, cx));
    frames(cx);
    assert_eq!(trash_counts(&view, cx), (1, 2));

    click(cx, "trash-restore-all");
    assert_eq!(trash_counts(&view, cx), (0, 0), "emptied");
    assert!(pics.iter().all(|p| !aside(&data, p)) && data.join("images/beta").is_dir());

    let z = secondary("z", cx);
    keys(cx, &z);
    assert!(
        pics.iter().all(|p| aside(&data, p)),
        "one undo sets all three aside again"
    );
    assert!(!data.join("images/beta").exists());
    assert_eq!(trash_counts(&view, cx), (1, 2));
    assert!(
        view.read_with(cx, |a, _| a.undo.can_redo()),
        "Restore all to make again"
    );
}

#[gpui_kit::test]
fn trash_needs_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
    cx.update(|window, _| assert!(window.try_find("nav-trash").is_none(), "no Trash row"));
    let ids: Vec<&str> = cx.update(|window, cx| actions::available(window, cx).iter().map(|d| d.id).collect());
    assert!(!ids.contains(&"app.go_trash"), "{ids:?}");
    let k = secondary("4", cx);
    keys(cx, &k);
    assert!(matches!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
}

/// Pictures and galleries set aside 31 days and 1 day before now, through the library itself.
struct Aged {
    old_pic: (String, String),
    new_pic: (String, String),
    old_dir: PathBuf,
    new_dir: PathBuf,
}

fn age(data: &Path, key: Option<&str>, galleries: [&str; 3]) -> Aged {
    let key = key.map(|k| Key::parse(k).unwrap());
    let lib = OpenLibrary::open(data.to_path_buf(), &|_: &str| None, key).unwrap();
    lib.sync().unwrap();
    let now = now_ms();
    let [keep, old_g, new_g] = galleries;
    let files: Vec<String> = lib.pictures(keep).unwrap().into_iter().map(|p| p.file).collect();
    lib.set_aside(keep, &files[..1], now - 31 * DAY_MS).unwrap();
    lib.set_aside(keep, &files[1..2], now - DAY_MS).unwrap();
    let old = lib.trash_gallery(old_g, now - 31 * DAY_MS).unwrap();
    let new = lib.trash_gallery(new_g, now - DAY_MS).unwrap();
    let trash = data.join("images/.trash");
    Aged {
        old_pic: (keep.into(), files[0].clone()),
        new_pic: (keep.into(), files[1].clone()),
        old_dir: trash.join(old),
        new_dir: trash.join(new),
    }
}

#[gpui_kit::test]
fn purge_on_open(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 1), ("gamma", 1)]);
    let a = age(&data, None, ["alpha", "beta", "gamma"]);
    assert!(aside(&data, &a.old_pic) && a.old_dir.is_dir());
    let (_view, cx) = open(cx, &data, d.path());
    assert!(aside(&data, &a.old_pic), "not before PURGE_AFTER");
    cx.executor().advance_clock(PURGE_AFTER);
    frames(cx);
    assert!(!aside(&data, &a.old_pic), "31 days: gone");
    assert!(!a.old_dir.exists(), "31 days: gone");
    assert!(aside(&data, &a.new_pic), "1 day: stays");
    assert!(a.new_dir.is_dir(), "1 day: stays");
}

#[gpui_kit::test]
fn purge_stops_on_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 3), ("beta", 1), ("gamma", 1)]);
    let folder = |title: &str| {
        let k = Key::parse(K1).unwrap();
        k.name_hmac(title.as_bytes())[..10].to_string()
    };
    let (alpha, beta, gamma) = (folder("alpha"), folder("beta"), folder("gamma"));
    let a = age(&data, Some(K1), [&alpha, &beta, &gamma]);
    assert!(aside(&data, &a.old_pic) && a.old_dir.is_dir());
    let vars = env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]);
    let (view, cx) = start(cx, vars);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    // the purge waits PURGE_AFTER after the first sync; the lock comes first
    view.update(cx, MezzotintApp::lock);
    cx.executor().advance_clock(PURGE_AFTER * 2);
    frames(cx);
    let retiring = view.read_with(cx, |app, _| app.retiring());
    drop(retiring.settle());
    assert!(
        aside(&data, &a.old_pic),
        "the lock stopped the purge before it got there"
    );
    assert!(a.old_dir.is_dir());
    assert!(aside(&data, &a.new_pic) && a.new_dir.is_dir());
    // the core's stop is what it honours
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, Some(Key::parse(K1).unwrap())).unwrap();
    assert_eq!(lib.purge(now_ms(), &AtomicBool::new(true)).pictures, 0);
}

#[gpui_kit::test]
fn undo_dropped_on_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let vars = env(d.path(), &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]);
    let (view, cx) = start(cx, vars);
    frames(cx);
    let alpha = lib(&view, cx).galleries().unwrap()[0].name.clone();
    let pic = pictures(&view, cx, &alpha, 1).remove(0);
    edit(&view, cx, Edit::SetAside(vec![pic.clone()]));
    assert!(aside(&data, &pic));
    view.update(cx, MezzotintApp::lock);
    let retiring = view.read_with(cx, |app, _| app.retiring());
    drop(retiring.settle());
    frames(cx);
    view.update_in(cx, |app, window, cx| {
        app.key_input()
            .update(cx, |i, cx| i.set_value(K1.to_string(), window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "unlocked");
    assert!(
        !view.read_with(cx, |a, _| a.undo.can_undo()),
        "the stacks went with the lock"
    );
    let z = secondary("z", cx);
    keys(cx, &z);
    assert!(aside(&data, &pic), "the picture stays aside");
}

/// A gallery's picture grid, listed, with the viewer open on its first picture.
fn viewer(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
    gallery: &str,
) -> Entity<mezzotint_app::viewer::Viewer> {
    view.update(cx, |a, cx| a.go(Screen::Gallery(gallery.into()), cx));
    frames(cx);
    click(cx, ("picture-tile", 0usize));
    view.read_with(cx, |a, _| a.viewer.clone()).expect("the viewer opened")
}

#[gpui_kit::test]
fn toast_undo_only_its_own_edit(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let pics = pictures(&view, cx, "alpha", 3);
    edit(&view, cx, Edit::SetAside(pics[..2].to_vec()));
    cx.update(|window, _| assert!(window.try_find("toast-undo").is_some(), "Undo on the set-aside's toast"));
    // a star, recorded without a toast, is now on top of the stack
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    grid.update(cx, |g, cx| g.set_star("alpha", &pics[2].1, true, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.toast.is_some()), "the toast is still up");
    cx.update(|window, _| assert!(window.try_find("toast-undo").is_none(), "its Undo would undo the star"));
    assert!(pics[..2].iter().all(|p| aside(&data, p)));
}

#[gpui_kit::test]
fn edits_wait_their_turn(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let pics = pictures(&view, cx, "alpha", 2);
    view.update(cx, |a, cx| {
        a.apply_edit(Edit::SetAside(vec![pics[0].clone()]), cx);
        // asked for while the first runs
        a.apply_edit(Edit::SetAside(vec![pics[1].clone()]), cx);
        a.apply_edit(Edit::TrashGalleries(vec!["beta".into()]), cx);
    });
    frames(cx);
    assert!(pics.iter().all(|p| aside(&data, p)) && !data.join("images/beta").exists());
    assert!(!view.read_with(cx, |a, _| a.undo.busy));
    let z = secondary("z", cx);
    for _ in 0..3 {
        keys(cx, &z);
    }
    assert!(
        pics.iter().all(|p| !aside(&data, p)) && data.join("images/beta").is_dir(),
        "three entries"
    );
}

#[gpui_kit::test]
fn galleries_refresh_mid_load_runs_after(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    // a gallery only a sync finds
    let images = data.join("images");
    std::fs::create_dir(images.join("omega")).unwrap();
    for e in std::fs::read_dir(images.join("alpha")).unwrap().flatten() {
        std::fs::copy(e.path(), images.join("omega").join(e.file_name())).unwrap();
    }
    let grid = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    grid.update(cx, |g, cx| {
        g.refresh(false, cx);
        g.refresh(true, cx);
    });
    frames(cx);
    let names: Vec<String> = grid.read_with(cx, |g, _| g.list.iter().map(|s| s.name.clone()).collect());
    assert!(
        names.contains(&"omega".to_string()),
        "the sync asked for mid-load ran: {names:?}"
    );
}

#[gpui_kit::test]
fn viewer_keeps_a_picture_that_didnt_move(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let pics = pictures(&view, cx, "alpha", 3);
    let v = viewer(&view, cx, "alpha");
    let count = |cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.items.len());
    assert_eq!(count(cx), 3);
    let first = v.read_with(cx, |v, _| v.items[0].1.file.clone());
    std::fs::remove_file(data.join("images/alpha").join(&first)).unwrap();
    keys(cx, "delete");
    assert_eq!(count(cx), 3, "nothing was set aside: it stays");
    keys(cx, "right");
    keys(cx, "delete");
    assert_eq!(count(cx), 2, "set aside: it leaves");
    assert_eq!(pics.iter().filter(|p| aside(&data, p)).count(), 1);
}

#[gpui_kit::test]
fn viewer_menu_from_the_keys(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let v = viewer(&view, cx, "alpha");
    keys(cx, "shift-f10");
    assert!(v.read_with(cx, |v, _| v.menu.is_some()), "Shift+F10 opens it");
    keys(cx, "down");
    assert_eq!(v.read_with(cx, |v, _| v.menu_row), 1);
    // the second row is Picture details
    assert_eq!(actions::VIEWER_MENU[1], "viewer.details");
    keys(cx, "enter");
    assert!(
        v.read_with(cx, |v, _| v.menu.is_none() && v.details),
        "Enter ran the row"
    );
    let focused = v.read_with(cx, |v, _| v.focus.clone());
    cx.update(|window, _| assert!(focused.is_focused(window), "the viewer has the keyboard again"));
    keys(cx, "shift-f10");
    keys(cx, "escape");
    assert!(v.read_with(cx, |v, _| v.menu.is_none()), "Esc closes it");
    cx.update(|window, _| assert!(focused.is_focused(window)));
}

#[gpui_kit::test]
fn trashing_a_gallery_stops_its_night_retry(cx: &mut TestAppContext) {
    use mezzotint_core::download::fetch::RETRY_DELAY_MS;
    RETRY_DELAY_MS.store(10, std::sync::atomic::Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    std::fs::write(
        data.join("test-downloads.json"),
        r#"{"pageDelayMs":0,"imageDelayMs":0}"#,
    )
    .unwrap();
    let vars = env(
        d.path(),
        &[
            ("DATA_DIR", data.to_str().unwrap()),
            ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
        ],
    );
    let (view, cx) = start(cx, vars);
    frames(cx);
    let dl = view
        .read_with(cx, |a, _| a.downloads.clone())
        .expect("the engine started");
    // a download that waits for its night retry (every picture is only a thumbnail for now)
    dl.add(&[site.url("/w/x")]);
    assert!(dl.wait_idle(std::time::Duration::from_secs(20)));
    let job = dl.snapshot().into_iter().next().unwrap();
    assert!(job.retry_at.is_some());
    let name = dl.job(&job.id).unwrap().name.unwrap();
    std::fs::create_dir_all(data.join("images").join(&name)).unwrap();
    edit(&view, cx, Edit::TrashGalleries(vec![name]));
    let job = dl.snapshot().into_iter().find(|j| j.id == job.id).unwrap();
    assert_eq!(job.retry_at, None, "no night retry into a folder in the Trash");
    drop(rt);
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
        .unwrap_or_default()
}

/// Undoing a gallery's restore while a download writes to it leaves the gallery where it is (the download would make
/// the folder again, splitting it); the toast says why and the entry stays to try again.
#[gpui_kit::test]
fn undo_never_trashes_a_gallery_in_download(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1), ("beta", 1)]);
    let entry = {
        let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
        lib.sync().unwrap();
        lib.trash_gallery("alpha", now_ms()).unwrap()
    };
    // a download waiting on its confirm writes to alpha when it goes on
    std::fs::create_dir_all(data.join("stillroom/jobs")).unwrap();
    let job = serde_json::json!({
        "id": "j1", "url": "https://example.org/g/1", "selector": "", "slideshowSelector": "",
        "name": "alpha", "status": "stopped", "error": null, "stated": null, "confirm": "ask", "items": [],
        "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "2026-01-01T00:00:00.000Z"
    });
    std::fs::write(data.join("stillroom/jobs/j1.json"), job.to_string()).unwrap();
    let (view, cx) = open(cx, &data, d.path());
    edit(&view, cx, Edit::RestoreGalleries(vec![entry]));
    assert!(data.join("images/alpha").is_dir(), "restored");
    let in_use = view.read_with(cx, |a, _| a.downloads.as_ref().unwrap().galleries_in_use());
    assert!(in_use.contains("alpha"), "{in_use:?}");

    let z = secondary("z", cx);
    keys(cx, &z);
    assert!(
        data.join("images/alpha").is_dir(),
        "never moved while a download writes to it"
    );
    assert_eq!(
        toast(&view, cx),
        "Nothing to undo: a download is writing to that gallery"
    );
    assert!(
        view.read_with(cx, |a, _| a.undo.can_undo()),
        "the entry stays, to try again"
    );
}

/// A restore that moved nothing (a live copy is back in its place) says so, rather than "Restore 1 picture".
#[gpui_kit::test]
fn toast_says_when_nothing_moved(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let pic = pictures(&view, cx, "alpha", 1).remove(0);
    edit(&view, cx, Edit::SetAside(vec![pic.clone()]));
    let dir = data.join("images").join(&pic.0);
    std::fs::copy(dir.join(format!("{}.deleted", pic.1)), dir.join(&pic.1)).unwrap();
    edit(&view, cx, Edit::Restore(vec![pic.clone()]));
    assert_eq!(
        toast(&view, cx),
        "Nothing changed: a picture of that name is back in its place, so it stays in the Trash"
    );
    // set aside twice: the second finds nothing
    std::fs::remove_file(dir.join(format!("{}.deleted", pic.1))).unwrap();
    edit(&view, cx, Edit::SetAside(vec![pic.clone()]));
    edit(&view, cx, Edit::SetAside(vec![pic]));
    assert_eq!(toast(&view, cx), "Nothing changed: it is no longer there");
}

/// The purge running with the Trash screen open takes its rows away, so none is left to restore.
#[gpui_kit::test]
fn purge_refreshes_the_trash_screen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 1), ("gamma", 1)]);
    age(&data, None, ["alpha", "beta", "gamma"]);
    let (view, cx) = open(cx, &data, d.path());
    let k = secondary("4", cx);
    keys(cx, &k);
    assert_eq!(trash_counts(&view, cx), (2, 2));
    cx.executor().advance_clock(PURGE_AFTER);
    frames(cx);
    assert_eq!(trash_counts(&view, cx), (1, 1), "the purged rows are gone");
}

/// Undo pressed while a set-aside runs waits for it, then takes it back.
#[gpui_kit::test]
fn undo_waits_for_the_running_edit(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    let pic = pictures(&view, cx, "alpha", 1).remove(0);
    view.update(cx, |a, cx| {
        a.apply_edit(Edit::SetAside(vec![pic.clone()]), cx);
        assert!(a.undo.busy);
        a.undo_last(cx);
    });
    frames(cx);
    assert!(!aside(&data, &pic), "set aside, then taken back");
    assert!(view.read_with(cx, |a, _| a.undo.can_redo()));
}

/// Scrolling a long Trash keeps only the thumbnails near the view: the rest leave the GPU atlas.
#[gpui_kit::test]
fn trash_thumbnails_are_bounded(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 200)]);
    {
        let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
        lib.sync().unwrap();
        let files: Vec<String> = lib.pictures("alpha").unwrap().into_iter().map(|p| p.file).collect();
        // saved before they go: the Trash shows only saved thumbnails
        for f in &files {
            lib.thumbnail("alpha", f, mezzotint_core::thumbs::Size::Normal).unwrap();
        }
        lib.set_aside("alpha", &files, now_ms()).unwrap();
    }
    let (view, cx) = open(cx, &data, d.path());
    let k = secondary("4", cx);
    keys(cx, &k);
    assert_eq!(trash_counts(&view, cx), (0, 200));
    let trash = view.read_with(cx, |a, _| a.trash.clone()).unwrap();
    let held = trash.read_with(cx, |t, _| t.images_held());
    assert!(held > 0, "the rows in view show theirs");
    // every row comes into view once
    for at in (10..=200).step_by(10) {
        trash.update(cx, |t, _| t.scroll.scroll_to_item(at, gpui_kit::ScrollStrategy::Top));
        frames(cx);
        let held = trash.read_with(cx, |t, _| t.images_held());
        assert!(held < 90, "at row {at}: {held} thumbnails held");
    }
}

/// The Trash with alpha's first picture set aside and beta trashed, on show.
fn trash_with_two<'a>(
    cx: &'a mut TestAppContext,
    key: Option<&str>,
) -> (
    tempfile::TempDir,
    PathBuf,
    Entity<MezzotintApp>,
    &'a mut VisualTestContext,
) {
    trash_with(cx, key, 1)
}

/// The Trash with alpha's first `aside` pictures set aside and beta trashed, on show: rows beta, then the pictures.
fn trash_with<'a>(
    cx: &'a mut TestAppContext,
    key: Option<&str>,
    aside: usize,
) -> (
    tempfile::TempDir,
    PathBuf,
    Entity<MezzotintApp>,
    &'a mut VisualTestContext,
) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), key, &[("alpha", 3), ("beta", 2)]);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap().to_string())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k.to_string()));
    }
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    let lib = lib(&view, cx);
    let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    let alpha = names
        .iter()
        .find(|n| lib.pictures(n).unwrap().len() == 3)
        .unwrap()
        .clone();
    let beta = names.iter().find(|n| **n != alpha).unwrap().clone();
    let pics = pictures(&view, cx, &alpha, aside);
    edit(&view, cx, Edit::SetAside(pics));
    edit(&view, cx, Edit::TrashGalleries(vec![beta]));
    view.update(cx, |a, cx| a.go(Screen::Trash, cx));
    frames(cx);
    assert_eq!(trash_counts(&view, cx), (1, aside));
    (d, data, view, cx)
}

fn asking(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<(usize, usize)> {
    view.read_with(cx, |a, _| {
        a.delete_now_ask.as_ref().map(|p| (p.galleries.len(), p.pictures.len()))
    })
}

/// What is in the Trash on disk: `.trash` entries (any name) and `.deleted` files.
fn trash_on_disk(data: &Path) -> usize {
    let entries = std::fs::read_dir(data.join("images/.trash")).map_or(0, Iterator::count);
    let aside = std::fs::read_dir(data.join("images"))
        .unwrap()
        .flatten()
        .filter_map(|g| std::fs::read_dir(g.path()).ok())
        .flatten()
        .flatten()
        .filter(|f| f.file_name().to_string_lossy().ends_with(".deleted"))
        .count();
    entries + aside
}

/// A row's Delete now… asks first, naming what goes; Esc and Cancel delete nothing (Esc closes only the dialog, the
/// Trash stays), the dialog holds the keyboard meanwhile, and Delete removes that row for good with no undo step
/// and a toast (ADR 0029).
#[gpui_kit::test]
fn delete_now_asks_then_deletes(cx: &mut TestAppContext) {
    let (_d, data, view, cx) = trash_with_two(cx, None);
    let depths = view.read_with(cx, |a, _| a.undo.depths());
    click(cx, ("trash-delete", 0usize));
    assert_eq!(asking(&view, cx), Some((1, 0)), "the gallery row");
    let texts = painted(cx);
    assert!(texts.iter().any(|t| t == "Delete 1 gallery for good?"), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("can't be undone")), "{texts:?}");

    // the dialog has the keyboard: a key bound everywhere waits
    let k = secondary("1", cx);
    keys(cx, &k);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Trash);
    keys(cx, "escape");
    assert_eq!(asking(&view, cx), None, "Esc said no");
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Trash,
        "one Esc, one thing closed"
    );
    assert_eq!(trash_on_disk(&data), 2);

    click(cx, ("trash-delete", 0usize));
    click(cx, "delete-now-cancel");
    assert_eq!(asking(&view, cx), None);
    assert_eq!(trash_on_disk(&data), 2, "Cancel deleted nothing");

    click(cx, ("trash-delete", 0usize));
    click(cx, "delete-now-confirm");
    assert_eq!(asking(&view, cx), None);
    assert_eq!(trash_counts(&view, cx), (0, 1), "the list read again");
    assert_eq!(trash_on_disk(&data), 1, "the gallery entry went, the picture stayed");
    assert_eq!(toast(&view, cx), "Deleted 1 gallery for good");
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), depths, "nothing to undo");
}

/// Empty the Trash… asks about everything listed, and Delete leaves the Trash empty, the picture with its tombstone.
#[gpui_kit::test]
fn empty_the_trash(cx: &mut TestAppContext) {
    let (_d, data, view, cx) = trash_with_two(cx, Some(K1));
    click(cx, "trash-empty");
    assert_eq!(asking(&view, cx), Some((1, 1)));
    assert!(
        painted(cx)
            .iter()
            .any(|t| t == "Delete 1 gallery and 1 picture for good?")
    );
    click(cx, "delete-now-confirm");
    assert_eq!(trash_counts(&view, cx), (0, 0));
    assert_eq!(trash_on_disk(&data), 0);
    assert_eq!(toast(&view, cx), "Deleted 1 gallery and 1 picture for good");
    let lib = lib(&view, cx);
    let purged: usize = lib
        .galleries()
        .unwrap()
        .iter()
        .map(|g| lib.purged(&g.name).unwrap().len())
        .sum();
    assert_eq!(purged, 1, "the picture's tombstone keeps Repair from fetching it");
    // nothing listed: the button waits, and the action isn't offered
    assert!(!view.read_with(cx, |a, _| a.delete_now_ask.is_some()));
    cx.update(|window, cx| assert!(!actions::run("trash.empty", window, cx)));
}

/// Quick-hide's cover, the panic key and a lock close the dialog with nothing deleted.
#[gpui_kit::test]
fn delete_now_closed_by_cover(cx: &mut TestAppContext) {
    let (_d, data, view, cx) = trash_with_two(cx, None);
    click(cx, "trash-empty");
    assert!(asking(&view, cx).is_some());
    view.update(cx, MezzotintApp::cover);
    frames(cx);
    assert_eq!(asking(&view, cx), None);
    assert_eq!(trash_on_disk(&data), 2);
}

#[gpui_kit::test]
fn delete_now_closed_by_panic(cx: &mut TestAppContext) {
    let (_d, data, view, cx) = trash_with_two(cx, None);
    click(cx, ("trash-delete", 1usize));
    assert_eq!(asking(&view, cx), Some((0, 1)), "the picture row");
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::panic::Panic), cx));
    frames(cx);
    assert_eq!(asking(&view, cx), None);
    assert_eq!(trash_on_disk(&data), 2);
}

#[gpui_kit::test]
fn delete_now_closed_by_lock(cx: &mut TestAppContext) {
    let (_d, data, view, cx) = trash_with_two(cx, Some(K1));
    click(cx, "trash-empty");
    assert!(asking(&view, cx).is_some());
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert_eq!(asking(&view, cx), None);
    assert!(view.read_with(cx, |a, _| a.library.is_none()));
    assert_eq!(trash_on_disk(&data), 2);
}

/// How many Trash entries are ticked now (none when the screen is gone).
fn ticked(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> usize {
    let trash = view.read_with(cx, |a, _| a.trash.clone());
    trash.map_or(0, |t| t.read_with(cx, |t, _| t.picked.len()))
}

/// The entries the Trash lists now: the galleries' folders and the pictures' files.
fn listed(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> (Vec<String>, Vec<String>) {
    let trash = view.read_with(cx, |a, _| a.trash.clone()).unwrap();
    trash.read_with(cx, |t, _| {
        let l = t.list.as_ref().unwrap();
        (
            l.galleries.iter().map(|g| g.dir.clone()).collect(),
            l.pictures.iter().map(|p| p.file.clone()).collect(),
        )
    })
}

/// Ticking the gallery and the second picture puts the picking bar up; its Restore brings back exactly those, as one
/// undo step, and the toolbar is the Trash's own again.
#[gpui_kit::test]
fn ticked_restore_is_one_undo(cx: &mut TestAppContext) {
    let (_d, data, view, cx) = trash_with(cx, None, 2);
    let (_, files) = listed(&view, cx);
    cx.update(|window, _| assert!(window.try_find("trash-restore-picked").is_none(), "nothing ticked yet"));
    click(cx, ("trash-tick", 0usize));
    click(cx, ("trash-tick", 2usize));
    assert_eq!(ticked(&view, cx), 2);
    assert!(painted(cx).iter().any(|t| t == "2 selected"), "{:?}", painted(cx));
    cx.update(|window, _| {
        assert!(
            window.try_find("trash-restore-all").is_none(),
            "the picking bar instead"
        );
    });

    let depth = view.read_with(cx, |a, _| a.undo.depths());
    click(cx, "trash-restore-picked");
    assert_eq!(trash_counts(&view, cx), (0, 1), "the gallery and one picture came back");
    assert_eq!(
        listed(&view, cx).1,
        vec![files[0].clone()],
        "the unticked picture stays"
    );
    assert_eq!(ticked(&view, cx), 0, "what came back is no longer ticked");
    cx.update(|window, _| {
        assert!(
            window.try_find("trash-restore-all").is_some(),
            "the Trash's own toolbar"
        );
    });
    assert_eq!(
        view.read_with(cx, |a, _| a.undo.depths()).0,
        depth.0 + 1,
        "one undo step"
    );

    let z = secondary("z", cx);
    keys(cx, &z);
    assert_eq!(trash_counts(&view, cx), (1, 2), "one undo puts both back in the Trash");
    assert_eq!(trash_on_disk(&data), 3);
}

/// Delete now… on the ticks asks about exactly those; Esc and Cancel delete nothing and keep the ticks; Delete
/// removes them for good with no undo step, the unticked entry staying.
#[gpui_kit::test]
fn ticked_delete_now_asks_then_deletes(cx: &mut TestAppContext) {
    let (_d, data, view, cx) = trash_with(cx, None, 2);
    let (_, files) = listed(&view, cx);
    let depths = view.read_with(cx, |a, _| a.undo.depths());
    click(cx, ("trash-tick", 0usize));
    click(cx, ("trash-tick", 2usize));
    click(cx, "trash-delete-picked");
    assert_eq!(asking(&view, cx), Some((1, 1)), "the ticked gallery and picture");
    assert!(
        painted(cx)
            .iter()
            .any(|t| t == "Delete 1 gallery and 1 picture for good?")
    );
    keys(cx, "escape");
    assert_eq!(asking(&view, cx), None, "Esc said no");
    assert_eq!(ticked(&view, cx), 2, "Esc closed only the dialog");
    assert_eq!(trash_on_disk(&data), 3);

    click(cx, "trash-delete-picked");
    click(cx, "delete-now-cancel");
    assert_eq!(asking(&view, cx), None);
    assert_eq!(trash_on_disk(&data), 3, "Cancel deleted nothing");

    click(cx, "trash-delete-picked");
    click(cx, "delete-now-confirm");
    assert_eq!(trash_counts(&view, cx), (0, 1));
    assert_eq!(
        listed(&view, cx).1,
        vec![files[0].clone()],
        "the unticked picture stays"
    );
    assert_eq!(trash_on_disk(&data), 1);
    assert_eq!(ticked(&view, cx), 0, "what went is no longer ticked");
    assert_eq!(toast(&view, cx), "Deleted 1 gallery and 1 picture for good");
    assert_eq!(view.read_with(cx, |a, _| a.undo.depths()), depths, "nothing to undo");
}

/// Ticks follow the entries, not the rows: restoring the ticked gallery from its own row leaves the ticked picture
/// ticked though it moved up a row, and the gallery's tick goes with it.
#[gpui_kit::test]
fn ticks_pruned_when_the_list_reads_again(cx: &mut TestAppContext) {
    let (_d, _data, view, cx) = trash_with(cx, None, 2);
    let (_, files) = listed(&view, cx);
    click(cx, ("trash-tick", 0usize));
    click(cx, ("trash-tick", 2usize));
    click(cx, ("trash-restore", 0usize));
    assert_eq!(trash_counts(&view, cx), (0, 2));
    assert_eq!(ticked(&view, cx), 1, "the gallery's tick went with it");
    let trash = view.read_with(cx, |a, _| a.trash.clone()).unwrap();
    let pick = trash.read_with(cx, |t, _| t.pick());
    assert_eq!(pick.pictures.len(), 1);
    assert_eq!(pick.pictures[0].1, files[1], "the same picture, now on the first row");
}

/// Select all ticks everything (and nothing when all were), Esc unticks before it does anything else, Shift-click
/// ticks a run, and Space on a tick box the keyboard is on ticks it.
#[gpui_kit::test]
fn ticks_from_the_keys(cx: &mut TestAppContext) {
    let (_d, _data, view, cx) = trash_with(cx, None, 2);
    let a = secondary("a", cx);
    keys(cx, &a);
    assert_eq!(ticked(&view, cx), 3, "everything listed");
    keys(cx, &a);
    assert_eq!(ticked(&view, cx), 0, "all were: none");
    keys(cx, &a);
    keys(cx, "escape");
    assert_eq!(ticked(&view, cx), 0, "Esc unticks");
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Trash, "and stays");

    click(cx, ("trash-tick", 0usize));
    cx.update(|window, cx| window.click_with_modifiers(("trash-tick", 2usize), gpui_kit::Modifiers::shift(), cx));
    frames(cx);
    assert_eq!(ticked(&view, cx), 3, "Shift-click ticks the run");
    keys(cx, "escape");

    // Tab to the first tick box, then Space
    let mut reached = false;
    for _ in 0..40 {
        let on = cx.update(|window, _| {
            window
                .try_find(("trash-tick", 0usize))
                .is_some_and(|e| e.focused() == Some(true))
        });
        if on {
            reached = true;
            break;
        }
        // the test window has no gpui-kit Root, whose binding makes Tab this
        cx.update(gpui_kit::Window::focus_next);
        frames(cx);
    }
    assert!(reached, "Tab reaches the tick box");
    // a press: the box acts on the key's release
    let space = gpui_kit::Keystroke::parse("space").unwrap();
    cx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui_kit::KeyUpEvent { keystroke: space });
    frames(cx);
    assert_eq!(ticked(&view, cx), 1, "Space ticked the box the keyboard is on");
}

/// Ticks are memory only: leaving the Trash, quick-hide's cover and a lock drop them.
#[gpui_kit::test]
fn ticks_dropped_on_leaving_cover_and_lock(cx: &mut TestAppContext) {
    let (_d, _data, view, cx) = trash_with(cx, Some(K1), 1);
    click(cx, ("trash-tick", 0usize));
    assert_eq!(ticked(&view, cx), 1);
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    view.update(cx, |a, cx| a.go(Screen::Trash, cx));
    frames(cx);
    assert_eq!(ticked(&view, cx), 0, "left and came back");

    click(cx, ("trash-tick", 0usize));
    view.update(cx, MezzotintApp::cover);
    frames(cx);
    assert_eq!(ticked(&view, cx), 0, "the cover took them");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(ticked(&view, cx), 0, "and they don't come back with the window");

    click(cx, ("trash-tick", 0usize));
    assert_eq!(ticked(&view, cx), 1);
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.trash.is_none()),
        "the lock let the screen go"
    );
}
