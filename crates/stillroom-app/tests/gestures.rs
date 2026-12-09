//! Turning and mirroring the view, and the mouse and trackpad: swipe, pinch, the wheel, the side buttons and a
//! double-click.
#![allow(clippy::unwrap_used, clippy::many_single_char_names)]

use crate::common;

use common::{env, library_painted, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    Entity, Modifiers, MouseButton, MouseDownEvent, NavigationDirection, PinchEvent, ScrollDelta, ScrollEvent,
    TestAppContext, TouchPhase, VisualTestContext, point, px,
};
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, Rgba, RgbaImage};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use stillroom_app::app::{Screen, StillroomApp};
use stillroom_app::gestures::{
    Dir, DoubleClick, GESTURE_GAP, GesturePrefs, SWIPE_AT, Swipe, WHEEL_TURN, Wheel, wheel_turn,
};
use stillroom_app::prefs::Prefs;
use stillroom_app::viewer::{Viewer, image_size};
use stillroom_app::zoom::{Orient, oriented};
use stillroom_core::key::content_id;
use stillroom_core::stored::write_stored;

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn keys(k: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(k);
    frames(cx);
}

/// Pictures 160 x 80, red on the left half and blue on the right.
fn halves(_: usize, c: [u8; 3]) -> image::RgbImage {
    image::RgbImage::from_fn(160, 80, |x, _| {
        if x < 80 {
            image::Rgb([255, c[0], 0])
        } else {
            image::Rgb([0, c[0], 255])
        }
    })
}

fn open_viewer<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    at: usize,
) -> (Entity<StillroomApp>, Entity<Viewer>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    cx.update(|window, _| window.activate_window());
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", at), cx));
    frames(cx);
    let v = view
        .read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer opened");
    (view, v, cx)
}

