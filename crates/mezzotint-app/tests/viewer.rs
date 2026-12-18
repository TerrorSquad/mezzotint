//! The viewer: keys, stars, gallery steps, the Esc chain, preloading, huge pictures and videos.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px,
};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::pictures::PicturesView;
use mezzotint_app::slideshow::SlidePrefs;
use mezzotint_app::thumbs::Tile;
use mezzotint_app::viewer::{IDLE_AFTER, Opening, TICK, Viewer, decode_full, image_size};
use mezzotint_app::zoom::Fit;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::stored::write_stored;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

/// The app on `data` with `extra` env, showing `screen` with its grid listed.
fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    extra: &[(&str, &str)],
    screen: Screen,
) -> (Entity<MezzotintApp>, Entity<PicturesView>, &'a mut VisualTestContext) {
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    vars.extend_from_slice(extra);
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    view.update(cx, |app, cx| app.go(screen, cx));
    frames(cx);
    let grid = view
        .read_with(cx, |app, _| app.pictures.clone())
        .expect("the grid is up");
    (view, grid, cx)
}

/// Clicks tile `at` and gives back the viewer that opened.
fn view_at(view: &Entity<MezzotintApp>, at: usize, cx: &mut VisualTestContext) -> Entity<Viewer> {
    cx.update(|window, cx| window.click(("picture-tile", at), cx));
    frames(cx);
    view.read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer opened")
}

fn viewer(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<Entity<Viewer>> {
    view.read_with(cx, |app, _| app.viewer.clone())
}

fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    frames(cx);
}

fn index(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> usize {
    v.read_with(cx, |v, _| v.index)
}

#[gpui_kit::test]
fn keys_step_and_star(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let (view, grid, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    let v = view_at(&view, 0, cx);
    for (key, want) in [("right", 1), ("right", 2), ("left", 1), ("end", 4), ("home", 0)] {
        keys(key, cx);
        assert_eq!(index(&v, cx), want, "after {key}");
    }
    let file = v.read_with(cx, |v, _| v.items[0].1.file.clone());
    keys("p", cx);
    assert!(
        v.read_with(cx, |v, _| v.items[0].1.starred),
        "the viewer shows the star"
    );
    let written = std::fs::read_to_string(data.join("images/alpha/starred.json")).unwrap();
    assert_eq!(written, format!("[\"{file}\"]"));
    // the grid starred it (its one writer per picture), so it shows on return
    keys("escape", cx);
    assert!(viewer(&view, cx).is_none());
    grid.read_with(cx, |g, _| {
        let i = g.items.iter().position(|(_, p)| p.file == file).unwrap();
        assert!(g.items[i].1.starred);
    });
}

/// A relist can drop the viewer's picture from the grid (another program hid it): its star is still saved.
#[gpui_kit::test]
fn star_saves_when_grid_no_longer_lists_it(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, grid, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    let v = view_at(&view, 0, cx);
    let file = v.read_with(cx, |v, _| v.items[0].1.file.clone());
    grid.update(cx, |g, _| {
        g.items.retain(|(_, p)| p.file != file);
        g.shown.clear();
    });
    keys("p", cx);
    assert!(v.read_with(cx, |v, _| v.items[0].1.starred));
    let written = std::fs::read_to_string(data.join("images/alpha/starred.json")).unwrap();
    assert_eq!(
        written,
        format!("[\"{file}\"]"),
        "saved though the grid doesn't list it"
    );
}

#[gpui_kit::test]
fn shift_arrows_change_gallery(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // newest first: c, b, a
    let data = common::library(d.path(), None, &[("a", 2), ("b", 3), ("c", 2)]);
    let (view, _, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("b".into()));
    let v = view_at(&view, 1, cx);
    let at = |cx: &mut VisualTestContext| {
        let v = viewer(&view, cx).expect("a viewer is up");
        v.read_with(cx, |v, _| (v.items[v.index].0.clone(), v.index))
    };
    drop(v);
    keys("shift-right", cx);
    assert_eq!(at(cx), ("a".into(), 0), "the next gallery, from its first picture");
    assert_eq!(
        view.read_with(cx, |app, _| app.screen.clone()),
        Screen::Gallery("a".into())
    );
    keys("shift-right", cx);
    assert_eq!(at(cx), ("a".into(), 0), "past the end: nothing");
    keys("right shift-left", cx);
    assert_eq!(at(cx), ("b".into(), 0));
    keys("shift-left", cx);
    keys("shift-left", cx);
    assert_eq!(at(cx), ("c".into(), 0), "before the start: nothing");
}

#[gpui_kit::test]
fn shift_arrows_do_nothing_in_starred(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("a", 1), ("b", 1)]);
    {
        let lib = mezzotint_core::library::OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
        lib.sync().unwrap();
        for g in ["a", "b"] {
            let file = lib.pictures(g).unwrap()[0].file.clone();
            lib.set_starred(g, &file, true).unwrap();
        }
    }
    let (view, _, cx) = open(cx, &data, d.path(), &[], Screen::Starred);
    let v = view_at(&view, 0, cx);
    keys("shift-right", cx);
    assert_eq!(view.read_with(cx, |app, _| app.screen.clone()), Screen::Starred);
    assert_eq!(index(&v, cx), 0);
}

