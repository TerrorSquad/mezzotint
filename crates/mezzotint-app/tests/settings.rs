//! The Settings screen: its controls apply at once, save through `prefs.json`, and are only offered with a library.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::component::{ActiveTheme as _, ThemeMode};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, point, px};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::look::{self, Accent, TextSize, ThemePref};
use mezzotint_app::prefs::{HideKey, Prefs};
use mezzotint_core::library::OpenLibrary;
use std::path::Path;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
}

fn saved(data: &Path) -> Prefs {
    let lib = OpenLibrary::open(data.to_path_buf(), &|_: &str| None, None).unwrap();
    Prefs::load(&lib)
}

/// Lets the background save finish: until `prefs.json` says `done`.
fn wait_for_prefs(data: &Path, cx: &mut VisualTestContext, done: impl Fn(&Prefs) -> bool) {
    for _ in 0..100 {
        cx.run_until_parked();
        if data.join("mezzotint/prefs.json").exists() && done(&saved(data)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("prefs.json never reached the state");
}

/// A plain library open on the Settings screen, reached through the sidebar.
fn settings<'a>(
    cx: &'a mut TestAppContext,
    data: &Path,
    home: &Path,
) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    click(cx, "nav-settings");
    frames(cx);
    assert_eq!(view.read_with(cx, |app, _| app.screen.clone()), Screen::Settings);
    (view, cx)
}

#[gpui_kit::test]
fn settings_apply_live(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = settings(cx, &data, d.path());
    assert!(!cx.update(|_, cx| cx.theme().is_dark()));
    click(cx, "settings-theme-dark");
    // the click itself applies it: no frame, no save in between
    assert!(cx.update(|_, cx| cx.theme().is_dark()));
    assert_eq!(view.read_with(cx, |app, _| app.prefs.appearance.theme), ThemePref::Dark);
    frames(cx);
    click(cx, "accent-teal");
    let want = look::accent(Accent::Teal, ThemeMode::Dark).0;
    cx.update(|_, cx| assert_eq!(cx.theme().primary, want));
    // the chosen swatch is the one ringed, and the theme toggle shows Dark
    frames(cx);
    cx.update(|window, _| {
        assert_eq!(window.find("settings-theme-dark").checked(), Some(true));
        assert_eq!(window.find("settings-theme-system").checked(), Some(false));
    });
}

#[gpui_kit::test]
fn settings_saved(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = settings(cx, &data, d.path());
    click(cx, "settings-text-size-large");
    click(cx, "accent-purple");
    wait_for_prefs(&data, cx, |p| {
        p.appearance.text_size == TextSize::Large && p.appearance.accent == Accent::Purple
    });
    frames(cx);
    assert_eq!(
        cx.update(|window, _| window.rem_size()),
        px(15.),
        "and drawn at the new size"
    );
    // the far right of the speed slider is the fastest step
    click(cx, "settings-cat-viewer");
    frames(cx);
    common::settings_into_view(cx, "settings-speed");
    let bounds = cx.update(|window, _| window.find("settings-speed").bounds());
    cx.update(|window, cx| {
        window.click_at(
            "settings-speed",
            point(bounds.size.width - px(1.), bounds.size.height / 2.),
            cx,
        );
    });
    wait_for_prefs(&data, cx, |p| p.viewer.interval == 250);
    assert_eq!(view.read_with(cx, |app, _| app.prefs.viewer.interval), 250);
    assert_eq!(
        saved(&data).appearance.text_size,
        TextSize::Large,
        "the earlier change is kept"
    );
}

#[gpui_kit::test]
fn blur_switch_matches_prefs(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = settings(cx, &data, d.path());
    click(cx, "settings-cat-privacy");
    frames(cx);
    let checked = |cx: &mut VisualTestContext| cx.update(|window, _| window.find("blur-toggle").checked());
    assert_eq!(checked(cx), Some(false));
    for on in [true, false] {
        click(cx, "blur-toggle");
        frames(cx);
        assert_eq!(view.read_with(cx, |app, _| app.prefs.blur), on);
        assert_eq!(checked(cx), Some(on), "the switch shows the setting");
        let grid = view.read_with(cx, |app, cx| app.galleries.as_ref().unwrap().read(cx).reveal.blur);
        assert_eq!(grid, on, "the grid follows");
        wait_for_prefs(&data, cx, |p| p.blur == on);
    }
}

/// **Flat look** is off by default (the warmer look), and its switch sets the look in force at once and saves it.
#[gpui_kit::test]
fn flat_look_switch(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = settings(cx, &data, d.path());
    assert!(!cx.update(|_, cx| look::current(cx).flat), "warm by default");
    for on in [true, false] {
        common::settings_into_view(cx, "flat-look-toggle");
        click(cx, "flat-look-toggle");
        frames(cx);
        assert_eq!(view.read_with(cx, |app, _| app.prefs.appearance.flat), on);
        assert_eq!(
            cx.update(|_, cx| look::current(cx).flat),
            on,
            "the look in force follows"
        );
        assert_eq!(
            cx.update(|window, _| window.find("flat-look-toggle").checked()),
            Some(on)
        );
        wait_for_prefs(&data, cx, |p| p.appearance.flat == on);
    }
}

