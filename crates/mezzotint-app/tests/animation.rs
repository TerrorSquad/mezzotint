//! Animated pictures in the viewer: GIF, animated WebP and APNG play on the executor's clock, pause and step frame by
//! frame, hold a bounded ring of frames and let them go.
//!
//! The fixtures in `tests/fixtures/anim/` (16x16, four frames: red, lime, blue, yellow) were made with:
//!
//! ```sh
//! magick -size 16x16 -delay 10 xc:red -delay 20 xc:lime -delay 5 xc:blue -delay 0 xc:yellow -loop 0 anim.gif
//! magick -size 16x16 xc:red xc:lime xc:blue xc:yellow -set delay 10 -loop 0 anim.webp   # libwebp
//! magick -size 16x16 xc:red xc:lime xc:blue xc:yellow -set delay 10 -loop 0 gif:- \
//!     | ffmpeg -f gif -i - -plays 0 -f apng anim.png
//! magick -size 16x16 xc:red one.gif
//! ```
#![allow(clippy::unwrap_used, clippy::many_single_char_names)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, ImageFormat, RgbaImage};
use mezzotint_app::animation::{DEFAULT_DELAY, Format, Frames, MAX_RING, MIN_DELAY, animated, delay, ring_len};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::preload::MAX_PIXELS;
use mezzotint_app::viewer::Viewer;
use mezzotint_app::zoom::Orient;
use mezzotint_core::key::content_id;
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/anim")
            .join(name),
    )
    .unwrap()
}

fn encoded(img: &RgbaImage, format: ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img.clone())
        .to_rgb8()
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

fn still(format: ImageFormat) -> Vec<u8> {
    encoded(&RgbaImage::from_pixel(16, 16, image::Rgba([9, 99, 199, 255])), format)
}

/// A GIF of `count` solid frames `side` square, frame k coloured `colour(k)`, each shown `cs` hundredths.
fn gif(count: usize, side: u32, cs: u32) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut out, 30);
        enc.set_repeat(Repeat::Infinite).unwrap();
        for k in 0..count {
            let frame = RgbaImage::from_pixel(side, side, image::Rgba(colour(k)));
            enc.encode_frame(Frame::from_parts(frame, 0, 0, Delay::from_numer_denom_ms(cs * 10, 1)))
                .unwrap();
        }
    }
    out
}

fn colour(k: usize) -> [u8; 4] {
    [
        u8::try_from(k % 256).unwrap(),
        u8::try_from(k / 256 * 120).unwrap(),
        77,
        255,
    ]
}

/// `<dir>/data` with one gallery `anim` holding `files` (bytes, extension) in that order.
fn library(dir: &Path, files: &[(Vec<u8>, &str)]) -> PathBuf {
    let data = dir.join("data");
    let gdir = data.join("images/anim");
    std::fs::create_dir_all(&gdir).unwrap();
    let listed: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, (bytes, ext))| {
            let file = format!("{}.{ext}", content_id(bytes, None));
            write_stored(&gdir.join(&file), bytes, None).unwrap();
            let (w, h) = image::load_from_memory(bytes).unwrap().into_rgba8().dimensions();
            json!({ "file": file, "width": w, "height": h, "offset": i })
        })
        .collect();
    let meta = json!({ "sources": [{ "url": "https://example.org/anim", "scrapedAt": "2026-01-01T10:00:00.000Z" }],
                       "files": listed });
    write_stored(&gdir.join("gallery.json"), meta.to_string().as_bytes(), None).unwrap();
    data
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

