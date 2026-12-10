//! M42: the start screen. The first start's three ways in; a library that isn't where it was left, said plainly,
//! with **Find it…** and **Try again**; the recent libraries from two, an encrypted one's path hidden until **Show
//! path**; Switch library… opening it; nothing of it under the cover.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::start_screen::{MOVED, NOT_A_LIBRARY, OTHER_LIBRARY};
use mezzotint_core::paths::{Missing, remember_data_dir, remembered_data_dir};
use mezzotint_core::recents;
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            // the app isn't inside gpui-kit's Root, which would forget the last frame's text
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

fn screen(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Screen {
    view.read_with(cx, |app, _| app.screen.clone())
}

fn open_dir(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<PathBuf> {
    view.read_with(cx, |app, _| app.library.as_ref().map(|l| l.paths().data_dir.clone()))
}

fn painted(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

fn exists(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.update(|window, _| window.try_find(id.to_string()).is_some())
}

/// A control's accessible name (a button's label).
fn label(cx: &mut VisualTestContext, id: &'static str) -> Option<String> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.find(id).label().map(str::to_string)
    })
}

fn click(cx: &mut VisualTestContext, id: &str) {
    cx.update(|window, cx| window.click(id.to_string(), cx));
    frames(cx);
}

fn missing(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<(PathBuf, Missing)> {
    match screen(view, cx) {
        Screen::Start(s) => s.missing,
        s => panic!("not the start screen: {s:?}"),
    }
}

fn said(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    match screen(view, cx) {
        Screen::Start(s) => s.said.map(|s| s.to_string()),
        s => panic!("not the start screen: {s:?}"),
    }
}

/// A library at `<dir>/data`, remembered and noted as opened (so it has a recents row), with its own id.
fn remembered(dir: &Path, home: &Path, key: Option<&str>) -> PathBuf {
    let data = library(dir, key, &[("alpha", 1)]);
    mezzotint_core::backup::library_id_made(&data).unwrap();
    let e = env(home, &[]);
    let e = |k: &str| e(k);
    remember_data_dir(&e, &data).unwrap();
    recents::note_opened(&e, &data, key.is_some(), 1).unwrap();
    data
}

fn pick(cx: &mut VisualTestContext, id: &str, folder: &Path) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id.to_string(), cx);
    });
    let picked = folder.to_path_buf();
    cx.simulate_path_prompt_response(move |options| {
        assert!(options.directories && !options.files, "folders only");
        Some(vec![picked])
    });
    frames(cx);
}

#[gpui_kit::test]
fn first_run_shows_the_three(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = start(cx, env(d.path(), &[]));
    frames(cx);
    let Screen::Start(s) = screen(&view, cx) else {
        panic!("{:?}", screen(&view, cx))
    };
    assert!(s.first_run && s.missing.is_none() && s.recents.is_empty());
    let text = painted(cx);
    let suggestion = d.path().join("Pictures/Mezzotint");
    for words in ["Your library", &suggestion.display().to_string()] {
        assert!(text.contains(words), "{words}: {text}");
    }
    for (id, words) in [
        ("start-open", "Open a library\u{2026}"),
        ("start-new", "Start a new library"),
        ("start-rebuild", "Rebuild from a file\u{2026}"),
    ] {
        assert_eq!(label(cx, id).as_deref(), Some(words));
    }
    assert!(!text.contains("Recent libraries"), "{text}");
    for id in ["start-open", "start-new", "start-rebuild"] {
        assert!(exists(cx, id), "{id}");
    }
    assert!(!exists(cx, "start-find") && !exists(cx, "start-this"));
    click(cx, "start-new");
    assert!(suggestion.is_dir(), "the suggested folder was made");
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

#[gpui_kit::test]
fn moved_library_says_moved(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = remembered(&d.path().join("lib"), d.path(), None);
    let away = d.path().join("away");
    std::fs::rename(&data, &away).unwrap();
    let (view, cx) = start(cx, env(d.path(), &[]));
    frames(cx);
    assert_eq!(missing(&view, cx), Some((data.clone(), Missing::Moved)));
    let text = painted(cx);
    assert!(
        text.contains(&format!("Mezzotint can't find {}.", data.display())),
        "{text}"
    );
    assert!(text.contains(MOVED), "{text}");
    assert!(
        !text.contains("Is the drive plugged in?") && !text.contains("isn't plugged in:"),
        "never the unplugged drive's words for a moved folder: {text}"
    );
    assert!(exists(cx, "start-find") && exists(cx, "start-retry"));
    assert!(!text.contains("Recent libraries"), "one recent: no list");
    // put back: Try again opens it
    std::fs::rename(&away, &data).unwrap();
    click(cx, "start-retry");
    assert_eq!(screen(&view, cx), Screen::Galleries);
}

#[gpui_kit::test]
fn find_it_reconnects_the_same_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = remembered(&d.path().join("lib"), d.path(), None);
    let moved = d.path().join("elsewhere/data");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&data, &moved).unwrap();
    let e = env(d.path(), &[]);
    let (view, cx) = start(cx, e.clone());
    frames(cx);
    assert!(missing(&view, cx).is_some());
    pick(cx, "start-find", &moved);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    let e = |k: &str| e(k);
    assert_eq!(remembered_data_dir(&e), Some(moved.clone()));
    let rows: Vec<_> = recents::read(&e).into_iter().map(|r| r.path).collect();
    assert_eq!(rows, [moved], "the row moved with it, one row");
}

