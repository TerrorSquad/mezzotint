//! The plugin directory in the window (M25 Task 8, ADR 0025 decision 5): the **Directory** tab closed while the
//! directory is switched off, nothing asked for until **Check the directory** / **Refresh** is pressed, a listed
//! plugin installed only through the install card (which says it was checked), a file whose manifest doesn't match
//! its entry refused, **Update available** after a Refresh with nothing updated by itself, and the list let go at a
//! lock. A local server and a test key stand in for the repository and the owner's key (`test-directory`).
#![allow(clippy::unwrap_used)]
#![cfg(feature = "plugins")]

use crate::common;

use common::{env, library, start};
use ed25519_dalek::{Signer as _, SigningKey};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::base::test_support::{begin_frame, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen};
use mezzotint_app::directory_view::{self, id_key};
use mezzotint_app::plugins::grants::{Installed, Source as Origin};
use mezzotint_app::plugins_screen::{PluginsView, Tab};
use mezzotint_core::directory::{self, Source};
use serde_json::json;
use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TEST_KEY: [u8; 32] = [7; 32];
const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn sample_bytes() -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../mezzotint-plugins/tests/fixtures/sample.wasm"))
        .unwrap()
}

fn sha(b: &[u8]) -> String {
    use sha2::Digest as _;
    use std::fmt::Write as _;
    sha2::Sha256::digest(b).iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

/// A local server: each path's bytes (changeable while it runs) and every request path it was asked for.
struct Server {
    addr: SocketAddr,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    seen: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let (f, log) = (files.clone(), seen.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                let mut buf = vec![0; 8192];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push(path.clone());
                let reply = match f.lock().unwrap().get(&path) {
                    Some(body) => {
                        let mut r = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        r.extend(body);
                        r
                    }
                    None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                };
                let _ = s.write_all(&reply);
            }
        });
        Server { addr, files, seen }
    }

    /// Serves a list naming the sample as `version` with `permissions`, signed with the test key, and the sample.
    fn list(&self, version: &str, permissions: &[&str]) {
        let wasm = sample_bytes();
        let entry = json!({
            "id": "sample", "name": "Sample", "version": version, "description": "The sample plugin",
            "author": "Mezzotint", "homepage": "https://example.org/sample", "permissions": permissions,
            "netHosts": [], "url": format!("http://{}/sample.wasm", self.addr), "sha256": sha(&wasm),
            "size": wasm.len(), "minMezzotint": "0.25"
        });
        let index = serde_json::to_vec(&json!({ "format": 1, "updated": "2026-12-16", "plugins": [entry] })).unwrap();
        let sig = SigningKey::from_bytes(&TEST_KEY).sign(&index).to_bytes().to_vec();
        let mut files = self.files.lock().unwrap();
        files.insert("/index.json".into(), index);
        files.insert("/index.json.sig".into(), sig);
        files.insert("/sample.wasm".into(), wasm);
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    /// The test seam pointed at this server (each test runs in its own process under nextest).
    fn seam(&self) {
        let base = format!("http://{}", self.addr);
        let key = SigningKey::from_bytes(&TEST_KEY).verifying_key().to_bytes();
        *directory::TEST_SOURCE.write().unwrap() = Some(Source::for_tests(
            &format!("{base}/index.json"),
            &format!("{base}/index.json.sig"),
            &[&self.addr.to_string()],
            key,
        ));
    }
}

/// The sample's own manifest's permissions, as the list names them.
fn sample_permissions() -> Vec<String> {
    let m = mezzotint_app::plugins::runtime::read_manifest(&sample_bytes()).unwrap();
    m.permissions.iter().map(|p| p.as_str().to_owned()).collect()
}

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

