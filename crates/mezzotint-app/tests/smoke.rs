//! Screenshot smoke: the real renderer draws each screen offscreen and the PNGs land in `target/smoke/`.
//! Without a GPU renderer (no Vulkan driver) it says so and passes; CI has lavapipe, so there it always runs.
#![allow(clippy::unwrap_used)]

mod common;

use common::{env, library, library_painted};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, HeadlessAppContext, TitlebarOptions, WindowBounds, WindowOptions,
    px, size,
};
use image::RgbaImage;
use mezzotint_app::app::{Env, MezzotintApp, Screen, TITLE};
use mezzotint_app::look::{self, ThemePref};
use mezzotint_app::reading::Mode;
use mezzotint_app::thumbs::QaKnobs;
use mezzotint_core::library::OpenLibrary;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const GALLERIES: [(&str, usize); 3] = [("alpha", 60), ("beta", 60), ("gamma", 60)];

/// Where the screenshots go: `target/smoke/`.
fn out_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/smoke");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A picture with fine detail for blur to wash out: a 2 px checker of its colour and black, solid in the middle
/// half so the viewer's centre is exactly its colour.
fn paint(rgb: [u8; 3]) -> image::RgbImage {
    image::RgbImage::from_fn(64, 48, |x, y| {
        let middle = (16..48).contains(&x) && (12..36).contains(&y);
        if middle || (x / 2 + y / 2) % 2 == 0 {
            image::Rgb(rgb)
        } else {
            image::Rgb([0, 0, 0])
        }
    })
}

/// The smoke fixture, 3 galleries × 60 pictures of distinct colours, with a few starred. Gives back the data folder
/// and each picture's colour in writing order (gallery by gallery, then offset).
fn fixture(dir: &Path) -> (PathBuf, Vec<[u8; 3]>) {
    let colours = RefCell::new(Vec::new());
    let data = library_painted(dir, None, &GALLERIES, &|_, rgb| {
        colours.borrow_mut().push(rgb);
        paint(rgb)
    });
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    lib.sync().unwrap();
    for (name, _) in GALLERIES {
        for p in lib.pictures(name).unwrap().iter().step_by(7) {
            lib.set_starred(name, &p.file, true).unwrap();
        }
    }
    (data, colours.into_inner())
}

/// Writes the fixture where `SMOKE_FIXTURE` says, for tools/smoke/xvfb.sh.
#[test]
#[ignore = "a fixture writer for tools/smoke/xvfb.sh"]
fn make_fixture() {
    let dir = PathBuf::from(std::env::var("SMOKE_FIXTURE").expect("SMOKE_FIXTURE names the folder"));
    let (data, _) = fixture(&dir);
    welcomed(&data, None);
    println!("{}", data.display());
}

/// The welcome and the first-time hints already put away, so they don't push the window smoke's click coordinates
/// down.
fn welcomed(data: &Path, key: Option<&str>) {
    let key = key.map(|k| mezzotint_core::key::Key::parse(k).unwrap());
    let lib = OpenLibrary::open(data.to_path_buf(), &|_: &str| None, key).unwrap();
    lib.save_own_json(
        "prefs.json",
        &serde_json::json!({ "welcomed": true, "hintsSeen": all_hints() }),
    )
    .unwrap();
}

/// Every first-time hint's id: all of them seen.
fn all_hints() -> Vec<String> {
    mezzotint_app::hints::HINTS.iter().map(|h| h.id.to_string()).collect()
}

/// Writes a small keyed library where `SMOKE_FIXTURE` says, sealed with the key in `SMOKE_KEY` (and opened by the
/// passphrase in `SMOKE_PASS` too, when set), for the window smoke's lock step.
#[test]
#[ignore = "a fixture writer for tools/smoke/xvfb.sh"]
fn make_keyed_fixture() {
    let dir = PathBuf::from(std::env::var("SMOKE_FIXTURE").expect("SMOKE_FIXTURE names the folder"));
    let key = std::env::var("SMOKE_KEY").expect("SMOKE_KEY holds the key");
    let data = library(&dir, Some(&key), &[("alpha", 3), ("beta", 2)]);
    welcomed(&data, Some(&key));
    if let Ok(pass) = std::env::var("SMOKE_PASS") {
        let k = mezzotint_core::key::Key::parse(&key).unwrap();
        mezzotint_core::passphrase::set(&data, &k, &pass, mezzotint_core::passphrase::DEFAULT).unwrap();
    }
    println!("{}", data.display());
}

/// One app in an offscreen window that the real renderer draws.
struct Shot {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    app: Entity<MezzotintApp>,
    /// Thumbnail jobs every grid has started (`QaKnobs::thumb_jobs`).
    thumb_jobs: Arc<AtomicUsize>,
}

/// Thumbnail loads at once in every grid of a shot, whatever the machine's cores (`QaKnobs::thumb_loaders`).
const THUMB_LOADERS: usize = 2;
/// Rounds a screen gets to settle before the shot fails, naming what was still starting.
const SETTLE_CAP: usize = 200;

impl Shot {
    /// None when this machine has no headless renderer.
    fn start(env: Env) -> Option<Shot> {
        Self::start_sized(env, size(px(1024.), px(700.)))
    }

    fn start_sized(env: Env, window_size: gpui_kit::Size<gpui_kit::Pixels>) -> Option<Shot> {
        Self::start_with(env, window_size, THUMB_LOADERS)
    }

    fn start_with(env: Env, window_size: gpui_kit::Size<gpui_kit::Pixels>, loaders: usize) -> Option<Shot> {
        if !common::real_platform_here("smoke") {
            return None;
        }
        if !matches!(gpui_kit::platform::current_headless_renderer(), Ok(Some(_))) {
            println!("smoke: skipped, no GPU renderer (install mesa-vulkan-drivers)");
            assert!(std::env::var("CI").is_err(), "CI must render the smoke screenshots");
            return None;
        }
        let mut cx = HeadlessAppContext::with_platform(
            gpui_kit::platform::current_platform(true).text_system(),
            Arc::new(mezzotint_app::assets::AppAssets),
            gpui_kit::platform::current_headless_renderer,
        );
        let thumb_jobs = Arc::new(AtomicUsize::new(0));
        cx.update(|cx| {
            gpui_kit::init(cx);
            mezzotint_app::app::bind_keys(cx);
            cx.set_global(QaKnobs {
                thumb_loaders: Some(loaders),
                thumb_jobs: thumb_jobs.clone(),
                ..QaKnobs::default()
            });
        });
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: gpui_kit::point(px(0.), px(0.)),
                size: window_size,
            })),
            titlebar: Some(TitlebarOptions {
                title: Some(TITLE.into()),
                ..Default::default()
            }),
            focus: false,
            show: false,
            ..Default::default()
        };
        let (window, app) = common::open_headless(&mut cx, options, |window, cx| {
            cx.new(|cx| {
                let mut app = MezzotintApp::new(env, cx);
                app.attach(window, cx);
                app
            })
        });
        let mut shot = Shot {
            cx,
            window,
            app,
            thumb_jobs,
        };
        shot.frames();
        // the welcome (its own shot, `welcome.png`) and the first-time hints (`hint-downloads.png`) would push
        // every screen down
        shot.act(|app, _| {
            app.prefs.welcomed = true;
            app.prefs.hints_seen = all_hints();
        });
        Some(shot)
    }

    /// Draws until the background work (opening, listing, thumbnails) has settled: at least 8 frames, then until a
    /// frame starts no thumbnail load (the work it starts runs to the end before the next, on the test executor).
    fn frames(&mut self) {
        let mut quiet = false;
        for round in 0..SETTLE_CAP {
            self.cx.run_until_parked();
            let before = self.thumb_jobs.load(Ordering::Relaxed);
            self.cx
                .update_window(self.window, |_, w, cx| w.render_frame(cx))
                .unwrap();
            self.cx.run_until_parked();
            quiet = self.thumb_jobs.load(Ordering::Relaxed) == before;
            if round >= 7 && quiet {
                return;
            }
        }
        assert!(
            quiet,
            "the screen never settled: thumbnail loads still starting after {SETTLE_CAP} frames"
        );
    }

    fn act(&mut self, f: impl FnOnce(&mut MezzotintApp, &mut gpui_kit::Context<MezzotintApp>)) {
        self.app.update(&mut self.cx, f);
        self.frames();
    }

    fn save(&mut self, name: &str) -> RgbaImage {
        let img = self.cx.capture_screenshot(self.window).unwrap();
        img.save(out_dir().join(name)).unwrap();
        compare_baseline(name, &img);
        img
    }

    /// The screen in light as `<name>.png`, then in dark as `<name>-dark.png`, then back to light.
    fn twins(&mut self, name: &str) -> [RgbaImage; 2] {
        let light = self.save(&format!("{name}.png"));
        self.theme(ThemePref::Dark);
        let dark = self.save(&format!("{name}-dark.png"));
        self.theme(ThemePref::Light);
        assert!(distinct_colours(&light) > 2, "{name}.png is blank");
        assert!(distinct_colours(&dark) > 2, "{name}-dark.png is blank");
        [light, dark]
    }

    /// Draws in `theme`, as the setting would, without saving it into the fixture.
    fn theme(&mut self, theme: ThemePref) {
        self.act(|app, cx| {
            app.prefs.appearance.theme = theme;
            look::apply(app.prefs.appearance.clone(), app.system, cx);
        });
    }
}

/// The approved screenshots, one folder per OS (each renders text its own way): `tests/screens/<os>/`.
fn baseline_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/screens")
        .join(std::env::consts::OS)
}

/// A channel this far off counts the pixel as changed; renderers and drivers differ by a step or two in antialiasing.
const PIXEL_TOLERANCE: u8 = 24;
/// More changed pixels than this share fails the shot: a moved button or a new label is far more.
const CHANGED_SHARE: f64 = 0.002;
/// The share of changed pixels past which `MEZZOTINT_SHOTS=update` writes a new approved copy (about 200 pixels of a
/// 1024x700 shot): below the check's `CHANGED_SHARE`, so a change the check lets through still gets approved.
const UPDATE_SHARE: f64 = 0.0003;

/// Fails when `img` differs from its approved copy, leaving `<name>.diff.png` (changed pixels in red) beside it.
/// `MEZZOTINT_SHOTS=update` approves what was drawn. Without an approved copy it fails: a new shot is approved on
/// purpose, with the PNG in the commit.
///
/// The approved copies are drawn where `CI` is set: GitHub's runner and `mise run screens`' container (Ubuntu 24.04,
/// lavapipe and its fonts). Run natively, a desktop's own GPU and fonts draw other pixels (a Mesa upgrade on 2026-12-07
/// gave one a headless renderer, and every shot "changed"), so there the screens are drawn and checked for everything
/// else but neither compared nor approved: `mise run screens` does both.
fn compare_baseline(name: &str, img: &RgbaImage) {
    if std::env::var("CI").is_err() {
        println!("smoke: {name} not compared outside CI's renderer and fonts (mise run screens compares it)");
        return;
    }
    // kept at 1x and without alpha: a fifth of the size in the repo, and a moved control or new label still shows
    let img = &image::DynamicImage::ImageRgba8(image::imageops::resize(
        img,
        img.width() / 2,
        img.height() / 2,
        image::imageops::FilterType::Triangle,
    ))
    .to_rgb8();
    let path = baseline_dir().join(name);
    let update = std::env::var("MEZZOTINT_SHOTS").is_ok_and(|v| v == "update");
    let approve = || {
        std::fs::create_dir_all(baseline_dir()).unwrap();
        img.save(&path).unwrap();
    };
    if !path.exists() {
        assert!(
            update,
            "{name} has no approved copy in {}: MEZZOTINT_SHOTS=update approves it",
            path.display()
        );
        approve();
        return;
    }
    let want = image::open(&path).unwrap().into_rgb8();
    if want.dimensions() != img.dimensions() {
        assert!(update, "{name} changed size; MEZZOTINT_SHOTS=update approves it");
        approve();
        return;
    }
    let mut diff = image::RgbImage::new(img.width(), img.height());
    let mut changed = 0u32;
    for ((x, y, a), b) in img.enumerate_pixels().zip(want.pixels()) {
        let off = a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > PIXEL_TOLERANCE);
        changed += u32::from(off);
        diff.put_pixel(
            x,
            y,
            if off {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([a[0] / 3, a[1] / 3, a[2] / 3])
            },
        );
    }
    let share = f64::from(changed) / f64::from(img.width() * img.height());
    // within the tolerance the approved copy stays as it is: a clock in the text or an antialiasing step never
    // rewrites a file. An update run approves at a lower share than a check fails at, so a small real change (a
    // word, one new button) is written and reviewed, not left stale under the check's tolerance
    if share > UPDATE_SHARE && update {
        approve();
    } else if share > CHANGED_SHARE {
        let diff_path = out_dir().join(name.replace(".png", ".diff.png"));
        diff.save(&diff_path).unwrap();
        panic!(
            "{name} differs from its approved copy in {:.2} % of its pixels: see {}; MEZZOTINT_SHOTS=update approves it",
            share * 100.,
            diff_path.display()
        );
    }
}

fn distinct_colours(img: &RgbaImage) -> usize {
    img.pixels()
        .map(|p| p.0)
        .collect::<std::collections::HashSet<_>>()
        .len()
}

fn near(a: [u8; 3], b: [u8; 3], tolerance: u8) -> bool {
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= tolerance)
}

