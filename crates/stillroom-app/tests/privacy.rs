//! Privacy on screen: quick-hide, the neutral title and the saved blur choice.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext, WindowAppearance};
use std::path::Path;
use stillroom_app::app::{CLOCK_TICK, Screen, StillroomApp};
use stillroom_app::prefs::{HideKey, Prefs};
use stillroom_app::thumbs::Tile;
use stillroom_core::library::OpenLibrary;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

fn app<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<StillroomApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    (view, cx)
}

fn saved(data: &Path) -> Prefs {
    let lib = OpenLibrary::open(data.to_path_buf(), &|_: &str| None, None).unwrap();
    Prefs::load(&lib)
}

/// Lets the background save finish: until `prefs.json` says `done`.
fn wait_for_prefs(data: &Path, cx: &mut VisualTestContext, done: impl Fn(&Prefs) -> bool) {
    for _ in 0..100 {
        cx.run_until_parked();
        if data.join("stillroom/prefs.json").exists() && done(&saved(data)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("prefs.json never reached the state");
}

fn on_screen(cx: &mut VisualTestContext, id: &'static str, at: usize) -> bool {
    cx.update(|window, _| window.try_find((id, at)).is_some())
}

#[gpui_kit::test]
fn quick_hide_covers_window(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3), ("beta", 2)]);
    let (view, cx) = app(cx, &data, d.path());
    // (screen, an element it shows)
    let screens = [
        (Screen::Galleries, "gallery-card"),
        (Screen::Gallery("alpha".into()), "picture-tile"),
    ];
    for (screen, id) in screens {
        view.update(cx, |app, cx| app.go(screen.clone(), cx));
        frames(cx);
        assert!(on_screen(cx, id, 0), "{screen:?} shows {id}");
        cx.simulate_keystrokes("`");
        frames(cx);
        assert!(view.read_with(cx, |app, _| app.hidden));
        assert!(
            cx.update(|window, _| window.try_find("cover").is_some()),
            "the cover shows"
        );
        assert!(!on_screen(cx, id, 0), "{screen:?}: nothing of it is built");
        cx.simulate_keystrokes("`");
        frames(cx);
        assert!(!view.read_with(cx, |app, _| app.hidden));
        assert!(on_screen(cx, id, 0), "{screen:?} is back");
        assert_eq!(view.read_with(cx, |app, _| app.screen.clone()), screen);
    }
    // the viewer, on its second picture
    cx.update(|window, cx| window.click(("picture-tile", 1usize), cx));
    frames(cx);
    cx.simulate_keystrokes("right");
    frames(cx);
    let viewer = view
        .read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer is open");
    let at = viewer.read_with(cx, |v, _| v.index);
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.hidden));
    assert!(cx.update(|window, _| window.try_find("cover").is_some()));
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden));
    let viewer = view
        .read_with(cx, |app, _| app.viewer.clone())
        .expect("the viewer stayed open");
    assert_eq!(viewer.read_with(cx, |v, _| v.index), at, "same picture");
    // the keyboard is back on it
    cx.simulate_keystrokes("left");
    frames(cx);
    assert_eq!(viewer.read_with(cx, |v, _| v.index), at - 1);
}

#[gpui_kit::test]
fn f9_when_chosen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(data.join("stillroom/prefs.json"), r#"{"hideKey":"F9"}"#).unwrap();
    let (view, cx) = app(cx, &data, d.path());
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden), "` does nothing");
    cx.simulate_keystrokes("f9");
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.hidden));
}

