//! Smart folders (ADR 0017): what `smart-folders.json` holds (snapshot, sealed round trip), Match all and any through
//! the one evaluator, a query that no longer parses holding nothing, undo, and edits of the undoable own files never
//! replacing a file they can't read.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::labels::{Colour, Rated, TagGroup};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::query::parse;
use mezzotint_core::sealed::is_sealed;
use mezzotint_core::smart::{MAX_SMART, Match, Place, SmartFolder};
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::PathBuf;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";
const FILE: &str = "smart-folders.json";

fn library(keyed: bool) -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if keyed { "keyed" } else { "plain" }, &data);
    let lib = OpenLibrary::open(data.clone(), &|_| None, keyed.then(|| Key::parse(K1).unwrap())).unwrap();
    lib.sync().unwrap();
    (d, data, lib)
}

fn now() -> jiff::ZonedDateTime {
    jiff::Timestamp::from_second(1_796_036_400)
        .unwrap()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
}

fn folder(id: &str, name: &str, matches: Match, query: &str) -> SmartFolder {
    SmartFolder {
        id: id.into(),
        name: name.into(),
        matches,
        query: query.into(),
        place: Place::Galleries,
    }
}

fn own(lib: &OpenLibrary, name: &str) -> Vec<u8> {
    std::fs::read(lib.paths().own_dir.join(name)).unwrap()
}

fn names(lib: &OpenLibrary) -> Vec<String> {
    lib.galleries().unwrap().into_iter().map(|g| g.name).collect()
}

#[test]
fn smart_format() {
    let (_d, _data, lib) = library(false);
    let list = vec![
        folder("best0001", "  Best ", Match::All, "rating>=4 -unseen"),
        folder("red00001", "Red or noted", Match::Any, "label:red has:note"),
    ];
    let a = lib.apply(&Edit::SmartFolders(list), 0).unwrap();
    assert_eq!(a.undo, Edit::SmartFolders(Vec::new()));
    insta::assert_snapshot!(String::from_utf8(own(&lib, FILE)).unwrap());
    let got = lib.smart_folders().unwrap();
    assert_eq!(got[0].name, "Best", "trimmed");
    assert_eq!(got[1].matches, Match::Any);
}

#[test]
fn smart_keyed_roundtrip() {
    let (_d, _data, lib) = library(true);
    let list = vec![folder("best0001", "Favourites", Match::All, "tag:holiday rating>=4")];
    lib.apply(&Edit::SmartFolders(list.clone()), 0).unwrap();
    let raw = own(&lib, FILE);
    assert!(is_sealed(&raw));
    for plain in [&b"Favourites"[..], b"holiday", b"folders", b"best0001"] {
        assert!(!raw.windows(plain.len()).any(|w| w == plain), "nothing plain");
    }
    assert_eq!(lib.smart_folders().unwrap(), list);
    // sealed under another key: an error, never an empty list an edit would then replace
    write_stored(&lib.paths().own_dir.join(FILE), b"{}", Some(&Key::parse(K2).unwrap())).unwrap();
    let before = own(&lib, FILE);
    assert!(lib.smart_folders().is_err());
    assert!(lib.apply(&Edit::SmartFolders(list), 0).is_err());
    assert_eq!(own(&lib, FILE), before);
}

#[test]
fn smart_any_and_all() {
    for keyed in [false, true] {
        let (_d, _data, lib) = library(keyed);
        let all: HashSet<String> = names(&lib).into_iter().collect();
        let mut list = names(&lib);
        list.sort();
        let (a, b) = (list[0].clone(), list[1].clone());
        lib.apply(&Edit::Ratings(vec![(Rated::Gallery(a.clone()), 5)]), 0)
            .unwrap();
        lib.apply(&Edit::ColourLabels(vec![(b.clone(), Some(Colour::Red))]), 0)
            .unwrap();
        let held = |m, q: &str| lib.smart_galleries(&folder("f0000001", "f", m, q), &now()).unwrap();
        assert_eq!(held(Match::All, "rating>=4 label:red"), HashSet::new());
        assert_eq!(
            held(Match::Any, "rating>=4 label:red"),
            HashSet::from([a.clone(), b.clone()])
        );
        let mut not_b = all.clone();
        not_b.remove(&b);
        assert_eq!(
            held(Match::Any, "rating>=4 -label:red"),
            not_b,
            "a is rated, the rest but b aren't red"
        );
        assert_eq!(
            held(Match::Any, "rating>=4 label:red -unseen"),
            HashSet::from([a.clone(), b.clone()])
        );
        assert_eq!(
            held(Match::All, ""),
            all,
            "match all of nothing: everything, as an empty search"
        );
        assert!(held(Match::Any, "").is_empty(), "match any of nothing: nothing");
        assert_eq!(
            held(Match::All, "rating>=4"),
            lib.galleries_matching(&parse("rating>=4").unwrap(), &now()).unwrap(),
            "the one evaluator"
        );
    }
}

#[test]
fn smart_bad_query_holds_nothing() {
    let (_d, _data, lib) = library(false);
    for (m, q) in [
        (Match::All, "rating:9"),
        (Match::Any, "label:pink cats"),
        (Match::All, "\"open"),
    ] {
        let f = folder("bad00001", "Bad", m, q);
        lib.apply(&Edit::SmartFolders(vec![f.clone()]), 0).unwrap();
        let f = lib.smart_folders().unwrap().remove(0);
        assert!(lib.smart_galleries(&f, &now()).unwrap().is_empty(), "{q}");
        // the screen says why
        assert!(parse(&f.query).is_err());
    }
}