#[gpui_kit::test]
fn escape_chain(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, _, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    let v = view_at(&view, 1, cx);
    keys("i ?", cx);
    v.read_with(cx, |v, _| assert!(v.details && v.key_list));
    keys("escape", cx);
    v.read_with(cx, |v, _| {
        assert!(v.details && !v.key_list, "the key list closes first");
    });
    keys("escape", cx);
    v.read_with(cx, |v, _| assert!(!v.details, "then details"));
    keys("f", cx);
    assert_eq!(v.read_with(cx, |v, _| v.fit), Fit::Fill);
    keys("escape", cx);
    v.read_with(cx, |v, _| {
        assert_eq!((v.fit, v.zoomed), (Fit::Fit, false), "then back to fit");
    });
    assert!(viewer(&view, cx).is_some(), "still open");
    keys("escape", cx);
    assert!(viewer(&view, cx).is_none(), "then it closes, back to the grid");
    assert_eq!(
        view.read_with(cx, |app, _| app.screen.clone()),
        Screen::Gallery("alpha".into())
    );
}

#[gpui_kit::test]
fn preloads_neighbours(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let (view, _, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    let v = view_at(&view, 2, cx);
    assert_eq!(v.read_with(cx, |v, _| v.cached()), [1, 2, 3]);
    keys("end", cx);
    assert_eq!(v.read_with(cx, |v, _| v.cached()), [3, 4], "the rest let go: at most 3");
    keys("h", cx);
    v.read_with(cx, |v, _| assert!(!v.controls));
    keys("left", cx);
    v.read_with(cx, |v, _| {
        assert!(!v.controls, "moving with the keys leaves them hidden");
    });
}

#[gpui_kit::test]
fn mouse_zooms_pans_and_toggles(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    let (view, _, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    let v = view_at(&view, 0, cx);
    let fit = v.read_with(cx, |v, _| v.view);
    assert!(fit.scale > 1.0, "a tiny picture is enlarged to fit");
    keys("f f", cx);
    let actual = v.read_with(cx, |v, _| v.view);
    assert_eq!(actual.scale, 1.0, "1:1");
    let centre = cx.debug_bounds("viewer-stage").unwrap().center();
    cx.simulate_event(ScrollEvent {
        position: centre,
        delta: ScrollDelta::Pixels(point(px(0.), px(50.))),
        ..Default::default()
    });
    frames(cx);
    let zoomed = v.read_with(cx, |v, _| {
        assert!(v.zoomed);
        v.view
    });
    assert!(
        (zoomed.scale - 0.1f32.exp()).abs() < 1e-4,
        "50 points up zooms in by exp(0.002 × 50)"
    );
    cx.simulate_mouse_down(centre, MouseButton::Left, Modifiers::default());
    cx.simulate_event(MouseMoveEvent {
        position: centre + point(px(10.), px(-5.)),
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::default(),
    });
    cx.simulate_mouse_up(
        centre + point(px(10.), px(-5.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    frames(cx);
    let dragged = v.read_with(cx, |v, _| v.view);
    assert!((dragged.offset.0 - zoomed.offset.0 - 10.0).abs() < 1e-3);
    assert!((dragged.offset.1 - zoomed.offset.1 + 5.0).abs() < 1e-3);
    let double = MouseDownEvent {
        position: centre,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    };
    cx.simulate_event(double.clone());
    frames(cx);
    v.read_with(cx, |v, _| {
        assert_eq!((v.fit, v.zoomed, v.view), (Fit::Fit, false, fit), "zoomed: back to fit");
    });
    cx.simulate_event(double);
    frames(cx);
    v.read_with(cx, |v, _| {
        assert_eq!((v.fit, v.view.scale), (Fit::Actual, 1.0), "fitted: 1:1");
    });
}

#[gpui_kit::test]
fn stepping_cancels_stale_decodes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 15)]);
    let (view, _, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    let v = view_at(&view, 0, cx);
    let before = v.read_with(cx, |v, _| v.decodes.load(Ordering::SeqCst));
    // holding → : ten steps before anything gets to run
    v.update(cx, |v, cx| {
        for i in 1..=10 {
            v.go_to(i, cx);
            assert!(v.in_flight() <= 4, "at {i}: {} in flight", v.in_flight());
        }
    });
    frames(cx);
    let ran = v.read_with(cx, |v, _| v.decodes.load(Ordering::SeqCst)) - before;
    assert!(ran <= 4, "only the last window (and its thumbnail) decoded, not {ran}");
    v.read_with(cx, |v, _| {
        assert_eq!(v.cached(), [9, 10, 11]);
        assert_eq!(v.in_flight(), 0);
    });
}

#[gpui_kit::test]
fn failed_star_reverts_in_viewer(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    let (view, _, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    let v = view_at(&view, 0, cx);
    // a folder where starred.json goes: the write fails
    std::fs::create_dir(data.join("images/alpha/starred.json")).unwrap();
    keys("p", cx);
    assert!(
        !v.read_with(cx, |v, _| v.items[0].1.starred),
        "the viewer shows the star put back"
    );
}

#[gpui_kit::test]
fn empty_viewer_never_panics(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let lib = Arc::new(OpenLibrary::open(data, &|_: &str| None, None).unwrap());
    cx.update(|cx| {
        gpui_kit::init(cx);
        mezzotint_app::app::bind_keys(cx);
    });
    let open = Opening {
        items: Arc::new(Vec::new()),
        index: 0,
        gallery_names: None,
        blur: false,
        prefs: SlidePrefs::default(),
        play: false,
        title: "alpha".into(),
        sources: std::sync::Arc::default(),
    };
    let (v, cx) = cx.add_window_view(|window, cx| Viewer::new(open, lib, window, cx));
    cx.update(|window, cx| {
        let focus = v.read(cx).focus.clone();
        focus.focus(window, cx);
    });
    frames(cx);
    keys("right end home p i ? f shift-right escape", cx);
    v.update(cx, |v, cx| v.go_to(3, cx));
    frames(cx);
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(w, h)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn huge_picture_is_downscaled() {
    let img = decode_full(png(9000, 100), &|_| {}).unwrap();
    assert_eq!(image_size(&img), (8192, 91));
    let small = decode_full(png(300, 200), &|_| {}).unwrap();
    assert_eq!(image_size(&small), (300, 200), "smaller ones stay as they are");
}

/// Adds a video to the only gallery folder (its name an id with a key). `WebM`: a picture name has letters only in
/// its extension, so `.mp4` is never listed.
fn add_video(data: &Path, key: Option<&str>) {
    let key = key.map(|k| Key::parse(k).unwrap());
    let folder: PathBuf = std::fs::read_dir(data.join("images"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.is_dir())
        .unwrap();
    write_stored(&folder.join("000000000000.webm"), b"not really a video", key.as_ref()).unwrap();
}

fn open_video(cx: &mut VisualTestContext, view: &Entity<MezzotintApp>, grid: &Entity<PicturesView>) {
    let at = grid.read_with(cx, |g, _| {
        g.shown
            .iter()
            .position(|&i| mezzotint_core::gallery::is_video(&g.items[i].1.file))
            .unwrap()
    });
    view_at(view, at, cx);
}

#[gpui_kit::test]
fn video_shows_placeholder(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 2)]);
    add_video(&data, None);
    let (view, grid, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    open_video(cx, &view, &grid);
    assert!(cx.debug_bounds("video-open").is_some(), "Open in default player");
    assert!(cx.debug_bounds("video-encrypted").is_none());
    let centre = cx.debug_bounds("viewer-stage").unwrap().center();
    cx.simulate_event(ScrollEvent {
        position: centre,
        delta: ScrollDelta::Pixels(point(px(0.), px(50.))),
        ..Default::default()
    });
    frames(cx);
    let v = viewer(&view, cx).unwrap();
    assert!(!v.read_with(cx, |v, _| v.zoomed), "nothing shown, nothing zoomed");
}

#[gpui_kit::test]
fn sealed_video_says_encrypted(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 2)]);
    add_video(&data, Some(K1));
    let folder = std::fs::read_dir(data.join("images"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .find(|n| !n.starts_with('.'))
        .unwrap();
    let (view, grid, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)], Screen::Gallery(folder));
    open_video(cx, &view, &grid);
    assert!(cx.debug_bounds("video-encrypted").is_some());
    assert!(
        cx.debug_bounds("video-open").is_none(),
        "no plain file to hand to a player"
    );
}

