//! The viewer's three options on Settings › Viewer & Slideshow (ADR 0041): **Opens at**, **Zoom when you move on**
//! and **After a star or rating**.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::reading::Mode;
use mezzotint_app::settings::Category;
use mezzotint_app::slideshow::{OpensAt, SlidePrefs};
use mezzotint_app::viewer::Viewer;
use mezzotint_app::zoom::{Fit, carried};
use std::path::Path;

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    frames(cx);
}

/// The app on a library of `n` pictures of one size (800 x 600, each its own colour) in gallery alpha, its viewer prefs
/// set as `set` says, showing the gallery.
fn open<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    n: usize,
    set: impl FnOnce(SlidePrefs) -> SlidePrefs,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    open_sized(cx, home, n, |_| (800, 600), set)
}

/// As `open`, picture `i` painted `size(i)`.
fn open_sized<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    n: usize,
    size: fn(usize) -> (u32, u32),
    set: impl FnOnce(SlidePrefs) -> SlidePrefs,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data = common::library_painted(home, None, &[("alpha", n)], &|i, rgb| {
        let (w, h) = size(i);
        image::RgbImage::from_pixel(w, h, image::Rgb(rgb))
    });
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    view.update(cx, |app, cx| {
        let prefs = set(app.prefs.viewer);
        app.set_slide_prefs(prefs, cx);
        app.go(Screen::Gallery("alpha".into()), cx);
    });
    frames(cx);
    (view, cx)
}

/// Clicks tile `at` and gives back the viewer that opened.
fn view_at(view: &Entity<MezzotintApp>, at: usize, cx: &mut VisualTestContext) -> Entity<Viewer> {
    cx.update(|window, cx| window.click(("picture-tile", at), cx));
    frames(cx);
    view.read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer opened")
}

fn index(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> usize {
    v.read_with(cx, |v, _| v.index)
}

/// The wheel turned up over the stage: a hand zoom.
fn wheel_zoom(cx: &mut VisualTestContext) {
    let centre = cx.debug_bounds("viewer-stage").unwrap().center();
    cx.simulate_event(ScrollEvent {
        position: centre,
        delta: ScrollDelta::Pixels(point(px(0.), px(50.))),
        ..Default::default()
    });
    frames(cx);
}

fn keep_zoom(p: SlidePrefs) -> SlidePrefs {
    SlidePrefs { keep_zoom: true, ..p }
}

fn move_on(p: SlidePrefs) -> SlidePrefs {
    SlidePrefs { move_on: true, ..p }
}

#[gpui_kit::test]
fn opens_at_actual_size(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 2, |p| SlidePrefs {
        opens_at: OpensAt::Actual,
        ..p
    });
    let v = view_at(&view, 0, cx);
    v.read_with(cx, |v, _| {
        assert_eq!(v.fit, Fit::Actual);
        assert!(
            (v.view.scale - 1.0).abs() < f32::EPSILON,
            "1:1, not fitted: {:?}",
            v.view
        );
    });
}

#[gpui_kit::test]
fn play_opens_at_fit_whatever_opens_at(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 3, |p| SlidePrefs {
        opens_at: OpensAt::Actual,
        ..p
    });
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::PlayAll), cx));
    frames(cx);
    let v = view.read_with(cx, |app, _| app.viewer.clone()).expect("a show opened");
    v.read_with(cx, |v, _| {
        assert!(v.playing);
        assert_eq!(v.fit, Fit::Fit, "a show starts at fit for Ken Burns and the fade");
    });
}

/// A show started from a viewer opened at actual size plays at fit, so Ken Burns and the fade have the whole picture.
#[gpui_kit::test]
fn slideshow_from_actual_size_plays_at_fit(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 3, |p| SlidePrefs {
        opens_at: OpensAt::Actual,
        transition: mezzotint_app::slideshow::Transition::KenBurns,
        ..p
    });
    let v = view_at(&view, 0, cx);
    assert_eq!(v.read_with(cx, |v, _| v.fit), Fit::Actual);
    keys("space", cx);
    v.read_with(cx, |v, cx| {
        assert!(v.playing);
        assert_eq!(v.fit, Fit::Fit);
        assert!(v.ken_burns(cx).is_some(), "Ken Burns runs");
    });
}

