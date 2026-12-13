//! Download progress on the Dock: the fraction, what is worth sending, and the Linux signal on a private bus.
#![allow(clippy::unwrap_used)]

use mezzotint_app::dock::{Throttle, fraction};
use mezzotint_core::download::job::{Counts, JobStatus, JobSummary};
use std::time::Duration;

fn job(status: JobStatus, saved: u64, total: u64) -> JobSummary {
    JobSummary {
        id: "j".into(),
        url: "https://example.com/g".into(),
        title: "t".into(),
        status,
        error: None,
        reason: None,
        stated: None,
        counts: Counts {
            saved,
            total,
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

#[test]
fn fraction_table() {
    let jobs = [job(JobStatus::Running, 3, 10), job(JobStatus::Queued, 1, 10)];
    // idle: no jobs, or only finished ones
    assert_eq!(fraction(&[], false, false, false), None);
    assert_eq!(fraction(&[job(JobStatus::Done, 10, 10)], false, false, false), None);
    // running and waiting jobs add up: 4 of 20
    assert_eq!(fraction(&jobs, false, false, false), Some(0.2));
    // a job that doesn't know its pictures yet shows nothing
    assert_eq!(fraction(&[job(JobStatus::Running, 0, 0)], false, false, false), None);
    // paused, locked and covered show nothing
    assert_eq!(fraction(&jobs, true, false, false), None);
    assert_eq!(fraction(&jobs, false, true, false), None);
    assert_eq!(fraction(&jobs, false, false, true), None);
}

#[test]
fn dock_throttled() {
    let mut t = Throttle::default();
    let mut sent = 0;
    // ten updates inside a second, each a new percent: one goes out
    for i in 0..10u32 {
        let f = 0.1 + 0.05 * f32::from(u8::try_from(i).unwrap());
        if t.offer(Some(f), Duration::from_millis(u64::from(i) * 90)).is_some() {
            sent += 1;
        }
    }
    assert_eq!(sent, 1);
    // the next second catches up with where it is now, and the same percent again sends nothing
    assert_eq!(t.offer(Some(0.55), Duration::from_millis(1100)), Some(Some(55)));
    assert_eq!(t.offer(Some(0.551), Duration::from_millis(2500)), None);
    // clearing is never held back
    assert_eq!(t.offer(None, Duration::from_millis(2600)), Some(None));
    assert_eq!(t.offer(None, Duration::from_millis(2700)), None);
}

#[cfg(target_os = "linux")]
mod bus {
    use mezzotint_app::dock;
    use std::collections::HashMap;
    use std::time::Duration;
    use zbus::zvariant::OwnedValue;

    const CHILD: &str = "MEZZOTINT_DOCK_TEST_CHILD";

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
        let mut line = String::new();
        std::io::BufReader::new(bus.daemon.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        Some(bus)
    }

    /// The test again in a child whose session bus is a private one (setting the variable here would need `unsafe`).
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

    /// Every `LauncherEntry` signal on the bus, as (the entry's address, its properties).
    fn listen() -> std::sync::mpsc::Receiver<(String, HashMap<String, OwnedValue>)> {
        use futures_lite::StreamExt as _;
        let conn = zbus::block_on(zbus::Connection::session()).unwrap();
        let rule = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface("com.canonical.Unity.LauncherEntry")
            .unwrap()
            .build();
        let mut stream = zbus::block_on(zbus::MessageStream::for_match_rule(rule, &conn, None)).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _keep = conn;
            zbus::block_on(async {
                while let Some(Ok(msg)) = stream.next().await {
                    if let Ok(body) = msg.body().deserialize::<(String, HashMap<String, OwnedValue>)>() {
                        let _ = tx.send(body);
                    }
                }
            });
        });
        rx
    }

    fn next(
        rx: &std::sync::mpsc::Receiver<(String, HashMap<String, OwnedValue>)>,
    ) -> (String, HashMap<String, f64>, bool) {
        let (entry, props) = rx.recv_timeout(Duration::from_secs(10)).expect("a signal");
        let mut keys: Vec<_> = props.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["progress", "progress-visible"], "nothing else goes out");
        let progress = f64::try_from(&props["progress"]).unwrap();
        let visible = bool::try_from(&props["progress-visible"]).unwrap();
        (entry, HashMap::from([("progress".to_string(), progress)]), visible)
    }

    fn signal_child() {
        let rx = listen();
        dock::show(Some(0.5));
        let (entry, p, visible) = next(&rx);
        assert_eq!(entry, "application://io.github.TerrorSquad.Mezzotint.desktop");
        assert!((p["progress"] - 0.5).abs() < 1e-9 && visible);
    }

    #[test]
    fn launcher_entry_signal() {
        on_private_bus("dock::bus::launcher_entry_signal", signal_child);
    }

    fn quit_child() {
        let rx = listen();
        dock::show(Some(0.4));
        assert!(next(&rx).2);
        // clear waits until the signal has gone out
        dock::clear();
        let (_, _, visible) = next(&rx);
        assert!(!visible, "quit clears the icon");
    }

    #[test]
    fn dock_cleared_on_quit() {
        on_private_bus("dock::bus::dock_cleared_on_quit", quit_child);
    }
}
