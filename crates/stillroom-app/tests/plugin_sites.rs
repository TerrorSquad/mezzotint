//! The window's side of the `net` permission and site plugins (M25 Task 4, ADR 0025): the install card's **Reach
//! these sites:** ticks, a subset of the hosts granted, a host revoked from the plugin's detail, a plugin's sites in
//! Sites (tagged, switched, assigned and Tested), a health row naming the plugin, and every port let go at a lock.
#![allow(clippy::unwrap_used)]
#![cfg(feature = "plugins")]

use crate::common;

use common::{env, library, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use stillroom_app::app::{Screen, StillroomApp};
use stillroom_app::plugins::Permission;
use stillroom_app::plugins::grants::{self, Installed};
use stillroom_app::plugins_screen::{PluginsView, REACH};
use stillroom_app::sites::SitesSection;
use stillroom_core::download::health::{self, Cause};
use stillroom_core::download::queue::Downloads;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const SAMPLE_SITE: &str = "plugin:sample/albums";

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
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../stillroom-plugins/tests/fixtures/sample.wasm")
}

/// Waits (with frames) until `done` holds.
fn until(cx: &mut VisualTestContext, what: &str, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    for _ in 0..200 {
        frames(cx);
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{what} never happened");
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    home: &Path,
    vars: &[(&str, &str)],
) -> (Entity<StillroomApp>, &'a mut VisualTestContext) {
    let (view, cx) = start(cx, env(home, vars));
    // tall enough that Sites' whole list is drawn
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(4000.)));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    (view, cx)
}

/// Installs the sample with `granted` and `hosts`, then reads the offers again (the ports follow them).
fn install(view: &Entity<StillroomApp>, cx: &mut VisualTestContext, granted: &[Permission], hosts: &[&str]) {
    let granted: BTreeSet<Permission> = granted.iter().copied().collect();
    let hosts: BTreeSet<String> = hosts.iter().map(|h| (*h).to_string()).collect();
    view.update(cx, |app, cx| {
        let host = app.plugin_host().unwrap();
        grants::install(host.runtime(), std::fs::read(sample()).unwrap())
            .unwrap()
            .commit_with_hosts(host.library(), &granted, &hosts, false)
            .unwrap();
        app.refresh_plugin_offers(cx);
    });
    frames(cx);
}

