//! Reading a gallery: the two-page spread and the vertical strip, their maths, their keys and their memory.
#![allow(clippy::unwrap_used, clippy::cast_precision_loss, clippy::float_cmp)]

use crate::common;

use common::{env, library_painted, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, Modifiers, MouseMoveEvent, TestAppContext, VisualTestContext, point};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::preload::Kind;
use mezzotint_app::reading::{Mode, SpreadPrefs, current, spread_of, spreads, strip_offsets, visible};
use mezzotint_app::strip_view::Strip;
use mezzotint_app::viewer::{Viewer, image_size};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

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

/// `n` pictures `w` x `h` in gallery "alpha".
fn library_of(d: &Path, n: usize, w: u32, h: u32) -> PathBuf {
    library_painted(d, None, &[("alpha", n)], &|i, c| {
        image::RgbImage::from_pixel(w, h, image::Rgb([c[0], c[1], u8::try_from(i % 251).unwrap()]))
    })
}

fn open_viewer<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    at: usize,
) -> (Entity<MezzotintApp>, Entity<Viewer>, &'a mut VisualTestContext) {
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

fn starred(v: &Entity<Viewer>, i: usize, cx: &mut VisualTestContext) -> bool {
    v.read_with(cx, |v, _| v.items[i].1.starred)
}

fn pointer_at(x: f32, y: f32, cx: &mut VisualTestContext) {
    cx.simulate_event(MouseMoveEvent {
        position: point(gpui_kit::px(x), gpui_kit::px(y)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
    frames(cx);
}

#[test]
fn spreads_table() {
    let none: Vec<(usize, Option<usize>)> = Vec::new();
    assert_eq!(spreads(0, true), none);
    assert_eq!(spreads(0, false), none);
    assert_eq!(spreads(1, true), [(0, None)]);
    assert_eq!(spreads(1, false), [(0, None)]);
    assert_eq!(spreads(2, true), [(0, None), (1, None)]);
    assert_eq!(spreads(2, false), [(0, Some(1))]);
    assert_eq!(spreads(3, true), [(0, None), (1, Some(2))]);
    assert_eq!(spreads(3, false), [(0, Some(1)), (2, None)]);
    assert_eq!(spreads(4, true), [(0, None), (1, Some(2)), (3, None)]);
    assert_eq!(spreads(4, false), [(0, Some(1)), (2, Some(3))]);
    assert_eq!(spreads(5, true), [(0, None), (1, Some(2)), (3, Some(4))]);
    assert_eq!(spreads(5, false), [(0, Some(1)), (2, Some(3)), (4, None)]);
}

#[test]
fn spread_of_table() {
    for n in 0..=7 {
        for cover in [true, false] {
            let all = spreads(n, cover);
            for i in 0..n {
                let s = spread_of(i, n, cover);
                let (a, b) = all[s];
                assert!(
                    a == i || b == Some(i),
                    "n {n} cover {cover}: {i} on spread {s} {:?}",
                    all[s]
                );
            }
        }
    }
    assert_eq!(spread_of(9, 5, true), 2, "past the end: the last spread");
    assert_eq!(spread_of(0, 0, true), 0);
}

#[test]
fn strip_offsets_table() {
    assert_eq!(strip_offsets(&[], 100.0, 4.0), [0.0]);
    // 2:1 is half as tall as wide, 1:2 twice; unknown or zero-wide sizes are square
    assert_eq!(
        strip_offsets(&[Some((200, 100)), Some((50, 100)), None, Some((0, 7))], 100.0, 0.0),
        [0.0, 50.0, 250.0, 350.0, 450.0]
    );
    assert_eq!(
        strip_offsets(&[Some((200, 100)), Some((200, 100))], 100.0, 8.0),
        [0.0, 58.0, 116.0],
        "a gap under each"
    );
    // a listed height of 0 is no size known: square, never a slot no one sees
    assert_eq!(strip_offsets(&[Some((200, 0))], 100.0, 0.0), [0.0, 100.0]);
}

/// A long strip keeps every pixel of a scroll: positions are f64, so 3 px of trackpad 80 M px down still move it.
#[test]
fn long_strip_scrolls_finely() {
    let mut s = Strip::at(0);
    s.layout(1280.0, 800.0, || vec![Some((1000, 1400)); 50_000]);
    assert!(s.offsets().last().copied().unwrap() > 80e6);
    s.scroll_to(80_000_000.0);
    let before = s.scroll();
    s.scroll_by(3.0);
    assert_eq!(s.scroll() - before, 3.0, "3 px of trackpad scroll at {before}");
}

#[test]
fn current_table() {
    let off = [0.0, 100.0, 300.0, 350.0, 1000.0];
    // the line a third of the way down a 300 px screen: 100 px under the top
    assert_eq!(
        current(&off, 0.0, 300.0),
        1,
        "the line lies on the second picture's top"
    );
    assert_eq!(current(&off, -10.0, 300.0), 0);
    assert_eq!(current(&off, 150.0, 300.0), 1);
    assert_eq!(current(&off, 210.0, 300.0), 2);
    assert_eq!(current(&off, 260.0, 300.0), 3);
    assert_eq!(current(&off, 5000.0, 300.0), 3, "past the end: the last");
    assert_eq!(current(&[0.0], 0.0, 300.0), 0, "no pictures");
    // scrolled to the end: the last, however short
    let short = [0.0, 100.0, 200.0, 250.0, 260.0];
    assert_eq!(current(&short, 159.0, 100.0), 1);
    assert_eq!(current(&short, 160.0, 100.0), 3);
    assert_eq!(visible(&off, 0.0, 300.0), 0..2);
    assert_eq!(visible(&off, 0.0, 301.0), 0..3);
    assert_eq!(visible(&off, 320.0, 30.0), 2..3);
    assert_eq!(visible(&[0.0], 0.0, 300.0), 0..0);
}

#[gpui_kit::test]
fn spread_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 5, 160, 200);
    let (app, v, cx) = open_viewer(cx, &data, d.path(), 1);
    keys("v", cx);
    assert_eq!(v.read_with(cx, |v, _| v.mode()), Mode::Spread);
    // the cover is alone, so picture 1 opens beside picture 2
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [1, 2]);
    assert_eq!(v.read_with(cx, |v, _| v.counter()), "2–3 / 5");
    // each page decoded, each fitted into its half
    assert!(v.read_with(cx, |v, _| v.cached()).contains(&2));
    keys("right", cx);
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [3, 4]);
    keys("left", cx);
    keys("left", cx);
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [0], "the cover by itself");
    keys("right", cx);
    // with no pointer on a page, star acts on the first page
    keys("p", cx);
    assert!(starred(&v, 1, cx) && !starred(&v, 2, cx));
    // the pointer over the right half: its page
    let stage = cx.debug_bounds("viewer-stage").unwrap();
    let mid = stage.center();
    pointer_at(f32::from(mid.x) + 40.0, f32::from(mid.y), cx);
    keys("p", cx);
    assert!(starred(&v, 2, cx), "the right page");
    // the pointer still: after → the page under it is the new spread's right one
    keys("right", cx);
    assert_eq!(v.read_with(cx, |v, _| (v.pages(), v.target())), (vec![3, 4], 4));
    keys("left", cx);
    // right to left: the first page on the right, and → goes back a spread
    v.update(cx, |v, cx| {
        v.set_spread(
            SpreadPrefs {
                cover_alone: true,
                right_to_left: true,
            },
            cx,
        );
    });
    frames(cx);
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [2, 1], "drawn left to right");
    pointer_at(f32::from(mid.x) + 40.0, f32::from(mid.y), cx);
    assert_eq!(v.read_with(cx, |v, _| v.target()), 1, "now the right page is the first");
    keys("left", cx);
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [4, 3]);
    assert_eq!(
        v.read_with(cx, |v, _| v.target()),
        3,
        "still the page under the pointer"
    );
    keys("right", cx);
    keys("right", cx);
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [0]);
    // saved for the next viewer
    assert!(app.read_with(cx, |a, _| a.prefs.spread.right_to_left));
    // no zoom in a spread: the wheel and f do nothing
    keys("f", cx);
    assert_eq!(v.read_with(cx, |v, _| v.fit), mezzotint_app::zoom::Fit::Fit);
    // a slideshow is one picture at a time
    keys("space", cx);
    assert_eq!(v.read_with(cx, |v, _| (v.mode(), v.playing)), (Mode::Single, true));
}

