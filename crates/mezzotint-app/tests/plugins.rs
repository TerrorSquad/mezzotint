//! The Plugins screen and the install card (M24 Task 7, ADR 0023): the installed plugins listed by name, a picked
//! file shown with nothing ticked and the unsigned warning, grants and revokes saved, Remove asking first, and a
//! damaged plugin shown so and never run.
#![allow(clippy::unwrap_used)]
#![cfg(feature = "plugins")]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::plugins::Permission;
use mezzotint_app::plugins::grants::{self, Installed};
use mezzotint_app::plugins::host::{HostError, On, Run};
use mezzotint_app::plugins_screen::PluginsView;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            begin_frame(window);
            window.render_frame(cx);
        });
        cx.run_until_parked();
    }
}

fn click(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    frames(cx);
}

fn drawn(cx: &mut VisualTestContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
}

fn painted(cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|window, cx| {
        begin_frame(window);
        window.render_frame(cx);
        texts(window).iter().map(|t| t.text().to_string()).collect()
    })
}

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../mezzotint-plugins/tests/fixtures/sample.wasm")
}

fn open<'a>(cx: &'a mut TestAppContext, data: &Path, home: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, &[("DATA_DIR", data.to_str().unwrap())]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

/// Installs the sample through the library's host, with `granted`.
fn install(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, granted: &[Permission]) {
    let granted: BTreeSet<Permission> = granted.iter().copied().collect();
    view.update(cx, |app, _| {
        let host = app.plugin_host().unwrap();
        let bytes = std::fs::read(sample()).unwrap();
        grants::install(host.runtime(), bytes)
            .unwrap()
            .commit(host.library(), &granted, false)
            .unwrap();
    });
}