#[gpui_kit::test]
fn keep_zoom_carries_scale_and_centre(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // one picture twice the size of the others: the carry moves the view to keep the same point in the middle
    let (view, cx) = open_sized(
        cx,
        d.path(),
        3,
        |i| if i == 1 { (1600, 1200) } else { (800, 600) },
        keep_zoom,
    );
    let v = view_at(&view, 0, cx);
    let fit = v.read_with(cx, |v, _| v.view);
    let dims = |p: &mezzotint_core::gallery::Picture| (p.width.unwrap(), p.height.unwrap());
    let (from, to) = v.read_with(cx, |v, _| (dims(&v.items[0].1), dims(&v.items[1].1)));
    assert_ne!(from, to, "two sizes");
    let stage = cx.debug_bounds("viewer-stage").unwrap().size;
    let area = (stage.width.as_f32(), stage.height.as_f32());
    wheel_zoom(cx);
    let zoomed = v.read_with(cx, |v, _| {
        assert!(v.zoomed);
        v.view
    });
    assert!(zoomed.scale > fit.scale * 1.05, "zoomed in: {zoomed:?} from {fit:?}");
    keys("right", cx);
    v.read_with(cx, |v, _| {
        assert_eq!(v.index, 1);
        assert!(v.zoomed, "still zoomed by hand");
        assert!((v.view.scale - zoomed.scale).abs() < 1e-5, "{:?} vs {zoomed:?}", v.view);
        let want = carried(zoomed, from, to, area);
        assert!(
            (v.view.offset.0 - want.offset.0).abs() < 1e-2,
            "{:?} vs {want:?}",
            v.view
        );
        assert!(
            (v.view.offset.1 - want.offset.1).abs() < 1e-2,
            "{:?} vs {want:?}",
            v.view
        );
        assert!(
            (v.view.offset.0 - zoomed.offset.0).abs() > 1.0,
            "the view moved for the bigger picture"
        );
    });
}

#[gpui_kit::test]
fn back_to_fit_by_default(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 3, |p| p);
    let v = view_at(&view, 0, cx);
    let fit = v.read_with(cx, |v, _| v.view);
    wheel_zoom(cx);
    assert!(v.read_with(cx, |v, _| v.zoomed));
    keys("right", cx);
    v.read_with(cx, |v, _| {
        assert_eq!(v.index, 1);
        assert!(!v.zoomed);
        assert_eq!(v.view, fit, "back to fit");
    });
}

#[gpui_kit::test]
fn keep_zoom_not_while_playing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 3, keep_zoom);
    let v = view_at(&view, 0, cx);
    let fit = v.read_with(cx, |v, _| v.view);
    wheel_zoom(cx);
    assert!(v.read_with(cx, |v, _| v.zoomed));
    v.update(cx, |v, cx| {
        v.set_playing(true, cx);
        v.go_to(1, cx);
    });
    frames(cx);
    v.read_with(cx, |v, _| {
        assert_eq!(v.index, 1);
        // not zoomed: the stage places it by the fit mode again
        assert!(v.playing);
        assert!(!v.zoomed, "a show goes back to fit");
        assert_eq!(v.fit, Fit::Fit);
        // the frame drawn while playing placed it fitted (one size of picture): no carry
        assert!((v.view.scale - fit.scale).abs() < 1e-5, "{:?} vs {fit:?}", v.view);
    });
}

#[gpui_kit::test]
fn move_on_after_star(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 3, move_on);
    let v = view_at(&view, 0, cx);
    keys("p", cx);
    v.read_with(cx, |v, _| {
        assert!(v.items[0].1.starred, "the first picture got the star");
        assert!(!v.items[1].1.starred);
        assert_eq!(v.index, 1, "then the next picture shows");
    });
}

#[gpui_kit::test]
fn move_on_after_rating(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 3, move_on);
    let v = view_at(&view, 0, cx);
    let (first, second) = v.read_with(cx, |v, _| (v.items[0].1.file.clone(), v.items[1].1.file.clone()));
    keys("4", cx);
    assert_eq!(index(&v, cx), 1);
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    let ratings = lib.picture_ratings().unwrap();
    assert_eq!(ratings.get(&first), Some(&4), "{ratings:?}");
    assert_eq!(ratings.get(&second), None, "{ratings:?}");
}