/// The app on `data`, the gallery's viewer open on picture `at`.
fn open_at<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    at: usize,
) -> (Entity<MezzotintApp>, Entity<Viewer>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    // a test window starts inactive, and an inactive window's animation waits
    cx.update(|window, _| window.activate_window());
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Gallery("anim".into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", at), cx));
    frames(cx);
    let v = view
        .read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer opened");
    (view, v, cx)
}

/// Waits (real time: the decoder is its own thread) until the animation shows a frame with the next one decoded.
fn settle(v: &Entity<Viewer>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        let ready = v.update(cx, |v, cx| {
            v.pull_frames(cx);
            v.frames().is_some_and(|f| !f.waiting() && f.ahead() > 0)
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "the decoder never caught up");
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

fn advance(cx: &mut VisualTestContext, d: Duration) {
    cx.executor().advance_clock(d);
    cx.run_until_parked();
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
}

fn frame(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> Option<usize> {
    v.read_with(cx, |v, _| v.frame())
}

fn paused(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> Option<bool> {
    v.read_with(cx, |v, _| v.anim_paused())
}

fn keys(k: &str, v: &Entity<Viewer>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(k);
    frames(cx);
    settle(v, cx);
}

/// The first pixel of what the viewer paints, as RGB (the image holds BGRA).
fn shown_pixel(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> [u8; 3] {
    v.read_with(cx, |v, _| {
        let img = v.shown().unwrap();
        let b = img.as_bytes(0).unwrap();
        [b[2], b[1], b[0]]
    })
}

#[test]
fn sniff_formats() {
    assert_eq!(animated(&fixture("anim.gif")), Some(Format::Gif));
    assert_eq!(animated(&fixture("anim.webp")), Some(Format::WebP));
    assert_eq!(animated(&fixture("anim.png")), Some(Format::Apng));
    assert_eq!(animated(&fixture("one.gif")), None, "one frame is a still");
    assert_eq!(animated(&still(ImageFormat::Png)), None);
    assert_eq!(animated(&still(ImageFormat::Jpeg)), None);
    assert_eq!(animated(&still(ImageFormat::WebP)), None);
    // cut off, empty, or only a magic number: never a panic, never animated
    let gif = fixture("anim.gif");
    for n in 0..gif.len() {
        let _ = animated(&gif[..n]);
    }
    assert_eq!(animated(b""), None);
    assert_eq!(animated(b"GIF89a"), None);
    assert_eq!(animated(b"RIFF\xff\xff\xff\xffWEBPANMF\xff\xff\xff\xff"), None);
}

#[test]
fn ring_len_table() {
    let quarter = MAX_PIXELS / 4;
    assert_eq!(ring_len(16 * 16), MAX_RING, "small frames: the most");
    assert_eq!(ring_len(0), MAX_RING, "an empty frame never divides by zero");
    assert_eq!(
        ring_len(quarter / 5),
        4,
        "the still beside the frames takes one of the five"
    );
    assert_eq!(ring_len(quarter / 2), 2);
    assert_eq!(ring_len(quarter), 2, "at least two: the one shown and the next");
    assert_eq!(ring_len(8192 * 8192), 2);
}

#[test]
fn delay_floor() {
    let ms = |n: u32| delay(Delay::from_numer_denom_ms(n, 1));
    assert_eq!(ms(0), DEFAULT_DELAY, "GIF's 0 plays as browsers do");
    assert_eq!(ms(10), DEFAULT_DELAY);
    assert_eq!(ms(19), DEFAULT_DELAY);
    assert_eq!(ms(20), MIN_DELAY);
    assert_eq!(ms(70), Duration::from_millis(70));
    assert_eq!(ms(2000), Duration::from_secs(2));
}

#[gpui_kit::test]
fn plays_on_executor_clock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(
        d.path(),
        &[(fixture("anim.gif"), "gif"), (still(ImageFormat::Png), "png")],
    );
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    settle(&v, cx);
    assert_eq!(frame(&v, cx), Some(0));
    assert_eq!(paused(&v, cx), Some(false));
    assert_eq!(shown_pixel(&v, cx), [255, 0, 0]);
    // real time passing moves nothing
    std::thread::sleep(Duration::from_millis(150));
    frames(cx);
    assert_eq!(frame(&v, cx), Some(0), "only the executor's clock moves frames");
    // each frame stays its own delay (the 0 plays at the default), then the next shows, round again to the first
    let ms = Duration::from_millis;
    for (k, wait) in [
        (0, ms(100)),
        (1, ms(200)),
        (2, ms(50)),
        (3, DEFAULT_DELAY),
        (0, ms(100)),
    ] {
        settle(&v, cx);
        advance(cx, wait.checked_sub(ms(1)).unwrap());
        assert_eq!(frame(&v, cx), Some(k), "frame {k} still shows");
        advance(cx, ms(1));
        assert_eq!(frame(&v, cx), Some((k + 1) % 4), "frame {k} gave way after {wait:?}");
    }
    let colours = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]];
    assert_eq!(shown_pixel(&v, cx), colours[1]);
}

#[gpui_kit::test]
fn every_format_plays(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(
        d.path(),
        &[(fixture("anim.webp"), "webp"), (fixture("anim.png"), "png")],
    );
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    for at in 0..2 {
        settle(&v, cx);
        assert_eq!(frame(&v, cx), Some(0), "picture {at}");
        assert_eq!(v.read_with(cx, |v, _| v.frames().unwrap().total()), 4);
        advance(cx, Duration::from_millis(100));
        assert_eq!(frame(&v, cx), Some(1), "picture {at} plays");
        assert_eq!(shown_pixel(&v, cx), [0, 255, 0]);
        cx.simulate_keystrokes("right");
        frames(cx);
    }
}

#[gpui_kit::test]
fn pause_and_step(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), &[(fixture("anim.gif"), "gif")]);
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    settle(&v, cx);
    assert_eq!(
        v.read_with(cx, |v, _| v.frame_counter()),
        None,
        "no counter while playing"
    );
    // first time round nothing is behind frame 0: a step back decodes from the start to the last frame
    keys("k", &v, cx);
    assert_eq!(paused(&v, cx), Some(true));
    assert_eq!(v.read_with(cx, |v, _| v.frame_counter()), Some("1 / 4".into()));
    keys(",", &v, cx);
    assert_eq!(frame(&v, cx), Some(3));
    assert_eq!(shown_pixel(&v, cx), [255, 255, 0]);
    keys(".", &v, cx);
    assert_eq!(frame(&v, cx), Some(0), "wraps forward");
    for want in [1, 2, 3, 0] {
        keys(".", &v, cx);
        assert_eq!(frame(&v, cx), Some(want));
    }
    keys(",", &v, cx);
    assert_eq!(frame(&v, cx), Some(3), "wraps back");
    assert_eq!(v.read_with(cx, |v, _| v.frame_counter()), Some("4 / 4".into()));
    advance(cx, Duration::from_secs(2));
    assert_eq!(frame(&v, cx), Some(3), "paused, the clock moves nothing");
    keys("k", &v, cx);
    assert_eq!(paused(&v, cx), Some(false));
    advance(cx, DEFAULT_DELAY);
    assert_eq!(frame(&v, cx), Some(0), "plays again");
    keys(".", &v, cx);
    assert_eq!(paused(&v, cx), Some(true), "a step while playing pauses");
    assert_eq!(frame(&v, cx), Some(1));
}

#[gpui_kit::test]
fn long_animation_bounded(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), &[(gif(300, 512, 2), "gif")]);
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    let px = 512 * 512;
    let ring = ring_len(px);
    assert_eq!(ring, MAX_RING);
    let check = |v: &Entity<Viewer>, cx: &mut VisualTestContext| {
        v.read_with(cx, |v, _| {
            let f = v.frames().unwrap();
            assert!(f.held() <= ring, "{} frames held, ring {ring}", f.held());
            assert!(f.held_pixels() <= px * ring as u64);
            assert!(v.held_pixels() <= MAX_PIXELS, "the viewer's budget holds the frames");
            assert!(
                v.held_pixels() >= f.held_pixels(),
                "the frames count in the budget under the picture's key"
            );
        });
    };
    for k in 0..100 {
        settle(&v, cx);
        check(&v, cx);
        assert_eq!(frame(&v, cx), Some(k));
        advance(cx, Duration::from_millis(20));
    }
    settle(&v, cx);
    assert_eq!(frame(&v, cx), Some(100));
    keys("k", &v, cx);
    // back past what the ring keeps behind: the decoder starts again from the first frame and skips ahead
    for _ in 0..12 {
        keys(",", &v, cx);
        check(&v, cx);
    }
    assert_eq!(frame(&v, cx), Some(88));
    let [r, g, b, _] = colour(88);
    assert_eq!(shown_pixel(&v, cx), [r, g, b], "the right frame's pixels");
    keys(".", &v, cx);
    assert_eq!(frame(&v, cx), Some(89));
}

