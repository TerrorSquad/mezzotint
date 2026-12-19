//! The 50k bench: the biggest gallery of a big library, scrolled from top to bottom, frame by frame.
//! `MEZZOTINT_BENCH_DATA=<library> cargo nextest run -p mezzotint-app --test bench --run-ignored only --release --no-capture`
//! (any library of about 300 galleries and 50k pictures, one of them about 5000).
//!
//! Its own `main` (`harness = false`): GPUI's Mac platform starts only on the main thread, and libtest runs every
//! test on a thread of its own. It answers nextest's `--list` with every bench as ignored, and runs the one named,
//! so each still runs in a process of its own (the memory budgets need that).
#![allow(clippy::unwrap_used, clippy::cast_precision_loss)]

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, HeadlessAppContext, WindowBounds, WindowOptions, px, size};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::grid_layout::{self, Layout};
use mezzotint_app::look::Look;
use mezzotint_app::selection::Mods;
use mezzotint_app::viewer::TICK;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Duration {
    let t = Instant::now();
    cx.update_window(window, |_, w, cx| w.render_frame(cx)).unwrap();
    t.elapsed()
}

fn rss_mb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        })
        .map_or(0, |kb| kb / 1024)
}

/// The app on `MEZZOTINT_BENCH_DATA` in a 1280 × 800 offscreen window.
fn start(
    home: &std::path::Path,
    render: bool,
) -> (HeadlessAppContext, AnyWindowHandle, gpui_kit::Entity<MezzotintApp>) {
    let data = std::env::var("MEZZOTINT_BENCH_DATA").expect("MEZZOTINT_BENCH_DATA names a big library");
    start_on(home, &data, render)
}

/// The app on the library at `data` in a 1280 × 800 offscreen window.
fn start_on(
    home: &std::path::Path,
    data: &str,
    render: bool,
) -> (HeadlessAppContext, AnyWindowHandle, gpui_kit::Entity<MezzotintApp>) {
    let data = data.to_string();
    let empty = home.join("empty.env");
    std::fs::write(&empty, "").unwrap();
    let vars: HashMap<String, String> = [
        ("DATA_DIR", data.as_str()),
        ("HOME", home.to_str().unwrap()),
        ("XDG_CONFIG_HOME", home.to_str().unwrap()),
        ("MEZZOTINT_ENV_FILE", empty.to_str().unwrap()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let env: mezzotint_app::app::Env = Arc::new(move |k| vars.get(k).cloned());

    // the real renderer where there is one (scale 2, so the bigger thumbnails, as on a HiDPI screen)
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(mezzotint_app::assets::AppAssets),
        move || {
            Ok(gpui_kit::platform::current_headless_renderer()
                .ok()
                .flatten()
                .filter(|_| render))
        },
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        mezzotint_app::app::bind_keys(cx);
    });
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: gpui_kit::point(px(0.), px(0.)),
            size: size(px(1280.), px(800.)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    // gpui-kit 0.13 opens the window on a task: run it to the end
    let opening = cx.update(|cx| {
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let mut app = MezzotintApp::new(env, cx);
                app.attach(window, cx);
                app
            })
        })
    });
    cx.run_until_parked();
    let (window, app) = cx.foreground_executor().block_on(opening).unwrap();
    (cx, window, app)
}

/// `layout` set as Settings would, then the grid scrolled top to bottom in 60 frames: (median, worst, the switch's
/// own frame). Justified rows are packed off the UI thread meanwhile.
fn scroll_in(
    layout: Layout,
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    grid: &gpui_kit::Entity<mezzotint_app::pictures::PicturesView>,
    shown: usize,
) -> (Duration, Duration, Duration) {
    cx.update_window(window, |_, w, cx| {
        let look = Look {
            layout,
            ..mezzotint_app::look::current(cx)
        };
        mezzotint_app::look::apply(look, w.appearance(), cx);
    })
    .unwrap();
    grid.update(cx, |g, _| g.reveal(0));
    let switch = frame(cx, window);
    cx.run_until_parked();
    frame(cx, window);
    assert!(grid.read_with(cx, |g, _| g.flow_ready()), "{layout:?} laid out");
    let mut times = Vec::new();
    for step in 0..60 {
        let at = shown * step / 59;
        grid.update(cx, |g, _| g.reveal(at.min(shown - 1)));
        times.push(frame(cx, window));
        // thumbnails load between frames, as background threads would meanwhile
        cx.run_until_parked();
    }
    times.sort();
    (times[times.len() / 2], times[times.len() - 1], switch)
}

