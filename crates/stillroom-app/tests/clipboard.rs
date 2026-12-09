//! Copy picture: a PNG of the picture on the clipboard, never on disk, and in an encrypted library off it again after
//! a minute, at a lock, at the panic key and at quit, only while it is still ours.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt};
use gpui_kit::{
    ClipboardEntry, ClipboardItem, Entity, Modifiers, OperatingSystem, Role, TestAppContext, VisualTestContext,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use stillroom_app::app::{Screen, StillroomApp};
use stillroom_app::clipboard::{CLEAR_AFTER, COPIED, COPIED_KEYED, CopyAsk};
use stillroom_app::panic::Panic;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// Frames as the platform runs them: the next-frame callbacks, then the draw.
fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// `alpha` (3 pictures) open on its gallery screen, keyed or plain.
fn open<'a>(
    cx: &'a mut TestAppContext,
    d: &Path,
    keyed: bool,
) -> (Entity<StillroomApp>, PathBuf, &'a mut VisualTestContext) {
    let data = library(d, keyed.then_some(K1), &[("alpha", 3)]);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if keyed {
        vars.push(("STILLROOM_KEY", K1));
    }
    let (view, cx) = start(cx, env(d, &vars));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some()));
    to_alpha(&view, cx);
    (view, data, cx)
}

/// The gallery's screen (a keyed library's folder is an id, its title "alpha").
fn to_alpha(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) {
    let name = view.read_with(cx, |app, cx| {
        app.galleries.as_ref().unwrap().read(cx).list[0].name.clone()
    });
    view.update(cx, |app, cx| app.go(Screen::Gallery(name), cx));
    frames(cx);
}

fn secondary(key: &str, cx: &mut VisualTestContext) -> String {
    match cx.update(|_, cx| cx.platform_info().os) {
        OperatingSystem::Mac => format!("cmd-{key}"),
        _ => format!("ctrl-{key}"),
    }
}

/// The first picture in the viewer, then Copy picture's key there.
fn copy_in_viewer(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let key = secondary("c", cx);
    cx.simulate_keystrokes(&key);
    frames(cx);
}

/// The PNG on the clipboard, if an image is there.
fn clipboard_png(cx: &mut VisualTestContext) -> Option<Vec<u8>> {
    cx.update(|_, cx| clipboard_png_in(cx))
}

fn clipboard_text(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| cx.read_from_clipboard()).and_then(|i| i.text())
}

fn toast(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |app, _| app.toast.as_ref().map(|t| t.text.to_string()))
}

fn wait(cx: &mut VisualTestContext, d: Duration) {
    cx.executor().advance_clock(d);
    cx.run_until_parked();
}

/// The picture shown first in `alpha`, decoded from the library.
fn first_picture(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> image::RgbaImage {
    let (lib, gallery, file) = view.read_with(cx, |app, cx| {
        let grid = app.pictures.as_ref().unwrap().read(cx);
        let (g, p) = &grid.items[0];
        (app.library.clone().unwrap(), g.clone(), p.file.clone())
    });
    image::load_from_memory(&lib.picture_bytes(&gallery, &file).unwrap())
        .unwrap()
        .to_rgba8()
}

#[gpui_kit::test]
fn copy_puts_image(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path(), false);
    let want = first_picture(&view, cx);
    copy_in_viewer(cx);
    let png = clipboard_png(cx).expect("an image on the clipboard");
    assert!(png.starts_with(b"\x89PNG"), "a PNG");
    assert_eq!(image::load_from_memory(&png).unwrap().to_rgba8(), want);
    assert_eq!(toast(&view, cx).as_deref(), Some(COPIED));
    // in a grid, the one picture picked
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("other".into())));
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_none()));
    let ctrl = cx.update(|_, cx| Modifiers::secondary_key(cx));
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click_with_modifiers(("picture-tile", 0usize), ctrl, cx);
    });
    frames(cx);
    let key = secondary("c", cx);
    cx.simulate_keystrokes(&key);
    frames(cx);
    let png = clipboard_png(cx).expect("copied from the grid");
    assert_eq!(image::load_from_memory(&png).unwrap().to_rgba8(), want);
}

