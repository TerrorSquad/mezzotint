//! Blur faces: a copy with the faces blurred lands beside the original (left byte for byte), undo takes it away;
//! nothing without the model, under the cover, or when no face is found. The model is a stand-in here
//! (`faces::FIND_FOR_TESTS`, one face in the middle): tests fetch nothing.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::actions::BlurFacesShown;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::faces_view::{NO_FACES, NO_MODEL};
use mezzotint_core::looks::faces::{self, FIND_FOR_TESTS, FaceBox};
use std::path::{Path, PathBuf};

#[allow(clippy::cast_precision_loss)]
fn one_face(img: &image::RgbaImage) -> Vec<FaceBox> {
    let (w, h) = (img.width() as f32, img.height() as f32);
    vec![FaceBox {
        x: w / 4.0,
        y: h / 4.0,
        w: w / 2.0,
        h: h / 2.0,
        score: 0.9,
    }]
}

fn no_face(_: &image::RgbaImage) -> Vec<FaceBox> {
    Vec::new()
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// `alpha` (3 pictures) open on its gallery screen, with the face model "downloaded" when `model`.
fn open<'a>(
    cx: &'a mut TestAppContext,
    d: &Path,
    model: bool,
) -> (Entity<MezzotintApp>, PathBuf, &'a mut VisualTestContext) {
    let data = library(d, None, &[("alpha", 3)]);
    let (view, cx) = start(cx, env(d, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    let (own, name) = view.read_with(cx, |app, cx| {
        (
            app.library.as_ref().unwrap().paths().own_dir.clone(),
            app.galleries.as_ref().unwrap().read(cx).list[0].name.clone(),
        )
    });
    if model {
        // the stand-in never reads them: only their pinned sizes count as downloaded (sparse, so nothing is written)
        std::fs::create_dir_all(own.join(faces::DIR)).unwrap();
        for f in faces::FILES {
            std::fs::File::create(own.join(faces::DIR).join(f.name))
                .unwrap()
                .set_len(f.bytes)
                .unwrap();
        }
    }
    view.update(cx, |app, cx| app.go(Screen::Gallery(name), cx));
    frames(cx);
    (view, data.join("images").join("alpha"), cx)
}

fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .filter(|n| mezzotint_core::gallery::picture_name(n))
        .collect();
    v.sort();
    v
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |app, _| app.toast.as_ref().map(|t| t.text.to_string()))
}

/// The first picture in the viewer, then Blur faces from there; the original's bytes.
fn blur_first(dir: &Path, cx: &mut VisualTestContext) -> (String, Vec<u8>) {
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let before = files(dir);
    let original = before
        .iter()
        .map(|f| (f.clone(), std::fs::read(dir.join(f)).unwrap()))
        .collect::<Vec<_>>();
    cx.update(|window, cx| window.dispatch_action(Box::new(BlurFacesShown), cx));
    frames(cx);
    // every original is left byte for byte
    for (f, bytes) in &original {
        assert_eq!(&std::fs::read(dir.join(f)).unwrap(), bytes, "{f} untouched");
    }
    original.into_iter().next().unwrap()
}

#[gpui_kit::test]
fn blur_adds_a_copy_and_undo_takes_it(cx: &mut TestAppContext) {
    *FIND_FOR_TESTS.write().unwrap() = Some(one_face);
    let d = tempfile::tempdir().unwrap();
    let (view, dir, cx) = open(cx, d.path(), true);
    let before = files(&dir);
    blur_first(&dir, cx);
    let after = files(&dir);
    assert_eq!(after.len(), before.len() + 1, "one copy added: {after:?}");
    let added: Vec<_> = after.iter().filter(|f| !before.contains(f)).collect();
    assert!(toast(&view, cx).unwrap().starts_with("Added"), "{:?}", toast(&view, cx));
    view.update(cx, MezzotintApp::undo_last);
    frames(cx);
    assert!(
        dir.join(format!("{}.deleted", added[0])).is_file(),
        "undo sets the copy aside"
    );
    assert_eq!(files(&dir), before);
}

#[gpui_kit::test]
fn nothing_without_the_model(cx: &mut TestAppContext) {
    *FIND_FOR_TESTS.write().unwrap() = Some(one_face);
    let d = tempfile::tempdir().unwrap();
    let (view, dir, cx) = open(cx, d.path(), false);
    let before = files(&dir);
    blur_first(&dir, cx);
    assert_eq!(files(&dir), before);
    assert_eq!(toast(&view, cx).as_deref(), Some(NO_MODEL));
}

#[gpui_kit::test]
fn nothing_when_no_face(cx: &mut TestAppContext) {
    *FIND_FOR_TESTS.write().unwrap() = Some(no_face);
    let d = tempfile::tempdir().unwrap();
    let (view, dir, cx) = open(cx, d.path(), true);
    let before = files(&dir);
    blur_first(&dir, cx);
    assert_eq!(files(&dir), before);
    assert_eq!(toast(&view, cx).as_deref(), Some(NO_FACES));
}

#[gpui_kit::test]
fn nothing_under_the_cover(cx: &mut TestAppContext) {
    *FIND_FOR_TESTS.write().unwrap() = Some(one_face);
    let d = tempfile::tempdir().unwrap();
    let (view, dir, cx) = open(cx, d.path(), true);
    let before = files(&dir);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(BlurFacesShown), cx));
    frames(cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(files(&dir), before, "nothing added under the cover");
}