fn dims(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> (u32, u32) {
    v.read_with(cx, |v, _| image_size(&v.shown().unwrap()))
}

/// The shown picture's pixel at (x, y) as RGB.
fn pixel(v: &Entity<Viewer>, x: u32, y: u32, cx: &mut VisualTestContext) -> [u8; 3] {
    let [r, _, b] = pixel_rgb(v, x, y, cx);
    [r, 0, b]
}

fn pixel_rgb(v: &Entity<Viewer>, x: u32, y: u32, cx: &mut VisualTestContext) -> [u8; 3] {
    v.read_with(cx, |v, _| {
        let img = v.shown().unwrap();
        let (w, _) = image_size(&img);
        let b = img.as_bytes(0).unwrap();
        let at = ((y * w + x) * 4) as usize;
        [b[at + 2], b[at + 1], b[at]]
    })
}

/// Runs the executor until the shown picture is `want` big (the turned copy is decoded off the UI thread).
fn until_dims(v: &Entity<Viewer>, want: (u32, u32), cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        frames(cx);
        if v.read_with(cx, |v, _| v.shown().map(|i| image_size(&i))) == Some(want) {
            return;
        }
        assert!(Instant::now() < deadline, "never became {want:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn index(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> usize {
    v.read_with(cx, |v, _| v.index)
}

fn scroll(cx: &mut VisualTestContext, v: &Entity<Viewer>, delta: ScrollDelta, phase: TouchPhase, ctrl: bool) {
    let _ = v;
    let centre = cx.debug_bounds("viewer-stage").unwrap().center();
    cx.simulate_event(ScrollEvent {
        position: centre,
        delta,
        modifiers: Modifiers {
            control: ctrl,
            ..Modifiers::default()
        },
        touch_phase: phase,
        ..Default::default()
    });
    frames(cx);
}

fn pix(x: f32, y: f32) -> ScrollDelta {
    ScrollDelta::Pixels(point(px(x), px(y)))
}

#[test]
fn orient_table() {
    let o = Orient::default();
    assert_eq!(o.cw().cw().cw().cw(), o);
    assert_eq!(o.ccw().ccw().ccw().ccw(), o);
    assert_eq!(o.cw().ccw(), o);
    assert_eq!(o.flip().flip(), o);
    // a flip after a turn is a flip of what is seen: turning again undoes it from the other side
    for q in 0..4u8 {
        for m in [false, true] {
            let o = Orient {
                quarter_turns: q,
                mirrored: m,
            };
            assert_eq!(o.flip().flip(), o);
            assert_eq!(o.cw().ccw(), o);
        }
    }
    assert_eq!(o.dims((3, 5)), (3, 5));
    assert_eq!(o.cw().dims((3, 5)), (5, 3));
    assert_eq!(o.cw().cw().dims((3, 5)), (3, 5));
    assert_eq!(o.cw().cw().cw().dims((3, 5)), (5, 3));
    assert_eq!(o.flip().dims((3, 5)), (3, 5));
    assert_eq!(o.flip().cw().dims((3, 5)), (5, 3));
}

#[test]
fn oriented_pixels() {
    // 2 x 1: A B
    let (a, b) = (Rgba([1, 0, 0, 255]), Rgba([2, 0, 0, 255]));
    let mut img = RgbaImage::new(2, 1);
    img.put_pixel(0, 0, a);
    img.put_pixel(1, 0, b);
    let cells = |o: Orient| -> Vec<u8> { oriented(img.clone(), o).pixels().map(|p| p.0[0]).collect() };
    let o = Orient::default();
    assert_eq!(oriented(img.clone(), o).dimensions(), (2, 1));
    assert_eq!(cells(o), [1, 2]);
    assert_eq!(cells(o.flip()), [2, 1], "mirrored left to right");
    assert_eq!(oriented(img.clone(), o.cw()).dimensions(), (1, 2));
    assert_eq!(cells(o.cw()), [1, 2], "clockwise: A on top");
    assert_eq!(cells(o.ccw()), [2, 1], "anticlockwise: B on top");
    assert_eq!(cells(o.cw().cw()), [2, 1], "upside down");
    // flip then turn clockwise: B A, then B on top
    assert_eq!(cells(o.flip().cw()), [2, 1]);
    // turn then flip, as seen: A on top, flipped left to right of a 1 x 2 is the same column
    assert_eq!(cells(o.cw().flip()), [1, 2]);
}

fn library_of(d: &Path, n: usize) -> PathBuf {
    library_painted(d, None, &[("alpha", n)], &halves)
}

#[gpui_kit::test]
fn rotate_flip_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    until_dims(&v, (160, 80), cx);
    assert_eq!(pixel(&v, 0, 0, cx), [255, 0, 0]);
    keys("r", cx);
    until_dims(&v, (80, 160), cx);
    assert_eq!(v.read_with(cx, |v, _| v.turned()), Orient::default().cw());
    assert_eq!(pixel(&v, 0, 0, cx), [255, 0, 0], "clockwise: the left half is on top");
    assert_eq!(pixel(&v, 0, 159, cx), [0, 0, 255]);
    // the layout follows the turned picture: fitted as a tall one, centred
    let stage = cx.debug_bounds("viewer-stage").unwrap();
    let (sw, sh) = (stage.size.width.as_f32(), stage.size.height.as_f32());
    let view = v.read_with(cx, |v, _| v.view);
    let tall = (sw / 80.0).min(sh / 160.0);
    assert!((view.scale - tall).abs() < 1e-3, "{view:?} in {sw} x {sh}");
    assert!((view.offset.0 - (sw - 80.0 * tall) / 2.0).abs() < 0.5, "{view:?}");
    keys("shift-r", cx);
    until_dims(&v, (160, 80), cx);
    assert_eq!(pixel(&v, 0, 0, cx), [255, 0, 0]);
    keys("x", cx);
    until_dims(&v, (160, 80), cx);
    assert_eq!(pixel(&v, 0, 0, cx), [0, 0, 255], "mirrored left to right");
    keys("r", cx);
    until_dims(&v, (80, 160), cx);
    // the next picture opens upright; back again, it is still turned
    keys("right", cx);
    until_dims(&v, (160, 80), cx);
    assert_eq!(v.read_with(cx, |v, _| v.turned()), Orient::default());
    assert_eq!(pixel(&v, 0, 0, cx), [255, 0, 0]);
    keys("left", cx);
    until_dims(&v, (80, 160), cx);
    assert_eq!(index(&v, cx), 0);
    // a turn undone by turning back is upright again
    keys("shift-r", cx);
    keys("x", cx);
    until_dims(&v, (160, 80), cx);
    assert_eq!(v.read_with(cx, |v, _| v.turned()), Orient::default());
}

#[gpui_kit::test]
fn turned_picture_is_upright_after_reopening(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 2);
    let (view, v, cx) = open_viewer(cx, &data, d.path(), 0);
    keys("r", cx);
    until_dims(&v, (80, 160), cx);
    keys("escape", cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_none()));
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let v = view.read_with(cx, |app, _| app.viewer.clone()).unwrap();
    until_dims(&v, (160, 80), cx);
    assert_eq!(v.read_with(cx, |v, _| v.turned()), Orient::default());
}

