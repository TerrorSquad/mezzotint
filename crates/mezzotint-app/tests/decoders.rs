//! Decoder plugins in the window (M25 Task 4, ADR 0025 decision 3): a picture only the sample's PPM decoder reads
//! shows in the viewer, its details say "Read by plugin Sample", a decode refused under quick-hide's cover waits and
//! is made when the cover comes down, and Import takes `.ppm` files only while the decoder is on.
#![allow(clippy::unwrap_used)]
#![cfg(feature = "plugins")]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::plugins::Permission;
use mezzotint_app::plugins::grants;
use mezzotint_app::preload::Kind;
use mezzotint_app::viewer::{Viewer, image_size};
use mezzotint_core::import::plan_import_claiming;
use mezzotint_core::key::content_id;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

fn until(cx: &mut VisualTestContext, what: &str, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    for _ in 0..250 {
        frames(cx);
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{what} never happened");
}

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../mezzotint-plugins/tests/fixtures/sample.wasm")
}

/// A 5 × 3 binary PPM.
fn ppm() -> Vec<u8> {
    let mut out = b"P6\n5 3\n255\n".to_vec();
    for i in 0..15u8 {
        out.extend_from_slice(&[i * 16, 255 - i * 16, 90]);
    }
    out
}

/// A plain library whose gallery `alpha` holds `pngs` pictures and, at offset `at`, a PPM; its file name.
fn library_with_ppm(dir: &Path, pngs: usize, at: usize) -> (PathBuf, String) {
    let data = library(dir, None, &[("alpha", pngs)]);
    let g = data.join("images/alpha");
    let bytes = ppm();
    let file = format!("{}.ppm", content_id(&bytes, None));
    std::fs::write(g.join(&file), &bytes).unwrap();
    let mut meta: Value = serde_json::from_slice(&std::fs::read(g.join("gallery.json")).unwrap()).unwrap();
    let files = meta["files"].as_array_mut().unwrap();
    for f in files.iter_mut() {
        let o = f["offset"].as_u64().unwrap();
        if o >= at as u64 {
            f["offset"] = (o + 1).into();
        }
    }
    files.push(serde_json::json!({ "file": file, "width": 5, "height": 3, "offset": at,
        "src": "https://example.com/alpha/p.ppm" }));
    std::fs::write(g.join("gallery.json"), meta.to_string()).unwrap();
    (data, file)
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

/// Installs the sample with `decode` (or nothing) and waits until the library's decoders follow.
fn install(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, decode: bool) {
    let granted: BTreeSet<Permission> = if decode {
        [Permission::Decode].into()
    } else {
        BTreeSet::new()
    };
    view.update(cx, |app, cx| {
        let host = app.plugin_host().unwrap();
        grants::install(host.runtime(), std::fs::read(sample()).unwrap())
            .unwrap()
            .commit(host.library(), &granted, false)
            .unwrap();
        app.refresh_plugin_offers(cx);
    });
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    until(cx, "the decoders set", |_| {
        lib.decoders().is_some_and(|d| d.extensions().contains("ppm") == decode)
    });
}

/// The gallery's grid, then the viewer on picture `at`.
fn view_at(view: &Entity<MezzotintApp>, at: usize, cx: &mut VisualTestContext) -> Entity<Viewer> {
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", at), cx));
    frames(cx);
    view.read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer opened")
}

fn full(v: &Entity<Viewer>, i: usize, cx: &mut VisualTestContext) -> bool {
    v.read_with(cx, |v, _| v.cached_of(Kind::Full).contains(&i))
}

#[gpui_kit::test]
fn viewer_shows_plugin_format(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = library_with_ppm(d.path(), 1, 1);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, true);
    let v = view_at(&view, 1, cx);
    until(cx, "the PPM decoded", |cx| full(&v, 1, cx));
    let shown = v.read_with(cx, |v, _| v.shown()).expect("a picture is shown");
    assert_eq!(image_size(&shown), (5, 3));
    // a thumbnail was made through the decoder too
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    let file = lib.pictures("alpha").unwrap()[1].file.clone();
    assert!(
        lib.thumbnail("alpha", &file, mezzotint_core::thumbs::Size::Normal)
            .is_ok()
    );
}

#[gpui_kit::test]
fn details_read_by_plugin(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = library_with_ppm(d.path(), 1, 1);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, true);
    let v = view_at(&view, 1, cx);
    v.update(cx, |v, cx| v.set_details(true, cx));
    let text = cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().map(|t| t.text().to_string()).collect::<Vec<_>>()
    });
    assert!(text.iter().any(|t| t == "Read by plugin Sample"), "{text:?}");
    // a PNG Mezzotint reads itself names no plugin
    v.update(cx, |v, cx| v.go_to(0, cx));
    let text = cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().map(|t| t.text().to_string()).collect::<Vec<_>>()
    });
    assert!(!text.iter().any(|t| t.starts_with("Read by plugin")), "{text:?}");
}

/// Under quick-hide's cover the host refuses the decode: the picture waits, and is decoded once the cover is down.
#[gpui_kit::test]
fn decode_waits_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = library_with_ppm(d.path(), 20, 10);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, true);
    let v = view_at(&view, 0, cx);
    assert!(!full(&v, 10, cx), "not near enough to be decoded yet");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    v.update(cx, |v, cx| v.go_to(10, cx));
    for _ in 0..10 {
        frames(cx);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!full(&v, 10, cx), "nothing a plugin reads is decoded under the cover");
    view.update(cx, MezzotintApp::toggle_hidden);
    until(cx, "decoded once the cover is down", |cx| full(&v, 10, cx));
}

/// Import takes `.ppm` files only while a decoder that claims them is on.
#[gpui_kit::test]
fn import_takes_claimed_only_while_on(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let src = d.path().join("from");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.ppm"), ppm()).unwrap();
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    let claimed =
        |lib: &mezzotint_core::library::OpenLibrary| lib.decoders().map_or_else(Default::default, |d| d.extensions());
    install(&view, cx, false);
    assert!(
        plan_import_claiming(&src, &claimed(&lib)).unwrap().is_empty(),
        "off: not taken"
    );
    view.update(cx, |app, cx| {
        let host = app.plugin_host().unwrap();
        grants::grant(host.library(), "sample", Permission::Decode).unwrap();
        app.refresh_plugin_offers(cx);
    });
    until(cx, "the decoder on", |_| claimed(&lib).contains("ppm"));
    let plan = plan_import_claiming(&src, &claimed(&lib)).unwrap();
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].pictures, 1);
}