/// A query over `MAX_QUERY` is refused whole, never cut into another query.
#[test]
fn smart_long_query_refused() {
    let (_d, _data, lib) = library(false);
    let long = "a ".repeat(mezzotint_core::query::MAX_QUERY);
    let f = folder("long0001", "Long", Match::All, &long);
    assert!(lib.apply(&Edit::SmartFolders(vec![f]), 0).is_err());
    assert_eq!(lib.smart_folders().unwrap().len(), 0);
}

#[test]
fn smart_undo() {
    for keyed in [false, true] {
        let (_d, _data, lib) = library(keyed);
        let start = vec![
            folder("aaaa0001", "One", Match::All, "unseen"),
            folder("aaaa0002", "Two", Match::Any, "label:blue rating:5"),
        ];
        lib.apply(&Edit::SmartFolders(start.clone()), 0).unwrap();
        // something later versions write: kept through edits and their undo
        lib.update_own_json(FILE, |v| {
            v["later"] = json!(1);
            v["folders"][0]["icon"] = json!("star");
            v["folders"]
                .as_array_mut()
                .unwrap()
                .insert(1, json!({"id": "zzzz0001", "matches": "most"}));
        })
        .unwrap();
        let before: Value = lib.read_own_json(FILE, Value::Null).unwrap();
        let mut next = start.clone();
        next.remove(1);
        next[0].name = "Renamed".into();
        next.push(folder("aaaa0003", "Three", Match::All, "has:note"));
        let applied = lib.apply(&Edit::SmartFolders(next.clone()), 0).unwrap();
        assert_eq!(lib.smart_folders().unwrap(), next);
        assert_eq!(applied.undo, Edit::SmartFolders(start));
        let mid: Value = lib.read_own_json(FILE, Value::Null).unwrap();
        assert_eq!(mid["folders"][0]["icon"], "star", "unknown fields follow the id");
        assert_eq!(
            mid["folders"][1]["id"], "zzzz0001",
            "an entry that doesn't read stays in place"
        );
        let redo = lib.apply(&applied.undo, 0).unwrap();
        assert_eq!(lib.read_own_json::<Value>(FILE, Value::Null).unwrap(), before);
        assert_eq!(redo.undo, Edit::SmartFolders(next));
        let long: Vec<_> = (0..120)
            .map(|i| folder(&format!("x{i:07}"), "n", Match::All, ""))
            .collect();
        lib.apply(&Edit::SmartFolders(long), 0).unwrap();
        assert_eq!(lib.smart_folders().unwrap().len(), MAX_SMART);
        assert!(
            lib.apply(&Edit::SmartFolders(vec![folder("../x", "n", Match::All, "")]), 0)
                .is_err()
        );
    }
}

/// An edit of `labels.json`, `tag-groups.json` or `smart-folders.json` reads the file strictly: plain bytes that
/// aren't JSON, or JSON of another shape, are an error and stay as they are (a lenient read would make them empty
/// and the write would lose them). A change that changes nothing writes nothing.
#[test]
fn strict_reads_never_overwrite() {
    let (_d, _data, lib) = library(false);
    let edits = [
        ("labels.json", Edit::Ratings(vec![(Rated::Gallery("alpha".into()), 3)])),
        (
            "labels.json",
            Edit::ColourLabels(vec![("alpha".into(), Some(Colour::Red))]),
        ),
        (
            "tag-groups.json",
            Edit::TagGroups(vec![TagGroup {
                id: "people01".into(),
                name: "P".into(),
                colour: Colour::Blue,
                tags: vec![],
            }]),
        ),
        (
            "smart-folders.json",
            Edit::SmartFolders(vec![folder("aaaa0001", "A", Match::All, "")]),
        ),
    ];
    let bad: [&[u8]; 4] = [
        b"{\"galleries\": {",
        b"[1, 2]",
        b"{\"galleries\": [], \"groups\": 7, \"folders\": {}}",
        b"\xff\xfe",
    ];
    for (file, edit) in &edits {
        for bytes in bad {
            let path = lib.paths().own_dir.join(file);
            std::fs::write(&path, bytes).unwrap();
            assert!(
                lib.apply(edit, 0).is_err(),
                "{file}: {:?}",
                String::from_utf8_lossy(bytes)
            );
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "{file} left as it was");
        }
    }
    // a no-op: no write
    let path = lib.paths().own_dir.join("labels.json");
    std::fs::write(&path, br#"{"galleries": {"alpha": {"rating": 3}}, "pictures": {}}"#).unwrap();
    let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(t)
        .unwrap();
    let a = lib
        .apply(&Edit::Ratings(vec![(Rated::Gallery("alpha".into()), 3)]), 0)
        .unwrap();
    assert_eq!(a.done, 0);
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        t,
        "nothing written"
    );
}

#[test]
fn new_id_is_fresh() {
    let id = mezzotint_core::smart::new_id(&[]);
    assert!(mezzotint_core::collections::collection_id(&id));
    for _ in 0..50 {
        assert_ne!(mezzotint_core::smart::new_id(&[id.as_str()]), id);
    }
}
