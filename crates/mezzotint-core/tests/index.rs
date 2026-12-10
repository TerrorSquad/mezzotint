#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::gallery::{GallerySummary, Picture, list_galleries, read_gallery, set_starred};
use mezzotint_core::index::{Index, SyncReport, stamp};
use mezzotint_core::key::{Key, KeyState};
use mezzotint_core::paths::{Library, LibraryError};
use mezzotint_core::sealed::seal;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";

/// The fixture library (tests/fixtures/library-*), in a temporary folder.
fn fixture(key: Option<&str>) -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if key.is_some() { "keyed" } else { "plain" }, &data);
    (d, data)
}

fn open(data: &Path, key: Option<&Key>) -> Library {
    Library::locate(data.to_path_buf(), &|_| None, key).unwrap()
}

/// Sets every file and folder under `dir` to `age` ago, so stamps are settled (not from the last 2 s).
fn backdate(dir: &Path, age: Duration) {
    let t = SystemTime::now() - age;
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            backdate(&e.path(), age);
        }
        std::fs::File::open(e.path()).unwrap().set_modified(t).unwrap();
    }
    std::fs::File::open(dir).unwrap().set_modified(t).unwrap();
}

fn everything(lib: &Library, key: Option<&Key>) -> Vec<(GallerySummary, Vec<Picture>)> {
    list_galleries(lib, key)
        .unwrap()
        .into_iter()
        .map(|g| {
            let p = read_gallery(lib, key, &g.name).unwrap();
            (g, p)
        })
        .collect()
}

fn sync(lib: &Library, key: Option<&Key>) -> SyncReport {
    Index::open(lib, key).unwrap().sync(lib, key).unwrap()
}

#[test]
fn listing_equal_with_and_without_index() {
    for k in [None, Some(K1)] {
        let (_d, data) = fixture(k);
        let key = k.map(|k| Key::parse(k).unwrap());
        let key = key.as_ref();
        let lib = open(&data, key);
        backdate(&data, Duration::from_secs(3600));
        let cold = everything(&lib, key); // builds the index
        assert_eq!(cold.len(), 4);
        assert_eq!(
            sync(&lib, key),
            SyncReport {
                synced: 0,
                kept: 4,
                removed: 0
            }
        );
        assert_eq!(everything(&lib, key), cold, "warm, from the index");
        std::fs::remove_dir_all(&lib.own_dir).unwrap();
        assert_eq!(everything(&lib, key), cold, "index built again from nothing");
    }
}

#[test]
fn outside_change_is_picked_up() {
    for k in [None, Some(K1)] {
        let (_d, data) = fixture(k);
        let key = k.map(|k| Key::parse(k).unwrap());
        let key = key.as_ref();
        let lib = open(&data, key);
        backdate(&data, Duration::from_secs(3600));
        assert_eq!(sync(&lib, key).synced, 4);
        let gamma = list_galleries(&lib, key)
            .unwrap()
            .into_iter()
            .find(|g| g.title == "gamma")
            .unwrap();
        let file = read_gallery(&lib, key, &gamma.name).unwrap()[0].file.clone();
        assert!(!read_gallery(&lib, key, &gamma.name).unwrap()[0].starred);
        assert!(!stamp(&lib, &gamma.name).is_empty(), "settled");

        set_starred(&lib, key, &gamma.name, &file, true).unwrap();
        assert_eq!(stamp(&lib, &gamma.name), "", "just written: not trusted yet");
        let r = sync(&lib, key);
        assert_eq!((r.synced, r.kept), (1, 3));
        let pics = read_gallery(&lib, key, &gamma.name).unwrap();
        assert!(pics.iter().find(|p| p.file == file).unwrap().starred);

        // a settled change (every time moved) is seen by its stamp alone
        backdate(&data, Duration::from_secs(7200));
        assert_eq!(
            sync(&lib, key),
            SyncReport {
                synced: 4,
                kept: 0,
                removed: 0
            }
        );

        // a gallery removed from disk vanishes from the index
        std::fs::remove_dir_all(lib.images_dir.join(&gamma.name)).unwrap();
        assert_eq!(sync(&lib, key).removed, 1);
        assert!(list_galleries(&lib, key).unwrap().iter().all(|g| g.name != gamma.name));
        assert!(read_gallery(&lib, key, &gamma.name).is_err());
    }
}

