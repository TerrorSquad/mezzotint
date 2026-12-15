//! One running window per user: the socket in a user-only folder, a second launch handing over and exiting, stale
//! and hung sockets, and limits on what the socket reads. No test waits longer than about 2 s.
#![allow(clippy::unwrap_used)]

use mezzotint_app::instance::{
    HandOff, InstanceError, LIBRARY_BUSY, LibraryBusy, Listener, hand_off, library_busy, listen, lock_library,
    runtime_dir, socket_path,
};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_string()).collect()
}

fn listening(dir: &Path) -> (Listener, async_channel::Receiver<Vec<String>>) {
    let (tx, rx) = async_channel::unbounded();
    (listen(dir, tx).unwrap(), rx)
}

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

/// Sends raw bytes and returns the answer (empty for none).
fn raw(dir: &Path, bytes: &[u8]) -> Vec<u8> {
    let mut s = UnixStream::connect(socket_path(dir)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let _ = s.write_all(bytes);
    let _ = s.shutdown(std::net::Shutdown::Write);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    out
}

/// The variable the fallback folder is found from: `TMPDIR` on Linux, `HOME` on macOS.
const FALLBACK_VAR: &str = if cfg!(target_os = "macos") { "HOME" } else { "TMPDIR" };

/// Where the fallback folder goes under `base` (the value of `FALLBACK_VAR`).
fn fallback(base: &Path) -> std::path::PathBuf {
    if cfg!(target_os = "macos") {
        base.join("Library/Caches/mezzotint")
    } else {
        base.join(format!("mezzotint-{}", rustix::process::getuid().as_raw()))
    }
}

#[test]
fn runtime_dir_modes() {
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path().to_str().unwrap().to_string();
    let dir = runtime_dir(&|k: &str| (k == FALLBACK_VAR).then(|| t.clone())).unwrap();
    assert_eq!(dir, fallback(tmp.path()));
    assert_eq!(mode(&dir), 0o700);
    // a second start finds it again
    assert_eq!(
        runtime_dir(&|k: &str| (k == FALLBACK_VAR).then(|| t.clone())).unwrap(),
        dir
    );
    let (_l, _rx) = listening(&dir);
    assert_eq!(mode(&socket_path(&dir)), 0o600);
    // MEZZOTINT_RUNTIME_DIR wins over XDG_RUNTIME_DIR and the fallback
    let own = tmp.path().join("own");
    let o = own.to_str().unwrap().to_string();
    let env = |k: &str| match k {
        "MEZZOTINT_RUNTIME_DIR" => Some(o.clone()),
        "XDG_RUNTIME_DIR" | "TMPDIR" | "HOME" => Some(t.clone()),
        _ => None,
    };
    assert_eq!(runtime_dir(&env).unwrap(), own);
    assert_eq!(mode(&own), 0o700);
}

#[test]
fn foreign_fallback_dir_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let t = tmp.path().to_str().unwrap().to_string();
    let dir = fallback(tmp.path());
    std::fs::DirBuilder::new()
        .mode(0o755)
        .recursive(true)
        .create(&dir)
        .unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let got = runtime_dir(&|k: &str| (k == FALLBACK_VAR).then(|| t.clone()));
    assert!(matches!(got, Err(InstanceError::Unsafe(_))), "{got:?}");
    // a link planted where the folder goes isn't followed
    std::fs::remove_dir(&dir).unwrap();
    let real = tmp.path().join("real");
    std::fs::DirBuilder::new().mode(0o700).create(&real).unwrap();
    std::os::unix::fs::symlink(&real, &dir).unwrap();
    let got = runtime_dir(&|k: &str| (k == FALLBACK_VAR).then(|| t.clone()));
    assert!(matches!(got, Err(InstanceError::Unsafe(_))), "{got:?}");
}

#[test]
fn hand_off_delivers() {
    let d = tempfile::tempdir().unwrap();
    let (_l, rx) = listening(d.path());
    assert_eq!(hand_off(d.path(), &strings(&["a", "b"])), HandOff::Delivered);
    assert_eq!(rx.recv_blocking().unwrap(), strings(&["a", "b"]));
    // an argument with a newline can't be framed: left out, the rest delivered
    assert_eq!(hand_off(d.path(), &strings(&["x\ny", "c"])), HandOff::Delivered);
    assert_eq!(rx.recv_blocking().unwrap(), strings(&["c"]));
}

