//! Collages: the Make collages dialog opens from a gallery, its preview follows the options (only the newest lands)
//! and the cover closes it; Make lands one gallery that one Undo takes.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library_painted, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::actions::{GALLERY_MENU, MakeCollages};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::collage_view::{MadeFrom, PREVIEW_PAUSE};
use mezzotint_core::collage::{Canvas, Layout};
use std::path::{Path, PathBuf};

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// The preview's pause gone by, and what it started finished.
fn settle(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(PREVIEW_PAUSE);
    frames(cx);
}

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// `alpha` (4 small pictures, each its own shade) open on its gallery screen.
fn open<'a>(cx: &'a mut TestAppContext, d: &Path) -> (Entity<MezzotintApp>, PathBuf, &'a mut VisualTestContext) {
    open_with(cx, d, None)
}

/// `open`, the library sealed with `key` (given as `MEZZOTINT_KEY`).
fn open_with<'a>(
    cx: &'a mut TestAppContext,
    d: &Path,
    key: Option<&str>,
) -> (Entity<MezzotintApp>, PathBuf, &'a mut VisualTestContext) {
    let data = library_painted(d, key, &[("alpha", 4)], &|i, rgb| {
        image::RgbImage::from_pixel(40 + u32::try_from(i).unwrap() * 10, 30, image::Rgb(rgb))
    });
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(d, &vars));
    frames(cx);
    let name = view.read_with(cx, |app, cx| {
        app.galleries.as_ref().unwrap().read(cx).list[0].name.clone()
    });
    view.update(cx, |app, cx| app.go(Screen::Gallery(name), cx));
    frames(cx);
    (view, data.join("images"), cx)
}

fn ask(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.dispatch_action(Box::new(MakeCollages), cx));
    frames(cx);
}

/// (generation, the one shown, previews landed, a preview held).
fn preview(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<(u64, u64, u32, bool)> {
    view.read_with(cx, |app, _| {
        app.collage
            .asked
            .as_ref()
            .map(|a| (a.generation, a.shown, a.landed, a.preview.is_some()))
    })
}

fn galleries(images: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(images)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .filter(|n| !n.starts_with('.'))
        .collect();
    v.sort();
    v
}

#[gpui_kit::test]
fn make_collages_opens_from_gallery_menu(cx: &mut TestAppContext) {
    assert!(GALLERY_MENU.contains(&"gallery.make_collages"));
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path());
    // the gallery bar's More holds it
    cx.update(|window, cx| window.click("pictures-more", cx));
    frames(cx);
    cx.simulate_keystrokes("escape");
    frames(cx);
    ask(cx);
    settle(cx);
    let (_, shown, landed, held) = preview(&view, cx).expect("the dialog is open");
    assert_eq!((shown, landed), (1, 1));
    assert!(held, "the first collage is drawn");
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert!(preview(&view, cx).is_none(), "Esc closes it");
}

#[gpui_kit::test]
fn preview_follows_options(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path());
    ask(cx);
    settle(cx);
    let before = view.read_with(cx, |app, _| {
        app.collage.asked.as_ref().unwrap().preview.clone().unwrap()
    });
    cx.update(|window, cx| window.click("collage-grid", cx));
    frames(cx);
    assert_eq!(
        view.read_with(cx, |app, _| app.collage.asked.as_ref().unwrap().recipe.kind),
        Layout::Grid
    );
    settle(cx);
    let (generation, shown, landed, _) = preview(&view, cx).unwrap();
    assert_eq!((generation, shown, landed), (2, 2, 2), "the change's preview landed");
    let after = view.read_with(cx, |app, _| {
        app.collage.asked.as_ref().unwrap().preview.clone().unwrap()
    });
    assert!(!std::sync::Arc::ptr_eq(&before, &after));
}