fn installed(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Installed {
    view.update(cx, |app, _| {
        Installed::read(app.plugin_host().unwrap().library()).unwrap()
    })
}

/// The Plugins screen, from the palette's action, its list read.
fn plugins(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<PluginsView> {
    cx.update(|window, cx| {
        window.dispatch_action(Box::new(mezzotint_app::actions::OpenPlugins), cx);
    });
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Plugins);
    let screen = view.read_with(cx, |a, _| a.plugins.clone()).unwrap();
    for _ in 0..50 {
        frames(cx);
        if screen.read_with(cx, |v, _| v.installed.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    screen
}

/// Waits until `done` says the screen's background work landed.
fn until(cx: &mut VisualTestContext, screen: &Entity<PluginsView>, done: impl Fn(&PluginsView) -> bool) {
    for _ in 0..100 {
        frames(cx);
        if screen.read_with(cx, |v, _| done(v)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("the screen's work didn't land");
}

#[gpui_kit::test]
fn plugins_screen_lists_installed(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let screen = plugins(&view, cx);
    assert!(
        painted(cx).iter().any(|t| t.starts_with("No plugins yet")),
        "empty at first"
    );
    assert!(drawn(cx, "plugins-install"), "Install from file… is on the toolbar");
    install(&view, cx, &[]);
    screen.update(cx, PluginsView::read);
    until(cx, &screen, |v| v.row("sample").is_some());
    let text = painted(cx);
    assert!(text.iter().any(|t| t == "Sample"), "listed by its name: {text:?}");
    assert!(text.iter().any(|t| t.starts_with("Version 0.1.0")));
    // the switch turns it off and on
    click(cx, ("plugin-on", 0usize));
    until(cx, &screen, |v| v.row("sample").is_some_and(|r| !r.plugin.on));
    assert!(!installed(&view, cx).get("sample").unwrap().on);
}

#[gpui_kit::test]
fn install_dialog_grants_nothing_by_default(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let screen = plugins(&view, cx);
    click(cx, "plugins-install");
    cx.simulate_path_prompt_response(|_| Some(vec![sample()]));
    until(cx, &screen, |v| v.installing.is_some());
    assert!(drawn(cx, "plugin-install"), "the card shows");
    assert!(drawn(cx, "plugin-unsigned"), "with the unsigned warning");
    let asked = screen.read_with(cx, |v, _| {
        let i = v.installing.as_ref().unwrap();
        assert!(i.ticked.is_empty(), "nothing ticked");
        assert!(!i.update);
        i.pending.manifest().permissions.len()
    });
    assert_eq!(asked, 8);
    for n in 0..asked {
        assert!(drawn(cx, ("plugin-ask", n)), "each asked permission has its box");
    }
    assert!(
        installed(&view, cx).plugins.is_empty(),
        "nothing written before Install"
    );
    click(cx, "plugin-install-confirm");
    until(cx, &screen, |v| v.row("sample").is_some());
    let p = installed(&view, cx).get("sample").unwrap().clone();
    assert!(p.granted.is_empty(), "installed with nothing granted");
    assert_eq!(p.asked.len(), 8);

    // a file that isn't a plugin: said so, nothing written
    let junk = d.path().join("junk.wasm");
    std::fs::write(&junk, b"not a plugin").unwrap();
    screen.update(cx, |v, cx| v.check_file(junk, cx));
    until(cx, &screen, |v| v.problem.is_some());
    assert!(screen.read_with(cx, |v, _| v.installing.is_none()));
}

#[gpui_kit::test]
fn install_dialog_ticks_are_what_is_granted(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let screen = plugins(&view, cx);
    screen.update(cx, |v, cx| v.check_file(sample(), cx));
    until(cx, &screen, |v| v.installing.is_some());
    click(cx, ("plugin-ask", 0usize));
    let first = screen.read_with(cx, |v, _| {
        let i = v.installing.as_ref().unwrap();
        *i.pending.manifest().permissions.iter().next().unwrap()
    });
    assert!(screen.read_with(cx, |v, _| v.installing.as_ref().unwrap().ticked.contains(&first)));
    click(cx, "plugin-install-confirm");
    until(cx, &screen, |v| v.row("sample").is_some());
    assert_eq!(
        installed(&view, cx).get("sample").unwrap().granted,
        [first].into_iter().collect()
    );
}

#[gpui_kit::test]
fn grant_and_revoke_saved(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, &[]);
    let screen = plugins(&view, cx);
    until(cx, &screen, |v| v.row("sample").is_some());
    click(cx, ("plugin-row", 0usize));
    let first = *installed(&view, cx).get("sample").unwrap().asked.iter().next().unwrap();
    assert!(drawn(cx, ("plugin-grant", 0usize)), "Grant on the first permission");
    click(cx, ("plugin-grant", 0usize));
    until(cx, &screen, |v| {
        v.row("sample").is_some_and(|r| r.plugin.granted.contains(&first))
    });
    assert!(
        installed(&view, cx).get("sample").unwrap().granted.contains(&first),
        "saved"
    );
    assert!(drawn(cx, ("plugin-revoke", 0usize)), "now Revoke");
    click(cx, ("plugin-revoke", 0usize));
    until(cx, &screen, |v| {
        v.row("sample").is_some_and(|r| r.plugin.granted.is_empty())
    });
    assert!(
        installed(&view, cx).get("sample").unwrap().granted.is_empty(),
        "taken back"
    );
}

#[gpui_kit::test]
fn remove_confirms(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    // the sample's detail (eight permissions, a host, its sites and formats) runs past the default window
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2400.)));
    install(&view, cx, &[Permission::LibraryRead]);
    let screen = plugins(&view, cx);
    until(cx, &screen, |v| v.row("sample").is_some());
    click(cx, ("plugin-row", 0usize));
    click(cx, ("plugin-remove", 0usize));
    assert!(drawn(cx, "plugin-remove-confirm"), "it asks first");
    assert!(installed(&view, cx).get("sample").is_some(), "still there");
    click(cx, "plugin-remove-cancel");
    assert!(installed(&view, cx).get("sample").is_some());
    click(cx, ("plugin-remove", 0usize));
    click(cx, "plugin-remove-confirm");
    until(cx, &screen, |v| v.row("sample").is_none());
    assert!(installed(&view, cx).plugins.is_empty(), "removed");
    assert!(!data.join("mezzotint/plugins/sample.wasm").exists());
}

#[gpui_kit::test]
fn damaged_plugin_not_runnable(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    install(
        &view,
        cx,
        &[
            Permission::LibraryRead,
            Permission::LibraryWrite,
            Permission::PicturesRead,
        ],
    );
    std::fs::write(data.join("mezzotint/plugins/sample.wasm"), b"changed on disk").unwrap();
    let screen = plugins(&view, cx);
    until(cx, &screen, |v| v.row("sample").is_some());
    assert!(screen.read_with(cx, |v, _| v.row("sample").unwrap().damaged()));
    assert!(painted(cx).iter().any(|t| t == "Damaged, reinstall"), "said so");
    let host = view.update(cx, |a, _| a.plugin_host().unwrap());
    let run = Run::Action {
        action: "tag-landscape".into(),
        on: On::Pictures(Vec::new()),
    };
    assert!(matches!(host.call("sample", run), Err(HostError::Damaged)), "never run");
}

#[gpui_kit::test]
fn leaving_lets_go_of_the_screen(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    plugins(&view, cx);
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    assert!(
        view.read_with(cx, |a, _| a.plugins.is_none()),
        "the screen goes when left"
    );
}

/// The registry's plugin rows and Help's topic follow the build: with the plugin host the screen is there, without it
/// no row and a topic that says so (`cargo check --no-default-features` builds the other side).
#[test]
fn plugins_feature_has_its_screen() {
    let ids = [
        "app.plugins",
        "plugins.install",
        "plugins.remove",
        "plugins.toggle",
        "plugins.cancel",
    ];
    for id in ids {
        assert!(mezzotint_app::actions::find(id).is_some(), "{id}");
    }
    let topic = mezzotint_app::help::topic("plugins").unwrap();
    assert_eq!(
        topic.place.map(mezzotint_app::help::Place::screen),
        Some(Screen::Plugins)
    );
}

// ---- Task 8: stopping at lock, cover, panic and narrowing ----

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn misbehave() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../mezzotint-plugins/tests/fixtures/misbehave.wasm")
}