#[test]
fn not_running() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(hand_off(d.path(), &strings(&["a"])), HandOff::NotRunning);
}

#[test]
fn stale_socket_replaced() {
    let d = tempfile::tempdir().unwrap();
    // a crashed instance's socket: the file is there, nothing listens
    drop(UnixListener::bind(socket_path(d.path())).unwrap());
    assert!(socket_path(d.path()).exists());
    assert_eq!(hand_off(d.path(), &[]), HandOff::NotRunning);
    let (_l, rx) = listening(d.path());
    assert_eq!(hand_off(d.path(), &strings(&["a"])), HandOff::Delivered);
    assert_eq!(rx.recv_blocking().unwrap(), strings(&["a"]));
}

#[test]
fn two_listeners_refused() {
    let d = tempfile::tempdir().unwrap();
    let (_l, rx) = listening(d.path());
    let (tx2, rx2) = async_channel::unbounded();
    assert!(matches!(listen(d.path(), tx2), Err(InstanceError::Running)));
    // the probe asked without a message: it didn't bring the first window forward, which still has its socket
    assert!(rx2.is_empty());
    assert_eq!(hand_off(d.path(), &strings(&["a"])), HandOff::Delivered);
    assert_eq!(rx.recv_blocking().unwrap(), strings(&["a"]));
}