const PLAIN_HEADER: &[u8] = b"SQLite format 3\0";

#[test]
fn encrypted_index_has_no_plain_header() {
    let (_d, data) = fixture(Some(K1));
    let key = Key::parse(K1).unwrap();
    let lib = open(&data, Some(&key));
    list_galleries(&lib, Some(&key)).unwrap();
    let db = lib.own_dir.join("index.db");
    let bytes = std::fs::read(&db).unwrap();
    assert!(!bytes.starts_with(PLAIN_HEADER));
    let text = String::from_utf8_lossy(&bytes);
    assert!(!text.contains("galleries") && !text.contains("Beta Gallery"));

    // and without a key the index is plain
    let (_d, data) = fixture(None);
    let lib = open(&data, None);
    list_galleries(&lib, None).unwrap();
    assert!(
        std::fs::read(lib.own_dir.join("index.db"))
            .unwrap()
            .starts_with(PLAIN_HEADER)
    );
}

#[test]
fn stale_index_is_rebuilt_but_a_locked_library_never_touches_it() {
    // a plain library (no key-check) lets any key through, so the index can meet a key it wasn't made with: once the
    // library opens, an index that won't is a stale cache and is built again (with key B, or plain with none)
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("images/abc")).unwrap();
    let (k1, k2) = (Key::parse(K1).unwrap(), Key::parse(K2).unwrap());
    let lib = open(d.path(), Some(&k2));
    sync(&lib, Some(&k2));
    let db = lib.own_dir.join("index.db");
    assert_eq!(sync(&lib, Some(&k1)).synced, 1, "key A meets key B's index: rebuilt");
    assert_eq!(
        sync(&lib, None).synced,
        1,
        "an encrypted index with no key: rebuilt plain"
    );
    assert!(std::fs::read(&db).unwrap().starts_with(PLAIN_HEADER));
    assert_eq!(list_galleries(&lib, Some(&k2)).unwrap().len(), 1);

    // a sealed library with a wrong or missing key: the index is neither opened, changed nor made
    let (_d, data) = fixture(Some(K1));
    let lib = open(&data, Some(&k1));
    for key in [Some(&k2), None] {
        assert!(matches!(Index::open(&lib, key), Err(LibraryError::Locked(_))));
    }
    assert!(!lib.own_dir.exists(), "never created under a locked library");
    list_galleries(&lib, Some(&k1)).unwrap();
    let db = lib.own_dir.join("index.db");
    let before = std::fs::read(&db).unwrap();
    for key in [Some(&k2), None] {
        assert!(matches!(list_galleries(&lib, key), Err(LibraryError::Locked(_))));
    }
    assert_eq!(std::fs::read(&db).unwrap(), before);
}

#[test]
fn plain_index_is_removed_once_the_library_is_encrypted() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("images/abc")).unwrap();
    let lib = open(d.path(), None);
    sync(&lib, None);
    let db = lib.own_dir.join("index.db");
    let side = |s: &str| lib.own_dir.join(format!("index.db{s}"));
    let leftovers = || {
        for s in ["-wal", "-shm"] {
            std::fs::write(side(s), b"plain").unwrap();
        }
    };
    leftovers();
    // the library is encrypted: key-check appears, and the plain index (titles in the clear) must go, key or not
    let key = Key::parse(K1).unwrap();
    std::fs::write(
        d.path().join("key-check"),
        seal(mezzotint_core::key::CHECK_TEXT, key.content()),
    )
    .unwrap();
    assert!(matches!(
        Library::locate(d.path().to_path_buf(), &|_| None, None),
        Err(LibraryError::Locked(KeyState::Missing))
    ));
    assert!(!db.exists() && !side("-wal").exists() && !side("-shm").exists());
    // the same through a Library located before the key-check appeared
    std::fs::remove_file(d.path().join("key-check")).unwrap();
    sync(&lib, None);
    leftovers();
    std::fs::write(
        d.path().join("key-check"),
        seal(mezzotint_core::key::CHECK_TEXT, key.content()),
    )
    .unwrap();
    assert!(matches!(
        list_galleries(&lib, None),
        Err(LibraryError::Locked(KeyState::Missing))
    ));
    assert!(!db.exists() && !side("-wal").exists() && !side("-shm").exists());
}