/// Installs `file` through the library's host, with `granted`.
fn install_file(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, file: &Path, granted: &[Permission]) {
    let granted: BTreeSet<Permission> = granted.iter().copied().collect();
    view.update(cx, |app, _| {
        let host = app.plugin_host().unwrap();
        grants::install(host.runtime(), std::fs::read(file).unwrap())
            .unwrap()
            .commit(host.library(), &granted, false)
            .unwrap();
    });
}

/// A keyed library (so it can lock), opened by its key.
fn open_keyed<'a>(cx: &'a mut TestAppContext, d: &Path) -> (Entity<MezzotintApp>, &'a mut VisualTestContext, PathBuf) {
    let data = library(d, Some(K1), &[("alpha", 2)]);
    let (view, cx) = start(
        cx,
        env(d, &[("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)]),
    );
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx, data)
}

fn first_picture(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> (String, String) {
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    // a keyed library names its folders by random ids
    let g = lib.galleries().unwrap()[0].name.clone();
    let f = lib.pictures(&g).unwrap()[0].file.clone();
    (g, f)
}

/// Starts misbehave's Spin forever from the window and waits until it runs in the sandbox.
fn spin(
    view: &Entity<MezzotintApp>,
    cx: &mut VisualTestContext,
) -> std::sync::Arc<mezzotint_app::plugins::host::PluginHost> {
    install_file(view, cx, &misbehave(), &[Permission::UiMenu]);
    let pick = first_picture(view, cx);
    let host = view.update(cx, |app, cx| {
        app.run_plugin(
            "misbehave".into(),
            Run::Action {
                action: "spin".into(),
                on: On::Pictures(vec![pick]),
            },
            "Spin forever".into(),
            None,
            cx,
        );
        app.plugin_host().unwrap()
    });
    for _ in 0..500 {
        cx.run_until_parked();
        if host.runtime().running() == 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(host.runtime().running(), 1, "the call runs");
    assert!(view.read_with(cx, |a, _| a.plugin_run.is_some()), "the banner's run");
    host
}

/// The sandbox let go of the call (it trapped at its next back-edge).
fn ended(host: &mezzotint_app::plugins::host::PluginHost) {
    for _ in 0..500 {
        if host.runtime().running() == 0 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the call never stopped");
}

#[gpui_kit::test]
fn lock_stops_plugin_call(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _data) = open_keyed(cx, d.path());
    let host = spin(&view, cx);
    view.update(cx, mezzotint_app::app::MezzotintApp::lock);
    ended(&host);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.plugin_run.is_none() && a.plugin_host.is_none()));
}

#[gpui_kit::test]
fn lock_lets_go_of_plugin_host(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _data) = open_keyed(cx, d.path());
    let host = spin(&view, cx);
    let weak = std::sync::Arc::downgrade(host.library());
    let weak_host = std::sync::Arc::downgrade(&host);
    drop(host);
    view.update(cx, mezzotint_app::app::MezzotintApp::lock);
    for _ in 0..500 {
        cx.run_until_parked();
        if weak_host.upgrade().is_none() && weak.upgrade().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(weak_host.upgrade().is_none(), "the host is let go");
    let lib = view.read_with(cx, |a, _| a.retiring());
    drop(lib.settle());
    assert!(weak.upgrade().is_none(), "and with it the library");
}

#[gpui_kit::test]
fn cover_stops_plugin_call(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let host = spin(&view, cx);
    view.update(cx, mezzotint_app::app::MezzotintApp::cover);
    ended(&host);
    assert!(view.read_with(cx, |a, _| a.plugin_run.is_none()));
    assert!(!drawn(cx, "plugin-running"), "no banner under the cover");
}

#[gpui_kit::test]
fn panic_stops_plugin_call(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let host = spin(&view, cx);
    // the cover is already up (as the key's own update raises it): the panic's own step still stops the call
    view.update(cx, |a, cx| {
        a.hidden = true;
        a.panic(cx);
    });
    ended(&host);
    assert!(view.read_with(cx, |a, _| a.plugin_run.is_none()));
}

#[gpui_kit::test]
fn narrowing_stops_plugin_call(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let host = spin(&view, cx);
    // Safe mode on narrows the view
    view.update(cx, mezzotint_app::app::MezzotintApp::toggle_safe_mode);
    ended(&host);
    assert!(view.read_with(cx, |a, _| a.plugin_run.is_none()));
}

#[gpui_kit::test]
fn no_call_while_covered(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    install(
        &view,
        cx,
        &[Permission::UiMenu, Permission::LibraryRead, Permission::LibraryWrite],
    );
    let pick = first_picture(&view, cx);
    let host = view.update(cx, |a, _| a.plugin_host().unwrap());
    view.update(cx, mezzotint_app::app::MezzotintApp::cover);
    let run = || Run::Action {
        action: "tag-landscape".into(),
        on: On::Pictures(vec![pick.clone()]),
    };
    view.update(cx, |a, cx| {
        a.run_plugin("sample".into(), run(), "Tag as landscape".into(), None, cx);
    });
    assert!(
        view.read_with(cx, |a, _| a.plugin_run.is_none()),
        "the window doesn't start it"
    );
    assert!(
        matches!(host.call("sample", run()), Err(HostError::Refused(_))),
        "and the host refuses it"
    );
    view.update(cx, mezzotint_app::app::MezzotintApp::toggle_hidden);
    assert!(
        host.call("sample", run()).unwrap().is_some(),
        "runs again once the cover is down"
    );
}

#[gpui_kit::test]
fn stopped_call_applies_nothing(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    install(
        &view,
        cx,
        &[Permission::UiMenu, Permission::LibraryRead, Permission::LibraryWrite],
    );
    let pick = first_picture(&view, cx);
    view.update(cx, |a, cx| {
        a.run_plugin(
            "sample".into(),
            Run::Action {
                action: "tag-landscape".into(),
                on: On::Pictures(vec![pick]),
            },
            "Tag as landscape".into(),
            None,
            cx,
        );
        // Stop before its result lands
        a.stop_plugins();
    });
    for _ in 0..20 {
        frames(cx);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    assert!(lib.picture_tags("alpha").unwrap().is_empty(), "nothing written");
    assert!(view.read_with(cx, |a, _| !a.undo.can_undo()), "nothing to undo");
}

// ---- Task 9: picture actions in the menus, Import from and Export to ----

const ALL: &[Permission] = &[
    Permission::UiMenu,
    Permission::LibraryRead,
    Permission::LibraryWrite,
    Permission::PicturesRead,
    Permission::FilesExport,
];

/// The window's offers read again after an install, and waited for.
fn offers_read(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext, expect: usize) {
    view.update(cx, MezzotintApp::refresh_plugin_offers);
    for _ in 0..200 {
        frames(cx);
        if cx.update(|_, cx| mezzotint_app::plugin_menus::offers(cx).len()) == expect {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the offers never came");
}

fn slot(cx: &mut VisualTestContext, menu: &[&str]) -> Vec<String> {
    cx.update(|_, cx| {
        mezzotint_app::plugin_menus::slot_rows(menu, cx)
            .into_iter()
            .map(|(l, _)| l)
            .collect()
    })
}

/// Waits until the window's plugin run has ended.
fn run_ends(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    for _ in 0..500 {
        // the window looks for the result on the executor's clock
        cx.executor().advance_clock(std::time::Duration::from_millis(60));
        frames(cx);
        if view.read_with(cx, |a, _| a.plugin_run.is_none() && !a.undo.busy) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("the run never ended");
}

#[gpui_kit::test]
fn plugin_actions_in_menus(cx: &mut TestAppContext) {
    use mezzotint_app::actions::{GALLERY_MENU, PICTURE_MENU, VIEWER_MENU};
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    assert!(slot(cx, PICTURE_MENU).is_empty(), "nothing before an install");
    install(&view, cx, ALL);
    offers_read(&view, cx, 1);
    for menu in [PICTURE_MENU, VIEWER_MENU] {
        assert!(menu.contains(&"plugins.actions"));
        assert_eq!(slot(cx, menu), ["Tag as landscape", "Mirror copy"]);
    }
    assert!(GALLERY_MENU.contains(&"plugins.actions"));
    assert_eq!(
        slot(cx, GALLERY_MENU),
        ["Fetch example.org"],
        "the sample's one gallery action"
    );
    // an off plugin offers nothing
    view.update(cx, |a, _| {
        grants::set_on(a.plugin_host().unwrap().library(), "sample", false).unwrap();
    });
    offers_read(&view, cx, 0);
    assert_eq!(slot(cx, PICTURE_MENU), [] as [std::string::String; 0]);
}

#[gpui_kit::test]
fn plugin_actions_absent_without_ui_menu(cx: &mut TestAppContext) {
    use mezzotint_app::actions::PICTURE_MENU;
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, &[Permission::LibraryRead, Permission::LibraryWrite]);
    offers_read(&view, cx, 1);
    assert!(slot(cx, PICTURE_MENU).is_empty(), "no menu rows without ui.menu");
    let palette = cx.update(|_, cx| mezzotint_app::plugin_menus::palette_entries(cx));
    assert!(palette.is_empty(), "nor palette rows");
}

#[gpui_kit::test]
fn plugin_action_in_palette(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, ALL);
    offers_read(&view, cx, 1);
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::Palette), cx));
    frames(cx);
    let texts: Vec<String> = view.read_with(cx, |a, _| {
        a.palette
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .map(mezzotint_app::palette::Entry::text)
            .collect()
    });
    assert!(texts.iter().any(|t| t == "Sample: Tag as landscape"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Sample: Mirror copy"));
    assert!(
        !texts.iter().any(|t| t == "Plugin actions"),
        "the slot itself isn't listed"
    );
}

#[gpui_kit::test]
fn plugin_action_undo(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, ALL);
    offers_read(&view, cx, 1);
    view.update(cx, |a, cx| a.go(Screen::Gallery("alpha".into()), cx));
    frames(cx);
    let pick = first_picture(&view, cx);
    let grid = view.read_with(cx, |a, _| a.pictures.clone()).unwrap();
    grid.update(cx, |g, _| g.selected.only(pick.clone(), 0));
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(mezzotint_app::plugin_menus::RunPluginAction {
                plugin: "sample".into(),
                action: "tag-landscape".into(),
            }),
            cx,
        );
    });
    assert!(view.read_with(cx, |a, _| a.plugin_run.is_some()), "it runs");
    run_ends(&view, cx);
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    let tags = lib.picture_tags("alpha").unwrap();
    assert_eq!(
        tags.get(&pick.1).unwrap(),
        &["landscape".to_string()],
        "only the picked picture"
    );
    assert_eq!(tags.len(), 1);
    assert!(view.read_with(cx, |a, _| a.undo.can_undo()), "one undo step");
    assert!(
        painted(cx)
            .iter()
            .any(|t| t.contains("Tag as landscape") || t.contains("Tagged")),
        "a toast says what it did"
    );
    view.update(cx, MezzotintApp::undo_last);
    run_ends(&view, cx);
    let tags = lib.picture_tags("alpha").unwrap();
    assert!(tags.values().all(Vec::is_empty), "undone: {tags:?}");
}