#[gpui_kit::test]
fn strip_flow(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 6, 160, 80);
    let (app, v, cx) = open_viewer(cx, &data, d.path(), 0);
    keys("v v", cx);
    assert_eq!(v.read_with(cx, |v, _| v.mode()), Mode::Strip);
    let stage = cx.debug_bounds("viewer-stage").unwrap();
    let (w, h) = (
        f64::from(f32::from(stage.size.width)),
        f64::from(f32::from(stage.size.height)),
    );
    // laid out from the listed sizes: each picture half as tall as the stage is wide
    let off = v.read_with(cx, |v, _| v.strip_offsets().to_vec());
    assert_eq!(off.len(), 7);
    assert!((off[1] - off[0] - w / 2.0).abs() < 8.0 + 0.01, "{off:?} at width {w}");
    assert_eq!(v.read_with(cx, |v, _| (v.strip_scroll(), v.index)), (0.0, 0));
    keys("down", cx);
    let top = v.read_with(cx, |v, _| v.strip_scroll());
    assert!(top > h * 0.5 && top < h, "most of a screen: {top} of {h}");
    // the counter and star follow the picture a third of the way down
    let want = current(&off, top, h);
    assert_eq!(v.read_with(cx, |v, _| v.index), want);
    assert_eq!(v.read_with(cx, |v, _| v.counter()), format!("{} / 6", want + 1));
    keys("p", cx);
    assert!(starred(&v, want, cx));
    keys("up", cx);
    assert_eq!(v.read_with(cx, |v, _| v.strip_scroll()), 0.0);
    // → to the next picture's top, End to the end, Home back
    keys("right", cx);
    assert_eq!(v.read_with(cx, |v, _| v.strip_scroll()), off[1]);
    keys("left", cx);
    assert_eq!(v.read_with(cx, |v, _| v.strip_scroll()), 0.0);
    keys("end", cx);
    let end = v.read_with(cx, |v, _| v.strip_scroll());
    assert!((end - (off[6] - h).max(0.0)).abs() < 0.01, "{end}");
    assert_eq!(v.read_with(cx, |v, _| v.index), 5);
    keys("home", cx);
    assert_eq!(v.read_with(cx, |v, _| (v.strip_scroll(), v.index)), (0.0, 0));
    // the pictures on screen are decoded, at most at the strip's width
    let held = v.read_with(cx, |v, _| v.cached_of(Kind::Strip));
    assert!(held.contains(&0), "{held:?}");
    // the wheel scrolls
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: stage.center(),
        delta: gpui_kit::ScrollDelta::Pixels(point(gpui_kit::px(0.), gpui_kit::px(-120.))),
        ..Default::default()
    });
    frames(cx);
    assert_eq!(v.read_with(cx, |v, _| v.strip_scroll()), 120.0);
    // Esc leaves the viewer
    keys("escape", cx);
    assert!(app.read_with(cx, |a, _| a.viewer.is_none()));
}