fn bench_50k_frame() {
    let home = tempfile::tempdir().unwrap();
    let (mut cx, window, app) = start(home.path(), true);
    let t = Instant::now();
    for _ in 0..4 {
        cx.run_until_parked();
        frame(&mut cx, window);
    }
    cx.run_until_parked();
    let galleries = app
        .read_with(&cx, |app, _| app.galleries.clone())
        .expect("the library opened");
    println!("open + first sync + galleries: {:?}", t.elapsed());

    let lib = app.read_with(&cx, |app, _| app.library.clone()).unwrap();
    let t = Instant::now();
    lib.sync().unwrap();
    println!("a sync with nothing changed (Starred on focus): {:?}", t.elapsed());

    let (name, count) = galleries.read_with(&cx, |g, _| {
        let big = g.list.iter().max_by_key(|s| s.count).unwrap();
        (big.name.clone(), big.count)
    });
    let t = Instant::now();
    app.update(&mut cx, |app, cx| app.go(Screen::Gallery(name), cx));
    frame(&mut cx, window);
    let grid = app.read_with(&cx, |app, _| app.pictures.clone()).unwrap();
    // listed: the grid's own work (sync, fetch, sort); then the visible tiles' thumbnails, made and written on a
    // first view, off the UI thread
    while grid.read_with(&cx, |g, _| g.loading) {
        std::thread::sleep(Duration::from_micros(200));
        cx.run_until_parked();
    }
    let listed = t.elapsed();
    cx.run_until_parked();
    println!(
        "PicturesView of {count} pictures: listed in {listed:?}, its first thumbnails in by {:?}",
        t.elapsed()
    );
    let shown = grid.read_with(&cx, |g, _| g.shown.len());
    let name = grid.read_with(&cx, |g, _| match &g.source {
        mezzotint_app::pictures::Source::Gallery(n) => n.clone(),
        _ => unreachable!("a gallery's grid"),
    });
    let t = Instant::now();
    lib.sync_gallery(&name).unwrap();
    let synced = t.elapsed();
    let t = Instant::now();
    let pictures = lib.pictures(&name).unwrap();
    println!(
        "  of which sync_gallery {synced:?}, pictures {:?} ({})",
        t.elapsed(),
        pictures.len()
    );

    frame(&mut cx, window);
    cx.run_until_parked();
    // Search by look's indexer on its background threads meanwhile (colours: decoding is the heavy part)
    let looking = Arc::new(mezzotint_core::looks::Progress::default());
    let indexer = {
        let (lib, looking) = (lib.clone(), looking.clone());
        std::thread::spawn(move || {
            let todo = lib.looks_todo(false).unwrap();
            lib.index_looks(&todo, None, &looking).unwrap();
        })
    };
    // each layout in turn (the default set as Settings would), the grid scrolled top to bottom in each
    let mut results = Vec::new();
    for layout in Layout::ALL {
        let (median, worst, switch) = scroll_in(layout, &mut cx, window, &grid, shown);
        println!("{layout:?}: 60 frames: median {median:?}, worst {worst:?} (the switch {switch:?})");
        results.push((layout, median, worst.max(switch)));
    }
    looking.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    indexer.join().unwrap();
    println!(
        "indexer looked at {} pictures meanwhile",
        looking.done.load(std::sync::atomic::Ordering::SeqCst)
    );
    let thumbs = grid.read_with(&cx, |g, _| g.thumbs.clone());
    let (held, peak, limit, loads) = thumbs.read_with(&cx, |t, _| {
        (
            t.full_bytes() >> 20,
            t.peak_in_flight,
            t.max_in_flight(),
            t.loads.load(std::sync::atomic::Ordering::SeqCst),
        )
    });
    let rss = rss_mb();
    println!("thumbnails loaded {loads}, peak in flight {peak}/{limit}; full thumbnails {held} MB; RSS {rss} MB");
    // the memory budget (M29): the thumbnail cache's 512 MB and the rest of the app after scrolling all 50k pictures
    // in three layouts (845 MB measured)
    assert!(rss < 1200, "RSS after scrolling {rss} MB");
    for (layout, median, worst) in results {
        assert!(
            median < Duration::from_millis(16),
            "{layout:?}: median frame {median:?}"
        );
        assert!(worst < Duration::from_millis(50), "{layout:?}: worst frame {worst:?}");
    }
    assert!(peak <= limit, "{peak} jobs in flight, limit {limit}");
}

/// Justified rows for every picture in the library (about 50k, Play all's list), as the grid packs them off the UI
/// thread: under 50 ms.
fn bench_justify_50k() {
    let home = tempfile::tempdir().unwrap();
    let (cx, _window, app) = start(home.path(), false);
    for _ in 0..4 {
        cx.run_until_parked();
    }
    let lib = app
        .read_with(&cx, |app, _| app.library.clone())
        .expect("the library opened");
    lib.sync().unwrap();
    let all = lib.play(None).unwrap();
    let aspects: Vec<f32> = all
        .iter()
        .map(|(_, p)| match (p.width, p.height) {
            (Some(w), Some(h)) if h > 0 => w as f32 / h as f32,
            _ => 1.,
        })
        .collect();
    let mut times = Vec::new();
    let mut rows = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        rows = grid_layout::rows(&aspects, 1077., 200., 6., Layout::Justified);
        times.push(t.elapsed());
    }
    times.sort();
    let worst = times[times.len() - 1];
    println!(
        "justified rows of {} pictures: {} rows, median {:?}, worst {worst:?}",
        aspects.len(),
        rows.len(),
        times[times.len() / 2]
    );
    assert!(aspects.len() > 10_000, "a big library: {}", aspects.len());
    assert!(worst < Duration::from_millis(50), "packing took {worst:?}");
}

/// Picking at 50k (in `MEZZOTINT_BENCH_LAYOUT`, squares by default): in the biggest gallery, select all, a shift range across the whole grid, then a drag box over the
/// visible tiles while the grid scrolls, 60 frames (each one move of the box and its frame).
fn bench_select_50k() {
    let home = tempfile::tempdir().unwrap();
    let (mut cx, window, app) = start(home.path(), true);
    for _ in 0..4 {
        cx.run_until_parked();
        frame(&mut cx, window);
    }
    cx.run_until_parked();
    let galleries = app
        .read_with(&cx, |app, _| app.galleries.clone())
        .expect("the library opened");
    let name = galleries.read_with(&cx, |g, _| g.list.iter().max_by_key(|s| s.count).unwrap().name.clone());
    // `MEZZOTINT_BENCH_LAYOUT=justified` (or shape) picks in that layout; squares by default
    let layout = std::env::var("MEZZOTINT_BENCH_LAYOUT")
        .ok()
        .and_then(|w| Layout::from_name(&w))
        .unwrap_or_default();
    cx.update_window(window, |_, w, cx| {
        let look = Look {
            layout,
            ..mezzotint_app::look::current(cx)
        };
        mezzotint_app::look::apply(look, w.appearance(), cx);
    })
    .unwrap();
    println!("layout {layout:?}");
    app.update(&mut cx, |app, cx| app.go(Screen::Gallery(name), cx));
    for _ in 0..3 {
        frame(&mut cx, window);
        cx.run_until_parked();
    }
    let grid = app.read_with(&cx, |app, _| app.pictures.clone()).unwrap();
    let shown = grid.read_with(&cx, |g, _| g.shown.len());

    let t = Instant::now();
    cx.update_window(window, |_, w, cx| grid.update(cx, |g, cx| g.pick_all(w, cx)))
        .unwrap();
    let all = t.elapsed();
    assert_eq!(grid.read_with(&cx, |g, _| g.selected.len()), shown);
    let all_frame = frame(&mut cx, window);
    println!("select all {shown}: {all:?}, then a frame {all_frame:?}");

    let plain = Mods {
        shift: false,
        toggle: false,
    };
    let shift = Mods {
        shift: true,
        toggle: false,
    };
    cx.update_window(window, |_, w, cx| grid.update(cx, |g, cx| g.click(0, plain, w, cx)))
        .unwrap();
    let t = Instant::now();
    cx.update_window(window, |_, w, cx| {
        grid.update(cx, |g, cx| g.click(shown - 1, shift, w, cx));
    })
    .unwrap();
    let range = t.elapsed();
    assert_eq!(grid.read_with(&cx, |g, _| g.selected.len()), shown);
    println!(
        "shift range across {shown}: {range:?}, then a frame {:?}",
        frame(&mut cx, window)
    );

    // the box starts in the top margin and follows the list's bottom-right corner while the grid scrolls
    grid.update(&mut cx, mezzotint_app::pictures::PicturesView::leave_selecting);
    grid.update(&mut cx, |g, _| g.reveal(0));
    frame(&mut cx, window);
    let list = grid.read_with(&cx, |g, _| g.list_bounds());
    let start = gpui_kit::point(list.left() + px(2.), list.top() + px(2.));
    let corner = gpui_kit::point(list.right() - px(4.), list.bottom() - px(4.));
    cx.update_window(window, |_, w, cx| grid.update(cx, |g, cx| g.box_start(start, w, cx)))
        .unwrap();
    let mut times = Vec::new();
    for step in 0..60 {
        let at = shown * step / 59;
        grid.update(&mut cx, |g, _| g.reveal(at.min(shown - 1)));
        frame(&mut cx, window);
        let t = Instant::now();
        grid.update(&mut cx, |g, cx| g.box_to(corner, cx));
        cx.update_window(window, |_, w, cx| w.render_frame(cx)).unwrap();
        times.push(t.elapsed());
        cx.run_until_parked();
    }
    let boxed = grid.read_with(&cx, |g, _| g.selected.len());
    times.sort();
    let (median, worst) = (times[times.len() / 2], times[times.len() - 1]);
    println!("drag box while scrolling, 60 frames: median {median:?}, worst {worst:?}; {boxed} picked at the end");
    assert!(boxed > shown / 2, "the box reached down the grid: {boxed}");
    assert!(all < Duration::from_millis(50), "select all {all:?}");
    assert!(median < Duration::from_millis(16), "median frame {median:?}");
    assert!(worst < Duration::from_millis(50), "worst frame {worst:?}");
}

