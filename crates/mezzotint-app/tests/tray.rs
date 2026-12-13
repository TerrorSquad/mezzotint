//! The tray and menu-bar icon (ADR 0022): its menu from counts and flags only, the commands its clicks send applied
//! in the window, and (Linux) the `StatusNotifierItem` on a private session bus, read as a panel reads it.
#![allow(clippy::unwrap_used)]

use crate::common;

use common::{env, start};
// not `use gpui_kit::*`: its `test` macro would shadow `#[test]` and recurse
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};
use mezzotint_app::app::{MezzotintApp, Screen, follow_tray};
use mezzotint_app::tray::{Command, Entry, Tray, TrayState, menu};
use std::cell::Cell;
use std::rc::Rc;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn open_state() -> TrayState {
    TrayState {
        library_open: true,
        window_open: true,
        ..TrayState::default()
    }
}

fn status(text: &str) -> Entry {
    Entry::Status(text.into())
}

#[test]
#[allow(clippy::too_many_lines)] // one row per state
fn menu_table() {
    use Entry::{Lock, Open, PauseAll, QuickHide, Quit, Separator};
    let plain = open_state();
    let keyed = TrayState {
        encrypted: true,
        ..open_state()
    };
    let rows: Vec<(&str, TrayState, Vec<Entry>)> = vec![
        (
            "nothing running",
            plain.clone(),
            vec![
                Open,
                Separator,
                status("Nothing downloading"),
                PauseAll(false),
                Separator,
                QuickHide,
                Separator,
                Quit,
            ],
        ),
        (
            "running and waiting",
            TrayState {
                running: 3,
                waiting: 5,
                ..keyed.clone()
            },
            vec![
                Open,
                Separator,
                status("Downloading 3 · 5 waiting"),
                PauseAll(false),
                Separator,
                QuickHide,
                Lock,
                Separator,
                Quit,
            ],
        ),
        (
            "running only",
            TrayState {
                running: 1,
                ..plain.clone()
            },
            vec![
                Open,
                Separator,
                status("Downloading 1"),
                PauseAll(false),
                Separator,
                QuickHide,
                Separator,
                Quit,
            ],
        ),
        (
            "waiting only (outside the hours)",
            TrayState {
                waiting: 2,
                ..plain.clone()
            },
            vec![
                Open,
                Separator,
                status("2 waiting"),
                PauseAll(false),
                Separator,
                QuickHide,
                Separator,
                Quit,
            ],
        ),
        (
            "paused: the counts give way to Paused, the check is on",
            TrayState {
                running: 3,
                waiting: 5,
                paused_all: true,
                ..plain.clone()
            },
            vec![
                Open,
                Separator,
                status("Everything paused"),
                PauseAll(true),
                Separator,
                QuickHide,
                Separator,
                Quit,
            ],
        ),
        (
            "no window: no Quick-hide",
            TrayState {
                window_open: false,
                ..keyed.clone()
            },
            vec![
                Open,
                Separator,
                status("Nothing downloading"),
                PauseAll(false),
                Separator,
                Lock,
                Separator,
                Quit,
            ],
        ),
        (
            "no window, plain: no empty group",
            TrayState {
                window_open: false,
                ..plain.clone()
            },
            vec![
                Open,
                Separator,
                status("Nothing downloading"),
                PauseAll(false),
                Separator,
                Quit,
            ],
        ),
        (
            "under the cover: Open, Lock and Quit, no status",
            TrayState {
                covered: true,
                running: 3,
                waiting: 5,
                ..keyed.clone()
            },
            vec![Open, Separator, Lock, Separator, Quit],
        ),
        (
            "under the cover, plain",
            TrayState {
                covered: true,
                running: 3,
                ..plain.clone()
            },
            vec![Open, Separator, Quit],
        ),
        (
            "no library (Key needed)",
            TrayState::default(),
            vec![Open, Separator, Quit],
        ),
        (
            "locked: nothing more than no library",
            TrayState {
                library_open: false,
                encrypted: true,
                locked: true,
                window_open: true,
                running: 3,
                paused_all: true,
                ..TrayState::default()
            },
            vec![Open, Separator, Quit],
        ),
    ];
    for (what, state, want) in rows {
        assert_eq!(menu(&state), want, "{what}");
    }
    // the status line is the one disabled row; separators aren't clickable either
    for e in menu(&TrayState {
        encrypted: true,
        ..open_state()
    }) {
        let clickable = !matches!(e, Entry::Status(_) | Entry::Separator);
        assert_eq!(e.enabled(), clickable, "{e:?}");
        assert_eq!(e.command().is_some(), clickable, "{e:?}");
    }
    assert_eq!(Entry::Open.command(), Some(Command::Open));
    assert_eq!(Entry::PauseAll(false).command(), Some(Command::PauseAll(true)));
    assert_eq!(Entry::PauseAll(true).command(), Some(Command::PauseAll(false)));
    assert_eq!(Entry::QuickHide.command(), Some(Command::QuickHide));
    assert_eq!(Entry::Lock.command(), Some(Command::Lock));
    assert_eq!(Entry::Quit.command(), Some(Command::Quit));
}