/// Every file under `dir` with its size and modified time.
fn listing(dir: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let m = e.metadata().unwrap();
            if m.is_dir() {
                todo.push(e.path());
            } else {
                out.push((e.path(), m.len(), m.modified().unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[gpui_kit::test]
fn rotation_never_writes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 2);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    until_dims(&v, (160, 80), cx);
    let before = listing(&data);
    for k in ["r", "x", "shift-r", "r"] {
        keys(k, cx);
    }
    until_dims(&v, (80, 160), cx);
    assert_eq!(
        listing(&data),
        before,
        "bytes, times and the folder's listing are as they were"
    );
}

fn tall_gif(d: &Path) -> PathBuf {
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut out, 30);
        enc.set_repeat(Repeat::Infinite).unwrap();
        for k in 0..3u8 {
            let frame = RgbaImage::from_fn(160, 80, |x, _| {
                if x < 80 {
                    Rgba([200 + k, 0, 0, 255])
                } else {
                    Rgba([0, 0, 200, 255])
                }
            });
            enc.encode_frame(Frame::from_parts(frame, 0, 0, Delay::from_numer_denom_ms(100, 1)))
                .unwrap();
        }
    }
    let data = d.join("data");
    let gdir = data.join("images/alpha");
    std::fs::create_dir_all(&gdir).unwrap();
    let file = format!("{}.gif", content_id(&out, None));
    write_stored(&gdir.join(&file), &out, None).unwrap();
    let meta = json!({ "sources": [{ "url": "https://example.org/a", "scrapedAt": "2026-01-01T10:00:00.000Z" }],
                       "files": [{ "file": file, "width": 16, "height": 8, "offset": 0 }] });
    write_stored(&gdir.join("gallery.json"), meta.to_string().as_bytes(), None).unwrap();
    data
}