/// "Play all" on the big library: its list time, then 3000 steps at 10 ms and 300 at 250 ms, a frame every tick.
/// Memory after warm-up must stay flat. Linux only (it reads `/proc/self/status`).
fn bench_play_rss() {
    if !cfg!(target_os = "linux") {
        println!("bench_play_rss: skipped, it reads /proc");
        return;
    }
    let home = tempfile::tempdir().unwrap();
    // Software Vulkan keeps the atlas's pages in this process's RSS and they keep growing (about 1.3 GB over the
    // run, though every image reaches drop_image), which a GPU would hold as VRAM. So the memory this checks is the
    // app's own, with nothing drawn; MEZZOTINT_BENCH_RENDER=1 draws the frames too and prints (see the numbers, no assert).
    let render = std::env::var("MEZZOTINT_BENCH_RENDER").is_ok();
    let (mut cx, window, app) = start(home.path(), render);
    for _ in 0..4 {
        cx.run_until_parked();
        frame(&mut cx, window);
    }
    // Play all (in the Galleries toolbar's More menu), since it is what starts playing at once
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        w.dispatch_action(Box::new(mezzotint_app::actions::PlayAll), cx);
    })
    .unwrap();
    let t = Instant::now();
    let grid = loop {
        cx.run_until_parked();
        frame(&mut cx, window);
        if let Some(g) = app.read_with(&cx, |app, _| app.pictures.clone())
            && !g.read_with(&cx, |g, _| g.loading)
        {
            break g;
        }
        assert!(t.elapsed() < Duration::from_secs(300), "the Play list never came");
    };
    let list_time = t.elapsed();
    let total = grid.read_with(&cx, |g, _| g.items.len());
    println!(
        "Play all: {total} pictures listed in {list_time:?}; RSS {} MB",
        rss_mb()
    );
    for _ in 0..4 {
        cx.run_until_parked();
        frame(&mut cx, window);
    }
    let viewer = app
        .read_with(&cx, |app, _| app.viewer.clone())
        .expect("the viewer opened");
    assert!(viewer.read_with(&cx, |v, _| v.playing), "Play all starts playing");

    let (mut samples, mut peak) = (Vec::new(), rss_mb());
    let (mut moved, mut last, mut next_sample) = (0usize, 0usize, 100usize);
    let mut at_500 = None;
    for (interval, steps) in [(10u32, 3000usize), (250, 300)] {
        viewer.update(&mut cx, |v, _| v.prefs.interval = interval);
        // restart the clock so the new interval applies from now
        viewer.update(&mut cx, |v, cx| v.set_playing(true, cx));
        let goal = moved + steps;
        while moved < goal {
            cx.advance_clock(TICK);
            cx.run_until_parked();
            frame(&mut cx, window);
            let (i, held, flight, limit) =
                viewer.read_with(&cx, |v, _| (v.index, v.held_pixels(), v.in_flight(), v.max_in_flight()));
            assert!(flight <= limit, "{flight} decodes in flight, limit {limit}");
            assert!(held <= 150_000_000 * 2, "{held} px held");
            // loop on, so a step is one picture on, wrapping at the end
            moved += (i + total - last) % total;
            last = i;
            while moved >= next_sample {
                let rss = rss_mb();
                peak = peak.max(rss);
                let (held, cached, kept, dropped, strip, grid_held) = viewer.read_with(&cx, |v, cx| {
                    (
                        v.held_pixels() >> 20,
                        v.cache_len(),
                        v.kept.load(std::sync::atomic::Ordering::SeqCst),
                        v.dropped.load(std::sync::atomic::Ordering::SeqCst),
                        v.strip.read(cx).full_bytes() >> 20,
                        grid.read(cx).thumbs.read(cx).full_bytes() >> 20,
                    )
                });
                println!(
                    "step {next_sample}: rss {rss} MB, held {held} MP, cached {cached}, kept {kept}, dropped {dropped}, strip {strip} MB, grid {grid_held} MB"
                );
                samples.push((next_sample, rss));
                if next_sample == 500 {
                    at_500 = Some(rss);
                }
                next_sample += 100;
            }
        }
    }
    println!("list {list_time:?}, peak RSS {peak} MB");
    println!("RSS by step: {samples:?}");
    if render {
        return;
    }
    // flat after warm-up, in each phase: the 250 ms phase decodes full-size pictures (a bigger share of the same
    // budget), so it is measured from its own first sample
    let base = at_500.expect("past step 500");
    for &(step, rss) in samples.iter().filter(|s| (501..=3000).contains(&s.0)) {
        assert!(rss <= base + 256, "step {step}: {rss} MB, {base} MB at step 500");
    }
    let slow = samples.iter().find(|s| s.0 > 3000).expect("the 250 ms phase sampled").1;
    for &(step, rss) in samples.iter().filter(|s| s.0 > 3000) {
        assert!(
            rss <= slow + 256,
            "step {step}: {rss} MB, {slow} MB at the phase's start"
        );
    }
    assert!(peak < 2048, "peak {peak} MB");
    animation_rss();
}