#[gpui_kit::test]
fn hide_key_segmented(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    click(cx, "settings-cat-privacy");
    click(cx, "hide-key-f9");
    frames(cx);
    assert_eq!(view.read_with(cx, |app, _| app.prefs.hide_key), HideKey::F9);
    // a click on the chosen key sets it again rather than cycling away from it
    click(cx, "hide-key-f9");
    frames(cx);
    assert_eq!(view.read_with(cx, |app, _| app.prefs.hide_key), HideKey::F9);
    cx.update(|window, _| assert_eq!(window.find("hide-key-f9").checked(), Some(true)));
    wait_for_prefs(&data, cx, |p| p.hide_key == HideKey::F9);
    cx.simulate_keystrokes("f9");
    assert!(view.read_with(cx, |app, _| app.hidden), "F9 hides");
    cx.simulate_keystrokes("f9");
    frames(cx);
    // the backtick is only text now
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    frames(cx);
    let search = view.read_with(cx, |app, cx| app.galleries.as_ref().unwrap().read(cx).search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden));
    assert_eq!(search.read_with(cx, |s, _| s.value().to_string()), "`");
}

#[gpui_kit::test]
fn settings_needs_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(matches!(
        view.read_with(cx, |app, _| app.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
    assert!(cx.update(|window, _| window.try_find("nav-settings").is_none()));
    assert!(cx.update(|window, _| window.try_find("blur-toggle").is_none()));
}

/// Leaving Settings lets its controls go; coming back reads the prefs afresh (the viewer's keys may have changed
/// them meanwhile).
#[gpui_kit::test]
fn settings_reopen_reads_prefs(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    assert!(view.read_with(cx, |app, _| app.settings.is_some()));
    click(cx, "nav-galleries");
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.settings.is_none()));
    view.update(cx, |app, cx| {
        let p = app.prefs.viewer;
        app.set_slide_prefs(mezzotint_app::slideshow::SlidePrefs { interval: 250, ..p }, cx);
    });
    click(cx, "nav-settings");
    frames(cx);
    let step = view.read_with(cx, |app, cx| {
        app.settings.as_ref().unwrap().speed.read(cx).value().start()
    });
    assert_eq!(step, mezzotint_app::settings::speed_step(250));
}

/// A short window scrolls Settings, so its last row (Loop) can always be reached rather than cut off.
#[gpui_kit::test]
fn settings_scroll_in_a_short_window(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (_, cx) = settings(cx, &data, d.path());
    click(cx, "settings-cat-viewer");
    cx.simulate_resize(gpui_kit::size(px(900.), px(420.)));
    frames(cx);
    let bottom = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            (
                window.find("settings-loop").bounds().bottom(),
                window.viewport_size().height,
            )
        })
    };
    let (loop_at, height) = bottom(cx);
    assert!(loop_at > height, "below the fold at first: {loop_at:?} in {height:?}");
    cx.update(|window, cx| {
        // on a top row, which is in view
        window.scroll(
            "settings-wrap-stop",
            gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-2000.))),
            cx,
        );
    });
    frames(cx);
    let (loop_at, height) = bottom(cx);
    assert!(loop_at <= height, "scrolled into view: {loop_at:?} in {height:?}");
}

/// Tabs until `id` has the keyboard; panics if it is never reached.
fn tab_to(cx: &mut VisualTestContext, id: &'static str) {
    // Settings has some 150 tab stops (the Toolbars, Sidebar and Start screen buttons among them)
    for _ in 0..400 {
        cx.update(|window, cx| {
            window.focus_next(cx);
            window.render_frame(cx);
        });
        if cx.update(|window, _| window.find(id).focused()) == Some(true) {
            return;
        }
    }
    panic!("tabbing never reached {id}");
}

/// The sidebar's rows and the accent swatches are tab stops that Enter and Space press, and screen readers hear
/// them as buttons named for what they are, the chosen one selected.
#[gpui_kit::test]
fn nav_rows_and_swatches_by_keyboard(cx: &mut TestAppContext) {
    use gpui_kit::Role;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    cx.update(|window, _| {
        let blue = window.find("accent-blue");
        assert_eq!(
            (blue.role(), blue.label(), blue.selected()),
            (Some(Role::Button), Some("Blue"), Some(true))
        );
        assert_eq!(window.find("accent-teal").selected(), Some(false));
        let starred = window.find("nav-starred");
        assert_eq!((starred.role(), starred.label()), (Some(Role::Button), Some("Starred")));
    });
    tab_to(cx, "accent-teal");
    cx.update(|window, cx| window.press("space", cx));
    assert_eq!(view.read_with(cx, |app, _| app.prefs.appearance.accent), Accent::Teal);
    frames(cx);
    assert_eq!(cx.update(|window, _| window.find("accent-teal").selected()), Some(true));
    tab_to(cx, "nav-starred");
    cx.update(|window, cx| window.press("enter", cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |app, _| app.screen.clone()), Screen::Starred);
}