#[test]
fn hung_instance_refuses_second() {
    let d = tempfile::tempdir().unwrap();
    let hung = UnixListener::bind(socket_path(d.path())).unwrap();
    let (release, released) = std::sync::mpsc::channel::<()>();
    // accepts every connection and holds it, answering none, until the test is done
    let t = std::thread::spawn(move || {
        hung.set_nonblocking(true).unwrap();
        let mut held = Vec::new();
        while released.try_recv().is_err() {
            if let Ok((s, _)) = hung.accept() {
                held.push(s);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let start = Instant::now();
    assert_eq!(hand_off(d.path(), &strings(&["a"])), HandOff::NoAnswer);
    let took = start.elapsed();
    assert!(
        took >= Duration::from_millis(1900) && took < Duration::from_millis(2400),
        "{took:?}"
    );
    // nor does listen take a hung instance's socket for stale and start a second engine beside it
    let (tx, _rx) = async_channel::unbounded();
    assert!(matches!(listen(d.path(), tx), Err(InstanceError::Running)));
    assert!(socket_path(d.path()).exists());
    release.send(()).unwrap();
    t.join().unwrap();
}

#[test]
fn client_caps_what_it_sends() {
    let d = tempfile::tempdir().unwrap();
    let (_l, rx) = listening(d.path());
    let long = "a".repeat(400 << 10);
    let args = vec![long.clone(), long.clone(), long.clone(), "b".into()];
    assert_eq!(hand_off(d.path(), &args), HandOff::Delivered);
    assert_eq!(rx.recv_blocking().unwrap(), vec![long.clone(), long]);
}

#[test]
fn open_runtime_dir_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("rt");
    std::fs::DirBuilder::new().mode(0o755).create(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let d = dir.to_str().unwrap().to_string();
    for var in ["MEZZOTINT_RUNTIME_DIR", "MEZZOTINT_RUNTIME_DIR", "XDG_RUNTIME_DIR"] {
        let got = runtime_dir(&|k: &str| (k == var).then(|| d.clone()));
        assert!(matches!(got, Err(InstanceError::Unsafe(_))), "{var}: {got:?}");
    }
    // a launch with that folder starts alone: nothing is sent to what listens there
    let (_l, rx) = listening(&dir);
    let mut child = binary(&dir, &["https://example.com/g/1"]).spawn().unwrap();
    wait(&mut child, Duration::from_secs(2));
    let mut err = String::new();
    child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert!(err.contains("starting without handing over"), "{err}");
    assert!(rx.is_empty(), "the launch handed over through an open folder");
}

#[test]
fn oversized_and_slow_messages_dropped() {
    let d = tempfile::tempdir().unwrap();
    let (_l, rx) = listening(d.path());
    // over 1 MiB: no answer, nothing sent on
    let mut big = b"mezzotint 1\n".to_vec();
    big.extend(std::iter::repeat_n(b'a', 2 << 20));
    big.push(b'\n');
    assert_eq!(raw(d.path(), &big), b"");
    // no version line: no answer, nothing sent on
    assert_eq!(raw(d.path(), b"https://example.com/\n"), b"");
    assert!(rx.is_empty());
    // a client that stalls past the limit is dropped, and doesn't hold up one served meanwhile
    let mut slow = UnixStream::connect(socket_path(d.path())).unwrap();
    slow.write_all(b"mezzotint 1\nslow").unwrap();
    let start = Instant::now();
    assert_eq!(hand_off(d.path(), &strings(&["quick"])), HandOff::Delivered);
    assert!(start.elapsed() < Duration::from_millis(500));
    assert_eq!(rx.recv_blocking().unwrap(), strings(&["quick"]));
    slow.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let mut answer = Vec::new();
    let _ = slow.read_to_end(&mut answer);
    assert_eq!(answer, b"", "the stalled client got an answer");
    let waited = start.elapsed();
    assert!(waited < Duration::from_millis(2500), "dropped after {waited:?}");
    assert!(rx.is_empty());
}

#[test]
fn listener_drop_removes_socket() {
    let d = tempfile::tempdir().unwrap();
    let (l, _rx) = listening(d.path());
    assert!(socket_path(d.path()).exists());
    drop(l);
    assert!(!socket_path(d.path()).exists());
    assert_eq!(hand_off(d.path(), &[]), HandOff::NotRunning);
    // a socket replaced by a later instance is left alone
    let (l, _rx) = listening(d.path());
    std::fs::remove_file(socket_path(d.path())).unwrap();
    let other = UnixListener::bind(socket_path(d.path())).unwrap();
    drop(l);
    assert!(socket_path(d.path()).exists());
    drop(other);
}

/// A temp folder as a runtime folder must be: 0700 (tempfile's own mode follows the umask).
fn private_dir() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    std::fs::set_permissions(d.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    d
}

fn binary(runtime: &Path, args: &[&str]) -> Command {
    warm_up();
    let mut c = Command::new(env!("CARGO_BIN_EXE_mezzotint"));
    // no display either: a launch that tried to open a window would fail rather than show one
    c.args(args)
        .env("MEZZOTINT_RUNTIME_DIR", runtime)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    c
}

/// Launches the freshly built binary once, untimed: macOS checks a new executable on its first launch (seconds for
/// one this size), which the 2 s hand-off limit is not about.
fn warm_up() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = Command::new(env!("CARGO_BIN_EXE_mezzotint"))
            .arg("--help")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

/// Waits up to `limit` for the child to end.
fn wait(child: &mut std::process::Child, limit: Duration) -> Option<std::process::ExitStatus> {
    let start = Instant::now();
    while start.elapsed() < limit {
        if let Some(s) = child.try_wait().unwrap() {
            return Some(s);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    None
}

#[test]
fn second_launch_hands_off() {
    let d = private_dir();
    let (_l, rx) = listening(d.path());
    let link = "mezzotint://send?urls=https%3A%2F%2Fexample.com%2Fg%2F1";
    let mut child = binary(d.path(), &[link]).spawn().unwrap();
    let status = wait(&mut child, Duration::from_secs(2)).expect("the second launch exits within 2 s");
    assert!(status.success(), "{status:?}");
    assert_eq!(rx.recv_blocking().unwrap(), strings(&[link]));
}

#[test]
fn unknown_flag_exits_2() {
    let d = private_dir();
    let out = binary(d.path(), &["--nope"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("usage: mezzotint"));
    // never got as far as the socket
    assert!(!socket_path(d.path()).exists());
}

#[test]
fn no_web_server() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let needles = [
        "TcpListener",
        "tiny_http",
        "hyper::server",
        "axum",
        "actix",
        "warp::",
        "rouille",
        "bind(\"127.",
        "bind(\"0.0.0.0",
        "bind(\"[::",
        "bind((",
        "SocketAddr::from(([",
    ];
    let mut found = Vec::new();
    for krate in ["mezzotint-core", "mezzotint-app"] {
        let mut stack = vec![root.join(krate).join("src")];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    found.extend(
                        needles
                            .iter()
                            .filter(|n| text.contains(**n))
                            .map(|n| format!("{}: {n}", p.display())),
                    );
                }
            }
        }
        let manifest = std::fs::read_to_string(root.join(krate).join("Cargo.toml")).unwrap();
        for server in [
            "tiny_http",
            "tiny-http",
            "axum",
            "actix-web",
            "warp",
            "rouille",
            "hyper",
        ] {
            if manifest.lines().any(|l| l.trim_start().starts_with(server)) {
                found.push(format!("{krate}/Cargo.toml: {server}"));
            }
        }
    }
    assert!(found.is_empty(), "a listening server in Mezzotint: {found:?}");
}

#[test]
fn socket_path_too_long_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let long = tmp.path().join("x".repeat(110));
    let l = long.to_str().unwrap().to_string();
    let got = runtime_dir(&|k: &str| (k == "MEZZOTINT_RUNTIME_DIR").then(|| l.clone()));
    match got {
        Err(InstanceError::Unsafe(why)) => assert!(why.contains("longer than the system allows"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(!long.exists(), "nothing made for a socket that can't be bound");
}

#[test]
fn library_lock_one_holder() {
    let d = tempfile::tempdir().unwrap();
    assert!(!library_busy(d.path()));
    assert!(!d.path().join("mezzotint").exists(), "looking writes nothing");
    let held = lock_library(d.path()).unwrap().expect("this folder takes locks");
    assert!(d.path().join("mezzotint/lock").is_file());
    // flock is per open file, so a second open here stands in for a second process
    assert_eq!(lock_library(d.path()).unwrap_err(), LibraryBusy);
    assert!(library_busy(d.path()));
    drop(held);
    assert!(!library_busy(d.path()));
    assert!(lock_library(d.path()).unwrap().is_some(), "free again once let go");
    // a data folder that vanished isn't made again around the lock
    let gone = d.path().join("gone");
    assert!(matches!(lock_library(&gone), Ok(None)));
    assert!(!gone.exists());
}

#[test]
fn links_for_a_held_library_without_socket_exit() {
    let tmp = tempfile::tempdir().unwrap();
    // an open runtime folder: no socket, so the launch can't hand over
    let rt = tmp.path().join("rt");
    std::fs::DirBuilder::new().mode(0o755).create(&rt).unwrap();
    std::fs::set_permissions(&rt, std::fs::Permissions::from_mode(0o755)).unwrap();
    let data = tmp.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let _held = lock_library(&data).unwrap().unwrap();
    let mut c = binary(&rt, &["https://example.com/g/1"]);
    let out = c
        .env("DATA_DIR", &data)
        .env_remove("MEZZOTINT_DATA_DIR")
        .env_remove("MEZZOTINT_DATA_DIR")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains(LIBRARY_BUSY));
}

/// Started by a browser as the extension's host, the window program reads one frame, hands its web addresses to the
/// running window and writes one framed answer, and nothing else: no window, nothing on stderr, no file opened.
#[test]
fn browser_launch_is_the_host() {
    use mezzotint_core::native_host::{FIREFOX_ID, read_frame, write_frame};
    let d = private_dir();
    let (_l, rx) = listening(d.path());
    let picture = d.path().join("a.png");
    std::fs::write(&picture, b"png").unwrap();
    let msg = serde_json::json!({ "urls": ["https://example.com/g/1", format!("file://{}", picture.display())] });
    let run = |args: &[&str]| {
        let mut child = binary(d.path(), args).stdin(Stdio::piped()).spawn().unwrap();
        let mut input = Vec::new();
        write_frame(&mut input, msg.to_string().as_bytes()).unwrap();
        child.stdin.take().unwrap().write_all(&input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
        let mut stdout = std::io::Cursor::new(out.stdout);
        let reply: serde_json::Value = serde_json::from_slice(&read_frame(&mut stdout).unwrap()).unwrap();
        assert_eq!(
            usize::try_from(stdout.position()).unwrap(),
            stdout.get_ref().len(),
            "one frame and nothing after"
        );
        reply
    };
    for args in [
        &["chrome-extension://abcdefghijklmnopabcdefghijklmnop/"][..],
        &["/x/io.github.terrorsquad.mezzotint.json", FIREFOX_ID],
    ] {
        assert_eq!(run(args), serde_json::json!({ "ok": true, "sent": 1, "ignored": 1 }));
        assert_eq!(rx.try_recv().unwrap(), strings(&["https://example.com/g/1"]));
    }
}