/// Every held strip picture is decoded at the strip's width (or its own, when narrower): never before the strip is
/// laid out, and again when the strip grows wider.
fn strip_widths_right(v: &Entity<Viewer>, cx: &mut VisualTestContext, what: &str) {
    let (held, want) = v.read_with(cx, |v, _| {
        let held: Vec<(usize, u32)> = v
            .cached_of(Kind::Strip)
            .into_iter()
            .map(|i| (i, image_size(&v.cached_image(i, Kind::Strip).unwrap()).0))
            .collect();
        (held, v.strip_px().min(2000))
    });
    assert!(!held.is_empty(), "{what}: something held");
    assert!(
        held.iter().all(|&(_, w)| w == want),
        "{what}: {held:?}, want {want} wide"
    );
}

#[gpui_kit::test]
fn strip_decodes_at_its_width(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // wider than the stage, so the strip's width is what they decode at
    let data = library_of(d.path(), 12, 2000, 1000);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    keys("v v", cx);
    strip_widths_right(&v, cx, "opened at the top");
    keys("s", cx);
    strip_widths_right(&v, cx, "shuffled");
    keys("delete", cx);
    strip_widths_right(&v, cx, "after a set aside");
    // narrower, then wider again (full screen): decoded again at the new width
    let size = cx.update(|window, _| window.viewport_size());
    cx.simulate_resize(gpui_kit::size(size.width / 2.0, size.height));
    frames(cx);
    cx.simulate_resize(size);
    frames(cx);
    strip_widths_right(&v, cx, "wider again");
    // taller only: what comes into view is decoded, and the current picture follows the screen
    cx.simulate_resize(gpui_kit::size(size.width / 2.0, size.height));
    frames(cx);
    let before = v.read_with(cx, |v, _| v.strip_visible());
    cx.simulate_resize(gpui_kit::size(size.width / 2.0, size.height * 3.0));
    frames(cx);
    let (on_screen, held) = v.read_with(cx, |v, _| (v.strip_visible(), v.cached_of(Kind::Strip)));
    assert!(on_screen.end > before.end, "{before:?} then {on_screen:?}");
    let seq: Vec<usize> = v.read_with(cx, |v, _| {
        let order = v.sequence();
        on_screen.clone().map(|p| order[p]).collect()
    });
    assert!(seq.iter().all(|i| held.contains(i)), "{seq:?} on screen, {held:?} held");
}