/// Only families that draw Latin text are offered, and a chosen family that is missing (or can't draw the letters)
/// leaves the interface in the system font rather than panicking or turning to symbols.
#[gpui_kit::test]
fn font_list_is_latin_and_a_missing_family_is_safe(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    let system = cx.update(|_, cx| cx.theme().font_family.clone());
    let fonts: Vec<String> = cx.update(|_, cx| {
        let fonts = mezzotint_app::settings::font_choices(cx.text_system());
        fonts.into_iter().map(|f| f.to_string()).collect()
    });
    assert_eq!(
        fonts.first().map(String::as_str),
        Some(mezzotint_app::settings::SYSTEM_FONT)
    );
    for f in &fonts[1..] {
        let lower = f.to_lowercase();
        assert!(!lower.contains("emoji") && !lower.contains("symbol"), "{f} offered");
    }
    view.update(cx, |app, cx| {
        let look = mezzotint_app::look::Look {
            font: Some("No Such Family 4711".into()),
            ..app.prefs.appearance.clone()
        };
        app.set_look(look, cx);
    });
    frames(cx);
    assert_eq!(
        cx.update(|_, cx| cx.theme().font_family.clone()),
        system,
        "the missing family isn't applied"
    );
    assert!(cx.update(|_, cx| !mezzotint_app::look::draws_latin(cx.text_system(), "Noto Color Emoji")));
}

/// The quick-hide key segments are named "Backtick" and "F9" for screen readers.
#[gpui_kit::test]
fn hide_key_caps_are_named(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (_, cx) = settings(cx, &data, d.path());
    click(cx, "settings-cat-privacy");
    frames(cx);
    cx.update(|window, _| {
        assert_eq!(window.find("hide-key-backquote").label(), Some("Backtick"));
        assert_eq!(window.find("hide-key-f9").label(), Some("F9"));
    });
}

/// The font list is made once per process, off the UI thread: Settings opens with System and fills the list in,
/// and opening it again reuses the list.
#[gpui_kit::test]
fn font_list_made_once(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = start(cx, env(d.path(), &[("DATA_DIR", data.to_str().unwrap())]));
    view.update(cx, |app, cx| app.go(Screen::Settings, cx));
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    let listed = mezzotint_app::settings::listed_fonts().expect("the list was made");
    assert_eq!(
        listed.first().map(AsRef::as_ref),
        Some(mezzotint_app::settings::SYSTEM_FONT)
    );
    let ptr = listed.as_ptr();
    view.update(cx, |app, cx| app.go(Screen::Galleries, cx));
    cx.update(TestWindowExt::render_frame);
    view.update(cx, |app, cx| app.go(Screen::Settings, cx));
    cx.update(TestWindowExt::render_frame);
    cx.run_until_parked();
    assert_eq!(
        mezzotint_app::settings::listed_fonts().unwrap().as_ptr(),
        ptr,
        "made once"
    );
}

/// The lock rows on an encrypted library: 15 minutes and the sleep switch are saved under `autoLock`, and the other
/// keys in `prefs.json` stay.
#[gpui_kit::test]
fn settings_rows_saved(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let key = || Some(mezzotint_core::key::Key::parse(K1).unwrap());
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, key()).unwrap();
    lib.update_own_json("prefs.json", |v| {
        *v = serde_json::json!({ "blur": true, "sites": { "example.com": { "slowUntil": 5 } } });
    })
    .unwrap();
    drop(lib);
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    click(cx, "nav-settings");
    click(cx, "settings-cat-security");
    frames(cx);
    cx.update(|window, _| {
        assert_eq!(window.find("lock-idle-off").checked(), Some(true), "off by default");
        assert_ne!(window.find("lock-idle-15").disabled(), Some(true));
        assert!(window.try_find("lock-help").is_some(), "the help line");
    });
    click(cx, "lock-idle-15");
    frames(cx);
    click(cx, "lock-sleep");
    frames(cx);
    let a = view.read_with(cx, |app, _| app.prefs.auto_lock);
    assert_eq!((a.idle_min, a.on_sleep), (Some(15), true));
    cx.update(|window, _| assert_eq!(window.find("lock-idle-15").checked(), Some(true)));
    let raw = || {
        let lib = OpenLibrary::open(data.clone(), &|_: &str| None, key()).unwrap();
        lib.read_own_json("prefs.json", serde_json::Value::Null).unwrap()
    };
    for _ in 0..100 {
        cx.run_until_parked();
        if raw()["autoLock"] == serde_json::json!({"idleMin": 15, "onSleep": true, "onScreenLock": false}) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let raw = raw();
    assert_eq!(
        raw["autoLock"],
        serde_json::json!({"idleMin": 15, "onSleep": true, "onScreenLock": false})
    );
    assert_eq!(raw["blur"], serde_json::json!(true), "the other prefs stay");
    assert_eq!(raw["sites"]["example.com"]["slowUntil"], 5, "and the engine's keys");
}