#[gpui_kit::test]
fn changing_the_key_rebinds_it(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    view.update(cx, StillroomApp::cycle_hide_key);
    wait_for_prefs(&data, cx, |p| p.hide_key == HideKey::F9);
    assert_eq!(saved(&data).hide_key, HideKey::F9, "the intermediate state is on disk");
    cx.simulate_keystrokes("`");
    assert!(!view.read_with(cx, |app, _| app.hidden));
    cx.simulate_keystrokes("f9");
    assert!(view.read_with(cx, |app, _| app.hidden));
    cx.simulate_keystrokes("f9");
    // and back again
    view.update(cx, StillroomApp::cycle_hide_key);
    wait_for_prefs(&data, cx, |p| p.hide_key == HideKey::Backquote);
    cx.simulate_keystrokes("`");
    assert!(view.read_with(cx, |app, _| app.hidden));
    // with the newest What's new date, which the first open holds and the first save writes
    let first_run = Prefs {
        whats_new_seen: Some(stillroom_app::help::WHATS_NEW[0].date.into()),
        ..Prefs::default()
    };
    assert_eq!(saved(&data), first_run, "saved as it was set");
}

#[gpui_kit::test]
fn title_is_always_stillroom(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("secret-title", 2)]);
    let (view, cx) = app(cx, &data, d.path());
    view.update(cx, |app, cx| app.go(Screen::Gallery("secret-title".into()), cx));
    frames(cx);
    // the test platform keeps no title of its own, so it must at least not hold the gallery's
    cx.update(|window, _| assert!(!window.window_title().contains("secret")));
    let opened = stillroom_app::app::window_options().titlebar.and_then(|t| t.title);
    assert_eq!(opened.as_deref(), Some("Stillroom"));
    assert_eq!(stillroom_app::privacy::TITLE, "Stillroom");

    // nothing in the crate sets a title but the one constant
    let mut found = 0;
    for path in sources() {
        let text = std::fs::read_to_string(&path).unwrap();
        for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
            assert!(!line.contains("set_window_title("), "{path:?}: {line}");
            if line.contains("title: Some(") {
                found += 1;
                assert!(line.contains("TITLE"), "{path:?}: {line}");
            }
        }
    }
    assert_eq!(found, 1, "the window is opened in one place");
}

#[gpui_kit::test]
fn blur_pref_persists(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("STILLROOM_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    // through the Settings switch, as a person would
    cx.update(|window, cx| window.click("nav-settings", cx));
    cx.update(|window, cx| window.click("settings-cat-privacy", cx));
    frames(cx);
    cx.update(|window, cx| window.click("blur-toggle", cx));
    assert!(view.read_with(cx, |app, _| app.prefs.blur));
    cx.run_until_parked();
    // give the background save its moment
    for _ in 0..50 {
        if data.join("stillroom/prefs.json").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        cx.run_until_parked();
    }
    let key = stillroom_core::key::Key::parse(K1).unwrap();
    let lib = OpenLibrary::open(data.clone(), &|_: &str| None, Some(key)).unwrap();
    assert!(Prefs::load(&lib).blur);
    let raw = std::fs::read(data.join("stillroom/prefs.json")).unwrap();
    assert!(stillroom_core::sealed::is_sealed(&raw), "prefs.json is sealed");
}

#[test]
fn no_recent_documents() {
    for path in sources() {
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("add_recent_document"), "{path:?}");
    }
}

#[gpui_kit::test]
fn quick_hide_with_a_text_field_focused(cx: &mut TestAppContext) {
    // Galleries' search
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    let search = view.read_with(cx, |app, cx| app.galleries.as_ref().unwrap().read(cx).search.clone());
    cx.update(|window, cx| search.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("ab");
    // the backtick is text in a field, as in the reference implementation; F9 is the key that hides from there
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden), "` types in a field");
    assert_eq!(search.read_with(cx, |s, _| s.value().to_string()), "ab`");
    view.update(cx, StillroomApp::cycle_hide_key);
    cx.simulate_keystrokes("f9");
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.hidden));
    assert_eq!(
        search.read_with(cx, |s, _| s.value().to_string()),
        "ab`",
        "the key wasn't typed"
    );
    cx.simulate_keystrokes("f9");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden));
    cx.simulate_input("c");
    assert_eq!(
        search.read_with(cx, |s, _| s.value().to_string()),
        "ab`c",
        "the field has the keyboard again"
    );
    // with the backtick chosen, it still brings the window back from under the cover
    view.update(cx, StillroomApp::cycle_hide_key);
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden), "` uncovers from a field");

    // Key needed's key field
    let d = tempfile::tempdir().unwrap();
    let locked = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = app(cx, &locked, d.path());
    assert!(matches!(
        view.read_with(cx, |a, _| a.screen.clone()),
        Screen::KeyNeeded { .. }
    ));
    let input = view.read_with(cx, |a, _| a.key_input().clone());
    cx.update(|window, cx| input.update(cx, |s, cx| s.focus(window, cx)));
    cx.simulate_input("xy");
    // a locked library has no prefs: the backtick is the key, and in the key field it doesn't hide
    cx.simulate_keystrokes("f9");
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden));
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "xy`", "` typed");
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden));
    cx.simulate_input("z");
    assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "xy`z");
}