#[gpui_kit::test]
fn import_from_lists_builtin_and_plugins(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, ALL);
    offers_read(&view, cx, 1);
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::ImportFrom), cx));
    frames(cx);
    assert!(drawn(cx, "import-from"), "the chooser shows");
    assert!(drawn(cx, "import-from-folder"), "with A folder…");
    assert!(drawn(cx, ("import-from", 0usize)), "and the plugin's importer");
    assert!(painted(cx).iter().any(|t| t == "Sample: A list.txt folder"));
    // the importer sees only what is picked: a list.txt folder becomes a gallery, one undo step
    let src = d.path().join("pick");
    std::fs::create_dir(&src).unwrap();
    std::fs::write(src.join("list.txt"), "Imported\na.png\n").unwrap();
    image::RgbImage::from_pixel(10, 6, image::Rgb([9, 99, 199]))
        .save(src.join("a.png"))
        .unwrap();
    click(cx, ("import-from", 0usize));
    cx.simulate_path_prompt_response(|_| Some(vec![src.clone()]));
    frames(cx);
    run_ends(&view, cx);
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    assert!(lib.galleries().unwrap().iter().any(|g| g.title == "Imported"));
    assert!(src.join("a.png").exists(), "the source is left alone");
    assert!(view.read_with(cx, |a, _| a.undo.can_undo()));

    // without plugins granted library.write, only A folder…
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::ImportFrom), cx));
    view.update(cx, |a, _| {
        grants::revoke(a.plugin_host().unwrap().library(), "sample", Permission::LibraryWrite).unwrap();
    });
    offers_read(&view, cx, 1);
    assert!(drawn(cx, "import-from-folder"));
    assert!(!drawn(cx, ("import-from", 0usize)));
}

