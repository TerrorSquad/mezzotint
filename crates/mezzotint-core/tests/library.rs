#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::gallery::read_gallery;
use mezzotint_core::key::{Key, KeyState, content_id};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::{LibraryError, remember_data_dir, remembered_data_dir};
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
const SAVED_MS: u64 = 1_700_000_000_123;

fn no_env(_: &str) -> Option<String> {
    None
}

fn key(k: &str) -> Key {
    Key::parse(k).unwrap()
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(w, h)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// A small library in the library format (sealed with `key`): gallery `one` with two pictures, the first with a
/// source address and a known save time. Returns the folder and the two file names.
fn library(key: Option<&Key>) -> (tempfile::TempDir, PathBuf, [String; 2]) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let dir = data.join("images/one");
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(k) = key {
        std::fs::write(
            data.join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    let files = [png(30, 20), png(5, 7)].map(|bytes| {
        let file = format!("{}.png", content_id(&bytes, key));
        write_stored(&dir.join(&file), &bytes, key).unwrap();
        file
    });
    std::fs::File::options()
        .write(true)
        .open(dir.join(&files[0]))
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_millis(SAVED_MS))
        .unwrap();
    let meta = json!({ "title": "One",
        "sources": [{ "url": "https://example.com/one", "scrapedAt": "2026-01-01T00:00:00.000Z" }],
        "files": [{ "file": files[0], "src": "https://example.com/a.png", "offset": 0 },
                  { "file": files[1], "offset": 1 }] });
    write_stored(&dir.join("gallery.json"), meta.to_string().as_bytes(), key).unwrap();
    (d, data, files)
}

/// Every file under `dir` with its bytes and mtime.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let md = e.metadata().unwrap();
        if md.is_dir() {
            out.extend(snapshot(&e.path()));
            out.insert(e.path(), (Vec::new(), md.modified().unwrap()));
        } else {
            out.insert(e.path(), (std::fs::read(e.path()).unwrap(), md.modified().unwrap()));
        }
    }
    out
}

#[test]
fn open_library_is_send_sync() {
    const fn shared<T: Send + Sync>() {}
    const _: () = shared::<OpenLibrary>();
}

#[test]
fn open_reads_key_check_once_and_index_once() {
    let k = key(K1);
    let (_d, data, files) = library(Some(&k));
    let lib = OpenLibrary::open(data.clone(), &no_env, Some(key(K1))).unwrap();
    assert_eq!(lib.key_state(), KeyState::Ok);
    lib.sync().unwrap();
    // after open, a key-check that no longer opens and an index file that's gone change nothing: neither is read again
    std::fs::write(
        data.join("key-check"),
        seal(mezzotint_core::key::CHECK_TEXT, key(K2).content()),
    )
    .unwrap();
    let index = data.join("mezzotint/index.db");
    std::fs::remove_file(&index).unwrap();
    for _ in 0..2 {
        let galleries = lib.galleries().unwrap();
        assert_eq!(galleries.len(), 1);
        assert_eq!(galleries[0].title, "One");
        let pictures: Vec<String> = lib.pictures("one").unwrap().into_iter().map(|p| p.file).collect();
        assert_eq!(pictures, files);
    }
    assert!(!index.exists(), "the index was opened again");
}

#[test]
fn open_not_found() {
    let d = tempfile::tempdir().unwrap();
    let gone = d.path().join("typo");
    let e = OpenLibrary::open(gone.clone(), &no_env, Some(key(K1))).err().unwrap();
    assert!(matches!(&e, LibraryError::NotFound(p) if *p == gone), "{e:?}");
    assert!(!gone.exists());
}

#[test]
fn open_locked_writes_nothing() {
    let (d, data, _) = library(Some(&key(K1)));
    let before = snapshot(d.path());
    let missing = OpenLibrary::open(data.clone(), &no_env, None).err().unwrap();
    assert!(
        matches!(missing, LibraryError::Locked(KeyState::Missing)),
        "{missing:?}"
    );
    let wrong = OpenLibrary::open(data.clone(), &no_env, Some(key(K2))).err().unwrap();
    assert!(matches!(wrong, LibraryError::Locked(KeyState::Wrong)), "{wrong:?}");
    assert_eq!(snapshot(d.path()), before);
    assert!(!data.join("mezzotint").exists());
}

