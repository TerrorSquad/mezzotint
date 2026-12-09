//! What the owner has opened (ADR 0017): written in batches, dropped unwritten on a lock, sealed with a key,
//! cleared on request and never on a backup drive.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::labels::Rated;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::is_sealed;
use mezzotint_core::seen::{SEEN_WRITES, SeenWriter};
use mezzotint_core::stored::write_stored;
use mezzotint_core::verify::Progress;
use std::path::PathBuf;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";

fn library(keyed: bool) -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if keyed { "keyed" } else { "plain" }, &data);
    let lib = OpenLibrary::open(data.clone(), &|_| None, keyed.then(|| Key::parse(K1).unwrap())).unwrap();
    (d, data, lib)
}

fn writes() -> u32 {
    SEEN_WRITES.with(std::cell::Cell::get)
}

fn mark_100(seen: &SeenWriter) {
    for i in (0..50).rev() {
        seen.gallery(&format!("g{i:02}"));
        seen.picture(&format!("{i:012x}.png"));
    }
}

#[test]
fn seen_batched() {
    for keyed in [false, true] {
        let (_d, data, lib) = library(keyed);
        let path = data.join("stillroom/seen.json");
        let seen = SeenWriter::default();
        let start = writes();
        mark_100(&seen);
        seen.gallery("Not A Name");
        seen.picture("../x.png");
        assert!(!path.exists(), "nothing written while marking");
        seen.flush(&lib).unwrap();
        assert_eq!(writes() - start, 1, "one write for 100 marks");
        let (galleries, pictures) = lib.seen().unwrap();
        assert_eq!(galleries.len(), 50);
        assert_eq!(pictures.len(), 50);
        let raw = std::fs::read(&path).unwrap();
        assert_eq!(is_sealed(&raw), keyed);
        if keyed {
            for plain in [&b"g00"[..], b"000000000000.png", b"galleries"] {
                assert!(
                    !raw.windows(plain.len()).any(|w| w == plain),
                    "names never plain on disk"
                );
            }
        } else {
            let text = String::from_utf8(raw).unwrap();
            assert!(text.starts_with(r#"{"galleries":["g00","g01","#), "sorted: {text}");
        }
        // nothing pending: no write
        seen.flush(&lib).unwrap();
        assert_eq!(writes() - start, 1);
        // a later mark adds to what is there
        seen.gallery("zz");
        seen.flush(&lib).unwrap();
        assert_eq!(lib.seen().unwrap().0.len(), 51);
    }
}

#[test]
fn lock_drops_pending() {
    let (_d, data, lib) = library(false);
    let seen = SeenWriter::default();
    let start = writes();
    mark_100(&seen);
    seen.drop_pending();
    seen.flush(&lib).unwrap();
    assert_eq!(writes(), start, "locking writes nothing new");
    assert!(!data.join("stillroom/seen.json").exists());
}

/// A lock while a flush is writing: if the write then fails, the marks it took are not put back.
#[test]
fn failed_flush_after_lock_keeps_nothing() {
    let (_d, data, lib) = library(true);
    let path = data.join("stillroom/seen.json");
    write_stored(&path, b"{}", Some(&Key::parse(K2).unwrap())).unwrap();
    let seen = SeenWriter::default();
    mark_100(&seen);
    let (hold_tx, hold_rx) = std::sync::mpsc::channel::<()>();
    let (held_tx, held_rx) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        // another own file's write holds the own files' lock, so the flush waits inside its write
        let lib = &lib;
        s.spawn(move || {
            lib.update_own_json("prefs.json", |_| {
                held_tx.send(()).unwrap();
                hold_rx.recv().unwrap();
            })
            .unwrap();
        });
        held_rx.recv().unwrap();
        let flush = s.spawn(|| seen.flush(lib));
        while !seen.is_empty() {
            std::thread::yield_now();
        }
        seen.drop_pending();
        hold_tx.send(()).unwrap();
        assert!(flush.join().unwrap().is_err(), "seen.json is sealed with another key");
    });
    assert!(seen.is_empty(), "a lock dropped them: never put back");
    // without a drop in between, a failed flush keeps its marks for the next one
    mark_100(&seen);
    assert!(seen.flush(&lib).is_err());
    assert!(!seen.is_empty());
}

/// `seen.json` sealed with another key: flushing and clearing are errors and its bytes stay as they were.
#[test]
fn sealed_unreadable_seen_untouched() {
    let (_d, data, lib) = library(true);
    let path = data.join("stillroom/seen.json");
    write_stored(&path, b"{\"galleries\":[\"alpha\"]}", Some(&Key::parse(K2).unwrap())).unwrap();
    let before = std::fs::read(&path).unwrap();
    let seen = SeenWriter::default();
    mark_100(&seen);
    assert!(seen.flush(&lib).is_err());
    assert!(lib.clear_seen().is_err());
    assert!(lib.seen().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn clear_seen_empties() {
    let (_d, data, lib) = library(true);
    let seen = SeenWriter::default();
    mark_100(&seen);
    seen.flush(&lib).unwrap();
    lib.clear_seen().unwrap();
    let (g, p) = lib.seen().unwrap();
    assert!(g.is_empty() && p.is_empty());
    assert!(is_sealed(&std::fs::read(data.join("stillroom/seen.json")).unwrap()));
}

/// A backup copies every own file but `seen.json`.
#[test]
fn seen_not_in_backup() {
    let (d, data, lib) = library(true);
    let g = lib.galleries().unwrap();
    let g = g.first().map_or_else(|| "alpha".to_string(), |g| g.name.clone());
    lib.apply(&Edit::Ratings(vec![(Rated::Gallery(g), 4)]), 0).unwrap();
    lib.apply(&Edit::TagGroups(Vec::new()), 0).unwrap();
    lib.update_own_json("smart-folders.json", |v| v["folders"] = serde_json::json!([]))
        .unwrap();
    let seen = SeenWriter::default();
    mark_100(&seen);
    seen.flush(&lib).unwrap();
    let dest = d.path().join("backup");
    std::fs::create_dir(&dest).unwrap();
    lib.backup(&dest, &Progress::default()).unwrap().unwrap();
    for f in ["labels.json", "tag-groups.json", "smart-folders.json"] {
        assert!(dest.join("stillroom").join(f).exists(), "{f} backed up");
    }
    assert!(data.join("stillroom/seen.json").exists());
    assert!(!dest.join("stillroom/seen.json").exists(), "seen stays home");
}