/// The same screen with 1, 2 and 8 thumbnail loads at once draws the same pixels: a shot never depends on the cores
/// of the machine taking it (M25's light grids drifted past `CHANGED_SHARE` between an 8-core and a 1-core run, the
/// tiles' edge pixels filtered against different atlas neighbours).
#[test]
fn shots_are_stable() {
    let mut got = Vec::new();
    for loaders in [1, 2, 8] {
        // a library of its own each time: the first open writes thumbnails, which a gallery's size counts
        let d = tempfile::tempdir().unwrap();
        let (data, _) = fixture(d.path());
        let Some(mut shot) = Shot::start_with(
            env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]),
            size(px(1024.), px(700.)),
            loaders,
        ) else {
            return;
        };
        let img = shot.cx.capture_screenshot(shot.window).unwrap();
        img.save(out_dir().join(format!("stable-{loaders}.png"))).unwrap();
        got.push((loaders, img));
    }
    let (_, first) = &got[0];
    for (loaders, img) in &got[1..] {
        assert!(
            img == first,
            "galleries drew differently with {loaders} thumbnail loads at once than with 1"
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)] // every screen in one run, in order
fn screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, colours) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.twins("galleries");
    // Linux's own title bar (`app_menu::title_bar`) with the ☰ in it; the window's buttons draw only on a desktop
    // that lets the window decorate itself, never in this window
    let bar = |on: Option<bool>| {
        move |_: &mut MezzotintApp, cx: &mut gpui_kit::Context<MezzotintApp>| {
            gpui_kit::BorrowAppContext::update_global::<QaKnobs, _>(cx, |k, _| {
                k.title_bar = on;
                k.menu_button = on;
            });
            cx.notify();
        }
    };
    shot.act(bar(Some(true)));
    shot.twins("title-bar");
    shot.act(bar(None));
    shot.act(|app, cx| app.go(Screen::Gallery("gamma".into()), cx));
    let [gallery, _] = shot.twins("gallery");
    // before any click, so the pointer is over nothing
    shot.act(MezzotintApp::toggle_blur);
    let [blur, _] = shot.twins("blur");
    shot.act(MezzotintApp::toggle_blur);
    // the hover ring and the hover star, on the second tile
    shot.cx
        .update_window(shot.window, |_, w, cx| w.hover(("picture-tile", 1usize), cx))
        .unwrap();
    shot.twins("gallery-hover");
    shot.act(|app, cx| app.go(Screen::Starred, cx));
    shot.twins("starred");
    shot.act(|app, cx| app.go(Screen::Settings, cx));
    shot.twins("settings");
    // the whole window at 150 % zoom (it fits 1280 px whole: `Zoom::fitted`), on Galleries, then back to 100 %
    shot.act(|app, cx| {
        app.go(Screen::Galleries, cx);
        app.set_zoom(look::Zoom::percent(150), cx);
        app.toast = None;
    });
    shot.twins("zoom-150");
    shot.act(|app, cx| app.set_zoom(look::Zoom::default(), cx));
    shot.act(|app, cx| {
        app.toast = None;
        app.go(Screen::Settings, cx);
    });
    // Show me's ring, over a Settings row
    shot.act(|app, cx| app.show(mezzotint_app::showme::Place::Settings, "quick-hide-key", cx));
    shot.twins("show-me");
    // after an update: the card over Galleries, then the cheat-sheet
    shot.act(|app, cx| {
        app.go(Screen::Galleries, cx);
        app.whats_new = true;
    });
    shot.twins("updated");
    shot.act(|app, _| {
        app.whats_new = false;
        app.cheat_sheet = true;
    });
    shot.twins("keys");
    shot.act(|app, _| app.cheat_sheet = false);
    shot.act(|app, cx| app.go(Screen::Gallery("gamma".into()), cx));
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click(("picture-tile", 0usize), cx))
        .unwrap();
    shot.frames();
    assert!(
        shot.app.read_with(&shot.cx, |app, _| app.viewer.is_some()),
        "the viewer opened"
    );
    let [viewer, viewer_dark] = shot.twins("viewer");
    // the details panel, the key list and the slideshow chip's popover
    let open = shot.app.read_with(&shot.cx, |app, _| app.viewer.clone()).unwrap();
    open.update(&mut shot.cx, |v, _| v.details = true);
    shot.frames();
    shot.twins("viewer-details");
    open.update(&mut shot.cx, |v, _| v.details = false);
    // a gallery read as a two-page spread and as a strip, in the viewer's own dark
    for (mode, name) in [(Mode::Spread, "viewer-spread"), (Mode::Strip, "viewer-strip")] {
        open.update(&mut shot.cx, |v, cx| {
            v.set_mode(mode, cx);
            // the first two pictures side by side, not the cover alone
            v.set_spread(
                mezzotint_app::reading::SpreadPrefs {
                    cover_alone: false,
                    ..v.spread
                },
                cx,
            );
        });
        shot.frames();
        shot.twins(name);
    }
    open.update(&mut shot.cx, |v, cx| v.set_mode(Mode::Single, cx));
    shot.frames();
    open.update(&mut shot.cx, |v, _| v.key_list = true);
    shot.frames();
    let [keys_light, _] = shot.twins("viewer-keys");
    // the key list is on the viewer's own dark panel (#1c1c1f) in the Light theme too
    // (2x pixels: right of the sidebar, above the first row)
    let p = keys_light.get_pixel(620, 128).0;
    assert!(
        near([p[0], p[1], p[2]], [28, 28, 31], 4),
        "the key list's panel in Light: {p:?}"
    );
    open.update(&mut shot.cx, |v, _| v.key_list = false);
    let chip = |shot: &mut Shot| {
        shot.cx
            .update_window(shot.window, |_, w, cx| w.click("viewer-slideshow", cx))
            .unwrap();
        shot.frames();
    };
    chip(&mut shot);
    shot.twins("viewer-menu");
    chip(&mut shot);
    // Go through one by one (M47 D1): the first picture marked for the Trash and shown again, then the card
    shot.act(|app, cx| app.go(Screen::Gallery("gamma".into()), cx));
    let keys = |shot: &mut Shot, keys: &[&str]| {
        for k in keys {
            shot.cx
                .update_window(shot.window, |_, w, cx| {
                    w.press(k, cx);
                })
                .unwrap();
            shot.frames();
        }
    };
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            w.render_frame(cx);
            assert!(
                mezzotint_app::actions::run("pictures.go_through", w, cx),
                "a pass opens"
            );
        })
        .unwrap();
    shot.frames();
    keys(&mut shot, &["delete", "left"]);
    shot.twins("going-through");
    keys(&mut shot, &["escape"]);
    assert!(
        shot.app.read_with(&shot.cx, |app, cx| app
            .viewer
            .as_ref()
            .is_some_and(|v| v.read(cx).pass_card)),
        "the pass's card is up"
    );
    shot.twins("going-through-card");
    // forgotten, and the viewer again as it was for the cover
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click("pass-forget", cx))
        .unwrap();
    shot.frames();
    // Compare what you picked (M47 C3): three of gamma's pictures, the second taken out
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            w.render_frame(cx);
            assert!(mezzotint_app::actions::run("pictures.select", w, cx), "picking");
        })
        .unwrap();
    shot.frames();
    for at in 0..3usize {
        shot.cx
            .update_window(shot.window, |_, w, cx| w.click(("picture-tile", at), cx))
            .unwrap();
        shot.frames();
    }
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            w.render_frame(cx);
            assert!(mezzotint_app::actions::run("pictures.compare", w, cx), "a survey opens");
        })
        .unwrap();
    let survey = shot
        .app
        .read_with(&shot.cx, |app, _| app.survey.clone())
        .expect("the survey");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while survey.read_with(&shot.cx, |s, _| s.decoded()) < 3 {
        assert!(
            std::time::Instant::now() < deadline,
            "the survey's pictures never decoded"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    keys(&mut shot, &["2"]);
    shot.twins("survey");
    // Done, then out of picking: the viewer opens from a tile again
    keys(&mut shot, &["escape", "escape"]);
    assert!(
        shot.app.read_with(&shot.cx, |app, _| app.survey.is_none()),
        "the survey closed"
    );
    // the plain viewer (M48): a picture opened from the file manager, second of three in a folder outside the library,
    // always dark, so its two shots are alike
    let loose = d.path().join("loose");
    std::fs::create_dir_all(&loose).unwrap();
    for (name, c) in [
        ("dunes.png", [176u8, 74, 52]),
        ("harbour.png", [52, 120, 176]),
        ("meadow.png", [88, 150, 70]),
    ] {
        image::RgbaImage::from_fn(640, 420, |x, y| {
            let shade = u8::try_from((x + y) % 64).unwrap();
            image::Rgba([c[0].saturating_add(shade), c[1], c[2].saturating_sub(shade), 255])
        })
        .save(loose.join(name))
        .unwrap();
    }
    let opened = loose.join("harbour.png");
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            shot.app.update(cx, |app, cx| app.open_loose(opened, w, cx));
        })
        .unwrap();
    let plain = shot
        .app
        .read_with(&shot.cx, |app, _| app.loose.clone())
        .expect("the plain viewer");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while plain.read_with(&shot.cx, |l, _| l.shown().is_none() || !l.listed()) {
        assert!(
            std::time::Instant::now() < deadline,
            "the plain viewer's picture never decoded"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    let [light, dark] = shot.twins("loose-viewer");
    assert!(
        light == dark,
        "the plain viewer is always dark: its two shots are alike"
    );
    keys(&mut shot, &["escape"]);
    assert!(
        shot.app.read_with(&shot.cx, |app, _| app.loose.is_none()),
        "Esc closed the plain viewer"
    );
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click(("picture-tile", 0usize), cx))
        .unwrap();
    shot.frames();
    shot.act(MezzotintApp::toggle_hidden);
    let hidden = shot.twins("hidden");
    // gamma's first picture, in gallery order
    let first = colours[120];
    for viewer in [&viewer, &viewer_dark] {
        let (w, h) = viewer.dimensions();
        let centre = viewer.get_pixel(w / 2, h / 2).0;
        assert!(
            near([centre[0], centre[1], centre[2]], first, 4),
            "viewer centre {centre:?}, picture {first:?}"
        );
    }
    assert!(
        gallery.pixels().any(|p| near([p[0], p[1], p[2]], first, 8)),
        "the gallery shows its pictures"
    );
    // the cover's few distinct colours, each checked against every tile colour, in both themes
    for hidden in &hidden {
        let cover: std::collections::HashSet<_> = hidden.pixels().map(|p| [p[0], p[1], p[2]]).collect();
        let leaked = cover.iter().find(|&&p| colours.iter().any(|&c| near(p, c, 10)));
        assert!(leaked.is_none(), "hidden.png shows a tile colour: {leaked:?}");
    }
    let changed = gallery.pixels().zip(blur.pixels()).filter(|(a, b)| a != b).count();
    assert!(
        changed > gallery.pixels().len() / 50,
        "blur changed only {changed} pixels"
    );
}

/// Picking: the bulk bar over picked galleries, the grid's right-click menu, picked pictures with the toast after a
/// bulk star, and the viewer's dark menu.
#[test]
fn selection_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let pick = |shot: &mut Shot, id: (&'static str, usize)| {
        shot.cx
            .update_window(shot.window, |_, w, cx| {
                let m = gpui_kit::Modifiers::secondary_key(cx);
                w.click_with_modifiers(id, m, cx);
            })
            .unwrap();
        shot.frames();
    };
    let window = |shot: &mut Shot, f: &dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)| {
        shot.cx.update_window(shot.window, |_, w, cx| f(w, cx)).unwrap();
        shot.frames();
    };
    pick(&mut shot, ("gallery-card", 0));
    pick(&mut shot, ("gallery-card", 2));
    shot.twins("galleries-picked");
    window(&mut shot, &|w, cx| w.right_click(("gallery-card", 1usize), cx));
    shot.twins("galleries-menu");
    window(&mut shot, &|w, cx| w.press("escape", cx));
    shot.act(|app, cx| app.go(Screen::Gallery("gamma".into()), cx));
    for i in [1, 2, 3] {
        pick(&mut shot, ("picture-tile", i));
    }
    window(&mut shot, &|w, cx| w.click("bulk-star", cx));
    shot.twins("gallery-picked");
    window(&mut shot, &|w, cx| w.press("escape", cx));
    window(&mut shot, &|w, cx| w.click(("picture-tile", 0usize), cx));
    window(&mut shot, &|w, cx| w.right_click("viewer-stage", cx));
    assert!(
        shot.app
            .read_with(&shot.cx, |app, cx| app.viewer.as_ref().unwrap().read(cx).menu.is_some()),
        "the viewer's menu is open"
    );
    shot.twins("viewer-context-menu");
}

/// The search boxes: a search on Galleries with Show pictures beside it, one that doesn't read (the error line), a
/// gallery's search with Starred only, and every match across the library.
#[test]
fn search_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let galleries = shot.app.read_with(&shot.cx, |app, _| app.galleries.clone()).unwrap();
    let search = |shot: &mut Shot, text: &'static str| {
        let g = galleries.clone();
        shot.cx
            .update_window(shot.window, |_, w, cx| g.update(cx, |g, cx| g.set_search(text, w, cx)))
            .unwrap();
        shot.frames();
    };
    search(&mut shot, "starred -count>100");
    shot.twins("search-galleries");
    search(&mut shot, "starred w>");
    shot.twins("search-error");
    shot.act(|app, cx| app.go(Screen::Gallery("beta".into()), cx));
    let grid = shot.app.read_with(&shot.cx, |app, _| app.pictures.clone()).unwrap();
    grid.update(&mut shot.cx, |g, cx| g.set_starred_only(true, cx));
    shot.frames();
    shot.twins("search-gallery");
    shot.act(|app, cx| app.go(Screen::Search("starred".into()), cx));
    shot.twins("search-library");
}

/// The filter bar over a search on Galleries (`filter.png`), then two saved searches in the sidebar with Save's
/// name field open for a third (`saved.png`).
#[test]
fn filter_and_saved_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let galleries = shot.app.read_with(&shot.cx, |app, _| app.galleries.clone()).unwrap();
    let g = galleries.clone();
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            g.update(cx, |g, cx| g.set_search("w>40 shape:landscape", w, cx));
        })
        .unwrap();
    // the Site chip's list is read off the UI thread
    for _ in 0..50 {
        shot.frames();
        if galleries.read_with(&shot.cx, |g, _| !g.ui.sites.is_empty()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    shot.twins("filter");
    for (name, query, place) in [
        (
            "Wide landscapes",
            "w>40 shape:landscape",
            mezzotint_core::smart::Place::Galleries,
        ),
        (
            "Starred portraits",
            "shape:portrait",
            mezzotint_core::smart::Place::Starred,
        ),
    ] {
        shot.act(|app, cx| {
            app.save_search(
                &mezzotint_app::filter_bar::SaveSearch {
                    name: name.into(),
                    query: query.into(),
                    place,
                },
                cx,
            );
        });
    }
    let g = galleries.clone();
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            g.update(cx, |g, cx| {
                g.set_search("site:example.com", w, cx);
                g.start_save(w, cx);
            });
        })
        .unwrap();
    shot.frames();
    assert_eq!(
        shot.app
            .read_with(&shot.cx, |a, _| a.smart_folders.as_ref().map(Vec::len)),
        Some(2)
    );
    shot.twins("saved");
}

/// Picked galleries, the Trash after setting them aside (two rows ticked too), and the palette finding it.
#[test]
fn trash_and_palette_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let window = |shot: &mut Shot, f: &dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)| {
        shot.cx.update_window(shot.window, |_, w, cx| f(w, cx)).unwrap();
        shot.frames();
    };
    for i in [0usize, 2] {
        window(&mut shot, &|w, cx| {
            let m = gpui_kit::Modifiers::secondary_key(cx);
            w.click_with_modifiers(("gallery-card", i), m, cx);
        });
    }
    shot.twins("selected");
    window(&mut shot, &|w, cx| w.press("delete", cx));
    // and one picture of the gallery left
    let lib = shot.app.read_with(&shot.cx, |a, _| a.library.clone()).unwrap();
    let file = lib.pictures("beta").unwrap()[3].file.clone();
    shot.act(|app, cx| {
        app.apply_edit(mezzotint_core::edits::Edit::SetAside(vec![("beta".into(), file)]), cx);
    });
    shot.act(|app, cx| app.go(Screen::Trash, cx));
    shot.twins("trash");
    // Empty the Trash… asking first (ADR 0029), then cancelled
    window(&mut shot, &|w, cx| w.click("trash-empty", cx));
    shot.twins("delete-now");
    window(&mut shot, &|w, cx| w.click("delete-now-cancel", cx));
    // two rows ticked: the picking bar acts on them
    for i in [0usize, 2] {
        window(&mut shot, &|w, cx| w.click(("trash-tick", i), cx));
    }
    shot.twins("trash-picked");
    shot.act(|app, cx| {
        if let Some(trash) = &app.trash {
            trash.update(cx, mezzotint_app::trash_screen::TrashView::clear_picks);
        }
    });
    window(&mut shot, &|w, cx| {
        w.dispatch_action(Box::new(mezzotint_app::actions::Palette), cx);
    });
    let state = shot
        .app
        .read_with(&shot.cx, |a, _| a.palette.as_ref().map(|p| p.state.clone()))
        .expect("the palette opened");
    window(&mut shot, &|w, cx| {
        state.update(cx, |s, cx| s.set_query("trash", w, cx));
    });
    shot.twins("palette");
}

/// The ☰ menu (Linux; a Mac draws it here too through `QaKnobs::menu_button`) over Galleries, its View submenu open.
#[test]
fn app_menu_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|_, cx| {
        let mut knobs = cx.global::<QaKnobs>().clone();
        knobs.menu_button = Some(true);
        cx.set_global(knobs);
    });
    let window = |shot: &mut Shot, f: &dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)| {
        shot.cx.update_window(shot.window, |_, w, cx| f(w, cx)).unwrap();
        shot.frames();
    };
    window(&mut shot, &|w, cx| {
        w.dispatch_action(Box::new(mezzotint_app::actions::AppMenu), cx);
    });
    assert!(
        shot.app.read_with(&shot.cx, |a, _| a.app_menu.is_some()),
        "the menu opened"
    );
    // down to View, the fourth menu, and into it
    for key in ["down", "down", "down", "down", "right"] {
        window(&mut shot, &|w, cx| w.press(key, cx));
    }
    shot.twins("app-menu");
}