#[test]
fn concurrent_syncs_never_fail_busy() {
    let d = tempfile::tempdir().unwrap();
    for g in ["a", "b", "c", "d"] {
        std::fs::create_dir_all(d.path().join("images").join(g)).unwrap();
    }
    // fresh times: stamps are '' so every sync writes
    let lib = open(d.path(), None);
    sync(&lib, None);
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                for _ in 0..20 {
                    Index::open(&lib, None).unwrap().sync(&lib, None).unwrap();
                }
            });
        }
    });
}

#[test]
fn index_errors_are_reported_not_a_dropped_gallery() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("images/abc")).unwrap();
    let lib = open(d.path(), None);
    sync(&lib, None);
    // an insert that fails while the delete before it works: the gallery must not just vanish from the list
    rusqlite::Connection::open(lib.own_dir.join("index.db"))
        .unwrap()
        .execute_batch("CREATE TRIGGER boom BEFORE INSERT ON galleries BEGIN SELECT RAISE(ABORT, 'boom'); END;")
        .unwrap();
    assert!(matches!(
        Index::open(&lib, None).unwrap().sync(&lib, None),
        Err(LibraryError::Index(_))
    ));
}

#[test]
fn damaged_plain_index_is_rebuilt_and_a_key_encrypts_it() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("images/abc")).unwrap();
    let lib = open(d.path(), None);
    std::fs::create_dir_all(&lib.own_dir).unwrap();
    let db = lib.own_dir.join("index.db");
    let mut junk = PLAIN_HEADER.to_vec();
    junk.extend(std::iter::repeat_n(0xA5, 4096));
    std::fs::write(&db, junk).unwrap();
    assert_eq!(sync(&lib, None).synced, 1);
    assert_eq!(list_galleries(&lib, None).unwrap().len(), 1);

    // the plain index meeting a key is built again, encrypted (it is only a cache)
    let key = Key::parse(K1).unwrap();
    assert_eq!(sync(&lib, Some(&key)).synced, 1);
    assert!(!std::fs::read(&db).unwrap().starts_with(PLAIN_HEADER));
}

/// `MEZZOTINT_BENCH_DATA=<big library> cargo nextest run --run-ignored only bench_50k`: on a library of about 300
/// galleries and 50k pictures, a sync (cold when `<data>/mezzotint/index.db` is missing) and a warm listing, timed.
/// Only the index, in Mezzotint's own folder, is written.
#[test]
#[ignore = "needs a 50k-picture library (MEZZOTINT_BENCH_DATA)"]
fn bench_50k() {
    let data = PathBuf::from(std::env::var("MEZZOTINT_BENCH_DATA").expect("bench_50k needs MEZZOTINT_BENCH_DATA"));
    let lib = open(&data, None);

    let t = Instant::now();
    let r = sync(&lib, None);
    let cold = t.elapsed();
    let mut warm = Duration::MAX;
    let mut list = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        list = list_galleries(&lib, None).unwrap();
        warm = warm.min(t.elapsed());
    }
    let pictures: usize = list.iter().map(|g| g.count).sum();
    println!(
        "bench_50k: {} galleries, {pictures} pictures; cold sync {cold:?} ({r:?}); warm list_galleries {warm:?}",
        list.len()
    );
    assert!(warm < Duration::from_millis(50), "warm listing {warm:?}");
    assert!(cold < Duration::from_secs(60), "cold sync {cold:?}");
}