// The overlay chrome: the bars fade while a show plays or in full screen, and only the pointer brings them back.

/// Runs the fake clock on by `d`, a `TICK` at a time with a frame after each, as the window would draw.
fn wait(cx: &mut VisualTestContext, d: Duration) {
    let mut left = d;
    while !left.is_zero() {
        let step = left.min(TICK);
        cx.executor().advance_clock(step);
        cx.run_until_parked();
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
        left -= step;
    }
}

/// Both bars are drawn (or neither is).
fn bars(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        window.render_frame(cx);
        let (top, bottom) = (window.try_find("viewer-top"), window.try_find("viewer-bottom"));
        assert_eq!(top.is_some(), bottom.is_some(), "the bars show and hide together");
        top.is_some()
    })
}

/// Moves the pointer over the middle of the stage, clear of both bars; `nudge` makes each move a real one.
fn move_over_stage(cx: &mut VisualTestContext, nudge: f32) {
    let centre = cx.debug_bounds("viewer-stage").unwrap().center();
    cx.simulate_mouse_move(centre + point(px(nudge), px(0.)), None, Modifiers::default());
    frames(cx);
}

/// A gallery's viewer, paused and windowed, with the pointer resting over the stage.
fn chrome_viewer<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
) -> (Entity<MezzotintApp>, Entity<Viewer>, &'a mut VisualTestContext) {
    let data = common::library(dir, None, &[("alpha", 5)]);
    let (view, _, cx) = open(cx, &data, dir, &[], Screen::Gallery("alpha".into()));
    let v = view_at(&view, 0, cx);
    move_over_stage(cx, 0.);
    (view, v, cx)
}