/// A plain index left from before the library was encrypted holds titles in the clear: a locked open removes it.
#[test]
fn open_locked_removes_a_plain_index() {
    let (_d, data, _) = library(Some(&key(K1)));
    let own = data.join("mezzotint");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("index.db"), b"SQLite format 3\0 and some rows").unwrap();
    std::fs::write(own.join("index.db-wal"), b"wal").unwrap();
    std::fs::write(own.join("index.db-shm"), b"shm").unwrap();
    let locked = OpenLibrary::open(data.clone(), &no_env, None).err().unwrap();
    assert!(matches!(locked, LibraryError::Locked(KeyState::Missing)), "{locked:?}");
    for f in ["index.db", "index.db-wal", "index.db-shm"] {
        assert!(!own.join(f).exists(), "{f} removed");
    }
}

#[test]
fn key_with_plain_library_is_unused() {
    let (_d, data, files) = library(None);
    let lib = OpenLibrary::open(data.clone(), &no_env, Some(key(K1))).unwrap();
    assert!(lib.key_unused());
    assert_eq!(lib.key_state(), KeyState::Off);
    lib.sync().unwrap();
    lib.set_starred("one", &files[1], true).unwrap();
    let stars: Value = serde_json::from_slice(&std::fs::read(data.join("images/one/starred.json")).unwrap()).unwrap();
    assert_eq!(stars, json!([files[1]]));
    let head = std::fs::read(data.join("mezzotint/index.db")).unwrap();
    assert!(head.starts_with(b"SQLite format 3\0"));
    // a thumbnail stays plain too
    let thumb = lib
        .thumbnail("one", &files[0], mezzotint_core::thumbs::Size::Normal)
        .unwrap();
    let saved = mezzotint_core::thumbs::thumb_path(lib.paths(), "one", &files[0], mezzotint_core::thumbs::Size::Normal);
    assert_eq!(std::fs::read(saved).unwrap(), thumb);

    // and without a key it isn't reported
    assert!(!OpenLibrary::open(data, &no_env, None).unwrap().key_unused());
}

#[test]
fn cli_warns_about_an_unused_key() {
    let (d, data, _) = library(None);
    let env_file = d.path().join("empty.env");
    std::fs::write(&env_file, "").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .args(["ls", "--data", data.to_str().unwrap()])
        .env("MEZZOTINT_KEY", K1)
        .env("MEZZOTINT_ENV_FILE", &env_file)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("mezzotint-cli: a key is set but this library isn't encrypted; it is used without the key")
    );
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("One\t2 pictures"));
}

#[test]
fn picture_has_mtime_and_src() {
    for k in [None, Some(key(K1))] {
        let (_d, data, files) = library(k.as_ref());
        let lib = OpenLibrary::open(data, &no_env, k).unwrap();
        lib.sync().unwrap();
        let p = lib.pictures("one").unwrap();
        assert_eq!(p[0].file, files[0]);
        assert_eq!(p[0].mtime_ms, i64::try_from(SAVED_MS).unwrap());
        assert_eq!(p[0].src.as_deref(), Some("https://example.com/a.png"));
        assert_eq!(p[1].src, None);
        // the header gives the size gallery.json doesn't
        assert_eq!((p[1].width, p[1].height), (Some(5), Some(7)));
    }
}

#[test]
fn pictures_and_bytes_by_name() {
    let k = key(K1);
    let (_d, data, files) = library(Some(&k));
    let lib = OpenLibrary::open(data.clone(), &no_env, Some(key(K1))).unwrap();
    assert_eq!(lib.picture_bytes("one", &files[1]).unwrap(), png(5, 7));
    assert_eq!(
        lib.picture_path("one", &files[1]).unwrap(),
        data.join("images/one").join(&files[1])
    );
    for (g, f) in [("../one", files[1].as_str()), ("one", "../key-check")] {
        assert!(matches!(lib.picture_path(g, f), Err(LibraryError::BadName(_))));
        assert!(matches!(lib.picture_bytes(g, f), Err(LibraryError::BadName(_))));
    }
    assert!(matches!(lib.pictures("../x"), Err(LibraryError::BadName(_))));
}

