//! The viewer's slideshow controls: starting a show (full screen), its keys and orders, saved preferences, and
//! quick-hide's pause.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::order::{PictureSort, sort_pictures};
use mezzotint_app::pictures::{PicturesView, PlaySource};
use mezzotint_app::prefs::Prefs;
use mezzotint_app::preload::Kind;
use mezzotint_app::slideshow::{Order, Sequence, SlidePrefs, Transition};
use mezzotint_app::viewer::{NOTE_FOR, Opening, TICK, Viewer};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

/// Galleries whose pictures all differ in size, so the byte and pixel orders aren't the gallery's.
fn library(dir: &Path, key: Option<&str>) -> PathBuf {
    common::library_painted(dir, key, &[("alpha", 6), ("beta", 3)], &|i, rgb| {
        let (w, h) = [(9, 4), (30, 20), (12, 40), (50, 6), (7, 7), (22, 33)][i];
        image::RgbImage::from_fn(w, h, |x, y| {
            let wave = |v: u32| u8::try_from(v % 256).unwrap();
            image::Rgb([rgb[0] ^ wave(x * 13), rgb[1] ^ wave(y * 29), rgb[2]])
        })
    })
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
    extra: &[(&str, &str)],
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let mut vars = vec![("DATA_DIR", data.to_str().unwrap())];
    vars.extend_from_slice(extra);
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    (view, cx)
}

fn go(view: &Entity<MezzotintApp>, screen: Screen, cx: &mut VisualTestContext) -> Entity<PicturesView> {
    view.update(cx, |app, cx| app.go(screen, cx));
    frames(cx);
    view.read_with(cx, |app, _| app.pictures.clone())
        .expect("the grid is up")
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

/// Play all, from the Galleries toolbar's More menu.
fn play_all(cx: &mut VisualTestContext) {
    click(cx, "galleries-more");
    let at = cx.update(|window, cx| {
        window.render_frame(cx);
        gpui_kit::test::TestQueryExt::find_all_by_role(&*window, gpui_kit::Role::MenuItem)
            .into_iter()
            .find(|e| e.label() == Some("Play all"))
            .unwrap()
            .bounds()
            .center()
    });
    cx.simulate_click(at, gpui_kit::Modifiers::none());
    cx.run_until_parked();
}

fn viewer(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<Viewer> {
    view.read_with(cx, |app, _| app.viewer.clone()).expect("a viewer is up")
}

fn keys(keystrokes: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keystrokes);
    frames(cx);
}

fn fullscreen(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.is_fullscreen())
}

fn index(v: &Entity<Viewer>, cx: &mut VisualTestContext) -> usize {
    v.read_with(cx, |v, _| v.index)
}

/// A gallery's viewer opened from tile `at`, not playing.
fn viewer_at(view: &Entity<MezzotintApp>, at: usize, cx: &mut VisualTestContext) -> Entity<Viewer> {
    // with a key the folder is an id and "alpha" its title
    let folder = view.read_with(cx, |app, cx| {
        let grid = app.galleries.as_ref().expect("the galleries grid is up").read(cx);
        grid.list.iter().find(|g| g.title == "alpha").unwrap().name.clone()
    });
    go(view, Screen::Gallery(folder), cx);
    click(cx, ("picture-tile", at));
    viewer(view, cx)
}

fn saved(data: &Path, key: Option<&str>) -> Prefs {
    let lib = OpenLibrary::open(data.to_path_buf(), &|_: &str| None, key.map(|k| Key::parse(k).unwrap())).unwrap();
    Prefs::load(&lib)
}

/// Lets the background save finish: until `prefs.json` says `done`.
fn wait_for_prefs(data: &Path, key: Option<&str>, cx: &mut VisualTestContext, done: impl Fn(&Prefs) -> bool) {
    for _ in 0..100 {
        cx.run_until_parked();
        if data.join("stillroom/prefs.json").exists() && done(&saved(data, key)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("prefs.json never reached the state");
}

#[gpui_kit::test]
fn slideshow_button_plays_fullscreen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    go(&view, Screen::Gallery("alpha".into()), cx);
    assert!(!fullscreen(cx));
    click(cx, "slideshow");
    let v = viewer(&view, cx);
    v.read_with(cx, |v, _| assert!(v.index == 0 && v.playing));
    assert!(fullscreen(cx), "a slideshow goes full screen");
    assert!(
        cx.update(|window, _| window.try_find("sidebar").is_none()),
        "drawn alone"
    );
    keys("i", cx);
    keys("escape", cx);
    assert!(
        view.read_with(cx, |app, _| app.viewer.is_some()),
        "the first Esc closes the panel"
    );
    keys("escape", cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_none()));
    assert!(!fullscreen(cx), "closing leaves the full screen it entered");
}

#[gpui_kit::test]
fn already_fullscreen_stays_fullscreen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    go(&view, Screen::Gallery("alpha".into()), cx);
    cx.update(|window, _| window.toggle_fullscreen());
    click(cx, "slideshow");
    assert!(view.read_with(cx, |app, _| !app.entered_fullscreen));
    keys("escape", cx);
    assert!(view.read_with(cx, |app, _| app.viewer.is_none()));
    assert!(fullscreen(cx), "the person's own full screen stays");
}

