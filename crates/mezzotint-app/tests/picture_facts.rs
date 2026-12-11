//! The details panel's metadata, histogram, aspect ratio and location (ADR 0024): read only while the panel shows,
//! memory only, the location only on a click.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{add_picture, env, start};
use gpui_kit::base::test_support::{begin_frame, texts};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::actions::ShowLocation;
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::picture_facts::{STRIPPED, sections};
use mezzotint_app::viewer::Viewer;
use mezzotint_core::meta_read::PictureMeta;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
/// Camera data, an A1111 prompt in `UserComment` and GPS, in one 16 x 12 JPEG (tools/make-meta-fixtures.sh).
const DETAILS_JPG: &[u8] = include_bytes!("fixtures/details.jpg");
/// The fixture's place, as the panel shows it once asked.
const PLACE: &str = "48.85822";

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

/// A plain library whose gallery `alpha` holds two PNGs, then the details fixture (item 2).
fn library(dir: &Path) -> std::path::PathBuf {
    let data = common::library(dir, None, &[("alpha", 2)]);
    add_picture(&data, "alpha", DETAILS_JPG, "jpg", (16, 12));
    data
}

/// The app on `data`, its viewer open on item `at` of `alpha`.
fn viewer_on<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    vars: &[(&str, &str)],
    gallery: &str,
    at: usize,
) -> (Entity<MezzotintApp>, Entity<Viewer>, &'a mut VisualTestContext) {
    let mut all = vec![("DATA_DIR", data.to_str().unwrap())];
    all.extend_from_slice(vars);
    let (view, cx) = start(cx, env(home, &all));
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Gallery(gallery.into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", at), cx));
    frames(cx);
    let viewer = view
        .read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer opened");
    (view, viewer, cx)
}

fn details(v: &Entity<Viewer>, on: bool, cx: &mut VisualTestContext) {
    v.update(cx, |v, cx| v.set_details(on, cx));
    frames(cx);
}

fn meta(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> Option<PictureMeta> {
    v.read_with(cx, |v, _| v.facts().and_then(|f| f.meta.clone()))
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

fn button(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.try_find("viewer-show-location").is_some())
}

#[gpui_kit::test]
fn details_reads_only_while_open(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (_view, v, cx) = viewer_on(cx, &data, d.path(), &[], "alpha", 2);
    let reads = v.read_with(cx, |v, _| v.meta_reads.clone());
    v.update(cx, |v, cx| v.go_to(1, cx));
    frames(cx);
    v.update(cx, |v, cx| v.go_to(2, cx));
    frames(cx);
    assert_eq!(reads.load(Ordering::SeqCst), 0, "no read with the panel shut");
    assert!(v.read_with(cx, |v, _| v.facts().is_none()));
    details(&v, true, cx);
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    assert_eq!(meta(&v, cx).unwrap().camera.as_deref(), Some("Canon EOS R5"));
    details(&v, false, cx);
    assert!(
        v.read_with(cx, |v, _| v.facts().is_none()),
        "closing the panel lets it go"
    );
    v.update(cx, |v, cx| v.go_to(1, cx));
    frames(cx);
    assert_eq!(reads.load(Ordering::SeqCst), 1);
}

#[gpui_kit::test]
fn meta_dropped_on_picture_change(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (_view, v, cx) = viewer_on(cx, &data, d.path(), &[], "alpha", 2);
    details(&v, true, cx);
    assert!(meta(&v, cx).unwrap().generation.is_some());
    v.update(cx, |v, cx| v.go_to(0, cx));
    frames(cx);
    let (index, m) = v.read_with(cx, |v, _| {
        let f = v.facts().unwrap();
        (f.index, f.meta.clone().unwrap())
    });
    assert_eq!(index, 0);
    assert!(
        m.camera.is_none() && m.generation.is_none(),
        "the PNG's own, nothing kept"
    );
}

#[gpui_kit::test]
fn location_hidden_until_clicked(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (_view, v, cx) = viewer_on(cx, &data, d.path(), &[], "alpha", 2);
    details(&v, true, cx);
    let before = painted(cx);
    assert!(button(cx), "Show location is drawn");
    assert!(!before.contains(PLACE), "no place before the click");
    // the button's own action (it sits low in the panel, below the test window's fold)
    cx.update(|window, cx| window.dispatch_action(Box::new(ShowLocation), cx));
    frames(cx);
    assert!(v.read_with(cx, |v, _| v.facts().unwrap().location_shown));
    let after = painted(cx);
    assert!(after.contains(PLACE) && after.contains("-2.29450"), "{after}");
    assert!(!button(cx));
}

#[gpui_kit::test]
fn location_hidden_again_on_next_picture(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (_view, v, cx) = viewer_on(cx, &data, d.path(), &[], "alpha", 2);
    details(&v, true, cx);
    v.update(cx, Viewer::show_location);
    frames(cx);
    assert!(painted(cx).contains(PLACE));
    v.update(cx, |v, cx| v.go_to(1, cx));
    frames(cx);
    v.update(cx, |v, cx| v.go_to(2, cx));
    frames(cx);
    assert!(!v.read_with(cx, |v, _| v.facts().unwrap().location_shown));
    let back = painted(cx);
    assert!(!back.contains(PLACE) && button(cx), "{back}");
}

/// The keyed library's viewer, open on its first picture with the details panel showing.
fn keyed_viewer<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
) -> (Entity<MezzotintApp>, Entity<Viewer>, &'a mut VisualTestContext) {
    let keyed = common::library(dir, Some(K1), &[("alpha", 2)]);
    let (view, cx) = start(
        cx,
        env(dir, &[("DATA_DIR", keyed.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
    );
    frames(cx);
    let gallery = view
        .read_with(cx, |a, _| a.library.clone())
        .unwrap()
        .galleries()
        .unwrap()[0]
        .name
        .clone();
    view.update(cx, |app, cx| app.go(Screen::Gallery(gallery), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let v = view.read_with(cx, |app, _| app.viewer.clone()).unwrap();
    details(&v, true, cx);
    assert!(meta(&v, cx).is_some());
    (view, v, cx)
}

#[gpui_kit::test]
fn meta_dropped_on_cover_and_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, v, cx) = keyed_viewer(cx, d.path());
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert!(
        v.read_with(cx, |v, _| v.facts().is_none() && !v.details),
        "the cover takes it"
    );
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    details(&v, true, cx);
    assert!(meta(&v, cx).is_some());
    let weak = v.downgrade();
    drop(v);
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.viewer.is_none()),
        "the lock closes the viewer"
    );
    assert!(weak.upgrade().is_none(), "and the viewer, with what it read, is gone");
}

#[gpui_kit::test]
fn meta_dropped_on_panic(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (view, v, cx) = viewer_on(cx, &data, d.path(), &[], "alpha", 2);
    details(&v, true, cx);
    v.update(cx, Viewer::show_location);
    frames(cx);
    view.update(cx, MezzotintApp::panic);
    frames(cx);
    assert!(
        v.read_with(cx, |v, _| v.facts().is_none()),
        "the panic key's cover takes it"
    );
}

#[gpui_kit::test]
fn stripped_hint_shown(cx: &mut TestAppContext) {
    // a JPEG with no camera data, as downloads and imports leave one
    let plain = {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 6, image::Rgb([200, 40, 40]))
            .write_to(&mut out, image::ImageFormat::Jpeg)
            .unwrap();
        out.into_inner()
    };
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    add_picture(&data, "alpha", &plain, "jpg", (8, 6));
    let (_view, v, cx) = viewer_on(cx, &data, d.path(), &[], "alpha", 1);
    details(&v, true, cx);
    assert!(meta(&v, cx).unwrap().stripped_hint);
    assert!(painted(cx).contains(STRIPPED));
}

#[gpui_kit::test]
fn generation_prompt_selectable(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (_view, v, cx) = viewer_on(cx, &data, d.path(), &[], "alpha", 2);
    details(&v, true, cx);
    let m = meta(&v, cx).unwrap();
    let generation = sections(&m).into_iter().find(|s| s.0 == "Generation").unwrap().1;
    let prompt = generation.iter().find(|l| l.key == Some("Prompt")).unwrap();
    let seed = generation.iter().find(|l| l.key == Some("Seed")).unwrap();
    assert!(prompt.code && seed.code, "the prompt and seed are selectable text");
    assert!(prompt.value.contains("lighthouse") && seed.value == "1234567890");
    // drawn as selectable text views (a code span: never a link)
    assert!(painted(cx).contains("lighthouse"));
}

#[gpui_kit::test]
fn histogram_from_shown_texture(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (_view, v, cx) = viewer_on(cx, &data, d.path(), &[], "alpha", 2);
    let decodes = v.read_with(cx, |v, _| v.decodes.clone());
    let before = decodes.load(Ordering::SeqCst);
    details(&v, true, cx);
    let bins = v
        .read_with(cx, |v, _| v.facts().unwrap().bins.clone())
        .expect("counted");
    assert_eq!(decodes.load(Ordering::SeqCst), before, "no second decode");
    let shown = v.read_with(cx, |v, _| v.shown()).unwrap();
    let total: u32 = bins.luma.iter().sum();
    let (width, height) = mezzotint_app::viewer::image_size(&shown);
    assert_eq!(total, width * height, "every pixel of the shown texture counted");
    let p = painted(cx);
    assert!(p.contains("Histogram"), "{p}");
}

#[test]
fn empty_sections_left_out() {
    assert!(sections(&PictureMeta::default()).is_empty());
    let m = mezzotint_core::meta_read::read(DETAILS_JPG);
    let names: Vec<_> = sections(&m).into_iter().map(|s| s.0).collect();
    assert_eq!(names, ["Taken", "Camera", "Exposure", "Generation"]);
    let only_place = PictureMeta {
        location: m.location,
        ..PictureMeta::default()
    };
    assert!(sections(&only_place).is_empty(), "the location is never a text section");
}

/// Collects every tracing event's text while it is the default.
#[derive(Clone, Default)]
struct Capture(Arc<Mutex<String>>);

impl tracing::field::Visit for Capture {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let mut s = self.0.lock().unwrap();
        let _ = writeln!(s, "{}={value:?}", field.name());
    }
}

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        span.record(&mut self.clone());
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, values: &tracing::span::Record<'_>) {
        values.record(&mut self.clone());
    }
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        event.record(&mut self.clone());
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[gpui_kit::test]
fn no_meta_in_logs(cx: &mut TestAppContext) {
    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(capture.clone());
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (_view, v, cx) = viewer_on(cx, &data, d.path(), &[], "alpha", 2);
    details(&v, true, cx);
    v.update(cx, Viewer::show_location);
    frames(cx);
    let m = meta(&v, cx).unwrap();
    assert!(m.camera.is_some());
    let logged = capture.0.lock().unwrap().clone();
    let debug = format!("{m:?}");
    for value in ["Canon", "lighthouse", "1234567890", "48.85", "2.29", "dreamy", "2024"] {
        assert!(!logged.contains(value), "{value} logged");
        assert!(!debug.contains(value), "{value} in Debug: {debug}");
    }
}

/// The search grammar has no field for a place, and its SQL never names one.
#[test]
fn gps_never_searchable() {
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mezzotint-core/src");
    for file in ["query.rs", "query_sql.rs"] {
        let text = std::fs::read_to_string(core.join(file)).unwrap().to_lowercase();
        for word in ["gps", "latitude", "longitude"] {
            assert!(!text.contains(word), "{file} names {word}");
        }
    }
    for f in mezzotint_core::query::FIELDS {
        assert!(!["gps", "location", "camera", "meta"].contains(&f.name), "{}", f.name);
    }
}

/// The details panel's Source: its right-click menu opens and copies the picture's address.
#[gpui_kit::test]
fn source_address_open_and_copy(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path());
    let (_view, v, cx) = viewer_on(cx, &data, d.path(), &[], "alpha", 0);
    details(&v, true, cx);
    let src = "https://example.com/alpha/0.png".to_string();
    assert_eq!(
        common::menu_rows(cx, "details-source"),
        ["Open in browser", "Copy address"]
    );
    assert_eq!(
        common::open_and_copy(cx, "details-source"),
        (Some(src.clone()), Some(src))
    );
}
