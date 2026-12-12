//! The history (ADR 0035): recorded by the engine as it happens and settled as it ends, sealed with a key, through
//! the one filter for hidden galleries, cleared whole or by site, kept through a conversion and an index rebuild,
//! and quick at its cap.
#![allow(clippy::unwrap_used)]

use crate::common;
use mezzotint_core::convert::{Done, Kind as Convert, Progress, begin, finish_commit, resume};
use mezzotint_core::download::favourites::FindHow;
use mezzotint_core::download::history::{self, Entry, History, Kind, MAX, Outcome, Row};
use mezzotint_core::download::job::JobStatus;
use mezzotint_core::download::queue::{Action, Downloads, Env, WatchAction};
use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::SEALED_MAGIC;
use mezzotint_core::shown::Shown;
use mezzotint_core::stored::write_stored;
use mezzotint_fake_site::start;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";
const NOW: u64 = 1_800_000_000_000;

fn no_env(_: &str) -> Option<String> {
    None
}

fn key(k: Option<&str>) -> Option<Key> {
    k.map(|k| Key::parse(k).unwrap())
}

/// The small fixture library (alpha, Beta Gallery, …), plain or keyed.
fn fixture(k: Option<&str>) -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if k.is_some() { "keyed" } else { "plain" }, &data);
    if k.is_none() {
        // an encryption refuses a folder it can't give an id
        std::fs::remove_dir_all(data.join("images/Not_A_Gallery")).unwrap();
    }
    let lib = OpenLibrary::open(data.clone(), &no_env, key(k)).unwrap();
    lib.sync().unwrap();
    (d, data, lib)
}

fn shown(rows: &[Row]) -> Vec<(Kind, Option<&str>)> {
    rows.iter().map(|r| (r.kind, r.url.as_deref())).collect()
}

fn outcome_word(o: &Outcome) -> String {
    match o {
        Outcome::Queued => "queued".into(),
        Outcome::Downloaded { pictures } => format!("downloaded {pictures}"),
        Outcome::Found { galleries } => format!("found {galleries}"),
        Outcome::Failed { .. } => "failed".into(),
        Outcome::Stopped => "stopped".into(),
        Outcome::Removed => "removed".into(),
        Outcome::Watching => "watching".into(),
    }
}