/// Settings › Downloads: the speed limit typed in whole KB/s (empty for none, anything else said and not saved),
/// the hours switch on with the selects' hours, the engine given both at once, and a note when the hours never meet
/// the night window retries use.
#[gpui_kit::test]
fn downloads_speed_and_hours(cx: &mut TestAppContext) {
    use mezzotint_app::prefs::DownloadPrefs;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = settings(cx, &data, d.path());
    // tall enough that the section is in the window without scrolling
    cx.simulate_resize(gpui_kit::size(px(1280.), px(2400.)));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, _| app.downloads.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    click(cx, "settings-cat-downloads");
    frames(cx);
    for id in [
        "settings-speed-limit",
        "settings-download-hours",
        "download-hours-switch",
    ] {
        assert!(cx.update(|w, _| w.try_find(id).is_some()), "{id}");
    }
    let field = view.read_with(cx, |app, _| app.settings.as_ref().unwrap().speed_limit.clone());
    // as the keyboard does: select all and type over it (an empty text clears it)
    let typed = |text: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| field.update(cx, |s, cx| s.focus(window, cx)));
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a backspace"
        } else {
            "ctrl-a backspace"
        });
        cx.simulate_input(text);
        frames(cx);
    };
    typed("256", cx);
    wait_for_prefs(&data, cx, |p| p.downloads.max_kbps == Some(256));
    // typed on to "256x": said, and the last good value kept
    cx.simulate_input("x");
    frames(cx);
    assert!(cx.update(|w, _| w.try_find("speed-limit-bad").is_some()), "said");
    assert_eq!(
        view.read_with(cx, |app, _| app.prefs.downloads.max_kbps),
        Some(256),
        "kept"
    );
    typed("", cx);
    wait_for_prefs(&data, cx, |p| p.downloads.max_kbps.is_none());

    click(cx, "download-hours-switch");
    frames(cx);
    wait_for_prefs(&data, cx, |p| p.downloads.hours == Some([1, 7]));
    // office hours never meet the night window (01:00-06:00): Settings says so
    view.update(cx, |app, cx| {
        app.set_download_prefs(
            DownloadPrefs {
                hours: Some([9, 17]),
                ..app.prefs.downloads.clone()
            },
            cx,
        );
    });
    frames(cx);
    assert!(cx.update(|w, _| w.try_find("hours-apart").is_some()));
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    let h = u32::try_from(jiff::ZonedDateTime::now().hour()).unwrap();
    assert_eq!(engine.outside_hours(), !(9..17).contains(&h), "the engine has them");
    click(cx, "download-hours-switch");
    frames(cx);
    wait_for_prefs(&data, cx, |p| p.downloads.hours.is_none());
    assert!(!engine.outside_hours());
    assert!(cx.update(|w, _| w.try_find("hours-apart").is_none()));
}

/// Settings › Downloads' Pages a minute and Pictures a minute: a whole number within bounds saved and given to the
/// running engine at once as the shortest gap per server, one out of bounds said and not saved, empty for none.
#[gpui_kit::test]
fn downloads_requests_a_minute(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    cx.simulate_resize(gpui_kit::size(px(1280.), px(2400.)));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, _| app.downloads.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    click(cx, "settings-cat-downloads");
    frames(cx);
    assert!(has(cx, "settings-pages-per-minute") && has(cx, "settings-pictures-per-minute"));
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    assert_eq!(engine.request_gaps(), (2000, 0), "30 pages a minute by default");
    let (pages, pictures) = view.read_with(cx, |app, _| {
        let s = app.settings.as_ref().unwrap();
        (s.pages_per_minute.clone(), s.pictures_per_minute.clone())
    });
    let typed =
        |field: &gpui_kit::Entity<gpui_kit::component::input::InputState>, text: &str, cx: &mut VisualTestContext| {
            cx.update(|window, cx| field.update(cx, |s, cx| s.focus(window, cx)));
            cx.simulate_keystrokes(if cfg!(target_os = "macos") {
                "cmd-a backspace"
            } else {
                "ctrl-a backspace"
            });
            cx.simulate_input(text);
            frames(cx);
        };
    typed(&pages, "20", cx);
    wait_for_prefs(&data, cx, |p| p.downloads.pages_per_minute == Some(20));
    assert_eq!(engine.request_gaps(), (3000, 0), "the engine has it at once");
    // typed on to 20x: said, and the last good value kept
    cx.simulate_input("x");
    frames(cx);
    assert!(has(cx, "pages-per-minute-bad"));
    assert_eq!(
        view.read_with(cx, |app, _| app.prefs.downloads.pages_per_minute),
        Some(20)
    );
    typed(&pictures, "6001", cx);
    assert!(has(cx, "pictures-per-minute-bad"), "over the bound");
    typed(&pictures, "120", cx);
    wait_for_prefs(&data, cx, |p| p.downloads.pictures_per_minute == Some(120));
    assert!(!has(cx, "pictures-per-minute-bad"));
    assert_eq!(engine.request_gaps(), (3000, 500));
    typed(&pages, "", cx);
    wait_for_prefs(&data, cx, |p| p.downloads.pages_per_minute.is_none());
    assert_eq!(engine.request_gaps(), (0, 500));
}