#[gpui_kit::test]
fn frames_released_on_leave(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(
        d.path(),
        &[(fixture("anim.gif"), "gif"), (still(ImageFormat::Png), "png")],
    );
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    settle(&v, cx);
    advance(cx, Duration::from_millis(100));
    settle(&v, cx);
    let (thread, images, dropped) = v.read_with(cx, |v, _| {
        let f = v.frames().unwrap();
        let images: Vec<_> = f.images().iter().map(std::sync::Arc::downgrade).collect();
        (f.thread(), images, v.dropped.load(Ordering::SeqCst))
    });
    assert!(images.len() >= 2, "a frame behind and one ahead");
    cx.simulate_keystrokes("right");
    frames(cx);
    assert!(v.read_with(cx, |v, _| v.frames().is_none()), "a still has no frames");
    // the frame on screen fades out under the next picture, then goes too
    for _ in 0..25 {
        advance(cx, Duration::from_millis(16));
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while thread.upgrade().is_some() {
        assert!(Instant::now() < deadline, "the decoder thread ended");
        std::thread::sleep(Duration::from_millis(2));
    }
    frames(cx);
    assert!(images.iter().all(|w| w.upgrade().is_none()), "every frame let go");
    let now = v.read_with(cx, |v, _| v.dropped.load(Ordering::SeqCst));
    assert!(
        now >= dropped + images.len(),
        "the ring's frames left the atlas: {dropped} -> {now}"
    );
}

#[gpui_kit::test]
fn cover_pauses(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), &[(fixture("anim.gif"), "gif")]);
    let (view, v, cx) = open_at(cx, &data, d.path(), 0);
    settle(&v, cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    for _ in 0..10 {
        advance(cx, Duration::from_millis(100));
        assert_eq!(frame(&v, cx), Some(0), "no tick under the cover");
    }
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    advance(cx, Duration::from_millis(500));
    assert_eq!(paused(&v, cx), Some(true), "coming back doesn't resume, as a slideshow");
    assert_eq!(frame(&v, cx), Some(0));
}