/// Shift+F during a show hands full screen to the person: closing no longer leaves it.
#[gpui_kit::test]
fn shift_f_takes_over_fullscreen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    go(&view, Screen::Gallery("alpha".into()), cx);
    click(cx, "slideshow");
    keys("shift-f shift-f", cx);
    assert!(fullscreen(cx));
    keys("escape", cx);
    assert!(fullscreen(cx), "toggled by hand, so it stays");
}

#[gpui_kit::test]
fn starred_slideshow_plays_starred(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    for (gallery, at) in [("alpha", 1), ("alpha", 4), ("beta", 2)] {
        let grid = go(&view, Screen::Gallery(gallery.into()), cx);
        grid.update(cx, |g, cx| {
            let file = g.items[at].1.file.clone();
            g.set_star(gallery, &file, true, cx);
        });
        frames(cx);
    }
    let grid = go(&view, Screen::Starred, cx);
    let shown = grid.read_with(cx, |g, _| {
        g.shown
            .iter()
            .map(|&i| (g.items[i].0.clone(), g.items[i].1.file.clone()))
            .collect::<Vec<_>>()
    });
    assert_eq!(shown.len(), 3);
    click(cx, "slideshow");
    let v = viewer(&view, cx);
    let items = v.read_with(cx, |v, _| {
        v.items
            .iter()
            .map(|(g, p)| (g.clone(), p.file.clone()))
            .collect::<Vec<_>>()
    });
    assert_eq!(items, shown);
    assert!(v.read_with(cx, |v, _| v.playing));
}

#[gpui_kit::test]
fn play_all_starts_playing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    play_all(cx);
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::Play(PlaySource::All)
    );
    let v = viewer(&view, cx);
    v.read_with(cx, |v, _| {
        assert_eq!((v.index, v.playing, v.items.len()), (0, true, 9));
    });
    assert!(fullscreen(cx));
    keys("escape", cx);
    assert!(
        view.read_with(cx, |a, _| a.viewer.is_none() && a.pictures.is_some()),
        "back on the Play grid"
    );
    assert!(!fullscreen(cx));
}

#[gpui_kit::test]
fn space_plays_and_pauses(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let v = viewer_at(&view, 2, cx);
    assert!(!v.read_with(cx, |v, _| v.playing));
    keys("space", cx);
    assert!(v.read_with(cx, |v, _| v.playing));
    assert!(!fullscreen(cx), "Space doesn't change full screen");
    keys("space", cx);
    assert!(!v.read_with(cx, |v, _| v.playing));
    // Play is in the slideshow button's popover, with the speed and loop: the bar keeps one button for them
    assert!(
        !cx.update(|window, _| window.try_find("viewer-play").is_some()),
        "no separate Play on the bar"
    );
    click(cx, "viewer-slideshow");
    click(cx, "viewer-slide-play");
    assert!(v.read_with(cx, |v, _| v.playing), "the popover's Play");
    assert_eq!(index(&v, cx), 2);
}

#[gpui_kit::test]
fn speed_keys_step_and_save(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1));
    let (view, cx) = open(cx, &data, d.path(), &[("MEZZOTINT_KEY", K1)]);
    let v = viewer_at(&view, 0, cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs.interval), 3000);
    keys("] ]", cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs.interval), 1000);
    keys("[", cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs.interval), 2000);
    keys("-", cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs.interval), 3000, "- is slower too");
    keys("+", cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs.interval), 2000, "+ is faster too");
    // the zoom keys hold the same keys with secondary: they zoom the window and leave the speed alone
    keys("secondary-=", cx);
    assert_eq!(view.read_with(cx, |a, _| a.prefs.appearance.zoom.get()), 110);
    keys("secondary-- secondary--", cx);
    assert_eq!(view.read_with(cx, |a, _| a.prefs.appearance.zoom.get()), 90);
    keys("secondary-0", cx);
    assert_eq!(view.read_with(cx, |a, _| a.prefs.appearance.zoom.get()), 100);
    assert_eq!(
        v.read_with(cx, |v, _| v.prefs.interval),
        2000,
        "the zoom keys left the speed alone"
    );
    assert!(v.read_with(cx, |v, _| {
        v.status().starts_with("2 s · Gallery order · Loop on · Crossfade")
    }));
    wait_for_prefs(&data, Some(K1), cx, |p| p.viewer.interval == 2000);
    let raw = std::fs::read(data.join("stillroom/prefs.json")).unwrap();
    assert!(mezzotint_core::sealed::is_sealed(&raw), "sealed with the key");
}

#[gpui_kit::test]
fn s_shuffles_and_back(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let v = viewer_at(&view, 2, cx);
    v.update(cx, |v, _| v.seed = 7);
    keys("s", cx);
    assert_eq!(index(&v, cx), 2, "the picture stays");
    let items = v.read_with(cx, |v, _| v.items.clone());
    let want = Sequence::new(&items, Order::Shuffle, 2, 7);
    assert_eq!(
        v.read_with(cx, |v, _| v.sequence()),
        (0..want.len()).map(|p| want.at(p)).collect::<Vec<_>>()
    );
    for p in 1..want.len() {
        keys("right", cx);
        assert_eq!(index(&v, cx), want.at(p), "→ walks the shuffle");
    }
    keys("right", cx);
    assert_eq!(index(&v, cx), want.at(want.len() - 1), "stops at the end");
    keys("home", cx);
    assert_eq!(index(&v, cx), 2, "Home is the shuffle's first");
    keys("end", cx);
    let here = index(&v, cx);
    keys("s", cx);
    assert_eq!(index(&v, cx), here);
    assert_eq!(
        v.read_with(cx, |v, _| (v.prefs.order, v.sequence())),
        (Order::Gallery, (0..6).collect())
    );
}