fn installed(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Installed {
    view.update(cx, |app, _| {
        Installed::read(app.plugin_host().unwrap().library()).unwrap()
    })
}

fn plugins(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Entity<PluginsView> {
    cx.update(|window, cx| {
        window.dispatch_action(Box::new(stillroom_app::actions::OpenPlugins), cx);
    });
    frames(cx);
    let screen = view.read_with(cx, |a, _| a.plugins.clone()).unwrap();
    until(cx, "the list read", |cx| {
        screen.read_with(cx, |v, _| v.installed.is_some())
    });
    screen
}

/// The engine, started on Downloads, with the sample's site in its list.
fn engine_with_site(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Arc<Downloads> {
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    until(cx, "the engine started", |cx| {
        view.read_with(cx, |a, _| a.downloads.is_some())
    });
    let engine = view.read_with(cx, |a, _| a.downloads.clone()).unwrap();
    until(cx, "the plugin's site reached the engine", |_| {
        engine.sites().plugins.iter().any(|p| p.id == SAMPLE_SITE)
    });
    engine
}

fn sites(view: &Entity<StillroomApp>, cx: &mut VisualTestContext) -> Entity<SitesSection> {
    let screen = view.read_with(cx, |app, _| app.downloads_view.clone()).unwrap();
    let s = screen.read_with(cx, |v, _| v.sites.clone());
    if !s.read_with(cx, |s, _| s.open) {
        click(cx, "sites-toggle");
    }
    until(cx, "the Sites list read", |cx| {
        s.read_with(cx, |s, _| s.view.as_ref().is_some_and(|v| !v.plugins.is_empty()))
    });
    s
}

/// The install card shows the `net` hosts under **Reach these sites:**, each unticked; ticking one and Install grants
/// it.
#[gpui_kit::test]
fn install_card_lists_hosts(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &[("DATA_DIR", data.to_str().unwrap())]);
    let screen = plugins(&view, cx);
    screen.update(cx, |v, cx| v.check_file(sample(), cx));
    until(cx, "the card", |cx| screen.read_with(cx, |v, _| v.installing.is_some()));
    assert!(drawn(cx, "plugin-hosts"), "the hosts are on the card");
    let text = painted(cx);
    assert!(text.iter().any(|t| t == REACH), "{text:?}");
    assert!(drawn(cx, ("plugin-host", 0usize)), "a tick per host");
    assert!(
        text.iter().any(|t| t.contains("Album pages (example.org)")),
        "the sites it reads: {text:?}"
    );
    assert!(
        text.iter().any(|t| t.contains("PPM (.ppm)")),
        "the formats it reads: {text:?}"
    );
    assert!(
        screen.read_with(cx, |v, _| v.installing.as_ref().unwrap().hosts.is_empty()),
        "nothing ticked"
    );
    let net = screen.read_with(cx, |v, _| {
        let m = v.installing.as_ref().unwrap().pending.manifest();
        m.permissions.iter().position(|p| *p == Permission::Net).unwrap()
    });
    click(cx, ("plugin-ask", net));
    click(cx, ("plugin-host", 0usize));
    click(cx, "plugin-install-confirm");
    until(cx, "installed", |cx| {
        screen.read_with(cx, |v, _| v.row("sample").is_some())
    });
    let p = installed(&view, cx).get("sample").cloned().unwrap();
    assert_eq!(p.granted, [Permission::Net].into());
    assert_eq!(p.net_hosts, ["example.org".to_string()].into());
}

/// `net` granted with fewer hosts than asked: none here, and the host stays asked for.
#[gpui_kit::test]
fn grant_subset_of_hosts(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &[("DATA_DIR", data.to_str().unwrap())]);
    let screen = plugins(&view, cx);
    screen.update(cx, |v, cx| v.check_file(sample(), cx));
    until(cx, "the card", |cx| screen.read_with(cx, |v, _| v.installing.is_some()));
    let net = screen.read_with(cx, |v, _| {
        let m = v.installing.as_ref().unwrap().pending.manifest();
        m.permissions.iter().position(|p| *p == Permission::Net).unwrap()
    });
    click(cx, ("plugin-ask", net));
    // ticked and unticked again: the card keeps what it shows
    click(cx, ("plugin-host", 0usize));
    click(cx, ("plugin-host", 0usize));
    click(cx, "plugin-install-confirm");
    until(cx, "installed", |cx| {
        screen.read_with(cx, |v, _| v.row("sample").is_some())
    });
    let p = installed(&view, cx).get("sample").cloned().unwrap();
    assert!(p.granted.contains(&Permission::Net));
    assert!(p.net_hosts.is_empty(), "{:?}", p.net_hosts);
    assert_eq!(p.asked_hosts, ["example.org".to_string()].into());
}

/// The opened plugin lists its host with **Revoke** (through the `plugins.revoke_host` action), then **Grant**; and
/// its sites and formats.
#[gpui_kit::test]
fn revoke_host_from_detail(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &[("DATA_DIR", data.to_str().unwrap())]);
    install(&view, cx, &[Permission::Net], &["example.org"]);
    let screen = plugins(&view, cx);
    until(cx, "listed", |cx| {
        screen.read_with(cx, |v, _| v.row("sample").is_some())
    });
    click(cx, ("plugin-row", 0usize));
    assert!(drawn(cx, ("plugin-host-row", 0usize)));
    assert!(drawn(cx, ("plugin-sites", 0usize)), "its sites are listed");
    assert!(drawn(cx, ("plugin-formats", 0usize)), "its formats are listed");
    let text = painted(cx);
    assert!(text.iter().any(|t| t == "It may read pages here"), "{text:?}");
    click(cx, ("plugin-host-revoke", 0usize));
    until(cx, "revoked", |cx| {
        screen.read_with(cx, |v, _| {
            v.row("sample").is_some_and(|r| r.plugin.net_hosts.is_empty())
        })
    });
    assert!(installed(&view, cx).get("sample").unwrap().net_hosts.is_empty());
    assert!(drawn(cx, ("plugin-host-grant", 0usize)), "and it can be granted again");
    click(cx, ("plugin-host-grant", 0usize));
    until(cx, "granted", |cx| {
        screen.read_with(cx, |v, _| {
            v.row("sample").is_some_and(|r| !r.plugin.net_hosts.is_empty())
        })
    });
}

/// A plugin granted `sites.read` shows its site in Sites: tagged with the plugin, "Read by plugin …", with a switch
/// that writes `siteDefinitions`.
#[gpui_kit::test]
fn plugin_site_in_sites_list(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &[("DATA_DIR", data.to_str().unwrap())]);
    install(&view, cx, &[Permission::SitesRead], &[]);
    let engine = engine_with_site(&view, cx);
    let s = sites(&view, cx);
    assert!(drawn(cx, ("site-plugin", 0usize)));
    // the rows' words aren't test text: their parts are drawn, and say what the list holds
    assert!(cx.debug_bounds("site-plugin-tag-0").is_some(), "tagged with its plugin");
    assert!(cx.debug_bounds("site-plugin-summary-0").is_some());
    let e = s.read_with(cx, |s, _| s.view.as_ref().unwrap().plugins[0].clone());
    assert_eq!(e.name, "Album pages");
    assert_eq!(stillroom_app::sites::plugin_tag(&e), "Plugin: Sample");
    assert_eq!(e.read_by, "Read by plugin Sample 0.1.0");
    click(cx, ("site-plugin-on", 0usize));
    until(cx, "switched off", |_| {
        engine.sites().plugins.iter().any(|p| p.id == SAMPLE_SITE && !p.on)
    });
    assert!(s.read_with(cx, |s, _| !s.view.as_ref().unwrap().plugins[0].on));
    click(cx, ("site-plugin-on", 0usize));
    until(cx, "switched on", |_| engine.sites().plugins.iter().any(|p| p.on));
    // without the grant it isn't offered
    view.update(cx, |app, cx| {
        let host = app.plugin_host().unwrap();
        grants::revoke(host.library(), "sample", Permission::SitesRead).unwrap();
        app.refresh_plugin_offers(cx);
    });
    until(cx, "gone with the grant", |_| engine.sites().plugins.is_empty());
}

