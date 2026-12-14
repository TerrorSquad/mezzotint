//! The compare view on Duplicates (ADR 0024 decision 5): its maths, its keys, its two full-size decodes let go on
//! Back, a lock and the cover, and a Keep from inside it being the list's own set-aside.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library_painted, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, KeyUpEvent, Keystroke, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px};
use image::{Rgb, RgbImage};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::compare::{
    CompareState, Mode, Overlay, fade_step, fitted, normalize, pane_rect, scale_to_left, size_note, split_at,
    zoom_about,
};
use mezzotint_app::duplicates_screen::{DuplicatesView, Finding};
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

#[test]
fn split_clamped() {
    let rect = (100.0, 400.0);
    assert_eq!(split_at(300.0, rect), 0.5);
    assert_eq!(split_at(-50.0, rect), 0.02, "off the left: a sliver stays");
    assert_eq!(split_at(9_000.0, rect), 0.98);
    assert_eq!(split_at(200.0, rect), 0.25);
}

#[test]
fn fade_steps_by_ten() {
    let mut f = 0.5;
    for want in [0.6, 0.7, 0.8, 0.9, 1.0, 1.0] {
        f = fade_step(f, true);
        assert!((f - want).abs() < 1e-6, "{f} vs {want}");
    }
    assert!((fade_step(0.33, false) - 0.2).abs() < 1e-6, "onto whole tenths");
    assert_eq!(fade_step(0.05, false), 0.0);
}

#[test]
fn overlay_scales_right_to_left() {
    // a near copy at twice the size lies over the left at the left's size
    assert_eq!(scale_to_left((800, 600), (1600, 1200)), 0.5);
    assert_eq!(scale_to_left((800, 600), (400, 300)), 2.0);
    assert_eq!(
        size_note((800, 600), (1600, 1200)).as_deref(),
        Some("Right is 2\u{d7} larger, scaled to match")
    );
    assert_eq!(
        size_note((800, 600), (400, 300)).as_deref(),
        Some("Right is 2\u{d7} smaller, scaled to match")
    );
    assert_eq!(size_note((800, 600), (800, 600)), None);
}

#[test]
fn shared_zoom_moves_both() {
    // two near copies, one twice the other, in panes of one size: the wheel in the right pane moves the left's
    // drawn rect the same, as a share of the pane
    let pane = (500.0, 400.0);
    let (left, right) = ((800.0, 600.0), (1600.0, 1200.0));
    let v = zoom_about(fitted(), 2.5, (400.0, 120.0), right, pane);
    let (l, r) = (pane_rect(v, left, pane), pane_rect(v, right, pane));
    assert!(v.scale > 2.0);
    for (a, b) in [(l.0, r.0), (l.1, r.1), (l.2, r.2), (l.3, r.3)] {
        assert!((a - b).abs() < 1e-3, "{l:?} vs {r:?}");
    }
    // the point under the pointer stayed put
    let before = normalize((400.0, 120.0), pane_rect(fitted(), right, pane));
    let after = normalize((400.0, 120.0), r);
    assert!((before.0 - after.0).abs() < 1e-4 && (before.1 - after.1).abs() < 1e-4);
}

#[test]
fn compare_has_no_clock() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in ["compare.rs", "compare_view.rs", "survey.rs", "survey_view.rs"] {
        let text = std::fs::read_to_string(src.join(file)).unwrap();
        for clock in [
            "Instant::now",
            "SystemTime::now",
            "thread::sleep",
            ".timer(",
            "with_animation",
        ] {
            assert!(!text.contains(clock), "{file} names {clock}");
        }
    }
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