#[gpui_kit::test]
fn clears_after_a_minute(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path(), true);
    copy_in_viewer(cx);
    assert_eq!(toast(&view, cx).as_deref(), Some(COPIED_KEYED));
    wait(cx, CLEAR_AFTER.saturating_sub(Duration::from_secs(1)));
    assert!(clipboard_png(cx).is_some(), "still there before the minute");
    wait(cx, Duration::from_secs(2));
    assert!(clipboard_png(cx).is_none(), "gone after it");
}

#[gpui_kit::test]
fn clears_only_ours(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, _, cx) = open(cx, d.path(), true);
    copy_in_viewer(cx);
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("the owner's own".into())));
    wait(cx, CLEAR_AFTER + Duration::from_secs(1));
    assert_eq!(clipboard_text(cx).as_deref(), Some("the owner's own"));
    // nor at the panic key
    cx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
    frames(cx);
    assert_eq!(clipboard_text(cx).as_deref(), Some("the owner's own"));
}

#[gpui_kit::test]
fn plain_never_clears(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, _, cx) = open(cx, d.path(), false);
    copy_in_viewer(cx);
    wait(cx, CLEAR_AFTER * 3);
    assert!(clipboard_png(cx).is_some());
}

#[gpui_kit::test]
fn lock_and_quit_clear(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // quit and read back through the test's own context: the window's is freed by the quit itself
    let app_cx = cx.clone();
    let (view, _, cx) = open(cx, d.path(), true);
    copy_in_viewer(cx);
    view.update(cx, StillroomApp::lock);
    frames(cx);
    assert!(clipboard_png(cx).is_none(), "a lock takes it");
    // unlocked with the typed key, copied again, then quit
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some()), "unlocked");
    to_alpha(&view, cx);
    copy_in_viewer(cx);
    assert!(clipboard_png(cx).is_some());
    // as the app quits: its quit handlers run
    app_cx.quit();
    // the window is gone: the app's own clipboard
    let left = app_cx.update(|cx| cx.read_from_clipboard());
    assert!(
        !left.is_some_and(|i| i.entries().iter().any(|e| matches!(e, ClipboardEntry::Image(_)))),
        "quit takes it"
    );
}

/// Closing the window while Stillroom runs on in the tray (`detach`) takes a picture copied from an encrypted library,
/// as quitting did when closing quit.
#[gpui_kit::test]
fn detach_clears_a_keyed_copy(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path(), true);
    copy_in_viewer(cx);
    assert!(clipboard_png(cx).is_some());
    view.update(cx, StillroomApp::detach);
    assert!(clipboard_png(cx).is_none());
}

/// The panic takes a copied picture in any library, a plain one too; and one still being made never lands.
#[gpui_kit::test]
fn panic_clears(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path(), false);
    copy_in_viewer(cx);
    assert!(clipboard_png(cx).is_some());
    cx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
    frames(cx);
    assert!(clipboard_png(cx).is_none());
    // the cover down, a copy asked for, and the panic before it was made
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    let ask = first_ask(&view, cx);
    view.update(cx, |app, cx| app.copy_picture(ask, cx));
    cx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
    frames(cx);
    wait(cx, Duration::from_secs(1));
    assert!(clipboard_png(cx).is_none(), "the copy in flight never landed");
}