/// A page that shows no picture (a video, a file that didn't open) is a panel in its half, never a blank one.
#[gpui_kit::test]
fn spread_page_without_a_picture(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 160, 200);
    std::fs::write(data.join("images/alpha/000000000000.webm"), b"not really a video").unwrap();
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    let video = v.read_with(cx, |v, _| {
        v.items
            .iter()
            .position(|(_, p)| mezzotint_core::gallery::is_video(&p.file))
            .unwrap()
    });
    v.update(cx, |v, cx| {
        v.set_mode(Mode::Spread, cx);
        v.go_to(video, cx);
    });
    frames(cx);
    assert!(v.read_with(cx, |v, _| v.pages()).contains(&video));
    let blank = cx.debug_bounds("viewer-spread-blank").expect("a panel stands in");
    let stage = cx.debug_bounds("viewer-stage").unwrap();
    assert!(blank.size.width > gpui_kit::px(10.) && blank.size.width <= stage.size.width / 2.0 + gpui_kit::px(1.));
}

#[gpui_kit::test]
fn strip_memory_bounded(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // wide and short, so a screen holds several
    let data = library_of(d.path(), 500, 160, 20);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    let budget = 4 * 160 * 20;
    v.update(cx, |v, cx| {
        v.set_budget(200, budget);
        v.set_mode(Mode::Strip, cx);
    });
    frames(cx);
    let mut last = 0.0;
    let mut most = 0;
    loop {
        let (held, top) = v.read_with(cx, |v, _| (v.held_pixels(), v.strip_scroll()));
        assert!(held <= budget, "{held} px held at {top}, budget {budget}");
        most = most.max(v.read_with(cx, |v, _| v.cached_of(Kind::Strip).len()));
        if top == last && top > 0.0 {
            break;
        }
        last = top;
        keys("pagedown", cx);
    }
    assert_eq!(v.read_with(cx, |v, _| v.index), 499, "scrolled to the end");
    assert!(most >= 3, "pictures were decoded: {most}");
    assert!(v.read_with(cx, |v, _| v.cached_of(Kind::Strip)).contains(&499));
    assert!(
        v.read_with(cx, |v, _| v.dropped.load(Ordering::SeqCst)) > 400,
        "those scrolled away were let go"
    );
}

#[gpui_kit::test]
fn strip_never_decodes_to_lay_out(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 500, 160, 80);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    let before = v.read_with(cx, |v, _| v.decodes.load(Ordering::SeqCst));
    v.update(cx, |v, cx| v.set_mode(Mode::Strip, cx));
    frames(cx);
    let (decodes, on_screen, held) = v.read_with(cx, |v, _| {
        (
            v.decodes.load(Ordering::SeqCst) - before,
            v.strip_visible(),
            v.cached_of(Kind::Strip),
        )
    });
    assert_eq!(v.read_with(cx, |v, _| v.strip_offsets().len()), 501, "all laid out");
    assert!(on_screen.end <= 3, "{on_screen:?}");
    // the first screen and the two after it
    assert!(decodes <= on_screen.end + 2, "{decodes} decodes for {on_screen:?}");
    assert!(held.iter().all(|&i| i < on_screen.end + 2), "{held:?}");
}