#[test]
fn set_starred_updates_index() {
    let (_d, data, files) = library(None);
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    lib.sync().unwrap();
    let starred = |lib: &OpenLibrary| -> Vec<bool> { lib.pictures("one").unwrap().iter().map(|p| p.starred).collect() };
    assert_eq!(starred(&lib), [false, false]);
    lib.set_starred("one", &files[1], true).unwrap();
    assert_eq!(starred(&lib), [false, true]);
    assert_eq!(lib.starred().unwrap().len(), 1);
    lib.set_starred("one", &files[1], false).unwrap();
    assert_eq!(starred(&lib), [false, false]);
    assert_eq!(lib.starred().unwrap().len(), 0);
}

#[test]
fn starred_across_galleries() {
    for k in [None, Some(K1)] {
        let d = tempfile::tempdir().unwrap();
        let (data, lib) = fixture(d.path(), k);
        let galleries = lib.galleries().unwrap();
        let by_title = |t: &str| galleries.iter().find(|g| g.title == t).unwrap().name.clone();
        let (alpha, beta) = (by_title("alpha"), by_title("Beta Gallery"));
        // alpha's starred pictures, and its hidden one starred too (left out of Starred)
        let all = read_gallery(lib.paths(), k.map(key).as_ref(), &alpha).unwrap();
        let hidden = all.iter().find(|p| p.hidden).unwrap().file.clone();
        lib.set_starred(&alpha, &hidden, true).unwrap();
        // the same picture starred in a newer gallery: shown once, from there
        let twice = all.iter().find(|p| p.starred).unwrap().file.clone();
        std::fs::copy(
            data.join("images").join(&alpha).join(&twice),
            data.join("images").join(&beta).join(&twice),
        )
        .unwrap();
        lib.set_starred(&beta, &twice, true).unwrap();
        lib.sync().unwrap();

        let ours: Vec<(String, String)> = lib.starred().unwrap().into_iter().map(|(g, p)| (g, p.file)).collect();
        insta::assert_snapshot!(format!("starred@{}", label(k)), format!("{ours:#?}"));
        assert_eq!(ours[0], (beta.clone(), twice.clone()));
        assert_eq!(ours.iter().filter(|(_, f)| *f == twice).count(), 1);
        assert!(ours.iter().all(|(_, f)| *f != hidden));
        assert_eq!(ours.len(), 2);
    }
}

#[test]
fn remembered_data_dir_round_trip() {
    let d = tempfile::tempdir().unwrap();
    let (config, home) = (d.path().join("config"), d.path().join("home"));
    let env = |k: &str| match k {
        "XDG_CONFIG_HOME" => Some(config.to_str().unwrap().to_string()),
        "HOME" => Some(home.to_str().unwrap().to_string()),
        _ => None,
    };
    let file = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/mezzotint/data-dir")
    } else {
        config.join("mezzotint/data-dir")
    };
    assert_eq!(remembered_data_dir(&env), None);
    let picked = d.path().join("my library");
    remember_data_dir(&env, &picked).unwrap();
    assert_eq!(remembered_data_dir(&env), Some(picked.clone()));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        format!("{}\n", picked.display())
    );
    std::fs::write(&file, "").unwrap();
    assert_eq!(remembered_data_dir(&env), None);

    // no XDG_CONFIG_HOME: under HOME
    if !cfg!(target_os = "macos") {
        let env = |k: &str| (k == "HOME").then(|| home.to_str().unwrap().to_string());
        remember_data_dir(&env, &picked).unwrap();
        assert!(home.join(".config/mezzotint/data-dir").is_file());
        assert_eq!(remembered_data_dir(&env), Some(picked));
    }
}

#[test]
fn own_json_is_sealed_and_named_safely() {
    let k = key(K1);
    let (_d, data, _) = library(Some(&k));
    let lib = OpenLibrary::open(data.clone(), &no_env, Some(key(K1))).unwrap();
    assert_eq!(
        lib.read_own_json("prefs.json", json!(null)).unwrap(),
        json!(null),
        "missing is the fallback"
    );
    lib.save_own_json("prefs.json", &json!({ "blur": true })).unwrap();
    let raw = std::fs::read(data.join("mezzotint/prefs.json")).unwrap();
    assert!(mezzotint_core::sealed::is_sealed(&raw), "sealed with the key in use");
    assert_eq!(
        lib.read_own_json("prefs.json", json!(null)).unwrap(),
        json!({ "blur": true })
    );
    for bad in [
        "../prefs.json",
        "Prefs.json",
        ".json",
        "prefs.txt",
        "a/b.json",
        "prefs1.json",
    ] {
        assert!(
            matches!(lib.save_own_json(bad, &1), Err(LibraryError::BadName(_))),
            "{bad}"
        );
        assert!(
            matches!(lib.read_own_json(bad, 0), Err(LibraryError::BadName(_))),
            "{bad}"
        );
    }
}

