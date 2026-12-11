//! Moving grids (design 2026-12-11): animated tiles carry a ▶ and play (Always, at most `GRID_ANIMATIONS`), never
//! in a test build unless asked, under Reduce motion or the cover; gallery covers take turns from thumbnails already
//! made, never a cover the owner chose, and nothing is written for it.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::moving::{GridPlay, ROTATE_EVERY};
use mezzotint_app::thumbs::QaKnobs;
use mezzotint_core::key::content_id;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use mezzotint_core::thumbs::Size;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn anim() -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/anim/anim.gif")).unwrap()
}

fn still() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(16, 16, image::Rgb([9, 99, 199]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// `<dir>/data` with gallery `anim`: an animated GIF, then a still PNG.
fn library(dir: &Path) -> PathBuf {
    let data = dir.join("data");
    let gdir = data.join("images/anim");
    std::fs::create_dir_all(&gdir).unwrap();
    let listed: Vec<_> = [(anim(), "gif"), (still(), "png")]
        .iter()
        .enumerate()
        .map(|(i, (bytes, ext))| {
            let file = format!("{}.{ext}", content_id(bytes, None));
            write_stored(&gdir.join(&file), bytes, None).unwrap();
            json!({ "file": file, "width": 16, "height": 16, "offset": i })
        })
        .collect();
    let meta = json!({ "sources": [{ "url": "https://example.org/anim", "scrapedAt": "2026-01-01T10:00:00.000Z" }],
                       "files": listed });
    write_stored(&gdir.join("gallery.json"), meta.to_string().as_bytes(), None).unwrap();
    data
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn moving(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(QaKnobs {
            moving: true,
            ..QaKnobs::default()
        });
    });
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    cx.update(|window, _| window.activate_window());
    frames(cx);
    (view, cx)
}

fn set(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, play: GridPlay, rotate: bool) {
    view.update(cx, |app, cx| {
        let mut look = app.prefs.appearance.clone();
        look.grid_animations = play;
        look.rotate_covers = rotate;
        app.set_look(look, cx);
    });
    frames(cx);
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |app, _| app.library.clone().unwrap())
}

/// The gallery grid's playing tiles, once the decoder thread (real time) has had its chance.
fn playing(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> usize {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.executor().advance_clock(Duration::from_millis(40));
        frames(cx);
        let n = view.read_with(cx, |app, cx| {
            app.pictures
                .as_ref()
                .map_or(0, |p| p.read(cx).thumbs.read(cx).playing().len())
        });
        if n > 0 || Instant::now() > deadline {
            return n;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The gallery open, its thumbnails loaded: (the GIF's name, the PNG's).
fn gallery(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> (String, String) {
    view.update(cx, |app, cx| app.go(Screen::Gallery("anim".into()), cx));
    frames(cx);
    let files: Vec<String> = lib(view, cx)
        .pictures("anim")
        .unwrap()
        .into_iter()
        .map(|p| p.file)
        .collect();
    let gif = files
        .iter()
        .find(|f| f.rsplit_once('.').is_some_and(|(_, e)| e == "gif"))
        .unwrap()
        .clone();
    let png = files
        .iter()
        .find(|f| f.rsplit_once('.').is_some_and(|(_, e)| e == "png"))
        .unwrap()
        .clone();
    (gif, png)
}

fn animated(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, file: &str) -> bool {
    view.read_with(cx, |app, cx| {
        app.pictures
            .as_ref()
            .unwrap()
            .read(cx)
            .thumbs
            .read(cx)
            .animated("anim", file)
    })
}

#[gpui_kit::test]
fn a_test_build_stands_still(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (view, cx) = open(cx, &data, d.path());
    set(&view, cx, GridPlay::Always, false);
    let (gif, png) = gallery(&view, cx);
    assert!(animated(&view, cx, &gif), "the GIF's ▶");
    assert!(!animated(&view, cx, &png), "a still has none");
    assert_eq!(playing(&view, cx), 0, "frozen: shots never depend on time");
}

#[gpui_kit::test]
fn always_plays_and_lets_go_under_the_cover(cx: &mut TestAppContext) {
    moving(cx);
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (view, cx) = open(cx, &data, d.path());
    set(&view, cx, GridPlay::Always, false);
    gallery(&view, cx);
    assert_eq!(playing(&view, cx), 1, "the one animated tile plays");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
    }
    let n = view.read_with(cx, |app, cx| {
        app.pictures.as_ref().unwrap().read(cx).thumbs.read(cx).playing().len()
    });
    assert_eq!(n, 0, "under the cover its frames let go");
}

#[gpui_kit::test]
fn on_hover_plays_nothing_unhovered(cx: &mut TestAppContext) {
    moving(cx);
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (view, cx) = open(cx, &data, d.path());
    gallery(&view, cx);
    assert_eq!(playing(&view, cx), 0, "On hover is the default");
}

#[gpui_kit::test]
fn reduce_motion_plays_nothing(cx: &mut TestAppContext) {
    moving(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (view, cx) = open(cx, &data, d.path());
    set(&view, cx, GridPlay::Always, false);
    gallery(&view, cx);
    assert_eq!(playing(&view, cx), 0);
}

fn thumb_files(dir: &Path) -> usize {
    walk(&dir.join("thumbs"))
}

fn walk(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| if e.path().is_dir() { walk(&e.path()) } else { 1 })
            .sum()
    })
}

fn shown_cover(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |app, cx| {
        app.galleries
            .as_ref()
            .unwrap()
            .read(cx)
            .covers
            .shown
            .get("alpha")
            .map(|(_, f)| f.clone())
    })
}