/// Every word the tray can show comes from a fixed set of sentences with numbers in them, whatever the state.
#[test]
fn tray_menu_has_no_names() {
    // By construction: TrayState is counts and flags. Destructured with every field named and typed, so a field
    // that could carry text (a title, an address) doesn't compile here without this test changing.
    let TrayState {
        library_open,
        encrypted,
        locked,
        covered,
        window_open,
        running,
        waiting,
        paused_all,
        plain_icon,
    } = TrayState::default();
    let _: [bool; 7] = [
        library_open,
        encrypted,
        locked,
        covered,
        window_open,
        paused_all,
        plain_icon,
    ];
    let _: [usize; 2] = [running, waiting];

    let fixed = regex::Regex::new(
        r"^(Open Mezzotint|Pause everything|Quick-hide|Lock|Quit|Nothing downloading|Everything paused|Downloading \d+( · \d+ waiting)?|\d+ waiting)$",
    )
    .unwrap();
    let flags = |bits: u32, i: u32| bits & (1 << i) != 0;
    for bits in 0..128 {
        for (running, waiting) in [(0, 0), (1, 0), (0, 7), (12, 3456)] {
            let s = TrayState {
                library_open: flags(bits, 0),
                encrypted: flags(bits, 1),
                locked: flags(bits, 2),
                covered: flags(bits, 3),
                window_open: flags(bits, 4),
                paused_all: flags(bits, 5),
                plain_icon: flags(bits, 6),
                running,
                waiting,
            };
            for e in menu(&s) {
                if e != Entry::Separator {
                    assert!(fixed.is_match(&e.label()), "{:?} in {s:?}", e.label());
                }
                // under the cover and with no library open (locked or not), no count shows
                if s.covered || !s.library_open {
                    assert!(!matches!(e, Entry::Status(_)), "{s:?}");
                }
            }
        }
    }
    assert_eq!(mezzotint_app::tray::TITLE, mezzotint_app::privacy::TITLE);
}

fn frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(TestWindowExt::render_frame);
        cx.run_until_parked();
    }
}

/// A keyed library open in the window, its engine started, with the tray's commands followed.
fn open_keyed<'a>(
    cx: &'a mut TestAppContext,
    d: &tempfile::TempDir,
) -> (
    Entity<MezzotintApp>,
    &'a mut VisualTestContext,
    async_channel::Sender<Command>,
) {
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    assert!(view.read_with(cx, |app, _| app.library.is_some() && app.downloads.is_some()));
    let (tx, rx) = async_channel::unbounded();
    let app = view.clone();
    cx.update(|_, cx| follow_tray(rx, app, cx));
    (view, cx, tx)
}

fn send(cx: &mut VisualTestContext, tx: &async_channel::Sender<Command>, c: Command) {
    tx.try_send(c).unwrap();
    frames(cx);
}