fn painted(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Soft blobs `seed` places: a resize keeps the dHash.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn scene(seed: u32, width: u32, height: u32) -> RgbImage {
    let s = seed as f32;
    RgbImage::from_fn(width, height, |x, y| {
        let (u, v) = (x as f32 / width as f32 * 6.0, y as f32 / height as f32 * 6.0);
        let red = ((u * (1.0 + s * 0.7)).sin() + (v * (1.3 + s * 0.4) + s).cos()) * 60.0 + 128.0;
        let green = ((u + v) * (0.5 + s * 0.3)).sin() * 100.0 + 128.0;
        Rgb([red as u8, green as u8, (255.0 - red) as u8])
    })
}

/// One near-copy pair in "alpha": one scene at two sizes, the second twice the first.
fn copies(dir: &Path, key: Option<&str>) -> PathBuf {
    library_painted(dir, key, &[("alpha", 2)], &|i, _| {
        if i == 0 { scene(1, 80, 60) } else { scene(1, 160, 120) }
    })
}

/// The app on the Duplicates screen with the finder run and the pair's compare view open.
fn compared<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
    key: Option<&str>,
) -> (
    Entity<MezzotintApp>,
    Entity<DuplicatesView>,
    PathBuf,
    &'a mut VisualTestContext,
) {
    let data = copies(dir, key);
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    if let Some(k) = key {
        vars.push(("MEZZOTINT_KEY", k));
    }
    let (view, cx) = start(cx, env(dir, &vars));
    view.update(cx, |a, _| a.prefs.welcomed = true);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    view.update(cx, |a, cx| a.go(Screen::Duplicates, cx));
    frames(cx);
    cx.update(|window, cx| window.click("duplicates-find", cx));
    let dups = view.read_with(cx, |a, _| a.duplicates.clone()).unwrap();
    for _ in 0..200 {
        frames(cx);
        if dups.read_with(cx, |d, _| matches!(d.finding, Finding::Done)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(dups.read_with(cx, |d, _| d.current().is_some()), "a pair");
    // C, as the registry binds it
    cx.simulate_keystrokes("c");
    full(&dups, cx);
    (view, dups, data, cx)
}

/// Waits for both full-size decodes (off the UI thread).
fn full(dups: &Entity<DuplicatesView>, cx: &mut VisualTestContext) {
    for _ in 0..200 {
        frames(cx);
        if decoded(dups, cx) == Some(2) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the pair never decoded");
}

fn decoded(dups: &Entity<DuplicatesView>, cx: &mut VisualTestContext) -> Option<usize> {
    dups.read_with(cx, |d, _| {
        d.compare().map(mezzotint_app::compare_view::Compare::decoded)
    })
}

fn state(dups: &Entity<DuplicatesView>, cx: &mut VisualTestContext) -> CompareState {
    dups.read_with(cx, |d, _| d.compare().unwrap().state)
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

#[gpui_kit::test]
fn compare_releases_budget_on_back(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, dups, _, cx) = compared(cx, d.path(), None);
    // the bar's buttons (Back, Side by side, Overlay) and the pair's choices under the stage
    cx.update(|window, _| {
        for id in [
            "compare-back",
            "compare-side-by-side",
            "compare-overlay",
            "duplicate-keep-left",
            "duplicate-not-same",
        ] {
            assert!(window.try_find(id).is_some(), "{id}");
        }
    });
    assert_eq!(state(&dups, cx).mode, Mode::SideBySide, "side by side first");
    // O: Overlay, its Split and Fade named, and the size difference said
    cx.simulate_keystrokes("o");
    frames(cx);
    assert_eq!(state(&dups, cx).mode, Mode::Overlay);
    cx.update(|window, _| {
        assert!(window.try_find("compare-split").is_some() && window.try_find("compare-fade").is_some());
    });
    let text = painted(cx);
    assert!(text.contains("Right is 2\u{d7} smaller, scaled to match"), "{text}");
    click(cx, "compare-fade");
    assert_eq!(state(&dups, cx).overlay, Overlay::Fade);
    cx.simulate_keystrokes("] ]");
    frames(cx);
    assert!((state(&dups, cx).fade - 0.7).abs() < 1e-6);
    // Esc: back at the same pair, both decodes let go to the atlas
    let pair = dups.read_with(cx, |d, _| d.current());
    cx.simulate_keystrokes("escape");
    frames(cx);
    assert_eq!(decoded(&dups, cx), None, "closed");
    assert_eq!(dups.read_with(cx, |d, _| d.current()), pair, "the same pair");
    cx.update(|window, _| assert!(window.try_find("duplicate-left").is_some(), "the pair list"));
    // and by the Back button
    cx.simulate_keystrokes("c");
    full(&dups, cx);
    click(cx, "compare-back");
    assert_eq!(decoded(&dups, cx), None);
}

#[gpui_kit::test]
fn blink_only_while_held(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, dups, _, cx) = compared(cx, d.path(), None);
    cx.simulate_keystrokes("o");
    frames(cx);
    cx.simulate_keystrokes("space");
    frames(cx);
    let held = state(&dups, cx);
    assert!(
        held.blink && held.split_shown() <= 0.0,
        "the right one whole while held"
    );
    cx.update(|window, _| {
        assert!(
            window.try_find("compare-split-line").is_none(),
            "no split line meanwhile"
        );
    });
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("space").unwrap(),
    });
    frames(cx);
    let after = state(&dups, cx);
    assert!(!after.blink, "let go");
    assert_eq!(after.split_shown(), 0.5, "as it was");
}