fn turn(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(ROTATE_EVERY);
    frames(cx);
    frames(cx);
}

#[gpui_kit::test]
fn covers_turn_from_made_thumbnails_and_a_chosen_one_stays(cx: &mut TestAppContext) {
    moving(cx);
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    let lib = lib(&view, cx);
    let files: Vec<String> = lib.pictures("alpha").unwrap().into_iter().map(|p| p.file).collect();
    // only the third picture has its thumbnails: the second is skipped, nothing is made for it
    for size in [Size::Normal, Size::Double, Size::Lqip] {
        lib.thumbnail("alpha", &files[2], size).unwrap();
    }
    set(&view, cx, GridPlay::Hover, true);
    frames(cx);
    let made = thumb_files(&data);
    turn(cx);

    assert_eq!(shown_cover(&view, cx).as_deref(), Some(files[2].as_str()));
    turn(cx);
    assert_eq!(
        shown_cover(&view, cx).as_deref(),
        Some(files[0].as_str()),
        "round again, past the one with no thumbnail"
    );
    assert_eq!(thumb_files(&data), made, "no thumbnail made for a turn");
    assert!(!lib.has_thumbnail("alpha", &files[1], Size::Normal));
    // the owner chooses a cover: it never moves again
    let dir = data.join("images/alpha");
    std::fs::write(dir.join("cover.json"), json!({ "file": files[0] }).to_string()).unwrap();
    turn(cx);
    assert_eq!(shown_cover(&view, cx), None);
    turn(cx);
    assert_eq!(shown_cover(&view, cx), None, "a chosen cover never rotates");
    // off: nothing turns, nothing is kept
    set(&view, cx, GridPlay::Hover, false);
    assert_eq!(shown_cover(&view, cx), None);
}

fn all_made(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let lib = lib(view, cx);
    for f in lib.pictures("alpha").unwrap() {
        for size in [Size::Normal, Size::Double, Size::Lqip] {
            lib.thumbnail("alpha", &f.file, size).unwrap();
        }
    }
}

#[gpui_kit::test]
fn covers_stand_still_in_a_test_build(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    all_made(&view, cx);
    set(&view, cx, GridPlay::Hover, true);
    turn(cx);
    assert_eq!(shown_cover(&view, cx), None, "frozen");
}

#[gpui_kit::test]
fn covers_stand_still_off_the_grid_and_away(cx: &mut TestAppContext) {
    moving(cx);
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, cx) = open(cx, &data, d.path());
    all_made(&view, cx);
    set(&view, cx, GridPlay::Hover, true);
    view.update(cx, |app, cx| app.go(Screen::Settings, cx));
    frames(cx);
    turn(cx);
    assert_eq!(shown_cover(&view, cx), None, "another screen");
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    cx.deactivate_window();
    frames(cx);
    turn(cx);
    assert_eq!(shown_cover(&view, cx), None, "the window not in front");
    cx.update(|window, _| window.activate_window());
    frames(cx);
    turn(cx);
    assert!(shown_cover(&view, cx).is_some(), "back in front, it turns");
}

#[gpui_kit::test]
fn a_blurred_gallery_shows_its_hidden_still(cx: &mut TestAppContext) {
    moving(cx);
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (view, cx) = open(cx, &data, d.path());
    set(&view, cx, GridPlay::Always, false);
    let (gif, _) = gallery(&view, cx);
    assert!(animated(&view, cx, &gif));
    lib(&view, cx).set_face_blur("anim", true).unwrap();
    frames(cx);
    assert!(!animated(&view, cx, &gif), "no ▶ on a hidden picture");
    assert_eq!(playing(&view, cx), 0, "never plays: its hidden still shows");
}
