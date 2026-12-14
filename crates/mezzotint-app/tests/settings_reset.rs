//! Settings' **Reset to defaults**: each page with it goes back to what a new library shows, through the rows' own
//! setters (the engine, start at login's file, the indexer follow), greyed while the page is at its defaults, and the
//! toast's Undo or Ctrl+Z puts back exactly the values it replaced.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Context, Entity, TestAppContext, VisualTestContext, px};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::background::DesktopPrefs;
use mezzotint_app::customise::{Place, SidebarPrefs, StartScreen};
use mezzotint_app::gestures::{DoubleClick, GesturePrefs, Wheel};
use mezzotint_app::grid_layout::Layout;
use mezzotint_app::look::{Accent, Density, Look, TextSize, ThemePref, ThumbSize, Zoom};
use mezzotint_app::prefs::{DownloadPrefs, HideKey, Prefs};
use mezzotint_app::settings::Category;
use mezzotint_app::slideshow::{Bars, OpensAt, Order, SlidePrefs, Transition};
use mezzotint_core::download::own_prefs::Smallest;
use mezzotint_core::download::settings::RetryMode;
use mezzotint_core::looks::faces::Style;
use std::path::Path;
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;

type State = (Prefs, DesktopPrefs, bool);

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

#[cfg(target_os = "linux")]
fn until(cx: &mut VisualTestContext, what: &str, f: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !f(cx) {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn state(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> State {
    view.read_with(cx, |a, _| (a.prefs.clone(), a.desktop, a.start_at_login))
}

fn reset_disabled(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.find("settings-reset").disabled() == Some(true))
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| window.click(id, cx));
    frames(cx);
}

/// A plain library open on Settings with its engine running, in a window tall enough for the longest page.
fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    cx.simulate_resize(gpui_kit::size(px(1280.), px(4000.)));
    for _ in 0..100 {
        frames(cx);
        if view.read_with(cx, |a, _| a.downloads.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    view.update(cx, |a, cx| a.go(Screen::Settings, cx));
    frames(cx);
    (view, cx)
}

type Change = fn(&mut MezzotintApp, &mut Context<MezzotintApp>);

/// Every value on each page off its default, through the rows' own setters.
#[allow(clippy::too_many_lines)] // one page's changes after another
fn changes() -> Vec<(Category, Change)> {
    let mut list: Vec<(Category, Change)> = vec![
        (Category::Appearance, |a, cx| {
            let look = Look {
                theme: ThemePref::Dark,
                accent: Accent::Teal,
                accent_custom: Some("#336699".into()),
                text_size: TextSize::Large,
                font: Some("DejaVu Sans".into()),
                theme_id: Some(mezzotint_app::themes::BUILTIN[0].id.clone()),
                zoom: Zoom::percent(120),
                ..a.prefs.appearance.clone()
            };
            a.set_look(look, cx);
        }),
        (Category::Browsing, |a, cx| {
            let look = Look {
                density: Density::Compact,
                thumb_size: ThumbSize::Large,
                layout: Layout::Justified,
                ..a.prefs.appearance.clone()
            };
            a.set_look(look, cx);
        }),
        (Category::Viewer, |a, cx| {
            a.set_slide_prefs(
                SlidePrefs {
                    interval: 1000,
                    transition: Transition::None,
                    loop_on: false,
                    order: Order::Shuffle,
                    wrap: true,
                    bars: Bars::Stay,
                    opens_at: OpensAt::Actual,
                    keep_zoom: true,
                    move_on: true,
                },
                cx,
            );
            a.set_gestures(
                GesturePrefs {
                    wheel: Wheel::Turn,
                    double_click: DoubleClick::FullScreen,
                    swipe: false,
                },
                cx,
            );
        }),
        (Category::Privacy, |a, cx| {
            a.set_blur(true, cx);
            a.set_hide_key(HideKey::F9, cx);
            a.set_face_style(Style::Pixelate, cx);
        }),
        (Category::Downloads, |a, cx| {
            a.set_download_prefs(
                DownloadPrefs {
                    max_kbps: Some(64),
                    hours: Some([9, 17]),
                    pause_all: false,
                    pages_per_minute: Some(30),
                    pictures_per_minute: Some(120),
                    smallest: Smallest {
                        long_side: Some(1920),
                        width: Some(800),
                        height: None,
                    },
                    galleries_at_once: Some(2),
                    galleries_per_site: Some(1),
                    slow_down: true,
                    webp: true,
                    strip_exif: true,
                    skip_similar: Some(3),
                    max_video_mb: Some(64),
                    min_free_gb: Some(5),
                    ask_pictures: Some(100),
                    ask_mb: Some(500),
                    retry_mode: Some(RetryMode::Always),
                    retry_hours: Some([2, 6]),
                    retry_every_min: Some(30),
                    retry_tries: Some(5),
                    skip_words: vec!["draft".into()],
                    only_words: vec!["final".into()],
                },
                cx,
            );
            // not a row on this page: a reset leaves it
            a.set_pause_everything(true, cx);
        }),
        (Category::Looks, |a, cx| {
            a.set_looks(true, cx);
        }),
        (Category::Customise, |a, cx| {
            let mut t = a.prefs.toolbars.clone();
            t.set(
                Place::Galleries,
                Some(vec![mezzotint_app::customise::defaults(Place::Galleries)[0].into()]),
            );
            a.set_toolbars(t, cx);
            a.set_sidebar(
                SidebarPrefs {
                    width_rem: 18.,
                    order: vec!["nav.trash".into()],
                    hidden: vec!["nav.import".into()],
                    collapsed: vec!["collections".into()],
                    folded: false,
                    grown: a.prefs.sidebar.grown.clone(),
                },
                cx,
            );
            a.set_start_screen(StartScreen::Starred, cx);
        }),
    ];
    // a panel showing the tray (given below) and an autostart folder to write in
    if cfg!(target_os = "linux") {
        list.push((Category::Desktop, |a, cx| {
            a.set_desktop(
                DesktopPrefs {
                    keep_running: false,
                    plain_tray_icon: true,
                },
                cx,
            );
            a.set_start_at_login(true, cx);
        }));
    }
    list
}

/// Each page: greyed at a new library's values, then with every value changed a reset brings back exactly those
/// values (Pause everything, not on the page, stays) and greys the button; the toast's Undo and Ctrl+Z each put the
/// changed values back.
#[gpui_kit::test]
fn each_page_resets_to_a_new_librarys_values_and_undoes(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    // the plain-words model's files, which Search by look's reset keeps
    let model = data.join("mezzotint").join(mezzotint_core::looks::model::DIR);
    std::fs::create_dir_all(&model).unwrap();
    std::fs::write(model.join("kept.bin"), b"model").unwrap();
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |app, cx| {
        let (tray, rx) = mezzotint_app::tray::Tray::to_channel(&app.tray_state(cx), true);
        std::mem::forget(rx);
        app.set_tray(tray, cx);
    });
    frames(cx);
    let fresh = state(&view, cx);
    let undo_key = if cfg!(target_os = "macos") { "cmd-z" } else { "ctrl-z" };
    for (page, change) in changes() {
        view.update(cx, |a, cx| a.set_settings_category(page, cx));
        frames(cx);
        assert!(reset_disabled(cx), "{page:?}: at its defaults, greyed");
        view.update(cx, change);
        frames(cx);
        let changed = state(&view, cx);
        assert_ne!(changed, fresh, "{page:?}: the change took");
        assert!(!reset_disabled(cx), "{page:?}");
        let mut want = fresh.clone();
        want.0.downloads.pause_all = changed.0.downloads.pause_all;
        let engine = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
        if page == Category::Downloads {
            assert_eq!(engine.rate(), 64 * 1024);
        }

        click(cx, "settings-reset");
        assert_eq!(state(&view, cx), want, "{page:?}: a new library's values");
        assert!(reset_disabled(cx), "{page:?}: greyed after");
        let said = view.read_with(cx, |a, _| a.toast.as_ref().map(|t| t.text.to_string()));
        assert_eq!(said, Some(format!("{} is back to its defaults", page.label())));
        match page {
            Category::Downloads => assert_eq!(engine.rate(), 0, "the engine has no limit again"),
            Category::Looks => {
                assert!(view.read_with(cx, |a, _| a.looks.is_none()), "the indexer stopped");
                assert!(model.join("kept.bin").exists(), "the model stays on disk");
            }
            _ => {}
        }

        click(cx, "toast-undo");
        assert_eq!(state(&view, cx), changed, "{page:?}: Undo puts it back");
        assert!(view.read_with(cx, |a, _| a.toast.is_none()));
        if page == Category::Downloads {
            assert_eq!(engine.rate(), 64 * 1024, "and the engine has it again");
        }

        click(cx, "settings-reset");
        assert_eq!(state(&view, cx), want);
        cx.simulate_keystrokes(undo_key);
        frames(cx);
        assert_eq!(
            state(&view, cx),
            changed,
            "{page:?}: Ctrl+Z puts it back while the toast shows"
        );

        click(cx, "settings-reset");
        view.update(cx, |a, cx| a.set_pause_everything(false, cx));
        frames(cx);
        assert_eq!(state(&view, cx), fresh, "{page:?}: ready for the next page");
    }
}

/// Undo after a reset restores only the page's values: a change made on another page meanwhile stays.
#[gpui_kit::test]
fn undo_puts_back_only_the_page(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| {
        a.set_settings_category(Category::Privacy, cx);
        a.set_blur(true, cx);
    });
    frames(cx);
    click(cx, "settings-reset");
    assert!(!view.read_with(cx, |a, _| a.prefs.blur));
    view.update(cx, |a, cx| {
        a.set_slide_prefs(
            SlidePrefs {
                loop_on: false,
                ..a.prefs.viewer
            },
            cx,
        );
    });
    click(cx, "toast-undo");
    view.read_with(cx, |a, _| {
        assert!(a.prefs.blur, "Privacy's back");
        assert!(!a.prefs.viewer.loop_on, "the Viewer's change stays");
    });
}