#[gpui_kit::test]
fn every_action_dispatches(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 6, 160, 80);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    let run = |id: &str, cx: &mut VisualTestContext| {
        assert!(
            cx.update(|window, cx| mezzotint_app::actions::run(id, window, cx)),
            "{id} available"
        );
        frames(cx);
    };
    // strip's own keys only in a strip
    let available = |cx: &mut VisualTestContext| -> Vec<&str> {
        cx.update(|window, cx| {
            mezzotint_app::actions::available(window, cx)
                .iter()
                .map(|d| d.id)
                .collect()
        })
    };
    assert!(!available(cx).contains(&"viewer.strip_down"));
    run("viewer.next_mode", cx);
    assert_eq!(v.read_with(cx, |v, _| v.mode()), Mode::Spread);
    run("viewer.next_mode", cx);
    assert_eq!(v.read_with(cx, |v, _| v.mode()), Mode::Strip);
    run("viewer.strip_down", cx);
    let down = v.read_with(cx, |v, _| v.strip_scroll());
    assert!(down > 0.0);
    run("viewer.strip_up", cx);
    assert_eq!(v.read_with(cx, |v, _| v.strip_scroll()), 0.0);
    // no turning in a strip or spread
    assert!(!available(cx).contains(&"viewer.rotate_cw"));
    run("viewer.next_mode", cx);
    assert_eq!(v.read_with(cx, |v, _| v.mode()), Mode::Single);
}

#[test]
fn spread_prefs_saved() {
    use mezzotint_app::prefs::Prefs;
    let p = Prefs {
        spread: SpreadPrefs {
            cover_alone: false,
            right_to_left: true,
        },
        ..Prefs::default()
    };
    let text = serde_json::to_value(&p).unwrap();
    assert_eq!(
        text["spread"],
        serde_json::json!({ "coverAlone": false, "rightToLeft": true })
    );
    let mut old = text.clone();
    old.as_object_mut().unwrap().remove("spread");
    let read: Prefs = serde_json::from_value(old).unwrap();
    assert_eq!(read.spread, SpreadPrefs::default());
}

fn wrap_on(v: &Entity<Viewer>, cx: &mut VisualTestContext) {
    v.update(cx, |v, _| v.prefs.wrap = true);
}

fn index_of(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> usize {
    v.read_with(cx, |v, _| v.index)
}

fn note_of(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> Option<String> {
    v.read_with(cx, |v, _| v.note().map(str::to_owned))
}

#[gpui_kit::test]
fn wrap_off_stops(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 2);
    keys("right", cx);
    assert_eq!(index_of(&v, cx), 2);
    assert_eq!(note_of(&v, cx), None);
    keys("home", cx);
    keys("left", cx);
    assert_eq!(index_of(&v, cx), 0);
}

#[gpui_kit::test]
fn wrap_on_goes_round(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 2);
    wrap_on(&v, cx);
    keys("right", cx);
    assert_eq!(index_of(&v, cx), 0, "last to first");
    keys("left", cx);
    assert_eq!(index_of(&v, cx), 2, "first to last");
    // Home and End never go round
    keys("end", cx);
    keys("end", cx);
    assert_eq!(index_of(&v, cx), 2);
}

#[gpui_kit::test]
fn wrap_note_shows(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 2);
    wrap_on(&v, cx);
    keys("right", cx);
    assert_eq!(note_of(&v, cx).as_deref(), Some("Back to the first picture"));
    assert!(cx.debug_bounds("viewer-note").is_some());
    cx.executor().advance_clock(mezzotint_app::viewer::NOTE_FOR);
    frames(cx);
    assert_eq!(note_of(&v, cx), None);
    keys("left", cx);
    assert_eq!(note_of(&v, cx).as_deref(), Some("Back to the last picture"));
    // an ordinary step says nothing
    cx.executor().advance_clock(mezzotint_app::viewer::NOTE_FOR);
    frames(cx);
    keys("left", cx);
    assert_eq!(note_of(&v, cx), None);
}