#[gpui_kit::test]
fn animation_turns(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = tall_gif(d.path());
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    let deadline = Instant::now() + Duration::from_secs(20);
    // the animation is up, and its frames upright
    loop {
        cx.run_until_parked();
        v.update(cx, Viewer::pull_frames);
        if v.read_with(cx, |v, _| v.frames().is_some_and(|f| !f.waiting())) {
            break;
        }
        assert!(Instant::now() < deadline, "no animation");
        std::thread::sleep(Duration::from_millis(2));
    }
    frames(cx);
    assert_eq!(dims(&v, cx), (160, 80));
    keys("r", cx);
    loop {
        cx.run_until_parked();
        v.update(cx, Viewer::pull_frames);
        let turned = v.read_with(cx, |v, _| {
            v.frames().is_some_and(|f| !f.waiting()) && image_size(&v.shown().unwrap()) == (80, 160)
        });
        if turned {
            break;
        }
        assert!(Instant::now() < deadline, "the frames never turned");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(pixel(&v, 0, 0, cx)[0] >= 200, "the red half is on top");
    assert_eq!(pixel(&v, 0, 159, cx), [0, 0, 200]);
}

#[test]
fn swipe_table() {
    let at = SWIPE_AT;
    // each event 10 ms after the one before, on a clock the test moves
    let t0 = Instant::now();
    let clock = std::cell::Cell::new(t0);
    let tick = || {
        clock.set(clock.get() + Duration::from_millis(10));
        clock.get()
    };
    let pause = || clock.set(clock.get() + GESTURE_GAP);
    let mut s = Swipe::default();
    // short of the distance: nothing
    assert_eq!(s.feed((-at / 2.0, 0.0), TouchPhase::Started, tick()), None);
    // past it: one answer, then none for the rest of the gesture
    assert_eq!(s.feed((-at, 0.0), TouchPhase::Moved, tick()), Some(Dir::Next));
    assert_eq!(s.feed((-at, 0.0), TouchPhase::Moved, tick()), None);
    assert_eq!(s.feed((-at, 0.0), TouchPhase::Ended, tick()), None);
    // a new gesture can answer again, to the right
    assert_eq!(s.feed((at + 1.0, 0.0), TouchPhase::Started, tick()), Some(Dir::Prev));
    assert_eq!(s.feed((0.0, 0.0), TouchPhase::Ended, tick()), None);
    // vertical-dominant: none, however far
    let mut s = Swipe::default();
    assert_eq!(s.feed((-at, at), TouchPhase::Started, tick()), None);
    assert_eq!(s.feed((-at, at), TouchPhase::Moved, tick()), None);
    assert_eq!(s.feed((0.0, 0.0), TouchPhase::Ended, tick()), None);
    // many small steps add up (a gesture after a pause, its start never sent)
    pause();
    let mut got = Vec::new();
    for _ in 0..20 {
        got.extend(s.feed((-10.0, 1.0), TouchPhase::Moved, tick()));
    }
    assert_eq!(got, [Dir::Next], "once, across the steps");
    // a cancelled gesture forgets its travel
    let mut s = Swipe::default();
    assert_eq!(s.feed((-at * 0.9, 0.0), TouchPhase::Started, tick()), None);
    assert_eq!(s.feed((0.0, 0.0), TouchPhase::Cancelled, tick()), None);
    assert_eq!(s.feed((-at * 0.9, 0.0), TouchPhase::Started, tick()), None);
    // Wayland: every event is Moved, no start or end; gestures apart by a pause answer once each
    let mut s = Swipe::default();
    let mut got = Vec::new();
    for _ in 0..3 {
        pause();
        for _ in 0..10 {
            got.extend(s.feed((-30.0, 0.0), TouchPhase::Moved, tick()));
        }
    }
    assert_eq!(got, [Dir::Next; 3], "one page per gesture");
    // and vertical travel (a zoom) in an earlier gesture doesn't hold a later swipe back
    let mut s = Swipe::default();
    for _ in 0..30 {
        assert_eq!(s.feed((0.0, 40.0), TouchPhase::Moved, tick()), None);
    }
    pause();
    let got: Vec<_> = (0..5)
        .filter_map(|_| s.feed((-30.0, 0.0), TouchPhase::Moved, tick()))
        .collect();
    assert_eq!(got, [Dir::Next]);
    // macOS: a quick flick that turned a page, then its momentum as Moved after Ended: exactly one page
    let mut s = Swipe::default();
    let mut got = Vec::new();
    got.extend(s.feed((-60.0, 0.0), TouchPhase::Started, tick()));
    got.extend(s.feed((-60.0, 0.0), TouchPhase::Moved, tick()));
    got.extend(s.feed((0.0, 0.0), TouchPhase::Ended, tick()));
    for k in 0..30u8 {
        got.extend(s.feed((-120.0 / (f32::from(k) + 1.0), 0.0), TouchPhase::Moved, tick()));
    }
    assert_eq!(got, [Dir::Next], "momentum turns nothing");
    // momentum after a slow drag that turned nothing turns nothing either
    let mut s = Swipe::default();
    let mut got = Vec::new();
    got.extend(s.feed((-30.0, 0.0), TouchPhase::Started, tick()));
    got.extend(s.feed((0.0, 0.0), TouchPhase::Ended, tick()));
    for _ in 0..10 {
        got.extend(s.feed((-60.0, 0.0), TouchPhase::Moved, tick()));
    }
    assert!(got.is_empty(), "{got:?}");
    // and the Turn wheel: a notch is a picture, precise travel adds up
    let mut acc = 0.0;
    assert_eq!(
        wheel_turn(&mut acc, ScrollDelta::Lines(point(0.0, -1.0))),
        Some(Dir::Next)
    );
    assert_eq!(
        wheel_turn(&mut acc, ScrollDelta::Lines(point(0.0, 1.0))),
        Some(Dir::Prev)
    );
    assert_eq!(wheel_turn(&mut acc, pix(0.0, -WHEEL_TURN / 2.0)), None);
    assert_eq!(wheel_turn(&mut acc, pix(0.0, -WHEEL_TURN / 2.0)), Some(Dir::Next));
    assert_eq!(
        wheel_turn(&mut acc, pix(0.0, -WHEEL_TURN / 2.0)),
        None,
        "the count starts afresh"
    );
}

#[gpui_kit::test]
fn swipe_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    keys("right", cx);
    scroll(cx, &v, pix(-SWIPE_AT * 1.5, 0.0), TouchPhase::Started, false);
    assert_eq!(index(&v, cx), 2, "a swipe left shows the next picture");
    scroll(cx, &v, pix(-SWIPE_AT, 0.0), TouchPhase::Moved, false);
    assert_eq!(index(&v, cx), 2, "once per gesture");
    scroll(cx, &v, pix(0.0, 0.0), TouchPhase::Ended, false);
    scroll(cx, &v, pix(SWIPE_AT * 1.5, 0.0), TouchPhase::Started, false);
    assert_eq!(index(&v, cx), 1, "a swipe right shows the previous one");
    scroll(cx, &v, pix(0.0, 0.0), TouchPhase::Ended, false);
    assert!(!v.read_with(cx, |v, _| v.zoomed), "a swipe doesn't zoom");
    // a vertical scroll still zooms, and doesn't turn the page
    scroll(cx, &v, pix(0.0, 50.0), TouchPhase::Started, false);
    assert_eq!(index(&v, cx), 1);
    assert!(v.read_with(cx, |v, _| v.zoomed));
}