#[gpui_kit::test]
fn blur_covers_every_thumbnail(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(data.join("stillroom/prefs.json"), r#"{"blur":true}"#).unwrap();
    let (view, cx) = app(cx, &data, d.path());
    cx.update(|window, _| window.activate_window());
    frames(cx);
    // grids made after blur is on read it
    let galleries = view.read_with(cx, |a, _| a.galleries.clone()).unwrap();
    let cover = |cx: &mut VisualTestContext| galleries.update(cx, |g, cx| g.painted(0, cx));
    assert!(matches!(cover(cx), Some(Tile::Placeholder(_))), "a cover is blurred");
    cx.update(|window, cx| window.hover(("gallery-card", 0usize), cx));
    assert!(matches!(cover(cx), Some(Tile::Ready(_))), "revealed under the pointer");
    cx.deactivate_window();
    assert!(
        matches!(cover(cx), Some(Tile::Placeholder(_))),
        "blurred while another window is in front"
    );
    cx.update(|window, _| window.activate_window());

    // the filmstrip
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    cx.update(|window, cx| window.click(("picture-tile", 0usize), cx));
    frames(cx);
    let viewer = view.read_with(cx, |a, _| a.viewer.clone()).expect("the viewer opened");
    let strip = |cx: &mut VisualTestContext, i| viewer.update(cx, |v, cx| v.strip_painted(i, cx));
    assert!(
        matches!(strip(cx, 1), Tile::Placeholder(_)),
        "a filmstrip tile is blurred"
    );
    cx.update(|window, cx| window.hover(("strip-tile", 1usize), cx));
    assert!(matches!(strip(cx, 1), Tile::Ready(_)), "revealed under the pointer");

    // turning it off shows everything
    view.update(cx, StillroomApp::toggle_blur);
    assert!(matches!(strip(cx, 2), Tile::Ready(_)));
}

#[gpui_kit::test]
fn rapid_toggles_save_the_latest(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    // on, off, on with no time between: the file must end as the app is
    for _ in 0..3 {
        view.update(cx, StillroomApp::toggle_blur);
    }
    wait_for_prefs(&data, cx, |p| p.blur);
    for _ in 0..5 {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(saved(&data).blur);
    assert!(view.read_with(cx, |a, _| a.prefs.blur));
}

/// The cover's clock moves on: while hidden the window redraws every `CLOCK_TICK`, and stops once uncovered.
#[gpui_kit::test]
fn cover_clock_keeps_time(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    let redraws = std::rc::Rc::new(std::cell::Cell::new(0));
    let r = redraws.clone();
    cx.update(|_, cx| cx.observe(&view, move |_, _| r.set(r.get() + 1)).detach());
    view.update(cx, StillroomApp::toggle_hidden);
    cx.run_until_parked();
    let at = redraws.get();
    cx.executor().advance_clock(CLOCK_TICK);
    cx.run_until_parked();
    assert!(redraws.get() > at, "the clock redrew");
    let at = redraws.get();
    cx.executor().advance_clock(CLOCK_TICK);
    cx.run_until_parked();
    assert!(redraws.get() > at, "and keeps redrawing");
    view.update(cx, StillroomApp::toggle_hidden);
    cx.run_until_parked();
    let at = redraws.get();
    cx.executor().advance_clock(CLOCK_TICK * 3);
    cx.run_until_parked();
    assert_eq!(redraws.get(), at, "no clock once the cover is down");
}

fn is_dark(cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| gpui_kit::component::ActiveTheme::theme(cx).is_dark())
}

/// Under the cover a system appearance change re-themes the cover alone: nothing of the library is built meanwhile,
/// and coming back restores the screen in the new theme.
#[gpui_kit::test]
fn cover_rethemes_under_appearance_change(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = app(cx, &data, d.path());
    assert!(on_screen(cx, "gallery-card", 0));
    assert!(!is_dark(cx), "the theme is System, and the test window starts light");
    cx.simulate_keystrokes("`");
    frames(cx);
    view.update(cx, |app, cx| app.system_appearance(WindowAppearance::Dark, cx));
    frames(cx);
    assert!(is_dark(cx), "the cover follows the system");
    assert!(cx.update(|window, _| window.try_find("cover").is_some()));
    assert!(!on_screen(cx, "gallery-card", 0), "nothing behind the cover is drawn");
    assert!(
        cx.update(|window, _| window.try_find("sidebar").is_none()),
        "not even the sidebar"
    );
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(on_screen(cx, "gallery-card", 0), "the screen comes back");
    assert!(is_dark(cx));
}

#[gpui_kit::test]
fn title_stays_stillroom_after_settings(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("secret-title", 2)]);
    let (view, cx) = app(cx, &data, d.path());
    // the test platform shows a title only once something sets one, and only `Stillroom` may ever be set
    let neutral = |cx: &mut VisualTestContext| cx.window_title().is_none_or(|t| t == "Stillroom");
    assert!(neutral(cx));
    cx.update(|window, cx| window.click("nav-settings", cx));
    frames(cx);
    // each page's controls after a click on its category, then the sidebar's Privacy popover
    let clicks = [
        "settings-theme-dark",
        "settings-theme-light",
        "settings-theme-system",
        "accent-teal",
        "settings-text-size-large",
        "settings-cat-browsing",
        "settings-density-compact",
        "settings-thumb-size-large",
        "settings-cat-privacy",
        "blur-toggle",
        "hide-key-f9",
        "settings-cat-viewer",
        "settings-speed",
        "settings-loop",
        "privacy",
        "blur-toggle-quick",
    ];
    for id in clicks {
        cx.update(|window, cx| window.click(id, cx));
        frames(cx);
        assert!(neutral(cx), "after {id}: {:?}", cx.window_title());
    }
    // the selects: font, order and transition, through the setters their menus call
    view.update(cx, |app, cx| {
        let look = stillroom_app::look::Look {
            font: Some("secret-title".into()),
            ..app.prefs.appearance.clone()
        };
        app.set_look(look, cx);
        let order = stillroom_app::slideshow::Order::Shuffle;
        let transition = stillroom_app::slideshow::Transition::None;
        app.set_slide_prefs(
            stillroom_app::slideshow::SlidePrefs {
                order,
                transition,
                ..app.prefs.viewer
            },
            cx,
        );
    });
    frames(cx);
    assert!(neutral(cx), "after the selects: {:?}", cx.window_title());
}