/// The fixture library (tests/fixtures/library-*), opened and synced.
fn fixture(dir: &Path, k: Option<&str>) -> (PathBuf, OpenLibrary) {
    let data = dir.join("data");
    common::fixture_library(label(k), &data);
    let lib = OpenLibrary::open(data.clone(), &no_env, k.map(key)).unwrap();
    lib.sync().unwrap();
    (data, lib)
}

fn label(k: Option<&str>) -> &'static str {
    if k.is_some() { "keyed" } else { "plain" }
}

fn pairs(rows: Vec<(String, mezzotint_core::gallery::Picture)>) -> Vec<(String, String)> {
    rows.into_iter().map(|(g, p)| (g, p.file)).collect()
}

#[test]
fn play_all_order() {
    for k in [None, Some(K1)] {
        let d = tempfile::tempdir().unwrap();
        let (_data, lib) = fixture(d.path(), k);
        let ours = pairs(lib.play(None).unwrap());
        insta::assert_snapshot!(format!("play_all@{}", label(k)), format!("{ours:#?}"));
        // alpha's hidden picture is left out; gamma and beta play too
        assert_eq!(ours.len(), 5 + 2 + 2);
    }
}

#[test]
fn play_selection_order() {
    for k in [None, Some(K1)] {
        let d = tempfile::tempdir().unwrap();
        let (_data, lib) = fixture(d.path(), k);
        let galleries = lib.galleries().unwrap();
        let by_title = |t: &str| galleries.iter().find(|g| g.title == t).unwrap().name.clone();
        // not the index's order (beta, alpha, …, gamma)
        let names = [by_title("gamma"), by_title("alpha"), by_title("Beta Gallery")];
        let ours = pairs(lib.play(Some(&names)).unwrap());
        insta::assert_snapshot!(format!("play_selection@{}", label(k)), format!("{ours:#?}"));
        let order: Vec<&String> = ours.iter().map(|(g, _)| g).fold(Vec::new(), |mut v, g| {
            if v.last() != Some(&g) {
                v.push(g);
            }
            v
        });
        assert_eq!(order, names.iter().collect::<Vec<_>>());
    }
}

#[test]
fn play_bad_and_missing_names() {
    let (_d, data, files) = library(None);
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    lib.sync().unwrap();
    let names = |n: &[&str]| n.iter().map(|s| (*s).to_string()).collect::<Vec<_>>();
    assert!(matches!(
        lib.play(Some(&names(&["one", "../x"]))),
        Err(LibraryError::BadName(_))
    ));
    let want: Vec<(String, String)> = files.iter().map(|f| ("one".into(), f.clone())).collect();
    assert_eq!(pairs(lib.play(Some(&names(&["gone", "one", "one"]))).unwrap()), want);
    assert_eq!(pairs(lib.play(None).unwrap()), want);
    assert_eq!(pairs(lib.play(Some(&[])).unwrap()), []);
}

/// `prefs.json` has two writers (the app's preferences and the engine's slow-downs); each keeps the other's keys,
/// plain and sealed.
#[test]
fn prefs_shared() {
    use mezzotint_core::download::pace::{load_own_pace, save_own_pace};
    use mezzotint_core::download::settings::AutoPace;
    for k in [None, Some(K1)] {
        let parsed = k.map(key);
        let (_d, data, _) = library(parsed.as_ref());
        let lib = OpenLibrary::open(data.clone(), &no_env, k.map(key)).unwrap();
        lib.update_own_json("prefs.json", |v| {
            v["viewer"] = json!({ "interval": 2000 });
            v["blur"] = json!(true);
        })
        .unwrap();
        let slow = AutoPace {
            image_delay_ms: Some(600),
            image_concurrency: Some(1),
            ..AutoPace::default()
        };
        save_own_pace(&lib, "a.com", Some(&slow)).unwrap();
        save_own_pace(&lib, "b.com", Some(&slow)).unwrap();
        save_own_pace(&lib, "b.com", None).unwrap();
        let prefs: Value = lib.read_own_json("prefs.json", Value::Null).unwrap();
        assert_eq!(prefs["viewer"], json!({ "interval": 2000 }));
        assert_eq!(prefs["blur"], json!(true));
        assert_eq!(
            prefs["sites"],
            json!({ "a.com": { "auto": { "imageDelayMs": 600, "imageConcurrency": 1 } } })
        );
        assert_eq!(load_own_pace(&lib), BTreeMap::from([("a.com".to_string(), slow)]));
        let raw = std::fs::read(data.join("mezzotint/prefs.json")).unwrap();
        assert_eq!(mezzotint_core::sealed::is_sealed(&raw), k.is_some());
    }
}

