//! Sample pictures in the window (M28, decision 3): the empty Galleries' **Add sample pictures** drawn only while the
//! sample pictures may be fetched, its galleries arriving as an import's do, with the toast's Undo setting them
//! aside. The fake site stands in for GitHub's release asset (`test-demo`).
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::begin_frame;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::MezzotintApp;
use mezzotint_core::demo::{self, Source};
use std::io::Write as _;
use std::path::Path;
use std::time::Duration;

const ZIP_PATH: &str = "/mezzotint-demo-1.zip";

fn sha(b: &[u8]) -> String {
    use sha2::Digest as _;
    use std::fmt::Write as _;
    sha2::Sha256::digest(b).iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

fn png(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(9, 7, image::Rgb([shade, 255 - shade, 40]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// Two galleries of stored pictures and the credits, as `tools/demo-asset.sh` lays them out.
fn sample_zip() -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, body) in [
        ("CREDITS.txt", b"Each artwork, its museum page and CC0.".to_vec()),
        ("Hokusai prints/01.png", png(10)),
        ("Hokusai prints/02.png", png(90)),
        ("Still lifes/01.png", png(170)),
    ] {
        w.start_file(name, o).unwrap();
        w.write_all(&body).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

fn drawn(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn until(cx: &mut VisualTestContext, what: &str, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    for _ in 0..500 {
        frames(cx);
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{what} never happened");
}

/// An empty library, opened with private addresses let through to the fake site, its engine started.
fn open<'a>(cx: &'a mut TestAppContext, d: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = library(d, None, &[]);
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = start(cx, env(d, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    until(cx, "the engine started", |cx| {
        view.read_with(cx, |a, _| a.downloads.is_some())
    });
    (view, cx)
}

fn titles(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Vec<String> {
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    lib.sync().unwrap();
    let mut t: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.title).collect();
    t.sort();
    t
}

/// No test source: the pinned one, closed in this build, so the empty state offers no sample pictures.
#[gpui_kit::test]
fn add_samples_hidden_while_closed(cx: &mut TestAppContext) {
    assert_eq!(Source::current(), Source::pinned());
    assert!(!Source::current().open());
    let d = tempfile::tempdir().unwrap();
    let (_view, cx) = open(cx, d.path());
    assert!(drawn(cx, "empty-galleries") && drawn(cx, "go-downloads"));
    assert!(!drawn(cx, "add-samples"));
}

/// Empty library, **Add sample pictures**: the galleries arrive with a toast, and its Undo sets them aside.
#[gpui_kit::test]
fn add_samples_then_undo(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let zip = sample_zip();
    site.set(|k| {
        k.files.insert(ZIP_PATH.into(), zip.clone());
    });
    let host = site.url("").trim_start_matches("http://").to_string();
    // each test runs in its own process under nextest: the seam is this test's alone
    *demo::TEST_SOURCE.write().unwrap() = Some(Source::for_tests(
        &site.url(ZIP_PATH),
        &[&host],
        zip.len() as u64,
        &sha(&zip),
    ));
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path());
    assert!(drawn(cx, "add-samples"), "drawn with a source open");
    // the QA tools see it: noted in the control registry, as the empty state's other buttons are
    let noted: Vec<String> = cx.update(|window, cx| {
        window.render_frame(cx);
        mezzotint_app::qa::noted().iter().map(|c| c.id.to_string()).collect()
    });
    assert!(noted.iter().any(|n| n == "add-samples"), "{noted:?}");
    assert!(site.hits_to(ZIP_PATH).is_empty(), "nothing asked before the click");
    click(cx, "add-samples");
    until(cx, "the samples landed", |cx| {
        view.read_with(cx, |a, _| a.toast.is_some())
    });
    let toast = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
    assert_eq!(toast.as_deref(), Some("Added 2 galleries of sample pictures."));
    assert_eq!(titles(&view, cx), ["Hokusai prints", "Still lifes"]);
    assert_eq!(site.hits_to(ZIP_PATH).len(), 1);
    // a gallery grid now, so the empty state and its button are gone
    assert!(!drawn(cx, "add-samples"));

    // the toast's Undo sets the new galleries aside, as an import's does
    click(cx, "toast-undo");
    assert_eq!(titles(&view, cx), Vec::<String>::new());
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    assert_eq!(lib.trash().unwrap().galleries.len(), 2);
    *demo::TEST_SOURCE.write().unwrap() = None;
}