#[gpui_kit::test]
fn swipe_off_when_zoomed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3);
    let (view, v, cx) = open_viewer(cx, &data, d.path(), 0);
    keys("right", cx);
    until_dims(&v, (160, 80), cx);
    // zoomed past fit
    scroll(cx, &v, pix(0.0, 200.0), TouchPhase::Started, false);
    scroll(cx, &v, pix(0.0, 0.0), TouchPhase::Ended, false);
    scroll(cx, &v, pix(-SWIPE_AT * 2.0, 0.0), TouchPhase::Started, false);
    assert_eq!(index(&v, cx), 1, "a zoomed picture isn't swiped away");
    scroll(cx, &v, pix(0.0, 0.0), TouchPhase::Ended, false);
    // in Fill, overflowing but not zoomed by hand: the swipe works
    keys("escape", cx);
    keys("f", cx);
    assert!(!v.read_with(cx, |v, _| v.zoomed));
    scroll(cx, &v, pix(-SWIPE_AT * 2.0, 0.0), TouchPhase::Started, false);
    assert_eq!(index(&v, cx), 2, "Fill swipes");
    scroll(cx, &v, pix(0.0, 0.0), TouchPhase::Ended, false);
    keys("left", cx);
    // off in Settings: no swipe either
    view.update(cx, |app, cx| {
        app.set_gestures(
            GesturePrefs {
                swipe: false,
                ..app.prefs.gestures
            },
            cx,
        );
    });
    keys("escape", cx);
    scroll(cx, &v, pix(-SWIPE_AT * 2.0, 0.0), TouchPhase::Started, false);
    assert_eq!(index(&v, cx), 1, "the setting is off");
}