/// A guided tour (M31 T9): the first look's Downloads step, the box ringed under the scrim and the card beside it.
#[test]
fn tour_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            let start = mezzotint_app::actions::StartTour {
                id: "first-look".into(),
            };
            w.dispatch_action(Box::new(start), cx);
        })
        .unwrap();
    shot.frames();
    shot.act(MezzotintApp::tour_next);
    assert!(
        shot.app
            .read_with(&shot.cx, |a, _| a.tour.as_ref().is_some_and(|t| t.at == 1)),
        "the tour's second step"
    );
    shot.twins("tour");
}

/// Search by look: its Settings section while the indexer runs, the look controls beside the Galleries search, and
/// a colour search's results.
#[test]
fn looks_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, colours) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.set_looks(true, cx));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !shot.app.read_with(&shot.cx, |app, _| {
        app.looks
            .as_ref()
            .is_some_and(|h| h.shared.all.load(std::sync::atomic::Ordering::SeqCst) > 0 && h.shared.left() == 0)
    }) {
        assert!(std::time::Instant::now() < deadline, "the indexer never finished");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::Looks, cx));
    shot.twins("looks-settings");
    shot.act(|app, cx| app.go(Screen::Galleries, cx));
    let controls = shot
        .app
        .read_with(&shot.cx, |app, cx| {
            app.galleries.as_ref().unwrap().read(cx).look_controls.clone()
        })
        .unwrap();
    // as a pick in the picker sets it: the swatch shows the colour too
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            controls.update(cx, |c, cx| c.set_colour(colours[0], w, cx));
        })
        .unwrap();
    shot.frames();
    shot.twins("looks-controls");
    shot.cx
        // Find this colour, from Galleries' More menu
        .update_window(shot.window, |_, w, cx| {
            w.dispatch_action(Box::new(mezzotint_app::actions::SimilarColour), cx);
        })
        .unwrap();
    shot.frames();
    assert!(
        shot.app
            .read_with(&shot.cx, |app, _| matches!(app.screen, Screen::Looks(_)))
    );
    shot.twins("looks");
}

/// Blur faces while browsing (ADR 0038), with the stand-in finder (one face in each picture's middle): a gallery
/// blurred, the viewer over its first picture with a hand area added and Remove a blur showing the areas, and
/// Settings' Blur faces section with its style.
#[test]
fn faces_screenshots() {
    use mezzotint_core::looks::faces::{self, FIND_FOR_TESTS, FaceBox};
    #[allow(clippy::cast_precision_loss)]
    fn one_face(img: &image::RgbaImage) -> Vec<FaceBox> {
        let (w, h) = (img.width() as f32, img.height() as f32);
        vec![FaceBox {
            x: w / 4.0,
            y: h / 4.0,
            w: w / 2.0,
            h: h / 2.0,
            score: 0.9,
        }]
    }
    *FIND_FOR_TESTS.write().unwrap() = Some(one_face);
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    // the stand-in never reads them: only their pinned sizes count as downloaded (sparse, so nothing is written)
    let models = data.join("mezzotint").join(faces::DIR);
    std::fs::create_dir_all(&models).unwrap();
    for f in faces::FILES {
        std::fs::File::create(models.join(f.name))
            .unwrap()
            .set_len(f.bytes)
            .unwrap();
    }
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Gallery("gamma".into()), cx));
    shot.act(|app, cx| {
        app.set_face_blur(
            mezzotint_app::faces_view::FaceBlurAsk {
                gallery: "gamma".into(),
                on: true,
            },
            cx,
        );
    });
    let lib = shot.app.read_with(&shot.cx, |app, _| app.library.clone().unwrap());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !lib.face_todo("gamma").is_ok_and(|t| t.is_empty()) {
        assert!(std::time::Instant::now() < deadline, "the pass never finished");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.act(MezzotintApp::faces_changed);
    shot.twins("faces-gallery");
    let file = lib.pictures("gamma").unwrap()[0].file.clone();
    lib.add_face_area("gamma", &file, &faces::oval_mask(0.05, 0.08, 0.2, 0.3))
        .unwrap();
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click(("picture-tile", 0usize), cx))
        .unwrap();
    shot.frames();
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            w.dispatch_action(Box::new(mezzotint_app::actions::RemoveBlur), cx);
        })
        .unwrap();
    shot.frames();
    shot.twins("faces-viewer");
    shot.act(|app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Privacy, cx);
    });
    shot.frames();
    // Blur faces is Privacy's last section: the page scrolled to its end
    let scroll = shot
        .app
        .read_with(&shot.cx, |app, _| app.settings.as_ref().unwrap().scroll.clone());
    scroll.set_offset(gpui_kit::point(gpui_kit::px(0.), -scroll.max_offset().y));
    shot.frames();
    shot.twins("faces-settings");
}

/// The Duplicates screen on the fixture's look-alike pictures: the first pair side by side.
#[test]
fn duplicates_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Duplicates, cx));
    shot.twins("duplicates-empty");
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click("duplicates-find", cx))
        .unwrap();
    let view = shot.app.read_with(&shot.cx, |app, _| app.duplicates.clone()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !view.read_with(&shot.cx, |v, _| {
        matches!(v.finding, mezzotint_app::duplicates_screen::Finding::Done)
    }) {
        assert!(std::time::Instant::now() < deadline, "the finder never finished");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    assert!(view.read_with(&shot.cx, |v, _| v.current().is_some()), "a pair to show");
    // the pair's thumbnails are made off the UI thread
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    // the smaller copy tagged, rated and starred: its side's chips say what it has over the bigger one
    let (_, (g, f)) = view.read_with(&shot.cx, |v, _| {
        let p = v.pair().unwrap();
        (p.a.clone(), p.b.clone())
    });
    shot.act(|app, cx| {
        app.apply_edit(
            mezzotint_core::edits::Edit::Batch(vec![
                mezzotint_core::edits::Edit::PictureTags(vec![(g.clone(), f.clone(), vec!["harbour".into()])]),
                mezzotint_core::edits::Edit::Ratings(vec![(mezzotint_core::labels::Rated::Picture(f.clone()), 4)]),
                mezzotint_core::edits::Edit::Stars(vec![(g.clone(), f.clone(), true)]),
            ]),
            cx,
        );
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while shot.app.read_with(&shot.cx, |app, _| app.undo.busy) || !view.read_with(&shot.cx, |v, _| v.can_decide()) {
        assert!(std::time::Instant::now() < deadline, "the pair was never read again");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    for _ in 0..5 {
        shot.frames();
    }
    // the edit's toast would cover the pair's foot: the shot is of the chips
    shot.act(|app, cx| {
        app.toast = None;
        cx.notify();
    });
    shot.twins("duplicates");
    // Compare: the pair at full size side by side, then one over the other at the split
    view.update(
        &mut shot.cx,
        mezzotint_app::duplicates_screen::DuplicatesView::open_compare,
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while view.read_with(&shot.cx, |v, _| {
        v.compare().map(mezzotint_app::compare_view::Compare::decoded)
    }) != Some(2)
    {
        assert!(std::time::Instant::now() < deadline, "the pair never decoded");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.twins("duplicates-compare");
    view.update(&mut shot.cx, |v, cx| {
        v.with_compare(cx, mezzotint_app::compare::CompareState::toggle_mode);
    });
    shot.frames();
    shot.twins("duplicates-overlay");
}

/// The details panel on a picture that carries camera data and an image generator's prompt (ADR 0024): the
/// histogram and aspect ratio too, the place still behind Show location.
#[test]
fn details_meta_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    common::add_picture(&data, "alpha", include_bytes!("fixtures/details.jpg"), "jpg", (16, 12));
    welcomed(&data, None);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click(("picture-tile", 1usize), cx))
        .unwrap();
    shot.frames();
    let open = shot.app.read_with(&shot.cx, |app, _| app.viewer.clone()).unwrap();
    open.update(&mut shot.cx, |v, cx| v.set_details(true, cx));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !open.read_with(&shot.cx, |v, _| {
        v.facts().is_some_and(|f| f.meta.is_some() && f.bins.is_some())
    }) {
        assert!(std::time::Instant::now() < deadline, "the details never read");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.twins("viewer-details-meta");
}

#[test]
fn locked_and_first_run_screens() {
    let d = tempfile::tempdir().unwrap();
    let data = library(&d.path().join("keyed"), Some(K1), &[("alpha", 2)]);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    assert!(matches!(
        shot.app.read_with(&shot.cx, |app, _| app.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
    shot.twins("key-needed");
    // Lost the key? open (`key-lost.png`), then its Delete this library… dialog (`delete-library.png`)
    shot.act(MezzotintApp::toggle_key_lost);
    shot.twins("key-lost");
    let app = shot.app.clone();
    shot.cx
        .update_window(shot.window, |_, w, cx| app.update(cx, |a, cx| a.open_key_lost(w, cx)))
        .unwrap();
    for _ in 0..100 {
        let read = shot.app.read_with(&shot.cx, |a, cx| {
            a.start_over.as_ref().is_some_and(|(d, _)| d.read(cx).plan.is_some())
        });
        if read {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.frames();
    shot.twins("delete-library");

    // the Locked screen after an auto-lock: opened with the key, then locked
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let mut shot = Shot::start(env(d.path(), &vars)).unwrap();
    assert!(shot.app.read_with(&shot.cx, |app, _| app.library.is_some()));
    shot.cx
        .update_window(shot.window, |_, _, cx| {
            shot.app.update(cx, |app, cx| {
                app.lock(cx);
            });
        })
        .unwrap();
    shot.frames();
    assert!(matches!(
        shot.app.read_with(&shot.cx, |app, _| app.screen.clone()),
        Screen::KeyNeeded { after_lock: true, .. }
    ));
    shot.twins("locked");

    // a library with a passphrase (ADR 0016, amended 2026-12-22): Key needed asks for it, and Use the recovery key
    // switches the same field
    let with_pass = library(&d.path().join("with-pass"), Some(K1), &[("alpha", 2)]);
    let fast = mezzotint_core::passphrase::Params { m_kib: 64, t: 1, p: 1 };
    mezzotint_core::passphrase::set(
        &with_pass,
        &mezzotint_core::key::Key::parse(K1).unwrap(),
        "a passphrase I remember",
        fast,
    )
    .unwrap();
    let mut shot = Shot::start(env(d.path(), &[("DATA_DIR", with_pass.to_str().unwrap())])).unwrap();
    shot.twins("key-needed-passphrase");
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click("key-use-recovery", cx))
        .unwrap();
    shot.frames();
    shot.twins("key-needed-recovery");

    let empty = library(&d.path().join("empty"), None, &[]);
    let mut shot = Shot::start(env(d.path(), &[("DATA_DIR", empty.to_str().unwrap())])).unwrap();
    shot.act(|app, _| app.prefs.welcomed = false);
    shot.twins("welcome");
    shot.act(|app, _| app.prefs.welcomed = true);
    shot.twins("empty-galleries");
    shot.act(|app, cx| app.go(Screen::Starred, cx));
    shot.twins("empty-starred");

    // a gallery with no pictures, a mix of it, and a video on the viewer's dark stage
    let sparse = library(&d.path().join("sparse"), None, &[("alpha", 0), ("beta", 1)]);
    let folder = sparse.join("images/beta");
    mezzotint_core::stored::write_stored(&folder.join("000000000000.webm"), b"not really a video", None).unwrap();
    let mut shot = Shot::start(env(d.path(), &[("DATA_DIR", sparse.to_str().unwrap())])).unwrap();
    shot.act(|app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    shot.twins("empty-gallery");
    let mix = mezzotint_app::pictures::PlaySource::Galleries(vec!["alpha".into()]);
    shot.act(|app, cx| app.go(Screen::Play(mix), cx));
    shot.twins("empty-play");
    shot.act(|app, cx| app.go(Screen::Gallery("beta".into()), cx));
    let grid = shot.app.read_with(&shot.cx, |app, _| app.pictures.clone()).unwrap();
    let at = grid.read_with(&shot.cx, |g, _| {
        g.shown
            .iter()
            .position(|&i| mezzotint_core::gallery::is_video(&g.items[i].1.file))
            .unwrap()
    });
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click(("picture-tile", at), cx))
        .unwrap();
    shot.frames();
    shot.twins("viewer-video");
}

/// Selecting galleries, a playing slideshow and the middle of a fade, drawn by the real renderer.
/// The start screen (M42): a first start, a remembered library that isn't there, and Switch library… with recent
/// libraries (an encrypted one's path hidden). Every path is under one fixed folder, so the pixels hold.
#[test]
fn start_screenshots() {
    let root = std::env::temp_dir().join("mezzotint-smoke-start");
    let _ = std::fs::remove_dir_all(&root);
    let first = root.join("first");
    std::fs::create_dir_all(&first).unwrap();
    let Some(mut shot) = Shot::start(env(&first, &[])) else {
        return;
    };
    assert!(matches!(
        shot.app.read_with(&shot.cx, |app, _| app.screen.clone()),
        Screen::Start(_)
    ));
    shot.twins("start-first");

    // a library remembered and opened, then gone
    let home = root.join("missing");
    let gone = library(&home.join("Pictures/Holiday"), None, &[("alpha", 1)]);
    let e = env(&home, &[]);
    let e = |k: &str| e(k);
    mezzotint_core::paths::remember_data_dir(&e, &gone).unwrap();
    mezzotint_core::recents::note_opened(&e, &gone, false, 1).unwrap();
    std::fs::remove_dir_all(gone.parent().unwrap()).unwrap();
    let mut shot = Shot::start(env(&home, &[])).unwrap();
    shot.twins("start-missing");

    // three libraries opened before, one encrypted; Switch library… from the open one
    let home = root.join("recents");
    // the fixture makes `<dir>/data`: each moved to a name a person would give it
    let named = |dir: &str, name: &str, key: Option<&str>, gallery: &str| {
        let made = library(&home.join(dir), key, &[(gallery, 1)]);
        let to = home.join(name);
        std::fs::rename(&made, &to).unwrap();
        to
    };
    let open = named("a", "Mezzotint", None, "alpha");
    welcomed(&open, None);
    let keyed = named("b", "Private", Some(K1), "beta");
    let old = named("c", "Old drive copy", None, "gamma");
    let e = env(&home, &[("DATA_DIR", open.to_str().unwrap())]);
    {
        let e = |k: &str| e(k);
        mezzotint_core::recents::note_opened(&e, &old, false, 1).unwrap();
        mezzotint_core::recents::note_opened(&e, &keyed, true, 2).unwrap();
    }
    let mut shot = Shot::start(e).unwrap();
    shot.act(MezzotintApp::switch_library);
    shot.twins("start-recents");
}

#[test]
fn slideshow_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, colours) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let [galleries, _] = shot.twins("galleries");
    let click = |shot: &mut Shot, id: gpui_kit::ElementId| {
        shot.cx
            .update_window(shot.window, |_, w, cx| {
                w.render_frame(cx);
                w.click(id, cx);
            })
            .unwrap();
        shot.frames();
    };
    click(&mut shot, "select".into());
    click(&mut shot, ("gallery-card", 0usize).into());
    click(&mut shot, ("gallery-card", 2usize).into());
    let [selection, _] = shot.twins("selection");
    assert!(galleries != selection, "picking galleries changes the grid");

    // gamma, the newest gallery, plays from its first picture: three seconds a picture, fading
    shot.act(|app, cx| app.go(Screen::Gallery("gamma".into()), cx));
    click(&mut shot, "slideshow".into());
    let viewer = shot
        .app
        .read_with(&shot.cx, |app, _| app.viewer.clone())
        .expect("the slideshow opened");
    viewer.update(&mut shot.cx, |v, _| {
        v.prefs.interval = 3000;
        v.prefs.transition = mezzotint_app::slideshow::Transition::Fade;
    });
    // the pointer rests on the picture, off the bars (the click left it where the Slideshow button was)
    shot.cx
        .update_window(shot.window, |_, w, cx| w.hover("viewer-stage", cx))
        .unwrap();
    viewer.update(&mut shot.cx, |v, cx| v.set_playing(true, cx));
    shot.frames();
    // a second in, so the progress hairline is a third of the way across
    let tick = mezzotint_app::viewer::TICK;
    for _ in 0..(1000 / tick.as_millis()) {
        shot.cx.advance_clock(tick);
        shot.frames();
    }
    let [playing, _] = shot.twins("slideshow");
    let centre = |img: &RgbaImage| {
        let (w, h) = img.dimensions();
        let p = img.get_pixel(w / 2, h / 2).0;
        [p[0], p[1], p[2]]
    };
    assert!(
        near(centre(&playing), colours[120], 4),
        "slideshow centre {:?}",
        centre(&playing)
    );

    // on to the second picture, then to the middle of its fade (the pointer has rested: the bars are gone)
    let mut guard = 0;
    while viewer.read_with(&shot.cx, |v, _| v.leaving_alpha().is_none_or(|a| a > 0.55)) {
        shot.cx.advance_clock(tick);
        shot.frames();
        guard += 1;
        assert!(guard < 400, "the show never stepped");
    }
    let [fade, _] = shot.twins("slideshow-fade");
    let (from, to) = (colours[120], colours[121]);
    let mid = centre(&fade);
    for c in 0..3 {
        if from[c] == to[c] {
            assert!(mid[c].abs_diff(from[c]) <= 4, "channel {c} drifted: {mid:?}");
        } else {
            let (lo, hi) = (from[c].min(to[c]), from[c].max(to[c]));
            assert!(
                lo < mid[c] && mid[c] < hi,
                "channel {c} of {mid:?} isn't between {from:?} and {to:?}"
            );
        }
    }

    // paused (still full screen, so the bars wait for the pointer)
    viewer.update(&mut shot.cx, |v, cx| v.set_playing(false, cx));
    shot.cx
        .update_window(shot.window, |_, w, cx| w.hover("viewer-stage", cx))
        .unwrap();
    shot.frames();
    assert!(viewer.read_with(&shot.cx, |v, _| v.bars_shown()));
    shot.twins("slideshow-paused");

    // Ken Burns: a second and a half in, the picture has grown and moved but still fills the stage
    viewer.update(&mut shot.cx, |v, cx| {
        v.prefs.transition = mezzotint_app::slideshow::Transition::KenBurns;
        v.set_playing(true, cx);
    });
    shot.cx
        .update_window(shot.window, |_, w, cx| w.hover("viewer-stage", cx))
        .unwrap();
    for _ in 0..(1500 / tick.as_millis()) {
        shot.cx.advance_clock(tick);
        shot.frames();
    }
    assert!(viewer.read_with(&shot.cx, |v, cx| v.ken_burns(cx).is_some_and(|(z, _)| z > 1.0)));
    shot.twins("slideshow-kenburns");
}

/// The Downloads screen with one done, one stopped and one gone download, from the local fake site.
#[test]
fn downloads_screenshot() {
    use mezzotint_core::download::queue::Action;
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 }"#;
    mezzotint_core::stored::write_stored(&data.join("test-downloads.json"), settings.as_bytes(), None).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start_on("127.0.0.1", 21101));
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let Some(mut shot) = Shot::start(env(d.path(), &vars)) else {
        return;
    };
    let [galleries, _] = shot.twins("galleries");
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    shot.twins("empty-downloads");
    // the first-time hint, its own shot: every other shot has them put away
    shot.act(|app, _| app.prefs.hints_seen.clear());
    shot.twins("hint-downloads");
    shot.act(|app, _| app.prefs.hints_seen = all_hints());
    let dl = shot.app.read_with(&shot.cx, |app, _| app.downloads.clone()).unwrap();
    assert!(dl.add(&[site.url("/g/done-3-800-0")])[0].is_ok());
    assert!(dl.wait_idle(std::time::Duration::from_secs(10)));
    let stopped = dl.add(&[site.url("/g/stop-6-800-500")]).remove(0).unwrap().id;
    assert!(dl.act(&stopped, Action::Stop));
    assert!(dl.add(&[site.url("/no-such-gallery")])[0].is_ok());
    assert!(dl.wait_idle(std::time::Duration::from_secs(10)));
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    let [downloads, _] = shot.twins("downloads");
    let lines: Vec<String> = shot.app.read_with(&shot.cx, |app, cx| {
        let view = app.downloads_view.clone().unwrap();
        view.read(cx)
            .rows
            .iter()
            .map(mezzotint_app::downloads::status_line)
            .collect()
    });
    assert_eq!(lines.len(), 3, "{lines:?}");
    // the address the site doesn't have: gone from it (ADR 0040)
    for want in ["Done", "Stopped", "Gone from the site"] {
        assert!(lines.iter().any(|l| l.starts_with(want)), "{want} in {lines:?}");
    }
    let (w, h) = downloads.dimensions();
    let middle = |img: &RgbaImage| {
        image::imageops::crop_imm(img, w / 4, h / 4, w / 2, h / 2)
            .to_image()
            .into_raw()
    };
    assert_ne!(middle(&downloads), middle(&galleries), "the Downloads screen is drawn");

    // a download with a picture that didn't arrive: the row says why, and its Details lists it
    let broken = dl.add(&[site.url("/g/broken-3-800-0")]).remove(0).unwrap().id;
    assert!(dl.wait_idle(std::time::Duration::from_secs(10)));
    let view = shot
        .app
        .read_with(&shot.cx, |app, _| app.downloads_view.clone())
        .unwrap();
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            view.update(cx, |v, cx| {
                v.refresh(cx);
                let s = v.rows.iter().find(|r| r.id == broken).unwrap().clone();
                let key = mezzotint_app::out_of_sight::job_key(&s.id, &s.title);
                let title = mezzotint_app::downloads::title_shown_as(&s, v.titles.get(&s.id), false);
                v.toggle_details(s.id, title, key, w, cx);
            });
        })
        .unwrap();
    shot.frames();
    shot.twins("downloads-details");
    view.update(&mut shot.cx, mezzotint_app::downloads::DownloadsView::close_details);
    assert!(dl.act(&broken, Action::Remove));
    shot.act(|app, cx| app.go(Screen::Downloads, cx));

    // a page sent two galleries and an organizer: the arrivals panel above the box, nothing requested yet
    let a = mezzotint_app::send::Arrival {
        addresses: vec![
            site.url("/g/sent-2-800-0"),
            site.url("/g/sent2-2-800-0"),
            site.url("/organizer/5/trip"),
        ],
        ignored: 0,
        open: None,
    };
    let app = shot.app.clone();
    shot.cx
        .update_window(shot.window, |_, w, cx| app.update(cx, |app, cx| app.receive(a, w, cx)))
        .unwrap();
    shot.frames();
    shot.twins("arrivals");
}

/// The Downloads screen's Sites section, open: a broken file's banner, the built-in families (one used for a
/// site) and the owner's own file, after a Test of the fake Piwigo album.
#[test]
fn sites_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 }"#;
    mezzotint_core::stored::write_stored(&data.join("test-downloads.json"), settings.as_bytes(), None).unwrap();
    let sites = data.join("mezzotint/sites");
    std::fs::create_dir_all(&sites).unwrap();
    std::fs::write(sites.join("broken.toml"), "format = 1\nid = \"broken\"\nname = \n").unwrap();
    std::fs::write(
        sites.join("museum.toml"),
        "format = 1\nid = \"museum\"\nname = \"Museum open access\"\nkind = \"site\"\nhosts = [\"example.org\"]\n\
         paths = ['^/object/(?<id>\\d+)$']\n\n[list]\nurl = \"{origin}/object/{id}\"\npaging = \"none\"\n\
         css = \"a.full\"\nfull = [\"href\"]\n",
    )
    .unwrap();
    std::fs::write(
        data.join("mezzotint/prefs.json"),
        r#"{"sites":{"example.net":{"definition":"wordpress"}}}"#,
    )
    .unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start_as_on(
        "127.0.0.1",
        21107,
        mezzotint_fake_site::Family::Piwigo,
    ));
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let Some(mut shot) = Shot::start(env(d.path(), &vars)) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Sites, cx));
    let screen = shot
        .app
        .read_with(&shot.cx, |app, _| app.downloads_view.clone())
        .unwrap();
    let section = screen.read_with(&shot.cx, |v, _| v.sites.clone());
    let url = site.url("/index.php?/category/5");
    let window = shot.window;
    shot.cx
        .update_window(window, |_, w, cx| {
            section.update(cx, |s, cx| {
                s.show(cx);
                s.address.update(cx, |a, cx| a.set_value(url, w, cx));
                s.test(cx);
            });
        })
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while section.read_with(&shot.cx, |s, _| s.testing) {
        assert!(std::time::Instant::now() < deadline, "the Test ended");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.frames();
    let [light, _] = shot.twins("downloads-sites");
    let (errors, line) = section.read_with(&shot.cx, |s, _| {
        (
            s.view.as_ref().unwrap().errors.len(),
            s.test_line.clone().unwrap_or_default(),
        )
    });
    assert_eq!(errors, 1);
    assert!(line.starts_with("Piwigo gallery"), "{line}");
    assert!(distinct_colours(&light) > 2);
}