#[gpui_kit::test]
fn inactive_window_waits(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), &[(fixture("anim.gif"), "gif")]);
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    settle(&v, cx);
    cx.deactivate_window();
    frames(cx);
    advance(cx, Duration::from_secs(1));
    assert_eq!(frame(&v, cx), Some(0), "an inactive window's animation waits");
    assert_eq!(paused(&v, cx), Some(false), "waiting isn't a pause");
    cx.update(|window, _| window.activate_window());
    frames(cx);
    settle(&v, cx);
    advance(cx, Duration::from_millis(100));
    assert_eq!(frame(&v, cx), Some(1), "it plays on when the window is active again");
}

#[gpui_kit::test]
fn reduce_motion_starts_paused(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), &[(fixture("anim.gif"), "gif")]);
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    settle(&v, cx);
    assert_eq!(paused(&v, cx), Some(true));
    advance(cx, Duration::from_secs(1));
    assert_eq!(frame(&v, cx), Some(0));
    assert_eq!(v.read_with(cx, |v, _| v.frame_counter()), Some("1 / 4".into()));
    keys("k", &v, cx);
    advance(cx, Duration::from_millis(100));
    assert_eq!(frame(&v, cx), Some(1), "plays when asked");
}

#[gpui_kit::test]
fn slideshow_plays_animation(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(
        d.path(),
        &[
            (fixture("anim.gif"), "gif"),
            (still(ImageFormat::Png), "png"),
            (still(ImageFormat::Jpeg), "jpg"),
        ],
    );
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    v.update(cx, |v, cx| {
        v.prefs.interval = 1000;
        v.set_playing(true, cx);
    });
    let mut seen = std::collections::BTreeSet::new();
    let mut t = Duration::ZERO;
    while v.read_with(cx, |v, _| v.index) == 0 {
        assert!(t < Duration::from_secs(3), "the show moved on");
        settle_soft(&v, cx);
        if let Some(f) = frame(&v, cx) {
            seen.insert(f);
        }
        advance(cx, Duration::from_millis(16));
        t += Duration::from_millis(16);
    }
    assert!(seen.len() >= 3, "the animation played while shown: {seen:?}");
    assert!(
        t >= Duration::from_millis(1000) && t < Duration::from_millis(1100),
        "the interval is unchanged: {t:?}"
    );
    assert!(v.read_with(cx, |v, _| v.frames().is_none()), "a still has no frames");
}