#[gpui_kit::test]
fn pinch_zooms(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 2);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    until_dims(&v, (160, 80), cx);
    let before = v.read_with(cx, |v, _| v.view);
    let b = cx.debug_bounds("viewer-stage").unwrap();
    let at = b.center() + point(px(30.), px(0.));
    // a pinch's start and end move nothing: nothing is zoomed by them
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(PinchEvent {
            position: at,
            delta: 0.0,
            modifiers: Modifiers::default(),
            phase,
        });
        frames(cx);
    }
    assert!(!v.read_with(cx, |v, _| v.zoomed), "an empty pinch zooms nothing");
    cx.simulate_event(PinchEvent {
        position: at,
        delta: -0.5,
        modifiers: Modifiers::default(),
        phase: TouchPhase::Moved,
    });
    frames(cx);
    let after = v.read_with(cx, |v, _| {
        assert!(v.zoomed);
        v.view
    });
    assert!((after.scale / before.scale - 0.5).abs() < 1e-4, "{before:?} {after:?}");
    // the point under the pinch's centre stays where it was
    let area_at = at - b.origin;
    let (px_, py_) = (area_at.x.as_f32(), area_at.y.as_f32());
    let pic =
        |view: stillroom_app::zoom::View| ((px_ - view.offset.0) / view.scale, (py_ - view.offset.1) / view.scale);
    let (p0, p1) = (pic(before), pic(after));
    assert!((p0.0 - p1.0).abs() < 1e-3 && (p0.1 - p1.1).abs() < 1e-3);
}

#[gpui_kit::test]
fn wheel_turn_setting(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 4);
    let (view, v, cx) = open_viewer(cx, &data, d.path(), 0);
    keys("right", cx);
    // the default: the wheel zooms
    scroll(cx, &v, ScrollDelta::Lines(point(0.0, 1.0)), TouchPhase::Moved, false);
    assert_eq!(index(&v, cx), 1);
    assert!(v.read_with(cx, |v, _| v.zoomed));
    keys("escape", cx);
    view.update(cx, |app, cx| {
        app.set_gestures(
            GesturePrefs {
                wheel: Wheel::Turn,
                ..app.prefs.gestures
            },
            cx,
        );
    });
    scroll(cx, &v, ScrollDelta::Lines(point(0.0, -1.0)), TouchPhase::Moved, false);
    assert_eq!(index(&v, cx), 2, "a notch down: the next picture");
    assert!(!v.read_with(cx, |v, _| v.zoomed));
    scroll(cx, &v, ScrollDelta::Lines(point(0.0, 1.0)), TouchPhase::Moved, false);
    assert_eq!(index(&v, cx), 1, "a notch up: the previous one");
    // Ctrl+wheel still zooms
    scroll(cx, &v, ScrollDelta::Lines(point(0.0, 1.0)), TouchPhase::Moved, true);
    assert_eq!(index(&v, cx), 1);
    assert!(v.read_with(cx, |v, _| v.zoomed));
    // the setting is saved
    let saved = view.read_with(cx, |app, _| app.prefs.gestures);
    assert_eq!(saved.wheel, Wheel::Turn);
    // precise travel left over on one picture doesn't count on the next
    scroll(cx, &v, pix(0.0, -WHEEL_TURN * 0.75), TouchPhase::Moved, false);
    assert_eq!(index(&v, cx), 1);
    keys("right", cx);
    scroll(cx, &v, pix(0.0, -WHEEL_TURN * 0.75), TouchPhase::Moved, false);
    assert_eq!(index(&v, cx), 2, "the count starts afresh on a new picture");
}