/// Sites you download from, after a good download, one of only small copies and one of a page that isn't there
/// (`site-health.png`), light and dark.
#[test]
fn site_health_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 }"#;
    mezzotint_core::stored::write_stored(&data.join("test-downloads.json"), settings.as_bytes(), None).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start_on("127.0.0.1", 21102));
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let Some(mut shot) = Shot::start(env(d.path(), &vars)) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    let engine = shot.app.read_with(&shot.cx, |app, _| app.downloads.clone()).unwrap();
    for path in ["/w/thumbs", "/nothing-here", "/w/thumbs2", "/g/good-3-800-0"] {
        engine.add(&[site.url(path)]).remove(0).unwrap();
        assert!(engine.wait_idle(std::time::Duration::from_secs(30)));
    }
    let section = shot.app.read_with(&shot.cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).sites.clone()
    });
    shot.act(|app, cx| app.go(Screen::Sites, cx));
    shot.cx
        .update(|cx| section.update(cx, mezzotint_app::sites::SitesSection::show));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while section.read_with(&shot.cx, |s, _| s.health.is_empty()) {
        assert!(std::time::Instant::now() < deadline, "the health rows were read");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.frames();
    shot.twins("site-health");
}

/// Settings › Downloads with a speed limit and office hours that never meet the night window
/// (`settings-downloads.png`, its top, and `settings-downloads-2.png`, scrolled to its end), light and dark.
#[test]
fn settings_downloads_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shot.app.read_with(&shot.cx, |app, _| app.downloads.is_none()) {
        assert!(std::time::Instant::now() < deadline, "the engine started");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.act(|app, cx| {
        app.set_download_prefs(
            mezzotint_app::prefs::DownloadPrefs {
                max_kbps: Some(512),
                hours: Some([9, 17]),
                ..Default::default()
            },
            cx,
        );
        app.open_settings(mezzotint_app::settings::Category::Downloads, cx);
    });
    shot.frames();
    shot.twins("settings-downloads");
    // the page is longer than the window: its end too, scrolled to the bottom
    let scroll = shot
        .app
        .read_with(&shot.cx, |app, _| app.settings.as_ref().unwrap().scroll.clone());
    scroll.set_offset(gpui_kit::point(gpui_kit::px(0.), -scroll.max_offset().y));
    shot.frames();
    shot.twins("settings-downloads-2");
}

/// Settings › Sign-ins: empty, then with two sites imported from a cookies.txt (one expiring in days, one with
/// session cookies only), then with Forget's ask open on a row.
#[test]
fn settings_sign_ins_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shot.app.read_with(&shot.cx, |app, _| app.downloads.is_none()) {
        assert!(std::time::Instant::now() < deadline, "the engine started");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::SignIns, cx));
    shot.twins("sign-ins-empty");

    // half a day past 12 days, so the row reads "expires in 12 days" whenever the shot is drawn
    let soon = mezzotint_app::undo::now_ms() / 1000 + 12 * 86_400 + 43_200;
    let txt = d.path().join("cookies.txt");
    std::fs::write(
        &txt,
        format!(
            ".example.org\tTRUE\t/\tTRUE\t{soon}\tsid\tone\n\
             www.example.org\tFALSE\t/\tFALSE\t{soon}\tcsrf\ttwo\n\
             .example.net\tTRUE\t/\tFALSE\t0\tsession\tthree\n"
        ),
    )
    .unwrap();
    let dl = shot.app.read_with(&shot.cx, |app, _| app.downloads.clone()).unwrap();
    let got = dl.import_cookies(&txt, mezzotint_app::undo::now_ms()).unwrap();
    assert_eq!((got.sites, got.cookies), (2, 3));
    shot.frames();
    shot.twins("sign-ins");

    shot.cx
        .update_window(shot.window, |_, w, cx| w.click("sign-in-forget-example.org", cx))
        .unwrap();
    shot.frames();
    shot.twins("sign-ins-forget");
}

/// The definition editor after a Test of the fake site's album, then Sites with an import's preview.
#[test]
fn site_editor_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 }"#;
    mezzotint_core::stored::write_stored(&data.join("test-downloads.json"), settings.as_bytes(), None).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start_on("127.0.0.1", 21103));
    let text = mezzotint_app::site_editor::TEMPLATE
        .replace("example.org", "127.0.0.1")
        .replace("my-site", "album")
        .replace("My site", "Album pages")
        .replace("css = \"h1\"", "css = \"h1.title\"")
        .replace(
            "full = [\"href\"]",
            "attr = \"href\"\nper_page = 7\n\n[post]\ncss = \"#full\"\nattr = \"src\"",
        );
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let Some(mut shot) = Shot::start(env(d.path(), &vars)) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    shot.act(|app, cx| app.open_site_editor(text, None, cx));
    let editor = shot.app.read_with(&shot.cx, |app, _| app.site_editor.clone()).unwrap();
    let url = site.url("/album/3");
    let window = shot.window;
    shot.cx
        .update_window(window, |_, w, cx| {
            editor.update(cx, |e, cx| {
                e.address.update(cx, |a, cx| a.set_value(url, w, cx));
                e.test(cx);
            });
        })
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while editor.read_with(&shot.cx, |e, _| e.testing) {
        assert!(std::time::Instant::now() < deadline, "the Test ended");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.frames();
    let got = editor
        .read_with(&shot.cx, |e, _| e.checked.clone())
        .unwrap()
        .got
        .unwrap();
    assert_eq!(got.title.as_deref(), Some("Album 3"), "{got:?}");
    shot.twins("site-editor");
    // Sites, an import's preview with a problem
    shot.act(|app, cx| app.go(Screen::Sites, cx));
    let shared = d.path().join("shared.toml");
    std::fs::write(&shared, "format = 1\nid = \"shared\"\nname = \"Shared\"\nkind = \"site\"\nhosts = [\"example.org\"]\n\n[headers]\nreferer = \"x\"\n").unwrap();
    let section = shot.app.read_with(&shot.cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).sites.clone()
    });
    shot.cx.update(|cx| {
        section.update(cx, |s, cx| {
            s.show(cx);
            s.preview(shared, cx);
        });
    });
    shot.frames();
    assert!(section.read_with(&shot.cx, |s, _| s.import.is_some()));
    shot.twins("sites-import");
}