#[gpui_kit::test]
fn find_it_other_library_asks(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = remembered(&d.path().join("lib"), d.path(), None);
    std::fs::remove_dir_all(&data).unwrap();
    let other = library(&d.path().join("other"), None, &[("beta", 1)]);
    mezzotint_core::backup::library_id_made(&other).unwrap();
    let e = env(d.path(), &[]);
    let (view, cx) = start(cx, e.clone());
    frames(cx);
    pick(cx, "start-find", &other);
    assert_eq!(said(&view, cx).as_deref(), Some(OTHER_LIBRARY));
    assert!(painted(cx).contains(OTHER_LIBRARY));
    let e = |k: &str| e(k);
    assert_eq!(remembered_data_dir(&e), Some(data), "nothing remembered until it opens");
    click(cx, "start-open-anyway");
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert_eq!(remembered_data_dir(&e), Some(other));
}

#[gpui_kit::test]
fn find_it_not_a_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = remembered(&d.path().join("lib"), d.path(), None);
    let away = d.path().join("away");
    std::fs::rename(&data, &away).unwrap();
    let (view, cx) = start(cx, env(d.path(), &[]));
    frames(cx);
    let before = missing(&view, cx);
    // its parent, and a folder inside it: neither is a library
    for picked in [d.path().to_path_buf(), away.join("images")] {
        pick(cx, "start-find", &picked);
        assert_eq!(said(&view, cx).as_deref(), Some(NOT_A_LIBRARY));
        assert_eq!(missing(&view, cx), before, "nothing changed");
    }
    assert!(painted(cx).contains(NOT_A_LIBRARY));
}

#[gpui_kit::test]
fn recents_from_two(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let a = remembered(&dir.path().join("a"), dir.path(), None);
    let e = env(dir.path(), &[]);
    let (view, cx) = start(cx, e.clone());
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    view.update(cx, MezzotintApp::switch_library);
    frames(cx);
    assert!(!painted(cx).contains("Recent libraries"), "one recent: no list");
    assert!(!exists(cx, "recent-0"));

    let b = library(&dir.path().join("b"), Some(K1), &[("beta", 1)]);
    let c = library(&dir.path().join("c"), None, &[("gamma", 1)]);
    {
        let e = |k: &str| e(k);
        recents::note_opened(&e, &c, false, 5).unwrap();
        recents::note_opened(&e, &b, true, 10).unwrap();
    }
    view.update(cx, MezzotintApp::switch_library);
    frames(cx);
    let text = painted(cx);
    assert!(text.contains("Recent libraries"), "{text}");
    assert!(text.contains("Encrypted library"), "{text}");
    assert!(
        !text.contains(&b.display().to_string()),
        "an encrypted library's path waits: {text}"
    );
    assert!(text.contains(&c.display().to_string()), "{text}");
    click(cx, "recent-show-0");
    assert!(painted(cx).contains(&b.display().to_string()));
    // Remove from this list: the row goes, the folder stays
    click(cx, "recent-remove-1");
    assert!(c.is_dir());
    let rows: Vec<_> = recents::read(&|k: &str| e(k)).into_iter().map(|r| r.path).collect();
    assert_eq!(rows, [b.clone(), a.clone()]);
    assert!(!painted(cx).contains(&c.display().to_string()));
    // Down then Enter opens the first row: the encrypted one, which asks for its key
    cx.simulate_keystrokes("down");
    frames(cx);
    assert_eq!(cx.update(|window, _| window.find("recent-0").focused()), Some(true));
    // Enter: a row acts on the key's release
    let enter = gpui_kit::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui_kit::KeyUpEvent { keystroke: enter });
    frames(cx);
    assert!(
        matches!(screen(&view, cx), Screen::KeyNeeded { ref data_dir, .. } if *data_dir == b),
        "{:?}",
        screen(&view, cx)
    );
}

