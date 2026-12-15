//! `mezzotint-cli` run as a program: its JSON shapes, search, tags written through the organise code, export, and
//! `download` handing its addresses to a running Mezzotint or downloading itself under the library's lock, and hidden
//! galleries left out. The key is never an argument and never reaches the output; bad arguments never panic.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::instance::{HELLO, OK, lock_library, socket_path};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::passphrase::{self, Params};
use mezzotint_core::sealed::SEALED_MAGIC;
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const PASS: &str = "correct horse battery";
const FAST: Params = Params { m_kib: 64, t: 1, p: 1 };

struct Run {
    code: i32,
    out: String,
    err: String,
}

impl Run {
    fn json(&self) -> Value {
        serde_json::from_str(&self.out).unwrap_or_else(|e| panic!("{e}: {}\n{}", self.out, self.err))
    }
}

/// A temp folder with a library (`data`) and a private runtime folder, so no Mezzotint running on this machine is
/// ever reached.
struct Lib {
    d: tempfile::TempDir,
    data: PathBuf,
    runtime: PathBuf,
}

impl Lib {
    fn fixture(name: &str) -> Lib {
        let lib = Lib::empty();
        std::fs::remove_dir_all(&lib.data).unwrap();
        common::fixture_library(name, &lib.data);
        lib
    }

    fn empty() -> Lib {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        std::fs::create_dir_all(data.join("images")).unwrap();
        let runtime = d.path().join("run");
        std::fs::DirBuilder::new().mode(0o700).create(&runtime).unwrap();
        Lib { d, data, runtime }
    }