/// The Downloads screen's Watching section: its summary line, a watched gallery checked once, an organizer kept to the
/// night with galleries waiting past one check's 20 (**Fetch the rest**), and a paused gallery.
#[test]
fn watching_screenshot() {
    use mezzotint_core::download::queue::WatchAction;
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 }"#;
    mezzotint_core::stored::write_stored(&data.join("test-downloads.json"), settings.as_bytes(), None).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start_on("127.0.0.1", 21104));
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let Some(mut shot) = Shot::start(env(d.path(), &vars)) else {
        return;
    };
    let dl = shot.app.read_with(&shot.cx, |app, _| app.downloads.clone()).unwrap();
    let gallery = site.url("/g/watched-3-800-0?title=Harbour%20at%20dusk");
    assert!(dl.add(std::slice::from_ref(&gallery))[0].is_ok());
    assert!(dl.wait_idle(std::time::Duration::from_secs(10)));
    let id = dl.watch(&gallery, 24, false).unwrap();
    dl.watch_due(&jiff::ZonedDateTime::now());
    assert!(dl.wait_idle(std::time::Duration::from_secs(10)));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while dl.watches().iter().any(|s| s.id == id && s.last_checked.is_none()) {
        assert!(std::time::Instant::now() < deadline, "the check ended");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let organizer = dl.watch(&site.url("/organizer/5/trip"), 72, true).unwrap();
    assert!(dl.watch_act(&organizer, WatchAction::Every(72)));
    // its last check found more than one check queues: 7 wait (the row's note and Fetch the rest), put back through
    // Remove's Undo path, as the engine has no other way in for a test
    let mut held = dl.watches().into_iter().find(|s| s.id == organizer).unwrap();
    held.held = (0..7).map(|n| site.url(&format!("/gallery/{}", 40 + n))).collect();
    held.last_checked = Some(jiff::Timestamp::now().to_string());
    held.last_new = Some(20);
    assert!(dl.watch_act(&organizer, WatchAction::Remove));
    assert_eq!(dl.watch_restore(held).unwrap(), organizer);
    let paused = dl.watch(&site.url("/g/paused-2-800-0"), 168, false).unwrap();
    assert!(dl.watch_act(&paused, WatchAction::Pause));
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    let [light, _] = shot.twins("downloads-watching");
    let rows = shot.app.read_with(&shot.cx, |app, cx| {
        let view = app.downloads_view.clone().unwrap();
        view.read(cx).watching.read(cx).subs.len()
    });
    assert_eq!(rows, 3);
    assert!(distinct_colours(&light) > 2);
    let drawn = shot
        .cx
        .update_window(shot.window, |_, w, _| {
            w.try_find(("watch-fetch-rest", 1usize)).is_some()
        })
        .unwrap();
    assert!(drawn, "the held row's Fetch the rest");
}

/// The Find screen on two folders: one read to the end with one gallery in the library and the rest ticked, one
/// stopped at the site's check with Carry on (`find-screen`); then an only word typed for this session, the
/// galleries it skips unticked and Save to Settings offered (`find-screen-words`). Then two list pages arrived from outside, the
/// arrivals panel offering to find the galleries of both.
#[test]
fn find_screen_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 }"#;
    mezzotint_core::stored::write_stored(&data.join("test-downloads.json"), settings.as_bytes(), None).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start_on("127.0.0.1", 21108));
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let Some(mut shot) = Shot::start(env(d.path(), &vars)) else {
        return;
    };
    let dl = shot.app.read_with(&shot.cx, |app, _| app.downloads.clone()).unwrap();
    assert!(dl.add(&[site.url("/gallery/5")])[0].is_ok());
    assert!(dl.wait_idle(std::time::Duration::from_secs(10)));
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    let screen = shot
        .app
        .read_with(&shot.cx, |app, _| app.downloads_view.clone())
        .unwrap();
    let urls = vec![
        site.url("/showfavorites.php?userid=5&folderid=1"),
        site.url("/showfavorites.php?userid=7&folderid=captcha"),
    ];
    screen.update(&mut shot.cx, |v, cx| v.open_finds(urls.clone(), cx));
    let find = screen.read_with(&shot.cx, |v, _| v.find_screen.clone());
    let ended = |shot: &Shot| {
        find.read_with(&shot.cx, |f, _| {
            urls.iter().all(|u| f.session.read(u).is_some_and(|r| r.finished))
        })
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ended(&shot) {
        assert!(std::time::Instant::now() < deadline, "both reads ended");
        std::thread::sleep(std::time::Duration::from_millis(20));
        // the headless executor's clock moves only when told: the reads' 500 ms poll
        shot.cx.advance_clock(mezzotint_app::find::POLL);
        shot.frames();
    }
    // the Downloads screen's look at the library, so the gallery downloaded reads as had
    shot.cx.advance_clock(mezzotint_app::downloads::POLL);
    shot.frames();
    assert_eq!(shot.app.read_with(&shot.cx, |app, _| app.screen.clone()), Screen::Find);
    find.update(&mut shot.cx, |f, cx| {
        f.set_show(mezzotint_app::find_session::Show::All, cx);
    });
    shot.frames();
    shot.twins("find-screen");
    let (checked, ticked) = find.read_with(&shot.cx, |f, _| {
        (
            f.session.read(&urls[1]).unwrap().check.is_some(),
            f.session.ticked().len(),
        )
    });
    assert!(checked, "the second folder stopped at the check");
    assert!(ticked > 0, "the first folder's galleries are ticked");

    // only titles with "First": the untitled galleries are skipped and unticked
    let only = find.read_with(&shot.cx, |f, _| f.only.clone());
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            only.update(cx, |i, cx| i.set_value("First", w, cx));
        })
        .unwrap();
    find.update(&mut shot.cx, mezzotint_app::find_screen::FindScreen::words_changed);
    shot.frames();
    assert!(find.read_with(&shot.cx, |f, _| f.words_differ()));
    assert_eq!(
        find.read_with(&shot.cx, |f, _| f.session.ticked().len()),
        0,
        "nothing new is left"
    );
    shot.twins("find-screen-words");

    // two list pages and a gallery arrived: nothing is read until a press
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    let a = mezzotint_app::send::Arrival {
        addresses: vec![
            site.url("/showfavorites.php?userid=6&folderid=1"),
            site.url("/g/sent-2-800-0"),
            site.url("/organizer/5/trip"),
        ],
        ignored: 0,
        open: None,
    };
    let app = shot.app.clone();
    shot.cx
        .update_window(shot.window, |_, w, cx| app.update(cx, |app, cx| app.receive(a, w, cx)))
        .unwrap();
    shot.frames();
    shot.twins("arrivals-find-many");
}

/// The quick-hide cover paints only the theme's background and its muted text (and the blends between them where
/// the clock's edges are smoothed), in light and dark, even with a loud accent chosen: no accent, no tile colour.
#[test]
fn cover_is_neutral_in_both_themes() {
    use gpui_kit::component::ActiveTheme as _;
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| {
        let look = look::Look {
            accent: look::Accent::Red,
            ..app.prefs.appearance.clone()
        };
        app.set_look(look, cx);
    });
    shot.act(MezzotintApp::toggle_hidden);
    for theme in [ThemePref::Light, ThemePref::Dark] {
        shot.theme(theme);
        let (bg, fg) = shot.cx.update(|cx| {
            let t = cx.theme();
            let rgb = |c: gpui_kit::Hsla| {
                let c = c.to_rgb();
                [c.r * 255., c.g * 255., c.b * 255.]
            };
            (rgb(t.background), rgb(t.muted_foreground))
        });
        let img = shot.cx.capture_screenshot(shot.window).unwrap();
        let painted: std::collections::HashSet<[u8; 3]> = img.pixels().map(|p| [p[0], p[1], p[2]]).collect();
        let span: [f32; 3] = std::array::from_fn(|i| fg[i] - bg[i]);
        let length = span.iter().map(|s| s * s).sum::<f32>();
        for p in &painted {
            let off: [f32; 3] = std::array::from_fn(|i| f32::from(p[i]) - bg[i]);
            let t = (off.iter().zip(span).map(|(o, s)| o * s).sum::<f32>() / length).clamp(0., 1.);
            let worst = (0..3).map(|i| (off[i] - t * span[i]).abs()).fold(0., f32::max);
            assert!(worst <= 6., "{theme:?}: {p:?} is neither background nor muted text");
        }
        assert!(painted.len() > 2, "{theme:?}: the clock is drawn");
    }
}

/// Settings › Security's Encrypt dialog, and the Converting screen asking for the key and stopped mid-run.
#[test]
fn converting_screenshots() {
    use mezzotint_core::convert::{self, Kind, Progress};
    use mezzotint_core::key::Key;
    let d = tempfile::tempdir().unwrap();
    let data = library(&d.path().join("plain"), None, &[("alpha", 2), ("beta", 2)]);
    welcomed(&data, None);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::Security, cx));
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click("convert-encrypt", cx))
        .unwrap();
    shot.frames();
    // the dialog shows a fresh random key: a fixed one draws the same pixels on every run
    let dialog = shot
        .cx
        .update(|cx| cx.global::<mezzotint_app::converting::LastDialog>().0.upgrade())
        .unwrap();
    dialog.update(&mut shot.cx, |d, cx| {
        d.show_key_for_test(K1);
        cx.notify();
    });
    shot.frames();
    shot.twins("settings-encrypt");
    // its second step: the recovery key, with Copy, Skip and I saved it
    dialog.update(&mut shot.cx, |d, cx| {
        d.recovery_step_for_test();
        cx.notify();
    });
    shot.frames();
    shot.twins("settings-encrypt-recovery");

    // each its own half-converted library: a window still up holds its library's lock
    let half = |name: &str| {
        let data = library(&d.path().join(name), None, &[("alpha", 2), ("beta", 2)]);
        welcomed(&data, None);
        let new = Key::parse(K1).unwrap();
        convert::begin(&data, &|_| None, Kind::Encrypt, None, &new).unwrap();
        let p = Progress::default();
        p.stop_at.store(6, std::sync::atomic::Ordering::SeqCst);
        convert::resume(&data, &|_| None, None, &new, &p).unwrap();
        data
    };
    let data = half("asks");
    let mut shot = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])).unwrap();
    assert_eq!(
        shot.app.read_with(&shot.cx, |app, _| app.screen.clone()),
        Screen::Converting
    );
    shot.twins("converting-key");
    mezzotint_app::converting::STOP_AT.store(5, std::sync::atomic::Ordering::SeqCst);
    let data = half("stopped");
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_NEXT_KEY", K1)];
    let mut shot = Shot::start(env(d.path(), &vars)).unwrap();
    shot.twins("converting");
}

/// Settings › Security of a keyed library with a passphrase: passphrase first (Change passphrase…), and Show the
/// recovery key… beside Rotate the key… on the Recovery key row.
#[test]
fn security_passphrase_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let data = library(&d.path().join("lib"), Some(K1), &[("alpha", 2)]);
    welcomed(&data, Some(K1));
    let fast = mezzotint_core::passphrase::Params { m_kib: 64, t: 1, p: 1 };
    mezzotint_core::passphrase::set(
        &data,
        &mezzotint_core::key::Key::parse(K1).unwrap(),
        "a passphrase I remember",
        fast,
    )
    .unwrap();
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let Some(mut shot) = Shot::start(env(d.path(), &vars)) else {
        return;
    };
    shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::Security, cx));
    shot.frames();
    shot.twins("security-passphrase");
}

/// Galleries of a keyed library encrypted before M46 (no `security.recoveryCheck`): the recovery key check's banner;
/// then its dialog after a right try (M46 decision 9).
#[test]
fn recovery_check_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let data = library(&d.path().join("lib"), Some(K1), &[("alpha", 2), ("beta", 2)]);
    welcomed(&data, Some(K1));
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let Some(mut shot) = Shot::start(env(d.path(), &vars)) else {
        return;
    };
    shot.twins("recovery-banner");
    let window = shot.window;
    shot.cx
        .update_window(window, |_, w, cx| w.click("recovery-banner-try", cx))
        .unwrap();
    shot.frames();
    let dialog = shot
        .app
        .read_with(&shot.cx, |app, _| app.recovery.as_ref().unwrap().0.clone());
    shot.cx
        .update_window(window, |_, w, cx| {
            dialog.update(cx, |d, cx| {
                d.field.update(cx, |i, cx| i.set_value(K1.to_string(), w, cx));
            });
        })
        .unwrap();
    shot.frames();
    shot.cx
        .update_window(window, |_, w, cx| w.click("recovery-try-go", cx))
        .unwrap();
    shot.frames();
    shot.twins("recovery-check");
}

/// Settings › Security of a keyed library with a damaged picture listed by Verify; Settings › Backup after a backup
/// with a backup's galleries listed for Restore; the Import screen with a folder's galleries.
#[test]
fn security_backup_import_screenshots() {
    use mezzotint_app::backup_settings::PICK_FOLDER;
    let d = tempfile::tempdir().unwrap();
    let data = library(&d.path().join("lib"), Some(K1), &[("alpha", 2), ("beta", 2)]);
    welcomed(&data, Some(K1));
    // the backup folder's path is drawn on Settings › Backup: a fixed one draws the same pixels on every run (only
    // this test uses it)
    let dest = std::env::temp_dir().join("mezzotint-smoke-backup-drive");
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir(&dest).unwrap();
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let Some(mut shot) = Shot::start(env(d.path(), &vars)) else {
        return;
    };
    // a picture whose bytes no longer open
    let g = std::fs::read_dir(data.join("images"))
        .unwrap()
        .flatten()
        .find(|e| e.file_type().unwrap().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .unwrap()
        .path();
    let pic = std::fs::read_dir(&g)
        .unwrap()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().ends_with(".png"))
        .unwrap()
        .path();
    std::fs::write(&pic, b"damaged").unwrap();
    shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::Security, cx));
    let click = |shot: &mut Shot, id: &'static str| {
        shot.cx.update_window(shot.window, |_, w, cx| w.click(id, cx)).unwrap();
        shot.frames();
    };
    click(&mut shot, "verify-run");
    shot.twins("security");

    shot.act(|app, cx| app.set_settings_category(mezzotint_app::settings::Category::Backup, cx));
    *PICK_FOLDER.lock().unwrap() = Some(dest.clone());
    click(&mut shot, "backup-choose");
    click(&mut shot, "backup-run");
    click(&mut shot, "backup-restore");
    *PICK_FOLDER.lock().unwrap() = None;
    shot.twins("backup");

    let src = d.path().join("Trip");
    std::fs::create_dir_all(src.join("Day one")).unwrap();
    for (i, f) in ["a.png", "b.png", "Day one/c.png"].iter().enumerate() {
        let mut out = std::io::Cursor::new(Vec::new());
        paint([40 * u8::try_from(i).unwrap(), 120, 200])
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(src.join(f), out.into_inner()).unwrap();
    }
    shot.act(|app, cx| app.go(Screen::Import, cx));
    let view = shot
        .app
        .read_with(&shot.cx, |a, _| a.import.clone())
        .expect("the Import screen");
    view.update(&mut shot.cx, |v, cx| v.plan(src.clone(), cx));
    shot.frames();
    shot.twins("import");

    // an Eagle library planned (M48): what comes along, the switch, and Move off with its reason
    let eagle = common::ways_in::eagle_library(d.path());
    view.update(&mut shot.cx, |v, cx| v.plan(eagle.clone(), cx));
    shot.frames();
    shot.twins("import-eagle");
}

/// Tags, a note and the tag editor (milestone 15): `tags.png` (a gallery's header) and `tags-*.png`, light and dark.
/// A gallery holding a JPEG XL picture beside a PNG: its thumbnail is made like any other's (ADR 0024).
#[test]
fn jxl_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let jxl = include_bytes!("../../mezzotint-core/tests/fixtures/pictures/small.jxl");
    common::add_picture(&data, "alpha", jxl, "jxl", (16, 12));
    welcomed(&data, None);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    // the thumbnails are made off the UI thread
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.twins("gallery-jxl");
}

/// The words tower's stand-in for the suggestions shot: "red" and "warm" point where the fixture's reddish pictures
/// do, every other word elsewhere.
struct FakeWords;

impl mezzotint_core::looks::suggest::EmbedText for FakeWords {
    fn embed_text(&self, text: &str) -> Result<[f32; 512], mezzotint_core::looks::LooksError> {
        let mut v = [0f32; 512];
        match text.trim_start_matches("a photo of ") {
            "red" | "warm" | "red car" => v[0] = 1.,
            other => v[100 + other.len() % 300] = 1.,
        }
        Ok(v)
    }
}

