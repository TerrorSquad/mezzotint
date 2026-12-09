//! Where each gallery was left (ADR 0020): `places.json` written in batches like seen, sealed with a key, unknown
//! keys kept, the oldest let go past `MAX_PLACES`, dropped unwritten on a lock, cleared on request, never on a backup
//! drive, and renamed with the gallery folders and picture names by an Encrypt.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::convert::{Done, Kind, Progress as ConvertProgress, begin, finish_commit, resume};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::places::{MAX_PLACES, PLACE_WRITES, Place, PlaceWriter, ViewMode};
use mezzotint_core::sealed::{SEALED_MAGIC, is_sealed};
use mezzotint_core::stored::{read_stored, write_stored};
use mezzotint_core::verify::Progress;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";

fn no_env(_: &str) -> Option<String> {
    None
}

fn library(keyed: bool) -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if keyed { "keyed" } else { "plain" }, &data);
    let lib = OpenLibrary::open(data.clone(), &no_env, keyed.then(|| Key::parse(K1).unwrap())).unwrap();
    (d, data, lib)
}

fn writes() -> u32 {
    PLACE_WRITES.with(std::cell::Cell::get)
}

fn place(file: &str, mode: ViewMode) -> Place {
    Place {
        file: file.into(),
        mode,
    }
}

fn set_100(w: &PlaceWriter) {
    for i in 0..100 {
        w.set(
            &format!("g{:02}", i % 50),
            &place(&format!("{i:012x}.png"), ViewMode::Strip),
        );
    }
}

#[test]
fn places_format() {
    let (_d, data, lib) = library(false);
    let w = PlaceWriter::default();
    w.set("beta", &place("bbbbbbbbbbbb.jpg", ViewMode::Single));
    w.set("alpha", &place("aaaaaaaaaaaa.png", ViewMode::Strip));
    w.set("gamma", &place("cccccccccccc.webp", ViewMode::Spread));
    w.flush(&lib).unwrap();
    insta::assert_snapshot!(std::fs::read_to_string(data.join("stillroom/places.json")).unwrap());
}

#[test]
fn places_keyed_roundtrip() {
    let (_d, data, lib) = library(true);
    let w = PlaceWriter::default();
    w.set("alpha", &place("aaaaaaaaaaaa.png", ViewMode::Strip));
    w.flush(&lib).unwrap();
    let raw = std::fs::read(data.join("stillroom/places.json")).unwrap();
    assert!(is_sealed(&raw));
    for plain in [&b"alpha"[..], b"aaaaaaaaaaaa", b"strip", b"galleries"] {
        assert!(!raw.windows(plain.len()).any(|w| w == plain), "never plain on disk");
    }
    assert_eq!(
        lib.place("alpha").unwrap(),
        Some(place("aaaaaaaaaaaa.png", ViewMode::Strip))
    );
    assert_eq!(lib.place("beta").unwrap(), None);
}

/// Bad names never get in, from the writer or the file; a mode this version doesn't know reads as Single.
#[test]
fn bad_names_ignored() {
    let (_d, data, lib) = library(false);
    let w = PlaceWriter::default();
    w.set("Not A Name", &place("aaaaaaaaaaaa.png", ViewMode::Single));
    w.set("alpha", &place("../x.png", ViewMode::Single));
    assert!(w.is_empty());
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(
        data.join("stillroom/places.json"),
        r#"{"galleries":{"alpha":{"file":"../x.png"},"beta":{"file":"bbbbbbbbbbbb.jpg","mode":"wavy"},"Bad":{"file":"cccccccccccc.png"}}}"#,
    )
    .unwrap();
    assert_eq!(lib.place("alpha").unwrap(), None);
    assert_eq!(
        lib.place("beta").unwrap(),
        Some(place("bbbbbbbbbbbb.jpg", ViewMode::Single))
    );
    assert_eq!(lib.places().unwrap().len(), 1);
}