/// Settings › Downloads' Smallest picture: a common size saved and given to the running engine at once; Custom
/// shows a field whose number is saved once it reads, anything else said under it and not saved.
#[gpui_kit::test]
fn downloads_smallest_picture(cx: &mut TestAppContext) {
    use gpui_kit::component::IndexPath;
    use gpui_kit::component::select::SelectEvent;
    use mezzotint_app::settings::{SMALLEST_CHOICES, SideControls};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    cx.simulate_resize(gpui_kit::size(px(1280.), px(2400.)));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, _| app.downloads.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // focus and blur reach their subscribers only in an active window
    cx.update(|window, _| window.activate_window());
    click(cx, "settings-cat-downloads");
    frames(cx);
    for id in [
        "settings-smallest-long-side",
        "settings-smallest-width",
        "settings-smallest-height",
    ] {
        assert!(has(cx, id), "{id}");
    }
    assert!(!has(cx, "settings-smallest-width-custom"), "no field until Custom");
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    assert!(engine.smallest().is_off(), "off by default");
    let sides: Vec<SideControls> = view.read_with(cx, |app, _| app.settings.as_ref().unwrap().smallest.clone());
    // as the select does: the row picked, then confirmed
    let choose = |side: usize, label: &'static str, cx: &mut VisualTestContext| {
        let at = SMALLEST_CHOICES.iter().position(|c| *c == label).unwrap();
        cx.update(|window, cx| {
            sides[side].0.update(cx, |s, cx| {
                s.set_selected_index(Some(IndexPath::new(at)), window, cx);
                cx.emit(SelectEvent::Confirm(Some(label)));
            });
        });
        frames(cx);
    };
    choose(0, "1920 px", cx);
    wait_for_prefs(&data, cx, |p| p.downloads.smallest.long_side == Some(1920));
    assert_eq!(engine.smallest().long_side, Some(1920), "the engine has it at once");

    choose(1, "Custom", cx);
    assert!(has(cx, "settings-smallest-width-custom"));
    let field = sides[1].1.clone();
    let typed = |text: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| field.update(cx, |s, cx| s.focus(window, cx)));
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a backspace"
        } else {
            "ctrl-a backspace"
        });
        cx.simulate_input(text);
        frames(cx);
    };
    typed("wide", cx);
    assert!(has(cx, "smallest-width-bad"));
    typed("0", cx);
    assert!(has(cx, "smallest-width-bad"), "under the bound");
    assert_eq!(
        view.read_with(cx, |app, _| app.prefs.downloads.smallest.width),
        None,
        "not saved"
    );
    // saved as typed, as the other Downloads fields are: 10000 reads, the 1 after it doesn't
    typed("100001", cx);
    assert!(has(cx, "smallest-width-bad"), "over the bound");
    assert_eq!(
        view.read_with(cx, |app, _| app.prefs.downloads.smallest.width),
        Some(10000),
        "the last good value"
    );
    // left with a size that doesn't read: the field shows what is saved again
    let search = view.read_with(cx, |app, _| app.settings.as_ref().unwrap().search.clone());
    let leave = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
        frames(cx);
    };
    leave(cx);
    assert_eq!(field.read_with(cx, |f, _| f.value().to_string()), "10000");
    assert!(!has(cx, "smallest-width-bad"));
    // Custom picked and left empty: the select goes back to what is saved (Off), its field away
    choose(2, "Custom", cx);
    assert!(has(cx, "settings-smallest-height-custom"));
    cx.update(|window, cx| sides[2].1.update(cx, |s, cx| s.focus(window, cx)));
    leave(cx);
    assert!(!has(cx, "settings-smallest-height-custom"));
    let shown = sides[2].0.read_with(cx, |s, cx| s.selected_index(cx).map(|i| i.row));
    assert_eq!(shown, Some(0), "Off");
    typed("1500", cx);
    wait_for_prefs(&data, cx, |p| p.downloads.smallest.width == Some(1500));
    assert!(!has(cx, "smallest-width-bad"));
    assert_eq!(engine.smallest().width, Some(1500));

    choose(0, "Off", cx);
    wait_for_prefs(&data, cx, |p| p.downloads.smallest.long_side.is_none());
    assert_eq!(engine.smallest().long_side, None);
}

