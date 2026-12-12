//! The window's look: its icons load, the theme follows the setting, and System follows the desktop.
#![allow(clippy::unwrap_used, clippy::unreadable_literal)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, AssetSource, Context, Entity, HeadlessAppContext, Hsla, IntoElement, Render, SharedString,
    TestAppContext, VisualTestContext, Window, WindowAppearance, WindowOptions, px, rgb,
};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::assets::AppAssets;
use mezzotint_app::look::{self, Accent, Look, TextSize, ThemePref};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// `AppAssets`, noting each path the window loads and whether it was there.
struct Recording(Arc<Mutex<Vec<(String, bool)>>>);

impl AssetSource for Recording {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        let svg = AppAssets.load(path).ok().flatten();
        self.0.lock().unwrap().push((path.to_string(), svg.is_some()));
        Ok(svg)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        AppAssets.list(path)
    }
}

struct Ticked;

impl Render for Ticked {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Checkbox::new("tick").checked(true)
    }
}

/// The checkbox's tick is an SVG the window's assets must hold: without `AppAssets` it draws as nothing.
#[test]
fn checkbox_tick_renders() {
    if !common::real_platform_here("checkbox_tick_renders") {
        return;
    }
    let loads = Arc::new(Mutex::new(Vec::new()));
    let mut cx = HeadlessAppContext::with_asset_source(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(Recording(loads.clone())),
    );
    cx.update(gpui_kit::init);
    let (window, _) = crate::common::open_headless(&mut cx, WindowOptions::default(), |_, cx| cx.new(|_| Ticked));
    cx.update_window(window, |_, w, cx| w.render_frame(cx)).unwrap();
    cx.run_until_parked();
    let loads = loads.lock().unwrap();
    assert!(
        loads.iter().any(|(path, found)| path == "icons/check.svg" && *found),
        "the tick's SVG was loaded: {loads:?}"
    );
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

/// A plain library whose `prefs.json` holds `appearance`.
fn with_appearance(dir: &Path, appearance: &str) -> PathBuf {
    let data = library(dir, None, &[("alpha", 2)]);
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(
        data.join("mezzotint/prefs.json"),
        format!(r#"{{"appearance":{appearance}}}"#),
    )
    .unwrap();
    data
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    (view, cx)
}

fn near(c: Hsla, hex: u32) -> bool {
    let (a, b) = (c.to_rgb(), rgb(hex));
    (a.r - b.r).abs() < 0.003 && (a.g - b.g).abs() < 0.003 && (a.b - b.b).abs() < 0.003
}

fn is_dark(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| cx.theme().is_dark())
}

fn system(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, appearance: WindowAppearance) {
    view.update(cx, |app, cx| app.system_appearance(appearance, cx));
    frames(cx);
}

#[gpui_kit::test]
fn theme_follows_prefs(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = with_appearance(d.path(), r#"{"theme":"dark"}"#);
    let (view, cx) = open(cx, &data, d.path());
    assert!(view.read_with(cx, |app, _| app.library.is_some()));
    assert!(is_dark(cx));
    cx.update(|_, cx| {
        let theme = cx.theme();
        assert_eq!(theme.theme_name().as_ref(), look::DARK);
        assert!(near(theme.background, 0x18181b), "{:?}", theme.background.to_rgb());
        assert!(near(theme.sidebar, 0x1f1f23));
    });
}

/// The grid's keyboard cursor has a ring of its own, never the pick's, in both themes.
#[gpui_kit::test]
fn cursor_ring_not_picked(cx: &mut TestAppContext) {
    use mezzotint_app::pictures::tile_ring;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    for appearance in [WindowAppearance::Light, WindowAppearance::Dark] {
        system(&view, cx, appearance);
        cx.update(|_, cx| {
            let (picked, here) = (tile_ring(true, false, cx), tile_ring(false, true, cx));
            assert!(picked.is_some() && here.is_some());
            assert_ne!(picked, here, "{appearance:?}: the cursor looks picked");
            assert_eq!(tile_ring(true, true, cx), here, "the cursor shows on a picked tile too");
            assert_eq!(tile_ring(false, false, cx), None);
        });
    }
}

#[gpui_kit::test]
fn system_follows_appearance_change(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(!is_dark(cx), "the test window starts light");
    cx.update(|_, cx| assert!(near(cx.theme().background, 0xffffff)));
    system(&view, cx, WindowAppearance::Dark);
    assert!(is_dark(cx));
    cx.update(|_, cx| assert!(near(cx.theme().background, 0x18181b)));
    system(&view, cx, WindowAppearance::Light);
    assert!(!is_dark(cx));
}

#[gpui_kit::test]
fn explicit_theme_ignores_system(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = with_appearance(d.path(), r#"{"theme":"light"}"#);
    let (view, cx) = open(cx, &data, d.path());
    system(&view, cx, WindowAppearance::Dark);
    assert!(!is_dark(cx));
    assert_eq!(
        view.read_with(cx, |app, _| app.system),
        WindowAppearance::Dark,
        "still noted for later"
    );
    // switching to System then picks the noted dark at once
    view.update(cx, |app, cx| {
        let look = Look {
            theme: ThemePref::System,
            ..app.prefs.appearance.clone()
        };
        app.set_look(look, cx);
    });
    assert!(is_dark(cx));
}

#[gpui_kit::test]
fn before_open_follows_system(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(matches!(
        view.read_with(cx, |app, _| app.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
    assert!(!is_dark(cx));
    system(&view, cx, WindowAppearance::Dark);
    assert!(is_dark(cx));
    cx.update(|_, cx| assert_eq!(look::current(cx), Look::default()));
}

#[gpui_kit::test]
fn accent_applies(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    // the light fills are the design's hexes darkened until white text on them holds 4.5:1
    for (accent, want) in [
        (Accent::Teal, 0x1e8294),
        (Accent::Graphite, 0x18181b),
        (Accent::Blue, 0x3077cd),
    ] {
        view.update(cx, |app, cx| {
            app.set_look(
                Look {
                    accent,
                    ..Look::default()
                },
                cx,
            );
        });
        cx.update(|_, cx| {
            let theme = cx.theme();
            assert!(
                near(theme.primary, want),
                "{accent:?} primary {:?}",
                theme.primary.to_rgb()
            );
            // the focus line is the accent, deepened until it stands 3:1 apart from a field's edge (`focus_line`)
            let line = look::focus_line(
                rgb(want),
                &[theme.input.to_rgb(), theme.background.blend(theme.switch).to_rgb()],
                &[theme.background, theme.secondary, theme.popover, theme.muted].map(Hsla::to_rgb),
                theme.foreground.to_rgb(),
            );
            let ring = theme.ring.to_rgb();
            let same =
                (ring.r - line.r).abs() < 0.003 && (ring.g - line.g).abs() < 0.003 && (ring.b - line.b).abs() < 0.003;
            assert!(same, "{accent:?} ring {ring:?}, want {line:?}");
            assert!(
                look::contrast(theme.ring.to_rgb(), theme.input.to_rgb()) >= 3.,
                "{accent:?} ring on the edge"
            );
            assert!(near(theme.button_primary, want), "{accent:?} button");
        });
    }
    // a dark Teal is the lightened fill, set after the mode switch rather than lost under it
    view.update(cx, |app, cx| {
        app.set_look(
            Look {
                accent: Accent::Teal,
                theme: ThemePref::Dark,
                ..Look::default()
            },
            cx,
        );
    });
    let want = look::accent(Accent::Teal, ThemeMode::Dark).0;
    cx.update(|_, cx| assert_eq!(cx.theme().primary, want));
}

#[gpui_kit::test]
fn rem_follows_text_size(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    assert_eq!(cx.update(|window, _| window.rem_size()), px(14.));
    view.update(cx, |app, cx| {
        app.set_look(
            Look {
                text_size: TextSize::Larger,
                ..Look::default()
            },
            cx,
        );
    });
    frames(cx);
    assert_eq!(cx.update(|window, _| window.rem_size()), px(17.));
    assert_eq!(cx.update(|_, cx| cx.theme().font_size), px(17.));
}