#[gpui_kit::test]
fn o_cycles_orders(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let v = viewer_at(&view, 0, cx);
    keys("o", cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs.order), Order::Bytes);
    let items = v.read_with(cx, |v, _| v.items.clone());
    let pics: Vec<_> = items.iter().map(|i| &i.1).collect();
    let bytes = sort_pictures(&pics, PictureSort::Bytes, false);
    assert_ne!(bytes, (0..6).collect::<Vec<_>>(), "the fixture's sizes differ");
    let at = bytes.iter().position(|&i| i == 0).unwrap();
    if let Some(&next) = bytes.get(at + 1) {
        keys("right", cx);
        assert_eq!(index(&v, cx), next, "→ follows Largest file first");
    }
    assert_eq!(
        v.read_with(cx, |v, _| v.note().map(str::to_owned)).as_deref(),
        Some("Order: Largest file first")
    );
    assert!(cx.debug_bounds("viewer-note").is_some());
    cx.executor().advance_clock(NOTE_FOR);
    frames(cx);
    assert_eq!(
        v.read_with(cx, |v, _| v.note().map(str::to_owned)),
        None,
        "gone after 2 s"
    );
    for want in [Order::Pixels, Order::Shuffle, Order::Gallery] {
        keys("o", cx);
        assert_eq!(v.read_with(cx, |v, _| v.prefs.order), want);
    }
}

#[gpui_kit::test]
fn l_and_t_toggle(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let v = viewer_at(&view, 0, cx);
    keys("l", cx);
    assert!(!v.read_with(cx, |v, _| v.prefs.loop_on));
    keys("t", cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs.transition), Transition::KenBurns);
    keys("t", cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs.transition), Transition::None);
    assert!(v.read_with(cx, |v, _| v.status().ends_with("Loop off · None")));
    keys("l t", cx);
    v.read_with(cx, |v, _| {
        assert!(v.prefs.loop_on && v.prefs.transition == Transition::Fade);
    });
}

#[gpui_kit::test]
fn quick_hide_pauses(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let v = viewer_at(&view, 3, cx);
    keys("space", cx);
    assert!(v.read_with(cx, |v, _| v.playing));
    keys("`", cx);
    assert!(view.read_with(cx, |a, _| a.hidden));
    assert!(!v.read_with(cx, |v, _| v.playing), "paused under the cover");
    keys("`", cx);
    assert!(!view.read_with(cx, |a, _| a.hidden));
    assert!(!v.read_with(cx, |v, _| v.playing), "uncovering doesn't resume");
    assert_eq!(index(&v, cx), 3);
}

#[gpui_kit::test]
fn slideshow_prefs_come_back(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let want = SlidePrefs {
        interval: 500,
        transition: Transition::KenBurns,
        loop_on: false,
        order: Order::Pixels,
        wrap: false,
        bars: mezzotint_app::slideshow::Bars::Stay,
    };
    {
        let (view, cx) = open(cx, &data, d.path(), &[]);
        viewer_at(&view, 0, cx);
        keys("] ] ] t l o o", cx);
        wait_for_prefs(&data, None, cx, |p| p.viewer == want);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
    }
    let env = env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]);
    let (view, cx) = cx.add_window_view(|window, cx| {
        let mut app = MezzotintApp::new(env, cx);
        app.attach(window, cx);
        app
    });
    frames(cx);
    let v = viewer_at(&view, 0, cx);
    assert_eq!(v.read_with(cx, |v, _| v.prefs), want);
    let items = v.read_with(cx, |v, _| v.items.clone());
    let pics: Vec<_> = items.iter().map(|i| &i.1).collect();
    assert_eq!(
        v.read_with(cx, |v, _| v.sequence()),
        sort_pictures(&pics, PictureSort::Pixels, false)
    );
}

/// Runs the fake clock on from `t` to `until` ms, a `TICK` at a time (whole ticks only), rendering a frame after
/// each and then calling `each`. `t` counts from when the show started.
fn play_until(cx: &mut VisualTestContext, t: &mut u64, until: u64, each: &mut dyn FnMut(&mut VisualTestContext)) {
    let tick = u64::try_from(TICK.as_millis()).unwrap();
    while *t + tick <= until {
        cx.executor().advance_clock(TICK);
        cx.run_until_parked();
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
        *t += tick;
        each(cx);
    }
}

fn nothing(_: &mut VisualTestContext) {}

fn set_prefs(v: &Entity<Viewer>, cx: &mut VisualTestContext, interval: u32, transition: Transition, loop_on: bool) {
    v.update(cx, |v, _| {
        v.prefs = SlidePrefs {
            interval,
            transition,
            loop_on,
            ..v.prefs
        };
    });
}