/// With the bars hidden the wrap note shows on the stage (review 2026-12-07: it lived in the top bar only).
#[gpui_kit::test]
fn wrap_note_shows_with_bars_hidden(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 2);
    wrap_on(&v, cx);
    keys("h", cx);
    assert!(!v.read_with(cx, |v, _| v.bars_shown()));
    keys("right", cx);
    frames(cx);
    assert!(cx.debug_bounds("viewer-top").is_none(), "the bar is hidden");
    assert!(cx.debug_bounds("viewer-note").is_some(), "the note is on the stage");
    cx.executor().advance_clock(mezzotint_app::viewer::NOTE_FOR);
    frames(cx);
    assert!(cx.debug_bounds("viewer-note").is_none());
}

#[gpui_kit::test]
fn spread_wraps_by_spreads(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // cover alone: [0] [1 2] [3 4]
    let data = library_of(d.path(), 5, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    v.update(cx, |v, cx| v.set_mode(Mode::Spread, cx));
    frames(cx);
    keys("right", cx);
    keys("right", cx);
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [3, 4]);
    keys("right", cx);
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [3, 4], "off: stops");
    wrap_on(&v, cx);
    keys("right", cx);
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [0], "last spread to the first");
    assert_eq!(note_of(&v, cx).as_deref(), Some("Back to the first picture"));
    keys("left", cx);
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [3, 4], "first spread to the last");
}

#[gpui_kit::test]
fn strip_never_wraps(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 160, 20);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 2);
    wrap_on(&v, cx);
    v.update(cx, |v, cx| v.set_mode(Mode::Strip, cx));
    frames(cx);
    for _ in 0..4 {
        keys("right", cx);
    }
    assert_ne!(index_of(&v, cx), 0, "no jump to the top");
    assert_eq!(note_of(&v, cx), None);
}

#[test]
fn old_prefs_read_wrap_off() {
    let p: mezzotint_app::slideshow::SlidePrefs =
        serde_json::from_str(r#"{"interval":2000,"transition":"fade","loop":true,"order":"gallery"}"#).unwrap();
    assert!(!p.wrap);
    let p: mezzotint_app::slideshow::SlidePrefs = serde_json::from_str(r#"{"wrap":true}"#).unwrap();
    assert!(p.wrap);
}

fn arrows_drawn(cx: &mut VisualTestContext) -> (bool, bool) {
    (
        cx.debug_bounds("viewer-prev").is_some(),
        cx.debug_bounds("viewer-next").is_some(),
    )
}

fn click_arrow(id: &'static str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

#[gpui_kit::test]
fn arrows_step(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    click_arrow("viewer-next", cx);
    assert_eq!(index_of(&v, cx), 2);
    click_arrow("viewer-prev", cx);
    assert_eq!(index_of(&v, cx), 1);
}

#[gpui_kit::test]
fn arrows_hidden_at_end(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    assert_eq!(arrows_drawn(cx), (false, true));
    keys("end", cx);
    assert_eq!(arrows_drawn(cx), (true, false));
    wrap_on(&v, cx);
    cx.update(TestWindowExt::render_frame);
    assert_eq!(arrows_drawn(cx), (true, true), "wrap on: both go somewhere");
}

#[gpui_kit::test]
fn arrows_hidden_one_picture(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 1, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    wrap_on(&v, cx);
    frames(cx);
    assert_eq!(arrows_drawn(cx), (false, false));
}

#[gpui_kit::test]
fn arrows_hidden_playing_and_strip(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 160, 20);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    assert_eq!(arrows_drawn(cx), (true, true));
    v.update(cx, |v, cx| v.set_mode(Mode::Strip, cx));
    frames(cx);
    assert_eq!(arrows_drawn(cx), (false, false), "strip");
    v.update(cx, |v, cx| v.set_mode(Mode::Single, cx));
    v.update(cx, |v, cx| v.set_playing(true, cx));
    frames(cx);
    assert_eq!(arrows_drawn(cx), (false, false), "playing");
}

#[gpui_kit::test]
fn arrows_hide_with_bars(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    keys("h", cx);
    assert!(!v.read_with(cx, |v, _| v.bars_shown()));
    assert_eq!(arrows_drawn(cx), (false, false));
    keys("h", cx);
    assert_eq!(arrows_drawn(cx), (true, true));
}

#[gpui_kit::test]
fn arrows_follow_rtl(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    // cover alone: [0] [1 2] [3 4]
    let data = library_of(d.path(), 5, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 0);
    v.update(cx, |v, cx| {
        v.set_spread(
            SpreadPrefs {
                right_to_left: true,
                ..SpreadPrefs::default()
            },
            cx,
        );
        v.set_mode(Mode::Spread, cx);
    });
    frames(cx);
    // ← reads on in right to left, so the left arrow is the one drawn at the first spread
    assert_eq!(arrows_drawn(cx), (true, false));
    click_arrow("viewer-prev", cx);
    assert_eq!(v.read_with(cx, |v, _| v.pages()), [2, 1]);
}

#[gpui_kit::test]
fn arrow_click_doesnt_pan(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    let fit = v.read_with(cx, |v, _| v.fit);
    // two clicks in a row would be a double-click zoom on the stage
    click_arrow("viewer-next", cx);
    click_arrow("viewer-prev", cx);
    assert_eq!(v.read_with(cx, |v, _| v.fit), fit);
    assert_eq!(index_of(&v, cx), 1);
}

#[gpui_kit::test]
fn arrows_hide_when_idle(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    keys("shift-f", cx);
    assert!(cx.update(|window, _| window.is_fullscreen()));
    pointer_at(300., 300., cx);
    assert_eq!(arrows_drawn(cx), (true, true));
    cx.executor().advance_clock(mezzotint_app::viewer::IDLE_AFTER);
    frames(cx);
    assert!(!v.read_with(cx, |v, _| v.bars_shown()), "idle");
    assert_eq!(arrows_drawn(cx), (false, false));
    pointer_at(310., 310., cx);
    assert_eq!(arrows_drawn(cx), (true, true), "the pointer brings them back");
}

fn drawn(id: &'static str, cx: &mut VisualTestContext) -> Option<()> {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.try_find(id).map(|_| ())
    })
}

