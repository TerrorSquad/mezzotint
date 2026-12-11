//! Blur faces while browsing (ADR 0038), the controls: a gallery turned on is looked through and turned off forgets
//! its faces; the viewer's Add a blur and Remove a blur; without the models it says where to get them, the viewer
//! too; nothing under the cover. The models are a stand-in (`faces::FIND_FOR_TESTS`, one face in the middle): tests
//! fetch nothing.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point};
use mezzotint_app::actions::{AddBlur, BlurGalleryFaces, RemoveBlur, UnblurGalleryFaces};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::faces_view::{FaceBlurAsk, NO_MODEL};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::face_blur::{Shield, Source};
use mezzotint_core::looks::faces::{self, FIND_FOR_TESTS, FaceBox};
use std::path::Path;
use std::sync::Arc;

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
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

/// `alpha` (3 pictures) open on its gallery screen, with the face models "downloaded" when `model`.
fn open<'a>(cx: &'a mut TestAppContext, d: &Path, model: bool) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    *FIND_FOR_TESTS.write().unwrap() = Some(one_face);
    let data = library(d, None, &[("alpha", 3)]);
    let (view, cx) = start(cx, env(d, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    if model {
        let own = lib(&view, cx).paths().own_dir.clone();
        // the stand-in never reads them: only their pinned sizes count as downloaded (sparse, so nothing is written)
        std::fs::create_dir_all(own.join(faces::DIR)).unwrap();
        for f in faces::FILES {
            std::fs::File::create(own.join(faces::DIR).join(f.name))
                .unwrap()
                .set_len(f.bytes)
                .unwrap();
        }
    }
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    (view, cx)
}

fn lib(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Arc<OpenLibrary> {
    view.read_with(cx, |app, _| app.library.clone().unwrap())
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |app, _| app.toast.as_ref().map(|t| t.text.to_string()))
}

fn first(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> String {
    let grid = view.read_with(cx, |app, _| app.pictures.clone().unwrap());
    grid.read_with(cx, |g, _| g.items[0].1.file.clone())
}

fn sources(lib: &OpenLibrary, file: &str) -> Option<Vec<Source>> {
    match lib.face_shield("alpha", file).0 {
        Shield::Areas(a) => Some(a.iter().map(|a| a.source).collect()),
        _ => None,
    }
}

/// The gallery's grid has the keyboard, so its actions dispatch there.
fn focus_grid(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    let grid = view.read_with(cx, |app, _| app.pictures.clone().unwrap());
    let focus = grid.read_with(cx, |g, _| g.focus.clone());
    cx.update(|window, cx| focus.focus(window, cx));
}

#[gpui_kit::test]
fn on_looks_through_and_off_forgets(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), true);
    let lib = lib(&view, cx);
    focus_grid(&view, cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(BlurGalleryFaces), cx));
    frames(cx);
    assert_eq!(lib.face_blurred(), vec!["alpha".to_string()]);
    let file = first(&view, cx);
    assert_eq!(sources(&lib, &file), Some(vec![Source::Found]), "looked through");
    assert_eq!(lib.face_todo("alpha").unwrap(), Vec::<String>::new());
    assert!(view.read_with(cx, |app, _| app.face_pass.as_ref().is_none_or(|p| p.gallery.is_none())));
    focus_grid(&view, cx);
    let offered = cx.update(|window, cx| mezzotint_app::actions::available(window, cx));
    assert!(
        offered.iter().any(|d| d.id == "gallery.unblur_faces") && !offered.iter().any(|d| d.id == "gallery.blur_faces"),
        "the palette offers the half that applies"
    );
    cx.update(|window, cx| window.dispatch_action(Box::new(UnblurGalleryFaces), cx));
    frames(cx);
    assert_eq!(lib.face_blurred(), Vec::<String>::new());
    assert!(
        matches!(lib.face_shield("alpha", &file).0, Shield::Off),
        "its faces forgotten"
    );
}