fn play(v: &Entity<Viewer>, cx: &mut VisualTestContext) {
    v.update(cx, |v, cx| v.set_playing(true, cx));
    frames(cx);
}

/// A plain gallery "alpha" of `n` small pictures, its viewer open (paused) at `at`.
fn plain<'a>(
    cx: &'a mut TestAppContext,
    dir: &Path,
    n: usize,
    at: usize,
) -> (Entity<Viewer>, &'a mut VisualTestContext) {
    let data = common::library(dir, None, &[("alpha", n)]);
    let (view, cx) = open(cx, &data, dir, &[]);
    let v = viewer_at(&view, at, cx);
    (v, cx)
}

/// Makes item `at` of gallery "alpha" not a picture, and forgets any thumbnail made of it.
fn corrupt(data: &Path, file: &str) {
    std::fs::write(data.join("images/alpha").join(file), b"not a picture").unwrap();
    let stem = file.split('.').next().unwrap();
    for suffix in ["", "@2x"] {
        let _ = std::fs::remove_file(data.join("thumbs/alpha").join(format!("{stem}{suffix}.webp")));
    }
}

#[gpui_kit::test]
fn plays_at_pace(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = plain(cx, d.path(), 5, 0);
    set_prefs(&v, cx, 3000, Transition::Fade, true);
    play(&v, cx);
    let mut t = 0;
    play_until(cx, &mut t, 2990, &mut nothing);
    assert_eq!(index(&v, cx), 0, "still the first at {t} ms");
    play_until(cx, &mut t, 3010, &mut nothing);
    assert_eq!(index(&v, cx), 1, "the second at {t} ms");
    play_until(cx, &mut t, 6010, &mut nothing);
    assert_eq!(index(&v, cx), 2, "the third by {t} ms");
}

#[gpui_kit::test]
fn waits_for_original_then_moves_on(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    let file = grid.read_with(cx, |g, _| g.items[1].1.file.clone());
    corrupt(&data, &file);
    click(cx, ("picture-tile", 0_usize));
    let v = viewer(&view, cx);
    set_prefs(&v, cx, 3000, Transition::Fade, true);
    play(&v, cx);
    let mut t = 0;
    play_until(cx, &mut t, 3010, &mut nothing);
    assert_eq!(index(&v, cx), 0, "waits for the original at {t} ms");
    play_until(cx, &mut t, 4990, &mut nothing);
    assert_eq!(index(&v, cx), 0, "still waiting at {t} ms");
    play_until(cx, &mut t, 5010, &mut nothing);
    assert_eq!(index(&v, cx), 1, "gave up waiting at {t} ms (3000 + 2000)");
    cx.update(TestWindowExt::render_frame);
    assert!(cx.debug_bounds("viewer-problem").is_some(), "shown as didn't open");
    play_until(cx, &mut t, 7990, &mut nothing);
    assert_eq!(index(&v, cx), 1, "a late step starts the pause afresh ({t} ms)");
    play_until(cx, &mut t, 8030, &mut nothing);
    assert_eq!(index(&v, cx), 2, "a full pause after the late step ({t} ms)");
}

#[gpui_kit::test]
fn fast_mode_uses_thumbnails(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 100)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let grid = go(&view, Screen::Gallery("alpha".into()), cx);
    let files = grid.read_with(cx, |g, _| g.items.iter().map(|i| i.1.file.clone()).collect::<Vec<_>>());
    corrupt(&data, &files[7]);
    view.update(cx, |app, _| app.prefs.viewer.interval = 10);
    click(cx, "slideshow");
    let v = viewer(&view, cx);
    assert!(v.read_with(cx, |v, _| v.playing && v.prefs.interval == 10));
    let (mut t, mut moves, mut last) = (0, 0, 0);
    let mut shown = std::collections::HashSet::new();
    play_until(cx, &mut t, 1000, &mut |cx| {
        let (i, kind) = v.read_with(cx, |v, _| (v.index, v.shown_kind()));
        assert_eq!(kind, Some(Kind::Thumb), "item {i} at a fast pace");
        assert_ne!(i, 7, "the broken one is passed over");
        if i != last {
            moves += 1;
            last = i;
        }
        shown.insert(i);
    });
    assert!(moves > 40, "moved on {moves} times in a second");
    for i in shown {
        let stem = files[i].split('.').next().unwrap();
        assert!(
            data.join("thumbs/alpha").join(format!("{stem}@2x.webp")).exists(),
            "the 960 px thumbnail of {i}, named as the library names them"
        );
    }
}

#[gpui_kit::test]
fn stops_at_end_without_loop(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = plain(cx, d.path(), 5, 0);
    set_prefs(&v, cx, 250, Transition::Fade, false);
    play(&v, cx);
    let mut t = 0;
    play_until(cx, &mut t, 3000, &mut nothing);
    v.read_with(cx, |v, _| {
        assert_eq!(v.index, 4);
        assert!(!v.playing, "stopped at the end");
        assert!(!v.ticking(), "and the ticker went");
    });
}

/// A show follows Loop, never the viewer's wrap setting.
#[gpui_kit::test]
fn slideshow_keeps_loop(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = plain(cx, d.path(), 5, 3);
    set_prefs(&v, cx, 250, Transition::Fade, false);
    v.update(cx, |v, _| v.prefs.wrap = true);
    play(&v, cx);
    let mut t = 0;
    play_until(cx, &mut t, 3000, &mut nothing);
    v.read_with(cx, |v, _| {
        assert_eq!(v.index, 4);
        assert!(!v.playing, "wrap on, Loop off: the show still stops");
    });
}

