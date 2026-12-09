//! Thumbnails made and decoded off the UI thread, nearest first.
#![allow(clippy::unwrap_used)]

use crate::common;

// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use mezzotint_app::thumbs::{Thumbs, Tile};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::thumbs::{Size, thumb_path};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

fn open(data: &Path) -> Arc<OpenLibrary> {
    Arc::new(OpenLibrary::open(data.to_path_buf(), &|_: &str| None, None).unwrap())
}

/// The gallery's picture files, sorted.
fn files(data: &Path, gallery: &str) -> Vec<(String, String)> {
    let mut out: Vec<_> = std::fs::read_dir(data.join("images").join(gallery))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|f| f != "gallery.json")
        .map(|f| (gallery.to_string(), f))
        .collect();
    out.sort();
    out
}

fn setup(cx: &mut TestAppContext, lib: Arc<OpenLibrary>) -> (Entity<Thumbs>, &mut VisualTestContext) {
    let thumbs = cx.new(|_| Thumbs::new(lib));
    (thumbs, cx.add_empty_window())
}

fn want(thumbs: &Entity<Thumbs>, items: &[(String, String)], cx: &mut VisualTestContext) {
    cx.update(|window, cx| thumbs.update(cx, |t, cx| t.want(items.to_vec(), 200., window, cx)));
}

fn tile(thumbs: &Entity<Thumbs>, (g, f): &(String, String), cx: &mut VisualTestContext) -> Tile {
    thumbs.update(cx, |t, _| t.get(g, f))
}

#[gpui_kit::test]
fn loads_off_thread(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 40)]);
    let lib = open(&data);
    let items = files(&data, "alpha");
    assert_eq!(items.len(), 40);
    let (thumbs, cx) = setup(cx, lib.clone());
    want(&thumbs, &items, cx);
    assert!(
        matches!(tile(&thumbs, &items[0], cx), Tile::Pending),
        "nothing done on the UI thread"
    );
    cx.run_until_parked();
    for item in &items {
        assert!(matches!(tile(&thumbs, item, cx), Tile::Ready(_)), "{item:?}");
        for size in [Size::Normal, Size::Lqip] {
            assert!(
                thumb_path(lib.paths(), &item.0, &item.1, size).is_file(),
                "{item:?} {size:?}"
            );
        }
    }
}

#[gpui_kit::test]
fn stale_wants_are_dropped(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 40), ("beta", 10)]);
    let (a, b) = (files(&data, "alpha"), files(&data, "beta"));
    let (thumbs, cx) = setup(cx, open(&data));
    want(&thumbs, &a, cx);
    want(&thumbs, &b, cx);
    cx.run_until_parked();
    assert!(b.iter().all(|i| matches!(tile(&thumbs, i, cx), Tile::Ready(_))));
    let started = a
        .iter()
        .filter(|i| matches!(tile(&thumbs, i, cx), Tile::Ready(_)))
        .count();
    let in_flight = thumbs.read_with(cx, |t, _| t.max_in_flight());
    assert!(
        started <= in_flight,
        "only A's jobs already running finished: {started}"
    );
    let loads = thumbs.read_with(cx, |t, _| t.loads.load(Ordering::SeqCst));
    // a placeholder and a full thumbnail for each, nothing for A's dropped items
    assert_eq!(loads, 2 * (b.len() + started));
}

#[gpui_kit::test]
fn video_is_no_preview(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    std::fs::write(data.join("images/alpha/0123456789ab.mp4"), b"not really a video").unwrap();
    let broken = "ba0123456789.png";
    std::fs::write(data.join("images/alpha").join(broken), b"not a png").unwrap();
    let (thumbs, cx) = setup(cx, open(&data));
    let items = [
        ("alpha".to_string(), "0123456789ab.mp4".to_string()),
        ("alpha".to_string(), broken.to_string()),
    ];
    want(&thumbs, &items, cx);
    cx.run_until_parked();
    for item in &items {
        assert!(matches!(tile(&thumbs, item, cx), Tile::NoPreview), "{item:?}");
    }
    // one try each (the placeholder fails, so the full size isn't tried), and not again on the next frame
    want(&thumbs, &items, cx);
    cx.run_until_parked();
    assert_eq!(thumbs.read_with(cx, |t, _| t.loads.load(Ordering::SeqCst)), 2);
}

#[gpui_kit::test]
fn evicted_images_are_dropped_from_the_atlas(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let items = files(&data, "alpha");
    let thumbs = cx.new(|_| Thumbs::with_caps(open(&data), 2, 2));
    let cx = cx.add_empty_window();
    want(&thumbs, &items, cx);
    cx.run_until_parked();
    let pending = thumbs.read_with(cx, |t, _| t.evicted_len());
    assert_eq!(pending, 2 * (items.len() - 2), "held until the next frame");
    want(&thumbs, &[], cx);
    assert_eq!(
        thumbs.read_with(cx, |t, _| t.evicted_len()),
        0,
        "dropped on the next frame"
    );
}

#[gpui_kit::test]
fn release_empties_everything(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let items = files(&data, "alpha");
    let thumbs = cx.new(|_| Thumbs::with_caps(open(&data), 3, 3));
    let cx = cx.add_empty_window();
    want(&thumbs, &items, cx);
    cx.run_until_parked();
    assert!(thumbs.read_with(cx, |t, _| t.evicted_len()) > 0);
    cx.update(|window, cx| thumbs.update(cx, |t, _| t.release(window)));
    assert_eq!(thumbs.read_with(cx, |t, _| t.evicted_len()), 0);
    for item in &items {
        assert!(
            matches!(tile(&thumbs, item, cx), Tile::Pending),
            "{item:?} left the caches"
        );
    }
}

#[gpui_kit::test]
fn full_thumbnails_keep_to_byte_budget(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // pictures 8–12 × 6 px: 192–288 bytes each decoded
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let items = files(&data, "alpha");
    let thumbs = cx.new(|_| Thumbs::with_caps(open(&data), 100, 100).with_budget(600));
    let cx = cx.add_empty_window();
    want(&thumbs, &items, cx);
    cx.run_until_parked();
    let held = thumbs.read_with(cx, |t, _| t.full_bytes());
    assert!(held > 0 && held <= 600, "{held} bytes held");
    let ready = items
        .iter()
        .filter(|i| matches!(tile(&thumbs, i, cx), Tile::Ready(_)))
        .count();
    assert!((1..5).contains(&ready), "{ready} full thumbnails kept");
    // one bigger than the budget is still kept: the newest always stays
    let thumbs = cx.new(|_| Thumbs::with_caps(open(&data), 100, 100).with_budget(1));
    want(&thumbs, &items, cx);
    cx.run_until_parked();
    let ready = items
        .iter()
        .filter(|i| matches!(tile(&thumbs, i, cx), Tile::Ready(_)))
        .count();
    assert_eq!(ready, 1);
}

/// M29: the double-size thumbnails (960 px, four times the pixels) only where the normal 480 px one would be drawn
/// larger than it is: a 2x screen's default square tiles (~210 px) and the filmstrip take the normal size, a
/// justified row's wide picture or a gallery card the double.
#[test]
fn double_only_when_stretched() {
    use mezzotint_app::thumbs::double;
    assert!(!double(209., 2.), "a default square tile on a 2x screen");
    assert!(!double(64., 2.), "the filmstrip");
    assert!(!double(400., 1.), "a 1x screen");
    assert!(double(300., 2.), "a wide picture in a justified row");
    assert!(double(260., 2.), "a gallery card");
}
