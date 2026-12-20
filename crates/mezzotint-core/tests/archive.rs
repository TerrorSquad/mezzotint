//! The download archive on disk: sealed segments of digests (never an address), records kept across a restart,
//! compaction that loses nothing, a broken segment that stops the engine, and the one-time import of the library's
//! `gallery.json` files (set-aside pictures and trashed galleries included).
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::archive::{Archive, COMPACT_AT, DIR, ImportReport, archive_ids};
use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::sealed::{SEALED_MAGIC, seal};
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";
const HOST: &str = "archive-site.test";

fn no_env(_: &str) -> Option<String> {
    None
}

fn key(keyed: bool) -> Option<Key> {
    keyed.then(|| Key::parse(K1).unwrap())
}

fn address(i: u32) -> String {
    format!("https://{HOST}/full/pic{i}.jpg")
}

/// What the archive keeps of one address.
fn ids(i: u32) -> Vec<String> {
    archive_ids([address(i).as_str()])
}

struct Lib {
    open: OpenLibrary,
    data: PathBuf,
    key: Option<Key>,
    _d: tempfile::TempDir,
}

fn library(keyed: bool) -> Lib {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    if let Some(k) = key(keyed) {
        std::fs::write(
            data.join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    let lib = OpenLibrary::open(data.clone(), &no_env, key(keyed)).unwrap();
    Lib {
        open: lib,
        data,
        key: key(keyed),
        _d: d,
    }
}

impl Lib {
    fn dir(&self) -> PathBuf {
        self.data.join("mezzotint").join(DIR)
    }

    fn segments(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = std::fs::read_dir(self.dir())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "seg"))
            .collect();
        out.sort();
        out
    }

    /// A gallery whose `gallery.json` lists `pictures` (by address number), under `images/<at>`.
    fn gallery(&self, at: &str, pictures: &[u32]) {
        let dir = self.data.join("images").join(at);
        std::fs::create_dir_all(&dir).unwrap();
        let files: Vec<_> = pictures
            .iter()
            .enumerate()
            .map(|(o, i)| {
                json!({ "file": format!("{i:012x}.jpg"), "offset": o, "via": format!("https://{HOST}/g"),
                                  "width": 800, "height": 600, "bytes": 100, "src": address(*i) })
            })
            .collect();
        let meta = json!({ "sources": [{ "url": format!("https://{HOST}/g/{at}") }], "files": files });
        write_stored(
            &dir.join("gallery.json"),
            meta.to_string().as_bytes(),
            self.key.as_ref(),
        )
        .unwrap();
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files(&p));
        } else {
            out.push(p);
        }
    }
    out
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn segments_sealed_no_addresses() {
    let seg_name = regex::Regex::new(r"^\d+-[0-9a-f]{8}\.seg$").unwrap();
    for keyed in [true, false] {
        let l = library(keyed);
        let mut a = Archive::open(&l.open).unwrap();
        for i in 0..3 {
            a.record(&ids(i), l.key.as_ref());
        }
        a.flush(&l.open).unwrap();
        let segs = l.segments();
        assert_eq!(segs.len(), 1);
        for f in files(&l.dir()) {
            let bytes = std::fs::read(&f).unwrap();
            assert!(
                !contains(&bytes, HOST.as_bytes()),
                "keyed={keyed}: the host in {}",
                f.display()
            );
            for i in 0..3 {
                assert!(!contains(&bytes, address(i).as_bytes()));
                assert!(!contains(&bytes, ids(i)[0].as_bytes()));
            }
            if keyed {
                assert!(bytes.starts_with(SEALED_MAGIC), "{} isn't sealed", f.display());
            }
        }
        if !keyed {
            assert_eq!(std::fs::read(&segs[0]).unwrap().len(), 3 * 16, "only 16-byte records");
        }
        // the name says nothing about the content: <ms>-<8 hex>.seg
        let name = segs[0].file_name().unwrap().to_string_lossy().into_owned();
        assert!(seg_name.is_match(&name), "{name}");
    }
}

#[test]
fn restart_keeps_records() {
    for keyed in [true, false] {
        let l = library(keyed);
        let mut a = Archive::open(&l.open).unwrap();
        a.record(&ids(7), l.key.as_ref());
        // nothing new: no segment
        a.flush(&l.open).unwrap();
        a.flush(&l.open).unwrap();
        assert_eq!(l.segments().len(), 1);
        let again = Archive::open(&l.open).unwrap();
        assert!(again.has_any(&ids(7), l.key.as_ref()));
        assert!(!again.has_any(&ids(8), l.key.as_ref()));
    }
}

