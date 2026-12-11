//! Blur faces while browsing (ADR 0038), as drawn: a blurred gallery's thumbnails and viewer frames are hidden
//! whole until looked at, then only inside the faces; turning it off draws the original; Copy picture asks first.
//! The finder is a stand-in (`faces::FIND_FOR_TESTS`, one face in the middle): tests fetch nothing.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, RenderImage, TestAppContext, VisualTestContext};
use mezzotint_app::actions::CopyShown;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::thumbs::Tile;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::face_blur::PassProgress;
use mezzotint_core::looks::faces::{self, FIND_FOR_TESTS, FaceBox, Finder, Outliner};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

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

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// `alpha` (2 checkered pictures, all detail, so any blur shows) open on its gallery, the models "downloaded".
fn open<'a>(cx: &'a mut TestAppContext, d: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    *FIND_FOR_TESTS.write().unwrap() = Some(one_face);
    let data = common::library_painted(d, None, &[("alpha", 2)], &|_, rgb| {
        image::RgbImage::from_fn(96, 96, |x, y| {
            if (x / 2 + y / 2) % 2 == 0 {
                image::Rgb(rgb)
            } else {
                image::Rgb([255 - rgb[0], 255 - rgb[1], 255 - rgb[2]])
            }
        })
    });
    let (view, cx) = start(cx, env(d, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    let own = lib(&view, cx).paths().own_dir.clone();
    // the stand-in never reads them: only their pinned sizes count as downloaded (sparse, so nothing is written)
    std::fs::create_dir_all(own.join(faces::DIR)).unwrap();
    for f in faces::FILES {
        std::fs::File::create(own.join(faces::DIR).join(f.name))
            .unwrap()
            .set_len(f.bytes)
            .unwrap();
    }
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |app, _| app.library.clone().unwrap())
}

fn look(lib: &OpenLibrary) {
    let own = lib.paths().own_dir.clone();
    let (f, o) = (Finder::load(&own).unwrap(), Outliner::load(&own).unwrap());
    lib.face_pass("alpha", (&f, &o), 1, &AtomicBool::new(false), &PassProgress::default())
        .unwrap();
}

/// The first tile's full thumbnail.
fn thumb(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<RenderImage> {
    frames(cx);
    let grid = view.read_with(cx, |app, _| app.pictures.clone().unwrap());
    let (thumbs, file) = grid.read_with(cx, |g, _| (g.thumbs.clone(), g.items[0].1.file.clone()));
    thumbs.update(cx, |t, _| match t.get("alpha", &file) {
        Tile::Ready(img) => img,
        _ => panic!("the thumbnail loaded"),
    })
}

/// The pixel at (`fx`, `fy`) in fractions of the image (BGRA).
#[allow(clippy::cast_sign_loss)]
fn px(img: &RenderImage, fx: f32, fy: f32) -> [u8; 4] {
    let size = img.size(0);
    let (w, h) = (size.width.0, size.height.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let (x, y) = ((fx * w as f32) as usize, (fy * h as f32) as usize);
    let at = (y * w as usize + x) * 4;
    img.as_bytes(0).unwrap()[at..at + 4].try_into().unwrap()
}

/// Inside the face (its middle) and outside it (a corner), each compared with the original's.
fn same(a: &RenderImage, b: &RenderImage) -> (bool, bool) {
    let near = |p: [u8; 4], q: [u8; 4]| p.iter().zip(q).all(|(x, y)| x.abs_diff(y) <= 8);
    (
        near(px(a, 0.5, 0.5), px(b, 0.5, 0.5)) && near(px(a, 0.52, 0.5), px(b, 0.52, 0.5)),
        near(px(a, 0.03, 0.03), px(b, 0.03, 0.03)) && near(px(a, 0.05, 0.03), px(b, 0.05, 0.03)),
    )
}

#[gpui_kit::test]
fn thumbnails_hide_whole_then_only_the_faces(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path());
    let original = thumb(&view, cx);
    let lib = lib(&view, cx);
    lib.set_face_blur("alpha", true).unwrap();
    let whole = thumb(&view, cx);
    assert_eq!(
        same(&whole, &original),
        (false, false),
        "not looked at yet: hidden whole"
    );
    look(&lib);
    let faces = thumb(&view, cx);
    assert_eq!(
        same(&faces, &original),
        (false, true),
        "looked at: only the face hidden"
    );
    lib.set_face_blur("alpha", false).unwrap();
    let off = thumb(&view, cx);
    assert_eq!(same(&off, &original), (true, true), "off: the original");
}

#[gpui_kit::test]
fn the_viewer_hides_its_frame(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path());
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let viewer = view.read_with(cx, |app, _| app.viewer.clone().unwrap());
    let frame = |cx: &mut VisualTestContext| {
        viewer.update(cx, mezzotint_app::viewer::Viewer::faces_changed);
        frames(cx);
        viewer.read_with(cx, |v, _| v.shown().unwrap())
    };
    let original = frame(cx);
    let lib = lib(&view, cx);
    lib.set_face_blur("alpha", true).unwrap();
    assert_eq!(
        same(&frame(cx), &original),
        (false, false),
        "not looked at yet: hidden whole"
    );
    look(&lib);
    assert_eq!(
        same(&frame(cx), &original),
        (false, true),
        "looked at: only the face hidden"
    );
    lib.set_face_blur("alpha", false).unwrap();
    assert_eq!(same(&frame(cx), &original), (true, true), "off: the original");
}

#[gpui_kit::test]
fn copy_picture_asks_first(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path());
    lib(&view, cx).set_face_blur("alpha", true).unwrap();
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(CopyShown), cx));
    frames(cx);
    let toast =
        |cx: &mut VisualTestContext| view.read_with(cx, |app, _| app.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast(cx).as_deref(), Some(mezzotint_app::face_blur::COPY_WHOLE));
    assert!(cx.read_from_clipboard().is_none(), "nothing copied yet");
    cx.update(|window, cx| window.click("toast-copy-anyway", cx));
    frames(cx);
    assert_eq!(toast(cx).as_deref(), Some(mezzotint_app::clipboard::COPIED));
    assert!(cx.read_from_clipboard().is_some());
}