/// Settings › Downloads' Pace, Saving, Ask first, Retries and Found galleries: drawn with what prefs.json holds, and a
/// change saved and given to the running engine at once.
#[gpui_kit::test]
fn downloads_more_settings(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    let saved_before = serde_json::json!({ "downloads": {
        "galleriesAtOnce": 2, "stripExif": true, "skipWords": ["sketch", "study"], "retryMode": "night"
    }});
    std::fs::write(data.join("mezzotint/prefs.json"), saved_before.to_string()).unwrap();
    let (view, cx) = settings(cx, &data, d.path());
    cx.simulate_resize(gpui_kit::size(px(1280.), px(4000.)));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, _| app.downloads.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    click(cx, "settings-cat-downloads");
    frames(cx);
    for id in [
        "settings-galleries-at-once-0",
        "settings-galleries-per-site-0",
        "slow-down-switch",
        "webp-switch",
        "strip-exif-switch",
        "settings-skip-similar-0",
        "settings-largest-video-0",
        "settings-keep-free-0",
        "settings-ask-pictures-0",
        "settings-ask-size-0",
        "settings-retry-mode-0",
        "settings-retry-hours",
        "settings-retry-every-0",
        "settings-retry-tries-0",
        "settings-skip-words",
        "settings-only-words",
    ] {
        assert!(has(cx, id), "{id}");
    }
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();
    let s = engine.settings();
    assert_eq!(s.galleries_at_once, 2, "the engine started with what was saved");
    assert!(s.strip_exif);
    let (skip, only) = view.read_with(cx, |app, _| {
        let s = app.settings.as_ref().unwrap();
        (s.skip_words.clone(), s.only_words.clone())
    });
    assert_eq!(
        skip.read_with(cx, |f, _| f.value().to_string()),
        "sketch, study",
        "drawn as saved"
    );

    click(cx, "settings-galleries-at-once-4");
    wait_for_prefs(&data, cx, |p| p.downloads.galleries_at_once == Some(5));
    assert_eq!(engine.settings().galleries_at_once, 5, "the engine has it at once");
    click(cx, "strip-exif-switch");
    wait_for_prefs(&data, cx, |p| !p.downloads.strip_exif);
    assert!(!engine.settings().strip_exif);
    click(cx, "webp-switch");
    wait_for_prefs(&data, cx, |p| p.downloads.webp);
    assert!(engine.settings().convert_to_webp);
    click(cx, "settings-keep-free-3");
    wait_for_prefs(&data, cx, |p| p.downloads.min_free_gb == Some(10));
    assert_eq!(engine.min_free_mb(), 10 * 1024);
    assert_eq!(engine.retry_window(), Some((1, 6)), "at night by default");
    click(cx, "settings-retry-mode-2");
    wait_for_prefs(&data, cx, |p| {
        p.downloads.retry_mode == Some(mezzotint_core::download::settings::RetryMode::Always)
    });
    assert_eq!(engine.retry_window(), None, "any time");
    cx.update(|window, cx| only.update(cx, |f, cx| f.focus(window, cx)));
    cx.simulate_input("sea, harbour ,");
    frames(cx);
    wait_for_prefs(&data, cx, |p| p.downloads.only_words == ["sea", "harbour"]);
    assert_eq!(engine.settings().only_words, ["sea", "harbour"]);
}

fn has(cx: &mut VisualTestContext, id: &'static str) -> bool {
    cx.update(|w, _| w.try_find(id).is_some())
}

/// Settings shows one page at a time, picked in the list on its left (by click or by keyboard), and comes back on
/// the page last opened for the rest of the session.
#[gpui_kit::test]
fn settings_pages_one_at_a_time_and_remembered(cx: &mut TestAppContext) {
    use mezzotint_app::settings::Category;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    assert!(
        has(cx, "settings-theme-dark") && !has(cx, "blur-toggle"),
        "Appearance first"
    );
    cx.update(|window, _| {
        let row = window.find("settings-cat-appearance");
        assert_eq!((row.label(), row.selected()), (Some("Appearance"), Some(true)));
    });
    click(cx, "settings-cat-privacy");
    frames(cx);
    assert!(
        has(cx, "blur-toggle") && !has(cx, "settings-theme-dark"),
        "Privacy alone"
    );
    click(cx, "nav-galleries");
    frames(cx);
    click(cx, "nav-settings");
    frames(cx);
    assert!(has(cx, "blur-toggle"), "back where it was left");
    assert_eq!(view.read_with(cx, |a, _| a.settings_category), Category::Privacy);
    // by keyboard: a tab stop Enter opens
    tab_to(cx, "settings-cat-customise");
    cx.update(|window, cx| window.press("enter", cx));
    frames(cx);
    assert!(has(cx, "tb-galleries-reset"), "Customise opened from the keyboard");
    // every page there is draws something of its own
    for c in Category::ALL {
        if !view.read_with(cx, |a, _| a.settings_category_shown(c)) {
            continue;
        }
        view.update(cx, |a, cx| a.set_settings_category(c, cx));
        frames(cx);
        cx.update(|window, _| assert_eq!(window.find(c.id()).selected(), Some(true), "{c:?}"));
    }
}