/// The page's own controls (the speed limit's field, the slider) show the reset values, and Undo's.
#[gpui_kit::test]
fn controls_show_the_reset(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    view.update(cx, |a, cx| {
        a.set_settings_category(Category::Downloads, cx);
        a.change_downloads(|d| d.max_kbps = Some(64), cx);
    });
    frames(cx);
    // made when Settings opened, from the prefs then; the reset makes them again
    view.update(cx, |a, _| a.settings = None);
    frames(cx);
    let typed = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.read_with(cx, |a, cx| {
            a.settings.as_ref().unwrap().speed_limit.read(cx).value().to_string()
        })
    };
    assert_eq!(typed(&view, cx), "64");
    click(cx, "settings-reset");
    assert_eq!(typed(&view, cx), "");
    click(cx, "toast-undo");
    assert_eq!(typed(&view, cx), "64");
}

/// Desktop's reset turns start at login off through its own path: our file goes, a file without our mark stays.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn desktop_reset_removes_only_our_login_file(cx: &mut TestAppContext) {
    use mezzotint_app::background::{login_item, starts_at_login};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let home = d.path().to_path_buf();
    let env = move |k: &str| match k {
        "HOME" => Some(home.to_str().unwrap().to_string()),
        "XDG_CONFIG_HOME" => Some(home.join("config").to_str().unwrap().to_string()),
        _ => None,
    };
    view.update(cx, |a, cx| {
        a.set_settings_category(Category::Desktop, cx);
        a.set_start_at_login(true, cx);
    });
    until(cx, "our autostart entry written", |_| starts_at_login(&env));
    frames(cx);
    click(cx, "settings-reset");
    until(cx, "our autostart entry removed", |_| !starts_at_login(&env));
    assert!(!view.read_with(cx, |a, _| a.start_at_login));

    view.update(cx, |a, cx| a.set_start_at_login(true, cx));
    until(cx, "written again", |cx| {
        starts_at_login(&env) && view.read_with(cx, |a, _| !a.desktop_writing())
    });
    // someone else's file in its place since
    let path = login_item(&env).unwrap();
    std::fs::write(&path, "[Desktop Entry]\nExec=other\n").unwrap();
    frames(cx);
    click(cx, "settings-reset");
    until(cx, "the write settles", |cx| {
        view.read_with(cx, |a, _| !a.desktop_writing())
    });
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[Desktop Entry]\nExec=other\n",
        "never ours to remove"
    );
}