#[gpui_kit::test]
fn stay_by_default(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 3, |p| p);
    let v = view_at(&view, 0, cx);
    keys("p", cx);
    assert_eq!(index(&v, cx), 0);
    keys("3", cx);
    assert_eq!(index(&v, cx), 0);
}

#[gpui_kit::test]
fn move_on_stops_at_last_without_wrap(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 3, move_on);
    let v = view_at(&view, 2, cx);
    keys("p", cx);
    v.read_with(cx, |v, _| {
        assert!(v.items[2].1.starred);
        assert_eq!(v.index, 2, "At the last picture: Stop");
    });
}

#[gpui_kit::test]
fn move_on_wraps_with_wrap(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 3, |p| SlidePrefs {
        wrap: true,
        ..move_on(p)
    });
    let v = view_at(&view, 2, cx);
    keys("p", cx);
    v.read_with(cx, |v, _| {
        assert!(v.items[2].1.starred);
        assert_eq!(v.index, 0, "At the last picture: Go back to the first");
    });
}

#[gpui_kit::test]
fn move_on_not_in_spread(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), 4, move_on);
    let v = view_at(&view, 0, cx);
    v.update(cx, |v, cx| v.set_mode(Mode::Spread, cx));
    frames(cx);
    keys("p", cx);
    v.read_with(cx, |v, _| {
        assert_eq!(v.mode(), Mode::Spread);
        assert!(v.items.iter().any(|(_, p)| p.starred), "the star still lands");
        assert_eq!(v.index, 0, "a spread stays");
    });
}

#[gpui_kit::test]
fn old_viewer_prefs_read_with_defaults(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    // a prefs.json written before Milestone 47: no opensAt, keepZoom or moveOn
    std::fs::write(
        data.join("mezzotint/prefs.json"),
        r#"{"viewer":{"interval":5000,"transition":"none","loop":false,"order":"gallery","wrap":true,"bars":"stay"}}"#,
    )
    .unwrap();
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    let p = view.read_with(cx, |a, _| a.prefs.viewer);
    assert_eq!((p.interval, p.wrap), (5000, true), "the old keys read");
    assert_eq!((p.opens_at, p.keep_zoom, p.move_on), (OpensAt::Fit, false, false));
}

#[test]
fn unknown_opens_at_reads_as_fit() {
    let read = |json: &str| serde_json::from_str::<SlidePrefs>(json).unwrap().opens_at;
    assert_eq!(read(r#"{"opensAt":"actual"}"#), OpensAt::Actual);
    assert_eq!(read(r#"{"opensAt":"fit"}"#), OpensAt::Fit);
    assert_eq!(read(r#"{"opensAt":"zoomed"}"#), OpensAt::Fit);
    let written = serde_json::to_string(&SlidePrefs {
        opens_at: OpensAt::Actual,
        keep_zoom: true,
        move_on: true,
        ..SlidePrefs::default()
    })
    .unwrap();
    assert!(
        written.contains(r#""opensAt":"actual","keepZoom":true,"moveOn":true"#),
        "{written}"
    );
}

/// The three rows set their options, and Settings' **Reset to defaults** on the page puts them back.
#[gpui_kit::test]
fn reset_to_defaults_resets_viewer_options(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    cx.simulate_resize(gpui_kit::size(px(1280.), px(4000.)));
    frames(cx);
    view.update(cx, |a, cx| {
        a.go(Screen::Settings, cx);
        a.set_settings_category(Category::Viewer, cx);
    });
    frames(cx);
    for id in ["settings-opens-actual", "settings-zoom-keep", "settings-move-next"] {
        cx.update(|window, cx| window.click(id, cx));
        frames(cx);
    }
    let p = view.read_with(cx, |a, _| a.prefs.viewer);
    assert_eq!((p.opens_at, p.keep_zoom, p.move_on), (OpensAt::Actual, true, true));
    cx.update(|window, cx| window.click("settings-reset", cx));
    frames(cx);
    let p = view.read_with(cx, |a, _| a.prefs.viewer);
    assert_eq!((p.opens_at, p.keep_zoom, p.move_on), (OpensAt::Fit, false, false));
}