/// The panic's clipboard read (which can wait seconds on another program) comes only after the cover's frame: the
/// next frame draws the cover with the picture still on the clipboard, and the one after takes it.
#[gpui_kit::test]
fn panic_clears_after_the_cover_frame(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path(), false);
    copy_in_viewer(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
    cx.run_until_parked();
    assert!(view.read_with(cx, |app, _| app.hidden), "the cover is up");
    assert!(clipboard_png(cx).is_some(), "not read before a frame");
    // the next frame: its callbacks run, then it draws the cover
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        assert!(clipboard_png_in(cx).is_some(), "not read before the cover is drawn");
        window.render_frame(cx);
        assert!(window.try_find("cover").is_some(), "the cover drawn");
    });
    assert!(clipboard_png(cx).is_some());
    // the frame after it
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    assert!(clipboard_png(cx).is_none(), "taken once the cover was drawn");
}

/// A window that draws no frames (minimised before its next one) still loses the picture, a moment later.
#[gpui_kit::test]
fn panic_clears_without_frames(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, _, cx) = open(cx, d.path(), false);
    copy_in_viewer(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(Panic), cx));
    cx.run_until_parked();
    assert!(clipboard_png(cx).is_some());
    wait(cx, stillroom_app::clipboard::COVER_WAIT);
    assert!(clipboard_png(cx).is_none());
}

/// What was opened under a wider view goes when it narrows: a copy still being made too.
#[gpui_kit::test]
fn narrowing_drops_a_copy_in_flight(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path(), false);
    let ask = first_ask(&view, cx);
    view.update(cx, |app, cx| {
        app.copy_picture(ask, cx);
        app.toggle_safe_mode(cx);
    });
    frames(cx);
    wait(cx, Duration::from_secs(1));
    assert!(clipboard_png(cx).is_none(), "nothing landed after safe mode came on");
    assert_ne!(toast(&view, cx).as_deref(), Some(COPIED));
}

/// An older copy's minute never takes a newer copy, across a lock and an unlock too (the count never starts again).
#[gpui_kit::test]
fn older_minute_keeps_a_newer_copy(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path(), true);
    copy_in_viewer(cx);
    wait(cx, Duration::from_secs(10));
    view.update(cx, StillroomApp::lock);
    frames(cx);
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    to_alpha(&view, cx);
    wait(cx, Duration::from_secs(10));
    copy_in_viewer(cx);
    // past the first copy's minute, inside the second's
    wait(cx, CLEAR_AFTER.saturating_sub(Duration::from_secs(15)));
    assert!(clipboard_png(cx).is_some(), "the first copy's minute left the second");
    wait(cx, Duration::from_secs(20));
    assert!(clipboard_png(cx).is_none(), "its own minute takes it");
}

/// Copy picture's question for the first picture in `alpha`.
fn first_ask(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> CopyAsk {
    view.read_with(cx, |app, cx| {
        let grid = app.pictures.as_ref().unwrap().read(cx);
        let (g, p) = &grid.items[0];
        CopyAsk {
            gallery: g.clone(),
            file: p.file.clone(),
        }
    })
}

fn clipboard_png_in(cx: &mut gpui_kit::App) -> Option<Vec<u8>> {
    cx.read_from_clipboard().and_then(|item| {
        item.entries().iter().find_map(|e| match e {
            ClipboardEntry::Image(i) => Some(i.bytes().to_vec()),
            _ => None,
        })
    })
}

/// Every file under `dir` (to `depth` levels) with its size and time.
fn files(dir: &Path, depth: usize) -> Vec<(PathBuf, u64, SystemTime)> {
    let mut all = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return all;
    };
    for e in entries.flatten() {
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            if depth > 0 {
                all.extend(files(&e.path(), depth - 1));
            }
        } else if let Ok(at) = meta.modified() {
            all.push((e.path(), meta.len(), at));
        }
    }
    all.sort();
    all
}

#[gpui_kit::test]
fn never_written_to_disk(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, data, cx) = open(cx, d.path(), false);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let before = files(&data, usize::MAX);
    let since = SystemTime::now();
    let key = secondary("c", cx);
    cx.simulate_keystrokes(&key);
    frames(cx);
    let png = clipboard_png(cx).expect("copied");
    assert_eq!(files(&data, usize::MAX), before, "nothing in the data folder changed");
    // other tests write to the temp folder meanwhile: none of what changed there holds the copy
    for (path, len, at) in files(&std::env::temp_dir(), 2) {
        if at >= since && len == png.len() as u64 {
            assert_ne!(std::fs::read(&path).ok().as_deref(), Some(png.as_slice()), "{path:?}");
        }
    }
}