#[gpui_kit::test]
fn bars_fade_while_playing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_, v, cx) = chrome_viewer(cx, d.path());
    assert!(bars(cx));
    keys("space", cx);
    assert!(v.read_with(cx, |v, _| v.playing));
    wait(cx, IDLE_AFTER.saturating_sub(Duration::from_millis(200)));
    assert!(bars(cx), "still there just before");
    wait(cx, Duration::from_millis(200));
    assert!(!bars(cx), "gone once the pointer has rested");
}

#[gpui_kit::test]
fn pointer_shows_bars(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_, _, cx) = chrome_viewer(cx, d.path());
    keys("space", cx);
    wait(cx, IDLE_AFTER);
    assert!(!bars(cx));
    move_over_stage(cx, 5.);
    assert!(bars(cx), "a move brings them back");
    // each move starts the rest afresh
    wait(cx, Duration::from_millis(2000));
    move_over_stage(cx, 10.);
    wait(cx, Duration::from_millis(2000));
    assert!(bars(cx), "4 s since the first move, 2 s since the last");
    wait(cx, Duration::from_millis(500));
    assert!(!bars(cx));
}

#[gpui_kit::test]
fn keys_leave_bars_hidden(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_, v, cx) = chrome_viewer(cx, d.path());
    keys("space", cx);
    wait(cx, IDLE_AFTER);
    assert!(!bars(cx));
    keys("right", cx);
    assert_eq!(index(&v, cx), 1);
    assert!(!bars(cx), "moving with the keys leaves them hidden");
    keys("end f", cx);
    assert!(!bars(cx), "any key");
}