/// `bench_play_rss`'s animated picture and Ken Burns: the bench library is read only, so a small one of its own
/// holds a 300-frame 512 px GIF among stills, played as a slow Ken Burns slideshow for a minute of executor time. Its
/// frames come and go through the ring the whole time and every picture moves: memory stays flat.
fn animation_rss() {
    use image::codecs::gif::{GifEncoder, Repeat};
    let dir = tempfile::tempdir().unwrap();
    let gdir = dir.path().join("images/anim");
    std::fs::create_dir_all(&gdir).unwrap();
    let mut gif = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut gif, 30);
        enc.set_repeat(Repeat::Infinite).unwrap();
        for k in 0..300u32 {
            let px = image::Rgba([
                u8::try_from(k % 256).unwrap(),
                u8::try_from(k / 256 * 120).unwrap(),
                77,
                255,
            ]);
            let frame = image::RgbaImage::from_pixel(512, 512, px);
            let delay = image::Delay::from_numer_denom_ms(20, 1);
            enc.encode_frame(image::Frame::from_parts(frame, 0, 0, delay)).unwrap();
        }
    }
    let mut files = vec![(gif, "gif", (512, 512))];
    for k in 0..5u8 {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(640, 480, image::Rgb([k * 40, 90, 200]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        files.push((png.into_inner(), "png", (640, 480)));
    }
    let listed: Vec<_> = files
        .iter()
        .enumerate()
        .map(|(i, (bytes, ext, (w, h)))| {
            let file = format!("{}.{ext}", mezzotint_core::key::content_id(bytes, None));
            std::fs::write(gdir.join(&file), bytes).unwrap();
            serde_json::json!({ "file": file, "width": w, "height": h, "offset": i })
        })
        .collect();
    std::fs::write(
        gdir.join("gallery.json"),
        serde_json::json!({ "files": listed }).to_string(),
    )
    .unwrap();

    let home = tempfile::tempdir().unwrap();
    let (mut cx, window, app) = start_on(home.path(), dir.path().to_str().unwrap(), false);
    // an inactive window's animation waits
    cx.update_window(window, |_, w, _| w.activate_window()).unwrap();
    for _ in 0..4 {
        cx.run_until_parked();
        frame(&mut cx, window);
    }
    cx.update_window(window, |_, w, cx| {
        w.dispatch_action(Box::new(mezzotint_app::actions::PlayAll), cx);
    })
    .unwrap();
    let t = Instant::now();
    let viewer = loop {
        cx.run_until_parked();
        frame(&mut cx, window);
        if let Some(v) = app.read_with(&cx, |app, _| app.viewer.clone()) {
            break v;
        }
        assert!(t.elapsed() < Duration::from_secs(60), "Play all never played");
    };
    viewer.update(&mut cx, |v, cx| {
        v.prefs.interval = 5000;
        v.prefs.transition = mezzotint_app::slideshow::Transition::KenBurns;
        v.set_playing(true, cx);
    });
    let (mut samples, mut frames_seen, mut moving) = (Vec::new(), std::collections::HashSet::new(), 0);
    for tick in 0..3750 {
        cx.advance_clock(TICK);
        cx.run_until_parked();
        frame(&mut cx, window);
        let (shown, held, kb) = viewer.read_with(&cx, |v, cx| (v.frame(), v.held_pixels(), v.ken_burns(cx)));
        moving += usize::from(kb.is_some());
        assert!(held <= mezzotint_app::preload::MAX_PIXELS, "{held} px held");
        frames_seen.extend(shown);
        if tick % 250 == 0 {
            samples.push(rss_mb());
        }
    }
    println!(
        "animation: {} frames shown, RSS every 4 s: {samples:?}",
        frames_seen.len()
    );
    assert!(frames_seen.len() > 50, "the GIF played: {} frames", frames_seen.len());
    assert!(moving > 3000, "Ken Burns ran: {moving} of 3750 ticks");
    let base = samples[2];
    for (i, &rss) in samples.iter().enumerate().skip(2) {
        assert!(rss <= base + 64, "sample {i}: {rss} MB, {base} MB at 8 s");
    }
}

/// Typing a search at 50k: `w>2000 shape:portrait` one character every 50 ms of executor time, first in the biggest
/// gallery, then across the library (Show pictures' screen), two frames per character. The queries run off the UI
/// thread after the pause, so no frame waits for SQL; each query's own time is printed after.
fn bench_filter_typing() {
    const TEXT: &str = "w>2000 shape:portrait";
    let home = tempfile::tempdir().unwrap();
    let (mut cx, window, app) = start(home.path(), true);
    for _ in 0..4 {
        cx.run_until_parked();
        frame(&mut cx, window);
    }
    cx.run_until_parked();
    let galleries = app
        .read_with(&cx, |app, _| app.galleries.clone())
        .expect("the library opened");
    let name = galleries.read_with(&cx, |g, _| g.list.iter().max_by_key(|s| s.count).unwrap().name.clone());
    let mut times = Vec::new();
    for screen in [Screen::Gallery(name.clone()), Screen::Search(String::new())] {
        app.update(&mut cx, |app, cx| app.go(screen.clone(), cx));
        let t = Instant::now();
        let grid = loop {
            cx.run_until_parked();
            frame(&mut cx, window);
            if let Some(g) = app.read_with(&cx, |app, _| app.pictures.clone())
                && !g.read_with(&cx, |g, _| g.loading)
            {
                break g;
            }
            assert!(t.elapsed() < Duration::from_secs(300), "never listed");
        };
        let listed = grid.read_with(&cx, |g, _| g.items.len());
        for end in 1..=TEXT.len() {
            grid.update(&mut cx, |g, cx| g.search_changed(&TEXT[..end], true, cx));
            for _ in 0..2 {
                cx.advance_clock(Duration::from_millis(25));
                times.push(frame(&mut cx, window));
                cx.run_until_parked();
            }
        }
        cx.advance_clock(mezzotint_app::listing::SEARCH_PAUSE);
        cx.run_until_parked();
        frame(&mut cx, window);
        let shown = grid.read_with(&cx, |g, _| g.shown.len());
        println!("{screen:?}: {listed} pictures, {shown} match {TEXT:?}");
    }
    times.sort();
    let (median, worst) = (times[times.len() / 2], times[times.len() - 1]);
    println!(
        "{} frames while typing: median {median:?}, worst {worst:?}",
        times.len()
    );
    // each query as typed, as the grids ask the index
    let lib = app.read_with(&cx, |app, _| app.library.clone()).unwrap();
    let now = jiff::ZonedDateTime::now();
    for scope in [
        mezzotint_core::query_sql::PictureScope::Gallery(name),
        mezzotint_core::query_sql::PictureScope::Library,
    ] {
        for end in 1..=TEXT.len() {
            let Ok(q) = mezzotint_core::query::parse(&TEXT[..end]) else {
                continue;
            };
            let t = Instant::now();
            let n = lib.pictures_matching(&scope, &q, &now).unwrap().len();
            println!("  {scope:?} {:?}: {n} in {:?}", &TEXT[..end], t.elapsed());
        }
    }
    assert!(times.len() >= 60, "{} frames", times.len());
    assert!(median < Duration::from_millis(16), "median frame {median:?}");
    assert!(worst < Duration::from_millis(50), "worst frame {worst:?}");
}

/// Search by look's indexer with the real picture tower, loaded, on the 50k library while the biggest gallery
/// scrolls: the app's own memory (nothing drawn, as `bench_play_rss`) stays under the same 2048 MB. The tower is
/// what a round with pictures to look at holds; between rounds it is let go. `MEZZOTINT_BENCH_MODEL` names a folder
/// holding the model's four files (`looks::model::FILES`); the indexer records what it looks at in the library's
/// index, as the app would.
fn bench_looks_rss() {
    use mezzotint_core::looks::model::{DIR, FILES, Model};
    let Some(model_dir) = std::env::var_os("MEZZOTINT_BENCH_MODEL").filter(|_| cfg!(target_os = "linux")) else {
        println!("bench_looks_rss: skipped, it needs MEZZOTINT_BENCH_MODEL and reads /proc");
        return;
    };
    let home = tempfile::tempdir().unwrap();
    let own = home.path().join("own");
    std::fs::create_dir_all(own.join(DIR)).unwrap();
    for f in FILES {
        std::fs::copy(
            std::path::Path::new(&model_dir).join(f.name),
            own.join(DIR).join(f.name),
        )
        .unwrap();
    }
    let (mut cx, window, app) = start(home.path(), false);
    for _ in 0..4 {
        cx.run_until_parked();
        frame(&mut cx, window);
    }
    let galleries = app
        .read_with(&cx, |app, _| app.galleries.clone())
        .expect("the library opened");
    let before = rss_mb();
    let model = Arc::new(Model::load_vision(&own).unwrap());
    let loaded = rss_mb();
    let tower = model.clone();
    let embed: mezzotint_app::looks_view::EmbedFn = Arc::new(move |img| tower.embed_image(img).ok());
    // the switch on for this run only (prefs.json in the library is left as it was)
    app.update(&mut cx, |app, cx| {
        app.looks_embed = Some(embed);
        app.prefs.looks = true;
        app.start_looks(cx);
    });
    drop(model);
    let name = galleries.read_with(&cx, |g, _| g.list.iter().max_by_key(|s| s.count).unwrap().name.clone());
    app.update(&mut cx, |app, cx| app.go(Screen::Gallery(name), cx));
    frame(&mut cx, window);
    cx.run_until_parked();
    let grid = app.read_with(&cx, |app, _| app.pictures.clone()).unwrap();
    let shown = grid.read_with(&cx, |g, _| g.shown.len());
    let seconds = std::env::var("MEZZOTINT_BENCH_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(90u64);
    let (t, mut peak, mut step) = (Instant::now(), loaded, 0usize);
    let mut samples = Vec::new();
    while t.elapsed() < Duration::from_secs(seconds) {
        let at = (shown * (step % 60) / 59).min(shown - 1);
        grid.update(&mut cx, |g, _| g.reveal(at));
        frame(&mut cx, window);
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(50));
        let rss = rss_mb();
        peak = peak.max(rss);
        if step % 100 == 0 {
            samples.push((t.elapsed().as_secs(), rss));
        }
        step += 1;
    }
    let looked = app.read_with(&cx, |app, _| app.looks.as_ref().map_or(0, |h| h.shared.done()));
    app.update(&mut cx, |app, cx| app.stop_looks(cx));
    println!(
        "Search by look with the picture tower: RSS {before} MB before the model, {loaded} MB loaded; {looked} \
         pictures looked at in {seconds} s while scrolling; peak RSS {peak} MB; by second {samples:?}"
    );
    assert!(looked > 0, "the indexer ran");
    assert!(peak < 2048, "peak {peak} MB");
}

/// The vertical strip over the bench library's biggest gallery (about 5000 pictures), scrolled top to bottom in 60
/// frames: laying it out decodes nothing, frames stay quick, and memory stays flat. Memory is measured in a second
/// pass with nothing drawn, for the reason `bench_play_rss` gives (software Vulkan keeps the atlas's pages).
fn bench_strip_5000() {
    let (mut times, _) = strip_pass(true);
    times.sort();
    let (median, worst) = (times[times.len() / 2], times[times.len() - 1]);
    println!("strip, 60 frames: median {median:?}, worst {worst:?}");
    assert!(median < Duration::from_millis(16), "median frame {median:?}");
    assert!(worst < Duration::from_millis(50), "worst frame {worst:?}");
    if !cfg!(target_os = "linux") {
        return;
    }
    let (_, rss) = strip_pass(false);
    println!("RSS by step: {rss:?}");
    let base = rss[10];
    for (step, &mb) in rss.iter().enumerate().skip(10) {
        assert!(mb <= base + 256, "step {step}: {mb} MB, {base} MB at step 10");
    }
    assert!(rss.iter().all(|&mb| mb < 2048), "peak {:?} MB", rss.iter().max());
}

/// One run of the strip: each frame's time and the RSS after each step.
fn strip_pass(render: bool) -> (Vec<Duration>, Vec<u64>) {
    use std::sync::atomic::Ordering;
    let home = tempfile::tempdir().unwrap();
    let (mut cx, window, app) = start(home.path(), render);
    for _ in 0..4 {
        cx.run_until_parked();
        frame(&mut cx, window);
    }
    let galleries = app
        .read_with(&cx, |app, _| app.galleries.clone())
        .expect("the library opened");
    let name = galleries.read_with(&cx, |g, _| g.list.iter().max_by_key(|s| s.count).unwrap().name.clone());
    app.update(&mut cx, |app, cx| app.go(Screen::Gallery(name), cx));
    for _ in 0..3 {
        frame(&mut cx, window);
        cx.run_until_parked();
    }
    let grid = app.read_with(&cx, |app, _| app.pictures.clone()).unwrap();
    grid.update(&mut cx, |_, cx| {
        cx.emit(mezzotint_app::pictures::OpenViewer { index: 0, play: false });
    });
    for _ in 0..3 {
        frame(&mut cx, window);
        cx.run_until_parked();
    }
    let viewer = app
        .read_with(&cx, |app, _| app.viewer.clone())
        .expect("the viewer opened");
    let n = viewer.read_with(&cx, |v, _| v.items.len());
    let before = viewer.read_with(&cx, |v, _| v.decodes.load(Ordering::SeqCst));
    viewer.update(&mut cx, |v, cx| v.set_mode(mezzotint_app::reading::Mode::Strip, cx));
    let laid = frame(&mut cx, window);
    cx.run_until_parked();
    let (offsets, on_screen, decodes) = viewer.read_with(&cx, |v, _| {
        (
            v.strip_offsets().to_vec(),
            v.strip_visible(),
            v.decodes.load(Ordering::SeqCst) - before,
        )
    });
    println!("strip of {n} laid out in a {laid:?} frame, {decodes} decodes for {on_screen:?}");
    assert_eq!(offsets.len(), n + 1, "every picture laid out");
    assert!(decodes <= on_screen.end + 2, "laying out decoded {decodes}");
    let end = *offsets.last().unwrap();
    let (mut times, mut rss) = (Vec::new(), Vec::new());
    for step in 0..60 {
        let top = end * f64::from(step) / 59.0;
        viewer.update(&mut cx, |v, cx| v.strip_scroll_to(top, cx));
        times.push(frame(&mut cx, window));
        // the pictures on screen decode between frames, as background threads would meanwhile
        cx.run_until_parked();
        let held = viewer.read_with(&cx, |v, _| v.held_pixels());
        assert!(held <= mezzotint_app::preload::MAX_PIXELS, "{held} px held");
        rss.push(rss_mb());
    }
    (times, rss)
}

/// Start-up (M29): from nothing to the Galleries grid listed and drawn on the bench library, cold (no index: the
/// first open builds it) then warm three times (the median counts), with the RSS once it shows.
fn bench_start() {
    let data = std::env::var("MEZZOTINT_BENCH_DATA").expect("MEZZOTINT_BENCH_DATA names a big library");
    let shown = |data: &str| {
        let home = tempfile::tempdir().unwrap();
        let t = Instant::now();
        let (mut cx, window, app) = start_on(home.path(), data, true);
        loop {
            cx.run_until_parked();
            frame(&mut cx, window);
            let listed = app
                .read_with(&cx, |app, _| app.galleries.clone())
                .is_some_and(|g| g.read_with(&cx, |g, _| !g.loading && !g.list.is_empty()));
            if listed {
                frame(&mut cx, window);
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(120), "Galleries never listed");
            std::thread::sleep(Duration::from_millis(1));
        }
        (t.elapsed(), rss_mb())
    };
    let _ = std::fs::remove_file(Path::new(&data).join("mezzotint/index.db"));
    let (cold, _) = shown(&data);
    let mut warm: Vec<_> = (0..3).map(|_| shown(&data)).collect();
    warm.sort();
    println!(
        "start to Galleries drawn: cold (index built) {cold:?}, warm median {:?} (runs {:?}), RSS {} MB",
        warm[1].0,
        warm.iter().map(|w| w.0).collect::<Vec<_>>(),
        warm[1].1
    );
    // the budgets (M29): about 2.5x what this machine measured (0.9 s, 0.19 s, 260 MB on a Ryzen 5 5600X, 50k
    // synthetic pictures), so a slower runner passes and a clear regression fails
    assert!(cold < Duration::from_secs(3), "cold start {cold:?}");
    assert!(warm[1].0 < Duration::from_millis(500), "warm start {:?}", warm[1].0);
    assert!(warm[1].1 < 400, "RSS at start {} MB", warm[1].1);
}

/// A copy of the bench library for a bench that changes it, beside it under `~/.cache/mezzotint-bench/` and gone
/// with the returned folder. Pictures and thumbnails are hard links (one filesystem): the library never writes a
/// file in place (a new file and a rename), so the cached library's stay as they were. Mezzotint's own folder (the
/// index) and the top-level files are copied.
fn library_copy() -> tempfile::TempDir {
    fn walk(from: &Path, to: &Path, link: bool) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let (f, t) = (e.path(), to.join(e.file_name()));
            if e.file_type().unwrap().is_dir() {
                walk(&f, &t, link && e.file_name() != "mezzotint");
            } else if link {
                std::fs::hard_link(&f, &t).unwrap();
            } else {
                std::fs::copy(&f, &t).unwrap();
            }
        }
    }
    let data = std::env::var("MEZZOTINT_BENCH_DATA").expect("MEZZOTINT_BENCH_DATA names a big library");
    let data = Path::new(&data);
    let copy = tempfile::tempdir_in(data.parent().unwrap()).unwrap();
    for e in std::fs::read_dir(data).unwrap() {
        let e = e.unwrap();
        let to = copy.path().join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            walk(&e.path(), &to, e.file_name() != "mezzotint");
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
    copy
}