/// `settle`, for a playing show: gives the decoder a moment to catch up without asking for a frame ahead.
fn settle_soft(v: &Entity<Viewer>, cx: &mut VisualTestContext) {
    for _ in 0..50 {
        let ready = v.update(cx, |v, cx| {
            v.pull_frames(cx);
            v.frames().is_none_or(|f| !f.waiting() && f.ahead() > 0)
        });
        if ready {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[gpui_kit::test]
fn fast_show_first_frame(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(
        d.path(),
        &[(fixture("anim.gif"), "gif"), (still(ImageFormat::Png), "png")],
    );
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    settle(&v, cx);
    v.update(cx, |v, cx| {
        v.prefs.interval = 100;
        v.set_playing(true, cx);
    });
    frames(cx);
    v.read_with(cx, |v, _| {
        assert!(v.frames().is_none(), "a fast show doesn't animate");
        assert!(v.shown_kind().is_some());
    });
    let [r, g, b] = shown_pixel(&v, cx);
    assert!(r > 200 && g < 60 && b < 60, "the first frame, red: {r} {g} {b}");
    // slow again: it plays
    v.update(cx, |v, cx| {
        v.prefs.interval = 5000;
        v.set_playing(true, cx);
    });
    settle(&v, cx);
    assert_eq!(frame(&v, cx), Some(0));
}

#[gpui_kit::test]
fn anim_actions_need_an_animation(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(
        d.path(),
        &[(still(ImageFormat::Png), "png"), (fixture("anim.gif"), "gif")],
    );
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    let ids = ["viewer.anim_toggle", "viewer.anim_prev", "viewer.anim_next"];
    let available = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            mezzotint_app::actions::available(window, cx)
                .into_iter()
                .map(|d| d.id)
                .collect::<Vec<_>>()
        })
    };
    let now = available(cx);
    for id in ids {
        assert!(!now.contains(&id), "{id} isn't offered on a still");
        assert!(!cx.update(|window, cx| mezzotint_app::actions::run(id, window, cx)));
    }
    cx.simulate_keystrokes("right");
    frames(cx);
    settle(&v, cx);
    let now = available(cx);
    for id in ids {
        assert!(now.contains(&id), "{id} is offered on an animation");
    }
    assert!(cx.update(|window, cx| mezzotint_app::actions::run("viewer.anim_toggle", window, cx)));
    frames(cx);
    assert_eq!(paused(&v, cx), Some(true));
    assert!(cx.update(|window, cx| mezzotint_app::actions::run("viewer.anim_next", window, cx)));
    frames(cx);
    settle(&v, cx);
    assert_eq!(frame(&v, cx), Some(1));
    assert!(cx.update(|window, cx| mezzotint_app::actions::run("viewer.anim_prev", window, cx)));
    frames(cx);
    settle(&v, cx);
    assert_eq!(frame(&v, cx), Some(0));
    // the picture menu greys its row on a still
    assert!(mezzotint_app::actions::VIEWER_MENU.contains(&"viewer.anim_toggle"));
}