/// The engine against the fake site: a gallery that downloads, one that isn't there, a Find read of an organizer, a
/// subscription made and removed, and a queued download removed; each on the history as it happens, then settled.
#[test]
fn recorded_as_it_happens() {
    mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, std::sync::atomic::Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let s = serde_json::json!({ "pageDelayMs": 0, "imageDelayMs": 0, "minFreeMB": 0, "skipSimilar": 0 });
    write_stored(&data.join("test-downloads.json"), s.to_string().as_bytes(), None).unwrap();
    let lib = Arc::new(OpenLibrary::open(data, &no_env, None).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib.clone(), &env).unwrap();
    let (good, missing, organizer, watched, held) = (
        site.url("/g/good-3-800-0"),
        site.url("/nothing-here"),
        site.url("/organizer/10/name"),
        site.url("/g/watched-2-800-0"),
        site.url("/g/held-2-800-0"),
    );

    dl.add(std::slice::from_ref(&good)).remove(0).unwrap();
    let rows = dl.history().unwrap();
    assert_eq!(shown(&rows), [(Kind::Gallery, Some(good.as_str()))]);
    assert!(rows[0].at > 0);
    assert!(dl.wait_idle(Duration::from_secs(30)), "{:?}", dl.snapshot());
    dl.add(std::slice::from_ref(&missing)).remove(0).unwrap();
    assert!(dl.wait_idle(Duration::from_secs(30)), "{:?}", dl.snapshot());

    let id = dl.find(&organizer, FindHow::default()).unwrap().id.clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !dl.find_view(&id).unwrap().finished {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    // the read's end lands on the history just after its last view
    std::thread::sleep(Duration::from_millis(200));

    let sub = dl.watch(&watched, 24, false).unwrap();
    assert!(dl.watch_act(&sub, WatchAction::Remove));
    // a download that never ran, removed: Removed; a done one keeps how it went
    dl.set_paused_all(true);
    let queued = dl.add(std::slice::from_ref(&held)).remove(0).unwrap().id;
    assert!(dl.act(&queued, Action::Remove));
    let done = dl.snapshot().into_iter().find(|j| j.url == good).unwrap().id;
    assert!(dl.act(&done, Action::Remove));

    let rows = dl.history().unwrap();
    let got: Vec<(Kind, &str, String)> = rows
        .iter()
        .map(|r| (r.kind, r.url.as_deref().unwrap(), outcome_word(&r.outcome)))
        .collect();
    assert_eq!(
        got,
        [
            (Kind::Gallery, held.as_str(), "removed".to_string()),
            (Kind::Subscription, watched.as_str(), "removed".into()),
            (Kind::Organizer, organizer.as_str(), "found 3".into()),
            (Kind::Gallery, missing.as_str(), "failed".into()),
            (Kind::Gallery, good.as_str(), "downloaded 3".into()),
        ],
        "newest first"
    );
    let good_row = rows.iter().find(|r| r.url.as_deref() == Some(good.as_str())).unwrap();
    assert!(good_row.gallery.is_some(), "the gallery it became");
    assert_eq!(good_row.site, "127.0.0.1");

    // kept past the engine: written at shutdown, read by the next one
    dl.shutdown();
    drop(dl);
    let dl = Downloads::start(lib.clone(), &env).unwrap();
    assert_eq!(dl.history().unwrap().len(), 5);
    dl.shutdown();
    drop(dl);
    drop(site);
    drop(rt);
}

/// A download removed while its run is held (Pause everything) reads Removed: the run ending after the Remove,
/// stopped by it, doesn't settle it as Stopped over the Removed.
#[test]
fn removed_while_running_stays_removed() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = Arc::new(OpenLibrary::open(data, &no_env, None).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib, &env).unwrap();
    let held = site.url("/g/held-2-800-0");
    dl.set_paused_all(true);
    let id = dl.add(std::slice::from_ref(&held)).remove(0).unwrap().id;
    let deadline = Instant::now() + Duration::from_secs(30);
    while dl.snapshot().iter().all(|j| j.status != JobStatus::Running) {
        assert!(Instant::now() < deadline, "{:?}", dl.snapshot());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(dl.act(&id, Action::Remove));
    assert!(dl.wait_idle(Duration::from_secs(30)), "{:?}", dl.snapshot());
    let rows = dl.history().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(outcome_word(&rows[0].outcome), "removed");
    dl.shutdown();
    drop(dl);
    drop(site);
    drop(rt);
}

/// Sealed with a key: the file's bytes never hold an address, and it reads back the same. Plain or not, readable
/// by the owner only.
#[test]
fn sealed_with_a_key() {
    for k in [Some(K1), None] {
        let (_d, _data, lib) = fixture(k);
        let mut h = History::default();
        h.record(
            Kind::Gallery,
            "https://example.org/secret-gallery/7",
            Some("alpha"),
            Outcome::Queued,
            NOW,
        );
        h.settle(
            Kind::Gallery,
            "https://example.org/secret-gallery/7",
            None,
            Outcome::Downloaded { pictures: 4 },
        );
        h.save(&lib).unwrap();
        let path = lib.paths().own_dir.join(history::FILE);
        let raw = std::fs::read(&path).unwrap();
        if k.is_some() {
            assert!(raw.starts_with(SEALED_MAGIC));
            assert!(!String::from_utf8_lossy(&raw).contains("secret-gallery"));
            assert!(!String::from_utf8_lossy(&raw).contains("example.org"));
        } else {
            assert!(String::from_utf8_lossy(&raw).contains("secret-gallery"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let back = History::open(&lib).unwrap();
        let e: Vec<&Entry> = back.entries().collect();
        assert_eq!(e.len(), 1);
        assert!(
            e[0].url == "https://example.org/secret-gallery/7"
                && e[0].gallery.as_deref() == Some("alpha")
                && e[0].outcome == Outcome::Downloaded { pictures: 4 }
                && e[0].at == NOW
        );
    }
}

/// A file that won't read is an error, never an empty history written over it.
#[test]
fn damaged_is_an_error() {
    let (_d, _data, lib) = fixture(Some(K1));
    std::fs::create_dir_all(&lib.paths().own_dir).unwrap();
    std::fs::write(lib.paths().own_dir.join(history::FILE), b"not json").unwrap();
    assert!(History::open(&lib).is_err());
}

/// Working an address again moves its entry to the top (keeping its gallery); Clear takes everything or one site.
#[test]
fn again_moves_up_and_clear() {
    let mut h = History::default();
    h.record(Kind::Gallery, "https://a.example/g/1", Some("one"), Outcome::Queued, 1);
    h.record(Kind::Favourites, "https://b.example/fav?f=1", None, Outcome::Queued, 2);
    h.record(Kind::Gallery, "https://www.b.example/g/2", None, Outcome::Queued, 3);
    h.record(Kind::Gallery, "https://a.example/g/1", None, Outcome::Queued, 4);
    let urls: Vec<(&str, u64, Option<&str>)> = h
        .entries()
        .map(|e| (e.url.as_str(), e.at, e.gallery.as_deref()))
        .collect();
    assert_eq!(
        urls,
        [
            ("https://b.example/fav?f=1", 2, None),
            ("https://www.b.example/g/2", 3, None),
            ("https://a.example/g/1", 4, Some("one")),
        ]
    );
    // the same address as another kind is another entry
    h.record(Kind::Subscription, "https://a.example/g/1", None, Outcome::Watching, 5);
    assert_eq!(h.len(), 4);
    h.clear(Some("b.example"));
    let left: Vec<&str> = h.entries().map(|e| e.url.as_str()).collect();
    assert_eq!(left, ["https://a.example/g/1", "https://a.example/g/1"]);
    // a settle after a clear doesn't bring it back
    h.settle(Kind::Favourites, "https://b.example/fav?f=1", None, Outcome::Stopped);
    assert_eq!(h.len(), 2);
    h.clear(None);
    assert!(h.is_empty() && h.dirty());
}

/// Rows of a hidden gallery have no address until revealed; Safe mode shows only galleries marked safe, so rows
/// naming no gallery hide too.
#[test]
fn hidden_rows() {
    let (_d, data, lib) = fixture(None);
    let mut h = History::default();
    h.record(
        Kind::Gallery,
        "https://a.example/alpha",
        Some("alpha"),
        Outcome::Queued,
        1,
    );
    h.record(
        Kind::Gallery,
        "https://a.example/beta",
        Some("beta"),
        Outcome::Queued,
        2,
    );
    h.record(Kind::Favourites, "https://a.example/fav", None, Outcome::Queued, 3);
    let rows = |lib: &OpenLibrary| {
        history::rows(lib, h.entries())
            .unwrap()
            .into_iter()
            .map(|r| r.url.is_some())
            .collect::<Vec<bool>>()
    };
    assert_eq!(rows(&lib), [true, true, true]);
    let opens = |lib: &OpenLibrary| {
        history::rows(lib, h.entries())
            .unwrap()
            .into_iter()
            .map(|r| r.gallery)
            .collect::<Vec<_>>()
    };
    assert_eq!(opens(&lib), [None, Some("beta".into()), Some("alpha".into())]);
    std::fs::rename(data.join("images/beta"), data.join("beta-gone")).unwrap();
    assert_eq!(
        opens(&lib),
        [None, None, Some("alpha".into())],
        "no Open once the gallery is gone"
    );
    std::fs::rename(data.join("beta-gone"), data.join("images/beta")).unwrap();
    lib.apply(&Edit::Hide(vec![("alpha".into(), true)]), NOW).unwrap();
    assert_eq!(rows(&lib), [true, true, false], "newest first: alpha hidden");
    let hidden = history::rows(&lib, h.entries()).unwrap().pop().unwrap();
    assert!(hidden.site.is_empty() && hidden.gallery.is_none());
    lib.set_shown(Shown {
        reveal: true,
        safe_only: false,
    });
    assert_eq!(rows(&lib), [true, true, true]);
    lib.apply(&Edit::Safe(vec![("beta".into(), true)]), NOW).unwrap();
    lib.set_shown(Shown {
        reveal: true,
        safe_only: true,
    });
    assert_eq!(rows(&lib), [false, true, false], "safe mode wins over a reveal");
}

/// A conversion seals it again and follows the gallery's new folder; an index rebuilt from scratch leaves it be.
#[test]
fn kept_through_a_conversion_and_an_index_rebuild() {
    let (_d, data, lib) = fixture(None);
    let mut h = History::default();
    h.record(
        Kind::Gallery,
        "https://a.example/alpha",
        Some("alpha"),
        Outcome::Downloaded { pictures: 2 },
        NOW,
    );
    h.save(&lib).unwrap();
    drop(lib);
    let new = Key::parse(K2).unwrap();
    begin(&data, &no_env, Convert::Encrypt, None, &new).unwrap();
    assert_eq!(
        resume(&data, &no_env, None, &new, &Progress::default()).unwrap(),
        Done::Finished
    );
    finish_commit(&data, &new).unwrap();
    assert!(
        std::fs::read(data.join("mezzotint").join(history::FILE))
            .unwrap()
            .starts_with(SEALED_MAGIC)
    );
    let lib = OpenLibrary::open(data.clone(), &no_env, key(Some(K2))).unwrap();
    lib.sync().unwrap();
    let alpha = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.title == "alpha")
        .unwrap()
        .name;
    assert_ne!(alpha, "alpha");
    let gallery = |lib: &OpenLibrary| History::open(lib).unwrap().entries().next().unwrap().gallery.clone();
    assert_eq!(gallery(&lib).as_deref(), Some(alpha.as_str()));
    drop(lib);
    remove_index(&data);
    let lib = OpenLibrary::open(data, &no_env, key(Some(K2))).unwrap();
    lib.sync().unwrap();
    assert_eq!(gallery(&lib).as_deref(), Some(alpha.as_str()));
}

fn remove_index(data: &Path) {
    for e in std::fs::read_dir(data.join("mezzotint")).unwrap().flatten() {
        if e.file_name().to_string_lossy().starts_with("index.db") {
            std::fs::remove_file(e.path()).unwrap();
        }
    }
}

/// At the cap: the oldest go, and 100k entries write, open and list (through the filter, one hidden gallery) well
/// within a test's time.
#[test]
fn hundred_thousand() {
    let (_d, _data, lib) = fixture(Some(K1));
    let started = Instant::now();
    let mut h = History::default();
    for i in 0..=MAX {
        let gallery = (i % 10 == 0).then_some("alpha");
        h.record(
            Kind::Gallery,
            &format!("https://site{}.example/gallery/{i}", i % 50),
            gallery,
            Outcome::Downloaded { pictures: 12 },
            NOW + i as u64,
        );
    }
    assert_eq!(h.len(), MAX);
    assert_eq!(h.entries().next().unwrap().at, NOW + 1, "the oldest went");
    h.save(&lib).unwrap();
    let opened = History::open(&lib).unwrap();
    assert_eq!(opened.len(), MAX);
    lib.apply(&Edit::Hide(vec![("alpha".into(), true)]), NOW).unwrap();
    let rows = history::rows(&lib, opened.entries()).unwrap();
    assert_eq!(rows.len(), MAX);
    assert_eq!(rows.iter().filter(|r| r.url.is_none()).count(), MAX / 10);
    // about 7 s alone in a debug build, twice that beside the rest of the suite; a quadratic slip takes minutes
    assert!(started.elapsed() < Duration::from_secs(45), "{:?}", started.elapsed());
}