#[gpui_kit::test]
fn commands_dispatch(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, tx) = open_keyed(cx, &d);
    let quits = Rc::new(Cell::new(0));
    let seen = quits.clone();
    // after bind_keys, so it hears the Quit the window's own Quit menu sends
    cx.update(|_, cx| {
        cx.on_action(move |_: &mezzotint_app::actions::Quit, _| seen.set(seen.get() + 1));
    });
    let engine = view.read_with(cx, |app, _| app.downloads.clone()).unwrap();

    // Open brings the window to the front
    cx.deactivate_window();
    assert!(cx.update(|_, cx| cx.active_window()).is_none());
    send(cx, &tx, Command::Open);
    let window = cx.update(|window, _| window.window_handle());
    assert_eq!(cx.update(|_, cx| cx.active_window()), Some(window));

    send(cx, &tx, Command::PauseAll(true));
    assert!(engine.paused_all());
    assert!(view.read_with(cx, |app, _| app.prefs.downloads.pause_all));
    send(cx, &tx, Command::PauseAll(false));
    assert!(!engine.paused_all());

    // Quick-hide raises the cover; a second one never lowers it (the tray has no way to show the library)
    send(cx, &tx, Command::QuickHide);
    assert!(view.read_with(cx, |app, _| app.hidden));
    send(cx, &tx, Command::QuickHide);
    assert!(view.read_with(cx, |app, _| app.hidden), "still covered");

    // Lock under the cover: locked, and the cover stays up
    send(cx, &tx, Command::Lock);
    view.read_with(cx, |app, _| {
        assert!(app.library.is_none());
        assert!(app.hidden);
        assert!(matches!(app.screen, Screen::KeyNeeded { after_lock: true, .. }));
    });

    assert_eq!(quits.get(), 0);
    send(cx, &tx, Command::Quit);
    assert_eq!(quits.get(), 1, "Quit is the window's own Quit");
}

/// What the app gives the tray follows the library, the cover and the lock.
#[gpui_kit::test]
fn tray_state_follows_the_app(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let (view, cx, tx) = open_keyed(cx, &d);
    let state = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| view.read_with(cx, MezzotintApp::tray_state);
    let s = state(&view, cx);
    assert!(
        s.library_open && s.encrypted && s.window_open && !s.covered && !s.locked && !s.paused_all,
        "{s:?}"
    );
    send(cx, &tx, Command::PauseAll(true));
    assert!(state(&view, cx).paused_all);
    send(cx, &tx, Command::QuickHide);
    assert!(state(&view, cx).covered);
    view.update(cx, MezzotintApp::toggle_hidden);
    send(cx, &tx, Command::Lock);
    let s = state(&view, cx);
    assert!(s.locked && !s.library_open && !s.paused_all, "{s:?}");
    assert_eq!(menu(&s), [Entry::Open, Entry::Separator, Entry::Quit]);
}

/// A panel that never answers can't hold up the window: the state goes to the tray's own thread without waiting,
/// so quick-hide's cover paints in the same frame; the cover going up and a lock are sent at once, not at the next
/// tick, so no count lingers in the menu under the cover.
#[gpui_kit::test]
fn cover_and_lock_reach_a_stuck_tray_at_once(cx: &mut TestAppContext) {
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    // nobody ever reads what is sent: a hung panel
    let rx = view.update(cx, |app, cx| {
        let (tray, rx) = Tray::to_channel(&app.tray_state(cx), true);
        app.set_tray(tray, cx);
        rx
    });
    view.update(cx, MezzotintApp::toggle_hidden);
    cx.update(TestWindowExt::render_frame);
    assert!(
        cx.update(|window, _| window.try_find("cover").is_some()),
        "the cover paints"
    );
    let sent = rx.try_iter().last().expect("sent at once");
    assert!(sent.covered, "{sent:?}");
    view.update(cx, MezzotintApp::lock);
    let sent = rx.try_iter().last().expect("sent at once");
    assert!(sent.locked && !sent.library_open, "{sent:?}");
}

/// A running job, 3 of 10 pictures done.
fn running_job() -> mezzotint_core::download::job::JobSummary {
    use mezzotint_core::download::job::{Counts, JobStatus, JobSummary};
    JobSummary {
        id: "j".into(),
        url: "https://example.org/g".into(),
        title: "t".into(),
        status: JobStatus::Running,
        error: None,
        reason: None,
        stated: None,
        counts: Counts {
            saved: 3,
            total: 10,
            ..Counts::default()
        },
        confirm: None,
        bot_check: None,
        sign_in: false,
        retry_at: None,
        notes: vec![],
        warnings: vec![],
        updated_at: String::new(),
        repair: false,
    }
}