/// A WebP header declaring a `side` x `side` canvas and two (empty) animation frames: a few dozen bytes.
fn webp_canvas(side: u32) -> Vec<u8> {
    let le24 = |n: u32| n.to_le_bytes()[..3].to_vec();
    let mut body = b"WEBP".to_vec();
    body.extend(b"VP8X");
    body.extend(10u32.to_le_bytes());
    body.extend([0x02, 0, 0, 0]);
    body.extend(le24(side - 1));
    body.extend(le24(side - 1));
    for _ in 0..2 {
        body.extend(b"ANMF");
        body.extend(0u32.to_le_bytes());
    }
    let mut out = b"RIFF".to_vec();
    out.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
    out.extend(body);
    out
}

#[test]
fn huge_canvas_is_a_still() {
    // ~23000 x 23000 declared in a tiny file: never animated, and no frame is ever allocated for it
    let big = webp_canvas(23_000);
    assert!(big.len() < 100);
    assert_eq!(animated(&big), None);
    let mut f = Frames::start(big.into(), Format::WebP, Orient::default());
    f.poll();
    assert!(f.failed(), "no thread, nothing to wait for");
    assert_eq!(f.held_pixels(), 0);
    assert!(f.shown().is_none());
    // the cap: a side of 4096 plays, one pixel more does not, and neither does a canvas over a twelfth of the budget
    assert_eq!(animated(&webp_canvas(2048)), Some(Format::WebP));
    assert_eq!(animated(&webp_canvas(4097)), None);
    let mut g = fixture("anim.gif");
    let at = |g: &mut Vec<u8>, w: u16, h: u16| {
        g[6..8].copy_from_slice(&w.to_le_bytes());
        g[8..10].copy_from_slice(&h.to_le_bytes());
    };
    at(&mut g, 4096, 3000);
    assert_eq!(animated(&g), Some(Format::Gif));
    at(&mut g, 4096, 4096);
    assert_eq!(animated(&g), None, "over MAX_PIXELS / 12");
    at(&mut g, 5000, 10);
    assert_eq!(animated(&g), None);
    // a frame at the cap, the ring and the still beside it stay within a quarter of the budget
    let px = 4096 * 3000;
    assert!((ring_len(px) as u64 + 1) * px <= MAX_PIXELS / 4);
    for px in [16 * 16, 512 * 512, 2048 * 2048, 4096 * 3000] {
        assert!((ring_len(px) as u64 + 1) * px <= MAX_PIXELS / 4, "{px}");
    }
}