/// The tag editor over one picture with Search by look on: its Suggested row (stand-in towers, so the shot needs no
/// model).
#[test]
fn suggest_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    let file = lib.pictures("gamma").unwrap()[0].file.clone();
    lib.apply(
        &mezzotint_core::edits::Edit::PictureTags(vec![("gamma".into(), file.clone(), vec!["city".into()])]),
        0,
    )
    .unwrap();
    drop(lib);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| {
        // every picture points the same way, the way "red" does
        app.looks_embed = Some(Arc::new(|_| {
            let mut v = [0f32; 512];
            v[0] = 1.;
            Some(v)
        }));
        app.looks_words = Some(Arc::new(FakeWords));
        app.set_looks(true, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !shot.app.read_with(&shot.cx, |app, _| {
        app.looks.as_ref().is_some_and(|h| {
            h.shared.vectors().is_some_and(|v| !v.0.is_empty())
                && h.shared.left() == 0
                && !h.shared.progress.busy.load(std::sync::atomic::Ordering::SeqCst)
        })
    }) {
        assert!(std::time::Instant::now() < deadline, "the indexer never finished");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.act(|app, cx| app.go(Screen::Gallery("gamma".into()), cx));
    let target = mezzotint_app::tag_editor::TagTarget::Pictures(vec![("gamma".into(), file)]);
    let app = shot.app.clone();
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            app.update(cx, |a, cx| a.open_tags(target, w, cx));
        })
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !shot.app.read_with(&shot.cx, |app, cx| {
        app.tag_editor
            .as_ref()
            .is_some_and(|e| matches!(e.read(cx).offer, Some(mezzotint_app::suggest_view::Offer::Ready(_))))
    }) {
        assert!(std::time::Instant::now() < deadline, "the suggestions never came");
        std::thread::sleep(std::time::Duration::from_millis(20));
        // `offer` waits for the word pass on the executor's timer, which only moves when the test moves the clock
        shot.cx.advance_clock(std::time::Duration::from_millis(100));
        shot.frames();
    }
    shot.twins("tags-suggest");
}

#[test]
fn tag_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    let files: Vec<String> = lib.pictures("gamma").unwrap().into_iter().map(|p| p.file).collect();
    let tags = |v: &[&str]| v.iter().map(ToString::to_string).collect::<Vec<_>>();
    let edits = [
        mezzotint_core::edits::Edit::Tags(vec![
            ("beta".into(), tags(&["beach", "summer"])),
            ("gamma".into(), tags(&["red car", "city", "night", "rain"])),
        ]),
        mezzotint_core::edits::Edit::PictureTags(vec![
            ("gamma".into(), files[0].clone(), tags(&["red car"])),
            ("gamma".into(), files[2].clone(), tags(&["city", "night"])),
        ]),
        mezzotint_core::edits::Edit::Note(
            "gamma".into(),
            "A drive through the city at night.\nRain all evening.".into(),
        ),
    ];
    for e in &edits {
        lib.apply(e, 0).unwrap();
    }
    drop(lib);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.twins("tags-galleries");
    shot.act(|app, cx| app.go(Screen::Gallery("gamma".into()), cx));
    shot.twins("tags");
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click("gallery-edit-tags", cx))
        .unwrap();
    shot.frames();
    assert!(
        shot.app.read_with(&shot.cx, |app, _| app.tag_editor.is_some()),
        "the editor opened"
    );
    shot.twins("tags-editor");
}

/// Make collages' dialog over a gallery, its preview drawn (`collage-dialog.png`), then a collage gallery with its
/// banner (`collage-gallery.png`), light and dark.
#[test]
fn collage_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    let app = shot.app.clone();
    shot.cx
        .update_window(shot.window, |_, window, cx| {
            app.update(cx, |app, cx| {
                let ask = mezzotint_app::collage_view::CollageAsk::new("alpha".into(), "alpha".into());
                app.ask_collage(ask, window, cx);
            });
        })
        .unwrap();
    shot.cx.advance_clock(mezzotint_app::collage_view::PREVIEW_PAUSE);
    shot.frames();
    assert!(
        shot.app.read_with(&shot.cx, |app, _| app
            .collage
            .asked
            .as_ref()
            .is_some_and(|a| a.preview.is_some())),
        "the preview landed"
    );
    shot.twins("collage-dialog");
    shot.act(|app, _| app.collage.drop_work());
    // a collage gallery, its banner over the pictures (`collage-gallery.png`)
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    let recipe = mezzotint_core::collage::Recipe {
        count: 4,
        canvas: mezzotint_core::collage::Canvas::Custom { w: 1200, h: 800 },
        ..Default::default()
    };
    let pictures = mezzotint_core::collage::make(&lib, "alpha", &recipe, &|_, _, _| true, &|_| {}, &|| false).unwrap();
    let edit = mezzotint_core::edits::Edit::Collage {
        source: "alpha".into(),
        title: "alpha collages".into(),
        recipe: Box::new(recipe),
        pictures,
        into: None,
    };
    drop(lib);
    let images = data.join("images");
    let before: Vec<_> = std::fs::read_dir(&images)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    // through the window's own edit, so its lists hear of the gallery as after a Make
    shot.act(|app, cx| app.apply_edit(edit, cx));
    let name = std::fs::read_dir(&images)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .find(|n| !before.contains(n))
        .unwrap()
        .into_string()
        .unwrap();
    shot.act(|app, cx| app.go(Screen::Gallery(name), cx));
    assert!(
        shot.app.read_with(&shot.cx, |app, cx| app
            .pictures
            .as_ref()
            .is_some_and(|p| p.read(cx).collage.is_some())),
        "the banner's recipe was read"
    );
    shot.twins("collage-gallery");
}

/// Collections in the sidebar with one open (`collections.png`), then Merge into…'s dialog over Galleries
/// (`merge.png`), light and dark.
#[test]
fn collections_screenshots() {
    use mezzotint_core::collections::Collection;
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    let list = vec![
        Collection {
            id: "trips000".into(),
            name: "Trips".into(),
            galleries: vec!["beta".into(), "gamma".into()],
        },
        Collection {
            id: "walks000".into(),
            name: "Walks by the sea".into(),
            galleries: vec!["alpha".into()],
        },
    ];
    lib.apply(&mezzotint_core::edits::Edit::Collections(list), 0).unwrap();
    drop(lib);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Collection("trips000".into()), cx));
    let shown = shot
        .app
        .read_with(&shot.cx, |app, cx| app.galleries.as_ref().unwrap().read(cx).shown.len());
    assert_eq!(shown, 2, "the collection's two galleries");
    shot.twins("collections");
    shot.act(|app, cx| app.go(Screen::Galleries, cx));
    let app = shot.app.clone();
    shot.cx
        .update_window(shot.window, |_, window, cx| {
            app.update(cx, |app, cx| {
                let from = vec!["alpha".to_string()];
                app.open_regroup(mezzotint_app::regroup_dialogs::Regroup::Merge { from }, window, cx);
            });
        })
        .unwrap();
    shot.frames();
    assert!(
        shot.app.read_with(&shot.cx, |app, _| app.regroup.is_some()),
        "the dialog opened"
    );
    shot.twins("merge");
}

/// Ratings and colour labels: labelled cards, the colour picker, rated pictures, the viewer's stars and the confirm
/// before clearing what was seen.
#[test]
fn labels_screenshots() {
    use mezzotint_core::edits::Edit;
    use mezzotint_core::labels::{Colour, Rated};
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    let files: Vec<String> = lib.pictures("gamma").unwrap().iter().map(|p| p.file.clone()).collect();
    let mut ratings = vec![(Rated::Gallery("alpha".into()), 4), (Rated::Gallery("gamma".into()), 2)];
    ratings.extend(
        files
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, f)| (Rated::Picture(f.clone()), 5 - u8::try_from(i % 5).unwrap())),
    );
    lib.apply(&Edit::Ratings(ratings), 0).unwrap();
    let labels = vec![("alpha".into(), Some(Colour::Red)), ("beta".into(), Some(Colour::Blue))];
    lib.apply(&Edit::ColourLabels(labels), 0).unwrap();
    drop(lib);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.twins("labels");
    shot.act(|app, cx| {
        let grid = app.galleries.clone().unwrap();
        let names = vec!["alpha".to_string()];
        grid.update(cx, |_, cx| {
            let ask = mezzotint_app::galleries::ColourAsk(names);
            cx.emit(ask);
        });
    });
    shot.twins("colour-picker");
    shot.act(|app, _| app.colour_picker = None);
    shot.act(|app, cx| app.go(Screen::Gallery("gamma".into()), cx));
    shot.twins("labels-gallery");
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click(("picture-tile", 0usize), cx))
        .unwrap();
    shot.frames();
    let open = shot.app.read_with(&shot.cx, |app, _| app.viewer.clone()).unwrap();
    open.update(&mut shot.cx, |v, _| v.details = true);
    shot.frames();
    shot.twins("viewer-rating");
    shot.act(|app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Privacy, cx);
        app.clear_seen_ask = true;
    });
    shot.twins("clear-seen");
}

/// Tag groups and smart folders: a smart folder's screen with its sidebar row and coloured chips, the rule dialog,
/// Settings' Tag groups, and a tagged, rated picture tile (the tag line stops before the stars).
#[test]
fn smart_screenshots() {
    use mezzotint_core::edits::Edit;
    use mezzotint_core::labels::{Colour, Rated, TagGroup};
    use mezzotint_core::smart::{Match, SmartFolder};
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    let file = lib.pictures("gamma").unwrap()[0].file.clone();
    let tags = |v: &[&str]| v.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    lib.apply(
        &Edit::Tags(vec![
            ("alpha".into(), tags(&["sunset", "monet", "coast"])),
            ("gamma".into(), tags(&["portrait"])),
        ]),
        0,
    )
    .unwrap();
    lib.apply(
        &Edit::PictureTags(vec![(
            "gamma".into(),
            file.clone(),
            tags(&["a rather long tag", "another long tag", "and one more"]),
        )]),
        0,
    )
    .unwrap();
    lib.apply(
        &Edit::Ratings(vec![(Rated::Gallery("alpha".into()), 5), (Rated::Picture(file), 4)]),
        0,
    )
    .unwrap();
    lib.apply(&Edit::ColourLabels(vec![("gamma".into(), Some(Colour::Red))]), 0)
        .unwrap();
    let group = |id: &str, name: &str, colour, t: &[&str]| TagGroup {
        id: id.into(),
        name: name.into(),
        colour,
        tags: tags(t),
    };
    lib.apply(
        &Edit::TagGroups(vec![
            group("aaaaaaaa", "Artist", Colour::Blue, &["monet"]),
            group("bbbbbbbb", "Mood", Colour::Orange, &["sunset", "portrait"]),
        ]),
        0,
    )
    .unwrap();
    let folder = SmartFolder {
        id: "cccccccc".into(),
        name: "Best or red".into(),
        matches: Match::Any,
        query: "rating>=4 label:red".into(),
        place: mezzotint_core::smart::Place::Galleries,
    };
    lib.apply(&Edit::SmartFolders(vec![folder]), 0).unwrap();
    drop(lib);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::SmartFolder("cccccccc".into()), cx));
    shot.twins("smart");
    shot.cx
        .update_window(shot.window, |_, w, cx| {
            w.dispatch_action(
                Box::new(mezzotint_app::actions::EditSmartFolder { id: "cccccccc".into() }),
                cx,
            );
        })
        .unwrap();
    shot.frames();
    shot.twins("smart-dialog");
    shot.act(|app, _| app.smart_dialog = None);
    shot.act(|app, cx| app.go(Screen::Gallery("gamma".into()), cx));
    shot.twins("tile-tags-stars");
    shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::Browsing, cx));
    shot.twins("tag-groups");
}

/// Library overview on the fixture, with a rating so its numbers aren't all one kind: `overview.png`, light and dark.
#[test]
fn overview_screenshots() {
    use mezzotint_core::edits::Edit;
    use mezzotint_core::labels::Rated;
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    let file = lib.pictures("gamma").unwrap()[0].file.clone();
    lib.apply(&Edit::Ratings(vec![(Rated::Picture(file), 4)]), 0).unwrap();
    drop(lib);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Overview, cx));
    let read = shot
        .app
        .read_with(&shot.cx, |app, cx| app.stats.as_ref().unwrap().read(cx).stats.clone());
    let s = read.unwrap().unwrap();
    assert!(s.galleries > 0 && s.rated == 1, "{s:?}");
    shot.twins("overview");
}

/// Home (M46) on the fixture: gamma left at a place (Continue), beta starred, alpha looked at (Recently added), the
/// rest new: `home.png`, light and dark.
#[test]
fn home_screenshots() {
    use mezzotint_core::edits::Edit;
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    let file = lib.pictures("gamma").unwrap()[0].file.clone();
    lib.apply(&Edit::GalleryStars(vec![("beta".into(), true)]), 0).unwrap();
    let seen = mezzotint_core::seen::SeenWriter::default();
    seen.gallery("alpha");
    seen.flush(&lib).unwrap();
    drop(lib);
    std::fs::write(
        data.join("mezzotint/places.json"),
        serde_json::json!({"galleries": {"gamma": {"file": file, "mode": "single"}}}).to_string(),
    )
    .unwrap();
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Home, cx));
    let kinds = shot.app.read_with(&shot.cx, |app, cx| {
        app.home
            .as_ref()
            .unwrap()
            .read(cx)
            .shelves
            .iter()
            .map(|s| s.kind)
            .collect::<Vec<_>>()
    });
    assert_eq!(kinds.len(), 4, "every shelf: {kinds:?}");
    shot.twins("home");
}

/// New pictures (M47 D2) on the fixture, every picture new: `new-pictures.png`, then **Mark all as seen**'s empty
/// screen, `empty-new-pictures.png`, light and dark.
#[test]
fn new_pictures_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::NewPictures, cx));
    let (count, listed) = shot.app.read_with(&shot.cx, |app, cx| {
        (
            app.new_pictures_count(cx),
            app.pictures.as_ref().map(|p| p.read(cx).items.len()),
        )
    });
    assert!(
        count.is_some_and(|n| n > 0) && count == listed,
        "{count:?} new, {listed:?} listed"
    );
    shot.twins("new-pictures");
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click("new-mark-seen", cx))
        .unwrap();
    shot.frames();
    // its toast is said in words; the screen is what the shot is for
    shot.act(|app, _| app.toast = None);
    assert_eq!(shot.app.read_with(&shot.cx, MezzotintApp::new_pictures_count), Some(0));
    shot.twins("empty-new-pictures");
}

/// The History screen (ADR 0035) with an address of each kind and outcome, alpha's hidden: `history.png`, light and
/// dark. Fixed hosts and a fixed past time, so the pixels hold (the fake site's port changes per run).
#[test]
fn history_screenshots() {
    use mezzotint_core::download::history::{History, Kind, Outcome};
    use mezzotint_core::edits::Edit;
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    // 2026-03-04 14:00 UTC, a minute apart
    let at = |n: u64| 1_772_632_800_000 + n * 60_000;
    let rows: [(Kind, &str, Option<&str>, Outcome); 7] = [
        (
            Kind::Gallery,
            "https://photos.example.org/g/alpha",
            Some("alpha"),
            Outcome::Downloaded { pictures: 60 },
        ),
        (
            Kind::Gallery,
            "https://photos.example.org/g/beta",
            Some("beta"),
            Outcome::Downloaded { pictures: 60 },
        ),
        (
            Kind::Favourites,
            "https://photos.example.org/favourites?folder=2",
            None,
            Outcome::Found { galleries: 12 },
        ),
        (
            Kind::Organizer,
            "https://photos.example.org/organizer/4",
            None,
            Outcome::Found { galleries: 3 },
        ),
        (
            Kind::Gallery,
            "https://museum.example.net/collection/1885",
            None,
            Outcome::Failed {
                why: "The site answered 404 Not found".into(),
            },
        ),
        (
            Kind::List,
            "https://museum.example.net/search?q=etching",
            None,
            Outcome::Stopped,
        ),
        (
            Kind::Subscription,
            "https://photos.example.org/g/gamma",
            Some("gamma"),
            Outcome::Watching,
        ),
    ];
    let mut h = History::default();
    for (n, (kind, url, gallery, outcome)) in (0u64..).zip(rows) {
        h.record(kind, url, gallery, outcome, at(n));
    }
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    h.save(&lib).unwrap();
    lib.apply(&Edit::Hide(vec![("alpha".into(), true)]), 0).unwrap();
    drop(lib);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::History, cx));
    shot.frames();
    shot.twins("history");
}