#[gpui_kit::test]
fn stale_preview_never_lands(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = open(cx, d.path());
    ask(cx);
    settle(cx);
    // three changes inside the pause: only the last one draws and lands
    for id in ["collage-grid", "collage-scatter", "collage-repeat"] {
        cx.update(|window, cx| window.click(id, cx));
        frames(cx);
    }
    settle(cx);
    let (generation, shown, landed, _) = preview(&view, cx).unwrap();
    assert_eq!(generation, 4);
    assert_eq!((shown, landed), (4, 2), "the older ones never landed");
}

#[gpui_kit::test]
fn dialog_closes_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, images, cx) = open(cx, d.path());
    let before = galleries(&images);
    ask(cx);
    settle(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(preview(&view, cx).is_none(), "the cover closes the dialog");
    ask(cx);
    assert!(preview(&view, cx).is_none(), "and none opens under it");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(galleries(&images), before);
}

#[gpui_kit::test]
fn make_writes_gallery_and_undoes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, images, cx) = open(cx, d.path());
    let before = galleries(&images);
    ask(cx);
    settle(cx);
    // two small collages (a 4K canvas takes seconds in a debug build)
    view.update(cx, |app, cx| {
        app.change_collage(
            |r| {
                r.count = 2;
                r.canvas = Canvas::Custom { w: 640, h: 640 };
            },
            cx,
        );
    });
    frames(cx);
    cx.update(|window, cx| window.click("collage-make", cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.collage.run.is_none() && a.collage.asked.is_none()));
    let after = galleries(&images);
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
    let made = after.iter().find(|g| !before.contains(g)).unwrap();
    let dir = images.join(made);
    assert!(dir.join("collage.json").is_file());
    let jpegs = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".jpg"))
        .count();
    assert_eq!(jpegs, 2);
    let toast = view.read_with(cx, |app, _| app.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some("Made 2 collages"));
    view.update(cx, MezzotintApp::undo_last);
    frames(cx);
    assert_eq!(galleries(&images), before, "Undo moves the gallery to the Trash");
}

fn lib(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
) -> std::sync::Arc<mezzotint_core::library::OpenLibrary> {
    view.read_with(cx, |app, _| app.library.clone().unwrap())
}

/// The dialog's recipe made small (two 640 px collages: a 4K canvas takes seconds in a debug build).
fn small(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    view.update(cx, |app, cx| {
        app.change_collage(
            |r| {
                r.count = 2;
                r.canvas = Canvas::Custom { w: 640, h: 640 };
            },
            cx,
        );
    });
    settle(cx);
}

/// Make collages of the gallery shown, small, and the gallery they landed in, opened.
fn make_and_open(view: &Entity<MezzotintApp>, images: &Path, cx: &mut VisualTestContext) -> String {
    let before = galleries(images);
    ask(cx);
    small(view, cx);
    cx.update(|window, cx| window.click("collage-make", cx));
    frames(cx);
    let made = galleries(images)
        .into_iter()
        .find(|g| !before.contains(g))
        .expect("a gallery made");
    view.update(cx, |app, cx| app.go(Screen::Gallery(made.clone()), cx));
    frames(cx);
    made
}

fn seed(lib: &mezzotint_core::library::OpenLibrary, gallery: &str) -> u64 {
    mezzotint_core::collage::read_recipe(lib, gallery)
        .unwrap()
        .unwrap()
        .1
        .seed
}

fn banner(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<MadeFrom> {
    view.read_with(cx, |app, cx| {
        app.pictures
            .as_ref()
            .and_then(|p| p.read(cx).collage.as_ref().map(|m| m.from.clone()))
    })
}

#[gpui_kit::test]
fn make_again_full_gallery_new_seed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, images, cx) = open(cx, d.path());
    let first = make_and_open(&view, &images, cx);
    assert!(
        matches!(banner(&view, cx), Some(MadeFrom::Gallery { title, .. }) if title == "alpha"),
        "{:?}",
        banner(&view, cx)
    );
    let before = galleries(&images);
    cx.update(|window, cx| window.click("collage-make-again", cx));
    frames(cx);
    let after = galleries(&images);
    assert_eq!(after.len(), before.len() + 1, "a new gallery: {after:?}");
    let second = after.iter().find(|g| !before.contains(g)).unwrap();
    let lib = lib(&view, cx);
    assert_ne!(seed(&lib, &first), seed(&lib, second), "a new seed");
    assert_eq!(lib.pictures(&first).unwrap().len(), 2, "the first stays as it was");
}