#[gpui_kit::test]
fn loops_with_loop(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = plain(cx, d.path(), 5, 3);
    set_prefs(&v, cx, 250, Transition::Fade, true);
    play(&v, cx);
    let (mut t, mut seen) = (0, vec![3]);
    play_until(cx, &mut t, 1000, &mut |cx| {
        let i = index(&v, cx);
        if seen.last() != Some(&i) {
            seen.push(i);
        }
    });
    assert_eq!(seen[..4], [3, 4, 0, 1], "wraps to the first");
    assert!(v.read_with(cx, |v, _| v.playing));
}

#[gpui_kit::test]
fn shuffle_plays_the_round(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = plain(cx, d.path(), 8, 2);
    v.update(cx, |v, _| v.seed = 7);
    keys("s", cx);
    set_prefs(&v, cx, 250, Transition::Fade, false);
    let items = v.read_with(cx, |v, _| v.items.clone());
    let want = Sequence::new(&items, Order::Shuffle, 2, 7);
    play(&v, cx);
    let (mut t, mut seen) = (0, vec![2]);
    play_until(cx, &mut t, 5000, &mut |cx| {
        let i = index(&v, cx);
        if seen.last() != Some(&i) {
            seen.push(i);
        }
    });
    assert_eq!(seen, (0..want.len()).map(|p| want.at(p)).collect::<Vec<_>>());
    let mut sorted = seen.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..8).collect::<Vec<_>>(), "every picture once");
    assert!(!v.read_with(cx, |v, _| v.playing), "then it stops");
}

#[gpui_kit::test]
fn nothing_advances_while_hidden(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let v = viewer_at(&view, 1, cx);
    set_prefs(&v, cx, 250, Transition::Fade, true);
    play(&v, cx);
    let mut t = 0;
    play_until(cx, &mut t, 300, &mut nothing);
    let here = index(&v, cx);
    assert_eq!(here, 2);
    keys("`", cx);
    assert!(view.read_with(cx, |a, _| a.hidden));
    play_until(cx, &mut t, 30_300, &mut nothing);
    assert_eq!(index(&v, cx), here, "nothing moved under the cover");
    assert!(!v.read_with(cx, |v, _| v.ticking()));
}

/// A show whose read-ahead window is bigger than the decoded budget.
struct Flat {
    /// Each picture's size, and how many.
    size: (u32, u32),
    count: usize,
    /// The budget: pictures, and pictures' worth of pixels.
    budget: (usize, u64),
    interval: u32,
    ms: u64,
    /// gallery.json lists every picture as 1 × 1, so the estimates are wrong low until each is decoded once.
    lie: bool,
}

/// Plays `show` and checks at every step that memory stays within the budget (the current and fading pictures may
/// stand beyond it), that decodes stay bounded and don't repeat (a window bigger than the budget once evicted
/// what it had just decoded and asked for it again, forever), and that every image let go reached `drop_image`.
fn memory_stays_flat(cx: &mut TestAppContext, show: &Flat) -> usize {
    let dir = tempfile::tempdir().unwrap();
    let (width, height) = show.size;
    let px = u64::from(width) * u64::from(height);
    let data = common::library_painted(dir.path(), None, &[("alpha", show.count)], &|_, rgb| {
        image::RgbImage::from_pixel(width, height, image::Rgb(rgb))
    });
    if show.lie {
        let path = data.join("images/alpha/gallery.json");
        let mut meta: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for file in meta["files"].as_array_mut().unwrap() {
            file["width"] = 1.into();
            file["height"] = 1.into();
        }
        std::fs::write(&path, meta.to_string()).unwrap();
    }
    let (view, cx) = open(cx, &data, dir.path(), &[]);
    let v = viewer_at(&view, 0, cx);
    // not show.count: the fixture's colours repeat every 256 and identical pictures are one file, so 300 made 256
    let listed = v.read_with(cx, |v, _| v.items.len());
    let (count, pictures) = show.budget;
    v.update(cx, |v, _| v.set_budget(count, pictures * px));
    set_prefs(&v, cx, show.interval, Transition::Fade, true);
    let before = v.read_with(cx, |v, _| v.decodes.load(Ordering::SeqCst));
    play(&v, cx);
    let (mut t, mut moves, mut last) = (0, 0, 0);
    play_until(cx, &mut t, show.ms, &mut |cx| {
        let i = v.read_with(cx, |v, _| {
            assert!(v.held_pixels() <= (pictures + 2) * px, "{} px held", v.held_pixels());
            assert!(v.cache_len() <= count + 2, "{} held", v.cache_len());
            assert!(v.in_flight() <= v.max_in_flight());
            // the first window, then one more per picture moved to; while the sizes lie, each picture may also be
            // decoded once too big for the window (and its stand-in), never more
            let decodes = v.decodes.load(Ordering::SeqCst) - before;
            let wasted = if show.lie { 2 * show.count } else { 0 };
            let bound = moves + 1 + usize::try_from(pictures).unwrap() + 3 + wasted;
            assert!(decodes <= bound, "{decodes} decodes for {moves} moves: decoding again");
            v.index
        });
        // pictures stepped past (a fast tick may pass two), loop on, gallery order
        moves += (i + listed - last) % listed;
        last = i;
    });
    v.update(cx, Viewer::pause);
    frames(cx);
    v.read_with(cx, |v, _| {
        let (kept, dropped) = (v.kept.load(Ordering::SeqCst), v.dropped.load(Ordering::SeqCst));
        assert_eq!(kept, v.cache_len() + dropped, "every image let go reached drop_image");
    });
    moves
}