#[gpui_kit::test]
fn h_pins_hidden(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_, _, cx) = chrome_viewer(cx, d.path());
    keys("h", cx);
    assert!(!bars(cx));
    move_over_stage(cx, 5.);
    assert!(!bars(cx), "the pin wins over the pointer");
    keys("space", cx);
    wait(cx, IDLE_AFTER);
    move_over_stage(cx, 10.);
    assert!(!bars(cx), "playing too");
    keys("h", cx);
    assert!(bars(cx));
}

/// `H` while the pointer rests on a bar: the bar unmounts, so its "pointer left" never comes. Shown again, the bars
/// still fade once the pointer has rested.
#[gpui_kit::test]
fn h_over_bar_still_fades(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_, v, cx) = chrome_viewer(cx, d.path());
    keys("space", cx);
    // the pointer on a bar; its "left" is never delivered, as when the bar unmounts under it
    v.update(cx, |v, cx| v.hover_bar(true, cx));
    keys("h", cx);
    assert!(!bars(cx));
    keys("h", cx);
    assert!(bars(cx));
    wait(cx, IDLE_AFTER);
    assert!(!bars(cx), "the stale hover doesn't hold them");
}

/// `H` with the slideshow popover open closes it, so nothing unseen holds the bars or eats the next Esc.
#[gpui_kit::test]
fn h_closes_slideshow_popover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, _, cx) = chrome_viewer(cx, d.path());
    cx.update(|window, cx| window.click("viewer-slideshow", cx));
    frames(cx);
    assert!(
        cx.update(|window, _| window.try_find("viewer-slideshow-menu"))
            .is_some()
    );
    keys("h h", cx);
    assert!(bars(cx));
    assert!(
        cx.update(|window, _| window.try_find("viewer-slideshow-menu"))
            .is_none()
    );
    keys("escape", cx);
    assert!(viewer(&view, cx).is_none(), "the first Esc closes the viewer");
}

#[gpui_kit::test]
fn paused_windowed_bars_stay(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_, v, cx) = chrome_viewer(cx, d.path());
    // Stay is no longer the default (Fade is): this is what Stay promises
    v.update(cx, |v, _| v.prefs.bars = mezzotint_app::slideshow::Bars::Stay);
    move_over_stage(cx, 1.);
    wait(cx, Duration::from_secs(10));
    assert!(bars(cx), "paused in a window, the person is browsing");
    // a show that pauses brings them back for good
    keys("space", cx);
    wait(cx, IDLE_AFTER);
    assert!(!bars(cx));
    keys("space", cx);
    assert!(bars(cx), "paused again");
    wait(cx, Duration::from_secs(10));
    assert!(bars(cx));
    // full screen hides them though paused
    keys("shift-f", cx);
    assert!(cx.update(|window, _| window.is_fullscreen()));
    wait(cx, IDLE_AFTER);
    assert!(!bars(cx), "full screen, paused");
}

#[gpui_kit::test]
fn hover_bar_holds(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_, _, cx) = chrome_viewer(cx, d.path());
    keys("space", cx);
    cx.update(|window, cx| window.hover("viewer-top", cx));
    wait(cx, Duration::from_secs(10));
    assert!(bars(cx), "the pointer on a bar holds them");
    move_over_stage(cx, 5.);
    wait(cx, IDLE_AFTER);
    assert!(!bars(cx), "and off it they fade again");
}