#[test]
fn cut_off_animations() {
    for name in ["anim.gif", "anim.webp", "anim.png"] {
        let whole = fixture(name);
        for n in 0..whole.len() {
            let _ = animated(&whole[..n]);
        }
    }
    // an acTL that claims 2^32 - 1 frames: the counter stays modest
    let mut png = fixture("anim.png");
    let at = png.windows(4).position(|w| w == b"acTL").unwrap() + 4;
    png[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(animated(&png), Some(Format::Apng));
    let f = Frames::start(png.into(), Format::Apng, Orient::default());
    assert!(f.total() <= 100_000, "{}", f.total());
    // a GIF cut off in its last frame plays the frames before it, and the thread ends with the Frames
    let gif = fixture("anim.gif");
    let cut = &gif[..gif.len() - 12];
    let mut f = Frames::start(cut.to_vec().into(), Format::Gif, Orient::default());
    let thread = f.thread();
    let deadline = Instant::now() + Duration::from_secs(20);
    while f.shown().is_none() {
        f.poll();
        assert!(
            !f.failed() && Instant::now() < deadline,
            "the frames before the cut play"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    drop(f);
    while thread.upgrade().is_some() {
        assert!(Instant::now() < deadline, "the thread ended");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[gpui_kit::test]
fn one_decoder_thread(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), &[(gif(300, 128, 2), "gif")]);
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    settle(&v, cx);
    // holding `,` far back past the ring, with the key's repeat: a step back tells the thread, it starts no other
    for _ in 0..20 {
        cx.simulate_keystrokes(",");
        cx.run_until_parked();
    }
    // the threads this test process has, by name (nextest runs each test in a process of its own)
    #[cfg(target_os = "linux")]
    {
        let alive = std::fs::read_dir("/proc/self/task")
            .unwrap()
            .flatten()
            .filter(|t| {
                std::fs::read_to_string(t.path().join("comm"))
                    .is_ok_and(|n| n.trim() == mezzotint_app::animation::THREAD)
            })
            .count();
        assert_eq!(alive, 1, "{alive} decoder threads");
    }
    // and the step lands: 20 back from frame 0 is frame 280
    let deadline = Instant::now() + Duration::from_secs(30);
    while frame(&v, cx) != Some(280) {
        cx.run_until_parked();
        v.update(cx, Viewer::pull_frames);
        assert!(Instant::now() < deadline, "the step never landed: {:?}", frame(&v, cx));
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[gpui_kit::test]
fn cover_before_decode(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), &[(fixture("anim.gif"), "gif")]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    cx.update(|window, _| window.activate_window());
    frames(cx);
    view.update(cx, |app, cx| app.go(Screen::Gallery("anim".into()), cx));
    frames(cx);
    // open the picture and cover the window before its full-size decode has landed
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    view.update(cx, MezzotintApp::toggle_hidden);
    let v = view
        .read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer opened");
    assert!(v.read_with(cx, |v, _| v.frames().is_none()), "nothing decoded yet");
    for _ in 0..50 {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..10 {
        advance(cx, Duration::from_millis(100));
        assert!(
            paused(&v, cx).is_none_or(|p| p),
            "an animation that starts under the cover starts paused"
        );
        assert!(
            matches!(frame(&v, cx), None | Some(0)),
            "no frame moves under the cover"
        );
    }
    view.update(cx, MezzotintApp::toggle_hidden);
    frames(cx);
    advance(cx, Duration::from_millis(500));
    assert!(matches!(frame(&v, cx), None | Some(0)), "coming back doesn't resume");
}

#[gpui_kit::test]
fn step_back_to_first_keeps_count(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), &[(gif(300, 128, 2), "gif")]);
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    // play past the ring
    for _ in 0..30 {
        settle(&v, cx);
        advance(cx, Duration::from_millis(20));
    }
    settle(&v, cx);
    let at = frame(&v, cx).unwrap();
    assert!(at >= 30, "{at}");
    keys("k", &v, cx);
    // back to the first frame, across seeks (each step past the ring's back is one)
    for _ in 0..at {
        keys(",", &v, cx);
    }
    assert_eq!(frame(&v, cx), Some(0));
    assert_eq!(v.read_with(cx, |v, _| v.frames().unwrap().total()), 300);
    assert_eq!(v.read_with(cx, |v, _| v.frame_counter()), Some("1 / 300".into()));
    keys(",", &v, cx);
    assert_eq!(frame(&v, cx), Some(299), "before the first: the last");
}

#[gpui_kit::test]
fn turning_keeps_the_pause(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), &[(fixture("anim.gif"), "gif")]);
    let (_, v, cx) = open_at(cx, &data, d.path(), 0);
    settle(&v, cx);
    keys("k", &v, cx);
    assert_eq!(paused(&v, cx), Some(true));
    keys("r", &v, cx);
    assert_eq!(paused(&v, cx), Some(true), "turned, still paused");
    // and K plays it again
    keys("k", &v, cx);
    assert_eq!(paused(&v, cx), Some(false));
}

#[test]
fn gif_frame_past_its_screen_is_a_still() {
    // a 1 x 1 logical screen holding two 5000 x 5000 frames: each would be allocated whole
    let mut b = b"GIF89a".to_vec();
    b.extend([1, 0, 1, 0, 0, 0, 0]);
    for _ in 0..2 {
        b.push(0x2C);
        b.extend([0, 0, 0, 0]);
        b.extend(5000u16.to_le_bytes());
        b.extend(5000u16.to_le_bytes());
        b.extend([0, 2, 0]);
    }
    b.push(0x3B);
    assert_eq!(animated(&b), None, "shown as a still");
    assert_eq!(
        animated(&gif(2, 16, 2)),
        Some(Format::Gif),
        "frames inside the screen play"
    );
}