/// The app's loop until `done` holds after a frame: tasks one at a time in the scheduler's (shuffled) order, a frame
/// every 16 ms of wall time and whenever nothing is queued. Returns the longest the UI thread was held: a frame, or
/// a task that ran on it. In the app background tasks run on other threads, so a task counts as the UI's unless the
/// queues show it was a background one (nothing foreground waiting, or the background queue shrank while the
/// foreground one didn't): unsure counts as the UI's. Real threads are waited for in 1 ms naps.
fn until(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    what: &str,
    done: impl Fn(&mut HeadlessAppContext) -> bool,
) -> Duration {
    let ex = cx.background_executor().clone();
    let s = ex.dispatcher().as_test().unwrap().scheduler().clone();
    let (t, mut worst, mut drawn) = (Instant::now(), Duration::ZERO, Instant::now());
    loop {
        let (f0, b0) = s.pending_task_counts();
        let at = Instant::now();
        let ran = s.tick();
        let took = at.elapsed();
        let (f1, b1) = s.pending_task_counts();
        if ran && !(f0 == 0 || (b1 < b0 && f1 >= f0)) {
            worst = worst.max(took);
        }
        if !ran || drawn.elapsed() >= Duration::from_millis(16) {
            worst = worst.max(frame(cx, window));
            drawn = Instant::now();
            if done(cx) {
                return worst;
            }
        }
        if !ran {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(t.elapsed() < Duration::from_secs(600), "{what} never came");
    }
}

/// The app on a copy of the bench library, settled on Galleries.
fn start_copy(home: &Path, copy: &Path) -> (HeadlessAppContext, AnyWindowHandle, gpui_kit::Entity<MezzotintApp>) {
    let (mut cx, window, app) = start_on(home, copy.to_str().unwrap(), true);
    until(&mut cx, window, "Galleries", |cx| {
        app.read_with(cx, |app, _| app.galleries.clone())
            .is_some_and(|g| g.read_with(cx, |g, _| !g.loading && !g.list.is_empty()))
    });
    (cx, window, app)
}

/// The pictures grid once `screen` has listed.
fn grid_on(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    app: &gpui_kit::Entity<MezzotintApp>,
    screen: Screen,
) -> gpui_kit::Entity<mezzotint_app::pictures::PicturesView> {
    app.update(cx, |app, cx| app.go(screen, cx));
    until(cx, window, "the grid", |cx| {
        app.read_with(cx, |app, _| app.pictures.clone())
            .is_some_and(|g| g.read_with(cx, |g, _| !g.loading && !g.items.is_empty()))
    });
    app.read_with(cx, |app, _| app.pictures.clone()).unwrap()
}

/// Lead 1 of M29's soak: every picture on Starred (about 2900, one in 17, across all 500 galleries) picked and set
/// aside. Times the UI thread's longest hold and the time until Starred has listed again with the toast up.
fn bench_set_aside_starred() {
    let (home, copy) = (tempfile::tempdir().unwrap(), library_copy());
    let (mut cx, window, app) = start_copy(home.path(), copy.path());
    let grid = grid_on(&mut cx, window, &app, Screen::Starred);
    cx.update_window(window, |_, w, cx| grid.update(cx, |g, cx| g.pick_all(w, cx)))
        .unwrap();
    let picked = grid.read_with(&cx, |g, _| g.selected.len());
    let t = Instant::now();
    grid.update(&mut cx, mezzotint_app::pictures::PicturesView::set_aside_selected);
    let action = t.elapsed();
    let worst = until(&mut cx, window, "the set-aside", |cx| {
        app.read_with(cx, |app, _| app.toast.is_some()) && grid.read_with(cx, |g, _| !g.loading && g.items.is_empty())
    });
    let total = t.elapsed();
    println!(
        "set aside {picked} on Starred: the action {action:?}, UI held at most {worst:?}, listed again with the \
         toast in {total:?}"
    );
    assert!(picked > 2000, "{picked} picked");
    assert!(
        action.max(worst) < Duration::from_millis(50),
        "UI held {:?}",
        action.max(worst)
    );
    // the budget: about 2.5x what this machine measured after the fix (0.75 s, from 4.8 s, on a Ryzen 5 5600X). On
    // macOS every atomic write's sync_all is a full flush of the drive (F_FULLFSYNC, about 5 ms on an M-series SSD),
    // and this writes in all 500 galleries: 3.6 s measured on 2026-12-19, so 5 s there
    let budget = Duration::from_secs(if cfg!(target_os = "macos") { 5 } else { 2 });
    assert!(total < budget, "listed again in {total:?}");
}

/// A stand-in for the picture tower (never the real model): a unit vector from the picture's first pixels, so the
/// indexer records a vector for every picture as it would with the model.
fn stand_in_embed() -> mezzotint_app::looks_view::EmbedFn {
    Arc::new(|img| {
        let px = img.as_bytes();
        let seed = px
            .iter()
            .take(64)
            .fold(1u32, |a, &b| a.wrapping_mul(31).wrapping_add(u32::from(b)));
        let mut v = [0f32; mezzotint_core::looks::model::DIM];
        for (i, x) in v.iter_mut().enumerate() {
            *x = ((seed as f32) * 0.001 + i as f32 * 0.37).sin();
        }
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        Some(v.map(|x| x / n))
    })
}

/// `m` (More like this) in the viewer on the biggest gallery's first picture, until the hits are listed: (the UI's
/// longest hold, the time to the hits drawn, how many, whether **Searching…** showed meanwhile).
fn like_this_in_viewer(
    cx: &mut HeadlessAppContext,
    window: AnyWindowHandle,
    app: &gpui_kit::Entity<MezzotintApp>,
    name: &str,
) -> (Duration, Duration, usize, bool) {
    let grid = grid_on(cx, window, app, Screen::Gallery(name.to_string()));
    grid.update(cx, |_, cx| {
        cx.emit(mezzotint_app::pictures::OpenViewer { index: 0, play: false });
    });
    until(cx, window, "the viewer", |cx| {
        app.read_with(cx, |app, _| app.viewer.is_some())
    });
    let viewer = app.read_with(cx, |app, _| app.viewer.clone()).unwrap();
    let rss = rss_mb();
    let t = Instant::now();
    viewer.update(cx, mezzotint_app::viewer::Viewer::like_this);
    let action = t.elapsed();
    let searching = app.read_with(cx, |app, _| app.looking.as_ref().is_some_and(|(_, slow)| *slow));
    let worst = until(cx, window, "More like this", |cx| {
        app.read_with(cx, |app, _| matches!(app.screen, Screen::Looks(_)))
            && app
                .read_with(cx, |app, _| app.pictures.clone())
                .is_some_and(|g| g.read_with(cx, |g, _| !g.loading))
    });
    let total = t.elapsed();
    let hits = app.read_with(cx, |app, _| match &app.screen {
        Screen::Looks(r) => r.hits.len(),
        _ => 0,
    });
    println!("  RSS {rss} MB before, {} MB after", rss_mb());
    (action.max(worst), total, hits, searching)
}

/// Leads 2 and 3 of M29's soak: `m` in the viewer at 50k. Without the model (Search by look off) it ranks by the
/// pictures' dHashes: made the first time (every picture decoded, a one-time cost, so **Searching…** with Stop shows
/// meanwhile), read from the index after. With the indexer's vectors (a stand-in embedder, never the real model) it
/// ranks by vector. The synthetic pictures have no near copies, so the dHash searches list none.
fn bench_like_this() {
    let (home, copy) = (tempfile::tempdir().unwrap(), library_copy());
    let (mut cx, window, app) = start_copy(home.path(), copy.path());
    let galleries = app.read_with(&cx, |app, _| app.galleries.clone()).unwrap();
    let name = galleries.read_with(&cx, |g, _| g.list.iter().max_by_key(|s| s.count).unwrap().name.clone());
    let (first_held, first, _, searching) = like_this_in_viewer(&mut cx, window, &app, &name);
    println!("More like this, no model, first (hashes made): UI held at most {first_held:?}, listed in {first:?}");
    let (held, again, _, _) = like_this_in_viewer(&mut cx, window, &app, &name);
    println!("More like this, no model, again: UI held at most {held:?}, listed in {again:?}");
    // the indexer with a stand-in embedder, until every picture has a vector (about 3 minutes: it commits each
    // picture's row on its own)
    app.update(&mut cx, |app, cx| {
        app.looks_embed = Some(stand_in_embed());
        app.prefs.looks = true;
        app.start_looks(cx);
    });
    until(&mut cx, window, "the vectors", |cx| {
        app.read_with(cx, |app, _| {
            app.looks
                .as_ref()
                .is_some_and(|h| h.shared.left() == 0 && h.shared.vectors().is_some_and(|v| v.0.len() >= 49_000))
        })
    });
    let (vec_held, by_vector, hits, _) = like_this_in_viewer(&mut cx, window, &app, &name);
    println!("More like this, with vectors: UI held at most {vec_held:?}, {hits} hits listed in {by_vector:?}");
    app.update(&mut cx, |app, cx| app.stop_looks(cx));
    for held in [first_held, held, vec_held] {
        assert!(held < Duration::from_millis(50), "UI held {held:?}");
    }
    // the budgets: about 2.5x what this machine measured (7.0 s, 0.53 s, 0.15 s on a Ryzen 5 5600X); the first
    // hashes every picture once, so it shows it is working instead of a time
    assert!(searching, "Searching… shows while the pictures are hashed");
    assert!(again < Duration::from_millis(1500), "again {again:?}");
    assert!(hits > 0, "ranked by vector");
    assert!(by_vector < Duration::from_millis(500), "with vectors {by_vector:?}");
}

/// Lead 4 of M29's soak: Surprise me from Galleries, until the gallery it picked has listed.
fn bench_surprise() {
    let home = tempfile::tempdir().unwrap();
    let data = std::env::var("MEZZOTINT_BENCH_DATA").unwrap();
    let (mut cx, window, app) = start_on(home.path(), &data, true);
    until(&mut cx, window, "Galleries", |cx| {
        app.read_with(cx, |app, _| app.galleries.clone())
            .is_some_and(|g| g.read_with(cx, |g, _| !g.loading && !g.list.is_empty()))
    });
    let mut runs = Vec::new();
    for _ in 0..5 {
        app.update(&mut cx, |app, cx| app.go(Screen::Galleries, cx));
        until(&mut cx, window, "Galleries", |cx| {
            app.read_with(cx, |app, _| app.galleries.clone())
                .is_some_and(|g| g.read_with(cx, |g, _| !g.loading))
        });
        let t = Instant::now();
        cx.update_window(window, |_, w, cx| {
            w.dispatch_action(Box::new(mezzotint_app::actions::Surprise), cx);
        })
        .unwrap();
        let action = t.elapsed();
        let worst = until(&mut cx, window, "the picked gallery", |cx| {
            app.read_with(cx, |app, _| matches!(app.screen, Screen::Gallery(_)))
                && app
                    .read_with(cx, |app, _| app.pictures.clone())
                    .is_some_and(|g| g.read_with(cx, |g, _| !g.loading && !g.items.is_empty()))
        });
        runs.push((action.max(worst), t.elapsed()));
    }
    println!("Surprise me, 5 runs (UI held, gallery listed): {runs:?}");
    // the budget: a gallery listed within a second (it measured 0.2-0.7 s on a Ryzen 5 5600X)
    for (held, listed) in &runs {
        assert!(*held < Duration::from_millis(50), "UI held {held:?}");
        assert!(*listed < Duration::from_secs(1), "listed in {listed:?}");
    }
}

/// Every bench, by name: a new one is a row here.
const BENCHES: &[(&str, fn())] = &[
    ("bench_50k_frame", bench_50k_frame),
    ("bench_justify_50k", bench_justify_50k),
    ("bench_select_50k", bench_select_50k),
    ("bench_play_rss", bench_play_rss),
    ("bench_filter_typing", bench_filter_typing),
    ("bench_looks_rss", bench_looks_rss),
    ("bench_strip_5000", bench_strip_5000),
    ("bench_start", bench_start),
    ("bench_set_aside_starred", bench_set_aside_starred),
    ("bench_like_this", bench_like_this),
    ("bench_surprise", bench_surprise),
];

/// What libtest's command line does for nextest: `--list` (the benches only with `--ignored`, as they need a big
/// library), and a run of the one bench named (all of them only when asked for the ignored ones, never by a plain
/// `cargo test`).
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let ignored = has("--ignored") || has("--include-ignored");
    if has("--list") {
        if ignored {
            for (name, _) in BENCHES {
                println!("{name}: test");
            }
        }
        return;
    }
    let named = args.iter().find(|a| !a.starts_with('-'));
    for (name, bench) in BENCHES {
        if named.map_or(ignored, |n| n == name) {
            println!("{name}: running");
            bench();
        }
    }
}