#[gpui_kit::test]
fn slideshow_memory_is_flat(cx: &mut TestAppContext) {
    // 250 ms reads 8 ahead; the budget holds 4 pictures' worth
    let f = Flat {
        size: (100, 10),
        count: 30,
        budget: (6, 4),
        interval: 250,
        ms: 2 * 30 * 250 + 100,
        lie: false,
    };
    assert_eq!(memory_stays_flat(cx, &f), 60, "two rounds, one picture every 250 ms");
}

#[gpui_kit::test]
fn memory_is_flat_when_sizes_lie(cx: &mut TestAppContext) {
    // the listed sizes say everything fits: what actually comes back decides
    let f = Flat {
        size: (100, 10),
        count: 30,
        budget: (6, 4),
        interval: 250,
        ms: 2 * 30 * 250 + 100,
        lie: true,
    };
    assert!(memory_stays_flat(cx, &f) > 30, "the show goes on");
}

// five executor orders: under some (seeds 1 and 4), a picture coming up was evicted ahead of ones moved past and decoded again
#[gpui_kit::test(iterations = 5)]
fn fast_memory_is_flat(cx: &mut TestAppContext) {
    // 10 ms reads 80 thumbnails ahead; the budget holds 10 pictures' worth of these tall ones
    let f = Flat {
        size: (50, 600),
        count: 100,
        budget: (200, 10),
        interval: 10,
        ms: 1000,
        lie: false,
    };
    assert!(memory_stays_flat(cx, &f) > 30, "races on within the budget");
}

/// The brief's real size: 300 pictures of 1000 × 1000, a 20-picture, 10 MP budget, three rounds at 250 ms. About a
/// quarter of an hour of decodes in a debug build, so it runs on demand (`--run-ignored all`).
#[gpui_kit::test]
#[ignore = "minutes of 1 MP decodes; the small ones above pin the same bounds"]
fn slideshow_memory_is_flat_at_real_size(cx: &mut TestAppContext) {
    let f = Flat {
        size: (1000, 1000),
        count: 300,
        budget: (20, 10),
        interval: 250,
        ms: 3 * 300 * 250 + 100,
        lie: false,
    };
    assert_eq!(memory_stays_flat(cx, &f), 900);
}

#[gpui_kit::test]
fn fade_crossfades(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = plain(cx, d.path(), 5, 0);
    set_prefs(&v, cx, 3000, Transition::Fade, true);
    play(&v, cx);
    let alpha = |cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.leaving_alpha());
    let mut t = 0;
    play_until(cx, &mut t, 3010, &mut nothing);
    assert_eq!(index(&v, cx), 1);
    assert!((alpha(cx).unwrap() - 1.0).abs() < 0.01, "just after the step");
    play_until(cx, &mut t, 3410, &mut nothing);
    assert!((alpha(cx).unwrap() - 0.5).abs() < 0.01, "half way through 800 ms");
    play_until(cx, &mut t, 3830, &mut nothing);
    assert_eq!(alpha(cx), None, "over after 800 ms");

    // paused, End lets the first picture go from the cache while it fades: it leaves the atlas once the fade ends
    v.update(cx, |v, cx| v.set_playing(false, cx));
    keys("home", cx);
    play_until(cx, &mut t, 4300, &mut nothing);
    let before = v.read_with(cx, |v, _| v.dropped.load(Ordering::SeqCst));
    keys("end", cx);
    assert!(alpha(cx).is_some(), "a paused step fades too");
    assert!(!v.read_with(cx, |v, _| v.cached().contains(&0)));
    let mid = v.read_with(cx, |v, _| v.dropped.load(Ordering::SeqCst));
    play_until(cx, &mut t, 4700, &mut nothing);
    assert_eq!(alpha(cx), None);
    v.update(cx, |_, cx| cx.notify());
    frames(cx);
    let after = v.read_with(cx, |v, _| v.dropped.load(Ordering::SeqCst));
    assert!(after > mid, "the faded picture reached drop_image");
    assert!(mid >= before);

    for (interval, transition) in [(3000, Transition::None), (100, Transition::Fade)] {
        set_prefs(&v, cx, interval, transition, true);
        play(&v, cx);
        let mut t = 0;
        play_until(cx, &mut t, 7000, &mut |cx| {
            assert_eq!(alpha(cx), None, "{interval} ms, {transition:?}: no fade");
        });
        v.update(cx, |v, cx| v.set_playing(false, cx));
    }
}