/// **Use for a site…** on a plugin site assigns it, and a Test of an address there names it.
#[gpui_kit::test]
fn plugin_site_assign_and_test(cx: &mut TestAppContext) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let fake = rt.block_on(stillroom_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let vars = [
        ("DATA_DIR", data.to_str().unwrap()),
        ("STILLROOM_ALLOW_PRIVATE_NETWORK", "1"),
    ];
    let (view, cx) = open(cx, d.path(), &vars);
    install(&view, cx, &[Permission::SitesRead], &[]);
    let engine = engine_with_site(&view, cx);
    let s = sites(&view, cx);
    click(cx, ("site-plugin-assign", 0usize));
    let host = s.read_with(cx, |s, _| s.host.clone());
    host.update_in(cx, |i, window, cx| i.set_value("127.0.0.1", window, cx));
    click(cx, "site-assign-save");
    until(cx, "assigned", |_| {
        engine
            .sites()
            .plugins
            .iter()
            .any(|p| p.assigned == ["127.0.0.1".to_string()])
    });
    let address = s.read_with(cx, |s, _| s.address.clone());
    let url = fake.url("/album/1");
    address.update_in(cx, |i, window, cx| i.set_value(url.clone(), window, cx));
    click(cx, "site-test");
    until(cx, "the Test's line", |cx| {
        s.read_with(cx, |s, _| s.test_line.is_some())
    });
    let line = s.read_with(cx, |s, _| s.test_line.clone().unwrap());
    assert!(line.starts_with("Album pages"), "the plugin's site read it: {line}");
    drop(engine);
    drop(rt);
}

/// A site a plugin reads names the plugin on its health row.
#[gpui_kit::test]
fn health_row_names_plugin(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), None, &[("alpha", 1)]);
    let (view, cx) = open(cx, d.path(), &[("DATA_DIR", data.to_str().unwrap())]);
    install(&view, cx, &[Permission::SitesRead], &[]);
    let engine = engine_with_site(&view, cx);
    engine.assign_site("127.0.0.1", Some(SAMPLE_SITE)).unwrap();
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    for _ in 0..3 {
        health::record(&lib, "127.0.0.1", Err(Cause::PluginError), 1_000).unwrap();
    }
    let s = sites(&view, cx);
    assert!(drawn(cx, ("health", 0usize)));
    assert!(cx.debug_bounds("health-plugin-0").is_some(), "the plugin is named");
    let (health, plugins) = s.read_with(cx, |s, _| (s.health.clone(), s.view.clone().unwrap().plugins));
    assert_eq!(health[0].likely, Some(Cause::PluginError));
    assert_eq!(
        stillroom_app::sites::plugin_reader(&health[0].site, &plugins).map(|p| p.read_by.as_str()),
        Some("Read by plugin Sample 0.1.0")
    );
}

/// A lock lets every port go: the library's decoders, the engine's site hook and the host's engine, so the host,
/// the engine and the library are all let go.
#[gpui_kit::test]
fn ports_cleared_on_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = library(d.path(), Some(K1), &[("alpha", 1)]);
    let (view, cx) = open(
        cx,
        d.path(),
        &[("DATA_DIR", data.to_str().unwrap()), ("STILLROOM_KEY", K1)],
    );
    install(
        &view,
        cx,
        &[Permission::SitesRead, Permission::Decode, Permission::Net],
        &["example.org"],
    );
    let engine = engine_with_site(&view, cx);
    let lib = view.read_with(cx, |a, _| a.library.clone().unwrap());
    until(cx, "the decoders set", |_| lib.decoders().is_some());
    let host = view.read_with(cx, |a, _| a.plugin_host.clone().unwrap());
    let (weak_lib, weak_engine, weak_host) = (Arc::downgrade(&lib), Arc::downgrade(&engine), Arc::downgrade(&host));
    drop((lib, engine, host));
    view.update(cx, StillroomApp::lock);
    until(cx, "the host let go", |_| weak_host.upgrade().is_none());
    let retiring = view.read_with(cx, |a, _| a.retiring());
    drop(retiring.settle());
    if let Some(e) = weak_engine.upgrade() {
        assert!(e.sites().plugins.is_empty(), "the engine keeps no plugin site");
    }
    until(cx, "the library let go", |_| weak_lib.upgrade().is_none());
    assert!(weak_engine.upgrade().is_none(), "the engine is let go");
}