/// Galleries' More menu lists Import once: Import a folder, or Import from… once a plugin imports.
#[gpui_kit::test]
fn more_lists_one_import(cx: &mut TestAppContext) {
    use gpui_kit::test::TestQueryExt as _;
    fn more_rows(cx: &mut VisualTestContext) -> Vec<String> {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("galleries-more", cx);
        });
        cx.run_until_parked();
        let rows = cx.update(|window, cx| {
            window.render_frame(cx);
            window
                .find_all_by_role(gpui_kit::Role::MenuItem)
                .into_iter()
                .filter_map(|e| e.label().map(str::to_string))
                .collect::<Vec<_>>()
        });
        cx.simulate_keystrokes("escape");
        frames(cx);
        rows
    }
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    let rows = more_rows(cx);
    assert!(rows.iter().any(|r| r == "Import a folder"), "{rows:?}");
    assert!(!rows.iter().any(|r| r == "Import from…"), "{rows:?}");
    install(&view, cx, ALL);
    offers_read(&view, cx, 1);
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    let rows = more_rows(cx);
    assert!(rows.iter().any(|r| r == "Import from…"), "{rows:?}");
    assert!(!rows.iter().any(|r| r == "Import a folder"), "{rows:?}");
}

/// Export to's dialog for the sample's exporter, over `alpha`.
fn export_dialog(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::ExportTo), cx));
    frames(cx);
    assert!(drawn(cx, "export-to-folder"));
    click(cx, ("export-to", 0usize));
    assert!(view.read_with(cx, |a, _| a.export.is_some()), "M18's Export dialog");
    assert!(drawn(cx, "export-dialog"));
}