#[gpui_kit::test]
fn paused_keeps_m2_window(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = plain(cx, d.path(), 9, 2);
    assert_eq!(v.read_with(cx, |v, _| v.cached()), [1, 2, 3]);
    set_prefs(&v, cx, 250, Transition::Fade, true);
    play(&v, cx);
    let mut t = 0;
    play_until(cx, &mut t, 1100, &mut nothing);
    keys("space", cx);
    let i = index(&v, cx);
    assert_eq!(i, 6);
    assert_eq!(
        v.read_with(cx, |v, _| v.cached()),
        [5, 6, 7],
        "back to the current one and its neighbours"
    );
}

/// The fake clock drives everything: slideshow code never reads the real time or sleeps (tests are exempt).
#[test]
fn slideshow_uses_executor_clock() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for file in [
        "slideshow.rs",
        "preload.rs",
        "viewer.rs",
        "lock.rs",
        "animation.rs",
        "gestures.rs",
        "reading.rs",
        "strip_view.rs",
    ] {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap();
        for banned in ["Instant::now", "SystemTime", "thread::sleep"] {
            assert!(!code.contains(banned), "{file} uses {banned}");
        }
    }
}

#[gpui_kit::test]
fn leaving_fullscreen_by_hand_is_noticed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    go(&view, Screen::Gallery("alpha".into()), cx);
    click(cx, "slideshow");
    assert!(view.read_with(cx, |a, _| a.entered_fullscreen));
    // the window manager takes the window out of full screen, then the person puts it back themselves
    cx.update(|window, _| window.toggle_fullscreen());
    frames(cx);
    assert!(view.read_with(cx, |a, _| !a.entered_fullscreen));
    cx.update(|window, _| window.toggle_fullscreen());
    frames(cx);
    keys("escape", cx);
    assert!(fullscreen(cx), "theirs now: closing leaves it");
}

#[gpui_kit::test]
fn failed_open_leaves_slideshow_fullscreen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    go(&view, Screen::Gallery("alpha".into()), cx);
    click(cx, "slideshow");
    assert!(fullscreen(cx));
    let missing = d.path().join("gone");
    view.update(cx, |app, cx| app.open(missing, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_none()), "the open failed");
    assert!(!fullscreen(cx), "the slideshow's full screen went with it");
}

/// A minimised or unmapped window draws nothing. A test window draws whenever it is dirty, so the undrawn viewer
/// here is one left out of the window's tree: its clock runs, its `render` never does.
// the decodes land in a different order under each seed; none may pile up or move the show
#[gpui_kit::test(iterations = 3)]
fn nothing_advances_undrawn(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 5)]);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let shown = viewer_at(&view, 0, cx);
    let items = shown.read_with(cx, |v, _| v.items.clone());
    let lib = view.read_with(cx, |a, _| a.library.clone()).unwrap();
    let prefs = SlidePrefs {
        interval: 250,
        transition: Transition::Fade,
        loop_on: true,
        wrap: false,
        bars: mezzotint_app::slideshow::Bars::Stay,
        order: Order::Gallery,
    };
    let opening = Opening {
        items,
        index: 0,
        gallery_names: None,
        blur: false,
        prefs,
        play: true,
        title: "alpha".into(),
        sources: std::sync::Arc::default(),
    };
    let v = cx.update(|window, cx| cx.new(|cx| Viewer::new(opening, lib, window, cx)));
    let mut t = 0;
    play_until(cx, &mut t, 30 * 250, &mut nothing);
    v.read_with(cx, |v, _| {
        assert!(v.playing && v.ticking(), "still playing");
        assert_eq!(v.index, 0, "nothing moved while nothing was drawn");
        let pending = v.kept.load(Ordering::SeqCst) - v.dropped.load(Ordering::SeqCst) - v.cache_len();
        // one image may wait: when picture 0's full size lands after its thumbnail, the thumbnail stand-in is
        // evicted, and evicted images leave the atlas in render, which an undrawn viewer never runs
        assert!(pending <= 1, "nothing piled up waiting for a frame: {pending}");
        assert!(v.cache_len() <= 9, "only the read-ahead window is decoded");
    });
}

#[gpui_kit::test]
fn moved_off_pictures_leave_the_atlas(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = plain(cx, d.path(), 5, 0);
    set_prefs(&v, cx, 3000, Transition::Fade, true);
    let in_atlas = |img: &std::sync::Arc<gpui_kit::RenderImage>, cx: &mut VisualTestContext| {
        cx.update(|window, _| window.has_image_atlas_entry(img))
    };
    let first = v.read_with(cx, |v, _| v.cached_image(0, Kind::Full)).expect("decoded");
    assert!(in_atlas(&first, cx), "painted");
    keys("right", cx);
    assert!(in_atlas(&first, cx), "still painted while it fades out");
    let mut t = 0;
    play_until(cx, &mut t, 400, &mut nothing);
    let held = v
        .read_with(cx, |v, _| v.cached_image(0, Kind::Full))
        .expect("still decoded, for ←");
    assert!(std::sync::Arc::ptr_eq(&held, &first));
    assert!(!in_atlas(&first, cx), "out of the atlas once the fade is over");
    let second = v.read_with(cx, |v, _| v.cached_image(1, Kind::Full)).expect("decoded");
    assert!(in_atlas(&second, cx));
    keys("left", cx);
    assert!(in_atlas(&first, cx), "back in when shown again");
    // no fade: off the atlas at once
    set_prefs(&v, cx, 3000, Transition::None, true);
    keys("right", cx);
    assert!(!in_atlas(&first, cx));
    assert!(v.read_with(cx, |v, _| v.cached_image(0, Kind::Full).is_some()));
}