/// The History screen with nothing in it yet: `history-empty.png`, light and dark.
#[test]
fn history_empty_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::History, cx));
    shot.frames();
    shot.twins("history-empty");
}

/// The Log on one download's steps (a job row's Show log), a step of each kind: `log.png`, light and dark. Its job
/// file is written before the library opens, with fixed hosts and a fixed past time, so the pixels hold.
#[test]
fn log_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    // 2026-03-04 14:00 UTC, a second apart
    let at = |n: u64| 1_772_632_800_000 + n * 1000;
    let page = "https://photos.example.org/g/beta";
    let pic = |n: u32| format!("https://cdn.example.org/beta/{n}.jpg");
    let steps = serde_json::json!([
        { "s": "began", "url": page },
        { "s": "asked", "url": page, "picture": false, "status": 200, "waitedMs": 0 },
        { "s": "asked", "url": pic(1), "picture": true, "status": 200, "waitedMs": 2100 },
        { "s": "received", "url": pic(1), "bytes": 1_843_200, "limitedMs": 0 },
        { "s": "asked", "url": pic(2), "picture": true, "status": 429, "waitedMs": 1900 },
        { "s": "slowed-down", "url": pic(2), "status": 429, "waitMs": 30_000 },
        { "s": "redirected", "url": pic(2), "to": "https://media.example.net/b/2.jpg" },
        { "s": "asked", "url": "https://media.example.net/b/2.jpg", "picture": true, "status": 200, "waitedMs": 0 },
        { "s": "too-small", "url": "https://media.example.net/b/2.jpg", "width": 320, "height": 240 },
        { "s": "in-archive", "url": pic(3) },
        { "s": "in-library", "url": pic(4) },
        { "s": "held", "why": "hours", "ms": 120_000 },
        { "s": "failed", "url": pic(5), "why": "The site answered 404 Not found", "again": false },
        { "s": "ended", "why": null },
    ]);
    let log: Vec<serde_json::Value> = (0u64..)
        .zip(steps.as_array().unwrap())
        .map(|(n, step)| serde_json::json!({ "at": at(n), "step": step }))
        .collect();
    let job = serde_json::json!({
        "id": "0a1b2c3d4e5f", "url": page, "selector": "#gallery", "slideshowSelector": "#slideshow",
        "name": "beta", "status": "done", "error": null, "stated": 3, "items": [], "createdAt": "t",
        "updatedAt": "t", "log": log,
    });
    std::fs::create_dir_all(data.join("mezzotint/jobs")).unwrap();
    std::fs::write(data.join("mezzotint/jobs/0a1b2c3d4e5f.json"), job.to_string()).unwrap();
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.show_log(Some(("0a1b2c3d4e5f".into(), "beta".into())), cx));
    shot.frames();
    shot.twins("log");
}

/// The Log with nothing in it yet: `log-empty.png`, light and dark.
#[test]
fn log_empty_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Log, cx));
    shot.frames();
    shot.twins("log-empty");
}

/// The Rules screen with two rules (one off), then the rule editor on the first: `rules.png` and `rule-editor.png`,
/// light and dark.
#[test]
fn rules_screenshots() {
    use mezzotint_core::edits::Edit;
    use mezzotint_core::rules::{Action, Rule, When};
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    let rules = vec![
        Rule {
            id: "rule0001".into(),
            name: "Tag new arrivals".into(),
            on: true,
            when: vec![When::Added],
            matches: "site:example.org".into(),
            match_all: true,
            actions: vec![Action::Tag(vec!["new".into()]), Action::Rate(3)],
            created: 1,
        },
        Rule {
            id: "rule0002".into(),
            name: "Hide finished downloads".into(),
            on: false,
            when: vec![When::DownloadDone],
            matches: "tag:private".into(),
            match_all: true,
            actions: vec![Action::Hide],
            created: 2,
        },
    ];
    lib.apply(&Edit::Rules(rules), 0).unwrap();
    drop(lib);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Rules, cx));
    shot.frames();
    shot.twins("rules");
    let view = shot
        .app
        .read_with(&shot.cx, |app, _| app.rules_view.as_ref().unwrap().0.clone());
    shot.cx
        .update_window(shot.window, |_, window, cx| {
            view.update(cx, |v, cx| v.edit(Some("rule0001"), window, cx));
        })
        .unwrap();
    shot.frames();
    shot.twins("rule-editor");
}

/// Hidden galleries revealed (the sidebar's chip with Hide again, the gallery back in the grid), then safe mode on
/// with nothing marked safe (its empty state and Learn more): `hidden-galleries.png` and `safe-mode.png`, light and
/// dark. (`hidden.png` is quick-hide's cover.)
#[test]
fn out_of_sight_screenshots() {
    use mezzotint_core::edits::Edit;
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, None).unwrap();
    lib.apply(&Edit::Hide(vec![("gamma".into(), true)]), 0).unwrap();
    drop(lib);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let gamma = |shot: &mut Shot| {
        shot.app.read_with(&shot.cx, |app, cx| {
            app.galleries
                .as_ref()
                .unwrap()
                .read(cx)
                .list
                .iter()
                .any(|g| g.name == "gamma")
        })
    };
    assert!(!gamma(&mut shot), "hidden");
    shot.act(|app, cx| app.set_reveal(true, cx));
    assert!(gamma(&mut shot), "revealed");
    shot.twins("hidden-galleries");
    shot.act(|app, cx| app.set_reveal(false, cx));
    shot.act(MezzotintApp::toggle_safe_mode);
    let found = shot
        .cx
        .update_window(shot.window, |_, w, _| w.try_find("learn-privacy").is_some())
        .unwrap();
    assert!(found, "safe mode's empty state links its guide page");
    shot.twins("safe-mode");
}

/// The owner's shape: Larger text at 1024 px with the fullest toolbars (Galleries, a gallery, the viewer), a wider
/// sidebar with Collections folded and Trash hidden, and Settings' Toolbars, Sidebar and Start screen sections.
#[test]
fn customise_screenshots() {
    use mezzotint_app::customise::{self, Place, SidebarPrefs, Toolbars};
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    std::fs::write(
        data.join("collections.json"),
        r#"[{"id":"aaaaaaaa","name":"Trips","galleries":["alpha"]}]"#,
    )
    .unwrap();
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let take = |p: Place| -> Vec<String> {
        customise::candidates(p)
            .into_iter()
            .take(customise::max_buttons(p))
            .map(String::from)
            .collect()
    };
    shot.act(|app, cx| {
        app.set_toolbars(
            Toolbars {
                galleries: Some(take(Place::Galleries)),
                pictures: Some(take(Place::Pictures)),
                viewer: Some(take(Place::Viewer)),
            },
            cx,
        );
        app.set_sidebar(
            SidebarPrefs {
                width_rem: 17.,
                hidden: vec!["nav.trash".into()],
                collapsed: vec!["smart".into()],
                ..SidebarPrefs::default()
            },
            cx,
        );
        app.prefs.appearance.text_size = look::TextSize::Larger;
        look::apply(app.prefs.appearance.clone(), app.system, cx);
    });
    shot.frames();
    shot.twins("custom-galleries");
    shot.act(|app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    shot.twins("custom-gallery");
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click(("picture-tile", 0usize), cx))
        .unwrap();
    shot.frames();
    shot.twins("custom-viewer");
    shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::Customise, cx));
    let scroll = shot
        .app
        .read_with(&shot.cx, |app, _| app.settings.as_ref().unwrap().scroll.clone());
    for (i, back) in [0., 640., 1280.].into_iter().enumerate() {
        let end = scroll.max_offset().y;
        scroll.set_offset(gpui_kit::point(gpui_kit::px(0.), -(end - gpui_kit::px(back))));
        shot.frames();
        shot.twins(&format!("custom-settings-{}", i + 1));
    }
}

/// A gallery of pictures of five shapes in each layout: `layout-square`, `layout-shape` and `layout-justified`.
/// Each picture has a black frame, so a crop (squares, justified) and a whole picture (own shape) tell apart.
#[test]
fn layout_screenshots() {
    use mezzotint_app::grid_layout::Layout;
    let d = tempfile::tempdir().unwrap();
    let data = library_painted(d.path(), None, &[("alpha", 40)], &|i, rgb| {
        let (w, h) = [(96, 48), (48, 72), (64, 64), (160, 48), (72, 54)][i % 5];
        image::RgbImage::from_fn(w, h, |x, y| {
            let edge = x < 3 || y < 3 || x + 3 >= w || y + 3 >= h;
            image::Rgb(if edge { [0, 0, 0] } else { rgb })
        })
    });
    welcomed(&data, None);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    for layout in Layout::ALL {
        shot.act(|app, cx| {
            app.prefs.appearance.layout = layout;
            look::apply(app.prefs.appearance.clone(), app.system, cx);
        });
        shot.twins(&format!("layout-{}", layout.name()));
    }
}

/// Settings' Keys (opened, a clash shown under a row), Toolbars, and an imported theme: `settings-keys`,
/// `settings-toolbars`, `settings-theme`; then a Zed theme file chosen and its preview open again over it,
/// `settings-theme-zed`.
#[test]
fn make_it_yours_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let click = |shot: &mut Shot, id: &'static str| {
        shot.cx.update_window(shot.window, |_, w, cx| w.click(id, cx)).unwrap();
        shot.frames();
    };
    // scrolls Settings, a step at a time, until `id` is in the window
    let reveal = |shot: &mut Shot, id: &'static str| {
        let scroll = shot
            .app
            .read_with(&shot.cx, |app, _| app.settings.as_ref().unwrap().scroll.clone());
        // on from where it is: each step is a frame or three of software rendering
        let start = -f32::from(scroll.offset().y);
        for step in 0..40_u16 {
            scroll.set_offset(gpui_kit::point(
                gpui_kit::px(0.),
                gpui_kit::px(-(start + 600. * f32::from(step))),
            ));
            shot.frames();
            let seen = shot
                .cx
                .update_window(shot.window, |_, w, _| {
                    w.try_find(id).is_some_and(|e| {
                        let b = e.bounds();
                        b.origin.y >= gpui_kit::px(48.) && b.bottom_right().y <= w.viewport_size().height
                    })
                })
                .unwrap();
            if seen {
                return;
            }
        }
        panic!("{id} never came into view");
    };
    // an imported theme, chosen
    *mezzotint_app::themes::PICK_FILE.lock().unwrap() =
        Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/themes/harbour.json"));
    shot.act(|app, cx| app.go(Screen::Settings, cx));
    click(&mut shot, "theme-import");
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        shot.frames();
    }
    click(&mut shot, "theme-use");
    shot.twins("settings-theme");
    // Keys opened, then a clash: Change on one action and press the key another has
    shot.act(|app, cx| app.set_settings_category(mezzotint_app::settings::Category::Keyboard, cx));
    reveal(&mut shot, "keys-open");
    click(&mut shot, "keys-open");
    shot.twins("settings-keys");
    // Toolbars, on their own page
    shot.act(|app, cx| app.set_settings_category(mezzotint_app::settings::Category::Customise, cx));
    reveal(&mut shot, "tb-galleries-reset");
    shot.twins("settings-toolbars");
    // a Zed theme file, used, then offered again: the look drawn in it and the preview naming it a Zed theme
    let zed = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/themes/zed-tidewater.json");
    shot.act(|app, cx| app.set_settings_category(mezzotint_app::settings::Category::Appearance, cx));
    for use_it in [true, false] {
        *mezzotint_app::themes::PICK_FILE.lock().unwrap() = Some(zed.clone());
        reveal(&mut shot, "theme-import");
        click(&mut shot, "theme-import");
        for _ in 0..10 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            shot.frames();
        }
        if use_it {
            click(&mut shot, "theme-use");
        }
    }
    shot.twins("settings-theme-zed");
}

/// Downloads with one failed download per cause, each row in its own words with its one button, and Needs
/// attention's line per cause (`downloads-failures.png`), light and dark. Real failures from the local fake site.
#[test]
fn downloads_failures_screenshot() {
    use mezzotint_fake_site::Fault;
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "autoRetry": { "mode": "off" } }"#;
    mezzotint_core::stored::write_stored(&data.join("test-downloads.json"), settings.as_bytes(), None).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start_on("127.0.0.1", 21109));
    // a bot check and a sign-in each hold their site's other downloads (`pausedSites`), so the sign-in comes from a
    // second site, `localhost`, and the bot check is the last on the first
    let members = rt.block_on(mezzotint_fake_site::start_on("localhost", 21110));
    site.set(|k| {
        k.robots = "User-agent: *\nDisallow: /kept/\n".into();
        k.busy_times = 1000;
        k.retry_after = Some("0".into());
    });
    site.fault(
        "/g/err-",
        Fault::Status {
            code: 500,
            retry_after: None,
        },
        None,
    );
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let Some(mut shot) = Shot::start_sized(env(d.path(), &vars), size(px(1024.), px(1000.))) else {
        return;
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shot.app.read_with(&shot.cx, |app, _| app.downloads.is_none()) {
        assert!(std::time::Instant::now() < deadline, "the engine started");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    let dl = shot.app.read_with(&shot.cx, |app, _| app.downloads.clone()).unwrap();
    // one at a time, newest first on screen
    for url in [
        site.url("/g/err-3-800-0"),
        site.url("/kept/1-3-800-0"),
        site.url("/no-such-gallery"),
        site.url("/page/1"),
        site.url("/busy"),
        site.url("/b/check-3-800-0"),
        members.url("/members/1"),
    ] {
        assert!(dl.add(std::slice::from_ref(&url))[0].is_ok(), "{url}");
        assert!(dl.wait_idle(std::time::Duration::from_secs(30)), "{url}");
    }
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    let lines: Vec<String> = shot.app.read_with(&shot.cx, |app, cx| {
        let view = app.downloads_view.clone().unwrap();
        view.read(cx)
            .rows
            .iter()
            .map(mezzotint_app::downloads::status_line)
            .collect()
    });
    assert_eq!(
        lines,
        [
            "Needs a sign-in",
            "The site showed a bot check",
            "The site asked us to slow down",
            "Found no pictures: the site may have changed",
            "Gone from the site",
            "The site's robots.txt asks programs to stay out",
            "Failed: The site had a problem (HTTP 500)",
        ]
    );
    shot.twins("downloads-failures");
}

/// A download that needs a sign-in, and the card its **Set up sign-in…** opens over Downloads
/// (`sign-in-help.png`), light and dark. A real failure from the local fake site.
#[test]
fn sign_in_help_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "autoRetry": { "mode": "off" } }"#;
    mezzotint_core::stored::write_stored(&data.join("test-downloads.json"), settings.as_bytes(), None).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start_on("127.0.0.1", 21140));
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let Some(mut shot) = Shot::start_sized(env(d.path(), &vars), size(px(1024.), px(800.))) else {
        return;
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shot.app.read_with(&shot.cx, |app, _| app.downloads.is_none()) {
        assert!(std::time::Instant::now() < deadline, "the engine started");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    let dl = shot.app.read_with(&shot.cx, |app, _| app.downloads.clone()).unwrap();
    assert!(dl.add(&[site.url("/members/1")])[0].is_ok());
    assert!(dl.wait_idle(std::time::Duration::from_secs(30)));
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    shot.app.update(&mut shot.cx, |app, cx| {
        let view = app.downloads_view.clone().unwrap();
        view.update(cx, mezzotint_app::downloads::DownloadsView::refresh);
    });
    shot.frames();
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click(("row-sign-in", 0usize), cx))
        .unwrap();
    shot.frames();
    assert!(shot.app.read_with(&shot.cx, |app, _| app.sign_in_help.is_some()));
    shot.twins("sign-in-help");
}