fn bars_on(v: &Entity<Viewer>, bars: mezzotint_app::slideshow::Bars, cx: &mut VisualTestContext) {
    v.update(cx, |v, _| v.prefs.bars = bars);
}

#[gpui_kit::test]
fn stay_never_fades_in_window(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    bars_on(&v, mezzotint_app::slideshow::Bars::Stay, cx);
    pointer_at(300., 300., cx);
    cx.executor().advance_clock(mezzotint_app::viewer::IDLE_AFTER * 2);
    frames(cx);
    assert!(v.read_with(cx, |v, _| v.bars_shown()));
}

#[gpui_kit::test]
fn fade_in_window_when_asked(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    bars_on(&v, mezzotint_app::slideshow::Bars::Fade, cx);
    pointer_at(300., 300., cx);
    assert!(v.read_with(cx, |v, _| v.bars_shown()));
    cx.executor().advance_clock(mezzotint_app::viewer::IDLE_AFTER);
    frames(cx);
    assert!(!v.read_with(cx, |v, _| v.bars_shown()), "idle");
    assert!(drawn("viewer-top", cx).is_none() && drawn("viewer-bottom", cx).is_none());
    pointer_at(310., 310., cx);
    assert!(v.read_with(cx, |v, _| v.bars_shown()), "the pointer brings both back");
}

/// A left press at `from` and its release at `to`, the press the `n`th of a quick series.
fn click_at(from: (f32, f32), to: (f32, f32), n: usize, cx: &mut VisualTestContext) {
    let at = |(x, y): (f32, f32)| point(gpui_kit::px(x), gpui_kit::px(y));
    cx.simulate_event(gpui_kit::MouseDownEvent {
        position: at(from),
        button: gpui_kit::MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: n,
        first_mouse: false,
    });
    cx.simulate_event(gpui_kit::MouseUpEvent {
        position: at(to),
        button: gpui_kit::MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: n,
    });
    frames(cx);
}

fn after_click_wait(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(mezzotint_app::viewer::CLICK_WAIT);
    frames(cx);
}