fn until(cx: &mut VisualTestContext, what: &str, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    for _ in 0..500 {
        frames(cx);
        if done(cx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("{what} never happened");
}

/// A library (keyed with `K1` when asked), opened with private addresses let through to the loopback server, and
/// its download engine started.
fn open<'a>(cx: &'a mut TestAppContext, d: &Path, keyed: bool) -> (Entity<MezzotintApp>, &'a mut VisualTestContext) {
    let data: PathBuf = library(d, keyed.then_some(K1), &[("alpha", 1)]);
    let mut vars = vec![
        ("DATA_DIR", data.to_str().unwrap().to_owned()),
        ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1".to_owned()),
    ];
    if keyed {
        vars.push(("MEZZOTINT_KEY", K1.to_owned()));
    }
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (view, cx) = start(cx, env(d, &vars));
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.library.is_some()), "opened");
    // the welcome's rows would take the room the install card needs
    view.update(cx, |a, _| a.prefs.welcomed = true);
    until(cx, "the engine started", |cx| {
        view.read_with(cx, |a, _| a.downloads.is_some())
    });
    (view, cx)
}

/// The Plugins screen at its Directory tab, through the registry's action.
fn directory_tab(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<PluginsView> {
    cx.update(|window, cx| window.dispatch_action(Box::new(mezzotint_app::actions::OpenDirectory), cx));
    frames(cx);
    assert_eq!(view.read_with(cx, |a, _| a.screen.clone()), Screen::Plugins);
    let screen = view.read_with(cx, |a, _| a.plugins.clone()).unwrap();
    assert_eq!(screen.read_with(cx, |v, _| v.tab), Tab::Directory);
    until(cx, "the list read", |cx| {
        screen.read_with(cx, |v, _| v.installed.is_some())
    });
    screen
}

fn listed(screen: &Entity<PluginsView>, cx: &mut VisualTestContext) -> bool {
    screen.read_with(cx, |v, cx| v.directory.read(cx).index.is_some())
}

/// Refresh pressed, and the list landed.
fn refresh(screen: &Entity<PluginsView>, cx: &mut VisualTestContext) {
    click(cx, "directory-refresh");
    until(cx, "the list landed", |cx| {
        screen.read_with(cx, |v, cx| {
            let d = v.directory.read(cx);
            !d.fetching && (d.index.is_some() || d.problem.is_some())
        })
    });
    let problem = screen.read_with(cx, |v, cx| v.directory.read(cx).problem.clone());
    assert_eq!(problem, None);
}

fn installed(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Installed {
    view.update(cx, |app, _| {
        Installed::read(app.plugin_host().unwrap().library()).unwrap()
    })
}

/// Without a test source the directory is closed, and Plugins draws neither tab.
#[gpui_kit::test]
fn tab_hidden_while_closed(cx: &mut TestAppContext) {
    assert!(!directory_view::open());
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    view.update(cx, |a, cx| a.go(Screen::Plugins, cx));
    frames(cx);
    assert!(drawn(cx, "plugins-install"), "the Plugins screen");
    assert!(!drawn(cx, "plugins-tab-directory"), "no Directory tab");
    assert!(!drawn(cx, "plugins-tab-installed"), "no tab row at all");
}

/// Switched off in this build: Plugins draws no Directory tab, the palette offers none of its actions, and one
/// dispatched anyway asks nothing and remembers nothing.
#[gpui_kit::test]
fn directory_hidden_when_disabled(cx: &mut TestAppContext) {
    // no test seam: the pinned directory, switched off in this build
    assert!(!directory_view::open());
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    view.update(cx, |a, cx| a.go(Screen::Plugins, cx));
    frames(cx);
    assert!(drawn(cx, "plugins-install"), "the Plugins screen");
    assert!(!drawn(cx, "plugins-tab-directory"), "no Directory tab");
    let offered: Vec<&str> = cx.update(|window, cx| {
        mezzotint_app::actions::available(window, cx)
            .iter()
            .map(|d| d.id)
            .collect()
    });
    for id in [
        "plugins.directory",
        "plugins.directory_refresh",
        "plugins.install_from_directory",
    ] {
        assert!(!offered.contains(&id), "{id} offered");
    }
    for action in [
        Box::new(mezzotint_app::actions::OpenDirectory) as Box<dyn gpui_kit::Action>,
        Box::new(mezzotint_app::actions::DirectoryRefresh),
    ] {
        cx.update(|window, cx| window.dispatch_action(action, cx));
        frames(cx);
    }
    let screen = view.read_with(cx, |a, _| a.plugins.clone()).unwrap();
    assert_eq!(screen.read_with(cx, |v, _| v.tab), Tab::Installed);
    screen.read_with(cx, |v, cx| {
        let d = v.directory.read(cx);
        assert!(d.index.is_none() && !d.fetching && d.problem.is_none());
    });
    assert!(!drawn(cx, "directory-refresh"), "nothing to press");
    assert!(!view.read_with(cx, |a, _| a.prefs.directory.on), "nothing remembered");
}

#[gpui_kit::test]
fn nothing_fetched_without_click(cx: &mut TestAppContext) {
    let server = Server::start();
    server.list("0.1.0", &[]);
    server.seam();
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    let screen = directory_tab(&view, cx);
    for _ in 0..10 {
        frames(cx);
        std::thread::sleep(Duration::from_millis(10));
    }
    // the tab, the screen left and opened again: nothing asked
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    let screen2 = directory_tab(&view, cx);
    assert!(server.seen().is_empty(), "asked: {:?}", server.seen());
    assert!(!listed(&screen2, cx));
    assert!(
        !screen2.read_with(cx, |v, _| v.directory_on),
        "the first press reads Check the directory"
    );
    drop(screen);
    refresh(&screen2, cx);
    assert_eq!(
        server.seen(),
        ["/index.json.sig", "/index.json"],
        "the list and its signature only"
    );
    assert!(
        view.read_with(cx, |a, _| a.prefs.directory.on),
        "remembered: the button reads Refresh"
    );
    assert!(screen2.read_with(cx, |v, _| v.directory_on));
    assert!(drawn(cx, id_key("directory-row", "sample")));
}

/// The sample listed as it is, the list fetched and **Install…** pressed: the card shows.
fn to_card(view: &Entity<MezzotintApp>, cx: &mut VisualTestContext) -> Entity<PluginsView> {
    let screen = directory_tab(view, cx);
    refresh(&screen, cx);
    click(cx, id_key("directory-install", "sample"));
    until(cx, "the card", |cx| {
        screen.read_with(cx, |v, _| v.installing.is_some() || v.problem.is_some())
    });
    screen
}

#[gpui_kit::test]
fn install_goes_through_card(cx: &mut TestAppContext) {
    let server = Server::start();
    let perms = sample_permissions();
    server.list("0.1.0", &perms.iter().map(String::as_str).collect::<Vec<_>>());
    server.seam();
    let d = tempfile::tempdir().unwrap();
    let (view, cx) = open(cx, d.path(), false);
    let screen = to_card(&view, cx);
    assert!(server.seen().contains(&"/sample.wasm".to_string()));
    screen.read_with(cx, |v, _| {
        let i = v.installing.as_ref().unwrap();
        assert!(i.ticked.is_empty(), "nothing ticked");
        assert_eq!(i.from.as_ref().unwrap().id, "sample");
        assert_eq!(v.tab, Tab::Installed, "the card shows where installs land");
    });
    assert!(drawn(cx, "plugin-install"));
    assert!(
        installed(&view, cx).plugins.is_empty(),
        "nothing written before Install"
    );
    click(cx, "plugin-install-confirm");
    until(cx, "installed", |cx| {
        screen.read_with(cx, |v, _| v.row("sample").is_some())
    });
    let p = installed(&view, cx).get("sample").unwrap().clone();
    assert_eq!(p.source, Origin::Directory, "recorded as from the directory");
    assert_eq!(p.digest, sha(&sample_bytes()));
    assert!(p.granted.is_empty());
}

#[gpui_kit::test]
fn manifest_mismatch_with_entry_refused(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let server = Server::start();
    // the right file (its size and digest match), but the list says another version
    let perms = sample_permissions();
    server.list("9.9.9", &perms.iter().map(String::as_str).collect::<Vec<_>>());
    server.seam();
    let (view, cx) = open(cx, d.path(), false);
    let screen = to_card(&view, cx);
    let problem = screen.read_with(cx, |v, _| {
        assert!(v.installing.is_none(), "no card");
        v.problem.clone().unwrap()
    });
    assert!(problem.contains("version"), "{problem}");
    // and other permissions than the file asks for
    server.list("0.1.0", &["library.read"]);
    screen.update(cx, |v, _| v.problem = None);
    let screen = to_card(&view, cx);
    let problem = screen.read_with(cx, |v, _| {
        assert!(v.installing.is_none());
        v.problem.clone().unwrap()
    });
    assert!(problem.contains("permissions"), "{problem}");
    assert!(installed(&view, cx).plugins.is_empty(), "nothing installed");
}

#[gpui_kit::test]
fn card_says_checked_not_unsigned(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let server = Server::start();
    let perms = sample_permissions();
    server.list("0.1.0", &perms.iter().map(String::as_str).collect::<Vec<_>>());
    server.seam();
    let (view, cx) = open(cx, d.path(), false);
    to_card(&view, cx);
    assert!(drawn(cx, "plugin-checked"));
    assert!(!drawn(cx, "plugin-unsigned"));
    assert!(painted(cx).iter().any(|t| t == directory_view::CHECKED));
}

#[gpui_kit::test]
fn update_available_after_refresh(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let server = Server::start();
    let perms = sample_permissions();
    let perms: Vec<&str> = perms.iter().map(String::as_str).collect();
    server.list("0.1.0", &perms);
    server.seam();
    let (view, cx) = open(cx, d.path(), false);
    let screen = to_card(&view, cx);
    click(cx, "plugin-install-confirm");
    until(cx, "installed", |cx| {
        screen.read_with(cx, |v, _| v.row("sample").is_some())
    });
    screen.update(cx, |v, cx| v.show_tab(Tab::Directory, cx));
    frames(cx);
    let offer = screen.read_with(cx, |v, cx| {
        let rows = v.installed.as_ref().unwrap().as_ref().unwrap();
        let plugins: Vec<_> = rows.iter().map(|r| r.plugin.clone()).collect();
        directory_view::offer(&v.directory.read(cx).index.as_ref().unwrap().plugins[0], &plugins)
    });
    assert_eq!(offer, directory_view::Offer::Installed);
    assert!(!drawn(cx, id_key("directory-update", "sample")));
    // a newer version listed: nothing shows until Refresh, and nothing updates by itself
    server.list("0.2.0", &perms);
    let asked = server.seen().len();
    for _ in 0..10 {
        frames(cx);
    }
    assert_eq!(server.seen().len(), asked, "not fetched by itself");
    assert!(!drawn(cx, id_key("directory-update", "sample")));
    refresh(&screen, cx);
    assert!(drawn(cx, id_key("directory-update", "sample")));
    let text = painted(cx);
    assert!(text.iter().any(|t| t == "Update available"), "{text:?}");
    for _ in 0..10 {
        frames(cx);
    }
    assert_eq!(
        installed(&view, cx).get("sample").unwrap().version,
        "0.1.0",
        "still the installed version"
    );
    assert!(
        screen.read_with(cx, |v, _| v.installing.is_none()),
        "no card without a press"
    );
}

#[gpui_kit::test]
fn index_dropped_on_lock(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let server = Server::start();
    server.list("0.1.0", &[]);
    server.seam();
    let (view, cx) = open(cx, d.path(), true);
    let screen = directory_tab(&view, cx);
    refresh(&screen, cx);
    let list = screen.read_with(cx, |v, _| v.directory.downgrade());
    // kept while the library is open, even off the screen
    view.update(cx, |a, cx| a.go(Screen::Galleries, cx));
    frames(cx);
    assert!(view.read_with(cx, |a, cx| a.directory.as_ref().unwrap().read(cx).index.is_some()));
    drop(screen);
    view.update(cx, MezzotintApp::lock);
    frames(cx);
    assert!(view.read_with(cx, |a, _| a.directory.is_none()));
    assert!(list.upgrade().is_none(), "the list is let go");
}