/// A Ken Burns show at 3 s on a plain gallery, playing from the start.
fn ken_burns_show<'a>(cx: &'a mut TestAppContext, dir: &Path) -> (Entity<Viewer>, &'a mut VisualTestContext) {
    let (v, cx) = plain(cx, dir, 5, 0);
    set_prefs(&v, cx, 3000, Transition::KenBurns, true);
    play(&v, cx);
    (v, cx)
}

#[gpui_kit::test]
fn ken_burns_moves_on_clock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = ken_burns_show(cx, d.path());
    let kb = |v: &Entity<Viewer>, cx: &mut VisualTestContext| v.read_with(cx, mezzotint_app::viewer::Viewer::ken_burns);
    let (s0, _) = kb(&v, cx).expect("playing: it pans");
    let mut t = 0;
    play_until(cx, &mut t, 1000, &mut nothing);
    let (s1, _) = kb(&v, cx).unwrap();
    assert!(s1 > s0, "the scale grows with the clock: {s0} then {s1}");
    // paused: it holds where it was, however long the clock runs
    let before = kb(&v, cx);
    v.update(cx, |v, cx| v.set_playing(false, cx));
    frames(cx);
    let held = kb(&v, cx);
    cx.executor().advance_clock(TICK * 20);
    frames(cx);
    assert_eq!(kb(&v, cx), held);
    assert!(held.is_some(), "paused, the picture stays where it was");
    assert_eq!(held, before, "pausing doesn't snap it to fit");
    // playing again carries on from there, then moves on
    v.update(cx, |v, cx| v.set_playing(true, cx));
    frames(cx);
    assert_eq!(kb(&v, cx), held, "playing again doesn't snap it either");
    let mut t = 0;
    play_until(cx, &mut t, 1000, &mut nothing);
    let (s2, _) = kb(&v, cx).unwrap();
    assert!(s2 > held.unwrap().0, "it moves on from where it was");
}

/// The slide changes: the leaving picture fades out where Ken Burns had put it on the frame before, not at fit.
#[gpui_kit::test]
fn ken_burns_leaving_keeps_its_place(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (_v, cx) = ken_burns_show(cx, d.path());
    let (mut before, mut leaving) = (None, None);
    let mut t = 0;
    play_until(cx, &mut t, 4000, &mut |cx| {
        if leaving.is_some() {
            return;
        }
        leaving = cx.debug_bounds("viewer-leaving");
        if leaving.is_none() {
            before = cx.debug_bounds("viewer-picture");
        }
    });
    let before = before.expect("the picture was drawn");
    assert_eq!(leaving.expect("the slide changed with a fade"), before);
}

#[gpui_kit::test]
fn reduce_motion_no_pan(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = ken_burns_show(cx, d.path());
    let mut t = 0;
    play_until(cx, &mut t, 1000, &mut nothing);
    assert_eq!(v.read_with(cx, mezzotint_app::viewer::Viewer::ken_burns), None);
}

#[gpui_kit::test]
fn ken_burns_falls_back(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (v, cx) = ken_burns_show(cx, d.path());
    let kb = |v: &Entity<Viewer>, cx: &mut VisualTestContext| v.read_with(cx, mezzotint_app::viewer::Viewer::ken_burns);
    assert!(kb(&v, cx).is_some());
    // a fast show crossfades
    set_prefs(&v, cx, 100, Transition::KenBurns, true);
    assert_eq!(kb(&v, cx), None, "fast");
    set_prefs(&v, cx, 3000, Transition::KenBurns, true);
    assert!(kb(&v, cx).is_some());
    // zoomed by hand: the person's view wins
    v.update(cx, |v, _| v.zoomed = true);
    assert_eq!(kb(&v, cx), None, "zoomed");
    v.update(cx, |v, _| v.zoomed = false);
    // the crossfade and None never pan
    set_prefs(&v, cx, 3000, Transition::Fade, true);
    assert_eq!(kb(&v, cx), None);
}

/// The viewer has the window: the sidebar folds away while it shows and comes back on leaving; brought back there
/// with its key, it stays for the next viewer.
#[gpui_kit::test]
fn viewer_folds_the_sidebar(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None);
    let (view, cx) = open(cx, &data, d.path(), &[]);
    let sidebar = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.try_find("sidebar").is_some()
        })
    };
    assert!(sidebar(cx), "beside the grids");
    let v = viewer_at(&view, 0, cx);
    assert!(!sidebar(cx), "folded away under the viewer");
    keys("escape", cx);
    assert!(view.read_with(cx, |a, _| a.viewer.is_none()));
    assert!(sidebar(cx), "back on leaving it");
    let _ = v;
    let v = viewer_at(&view, 0, cx);
    keys("b", cx);
    assert!(sidebar(cx), "brought back");
    keys("escape", cx);
    viewer_at(&view, 1, cx);
    assert!(sidebar(cx), "the owner's choice is remembered");
    keys("b", cx);
    assert!(!sidebar(cx), "and folded away again");
    let _ = v;
}