#[gpui_kit::test]
fn click_hides_and_shows_bars(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    // Stay, so only the clicks move the bars, not the rest timer
    bars_on(&v, mezzotint_app::slideshow::Bars::Stay, cx);
    let shown = |cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.bars_shown());
    pointer_at(300., 300., cx);
    assert!(shown(cx));
    click_at((300., 300.), (300., 300.), 1, cx);
    assert!(shown(cx), "not before a double-click could still come");
    after_click_wait(cx);
    assert!(!shown(cx), "a click on the picture hides them");
    assert!(drawn("viewer-top", cx).is_none() && drawn("viewer-bottom", cx).is_none());
    pointer_at(330., 330., cx);
    assert!(!shown(cx), "the pointer moving doesn't bring them back");
    click_at((330., 330.), (330., 330.), 1, cx);
    after_click_wait(cx);
    assert!(shown(cx), "another click does");
    // a double-click does its own thing and never toggles the bars on the way
    click_at((330., 330.), (330., 330.), 1, cx);
    click_at((330., 330.), (330., 330.), 2, cx);
    after_click_wait(cx);
    assert!(shown(cx), "a double-click is not a click");
    // a press that moved is a pan, not a click
    click_at((300., 300.), (360., 340.), 1, cx);
    after_click_wait(cx);
    assert!(shown(cx), "a pan is not a click");
}

#[gpui_kit::test]
fn stay_stays(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    bars_on(&v, mezzotint_app::slideshow::Bars::Stay, cx);
    pointer_at(300., 300., cx);
    cx.executor().advance_clock(mezzotint_app::viewer::IDLE_AFTER * 2);
    frames(cx);
    assert!(v.read_with(cx, |v, _| v.bars_shown()));
    assert!(drawn("viewer-top", cx).is_some() && drawn("viewer-bottom", cx).is_some());
}

#[gpui_kit::test]
fn reduce_motion_cuts(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    bars_on(&v, mezzotint_app::slideshow::Bars::Fade, cx);
    pointer_at(300., 300., cx);
    cx.executor()
        .advance_clock(mezzotint_app::viewer::IDLE_AFTER.saturating_sub(mezzotint_app::viewer::BARS_FADE));
    frames(cx);
    assert!(v.read_with(cx, |v, _| v.bars_shown()), "fading, not yet gone");
    assert!(cx.update(|_, cx| v.read(cx).bars_animate(cx)), "animated by default");
    cx.update(|_, cx| cx.set_reduce_motion(true));
    assert!(
        !cx.update(|_, cx| v.read(cx).bars_animate(cx)),
        "a cut under reduce motion"
    );
    cx.executor().advance_clock(mezzotint_app::viewer::BARS_FADE);
    frames(cx);
    assert!(!v.read_with(cx, |v, _| v.bars_shown()), "gone at IDLE_AFTER");
}

#[test]
fn bars_default_to_fade() {
    use mezzotint_app::slideshow::{Bars, SlidePrefs};
    assert_eq!(SlidePrefs::default().bars, Bars::Fade);
    // prefs saved before the bars had a setting get the default too; a chosen value is kept
    let p: SlidePrefs = serde_json::from_str(r#"{"interval":2000}"#).unwrap();
    assert_eq!(p.bars, Bars::Fade);
    let p: SlidePrefs = serde_json::from_str(r#"{"bars":"stay"}"#).unwrap();
    assert_eq!(p.bars, Bars::Stay);
    // See-through, no longer offered, fades
    for old in ["seeThrough", "seethrough"] {
        let p: SlidePrefs = serde_json::from_str(&format!(r#"{{"bars":"{old}"}}"#)).unwrap();
        assert_eq!(p.bars, Bars::Fade, "{old}");
    }
}

#[gpui_kit::test]
fn stay_still_fades_in_full_screen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library_of(d.path(), 3, 40, 30);
    let (_, v, cx) = open_viewer(cx, &data, d.path(), 1);
    bars_on(&v, mezzotint_app::slideshow::Bars::Stay, cx);
    keys("shift-f", cx);
    pointer_at(300., 300., cx);
    cx.executor()
        .advance_clock(mezzotint_app::viewer::IDLE_AFTER.saturating_sub(mezzotint_app::viewer::BARS_FADE));
    frames(cx);
    assert!(v.read_with(cx, |v, _| v.bars_shown()), "fading, not yet gone");
    assert!(
        drawn("viewer-top-fade", cx).is_some() && drawn("viewer-bottom-fade", cx).is_some(),
        "Stay fades like the others"
    );
}