#[gpui_kit::test]
fn switch_library_opens_start(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let a = remembered(&dir.path().join("a"), dir.path(), None);
    let b = library(&dir.path().join("b"), None, &[("beta", 1)]);
    let e = env(dir.path(), &[]);
    recents::note_opened(&|k: &str| e(k), &b, false, 0).unwrap();
    let (view, cx) = start(cx, e.clone());
    frames(cx);
    assert_eq!(screen(&view, cx), Screen::Galleries);
    cx.dispatch_action(mezzotint_app::actions::SwitchLibrary);
    frames(cx);
    let Screen::Start(s) = screen(&view, cx) else {
        panic!("{:?}", screen(&view, cx))
    };
    assert_eq!(s.recents.len(), 2);
    assert!(exists(cx, "recent-0") && exists(cx, "recent-1"));
    // the open library's row says so, in place of its remove button
    assert!(painted(cx).contains("Open now"));
    assert!(!exists(cx, "recent-remove-0") && exists(cx, "recent-remove-1"));
    // the open library is the first row: picking it goes back to it
    click(cx, "recent-0");
    assert_eq!(screen(&view, cx), Screen::Galleries);
    assert_eq!(open_dir(&view, cx), Some(a));
    // the other opens in its place
    cx.dispatch_action(mezzotint_app::actions::SwitchLibrary);
    frames(cx);
    click(cx, "recent-1");
    assert_eq!(open_dir(&view, cx), Some(b));
}

#[gpui_kit::test]
fn start_screen_under_cover_shows_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = remembered(&d.path().join("lib"), d.path(), None);
    std::fs::remove_dir_all(&data).unwrap();
    let (view, cx) = start(cx, env(d.path(), &[]));
    frames(cx);
    assert!(painted(cx).contains(&data.display().to_string()));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    let text = painted(cx);
    assert!(!text.contains(&data.display().to_string()), "{text}");
    assert!(!exists(cx, "start-find"));
}

/// A remembered path that is now a file (or a folder that can't be read) is a missing library, never a panic.
#[gpui_kit::test]
fn remembered_file_reads_missing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = remembered(&d.path().join("lib"), d.path(), None);
    std::fs::remove_dir_all(&data).unwrap();
    std::fs::write(&data, b"a file now").unwrap();
    let (view, cx) = start(cx, env(d.path(), &[]));
    frames(cx);
    assert_eq!(missing(&view, cx), Some((data, Missing::Moved)));
}

/// The rows draw from the file at once; whether each folder is still there is looked at off the UI thread, and the
/// "Missing" mark comes when that lands (a row on a dead network mount never holds the window).
#[gpui_kit::test]
fn rows_draw_before_the_check(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    remembered(&dir.path().join("a"), dir.path(), None);
    let gone = library(&dir.path().join("b"), None, &[("beta", 1)]);
    let e = env(dir.path(), &[]);
    recents::note_opened(&|k: &str| e(k), &gone, false, 0).unwrap();
    std::fs::remove_dir_all(&gone).unwrap();
    let (view, cx) = start(cx, e);
    frames(cx);
    // a frame drawn with nothing else run: the background check hasn't answered yet
    view.update(cx, MezzotintApp::switch_library);
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
    });
    assert!(
        exists(cx, "recent-0") && exists(cx, "recent-1"),
        "drawn before the check"
    );
    let Screen::Start(s) = screen(&view, cx) else { panic!() };
    assert!(s.recents.iter().all(|(_, gone)| !gone), "no mark until the check lands");
    assert!(!painted(cx).contains("Missing"));
    frames(cx);
    let Screen::Start(s) = screen(&view, cx) else { panic!() };
    assert!(s.recents.iter().any(|(r, g)| *g && r.path == gone));
    assert!(painted(cx).contains("Missing"));
}