#[gpui_kit::test]
fn hand_blurs_add_and_remove(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), true);
    let lib = lib(&view, cx);
    view.update(cx, |app, cx| {
        app.set_face_blur(
            FaceBlurAsk {
                gallery: "alpha".into(),
                on: true,
            },
            cx,
        );
    });
    frames(cx);
    let file = first(&view, cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let viewer = view.read_with(cx, |app, _| app.viewer.clone().unwrap());
    let area = viewer.read_with(cx, |v, _| v.area);
    let at = |fx: f32, fy: f32| {
        point(
            area.origin.x + area.size.width * fx,
            area.origin.y + area.size.height * fy,
        )
    };
    // a box round the top left of the picture's middle
    cx.update(|window, cx| window.dispatch_action(Box::new(AddBlur), cx));
    frames(cx);
    cx.simulate_mouse_down(at(0.45, 0.45), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at(0.5, 0.5), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(at(0.5, 0.5), MouseButton::Left, Modifiers::none());
    frames(cx);
    assert_eq!(sources(&lib, &file), Some(vec![Source::Found, Source::Hand]));
    assert!(viewer.read_with(cx, |v, _| v.blur_edit.is_none()), "one box, then done");
    // looked at again: the hand area stays
    lib.set_faces_found(
        "alpha",
        vec![(file.clone(), vec![faces::oval_mask(0.25, 0.25, 0.5, 0.5)])],
    )
    .unwrap();
    assert_eq!(sources(&lib, &file), Some(vec![Source::Hand, Source::Found]));
    // a click off every area keeps Remove waiting; one on the found area takes it, and a look again leaves it away
    cx.update(|window, cx| window.dispatch_action(Box::new(RemoveBlur), cx));
    frames(cx);
    cx.simulate_mouse_down(at(0.5, 0.95), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at(0.5, 0.95), MouseButton::Left, Modifiers::none());
    frames(cx);
    assert!(viewer.read_with(cx, |v, _| v.blur_edit.is_some()));
    cx.simulate_mouse_down(at(0.6, 0.6), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at(0.6, 0.6), MouseButton::Left, Modifiers::none());
    frames(cx);
    assert_eq!(sources(&lib, &file), Some(vec![Source::Hand]));
    lib.set_faces_found(
        "alpha",
        vec![(file.clone(), vec![faces::oval_mask(0.25, 0.25, 0.5, 0.5)])],
    )
    .unwrap();
    assert_eq!(
        sources(&lib, &file),
        Some(vec![Source::Hand]),
        "removed by hand: stays away"
    );
}

#[gpui_kit::test]
fn without_the_models_it_says_so_in_the_viewer(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    let lib = lib(&view, cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(AddBlur), cx));
    frames(cx);
    assert_eq!(toast(&view, cx).as_deref(), Some(NO_MODEL));
    let viewer = view.read_with(cx, |app, _| app.viewer.clone().unwrap());
    assert!(viewer.read_with(cx, |v, _| v.blur_edit.is_none()));
    view.update(cx, |app, cx| {
        app.toast = None;
        app.set_face_blur(
            FaceBlurAsk {
                gallery: "alpha".into(),
                on: true,
            },
            cx,
        );
    });
    frames(cx);
    assert_eq!(toast(&view, cx).as_deref(), Some(NO_MODEL));
    assert_eq!(lib.face_blurred(), Vec::<String>::new(), "nothing changes");
    assert!(!lib.paths().own_dir.join("face-blur.json").exists());
}

#[gpui_kit::test]
fn nothing_under_the_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), true);
    let lib = lib(&view, cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    view.update(cx, |app, cx| {
        app.set_face_blur(
            FaceBlurAsk {
                gallery: "alpha".into(),
                on: true,
            },
            cx,
        );
    });
    frames(cx);
    assert_eq!(lib.face_blurred(), Vec::<String>::new());
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(
        lib.face_blurred().is_empty(),
        "nothing waited for the cover to come down"
    );
}

#[gpui_kit::test]
fn turning_on_while_the_check_waits_looks_at_once(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), true);
    let lib = lib(&view, cx);
    // nothing blurred yet: the pass finds nothing and waits a minute to check again
    view.update(cx, MezzotintApp::run_face_pass);
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.face_pass.is_some()));
    view.update(cx, |app, cx| {
        app.set_face_blur(
            FaceBlurAsk {
                gallery: "alpha".into(),
                on: true,
            },
            cx,
        );
    });
    frames(cx);
    assert_eq!(
        lib.face_todo("alpha").unwrap(),
        Vec::<String>::new(),
        "not a minute later"
    );
}