#[gpui_kit::test]
fn turning_rows_grey_on_a_video(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 1);
    let gdir = data.join("images/alpha");
    std::fs::write(gdir.join("000000000000.webm"), b"not really a video").unwrap();
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    let video = v.read_with(cx, |v, _| {
        v.items
            .iter()
            .position(|(_, p)| stillroom_core::gallery::is_video(&p.file))
            .unwrap()
    });
    let rows = ["viewer.rotate_cw", "viewer.rotate_ccw", "viewer.flip"];
    v.update(cx, |v, cx| v.go_to(1 - video, cx));
    assert!(v.read_with(cx, |v, _| rows.iter().all(|r| v.menu_enabled(r))));
    v.update(cx, |v, cx| v.go_to(video, cx));
    frames(cx);
    assert!(
        v.read_with(cx, |v, _| rows.iter().all(|r| !v.menu_enabled(r))),
        "a video isn't turned: its rows are greyed"
    );
}

#[gpui_kit::test]
fn double_click_setting(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 2);
    let (view, v, cx) = open_viewer(cx, &data, d.path(), 0);
    let centre = cx.debug_bounds("viewer-stage").unwrap().center();
    let double = MouseDownEvent {
        position: centre,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    };
    cx.simulate_event(double.clone());
    frames(cx);
    assert_eq!(v.read_with(cx, |v, _| v.view.scale), 1.0, "Actual size by default");
    assert!(!cx.update(|window, _| window.is_fullscreen()));
    cx.simulate_event(double.clone());
    frames(cx);
    view.update(cx, |app, cx| {
        app.set_gestures(
            GesturePrefs {
                double_click: DoubleClick::FullScreen,
                ..app.prefs.gestures
            },
            cx,
        );
    });
    cx.simulate_event(double);
    frames(cx);
    assert!(cx.update(|window, _| window.is_fullscreen()), "Full screen");
}

#[gpui_kit::test]
fn nav_buttons(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    keys("right", cx);
    let centre = cx.debug_bounds("viewer-stage").unwrap().center();
    let press = |cx: &mut VisualTestContext, d: NavigationDirection| {
        cx.simulate_event(MouseDownEvent {
            position: centre,
            button: MouseButton::Navigate(d),
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });
        frames(cx);
    };
    press(cx, NavigationDirection::Forward);
    assert_eq!(index(&v, cx), 2);
    press(cx, NavigationDirection::Back);
    press(cx, NavigationDirection::Back);
    assert_eq!(index(&v, cx), 0);
}

#[gpui_kit::test]
fn every_action_dispatches(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 2);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    for (id, want) in [
        ("viewer.rotate_cw", Orient::default().cw()),
        ("viewer.rotate_ccw", Orient::default()),
        ("viewer.flip", Orient::default().flip()),
    ] {
        let def = stillroom_app::actions::find(id).unwrap();
        cx.update(|window, cx| window.dispatch_action((def.make)(), cx));
        frames(cx);
        assert_eq!(v.read_with(cx, |v, _| v.turned()), want, "{id}");
    }
    // in the right-click menu too
    assert!(stillroom_app::actions::VIEWER_MENU.contains(&"viewer.flip"));
}

#[test]
fn gesture_prefs_saved() {
    // an old prefs.json without `gestures` reads the defaults
    let defaults = GesturePrefs::default();
    assert_eq!(
        (defaults.wheel, defaults.double_click, defaults.swipe),
        (Wheel::Zoom, DoubleClick::ActualSize, true)
    );
    let p = Prefs {
        gestures: GesturePrefs {
            wheel: Wheel::Turn,
            double_click: DoubleClick::FullScreen,
            swipe: false,
        },
        ..Prefs::default()
    };
    let text = serde_json::to_value(&p).unwrap();
    assert_eq!(
        text["gestures"],
        json!({ "wheel": "turn", "doubleClick": "fullScreen", "swipe": false })
    );
    let mut old = text.clone();
    old.as_object_mut().unwrap().remove("gestures");
    let read: Prefs = serde_json::from_value(old).unwrap();
    assert_eq!(read.gestures, defaults);
    // a half-written section keeps the rest
    let part: GesturePrefs = serde_json::from_value(json!({ "wheel": "turn" })).unwrap();
    assert_eq!((part.wheel, part.swipe), (Wheel::Turn, true));
}