/// The lock relies on this: once the engine is shut down and dropped, nothing of it keeps the library open, so the
/// last handle going zeroizes the key and closes the index. Covers a finished Find read, a job still running at the
/// shutdown, and the archive written by it.
#[test]
fn engine_shutdown_releases_library() {
    use mezzotint_core::download::favourites::FindHow;
    use mezzotint_core::download::queue::{Downloads, Env};
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    // pictures arrive in two halves 1 s apart, so the job is still running when the engine shuts down
    site.set(|k| {
        k.photo_delay = Duration::from_millis(10);
        k.trickle = Some(Duration::from_secs(1));
    });
    let k = key(K1);
    let (_d, data, _) = library(Some(&k));
    let lib = std::sync::Arc::new(OpenLibrary::open(data.clone(), &no_env, Some(key(K1))).unwrap());
    let env: Env = std::sync::Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib.clone(), &env).unwrap();

    let read = dl
        .find(
            &site.url("/organizer/10/name"),
            FindHow {
                carry_on: false,
                retry: false,
            },
        )
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !dl.find_view(&read.id).unwrap().finished {
        assert!(std::time::Instant::now() < deadline, "the Find read never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
    let id = dl.add(&[site.url("/g/lock-6-800-0")]).remove(0).unwrap().id;
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while site.hits().iter().all(|h| !h.path_and_query.starts_with("/p/")) {
        assert!(std::time::Instant::now() < deadline, "the job never started a picture");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        dl.job(&id).unwrap().status,
        mezzotint_core::download::job::JobStatus::Running,
        "still running at the shutdown"
    );

    dl.shutdown();
    drop(dl);
    assert!(
        data.join("mezzotint/archive").is_dir(),
        "the shutdown wrote the archive"
    );
    assert_eq!(
        std::sync::Arc::strong_count(&lib),
        1,
        "only the test's own handle is left"
    );
    let weak = std::sync::Arc::downgrade(&lib);
    drop(lib);
    assert!(weak.upgrade().is_none(), "the library is gone");
}

/// A lock (the engine's shutdown) during a long first-run archive import gives it up between galleries: the library
/// (and its key) is let go at once, not when the import would have finished.
#[test]
fn shutdown_cuts_long_import_short() {
    use mezzotint_core::download::archive::IMPORT_PAUSE_MS;
    use mezzotint_core::download::queue::{Downloads, Env};
    use std::sync::atomic::Ordering;
    let k = key(K1);
    let (_d, data, _) = library(Some(&k));
    for i in 0..40 {
        let dir = data.join(format!("images/more{i}"));
        std::fs::create_dir_all(&dir).unwrap();
        write_stored(&dir.join("gallery.json"), br#"{"files":[]}"#, Some(&k)).unwrap();
    }
    // 40 galleries at 250 ms each: a ten-second import
    IMPORT_PAUSE_MS.store(250, Ordering::Relaxed);
    let lib = std::sync::Arc::new(OpenLibrary::open(data.clone(), &no_env, Some(key(K1))).unwrap());
    let env: Env = std::sync::Arc::new(|_: &str| None);
    let dl = Downloads::start(lib.clone(), &env).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let started = std::time::Instant::now();
    dl.shutdown();
    drop(dl);
    let weak = std::sync::Arc::downgrade(&lib);
    drop(lib);
    while weak.upgrade().is_some() {
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "the import kept the library"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !data.join("mezzotint/archive/imported").exists(),
        "a cut-short import isn't marked done"
    );
}