#[test]
fn compaction_keeps_every_digest() {
    let l = library(true);
    let mut a = Archive::open(&l.open).unwrap();
    for i in 0..40 {
        a.record(&ids(i), l.key.as_ref());
        a.compact(&l.open).unwrap();
        assert!(l.segments().len() <= COMPACT_AT, "{} segments", l.segments().len());
    }
    let again = Archive::open(&l.open).unwrap();
    assert_eq!(again.len(), 40);
    assert!((0..40).all(|i| again.has_any(&ids(i), l.key.as_ref())));

    // a crash between the merged segment and removing the old ones: everything is there twice, counted once
    let segs = l.segments();
    let before: BTreeMap<PathBuf, Vec<u8>> = segs.iter().map(|p| (p.clone(), std::fs::read(p).unwrap())).collect();
    let mut a = Archive::open(&l.open).unwrap();
    let left = COMPACT_AT - 1 - a.segments();
    for i in 0..left {
        a.record(&ids(100 + u32::try_from(i).unwrap()), l.key.as_ref());
        a.flush(&l.open).unwrap();
    }
    let olds: BTreeMap<PathBuf, Vec<u8>> = l
        .segments()
        .iter()
        .map(|p| (p.clone(), std::fs::read(p).unwrap()))
        .collect();
    a.record(&ids(999), l.key.as_ref());
    a.compact(&l.open).unwrap();
    assert_eq!(l.segments().len(), 1, "merged");
    for (p, bytes) in &olds {
        std::fs::write(p, bytes).unwrap();
    }
    assert!(before.keys().all(|p| olds.contains_key(p)));
    let crashed = Archive::open(&l.open).unwrap();
    assert_eq!(crashed.len(), 40 + left + 1);
    assert!(crashed.has_any(&ids(999), l.key.as_ref()));
}

fn env() -> Env {
    Arc::new(|_: &str| None)
}

/// Every file under `dir` with its bytes; the open index's own SQLite files (its WAL moves on reads) left out.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    files(dir)
        .into_iter()
        .filter(|p| !p.file_name().unwrap().to_string_lossy().starts_with("index.db"))
        .map(|p| (p.clone(), std::fs::read(&p).unwrap()))
        .collect()
}

#[test]
fn torn_segment_is_error() {
    let l = library(true);
    let mut a = Archive::open(&l.open).unwrap();
    a.record(&ids(1), l.key.as_ref());
    a.flush(&l.open).unwrap();
    let seg = l.segments().remove(0);

    // cut short by 5 bytes: it doesn't unseal
    let whole = std::fs::read(&seg).unwrap();
    std::fs::write(&seg, &whole[..whole.len() - 5]).unwrap();
    let e = Archive::open(&l.open).err().unwrap();
    assert!(matches!(e, LibraryError::Archive(_)), "{e:?}");
    assert!(e.to_string().contains("archive"), "{e}");
    let lib = Arc::new(l.open);
    let before = snapshot(&l.data);
    assert!(Downloads::start(lib.clone(), &env()).is_err());
    assert_eq!(snapshot(&l.data), before, "nothing written");

    // sealed with another key
    std::fs::write(&seg, &whole).unwrap();
    assert!(Archive::open(&lib).is_ok());
    write_stored(&seg, &[0u8; 16], Some(&Key::parse(K2).unwrap())).unwrap();
    assert!(matches!(Archive::open(&lib), Err(LibraryError::Archive(_))));
    let before = snapshot(&l.data);
    assert!(Downloads::start(lib, &env()).is_err());
    assert_eq!(snapshot(&l.data), before, "nothing written");

    // plain: a record cut off
    let p = library(false);
    let mut a = Archive::open(&p.open).unwrap();
    a.record(&ids(1), None);
    a.flush(&p.open).unwrap();
    let seg = p.segments().remove(0);
    std::fs::write(&seg, [0u8; 11]).unwrap();
    assert!(matches!(Archive::open(&p.open), Err(LibraryError::Archive(_))));
}