/// Search settings finds rows on every page by their labels, says which page each is on, and opens the page at the
/// row (ringed); Enter opens the first.
#[gpui_kit::test]
fn search_settings_finds_across_pages(cx: &mut TestAppContext) {
    use mezzotint_app::settings::Category;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    let field = view.read_with(cx, |app, _| app.settings.as_ref().unwrap().search.clone());
    cx.update(|window, cx| field.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("blur");
    frames(cx);
    assert!(!has(cx, "settings-cat-appearance"), "the matches replace the pages");
    let texts: Vec<String> = cx.update(|window, _| {
        gpui_kit::base::test_support::texts(window)
            .iter()
            .map(|t| t.text().to_string())
            .collect()
    });
    assert!(texts.contains(&"Privacy".to_string()), "the page it is on: {texts:?}");
    assert_eq!(
        cx.update(|w, _| w.find("settings-found-0").label().map(str::to_string)),
        Some("Blur thumbnails".to_string())
    );
    click(cx, "settings-found-0");
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.settings_category), Category::Privacy);
    assert!(
        has(cx, "blur-toggle") && has(cx, "settings-cat-privacy"),
        "the page, the pages listed again"
    );
    assert!(
        cx.update(|_, cx| cx.try_global::<mezzotint_app::showme::Anchors>().and_then(|a| a.ring))
            .is_some(),
        "the row ringed"
    );
    // Enter: the first match
    cx.update(|window, cx| field.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("speed");
    frames(cx);
    cx.simulate_keystrokes("enter");
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.settings_category), Category::Viewer);
    // nothing found: said
    cx.update(|window, cx| field.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("zzzz");
    frames(cx);
    assert!(has(cx, "settings-none"));
}

/// Every row Search settings can offer is drawn on its page, under the name it rings, so a match never opens a page
/// without its row.
#[gpui_kit::test]
fn entries_drawn_on_their_page(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, _| app.downloads.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let mut checked = 0;
    for e in mezzotint_app::settings::ENTRIES {
        if !view.read_with(cx, |a, _| a.settings_row_shown(e.only)) {
            continue;
        }
        view.update(cx, |a, cx| a.set_settings_category(e.category, cx));
        frames(cx);
        let placed = cx.update(|_, cx| {
            cx.try_global::<mezzotint_app::showme::Anchors>()
                .and_then(|a| a.placed.get(e.target).copied())
        });
        assert!(
            placed.is_some(),
            "{} ({}) isn't drawn on {:?}",
            e.label,
            e.target,
            e.category
        );
        checked += 1;
    }
    assert!(checked >= 30, "{checked}");
}

/// Search settings finds the Viewer page's Filmstrip and bars and At the last picture (M33), and their Show me names
/// open the Viewer page.
#[test]
fn viewer_rows_found() {
    use mezzotint_app::settings::{Category, category_of, matching};
    for (query, label, target) in [
        ("filmstrip", "Filmstrip and bars", "viewer-bars"),
        ("last picture", "At the last picture", "viewer-wrap"),
    ] {
        let found: Vec<_> = matching(query, |_| true).iter().map(|e| (e.label, e.target)).collect();
        assert_eq!(found, [(label, target)], "{query}");
        assert_eq!(category_of(target), Category::Viewer, "{target}");
    }
}

/// Waits for Connect or Disconnect browsers' write off the UI thread.
fn browsers_written(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    frames(cx);
    assert!(
        !view.read_with(cx, |app, _| app.browsers_writing),
        "the browsers' write never finished"
    );
}

fn toast(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |app, _| app.toast.as_ref().map(|t| t.text.to_string()))
}