fn shown_text(cx: &mut VisualTestContext, want: &str) -> bool {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().any(|t| t.text() == want)
    })
}

/// **Copy picture** is a row of a picture's right-click menu and of the viewer's, which copies.
#[gpui_kit::test]
fn copy_picture_in_menus(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, _, cx) = open(cx, d.path(), false);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.right_click(("picture-tile", 0usize), cx);
    });
    frames(cx);
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        let row = window
            .find_all_by_role(Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some("Copy picture"))
            .expect("in a picture's menu");
        row.bounds().center()
    });
    cx.simulate_click(at, Modifiers::none());
    frames(cx);
    assert!(clipboard_png(cx).is_some(), "the grid's row copied");
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string(String::new())));
    cx.simulate_keystrokes("escape");
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    cx.simulate_keystrokes("shift-f10");
    frames(cx);
    assert!(shown_text(cx, "Copy picture"), "in the viewer's menu");
    assert_eq!(stillroom_app::actions::VIEWER_MENU.last(), Some(&"viewer.copy"));
    // its last row, one up from the first
    cx.simulate_keystrokes("up enter");
    frames(cx);
    assert!(clipboard_png(cx).is_some(), "the row copied");
}

/// A picture copied while hidden galleries are revealed leaves the clipboard when the view narrows (Hide again, the
/// cover, Safe mode on), read only once the narrowed view is drawn and only while it is still ours. One copied
/// before the reveal stays.
#[gpui_kit::test]
fn narrowing_clears_a_copy_from_the_reveal(cx: &mut TestAppContext) {
    type Narrow = fn(&Entity<StillroomApp>, &mut VisualTestContext);
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path(), false);
    let reveal = |view: &Entity<StillroomApp>, on: bool, cx: &mut VisualTestContext| {
        view.update(cx, |app, cx| app.set_reveal(on, cx));
        frames(cx);
        to_alpha(view, cx);
    };
    let narrowings: [(&str, Narrow, Narrow); 3] = [
        (
            "Hide again",
            |view, cx| view.update(cx, |app, cx| app.set_reveal(false, cx)),
            |_, _| {},
        ),
        (
            "the cover",
            |view, cx| view.update(cx, StillroomApp::toggle_hidden),
            |view, cx| {
                view.update(cx, StillroomApp::toggle_hidden);
            },
        ),
        (
            "safe mode",
            |view, cx| view.update(cx, StillroomApp::toggle_safe_mode),
            |view, cx| {
                view.update(cx, StillroomApp::toggle_safe_mode);
            },
        ),
    ];
    for (how, narrow, back) in narrowings {
        reveal(&view, true, cx);
        copy_in_viewer(cx);
        assert!(clipboard_png(cx).is_some(), "copied");
        narrow(&view, cx);
        cx.run_until_parked();
        assert!(
            clipboard_png(cx).is_some(),
            "{how}: not read before the narrowed view is drawn"
        );
        frames(cx);
        assert!(clipboard_png(cx).is_none(), "{how} took the copy from the reveal");
        back(&view, cx);
        frames(cx);
        to_alpha(&view, cx);
    }
    // something copied since stays
    reveal(&view, true, cx);
    copy_in_viewer(cx);
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("other".into())));
    reveal(&view, false, cx);
    assert_eq!(clipboard_text(cx).as_deref(), Some("other"));
    // copied before the reveal: Hide again leaves it
    copy_in_viewer(cx);
    reveal(&view, true, cx);
    reveal(&view, false, cx);
    wait(cx, Duration::from_secs(2));
    assert!(clipboard_png(cx).is_some(), "a copy from before the reveal stays");
}