#[test]
fn unknown_keys_kept() {
    let (_d, data, lib) = library(false);
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(
        data.join("stillroom/places.json"),
        r#"{"later":1,"galleries":{"beta":{"file":"bbbbbbbbbbbb.jpg","mode":"spread"}}}"#,
    )
    .unwrap();
    let w = PlaceWriter::default();
    w.set("alpha", &place("aaaaaaaaaaaa.png", ViewMode::Strip));
    w.flush(&lib).unwrap();
    let v: Value = serde_json::from_slice(&std::fs::read(data.join("stillroom/places.json")).unwrap()).unwrap();
    assert_eq!(v["later"], json!(1));
    assert_eq!(
        v["galleries"]["beta"],
        json!({"file": "bbbbbbbbbbbb.jpg", "mode": "spread"})
    );
    lib.clear_places().unwrap();
    let v: Value = serde_json::from_slice(&std::fs::read(data.join("stillroom/places.json")).unwrap()).unwrap();
    assert_eq!(v, json!({"later": 1, "galleries": {}}));
}

/// `places.json` sealed with another key: reading, flushing and clearing are errors and its bytes stay as they were.
#[test]
fn sealed_unreadable_is_error() {
    let (_d, data, lib) = library(true);
    let path = data.join("stillroom/places.json");
    write_stored(&path, b"{\"galleries\":{}}", Some(&Key::parse(K2).unwrap())).unwrap();
    let before = std::fs::read(&path).unwrap();
    let w = PlaceWriter::default();
    set_100(&w);
    assert!(w.flush(&lib).is_err());
    assert!(!w.is_empty(), "kept for the next flush");
    assert!(lib.place("alpha").is_err());
    assert!(lib.places().is_err());
    assert!(lib.clear_places().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn places_batched() {
    for keyed in [false, true] {
        let (_d, data, lib) = library(keyed);
        let path = data.join("stillroom/places.json");
        let w = PlaceWriter::default();
        let start = writes();
        set_100(&w);
        assert!(!path.exists(), "nothing written while setting");
        // what was set is known at once, before it is written
        assert_eq!(w.get("g07"), Some(place(&format!("{:012x}.png", 57), ViewMode::Strip)));
        w.flush(&lib).unwrap();
        assert_eq!(writes() - start, 1, "one write for 100 sets");
        assert!(w.is_empty());
        assert_eq!(lib.places().unwrap().len(), 50);
        assert_eq!(lib.place("g07").unwrap(), w.get("g07"), "the last set wins");
        w.flush(&lib).unwrap();
        assert_eq!(writes() - start, 1, "nothing pending: no write");
    }
}

#[test]
fn lock_drops_pending_places() {
    let (_d, data, lib) = library(true);
    let w = PlaceWriter::default();
    w.set("alpha", &place("aaaaaaaaaaaa.png", ViewMode::Single));
    w.flush(&lib).unwrap();
    let start = writes();
    w.set("alpha", &place("bbbbbbbbbbbb.png", ViewMode::Strip));
    w.set("beta", &place("cccccccccccc.png", ViewMode::Strip));
    // quick-hide: what waits goes; what was written stays known
    w.drop_pending();
    assert_eq!(w.get("alpha"), Some(place("aaaaaaaaaaaa.png", ViewMode::Single)));
    assert_eq!(w.get("beta"), None);
    w.flush(&lib).unwrap();
    assert_eq!(writes(), start, "nothing new written");
    // a lock: nothing held in memory at all
    w.set("beta", &place("cccccccccccc.png", ViewMode::Strip));
    w.forget();
    assert!(w.is_empty());
    assert_eq!(w.get("alpha"), None);
    w.flush(&lib).unwrap();
    assert_eq!(writes(), start);
    assert_eq!(lib.places().unwrap().len(), 1);
    assert!(data.join("stillroom/places.json").exists());
}

/// What was read at open fills the writer without hiding a place set since.
#[test]
fn load_keeps_newer() {
    let (_d, _data, lib) = library(false);
    let w = PlaceWriter::default();
    w.set("alpha", &place("aaaaaaaaaaaa.png", ViewMode::Single));
    w.set("beta", &place("bbbbbbbbbbbb.png", ViewMode::Single));
    w.flush(&lib).unwrap();
    let fresh = PlaceWriter::default();
    fresh.set("alpha", &place("cccccccccccc.png", ViewMode::Strip));
    fresh.load(lib.places().unwrap());
    assert_eq!(fresh.get("alpha"), Some(place("cccccccccccc.png", ViewMode::Strip)));
    assert_eq!(fresh.get("beta"), Some(place("bbbbbbbbbbbb.png", ViewMode::Single)));
}

#[test]
fn max_places() {
    let (_d, _data, lib) = library(false);
    let w = PlaceWriter::default();
    for i in 0..MAX_PLACES {
        w.set(&format!("g{i}"), &place("aaaaaaaaaaaa.png", ViewMode::Single));
    }
    w.flush(&lib).unwrap();
    // g0 written again: the most recent now, so g1 and g2 are the oldest
    w.set("g0", &place("bbbbbbbbbbbb.png", ViewMode::Single));
    w.set("new-1", &place("aaaaaaaaaaaa.png", ViewMode::Single));
    w.set("new-2", &place("aaaaaaaaaaaa.png", ViewMode::Single));
    w.flush(&lib).unwrap();
    let all = lib.places().unwrap();
    assert_eq!(all.len(), MAX_PLACES);
    assert!(all.contains_key("g0") && all.contains_key("new-1") && all.contains_key("new-2"));
    assert!(
        !all.contains_key("g1") && !all.contains_key("g2"),
        "the least recently written go first"
    );
    assert!(all.contains_key("g3"));
}

/// A backup copies every own file but `seen.json` and `places.json`.
#[test]
fn places_not_in_backup() {
    let (d, data, lib) = library(true);
    lib.update_own_json("smart-folders.json", |v| v["folders"] = json!([]))
        .unwrap();
    let w = PlaceWriter::default();
    set_100(&w);
    w.flush(&lib).unwrap();
    let dest = d.path().join("backup");
    std::fs::create_dir(&dest).unwrap();
    lib.backup(&dest, &Progress::default()).unwrap().unwrap();
    assert!(dest.join("stillroom/smart-folders.json").exists());
    assert!(data.join("stillroom/places.json").exists());
    assert!(!dest.join("stillroom/places.json").exists(), "places stay home");
}

fn encrypt(data: &Path, new: &Key) {
    begin(data, &no_env, Kind::Encrypt, None, new).unwrap();
    assert_eq!(
        resume(data, &no_env, None, new, &ConvertProgress::default()).unwrap(),
        Done::Finished
    );
    finish_commit(data, new).unwrap();
}

/// An Encrypt seals `places.json` and renames the gallery folders (its keys) and picture names it holds.
#[test]
fn folder_refs_rename_places() {
    let (_d, data, lib) = library(false);
    std::fs::remove_dir_all(data.join("images/Not_A_Gallery")).unwrap();
    lib.sync().unwrap();
    let picture = lib.pictures("alpha").unwrap()[0].file.clone();
    let w = PlaceWriter::default();
    w.set("alpha", &place(&picture, ViewMode::Strip));
    w.flush(&lib).unwrap();
    drop(lib);
    let new = Key::parse(K2).unwrap();
    encrypt(&data, &new);
    let raw = std::fs::read(data.join("stillroom/places.json")).unwrap();
    assert!(raw.starts_with(SEALED_MAGIC), "nothing plain left");
    let lib = OpenLibrary::open(data.clone(), &no_env, Some(Key::parse(K2).unwrap())).unwrap();
    lib.sync().unwrap();
    let alpha = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.title == "alpha")
        .unwrap()
        .name;
    assert_ne!(alpha, "alpha");
    let p = lib.place(&alpha).unwrap().unwrap();
    assert_eq!(p.mode, ViewMode::Strip);
    assert_ne!(p.file, picture, "the new content id");
    assert!(lib.pictures(&alpha).unwrap().iter().any(|x| x.file == p.file));
    let text = String::from_utf8(read_stored(&data.join("stillroom/places.json"), Some(&new)).unwrap()).unwrap();
    assert!(!text.contains("\"alpha\""), "{text}");
}

/// A purge that deletes a trashed gallery forgets its place; another gallery's stays.
#[test]
fn purge_forgets_place() {
    const NOW: u64 = 1_800_000_000_000;
    const DAY: u64 = 86_400_000;
    let (_d, _data, lib) = library(false);
    lib.sync().unwrap();
    let w = PlaceWriter::default();
    w.set("alpha", &place("aaaaaaaaaaaa.png", ViewMode::Single));
    w.set("beta", &place("bbbbbbbbbbbb.png", ViewMode::Single));
    w.flush(&lib).unwrap();
    lib.apply(&mezzotint_core::edits::Edit::TrashGalleries(vec!["alpha".into()]), NOW)
        .unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    lib.purge(NOW + 31 * DAY, &stop);
    let all = lib.places().unwrap();
    assert!(!all.contains_key("alpha") && all.contains_key("beta"), "{all:?}");
}