#[gpui_kit::test]
fn hide_now_hides(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    cx.update(|window, cx| window.click("hide-now", cx));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.hidden));
    assert!(cx.update(|window, _| window.try_find("cover").is_some()));
    // the key still brings the window back
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden));
}

#[gpui_kit::test]
fn blur_quick_toggle(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    // in the Privacy popover, named from the action table; whether it is on is the switch's state
    let state = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let b = window.find("blur-toggle-quick");
            (b.label().map(str::to_string), b.checked())
        })
    };
    cx.update(|window, cx| window.click("privacy", cx));
    frames(cx);
    assert_eq!(state(cx), (Some("Blur thumbnails".into()), Some(false)));
    for on in [true, false] {
        cx.update(|window, cx| window.click("blur-toggle-quick", cx));
        frames(cx);
        assert_eq!(view.read_with(cx, |app, _| app.prefs.blur), on);
        assert_eq!(state(cx), (Some("Blur thumbnails".into()), Some(on)));
    }
    wait_for_prefs(&data, cx, |p| !p.blur);
}

/// Whether a select's menu is open on screen.
fn menu_open(cx: &mut VisualTestContext) -> bool {
    use gpui_kit::test::TestQueryExt as _;
    cx.update(|window, _| window.elements().iter().any(|e| e.expanded() == Some(true)))
}

