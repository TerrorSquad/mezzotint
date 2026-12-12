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
use mezzotint_app::collage_view::PREVIEW_PAUSE;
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

/// `alpha` (4 small pictures, each its own shade) open on its gallery screen.
fn open<'a>(cx: &'a mut TestAppContext, d: &Path) -> (Entity<MezzotintApp>, PathBuf, &'a mut VisualTestContext) {
    let data = library_painted(d, None, &[("alpha", 4)], &|i, rgb| {
        image::RgbImage::from_pixel(40 + u32::try_from(i).unwrap() * 10, 30, image::Rgb(rgb))
    });
    let (view, cx) = start(cx, env(d, &[("DATA_DIR", data.to_str().unwrap())]));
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