/// Settings › Desktop's Browser extension row: Connect browsers writes the host's manifests for the browsers here
/// (in the test's own home folder), says which, and turns into Disconnect browsers, which takes them away.
#[gpui_kit::test]
fn desktop_connect_and_disconnect_browsers(cx: &mut TestAppContext) {
    use mezzotint_app::install::{self, Browser};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let home = d.path().to_path_buf();
    let e = env(&home, &[("DATA_DIR", data.to_str().unwrap())]);
    for b in [Browser::Firefox, Browser::Chrome] {
        std::fs::create_dir_all(b.root(&|k: &str| e(k)).unwrap()).unwrap();
    }
    let (view, cx) = settings(cx, &data, &home);
    view.update(cx, |app, cx| {
        app.open_settings(mezzotint_app::settings::Category::Desktop, cx);
    });
    frames(cx);
    assert!(cx.update(|window, _| window.try_find("disconnect-browsers").is_none()));
    common::settings_into_view(cx, "connect-browsers");
    click(cx, "connect-browsers");
    browsers_written(&view, cx);
    assert_eq!(toast(&view, cx).as_deref(), Some("Connected Firefox and Chrome."));
    assert_eq!(
        view.read_with(cx, |app, _| app.browsers.clone()),
        [Browser::Firefox, Browser::Chrome]
    );
    let manifests = [Browser::Firefox, Browser::Chrome].map(|b| b.manifest_path(&|k: &str| e(k)).unwrap());
    assert!(manifests.iter().all(|p| p.exists()));
    assert!(!Browser::Chromium.root(&|k: &str| e(k)).unwrap().exists());
    assert_eq!(
        install::browsers_connected(&|k: &str| e(k)),
        [Browser::Firefox, Browser::Chrome]
    );
    frames(cx);
    assert!(cx.update(|window, _| window.try_find("connect-browsers").is_none()));
    common::settings_into_view(cx, "disconnect-browsers");
    click(cx, "disconnect-browsers");
    browsers_written(&view, cx);
    assert_eq!(toast(&view, cx).as_deref(), Some("Disconnected."));
    assert!(manifests.iter().all(|p| !p.exists()));
    assert!(view.read_with(cx, |app, _| app.browsers.is_empty()));
    // no browser here at all: it says so
    for b in [Browser::Firefox, Browser::Chrome] {
        std::fs::remove_dir_all(b.root(&|k: &str| e(k)).unwrap()).unwrap();
    }
    frames(cx);
    click(cx, "connect-browsers");
    browsers_written(&view, cx);
    assert_eq!(
        toast(&view, cx).as_deref(),
        Some("No Firefox, Chrome or Chromium found.")
    );
}

/// The Desktop page shows, with the Browser extension row, even where there is no tray and no login item.
#[gpui_kit::test]
fn connect_row_shown_without_tray(cx: &mut TestAppContext) {
    use mezzotint_app::settings::{Category, Only};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let home = d.path().to_path_buf();
    let (view, cx) = settings(cx, &data, &home);
    view.read_with(cx, |app, _| {
        assert!(!app.settings_row_shown(Only::Tray), "the test has no tray");
        assert!(app.settings_category_shown(Category::Desktop));
    });
    view.update(cx, |app, cx| app.open_settings(Category::Desktop, cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |app, _| app.settings_category), Category::Desktop);
    assert!(cx.update(|window, _| window.try_find("connect-browsers").is_some()));
    assert!(cx.update(|window, _| window.try_find("keep-running-switch").is_none()));
    assert!(cx.update(|window, _| window.try_find("learn-browser-extension").is_some()));
}

/// The Browser extension row's line names the browsers connected; Connect's toast names them the same way.
#[test]
fn browser_lines_name_the_browsers() {
    use mezzotint_app::install::Browser::{Chrome, Chromium, Firefox};
    use mezzotint_app::settings::{connected_line, connected_words};
    assert_eq!(connected_line(&[Firefox]), "Firefox can send addresses here.");
    assert_eq!(
        connected_line(&[Firefox, Chrome]),
        "Firefox and Chrome can send addresses here."
    );
    assert_eq!(
        connected_line(&[Firefox, Chrome, Chromium]),
        "Firefox, Chrome and Chromium can send addresses here."
    );
    assert_eq!(connected_line(&[Chromium]), "Chromium can send addresses here.");
    assert_eq!(connected_words(&[Chrome, Chromium]), "Connected Chrome and Chromium.");
    assert_eq!(connected_words(&[]), "No Firefox, Chrome or Chromium found.");
}

/// Settings › Downloads' Pictures saved before: Forget asks in its row, Cancel forgets nothing, and the yes clears it.
#[gpui_kit::test]
fn downloads_forget_saved_before(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = settings(cx, &data, d.path());
    cx.simulate_resize(gpui_kit::size(px(1280.), px(3600.)));
    for _ in 0..50 {
        frames(cx);
        if view.read_with(cx, |app, _| app.downloads.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    click(cx, "settings-cat-downloads");
    frames(cx);
    click(cx, "fetched-forget");
    frames(cx);
    click(cx, "fetched-cancel");
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.toast.is_none()));
    click(cx, "fetched-forget");
    frames(cx);
    click(cx, "fetched-confirm");
    frames(cx);
    assert_eq!(
        view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()))
            .as_deref(),
        Some("Forgot the pictures saved before")
    );
    assert!(has(cx, "fetched-forget"), "the question is gone");
}