/// On Settings with a select's menu open, both the quick-hide key and Hide now raise the cover, and nothing of
/// Settings is drawn under it.
#[gpui_kit::test]
fn hide_over_settings_with_a_menu_open(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    // tall enough for the Slideshow rows below Appearance's
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(1400.)));
    cx.update(|window, cx| window.click("nav-settings", cx));
    cx.update(|window, cx| window.click("settings-cat-viewer", cx));
    frames(cx);
    // the menu may still be open from before the cover: a click then would close it
    let open_menu = |cx: &mut VisualTestContext| {
        if !menu_open(cx) {
            common::settings_into_view(cx, "settings-order");
            cx.update(|window, cx| window.click("settings-order", cx));
            frames(cx);
        }
        assert!(menu_open(cx), "the order menu is open");
    };
    let covered = |cx: &mut VisualTestContext, how: &str| {
        frames(cx);
        assert!(view.read_with(cx, |app, _| app.hidden), "{how} hides");
        cx.update(|window, _| {
            assert!(window.try_find("cover").is_some(), "the cover shows");
            assert!(
                window.try_find("blur-toggle").is_none(),
                "Settings isn't drawn under it"
            );
        });
    };
    open_menu(cx);
    cx.simulate_keystrokes("`");
    covered(cx, "the key");
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden));
    assert_eq!(view.read_with(cx, |app, _| app.screen.clone()), Screen::Settings);
    open_menu(cx);
    cx.update(|window, cx| window.click("hide-now", cx));
    covered(cx, "Hide now");
}

/// A select's menu left open when the cover goes up is closed when it comes down: nothing pops back over the screen.
#[gpui_kit::test]
fn menu_closes_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    // the keys reach only a window in front
    cx.update(|window, _| window.activate_window());
    // tall enough for the Slideshow rows below Appearance's
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(1400.)));
    cx.update(|window, cx| window.click("nav-settings", cx));
    cx.update(|window, cx| window.click("settings-cat-viewer", cx));
    frames(cx);
    common::settings_into_view(cx, "settings-order");
    cx.update(|window, cx| window.click("settings-order", cx));
    frames(cx);
    assert!(menu_open(cx), "the order menu is open");
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.hidden));
    cx.simulate_keystrokes("`");
    frames(cx);
    assert!(!view.read_with(cx, |app, _| app.hidden));
    assert!(!menu_open(cx), "the menu closed with the cover");
}

/// A blurred tile under the pointer while another window is in front shows only its placeholder: hovering never
/// reveals on its own.
#[gpui_kit::test]
fn inactive_hover_never_reveals(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 3)]);
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(data.join("stillroom/prefs.json"), r#"{"blur":true}"#).unwrap();
    let (view, cx) = app(cx, &data, d.path());
    cx.update(|window, _| window.activate_window());
    view.update(cx, |app, cx| app.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    let tile = |cx: &mut VisualTestContext| grid.update(cx, |g, cx| g.painted(0, cx));
    let hover = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.hover(("picture-tile", 0usize), cx);
            window.render_frame(cx);
        });
    };
    // the thumbnail is made first, so a placeholder below is blur, not a thumbnail still on its way
    hover(cx);
    frames(cx);
    hover(cx);
    assert!(
        matches!(tile(cx), Tile::Ready(_)),
        "revealed under the pointer while in front"
    );
    cx.update(|window, cx| {
        window.hover(("picture-tile", 1usize), cx);
        window.render_frame(cx);
    });
    cx.deactivate_window();
    frames(cx);
    hover(cx);
    assert!(
        matches!(tile(cx), Tile::Placeholder(_)),
        "hovered with the window inactive: only the placeholder"
    );
}