/// The app feeds the Dock its percentage with the cover, the pause and the lock taken into account (none while any
/// holds), on its own once-a-second tick with no tray at all, and quit clears it.
#[gpui_kit::test]
fn dock_fed_the_app_state(cx: &mut TestAppContext) {
    use mezzotint_app::dock::fed;
    use std::sync::atomic::Ordering;
    let d = tempfile::tempdir().unwrap();
    let data = common::library(d.path(), Some(K1), &[("alpha", 1)]);
    let vars = [("DATA_DIR", data.to_str().unwrap()), ("MEZZOTINT_KEY", K1)];
    // quit through the test's own context: the window's is freed by the quit itself
    let app_cx = cx.clone();
    let (view, cx) = start(cx, env(d.path(), &vars));
    frames(cx);
    // no tray: the tick feeds it all the same
    let before = fed::COUNT.load(Ordering::SeqCst);
    cx.executor().advance_clock(std::time::Duration::from_secs(3));
    cx.run_until_parked();
    assert!(fed::COUNT.load(Ordering::SeqCst) >= before + 2, "fed each second");
    // a job 3 of 10 done in the Downloads rows (set by hand: no frame runs until the checks are done)
    view.update(cx, |app, cx| app.go(Screen::Downloads, cx));
    frames(cx);
    let rows = |view: &Entity<MezzotintApp>, cx: &mut VisualTestContext| {
        view.update(cx, |app, cx| {
            app.downloads_view
                .as_ref()
                .unwrap()
                .update(cx, |v, _| v.rows = vec![running_job()]);
        });
    };
    rows(&view, cx);
    view.update(cx, MezzotintApp::toggle_hidden);
    assert_eq!(fed::last(), Some(None), "covered: none");
    view.update(cx, MezzotintApp::toggle_hidden);
    assert_eq!(fed::last(), Some(Some(0.3)), "uncovered: the percentage");
    view.update(cx, |app, cx| {
        app.prefs.downloads.pause_all = true;
        app.toggle_hidden(cx);
        app.toggle_hidden(cx);
    });
    assert_eq!(fed::last(), Some(None), "paused: none");
    view.update(cx, |app, cx| {
        app.prefs.downloads.pause_all = false;
        app.toggle_hidden(cx);
        app.toggle_hidden(cx);
    });
    assert_eq!(fed::last(), Some(Some(0.3)));
    view.update(cx, MezzotintApp::lock);
    assert_eq!(fed::last(), Some(None), "locked: none");
    assert!(!fed::CLEARED.load(Ordering::SeqCst), "only quit clears with its wait");
    app_cx.quit();
    assert!(fed::CLEARED.load(Ordering::SeqCst), "quit clears it");
}