#[test]
fn import_once() {
    for keyed in [true, false] {
        let l = library(keyed);
        l.gallery("one", &[1, 2]);
        l.gallery("two", &[3]);
        l.gallery("three", &[4, 5, 6]);
        // won't parse: skipped and counted
        let bad = l.data.join("images").join("four");
        std::fs::create_dir_all(&bad).unwrap();
        write_stored(&bad.join("gallery.json"), b"{ not json", l.key.as_ref()).unwrap();
        let gallery_jsons = snapshot(&l.data.join("images"));
        let mut a = Archive::open(&l.open).unwrap();
        let report = a.import(&l.open).unwrap();
        assert_eq!(
            report,
            ImportReport {
                galleries: 3,
                addresses: 6,
                skipped: 1
            },
            "keyed={keyed}"
        );
        assert!((1..=6).all(|i| a.has_any(&ids(i), l.key.as_ref())));
        assert_eq!(
            snapshot(&l.data.join("images")),
            gallery_jsons,
            "gallery.json is only read"
        );
        let marker = std::fs::read(l.dir().join("imported")).unwrap();
        assert_eq!(marker.starts_with(SEALED_MAGIC), keyed);

        // a second start doesn't import again (the marker is there)
        l.gallery("five", &[9]);
        let mut again = Archive::open(&l.open).unwrap();
        assert_eq!(again.import(&l.open).unwrap(), ImportReport::default());
        assert!(!again.has_any(&ids(9), l.key.as_ref()));
        assert!(again.has_any(&ids(4), l.key.as_ref()));
        // deleting the marker forces one
        std::fs::remove_file(l.dir().join("imported")).unwrap();
        let mut forced = Archive::open(&l.open).unwrap();
        assert_eq!(forced.import(&l.open).unwrap().galleries, 4);
        assert!(forced.has_any(&ids(9), l.key.as_ref()));
    }
}

#[test]
fn set_aside_import() {
    let l = library(true);
    l.gallery("one", &[1, 2]);
    // picture 2 set aside: renamed `.deleted` and in deleted.json, still listed in gallery.json
    let dir = l.data.join("images").join("one");
    let file = format!("{:012x}.jpg", 2);
    write_stored(&dir.join(format!("{file}.deleted")), b"x", l.key.as_ref()).unwrap();
    write_stored(
        &dir.join("deleted.json"),
        json!({ file: 1_700_000_000_000u64 }).to_string().as_bytes(),
        l.key.as_ref(),
    )
    .unwrap();
    let mut a = Archive::open(&l.open).unwrap();
    a.import(&l.open).unwrap();
    assert!(a.has_any(&ids(2), l.key.as_ref()));
}

#[test]
fn trashed_gallery_import() {
    for keyed in [true, false] {
        let l = library(keyed);
        l.gallery(".trash/1700000000000-gone", &[11, 12]);
        let mut a = Archive::open(&l.open).unwrap();
        let report = a.import(&l.open).unwrap();
        assert_eq!((report.galleries, report.addresses), (1, 2), "keyed={keyed}");
        assert!(a.has_any(&ids(11), l.key.as_ref()) && a.has_any(&ids(12), l.key.as_ref()));
        // the import's records are on disk
        assert!(Archive::open(&l.open).unwrap().has_any(&ids(12), l.key.as_ref()));
    }
}

#[test]
fn flush_never_compacts() {
    let l = library(false);
    let mut a = Archive::open(&l.open).unwrap();
    for i in 0..u32::try_from(COMPACT_AT).unwrap() + 3 {
        a.record(&ids(i), None);
        a.flush(&l.open).unwrap();
    }
    assert_eq!(l.segments().len(), COMPACT_AT + 3, "a flush only appends");
    // a flush is due at once the first time, then not again for a few seconds unless many records wait
    let mut b = Archive::open(&l.open).unwrap();
    assert!(!b.flush_due(), "nothing waits");
    b.record(&ids(500), None);
    assert!(b.flush_due());
    b.flush(&l.open).unwrap();
    b.record(&ids(501), None);
    assert!(!b.flush_due(), "throttled");
    for i in 0..300 {
        b.record(&ids(1000 + i), None);
    }
    assert!(b.flush_due(), "many waiting");
    b.compact(&l.open).unwrap();
    assert_eq!(l.segments().len(), 1, "merged at idle or shutdown");
}

#[test]
fn stuck_segment_no_compaction_loop() {
    let l = library(false);
    let mut a = Archive::open(&l.open).unwrap();
    for i in 0..u32::try_from(COMPACT_AT).unwrap() - 1 {
        a.record(&ids(i), None);
        a.flush(&l.open).unwrap();
    }
    // one segment can't be removed (here a folder in its place)
    let stuck = l.segments().remove(0);
    std::fs::remove_file(&stuck).unwrap();
    std::fs::create_dir(&stuck).unwrap();
    std::fs::write(stuck.join("x"), b"x").unwrap();
    a.record(&ids(900), None);
    a.compact(&l.open).unwrap();
    assert!(stuck.is_dir());
    assert_eq!(
        a.segments(),
        2,
        "the merged one and the one that wouldn't go, still listed"
    );
    for i in 0..5 {
        a.record(&ids(1000 + i), None);
        a.compact(&l.open).unwrap();
    }
    assert_eq!(a.segments(), 7, "no further merge: one new segment per flush");
    assert!(a.has_any(&ids(1004), None) && a.has_any(&ids(3), None));
}