#[gpui_kit::test]
fn progress_hairline_tracks_clock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_, v, cx) = chrome_viewer(cx, d.path());
    assert!(
        cx.update(|window, _| window.try_find("viewer-progress")).is_none(),
        "paused: no hairline"
    );
    v.update(cx, |v, _| v.prefs.interval = 2000);
    keys("space", cx);
    wait(cx, Duration::from_millis(1000));
    let fraction = v.read_with(cx, |v, _| v.progress());
    assert!((fraction - 0.5).abs() < 0.02, "half the interval: {fraction}");
    let (line, bar) = cx.update(|window, cx| {
        window.render_frame(cx);
        let line = window.find("viewer-progress").bounds().size.width;
        let bar = window.find("viewer-top").bounds().size.width;
        (line, bar)
    });
    assert!(
        (line / bar - 0.5).abs() < 0.02,
        "drawn across half: {line:?} of {bar:?}"
    );
}

#[gpui_kit::test]
fn overlay_never_reveals_blurred_strip(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 4)]);
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(data.join("mezzotint/prefs.json"), r#"{"blur":true}"#).unwrap();
    let (view, _, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    cx.update(|window, _| window.activate_window());
    let v = view_at(&view, 0, cx);
    cx.update(|window, cx| window.hover("viewer-top", cx));
    frames(cx);
    assert!(bars(cx));
    for i in 0..4 {
        let tile = v.update(cx, |v, cx| v.strip_painted(i, cx));
        assert!(
            matches!(tile, Tile::Placeholder(_)),
            "strip tile {i} revealed under the top bar"
        );
    }
}

#[gpui_kit::test]
fn slideshow_chip_popover_sets_speed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, v, cx) = chrome_viewer(cx, d.path());
    let status = v.read_with(cx, |v, _| v.status());
    assert!(status.starts_with("3 s"), "{status}");
    cx.update(|window, cx| window.click("viewer-slideshow", cx));
    frames(cx);
    assert!(
        cx.update(|window, _| window.try_find("viewer-slideshow-menu"))
            .is_some()
    );
    // the far right of the speed slider is the fastest step
    let bounds = cx.update(|window, _| window.find("viewer-speed").bounds());
    cx.update(|window, cx| {
        window.click_at(
            "viewer-speed",
            point(bounds.size.width - px(1.), bounds.size.height / 2.),
            cx,
        );
    });
    frames(cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs.interval), 250);
    assert_eq!(
        view.read_with(cx, |app, _| app.prefs.viewer.interval),
        250,
        "the app saves it"
    );
    // the keys move the popover's controls along
    keys("[", cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs.interval), 500);
    keys("escape", cx);
    assert!(
        cx.update(|window, _| window.try_find("viewer-slideshow-menu"))
            .is_none(),
        "Esc closes the popover first"
    );
    assert!(viewer(&view, cx).is_some(), "and leaves the viewer open");
    keys("right", cx);
    assert_eq!(index(&v, cx), 1, "the keyboard is back on the viewer");
}

/// The viewer is dark in both themes, so its accent is the dark one: with Graphite in Light (a near-black accent) the
/// current filmstrip tile's ring still stands out from the near-black stage.
#[gpui_kit::test]
fn current_strip_ring_shows_with_graphite_in_light(cx: &mut TestAppContext) {
    use mezzotint_app::look::{self, Accent, Look, ThemePref};
    let d = tempfile::tempdir().unwrap();
    let (_, _, cx) = chrome_viewer(cx, d.path());
    cx.update(|window, cx| {
        let look = Look {
            theme: ThemePref::Light,
            accent: Accent::Graphite,
            ..Look::default()
        };
        look::apply(look, window.appearance(), cx);
    });
    frames(cx);
    let ring = cx.update(|window, cx| {
        window.render_frame(cx);
        let b = window.find(("strip-tile", 0usize)).bounds();
        let sf = window.scale_factor();
        let near = |a: f32, b: f32| (a - b).abs() < 1.;
        window
            .painted_quads()
            .iter()
            .find(|q| {
                near(q.bounds.origin.x.0, f32::from(b.origin.x) * sf)
                    && near(q.bounds.origin.y.0, f32::from(b.origin.y) * sf)
                    && q.border_widths.top.0 > 0.
            })
            .map(|q| q.border_color)
            .expect("the current tile has a ring")
    });
    let contrast = look::contrast(ring.to_rgb(), look::STAGE.to_rgb());
    assert!(contrast >= 3., "the ring on the stage: {contrast} ({ring:?})");
}