#[gpui_kit::test]
fn make_again_empty_fills(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, images, cx) = open(cx, d.path());
    let made = make_and_open(&view, &images, cx);
    let lib = lib(&view, cx);
    let seed_before = seed(&lib, &made);
    // the collages set aside: the gallery is as a rebuild leaves it, its recipe and no pictures
    let files = lib
        .pictures(&made)
        .unwrap()
        .into_iter()
        .map(|p| (made.clone(), p.file))
        .collect();
    lib.apply(&mezzotint_core::edits::Edit::SetAside(files), 0).unwrap();
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Gallery(made.clone()), cx));
    frames(cx);
    let before = galleries(&images);
    cx.update(|window, cx| window.click("collage-make-again", cx));
    frames(cx);
    assert_eq!(galleries(&images), before, "no new gallery");
    assert_eq!(lib.pictures(&made).unwrap().len(), 2, "filled again");
    assert_eq!(seed(&lib, &made), seed_before, "with its own seed");
}

#[gpui_kit::test]
fn lock_mid_make_writes_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, images, cx) = open_with(cx, d.path(), Some(K1));
    let before = galleries(&images);
    ask(cx);
    small(&view, cx);
    // Make, then a lock before the make gets a frame: its task is dropped and it stops before its next collage
    cx.update(|window, cx| window.click("collage-make", cx));
    view.update(cx, |app, cx| {
        assert!(app.collage.run.is_some(), "the make started");
        app.lock(cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.collage.run.is_none() && app.collage.asked.is_none()));
    assert_eq!(galleries(&images), before, "a stopped make adds nothing");
}

#[gpui_kit::test]
fn blurred_gallery_leaves_unlooked_out(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, images, cx) = open(cx, d.path());
    let lib = lib(&view, cx);
    lib.set_face_blur("alpha", true).unwrap();
    // two of the four looked at (no faces found), two not yet
    let files: Vec<String> = lib.pictures("alpha").unwrap().into_iter().map(|p| p.file).collect();
    lib.set_faces_found("alpha", files[..2].iter().map(|f| (f.clone(), Vec::new())).collect())
        .unwrap();
    ask(cx);
    settle(cx);
    let (not_looked, held) = view.read_with(cx, |app, _| {
        let a = app.collage.asked.as_ref().unwrap();
        (a.not_looked, a.preview.is_some())
    });
    assert_eq!(not_looked, Some(2));
    assert!(held, "drawn from the two looked at");
    // a collage of the two only: Repeat draws one picture, so each of the two makes a collage of its own
    view.update(cx, |app, cx| app.change_collage(|r| r.kind = Layout::Repeat, cx));
    small(&view, cx);
    let before = galleries(&images);
    cx.update(|window, cx| window.click("collage-make", cx));
    frames(cx);
    let made = galleries(&images).into_iter().find(|g| !before.contains(g)).unwrap();
    assert_eq!(lib.pictures(&made).unwrap().len(), 2);
}

#[gpui_kit::test]
fn hidden_source_banner_says_hidden(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, images, cx) = open(cx, d.path());
    let made = make_and_open(&view, &images, cx);
    let lib = lib(&view, cx);
    lib.apply(&mezzotint_core::edits::Edit::Hide(vec![("alpha".into(), true)]), 0)
        .unwrap();
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Gallery(made.clone()), cx));
    frames(cx);
    assert_eq!(banner(&view, cx), Some(MadeFrom::Hidden));
    let before = galleries(&images);
    // Make again is off: a click does nothing
    cx.update(|window, cx| window.click("collage-make-again", cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.collage.asked.is_none()));
    assert_eq!(galleries(&images), before);
}