#[gpui_kit::test]
fn export_to_shows_not_encrypted_warning(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, _data) = open_keyed(cx, d.path());
    install(&view, cx, ALL);
    offers_read(&view, cx, 1);
    export_dialog(&view, cx);
    assert!(drawn(cx, "export-warning"), "the plain-copy warning");
    let dest = d.path().join("out");
    std::fs::create_dir(&dest).unwrap();
    click(cx, "export-choose");
    cx.simulate_path_prompt_response(|_| Some(vec![dest.clone()]));
    frames(cx);
    assert_eq!(
        std::fs::read_dir(&dest).unwrap().count(),
        0,
        "nothing before Export anyway"
    );
    click(cx, "export-confirm");
    run_ends(&view, cx);
    assert!(dest.join("index.html").exists());
}

#[gpui_kit::test]
fn export_plugin_writes_only_picked_folder(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 2)]);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, ALL);
    offers_read(&view, cx, 1);
    let around = d.path().join("around");
    let dest = around.join("out");
    std::fs::create_dir_all(&dest).unwrap();
    export_dialog(&view, cx);
    assert!(!drawn(cx, "export-warning"), "a plain library has no warning");
    click(cx, "export-choose");
    cx.simulate_path_prompt_response(|_| Some(vec![dest.clone()]));
    frames(cx);
    run_ends(&view, cx);
    let mut names: Vec<String> = std::fs::read_dir(&dest)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["g1-1.png", "g1-2.png", "index.html"]);
    assert_eq!(
        std::fs::read_dir(&around).unwrap().count(),
        1,
        "nothing beside the folder"
    );
    assert!(
        view.read_with(cx, |a, _| a.export.is_none() && !a.undo.can_undo()),
        "nothing to undo"
    );
}