/// A download that found no pictures, and the preview its **Report this site…** opens over Downloads
/// (`report-site.png`), light and dark: every address and the site's name placeholders. Its job file is written before
/// the library opens, with fixed hosts and a fixed past time (as `log.png`'s), so the preview's steps hold.
#[test]
fn report_site_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "autoRetry": { "mode": "off" } }"#;
    mezzotint_core::stored::write_stored(&data.join("test-downloads.json"), settings.as_bytes(), None).unwrap();
    // 2026-03-04 14:00 UTC, a second apart
    let at = |n: u64| 1_772_632_800_000 + n * 1000;
    let page = "https://photos.example.org/g/beta";
    let steps = serde_json::json!([
        { "s": "began", "url": page },
        { "s": "asked", "url": page, "picture": false, "status": 200, "waitedMs": 0 },
        { "s": "ended", "why": "No pictures found on the page" },
    ]);
    let log: Vec<serde_json::Value> = (0u64..)
        .zip(steps.as_array().unwrap())
        .map(|(n, step)| serde_json::json!({ "at": at(n), "step": step }))
        .collect();
    let job = serde_json::json!({
        "id": "0a1b2c3d4e5f", "url": page, "selector": "#gallery", "slideshowSelector": "#slideshow",
        "name": null, "status": "failed", "error": "No pictures found on the page", "stated": null, "items": [],
        "createdAt": "t", "updatedAt": "t", "log": log,
    });
    std::fs::create_dir_all(data.join("mezzotint/jobs")).unwrap();
    std::fs::write(data.join("mezzotint/jobs/0a1b2c3d4e5f.json"), job.to_string()).unwrap();
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shot.app.read_with(&shot.cx, |app, _| app.downloads.is_none()) {
        assert!(std::time::Instant::now() < deadline, "the engine started");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    shot.frames();
    shot.cx
        .update_window(shot.window, |_, w, cx| w.click(("row-report", 0usize), cx))
        .unwrap();
    // its fields are built off the UI thread
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !shot.app.read_with(&shot.cx, |app, cx| {
        app.report.as_ref().is_some_and(|r| r.read(cx).fields().is_some())
    }) {
        assert!(std::time::Instant::now() < deadline, "the preview was built");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.frames();
    let steps = shot.app.read_with(&shot.cx, |app, cx| {
        app.report.as_ref().unwrap().read(cx).fields().unwrap().steps.clone()
    });
    assert!(steps.contains("site-1") && !steps.contains("example.org"), "{steps}");
    shot.twins("report-site");
}

/// Downloads with Pause everything on and two downloads waiting: the banner, "Paused" on their rows
/// (`downloads-paused.png`), light and dark.
#[test]
fn downloads_paused_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let settings = r#"{ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0 }"#;
    mezzotint_core::stored::write_stored(&data.join("test-downloads.json"), settings.as_bytes(), None).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start_on("127.0.0.1", 21106));
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let Some(mut shot) = Shot::start(env(d.path(), &vars)) else {
        return;
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while shot.app.read_with(&shot.cx, |app, _| app.downloads.is_none()) {
        assert!(std::time::Instant::now() < deadline, "the engine started");
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.act(|app, cx| {
        app.set_pause_everything(true, cx);
        app.go(Screen::Downloads, cx);
    });
    let dl = shot.app.read_with(&shot.cx, |app, _| app.downloads.clone()).unwrap();
    assert!(dl.add(&[site.url("/g/held-4-800-0"), site.url("/g/held2-3-800-0")])[0].is_ok());
    std::thread::sleep(std::time::Duration::from_millis(300));
    // opening the screen again lists what the engine holds
    shot.act(|app, cx| app.go(Screen::Downloads, cx));
    let held = shot.app.read_with(&shot.cx, |app, cx| {
        app.downloads_view.as_ref().unwrap().read(cx).rows.len()
    });
    assert_eq!(held, 2, "both downloads are listed, held");
    shot.twins("downloads-paused");
}

/// Settings scrolled to its last section, Desktop (`settings-desktop.png`), light and dark.
#[test]
fn settings_desktop_screenshot() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::Desktop, cx));
    shot.twins("settings-desktop");
}

/// Settings › About as a shipped build draws it, the update check off (`about.png`), light and dark; then Galleries
/// with the quiet banner a check that found a newer release leaves (`update-banner.png`), the check opened by the
/// test seam (no request: the clock never reaches the first check).
#[test]
fn about_screenshots() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::About, cx));
    shot.twins("about");
    *mezzotint_core::update::TEST_URL.write().unwrap() = Some("http://127.0.0.1:9/unused".into());
    shot.act(|app, cx| {
        app.prefs.updates.check = true;
        app.prefs.updates.latest = Some(mezzotint_app::prefs::LatestRelease {
            version: "99.0.0".into(),
            url: "https://github.com/TerrorSquad/mezzotint/releases/tag/v99.0.0".into(),
        });
        app.go(mezzotint_app::app::Screen::Galleries, cx);
    });
    shot.save("update-banner.png");
    *mezzotint_core::update::TEST_URL.write().unwrap() = None;
}

/// Start over's dialog over Settings › About (ADR 0028): a plain library's lists (`start-over.png`), and an encrypted
/// one's with Forget the key too and Also remove my site definitions ticked, asking for the key itself
/// (`start-over-encrypted.png`), light and dark.
#[test]
fn start_over_screenshots() {
    use mezzotint_app::start_over_view::StartOverDialog;
    let open = |shot: &mut Shot| -> Entity<StartOverDialog> {
        shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::About, cx));
        shot.cx
            .update_window(shot.window, |_, w, cx| {
                mezzotint_app::actions::run("app.start_over", w, cx);
            })
            .unwrap();
        shot.frames();
        let dialog = shot
            .app
            .read_with(&shot.cx, |a, _| a.start_over.as_ref().map(|(d, _)| d.clone()))
            .unwrap();
        // the plan is read off the UI thread
        for _ in 0..100 {
            if dialog.read_with(&shot.cx, |d, _| d.plan.is_some()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            shot.frames();
        }
        shot.frames();
        dialog
    };
    let d = tempfile::tempdir().unwrap();
    let data = library(&d.path().join("plain"), None, &[("alpha", 2), ("beta", 2)]);
    welcomed(&data, None);
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    open(&mut shot);
    shot.twins("start-over");

    let data = library(&d.path().join("keyed"), Some(K1), &[("alpha", 2), ("beta", 2)]);
    welcomed(&data, Some(K1));
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let mut shot = Shot::start(env(d.path(), &vars)).unwrap();
    let dialog = open(&mut shot);
    dialog.update(&mut shot.cx, |d, cx| {
        let mut o = d.options;
        o.forget_key = true;
        o.site_definitions = true;
        d.set_options(o, cx);
    });
    for _ in 0..100 {
        if dialog.read_with(&shot.cx, |d, _| d.ready_plan().is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        shot.frames();
    }
    shot.frames();
    shot.twins("start-over-encrypted");
}

/// The Plugins screen with the sample installed and opened to its permissions, the site it asks to read pages from,
/// its sites and formats (`plugins.png`), the install card for a picked file (`plugin-install.png`: the unsigned
/// warning, `net` and its host unticked), the same card with them ticked (`plugin-hosts.png`; no Directory tab while the
/// directory is off in this build), and Import from's chooser listing the sample's importer
/// beside "A folder…" (`import-from.png`), light and dark.
#[cfg(feature = "plugins")]
#[test]
fn plugins_screenshots() {
    use mezzotint_app::plugins::Permission;
    use mezzotint_app::plugins::grants;
    use std::collections::BTreeSet;
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mezzotint-plugins/tests/fixtures/sample.wasm");
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    shot.act(|app, _| {
        let host = app.plugin_host().unwrap();
        let granted: BTreeSet<Permission> = [Permission::UiMenu, Permission::LibraryRead, Permission::LibraryWrite]
            .into_iter()
            .collect();
        grants::install(host.runtime(), std::fs::read(&sample).unwrap())
            .unwrap()
            .commit(host.library(), &granted, false)
            .unwrap();
    });
    shot.act(|app, cx| app.go(Screen::Plugins, cx));
    let view = shot.app.read_with(&shot.cx, |app, _| app.plugins.clone()).unwrap();
    view.update(&mut shot.cx, |v, cx| v.toggle_open("sample", cx));
    shot.frames();
    assert!(view.read_with(&shot.cx, |v, _| v.row("sample").is_some()), "listed");
    shot.twins("plugins");
    view.update(&mut shot.cx, |v, cx| v.check_file(sample.clone(), cx));
    shot.frames();
    assert!(
        view.read_with(&shot.cx, |v, _| v.installing.is_some()),
        "the card shows"
    );
    shot.twins("plugin-install");
    view.update(&mut shot.cx, |v, cx| {
        v.tick(Permission::Net, true, cx);
        v.tick_host("example.org", true, cx);
    });
    shot.frames();
    shot.twins("plugin-hosts");
    view.update(&mut shot.cx, mezzotint_app::plugins_screen::PluginsView::cancel_install);
    let tab = shot
        .cx
        .update_window(shot.window, |_, w, _| w.try_find("plugins-tab-directory").is_some())
        .unwrap();
    assert!(!tab, "no Directory tab while the directory is off in this build");
    shot.act(|app, cx| {
        app.go(Screen::Galleries, cx);
        app.refresh_plugin_offers(cx);
    });
    shot.act(|app, cx| {
        app.choosing = Some(mezzotint_app::plugin_menus::Choosing::Import);
        cx.notify();
    });
    shot.twins("import-from");
}

/// Where the keyboard is, as the deepest focused element's path and bounds (read through `Debug`: `focused()` panics
/// on a gpui-kit component whose focus binding the snapshot didn't see).
fn focused_at(shot: &mut Shot) -> Option<(String, Bounds<gpui_kit::Pixels>, bool)> {
    use gpui_kit::test::TestQueryExt as _;
    shot.cx
        .update_window(shot.window, |_, window, _| {
            window
                .elements()
                .into_iter()
                .filter(|e| format!("{e:?}").contains("focused: Some(true)"))
                .max_by_key(|e| e.path().len())
                .map(|e| {
                    let field = matches!(e.role(), Some(gpui_kit::Role::TextInput | gpui_kit::Role::SearchInput));
                    (format!("{:?}", e.path().last()), e.bounds(), field)
                })
        })
        .unwrap()
}

/// The pixels within `band` px either side of `bounds`' edge (device pixels at `scale`) whose colour changed by at
/// least 3:1 between `before` and `after`, and how many a 1 px ring all round would need.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // pixels: small, positive
fn ring_pixels(
    before: &RgbaImage,
    after: &RgbaImage,
    bounds: Bounds<gpui_kit::Pixels>,
    scale: f32,
    band: f32,
) -> (usize, usize) {
    let rgb = |p: &image::Rgba<u8>| (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]);
    let (x0, y0) = (f32::from(bounds.origin.x) * scale, f32::from(bounds.origin.y) * scale);
    let (x1, y1) = (
        x0 + f32::from(bounds.size.width) * scale,
        y0 + f32::from(bounds.size.height) * scale,
    );
    let band = band * scale;
    let mut changed = 0;
    for y in (y0 - band).max(0.) as u32..((y1 + band) as u32).min(after.height()) {
        for x in (x0 - band).max(0.) as u32..((x1 + band) as u32).min(after.width()) {
            let (fx, fy) = (x as f32, y as f32);
            let inner = fx > x0 + band && fx < x1 - band && fy > y0 + band && fy < y1 - band;
            if inner {
                continue;
            }
            let ratio = mezzotint_app::look::contrast::ratio(rgb(before.get_pixel(x, y)), rgb(after.get_pixel(x, y)));
            if ratio >= 3. {
                changed += 1;
            }
        }
    }
    let perimeter = 2. * ((x1 - x0) + (y1 - y0));
    (changed, (perimeter * 0.9) as usize)
}

/// Focus is always visible (WCAG 2.4.7, 1.4.11): Tab round Galleries and Settings › Appearance, in both themes, and
/// each control the keyboard lands on draws a change of at least 3:1 against the same frame with nothing focused,
/// all the way round its edge (a 1 px ring at least). Pixels from the real renderer, so Linux only (`mise run
/// screens` on a Mac).
#[test]
#[allow(clippy::cast_precision_loss)] // a screenshot's width
fn focus_visible() {
    let d = tempfile::tempdir().unwrap();
    let (data, _) = fixture(d.path());
    let Some(mut shot) = Shot::start(env(d.path(), &[("DATA_DIR", data.to_str().unwrap())])) else {
        return;
    };
    let mut failures = Vec::new();
    let mut checked = 0;
    for theme in [ThemePref::Light, ThemePref::Dark] {
        shot.theme(theme);
        for settings in [false, true] {
            if settings {
                shot.act(|app, cx| app.open_settings(mezzotint_app::settings::Category::Appearance, cx));
            } else {
                shot.act(|app, cx| app.go(Screen::Galleries, cx));
            }
            shot.cx
                .update_window(shot.window, |_, window, cx| window.blur(cx))
                .unwrap();
            shot.frames();
            // each control against the frame before the Tab that reached it: the keyboard was elsewhere then (a
            // first frame "with nothing focused" isn't one: a screen puts the keyboard in its field as it draws)
            let mut before = shot.cx.capture_screenshot(shot.window).unwrap();
            let viewport = shot
                .cx
                .update_window(shot.window, |_, window, _| window.viewport_size())
                .unwrap();
            let scale = before.width() as f32 / f32::from(viewport.width);
            let mut seen = Vec::new();
            for _ in 0..60 {
                shot.cx
                    .update_window(shot.window, |_, window, cx| {
                        window.dispatch_keystroke(gpui_kit::Keystroke::parse("tab").unwrap(), cx);
                    })
                    .unwrap();
                shot.frames();
                let Some((id, bounds, field)) = focused_at(&mut shot) else {
                    continue;
                };
                if seen.contains(&id) {
                    break;
                }
                seen.push(id.clone());
                let inside = bounds.origin.x >= px(0.)
                    && bounds.origin.y >= px(0.)
                    && bounds.bottom() <= viewport.height
                    && bounds.right() <= viewport.width;
                let after = shot.cx.capture_screenshot(shot.window).unwrap();
                // The chosen segment of a segmented control (this pass's theme, the default text size): gpui-kit's
                // Toggle paints its focus in the theme's `ring`, which is the accent the chosen segment is filled
                // with, so only the faint outer glow changes (roadmap, M33's "Next, small")
                let chosen = [
                    if matches!(theme, ThemePref::Light) {
                        "settings-theme-light"
                    } else {
                        "settings-theme-dark"
                    },
                    "settings-text-size-default",
                ];
                if !inside || chosen.iter().any(|c| id.contains(c)) {
                    before = after;
                    continue;
                }
                // a text field's ring is on its box, padded out from the text the snapshot bounds
                let (changed, needed) = ring_pixels(&before, &after, bounds, scale, if field { 12. } else { 3. });
                checked += 1;
                if changed < needed {
                    let name = format!(
                        "focus-{}-{checked}.png",
                        if settings { "settings" } else { "galleries" }
                    );
                    after.save(out_dir().join(&name)).unwrap();
                    failures.push(format!(
                        "{theme:?} {}: {id} at {bounds:?}: {changed} px changed by 3:1 round its edge, {needed} needed \
                         ({name})",
                        if settings { "settings" } else { "galleries" }
                    ));
                }
                before = after;
            }
        }
    }
    println!("focus_visible: {checked} focused controls checked");
    assert!(checked > 20, "the Tab rounds reached only {checked} controls");
    assert!(failures.is_empty(), "focus not visible:\n{}", failures.join("\n"));
}