/// A keyed library opened with `STILLROOM_KEY`.
fn keyed<'a>(cx: &'a mut TestAppContext, home: &Path) -> (Entity<StillroomApp>, &'a mut VisualTestContext) {
    let data = library(home, Some(K1), &[("secret-title", 2)]);
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("STILLROOM_KEY", K1)];
    let (view, cx) = start(cx, env(home, &vars));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some()));
    (view, cx)
}

fn lock(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) {
    view.update_in(cx, |app, _, cx| {
        app.lock(cx);
    });
    frames(cx);
}

/// Under quick-hide's cover a lock happens unseen: the cover stays, and lowering it shows the Locked screen.
#[gpui_kit::test]
fn lock_under_cover(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = keyed(cx, d.path());
    view.update(cx, StillroomApp::toggle_hidden);
    frames(cx);
    lock(&view, cx);
    assert!(view.read_with(cx, |app, _| app.hidden && app.library.is_none()));
    cx.update(|window, _| {
        assert!(window.try_find("cover").is_some(), "the cover stays");
        assert!(
            window.try_find("unlock-typed").is_none(),
            "nothing of the Locked screen shows"
        );
    });
    cx.simulate_keystrokes("`");
    frames(cx);
    cx.update(|window, _| {
        assert!(window.try_find("cover").is_none());
        assert!(window.try_find("unlock-typed").is_some(), "lowered: the Locked screen");
    });
}

#[gpui_kit::test]
fn window_title_stays_locked(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = keyed(cx, d.path());
    let neutral = |cx: &mut VisualTestContext| cx.window_title().is_none_or(|t| t == stillroom_app::privacy::TITLE);
    assert!(neutral(cx));
    lock(&view, cx);
    assert!(neutral(cx), "locked: {:?}", cx.window_title());
    view.update_in(cx, |app, window, cx| {
        app.key_input().update(cx, |i, cx| i.set_value(K1, window, cx));
        app.unlock(window, cx);
    });
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some()), "unlocked");
    assert!(neutral(cx), "unlocked: {:?}", cx.window_title());
}

/// Hide from screen sharing: its row only where the system lets an app ask (macOS), the setting saved with the
/// library's prefs and read back.
#[gpui_kit::test]
fn sharing_setting_saved(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = app(cx, &data, d.path());
    assert!(
        !view.read_with(cx, |app, _| app.prefs.privacy.hide_from_sharing),
        "off at first"
    );
    view.update(cx, |app, cx| {
        app.open_settings(stillroom_app::settings::Category::Privacy, cx);
    });
    frames(cx);
    let drawn = cx.update(|window, _| window.try_find("hide-sharing-toggle").is_some());
    let os_draws = [("macos", true), ("linux", false), ("windows", false)];
    let here = os_draws
        .iter()
        .find(|(os, _)| *os == std::env::consts::OS)
        .map(|&(_, d)| d);
    assert_eq!(Some(drawn), here, "the row on {}", std::env::consts::OS);
    assert_eq!(drawn, stillroom_app::sharing::AVAILABLE);
    view.update(cx, |app, cx| app.set_hide_sharing(true, cx));
    wait_for_prefs(&data, cx, |p| p.privacy.hide_from_sharing);
    let raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.join("stillroom/prefs.json")).unwrap()).unwrap();
    assert_eq!(raw["privacy"]["hideFromSharing"], true);
}

/// Every `.rs` file under `src/`, its folders (`qa/`) too.
fn sources() -> Vec<std::path::PathBuf> {
    let mut dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    let mut files = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    files
}