#[test]
fn export_refuses_traversal_names() {
    use mezzotint_app::plugins::caps::ExportSink;
    use mezzotint_app::plugins::runtime::Error;
    let d = tempfile::tempdir().unwrap();
    let dest = d.path().join("out");
    std::fs::create_dir(&dest).unwrap();
    let sink = ExportSink::new(dest.clone());
    for bad in ["../x.html", "a/b.html", "a\\b.html", ".hidden", "..", ""] {
        assert_eq!(sink.write(bad, b"x"), Err(Error::Invalid), "{bad:?}");
    }
    assert_eq!(
        std::fs::read_dir(d.path()).unwrap().count(),
        1,
        "nothing beside the folder"
    );
    assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0, "nor in it");
}

#[gpui_kit::test]
fn export_never_overwrites(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, ALL);
    let dest = d.path().join("out");
    std::fs::create_dir(&dest).unwrap();
    std::fs::write(dest.join("index.html"), b"mine").unwrap();
    let host = view.update(cx, |a, _| a.plugin_host().unwrap());
    let run = Run::Export {
        exporter: "index-html".into(),
        galleries: vec!["alpha".into()],
        dest: dest.clone(),
    };
    assert!(
        host.call("sample", run).unwrap().is_none(),
        "an export changes no library file"
    );
    assert_eq!(std::fs::read(dest.join("index.html")).unwrap(), b"mine", "kept");
    assert!(dest.join("index (2).html").exists(), "the export's page beside it");
}

#[gpui_kit::test]
fn export_refuses_folder_inside_library(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, &data, d.path());
    install(&view, cx, ALL);
    offers_read(&view, cx, 1);
    let inside = data.join("images");
    let before = std::fs::read_dir(&inside).unwrap().count();
    // the host refuses it whoever asks
    let host = view.update(cx, |a, _| a.plugin_host().unwrap());
    let run = Run::Export {
        exporter: "index-html".into(),
        galleries: vec!["alpha".into()],
        dest: inside.clone(),
    };
    assert!(matches!(host.call("sample", run), Err(HostError::Destination(_))));
    // and the dialog says so without running it
    export_dialog(&view, cx);
    click(cx, "export-choose");
    cx.simulate_path_prompt_response(|_| Some(vec![inside.clone()]));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.plugin_run.is_none()), "never started");
    assert!(painted(cx).iter().any(|t| t.contains("inside the library")), "said so");
    assert_eq!(std::fs::read_dir(&inside).unwrap().count(), before, "nothing written");
}