/// Linux: the tray's tests on a private session bus (`dbus-daemon`). The test runs itself again in a child process
/// whose `DBUS_SESSION_BUS_ADDRESS` names the private bus (setting it in this process would need `unsafe`), so
/// nothing reaches the desktop's own bus.
#[cfg(target_os = "linux")]
mod sni {
    use super::{Command, Entry, TrayState, menu, open_state};
    use mezzotint_app::tray;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};
    use zbus::zvariant::{OwnedValue, Structure, Value};

    const CHILD: &str = "MEZZOTINT_TRAY_TEST_CHILD";

    /// `GetLayout`'s answer: the revision, then the root (its id, properties and children).
    type Layout = (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>));
    /// An ARGB pixmap: width, height, pixels.
    type Pixmap = (i32, i32, Vec<u8>);
    /// The `ToolTip` property: icon name, pixmaps, title, text.
    type ToolTip = (String, Vec<Pixmap>, String, String);

    /// A private session bus, killed when dropped.
    struct PrivateBus {
        daemon: std::process::Child,
        address: String,
        _dir: tempfile::TempDir,
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    fn private_bus() -> Option<PrivateBus> {
        use std::io::BufRead as _;
        let dir = tempfile::tempdir().unwrap();
        let address = format!("unix:path={}", dir.path().join("bus").display());
        // a minimal configuration: no service activation, so no real panel helper a distribution ships can start on it
        let config = dir.path().join("bus.conf");
        std::fs::write(
            &config,
            format!(
                "<busconfig><type>session</type><listen>{address}</listen><auth>EXTERNAL</auth>\
                 <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
                 <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>"
            ),
        )
        .unwrap();
        let daemon = std::process::Command::new("dbus-daemon")
            .args([
                &format!("--config-file={}", config.display()),
                "--nofork",
                "--print-address",
            ])
            .stdout(std::process::Stdio::piped())
            .spawn();
        let Ok(daemon) = daemon else {
            assert!(std::env::var("CI").is_err(), "CI needs dbus-daemon");
            return None;
        };
        let mut bus = PrivateBus {
            daemon,
            address,
            _dir: dir,
        };
        // the daemon prints its address once it listens
        let mut line = String::new();
        std::io::BufReader::new(bus.daemon.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        Some(bus)
    }

    /// In the parent: a private bus, then this test again in a child on it. In the child: `body`.
    fn on_private_bus(name: &str, body: fn()) {
        if std::env::var_os(CHILD).is_some() {
            return body();
        }
        let Some(bus) = private_bus() else { return };
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--nocapture", "--test-threads=1"])
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .env(CHILD, "1")
            .output()
            .unwrap();
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "{text}");
        assert!(text.contains("1 passed"), "the child ran the test: {text}");
    }

    /// A panel's `StatusNotifierWatcher`: it takes the item's registration and says a host is there.
    struct Watcher {
        items: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    #[allow(clippy::unused_self)] // the bus's methods take self
    impl Watcher {
        fn register_status_notifier_item(&self, service: String) {
            self.items.lock().unwrap().push(service);
        }
        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            true
        }
        #[zbus(property)]
        fn registered_status_notifier_items(&self) -> Vec<String> {
            self.items.lock().unwrap().clone()
        }
        #[zbus(property)]
        fn protocol_version(&self) -> i32 {
            0
        }
    }

    fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(Instant::now() < deadline, "timed out waiting: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// One row of the D-Bus menu: its id, label, whether it is enabled, its check state and whether it is a separator.
    #[derive(Debug)]
    struct Row {
        id: i32,
        label: String,
        enabled: bool,
        checked: Option<bool>,
        separator: bool,
    }

    fn rows(conn: &zbus::Connection, item: &str) -> (u32, Vec<Row>) {
        let reply = zbus::block_on(conn.call_method(
            Some(item),
            "/MenuBar",
            Some("com.canonical.dbusmenu"),
            "GetLayout",
            &(0i32, -1i32, Vec::<String>::new()),
        ))
        .unwrap();
        let (revision, (_root, _props, children)): Layout = reply.body().deserialize().unwrap();
        let rows = children
            .into_iter()
            .map(|child| {
                let s: Structure = Value::from(child).downcast().unwrap();
                let f = s.into_fields();
                let id: i32 = f[0].clone().downcast().unwrap();
                let props: HashMap<String, Value> = f[1].clone().downcast().unwrap();
                let text = |k: &str| props.get(k).and_then(|v| v.clone().downcast::<String>().ok());
                let flag = |k: &str| props.get(k).and_then(|v| v.clone().downcast::<bool>().ok());
                Row {
                    id,
                    label: text("label").unwrap_or_default(),
                    enabled: flag("enabled").unwrap_or(true),
                    checked: text("toggle-type")
                        .map(|_| props.get("toggle-state").and_then(|v| v.clone().downcast::<i32>().ok()) == Some(1)),
                    separator: text("type").as_deref() == Some("separator"),
                }
            })
            .collect();
        (revision, rows)
    }

    fn property(conn: &zbus::Connection, item: &str, name: &str) -> OwnedValue {
        let reply = zbus::block_on(conn.call_method(
            Some(item),
            "/StatusNotifierItem",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.kde.StatusNotifierItem", name),
        ))
        .unwrap();
        reply.body().deserialize::<OwnedValue>().unwrap()
    }

    /// The rows as `menu` gives them for `state`.
    fn assert_matches(rows: &[Row], state: &TrayState) {
        let want = menu(state);
        assert_eq!(rows.len(), want.len(), "{rows:?} for {want:?}");
        for (row, e) in rows.iter().zip(&want) {
            assert_eq!(row.separator, *e == Entry::Separator, "{row:?} {e:?}");
            if *e != Entry::Separator {
                assert_eq!(row.label, e.label(), "{row:?}");
                assert_eq!(row.enabled, e.enabled(), "{row:?}");
            }
            assert_eq!(
                row.checked,
                matches!(e, Entry::PauseAll(_)).then_some(*e == Entry::PauseAll(true))
            );
        }
    }

    fn next(rx: &async_channel::Receiver<Command>) -> Command {
        until("a command", || rx.try_recv().ok())
    }

    type Items = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

    /// A panel's watcher on the bus, and the items registered with it.
    fn watcher() -> (zbus::Connection, Items) {
        let items = Items::default();
        let conn = zbus::block_on(async {
            zbus::connection::Builder::session()
                .unwrap()
                .name("org.kde.StatusNotifierWatcher")
                .unwrap()
                .serve_at("/StatusNotifierWatcher", Watcher { items: items.clone() })
                .unwrap()
                .build()
                .await
                .unwrap()
        });
        (conn, items)
    }

    fn sni_child() {
        let (watcher, items) = watcher();
        let (tx, rx) = async_channel::unbounded();
        let state = TrayState {
            running: 3,
            waiting: 5,
            ..open_state()
        };
        let tray = tray::start(&state, tx).expect("the item starts");
        let item = until("the item registers", || items.lock().unwrap().first().cloned());
        until("shown", || tray.shown().then_some(()));

        // what a panel reads: the title and tooltip say only "Mezzotint", the icon is the installed glyph's name
        assert_eq!(
            String::try_from(property(&watcher, &item, "Title")).unwrap(),
            "Mezzotint"
        );
        let tip: ToolTip = property(&watcher, &item, "ToolTip").try_into().unwrap();
        assert_eq!((tip.2.as_str(), tip.3.as_str()), ("Mezzotint", ""));
        assert_eq!(
            String::try_from(property(&watcher, &item, "IconName")).unwrap(),
            "mezzotint-tray-symbolic"
        );
        let pixmaps: Vec<Pixmap> = property(&watcher, &item, "IconPixmap").try_into().unwrap();
        assert!(
            !pixmaps.is_empty(),
            "a fallback pixmap for panels without the installed icon"
        );
        for (w, h, argb) in &pixmaps {
            assert_eq!(argb.len(), usize::try_from(w * h * 4).unwrap());
        }

        let (revision, layout) = rows(&watcher, &item);
        assert_matches(&layout, &state);
        assert!(
            layout
                .iter()
                .any(|r| r.label == "Downloading 3 · 5 waiting" && !r.enabled)
        );

        // a click on Pause everything arrives as a command; the icon's own click is Open
        let pause = layout.iter().find(|r| r.label == "Pause everything").unwrap().id;
        zbus::block_on(watcher.call_method(
            Some(item.as_str()),
            "/MenuBar",
            Some("com.canonical.dbusmenu"),
            "Event",
            &(pause, "clicked", Value::from(0i32), 0u32),
        ))
        .unwrap();
        assert_eq!(next(&rx), Command::PauseAll(true));
        zbus::block_on(watcher.call_method(
            Some(item.as_str()),
            "/StatusNotifierItem",
            Some("org.kde.StatusNotifierItem"),
            "Activate",
            &(0i32, 0i32),
        ))
        .unwrap();
        assert_eq!(next(&rx), Command::Open);

        // the same state changes nothing; a new one is what the panel reads next
        tray.update(&state);
        assert_eq!(rows(&watcher, &item).0, revision, "unchanged");
        let paused = TrayState {
            paused_all: true,
            ..state.clone()
        };
        tray.update(&paused);
        let layout = until("the paused menu", || {
            let (_, l) = rows(&watcher, &item);
            l.iter().any(|r| r.label == "Everything paused").then_some(l)
        });
        assert_matches(&layout, &paused);
        // under the cover: Open and Quit only (plain library), no count
        let covered = TrayState {
            covered: true,
            ..state.clone()
        };
        tray.update(&covered);
        let layout = until("the covered menu", || {
            let (_, l) = rows(&watcher, &item);
            (l.len() == 3).then_some(l)
        });
        assert_matches(&layout, &covered);
        // the plain glyph's name when Plain tray icon is on
        tray.update(&TrayState {
            plain_icon: true,
            ..covered
        });
        until("the plain icon", || {
            (String::try_from(property(&watcher, &item, "IconName")).unwrap() == "mezzotint-tray-plain-symbolic")
                .then_some(())
        });
    }

    #[test]
    fn sni_layout_counts_only() {
        on_private_bus("tray::sni::sni_layout_counts_only", sni_child);
    }

    /// At login Mezzotint may start before the panel: with no watcher the tray isn't shown (closing the window
    /// would quit), and once a watcher comes the item registers with it and shows.
    fn late_watcher_child() {
        let (tx, _rx) = async_channel::unbounded();
        let tray = tray::start(&open_state(), tx).expect("the tray thread starts");
        // time for the thread to look for a watcher (and find none) before one comes
        std::thread::sleep(Duration::from_millis(300));
        assert!(!tray.shown(), "no watcher on the bus: not shown");
        let (_watcher, items) = watcher();
        until("the item registers with the late watcher", || {
            items.lock().unwrap().first().cloned()
        });
        until("shown", || tray.shown().then_some(()));
    }

    #[test]
    fn tray_waits_for_a_late_watcher() {
        on_private_bus("tray::sni::tray_waits_for_a_late_watcher", late_watcher_child);
    }
}