#[test]
fn digest_tells_hosts_and_queries_apart() {
    let one = |u: &str| archive_ids([u]);
    assert_ne!(
        one("https://a.example/img/001.jpg"),
        one("https://b.example/img/001.jpg")
    );
    assert_ne!(
        one("https://a.example/view.php?id=1"),
        one("https://a.example/view.php?id=2")
    );
    assert_eq!(
        one("https://a.example/view.php?id=1&s=2"),
        one("https://a.example/view.php?s=2&id=1"),
        "the query is sorted"
    );
    // the identity read from a query value: that value is the picture, the rest of the query isn't
    assert_eq!(
        one("https://a.example/view.php?img=cat.jpg&t=1"),
        one("https://a.example/view.php?img=cat.jpg&t=2")
    );
    assert_eq!(
        one("https://A.example/img/001.jpg"),
        one("https://a.example/img/001.jpg")
    );
    let l = library(true);
    let mut a = Archive::open(&l.open).unwrap();
    a.record(&one("https://a.example/img/001.jpg"), l.key.as_ref());
    assert!(!a.has_any(&one("https://b.example/img/001.jpg"), l.key.as_ref()));
    assert!(a.has_any(&one("https://a.example/img/001.jpg"), l.key.as_ref()));
}

#[test]
fn old_digest_imported_again() {
    for keyed in [true, false] {
        let l = library(keyed);
        l.gallery("one", &[1]);
        let mut a = Archive::open(&l.open).unwrap();
        a.record(&ids(50), l.key.as_ref());
        a.flush(&l.open).unwrap();
        // the marker an archive of the first digest wrote: no version
        write_stored(&l.dir().join("imported"), br#"{"at":"t"}"#, l.key.as_ref()).unwrap();
        let mut old = Archive::open(&l.open).unwrap();
        assert!(
            !old.has_any(&ids(50), l.key.as_ref()),
            "keyed={keyed}: old records not trusted"
        );
        assert_eq!(old.import(&l.open).unwrap().galleries, 1);
        assert!(old.has_any(&ids(1), l.key.as_ref()));
        assert_eq!(l.segments().len(), 1, "the old segment went");
        // imported once: the next start keeps what it has
        let again = Archive::open(&l.open).unwrap();
        assert!(again.has_any(&ids(1), l.key.as_ref()));
        let mut again = again;
        assert_eq!(again.import(&l.open).unwrap(), ImportReport::default());
    }
}

#[test]
fn plain_segment_in_keyed_library_reimports() {
    let l = library(true);
    l.gallery("one", &[1]);
    let mut a = Archive::open(&l.open).unwrap();
    a.import(&l.open).unwrap();
    // a plain segment put in beside the sealed ones
    std::fs::write(l.dir().join("1-00000000.seg"), [7u8; 16]).unwrap();
    let mut b = Archive::open(&l.open).unwrap();
    assert!(b.is_empty(), "not trusted");
    b.import(&l.open).unwrap();
    assert!(b.has_any(&ids(1), l.key.as_ref()));
    assert!(!l.dir().join("1-00000000.seg").exists());
    assert!(
        l.segments()
            .iter()
            .all(|p| std::fs::read(p).unwrap().starts_with(SEALED_MAGIC))
    );
}

/// Cleared, nothing is known on the disk or in memory, the next start imports nothing again, and new pictures are
/// remembered as before.
#[test]
fn clear_forgets_and_stays_cleared() {
    for keyed in [true, false] {
        let l = library(keyed);
        let mut a = Archive::open(&l.open).unwrap();
        a.record(&ids(1), l.key.as_ref());
        a.flush(&l.open).unwrap();
        a.record(&ids(2), l.key.as_ref());
        a.clear().unwrap();
        a.flush(&l.open).unwrap();
        assert!(!a.has_any(&ids(1), l.key.as_ref()) && !a.has_any(&ids(2), l.key.as_ref()));
        let mut again = Archive::open(&l.open).unwrap();
        assert!(!again.has_any(&ids(1), l.key.as_ref()) && !again.has_any(&ids(2), l.key.as_ref()));
        again.record(&ids(3), l.key.as_ref());
        again.flush(&l.open).unwrap();
        assert!(Archive::open(&l.open).unwrap().has_any(&ids(3), l.key.as_ref()));
    }
}