    /// The CLI on this library, with only the variables given (and the runtime folder), `stdin` as its input.
    fn cli(&self, args: &[&str], env: &[(&str, &str)], stdin: Option<&str>) -> Run {
        let mut c = Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"));
        c.env_clear()
            .env("MEZZOTINT_RUNTIME_DIR", &self.runtime)
            .arg("--data")
            .arg(&self.data)
            .args(args)
            .envs(env.iter().copied())
            .current_dir(self.d.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        if let Some(s) = stdin {
            // the CLI reads only what it needs: a long input meets a closed pipe
            let _ = input.write_all(s.as_bytes());
        }
        drop(input);
        let o = child.wait_with_output().unwrap();
        Run {
            code: o.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&o.stdout).into_owned(),
            err: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    fn json(&self, args: &[&str]) -> Run {
        let mut all = vec!["--json"];
        all.extend_from_slice(args);
        self.cli(&all, &[], None)
    }

    fn gallery(&self, name: &str) -> PathBuf {
        self.data.join("images").join(name)
    }
}

use std::os::unix::fs::DirBuilderExt;

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap()
}

/// A listener standing in for the running window: the one message it reads, answered `ok`.
fn window(runtime: &Path) -> std::thread::JoinHandle<String> {
    let socket = UnixListener::bind(socket_path(runtime)).unwrap();
    std::thread::spawn(move || {
        let (mut s, _) = socket.accept().unwrap();
        let mut buf = String::new();
        s.read_to_string(&mut buf).unwrap();
        s.write_all(OK).unwrap();
        buf
    })
}

#[test]
fn cli_json_shapes() {
    let lib = Lib::fixture("plain");
    let shots: Vec<(&str, Vec<&str>)> = vec![
        ("ls", vec!["ls"]),
        ("show", vec!["show", "alpha"]),
        ("search", vec!["search", "tag:beach"]),
        ("search_pictures", vec!["search", "starred", "--pictures"]),
        ("tags", vec!["tags", "alpha"]),
        (
            "tag",
            vec!["tag", "alpha", "beta", "--add", "Sunset", "--remove", "summer"],
        ),
        ("error", vec!["show", "nope"]),
    ];
    for (name, args) in shots {
        let r = lib.json(&args);
        assert_eq!(r.code, i32::from(name == "error"), "{name}: {}", r.err);
        insta::assert_snapshot!(format!("cli_{name}"), pretty(&r.json()));
    }
    let out = tempfile::tempdir().unwrap();
    let r = lib.json(&["export", "alpha", "--to", out.path().to_str().unwrap()]);
    assert_eq!(r.code, 0, "{}", r.err);
    insta::assert_snapshot!("cli_export", pretty(&r.json()));
    let w = window(&lib.runtime);
    let r = lib.json(&["download", "https://example.org/g/1", "ftp://example.org/x"]);
    assert_eq!(r.code, 0, "{}", r.err);
    w.join().unwrap();
    insta::assert_snapshot!("cli_download_handed", pretty(&r.json()));
}

#[test]
fn cli_text_lines() {
    let lib = Lib::fixture("plain");
    let r = lib.cli(&["ls"], &[], None);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(
        r.out.lines().any(|l| l.starts_with("Beta Gallery\t2 pictures\t")),
        "{}",
        r.out
    );
    let r = lib.cli(&["tags", "alpha"], &[], None);
    assert_eq!(r.out, "beach\nsummer\n");
    let r = lib.cli(&["show", "nope"], &[], None);
    assert_eq!((r.code, r.out.as_str()), (1, ""));
    assert!(r.err.contains("no gallery nope"), "{}", r.err);
}

#[test]
fn cli_search() {
    let lib = Lib::fixture("plain");
    let names = |v: &Value, key: &str| -> Vec<String> {
        v[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["name"].as_str().unwrap_or_default().to_string())
            .collect()
    };
    let r = lib.json(&["search", "tag:beach"]);
    assert_eq!(names(&r.json(), "galleries"), ["alpha"]);
    // the words join as one query
    let r = lib.json(&["search", "-tag:beach", "count:2"]);
    assert_eq!(names(&r.json(), "galleries"), ["beta", "gamma"]);
    let r = lib.json(&["search", "starred", "--pictures"]);
    let pictures: Vec<(String, String)> = r.json()["pictures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["gallery"].as_str().unwrap().into(),
                p["file"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert_eq!(
        pictures,
        [
            ("alpha".to_string(), "ebd65cf2998e.jpg".to_string()),
            ("alpha".to_string(), "dbe99f156b45.png".to_string())
        ]
    );
    let r = lib.cli(&["search", "starred", "--pictures"], &[], None);
    assert_eq!(r.out, "alpha\tebd65cf2998e.jpg\nalpha\tdbe99f156b45.png\n");
    // a query that doesn't parse is the caller's mistake
    let r = lib.json(&["search", "sitee:x"]);
    assert_eq!(r.code, 2, "{}", r.out);
    assert_eq!(r.json()["error"]["kind"], "usage");
}

#[test]
fn cli_tag_writes_through_organise() {
    let lib = Lib::fixture("plain");
    let tags = lib.gallery("alpha").join("tags.json");
    std::fs::write(&tags, r#"["beach","summer",{"by":"another tool"}]"#).unwrap();
    let r = lib.json(&["tag", "alpha", "--add", "Sunset, dogs", "--remove", "SUMMER"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert_eq!(r.json()["tagged"][0]["tags"], json!(["beach", "sunset", "dogs"]));
    let on_disk: Value = serde_json::from_slice(&std::fs::read(&tags).unwrap()).unwrap();
    assert_eq!(
        on_disk,
        json!(["beach", "sunset", "dogs", {"by": "another tool"}]),
        "unknown entries kept"
    );
    // sealed with a key, as every write is
    let keyed = Lib::fixture("keyed");
    let lib_open = OpenLibrary::open(keyed.data.clone(), &|_| None, Some(Key::parse(K1).unwrap())).unwrap();
    lib_open.sync().unwrap();
    let first = lib_open.galleries().unwrap().into_iter().find(|g| g.count > 0).unwrap();
    drop(lib_open);
    let r = keyed.cli(&["--key-stdin", "tag", &first.name, "--add", "kept"], &[], Some(K1));
    assert_eq!(r.code, 0, "{}", r.err);
    let bytes = std::fs::read(keyed.gallery(&first.name).join("tags.json")).unwrap();
    assert!(bytes.starts_with(SEALED_MAGIC), "sealed");
    let r = keyed.cli(&["--key-stdin", "tags", &first.name], &[], Some(K1));
    assert!(r.out.lines().any(|l| l == "kept"), "{}", r.out);
}

#[test]
fn cli_tag_refused_while_open() {
    let lib = Lib::fixture("plain");
    let tags = lib.gallery("alpha").join("tags.json");
    let before = std::fs::read(&tags).unwrap();
    let held = lock_library(&lib.data).unwrap().unwrap();
    let r = lib.json(&["tag", "alpha", "--add", "x"]);
    assert_eq!(r.code, 4, "{}", r.out);
    assert_eq!(r.json()["error"]["kind"], "busy");
    assert_eq!(std::fs::read(&tags).unwrap(), before, "nothing written");
    // reading and exporting work beside it
    assert_eq!(lib.json(&["tags", "alpha"]).code, 0);
    let out = tempfile::tempdir().unwrap();
    assert_eq!(
        lib.json(&["export", "alpha", "--to", out.path().to_str().unwrap()])
            .code,
        0
    );
    // a headless download is a write too: nothing listens, so it would run the engine
    let r = lib.json(&["download", "https://example.org/g/1"]);
    assert_eq!(r.code, 4, "{}", r.out);
    drop(held);
    assert_eq!(lib.json(&["tag", "alpha", "--add", "x"]).code, 0);
}

#[test]
fn cli_export() {
    let lib = Lib::fixture("plain");
    let out = tempfile::tempdir().unwrap();
    let r = lib.json(&["export", "alpha", "Beta Gallery", "--to", out.path().to_str().unwrap()]);
    assert_eq!(r.code, 0, "{}", r.err);
    let made: Vec<(String, u64)> = r.json()["exported"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["gallery"].as_str().unwrap().into(), e["files"].as_u64().unwrap()))
        .collect();
    assert_eq!(made, [("alpha".to_string(), 5), ("beta".to_string(), 2)]);
    let mut names: Vec<String> = std::fs::read_dir(out.path().join("alpha"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names.len(), 5);
    assert!(names[0].starts_with("0001."), "{names:?}");
    assert!(out.path().join("Beta Gallery").is_dir());
    // inside the library is refused
    let r = lib.json(&["export", "alpha", "--to", lib.data.to_str().unwrap()]);
    assert_eq!(r.code, 1);
    let r = lib.json(&["export", "alpha"]);
    assert_eq!(r.code, 2, "--to is needed");
}

/// The CLI shows the usual view, as the window does (ADR 0019): a hidden gallery is left out of `ls` and `search`, and
/// named, it answers as a missing one does. There is no reveal. Marks that can't be read hide everything, and it says
/// so on stderr.
#[test]
fn cli_hidden_left_out() {
    let lib = Lib::fixture("plain");
    {
        let l = OpenLibrary::open(lib.data.clone(), &|_: &str| None, None).unwrap();
        l.sync().unwrap();
        l.apply(&mezzotint_core::edits::Edit::Hide(vec![("alpha".into(), true)]), 0)
            .unwrap();
    }
    let names = |r: &Run, list: &str| -> Vec<String> {
        assert_eq!(r.code, 0, "{}", r.err);
        r.json()[list]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| {
                g[if list == "galleries" { "name" } else { "gallery" }]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect()
    };
    assert_eq!(names(&lib.json(&["ls"]), "galleries"), ["beta", "delta", "gamma"]);
    assert_eq!(
        names(&lib.json(&["search", "tag:beach"]), "galleries"),
        Vec::<String>::new()
    );
    assert_eq!(
        names(&lib.json(&["search", "starred", "--pictures"]), "pictures"),
        Vec::<String>::new()
    );
    let out = tempfile::tempdir().unwrap();
    let to = out.path().to_str().unwrap();
    for args in [
        vec!["show", "alpha"],
        vec!["tags", "alpha"],
        vec!["tag", "alpha", "--add", "x"],
        vec!["export", "alpha", "--to", to],
    ] {
        let r = lib.cli(&args, &[], None);
        assert_eq!(r.code, 1, "{args:?}: {}", r.err);
        assert!(r.err.contains("no gallery alpha"), "{args:?}: {}", r.err);
    }
    // the marks damaged: nothing lists, and the CLI says why
    let labels = lib.data.join("mezzotint/labels.json");
    let mut raw = std::fs::read(&labels).unwrap();
    raw.pop();
    std::fs::write(&labels, raw).unwrap();
    let r = lib.json(&["ls"]);
    assert_eq!(names(&r, "galleries"), Vec::<String>::new());
    assert!(r.err.contains("hidden galleries"), "{}", r.err);
}

/// The fake site's gallery and a library whose settings keep the gaps short.
fn site_library(prefs: Option<&Value>) -> (tokio::runtime::Runtime, mezzotint_fake_site::Site, Lib) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let lib = Lib::empty();
    let settings = json!({ "pageDelayMs": 50, "imageDelayMs": 10 });
    write_stored(
        &lib.data.join("test-downloads.json"),
        settings.to_string().as_bytes(),
        None,
    )
    .unwrap();
    if let Some(p) = prefs {
        std::fs::create_dir_all(lib.data.join("mezzotint")).unwrap();
        std::fs::write(lib.data.join("mezzotint/prefs.json"), p.to_string()).unwrap();
    }
    (rt, site, lib)
}

const PRIVATE: (&str, &str) = ("MEZZOTINT_ALLOW_PRIVATE_NETWORK", "1");

#[test]
fn cli_download_headless() {
    let (_rt, site, lib) = site_library(None);
    let url = site.url("/g/cli-3-400-0");
    let r = lib.cli(&["--json", "download", &url, "mailto:x@example.org"], &[PRIVATE], None);
    assert_eq!(r.code, 0, "{}\n{}", r.out, r.err);
    let v = r.json();
    assert_eq!(v["jobs"][0]["address"], url.as_str());
    assert_eq!(v["jobs"][0]["status"], "done");
    assert_eq!(v["jobs"][0]["pictures"], 3);
    assert_eq!(v["jobs"][0]["failed"], 0);
    assert_eq!(v["ignored"], 1);
    insta::assert_snapshot!("cli_download_jobs", pretty(&v).replace(&site.base, "<site>"));
    let galleries: Vec<_> = std::fs::read_dir(lib.data.join("images")).unwrap().collect();
    assert_eq!(galleries.len(), 1);
    let pictures = std::fs::read_dir(galleries[0].as_ref().unwrap().path())
        .unwrap()
        .filter(|e| mezzotint_core::gallery::picture_name(&e.as_ref().unwrap().file_name().to_string_lossy()))
        .count();
    assert_eq!(pictures, 3);
    // archived: the pictures' addresses are in the archive's segments
    let archive = lib.data.join("mezzotint/archive");
    assert!(
        std::fs::read_dir(&archive).unwrap().next().is_some(),
        "an archive segment"
    );
    // the lock was let go with the engine
    assert!(!mezzotint_core::instance::library_busy(&lib.data));
}

#[test]
fn cli_download_hands_off() {
    let (_rt, site, lib) = site_library(None);
    let w = window(&lib.runtime);
    let (a, b) = (site.url("/g/h-2-400-0"), site.url("/g/h2-2-400-0"));
    let r = lib.cli(
        &["--json", "download", &a, "javascript:alert(1)", &b, &a],
        &[PRIVATE],
        None,
    );
    assert_eq!(r.code, 0, "{}", r.err);
    assert_eq!(r.json(), json!({ "handedOff": 2, "ignored": 1 }));
    assert_eq!(w.join().unwrap(), format!("{HELLO}{a}\n{b}\n"));
    // the window has them, waiting for a click; nothing was asked of the site here
    assert!(site.hits().is_empty());
    assert!(!lib.data.join("mezzotint/jobs").exists());
    let r = lib.cli(&["download", "ftp://example.org/x"], &[PRIVATE], None);
    assert_eq!(r.code, 2, "no web address: {}", r.err);
}

/// A picture file never travels with the CLI's hand-off: only the window's own command line opens one. It is
/// counted as ignored, and alone it is no address.
#[test]
fn cli_download_never_hands_a_file() {
    let (_rt, site, lib) = site_library(None);
    let w = window(&lib.runtime);
    let a = site.url("/g/h-2-400-0");
    let r = lib.cli(&["--json", "download", "file:///tmp/a.png", &a], &[PRIVATE], None);
    assert_eq!(r.code, 0, "{}", r.err);
    assert_eq!(r.json(), json!({ "handedOff": 1, "ignored": 1 }));
    assert_eq!(w.join().unwrap(), format!("{HELLO}{a}\n"));
    let r = lib.cli(&["download", "file:///tmp/a.png"], &[PRIVATE], None);
    assert_eq!(r.code, 2, "a file alone is no address: {}", r.err);
}

#[test]
fn cli_download_paused() {
    let (_rt, site, lib) = site_library(Some(&json!({ "downloads": { "pauseAll": true } })));
    let r = lib.cli(&["--json", "download", &site.url("/g/p-2-400-0")], &[PRIVATE], None);
    assert_eq!(r.code, 3, "{}", r.out);
    assert_eq!(r.json()["error"]["kind"], "paused");
    assert!(site.hits().is_empty());
    assert!(!lib.data.join("mezzotint/jobs").exists(), "nothing queued");
}

#[test]
fn cli_key_stdin() {
    let lib = Lib::fixture("keyed");
    let ls = |stdin: Option<&str>| lib.cli(&["--json", "--key-stdin", "ls"], &[], stdin);
    let r = ls(Some(&format!("{K1}\n")));
    assert_eq!(r.code, 0, "{}", r.err);
    assert_ne!(r.json()["galleries"], json!([]));
    // no key, or a wrong one: nothing opens
    let r = lib.cli(&["--json", "ls"], &[], None);
    assert_eq!(r.code, 1);
    let r = ls(Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\n"));
    assert_eq!(r.code, 1);
    // the passphrase, once one is set
    let r = ls(Some(PASS));
    assert_eq!(r.code, 1, "no passphrase yet");
    passphrase::set(&lib.data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let r = ls(Some(&format!("{PASS}\n")));
    assert_eq!(r.code, 0, "{}", r.err);
    let r = ls(Some("not the passphrase"));
    assert_eq!(r.code, 1);
    // an empty stdin is no key
    assert_eq!(ls(Some("")).code, 1);
    // a line typed at a terminal: read to its end, without waiting for stdin to close
    let mut child = Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .env_clear()
        .args(["--json", "--key-stdin", "--data"])
        .arg(&lib.data)
        .arg("ls")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(format!("{K1}\n").as_bytes()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        assert!(std::time::Instant::now() < deadline, "waited for stdin to close");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    drop(input);
    assert!(status.success());
}

#[test]
fn cli_key_never_in_output() {
    let lib = Lib::fixture("keyed");
    passphrase::set(&lib.data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let plain = Lib::fixture("plain");
    let wrong = "BBECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    let runs = [
        lib.cli(&["--key-stdin", "ls"], &[], Some(K1)),
        lib.cli(&["--json", "--key-stdin", "ls"], &[], Some(PASS)),
        lib.cli(&["--json", "--key-stdin", "ls"], &[], Some(wrong)),
        lib.cli(&["--json", "--key-stdin", "show", "nope"], &[], Some(K1)),
        lib.cli(&["--key-stdin", "bogus"], &[], Some(PASS)),
        lib.cli(&["--json", "ls"], &[("MEZZOTINT_KEY", wrong)], None),
        plain.cli(&["--key-stdin", "ls"], &[], Some(K1)),
        plain.cli(&["--json", "--key-stdin", "ls"], &[], Some(PASS)),
    ];
    for r in runs {
        for secret in [K1, PASS, wrong, &K1[..20], &PASS[..10]] {
            assert!(
                !r.out.contains(secret) && !r.err.contains(secret),
                "{}\n{}",
                r.out,
                r.err
            );
        }
    }
}

#[test]
fn cli_bad_args_never_panic() {
    let lib = Lib::fixture("plain");
    let usage: &[&[&str]] = &[
        &[],
        &["nope"],
        &["ls", "extra"],
        &["show"],
        &["show", "a", "b"],
        &["tags"],
        &["tag", "alpha"],
        &["tag", "--add", "x"],
        &["tag", "alpha", "--add"],
        &["export", "alpha"],
        &["export", "--to", "/tmp"],
        &["search"],
        &["download"],
        &["download", "ftp://x.org/a"],
        &["ls", "--bogus"],
        &["--data"],
        &["search", "\"open"],
        &["search", "x", "--add", "y"],
    ];
    for args in usage {
        let r = lib.json(args);
        assert_eq!(r.code, 2, "{args:?}: {}{}", r.out, r.err);
        assert_eq!(r.json()["error"]["kind"], "usage", "{args:?}");
        assert!(!r.err.contains("panicked"), "{args:?}: {}", r.err);
    }
    // an argument that isn't UTF-8
    let r = Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .env_clear()
        .arg("show")
        .arg(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"\xff"))
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(2));
    // no library anywhere
    let r = Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .env_clear()
        .arg("ls")
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(2), "{}", String::from_utf8_lossy(&r.stderr));
    // a folder that isn't there, and a huge stdin
    let r = lib.cli(&["--data", "/nonexistent/x", "ls"], &[], None);
    assert_eq!(r.code, 1);
    let r = lib.cli(&["--key-stdin", "ls"], &[], Some(&"x".repeat(1 << 20)));
    assert!(matches!(r.code, 0..=4), "{}", r.err);
    // help
    let r = lib.cli(&["--help"], &[], None);
    assert_eq!(r.code, 0);
    assert!(r.out.contains("download"));
}

#[cfg(target_os = "linux")]
/// Download hours that leave the current hour out, so a headless run waits (`[from, to]` two and three hours on).
fn hours_not_now() -> Value {
    let h = u32::try_from(jiff::ZonedDateTime::now().hour()).unwrap();
    json!({ "downloads": { "hours": [(h + 2) % 24, (h + 3) % 24] } })
}

#[cfg(target_os = "linux")]
/// Waits for stderr to say `what`, then hands back the rest of the reader.
fn stderr_says(child: &mut std::process::Child, what: &str) -> std::sync::mpsc::Receiver<String> {
    use std::io::BufRead as _;
    let (tx, rx) = std::sync::mpsc::channel();
    let err = child.stderr.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(err).lines() {
            if tx.send(line.unwrap_or_default()).is_err() {
                return;
            }
        }
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) if line.contains(what) => return rx,
            Ok(_) => {}
            Err(e) => panic!("stderr never said {what}: {e}"),
        }
    }
}

/// Whether `needle` is anywhere in the writable memory of process `pid` (Linux: `/proc/<pid>/mem`, readable by its
/// parent).
#[cfg(target_os = "linux")]
fn in_memory(pid: u32, needle: &[u8]) -> bool {
    use std::os::unix::fs::FileExt as _;
    let maps = std::fs::read_to_string(format!("/proc/{pid}/maps")).unwrap();
    let mem = std::fs::File::open(format!("/proc/{pid}/mem")).unwrap();
    let mut buf = vec![0u8; 1 << 20];
    for line in maps.lines() {
        let mut f = line.split_whitespace();
        let (Some(range), Some(perms)) = (f.next(), f.next()) else {
            continue;
        };
        if !perms.starts_with("rw") {
            continue;
        }
        let (start, end) = range.split_once('-').unwrap();
        let (start, end) = (
            u64::from_str_radix(start, 16).unwrap(),
            u64::from_str_radix(end, 16).unwrap(),
        );
        // overlapping chunks, so a needle across a chunk's edge is still found
        let mut at = start;
        while at < end {
            let len = usize::try_from((end - at).min(buf.len() as u64)).unwrap();
            let Ok(n) = mem.read_at(&mut buf[..len], at) else { break };
            if n == 0 {
                break;
            }
            if buf[..n].windows(needle.len()).any(|w| w == needle) {
                return true;
            }
            at += (n.saturating_sub(needle.len())).max(1) as u64;
        }
    }
    false
}

/// A key read with --key-stdin isn't left in the process's memory while a long headless download runs: it is read
/// past std's process-wide stdin buffer into one that is wiped after use.
#[cfg(target_os = "linux")]
#[test]
fn cli_key_not_left_in_memory() {
    let (_rt, site, _) = site_library(None);
    let lib = Lib::fixture("keyed");
    let key = Key::parse(K1).unwrap();
    std::fs::create_dir_all(lib.data.join("mezzotint")).unwrap();
    write_stored(
        &lib.data.join("mezzotint/prefs.json"),
        hours_not_now().to_string().as_bytes(),
        Some(&key),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .env_clear()
        .env("MEZZOTINT_RUNTIME_DIR", &lib.runtime)
        .env(PRIVATE.0, PRIVATE.1)
        .args(["--key-stdin", "--data"])
        .arg(&lib.data)
        .args(["download", &site.url("/g/mem-2-400-0")])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(format!("{K1}\n").as_bytes()).unwrap();
    // the key opened the library and the engine waits for the hours: the key text has been used and let go
    let _rest = stderr_says(&mut child, "waiting for the download hours");
    // the scan must be able to read the child at all (ptrace_scope, a container): its own argument is a known string
    if !in_memory(child.id(), b"/g/mem-2-400-0") {
        let _ = child.kill();
        let _ = child.wait();
        assert!(std::env::var("CI").is_err(), "CI must be able to read /proc/<pid>/mem");
        eprintln!("SKIPPED cli_key_not_left_in_memory: /proc/<pid>/mem can't be read here");
        return;
    }
    let found = in_memory(child.id(), K1.as_bytes());
    let _ = child.kill();
    let _ = child.wait();
    drop(input);
    assert!(!found, "the key's text is still in the process's memory");
    assert!(site.hits().is_empty(), "outside the hours nothing is asked");
}

/// A key line in two pieces (a slow terminal, a pipe written twice) is one line.
#[test]
fn cli_key_line_in_two_writes() {
    let lib = Lib::fixture("keyed");
    let mut child = Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .env_clear()
        .args(["--json", "--key-stdin", "--data"])
        .arg(&lib.data)
        .arg("ls")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(&K1.as_bytes()[..20]).unwrap();
    input.flush().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    input
        .write_all(format!("{}\nmore after the line\n", &K1[20..]).as_bytes())
        .unwrap();
    drop(input);
    let o = child.wait_with_output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

/// A line that fills the cap with no newline is refused as too long, not tried as a key or a passphrase.
#[test]
fn cli_key_line_too_long() {
    let lib = Lib::fixture("keyed");
    passphrase::set(&lib.data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    for input in ["x".repeat(4096), "x".repeat(5000), format!("{}\n", "x".repeat(4100))] {
        let r = lib.cli(&["--json", "--key-stdin", "ls"], &[], Some(&input));
        assert_eq!(r.code, 1, "{}", r.out);
        assert!(
            r.json()["error"]["message"].as_str().unwrap().contains("too long"),
            "{}",
            r.out
        );
    }
    // just under the cap is read (and is the wrong passphrase)
    let r = lib.cli(
        &["--json", "--key-stdin", "ls"],
        &[],
        Some(&format!("{}\n", "x".repeat(4000))),
    );
    assert_eq!(r.code, 1);
    assert!(!r.out.contains("too long"), "{}", r.out);
}

/// At a terminal the key isn't echoed: echo goes off before the prompt and comes back after.
#[cfg(target_os = "linux")]
#[test]
fn cli_key_at_a_terminal_not_echoed() {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use rustix::termios::{LocalModes, tcgetattr};
    let lib = Lib::fixture("keyed");
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, Vec::new()).unwrap();
    let tty = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(name.to_str().unwrap())
        .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .env_clear()
        .args(["--json", "--key-stdin", "--data"])
        .arg(&lib.data)
        .arg("ls")
        .stdin(Stdio::from(tty.try_clone().unwrap()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut master = std::fs::File::from(master);
    let echoed = {
        let mut m = master.try_clone().unwrap();
        std::thread::spawn(move || {
            let mut seen = Vec::new();
            let mut buf = [0u8; 256];
            // until the terminal's last other end closes (EIO)
            while let Ok(n) = m.read(&mut buf) {
                if n == 0 {
                    break;
                }
                seen.extend_from_slice(&buf[..n]);
            }
            seen
        })
    };
    let rest = stderr_says(&mut child, "passphrase or recovery key");
    master.write_all(format!("{K1}\n").as_bytes()).unwrap();
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    assert!(child.wait().unwrap().success(), "{out}");
    drop(rest);
    // echo is on again once the line is read
    assert!(tcgetattr(&tty).unwrap().local_modes.contains(LocalModes::ECHO));
    drop(tty);
    let echoed = echoed.join().unwrap();
    assert!(
        !String::from_utf8_lossy(&echoed).contains(&K1[..20]),
        "the key was echoed: {:?}",
        String::from_utf8_lossy(&echoed)
    );
}

/// `handedOff` counts what the running Mezzotint got: a message holds at most `MAX_TEXT`, and addresses grown by
/// percent-encoding can pass the 1 MiB of arguments and not fit; those are counted as ignored.
#[test]
fn cli_handed_off_counts_what_was_sent() {
    let lib = Lib::empty();
    let w = window(&lib.runtime);
    // 1000 addresses of 300 two-byte letters each: about 620 KB as typed, about 1.8 MB percent-encoded
    let addresses: Vec<String> = (0..1000)
        .map(|i| format!("https://example.org/{i}/{}", "é".repeat(300)))
        .collect();
    let mut args = vec!["--json", "download"];
    args.extend(addresses.iter().map(String::as_str));
    let r = lib.cli(&args, &[], None);
    assert_eq!(r.code, 0, "{}", r.err);
    let sent = w.join().unwrap().lines().count() - 1; // HELLO's own line
    let v = r.json();
    assert!(sent < 1000, "{sent}");
    assert_eq!(v["handedOff"], sent);
    assert_eq!(v["ignored"], 1000 - sent);
}

/// A hand-off needs no library: the running Mezzotint has its own.
#[test]
fn cli_hand_off_needs_no_library() {
    let lib = Lib::empty();
    let w = window(&lib.runtime);
    let r = Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .env_clear()
        .env("MEZZOTINT_RUNTIME_DIR", &lib.runtime)
        .env("HOME", lib.d.path())
        .args(["--json", "download", "https://example.org/g/1"])
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(0), "{}", String::from_utf8_lossy(&r.stdout));
    assert!(w.join().unwrap().contains("https://example.org/g/1"));
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(out.contains("\"handedOff\":1"), "{out}");
}

/// The text a hand-off prints says the addresses went to the library that Mezzotint has open.
#[test]
fn cli_hand_off_says_where() {
    let lib = Lib::empty();
    let _w = window(&lib.runtime);
    let r = lib.cli(&["download", "https://example.org/g/1"], &[], None);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.contains("the library it has open"), "{}", r.out);
}

/// Something listens on the socket and never answers (a hung Mezzotint): exit 1, and no second engine.
#[test]
fn cli_hand_off_no_answer() {
    let (_rt, site, lib) = site_library(None);
    let socket = UnixListener::bind(socket_path(&lib.runtime)).unwrap();
    let held = std::thread::spawn(move || {
        let (s, _) = socket.accept().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(4));
        drop(s);
    });
    let started = std::time::Instant::now();
    let r = lib.cli(&["--json", "download", &site.url("/g/hung-2-400-0")], &[PRIVATE], None);
    assert_eq!(r.code, 1, "{}", r.out);
    assert_eq!(r.json()["error"]["kind"], "failed");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(4),
        "it gave up after the timeout"
    );
    assert!(site.hits().is_empty());
    assert!(!lib.data.join("mezzotint/jobs").exists());
    held.join().unwrap();
}

/// A download that asks for a yes stops at the question (`confirm`), and every row not done says why; a site
/// behind a bot check holds its other downloads, and the run still ends.
#[test]
fn cli_download_confirm_and_reasons() {
    let (_rt, site, lib) = site_library(None);
    let settings = json!({ "pageDelayMs": 50, "imageDelayMs": 10, "confirmPictures": 2 });
    write_stored(
        &lib.data.join("test-downloads.json"),
        settings.to_string().as_bytes(),
        None,
    )
    .unwrap();
    let big = site.url("/g/big-3-400-0");
    let r = lib.cli(&["--json", "download", &big], &[PRIVATE], None);
    assert_eq!(r.code, 1, "{}", r.err);
    let row = &r.json()["jobs"][0];
    assert_eq!(row["status"], "confirm", "{row}");
    assert!(row["reason"].is_string(), "{row}");
    // a row that is done has no reason
    let small = json!({ "pageDelayMs": 50, "imageDelayMs": 10, "galleriesPerSite": 1 });
    write_stored(
        &lib.data.join("test-downloads.json"),
        small.to_string().as_bytes(),
        None,
    )
    .unwrap();
    let r = lib.cli(&["--json", "download", &site.url("/g/fine-1-400-0")], &[PRIVATE], None);
    assert_eq!(r.code, 0, "{}", r.out);
    assert_eq!(r.json()["jobs"][0]["reason"], Value::Null);

    let (checked, held) = (site.url("/b/bot-2-400-0"), site.url("/g/after-2-400-0"));
    let r = lib.cli(&["--json", "download", &checked, &held], &[PRIVATE], None);
    assert_eq!(r.code, 1, "{}", r.err);
    let v = r.json();
    assert_eq!(v["jobs"][0]["status"], "failed", "{v}");
    assert!(v["jobs"][0]["reason"].is_string(), "{v}");
    assert_ne!(v["jobs"][1]["status"], "done", "held behind the bot check: {v}");
    // a later run's download on that site is held too, and says so: the run ends all the same
    let r = lib.cli(&["--json", "download", &site.url("/g/later-1-400-0")], &[PRIVATE], None);
    assert_eq!(r.code, 1);
    assert_eq!(r.json()["jobs"][0]["status"], "waiting", "{}", r.out);
    // the row says what is known (it hadn't started), never a cause the CLI can't see
    assert_eq!(
        r.json()["jobs"][0]["reason"],
        "not started when the run ended",
        "{}",
        r.out
    );
}

/// A key line that isn't text says so, rather than that there was no key.
#[test]
fn cli_key_line_not_text() {
    let lib = Lib::fixture("keyed");
    let mut child = Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .env_clear()
        .args(["--json", "--key-stdin", "--data"])
        .arg(&lib.data)
        .arg("ls")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"\xff\xfekey\n").unwrap();
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("isn't text"), "{text}");
}

/// An option's value that is itself an option (`--add --json`) is a usage error, never a tag named `--json` or the
/// help.
#[test]
fn cli_option_value_is_not_an_option() {
    let lib = Lib::fixture("plain");
    for args in [
        &["tag", "alpha", "--add", "--json"][..],
        &["tag", "alpha", "--add", "--help"],
        &["export", "alpha", "--to", "--json"],
    ] {
        let r = lib.cli(args, &[], None);
        assert_eq!(r.code, 2, "{args:?}: {}{}", r.out, r.err);
        assert!(!r.out.contains("usage: mezzotint-cli"), "not the help: {args:?}");
    }
    let tags = std::fs::read_to_string(lib.gallery("alpha").join("tags.json")).unwrap_or_default();
    assert!(!tags.contains("--"), "{tags}");
}

/// The busy message from the CLI doesn't say it is a window that holds the library: it may be another headless run.
#[test]
fn cli_busy_message_names_no_window() {
    let lib = Lib::fixture("plain");
    let _held = lock_library(&lib.data).unwrap();
    let r = lib.json(&["tag", "alpha", "--add", "x"]);
    assert_eq!(r.code, 4);
    let message = r.json()["error"]["message"].as_str().unwrap().to_owned();
    assert!(!message.contains("window"), "{message}");
    assert!(message.contains("mezzotint-cli"), "{message}");
}