#[gpui_kit::test]
fn reduce_motion_no_eased_zoom(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let d = tempfile::tempdir().unwrap();
    let (_view, dups, _, cx) = compared(cx, d.path(), None);
    let pane = dups.read_with(cx, |d, _| d.compare().unwrap().panes[1]);
    assert!(pane.size.width > px(0.), "laid out");
    cx.simulate_event(ScrollEvent {
        position: pane.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(100.))),
        ..Default::default()
    });
    // one frame, no clock moved: the zoom is where it ends, in both panes at once (one shared state)
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
    });
    let zoomed = state(&dups, cx).view;
    assert!(zoomed.scale > 1.1, "{zoomed:?}");
    frames(cx);
    assert_eq!(state(&dups, cx).view, zoomed, "nothing eases after");
}

#[gpui_kit::test]
fn keep_from_compare_is_set_aside(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, dups, data, cx) = compared(cx, d.path(), None);
    let pair = dups.read_with(cx, |d, _| d.pair().cloned()).unwrap();
    click(cx, "duplicate-keep-left");
    let (g, f) = &pair.b;
    assert!(
        data.join("images").join(g).join(format!("{f}.deleted")).is_file(),
        "the right one set aside, as the list's Keep left does"
    );
    assert_eq!(decoded(&dups, cx), None, "the pair left: the compare view with it");
    assert!(painted(cx).contains("Moved 1 picture to the Trash"));
    let undo = view.read_with(cx, |a, _| a.undo.can_undo());
    assert!(undo, "it undoes");
}

#[gpui_kit::test]
fn compare_closes_on_lock_and_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, dups, _, cx) = compared(cx, d.path(), Some(K1));
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    assert_eq!(decoded(&dups, cx), None, "the cover lets both go");
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    cx.simulate_keystrokes("c");
    full(&dups, cx);
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert_eq!(decoded(&dups, cx), None, "the lock lets both go");
    assert!(view.read_with(cx, |a, _| a.duplicates.is_none()));
}

/// Review 2026-12-02 (`x-compare.png`, both panes black in the real window): a pane's size is only learned while a
/// frame is drawn, and a notify then doesn't ask for another frame, so with both decodes in before the first frame
/// nothing drew them until the pointer moved. Learning a new size asks for the next frame.
#[gpui_kit::test]
fn learned_pane_size_asks_for_a_frame(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_view, dups, _, cx) = compared(cx, d.path(), None);
    cx.simulate_keystrokes("escape");
    frames(cx);
    // nothing else wants a frame now
    for _ in 0..8 {
        if cx.update(gpui_kit::Window::simulate_next_frame) == 0 {
            break;
        }
        frames(cx);
    }
    assert_eq!(cx.update(gpui_kit::Window::simulate_next_frame), 0, "settled");
    // C again: both decodes land, then one frame lays the panes out (sizes unknown until now)
    cx.simulate_keystrokes("c");
    for _ in 0..200 {
        cx.run_until_parked();
        if decoded(&dups, cx) == Some(2) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(decoded(&dups, cx), Some(2));
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
    });
    let pane = dups.read_with(cx, |d, _| d.compare().unwrap().panes[0]);
    assert!(pane.size.width > px(0.), "laid out");
    assert!(
        cx.update(gpui_kit::Window::simulate_next_frame) > 0,
        "the size learned while drawing asks for a frame that draws the pictures"
    );
}