/// A JPEG XL picture lists, thumbnails and opens at full size through the one decode path (ADR 0024).
#[gpui_kit::test]
fn viewer_opens_jxl(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let jxl = include_bytes!("../../mezzotint-core/tests/fixtures/pictures/small.jxl");
    common::add_picture(&data, "alpha", jxl, "jxl", (16, 12));
    let (view, grid, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    let at = grid.read_with(cx, |g, _| {
        g.shown
            .iter()
            .position(|&i| {
                g.items[i]
                    .1
                    .file
                    .rsplit_once('.')
                    .is_some_and(|(_, e)| e.eq_ignore_ascii_case("jxl"))
            })
            .expect("the JPEG XL picture is listed")
    });
    let v = view_at(&view, at, cx);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while v.read_with(cx, |v, _| v.shown_kind()) != Some(mezzotint_app::preload::Kind::Full) {
        assert!(
            std::time::Instant::now() < deadline,
            "the JPEG XL picture never decoded"
        );
        std::thread::sleep(Duration::from_millis(10));
        frames(cx);
    }
    let shown = v.read_with(cx, |v, _| v.shown()).unwrap();
    assert_eq!(image_size(&shown), (16, 12));
}

/// Review 2026-12-02 (M29): the picture area's size is only learned while a frame is drawn, and a notify then asks
/// for no frame of its own, so a new size drew nothing new until something else asked. Learning one asks for the
/// next frame, as the compare view's panes do (`learned_pane_size_asks_for_a_frame`).
#[gpui_kit::test]
fn learned_area_asks_for_a_frame(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    let (view, _grid, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    let v = view_at(&view, 0, cx);
    // nothing else wants a frame now
    for _ in 0..8 {
        if cx.update(gpui_kit::Window::simulate_next_frame) == 0 {
            break;
        }
        frames(cx);
    }
    assert_eq!(cx.update(gpui_kit::Window::simulate_next_frame), 0, "settled");
    let before = v.read_with(cx, |v, _| v.area);
    cx.simulate_resize(gpui_kit::size(px(1100.), px(700.)));
    cx.update(|window, cx| {
        gpui_kit::base::test_support::begin_frame(window);
        window.render_frame(cx);
    });
    assert_ne!(
        v.read_with(cx, |v, _| v.area),
        before,
        "the new size learned while drawing"
    );
    assert!(
        cx.update(gpui_kit::Window::simulate_next_frame) > 0,
        "learning it asks for a frame drawn at that size"
    );
}

/// With motion allowed, the viewer opens out of the tile clicked: the picture grows over a darkening stage, and the
/// overlay goes once it lands, leaving the viewer as it always was.
#[gpui_kit::test]
fn opens_out_of_its_tile(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 3)]);
    cx.update(|cx| {
        cx.set_global(mezzotint_app::thumbs::QaKnobs {
            moving: true,
            ..mezzotint_app::thumbs::QaKnobs::default()
        });
    });
    let (view, grid, cx) = open(cx, &data, d.path(), &[], Screen::Gallery("alpha".into()));
    // the tile's thumbnail is decoded on its own thread: wait (real time) until the grid draws it
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !matches!(
        grid.update(cx, |g, cx| g.painted(0, cx)),
        Tile::Ready(_) | Tile::Placeholder(_)
    ) {
        assert!(std::time::Instant::now() < deadline, "the thumbnail never came");
        std::thread::sleep(Duration::from_millis(10));
        frames(cx);
    }
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    cx.update(TestWindowExt::render_frame);
    assert!(
        cx.debug_bounds("zoom-in").is_some(),
        "the picture grows out of its tile"
    );
    cx.executor()
        .advance_clock(mezzotint_app::warmth::ZOOM_IN + Duration::from_millis(50));
    frames(cx);
    assert!(cx.debug_bounds("zoom-in").is_none(), "gone once it lands");
    assert!(viewer(&view, cx).is_some(), "the viewer stays");
}

/// In a test build (and under reduce motion) nothing animates: the viewer opens at once, as the screenshots need.
#[gpui_kit::test]
fn opens_at_once_when_still(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_, _, cx) = chrome_viewer(cx, d.path());
    assert!(cx.debug_bounds("zoom-in").is_none());
}
