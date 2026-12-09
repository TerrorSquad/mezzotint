//! `<data>/collections.json`: what an edit writes (a snapshot and a sealed round trip), entries Mezzotint doesn't
//! understand kept in place, a lenient read, and the undo.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::collections::{Collection, MAX_COLLECTIONS, MAX_NAME};
use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::is_sealed;
use mezzotint_core::stored::{read_stored, write_stored};
use serde_json::{Value, json};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn key(k: Option<&str>) -> Option<Key> {
    k.map(|k| Key::parse(k).unwrap())
}

fn fixture(k: Option<&str>) -> (tempfile::TempDir, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if k.is_some() { "keyed" } else { "plain" }, &data);
    let lib = OpenLibrary::open(data, &|_| None, key(k)).unwrap();
    lib.sync().unwrap();
    (d, lib)
}

fn galleries(lib: &OpenLibrary) -> Vec<String> {
    let mut v: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    v.sort();
    v
}

fn c(id: &str, name: &str, galleries: &[String]) -> Collection {
    Collection {
        id: id.into(),
        name: name.into(),
        galleries: galleries.to_vec(),
    }
}

fn path(lib: &OpenLibrary) -> std::path::PathBuf {
    lib.paths().data_dir.join("collections.json")
}

fn file(lib: &OpenLibrary, k: Option<&str>) -> Value {
    serde_json::from_slice(&read_stored(&path(lib), key(k).as_ref()).unwrap()).unwrap()
}

fn set_file(lib: &OpenLibrary, k: Option<&str>, v: &Value) {
    write_stored(&path(lib), v.to_string().as_bytes(), key(k).as_ref()).unwrap();
}

#[test]
fn collections_format() {
    let (_d, lib) = fixture(None);
    assert_eq!(lib.collections().unwrap(), Vec::<Collection>::new(), "missing: none");
    let g = galleries(&lib);
    let a = lib
        .apply(
            &Edit::Collections(vec![c("aaaaaaaa", "  Summer  ", &g[..2]), c("bbbbbbbb", "Empty", &[])]),
            0,
        )
        .unwrap();
    insta::assert_snapshot!(std::fs::read_to_string(path(&lib)).unwrap());
    assert_eq!(a.undo, Edit::Collections(Vec::new()));
    assert_eq!(lib.collections().unwrap()[0].name, "Summer");
}

#[test]
fn collections_keyed_roundtrip() {
    let (_d, lib) = fixture(Some(K1));
    let g = galleries(&lib);
    let list = vec![c("aaaaaaaa", "Secret trip", &g[..2])];
    lib.apply(&Edit::Collections(list.clone()), 0).unwrap();
    let raw = std::fs::read(path(&lib)).unwrap();
    assert!(is_sealed(&raw));
    assert!(!raw.windows(6).any(|w| w == b"Secret"), "names never plain on disk");
    assert_eq!(lib.collections().unwrap(), list);
}

#[test]
fn smart_entries_untouched() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let g = galleries(&lib);
        let smart = json!({"id": "s1", "name": "Smart", "rules": {"tag": "cats"}, "galleries": [], "color": 3});
        let other = json!({"id": "o1", "name": "Other", "extra": [1, 2]});
        set_file(
            &lib,
            k,
            &json!([
                {"id": "aaaaaaaa", "name": "A", "galleries": [g[0]], "color": "red"},
                smart,
                other,
                {"id": "bbbbbbbb", "name": "B", "galleries": [g[1]]},
            ]),
        );
        assert_eq!(
            lib.collections().unwrap().len(),
            2,
            "the smart and the other one left out"
        );
        let list = vec![c("aaaaaaaa", "A2", &g[..2]), c("cccccccc", "C", &[])];
        lib.apply(&Edit::Collections(list.clone()), 0).unwrap();
        let after = file(&lib, k);
        assert_eq!(
            after[0],
            json!({"id": "aaaaaaaa", "name": "A2", "galleries": [g[0], g[1]], "color": "red"})
        );
        assert_eq!(after[1], smart, "in place, as it was");
        assert_eq!(after[2], other, "in place, as it was");
        assert_eq!(after[3], json!({"id": "cccccccc", "name": "C", "galleries": []}));
        assert_eq!(after.as_array().unwrap().len(), 4);
        assert_eq!(lib.collections().unwrap(), list);
    }
}

#[test]
fn collections_lenient() {
    let (_d, lib) = fixture(None);
    let g = galleries(&lib);
    let mut entries = vec![
        json!(7),
        json!({"id": 5, "galleries": []}),
        json!({"id": "x", "galleries": "no"}),
        json!({"id": "longlong", "name": format!("  {}", "é".repeat(200)), "galleries": [g[0], "gone-gallery", "../bad"]}),
        json!({"id": "longlong", "name": "the same id again", "galleries": []}),
    ];
    entries.extend((0..300).map(|i| json!({"id": format!("id{i:06}"), "name": format!("c {i}"), "galleries": []})));
    set_file(&lib, None, &Value::Array(entries));
    let got = lib.collections().unwrap();
    assert_eq!(got.len(), MAX_COLLECTIONS);
    assert_eq!(got[0].name, "é".repeat(MAX_NAME));
    assert_eq!(
        got[0].galleries,
        [g[0].clone()],
        "gone and bad names left out when listing"
    );
    assert_eq!(got[1].id, "id000000");
    // an edit keeps a gallery no longer in the library in the file, and every entry it doesn't own (a repeated id,
    // those past the limit) where it was
    let before = file(&lib, None);
    let mut edited = got.clone();
    edited[0].name = "Renamed".into();
    lib.apply(&Edit::Collections(edited), 0).unwrap();
    let after = file(&lib, None);
    let (b, a) = (before.as_array().unwrap(), after.as_array().unwrap());
    assert_eq!(a.len(), b.len(), "all {} entries kept", b.len());
    for (i, (x, y)) in b.iter().zip(a).enumerate() {
        if i != 3 {
            assert_eq!(x, y, "entry {i}");
        }
    }
    assert_eq!(a[4]["name"], "the same id again");
    assert_eq!(a[3]["name"], "Renamed");
    // an id the format doesn't make is refused
    assert!(lib.apply(&Edit::Collections(vec![c("bad id!!", "x", &[])]), 0).is_err());
    let kept = after
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "longlong")
        .unwrap();
    assert_eq!(
        kept["galleries"],
        json!([g[0], "gone-gallery", "../bad"]),
        "names it can't use kept too"
    );
    // a file that isn't a list is shown as none and never replaced
    std::fs::write(path(&lib), b"{\"not\": \"a list\"}").unwrap();
    assert_eq!(lib.collections().unwrap(), Vec::<Collection>::new());
    assert!(lib.apply(&Edit::Collections(Vec::new()), 0).is_err());
    assert_eq!(std::fs::read(path(&lib)).unwrap(), b"{\"not\": \"a list\"}");
    // sealed under another key: an error, never an empty list
    let (_d, lib) = fixture(Some(K1));
    let other = Key::parse("AQECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
    write_stored(&path(&lib), b"[]", Some(&other)).unwrap();
    assert!(lib.collections().is_err());
    assert!(lib.apply(&Edit::Collections(Vec::new()), 0).is_err());
}

#[test]
fn collections_undo() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let g = galleries(&lib);
        let start = vec![
            c("aaaaaaaa", "A", &g[..1]),
            c("bbbbbbbb", "B", &g[1..3]),
            c("dddddddd", "D", &[]),
        ];
        lib.apply(&Edit::Collections(start.clone()), 0).unwrap();
        let before = file(&lib, k);
        let next = vec![
            c("bbbbbbbb", "B2", &g[2..3]),
            c("cccccccc", "C", &g[..1]),
            c("dddddddd", "D", &[]),
        ];
        let a = lib.apply(&Edit::Collections(next.clone()), 0).unwrap();
        assert_eq!(lib.collections().unwrap(), next);
        assert_eq!(a.undo, Edit::Collections(start.clone()));
        let b = lib.apply(&a.undo, 0).unwrap();
        assert_eq!(lib.collections().unwrap(), start);
        assert_eq!(file(&lib, k), before, "the file as it was");
        lib.apply(&b.undo, 0).unwrap();
        assert_eq!(lib.collections().unwrap(), next, "redo");
    }
}

/// A merge's target joins every collection its source was in (just after it); one undo puts the collections back,
/// and a redo makes them follow again.
#[test]
fn collections_follow_a_merge() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let g = galleries(&lib);
        let (from, into, other) = (g[0].clone(), g[1].clone(), g[2].clone());
        let list = vec![
            c("aaaaaaaa", "Trips", &[from.clone(), other.clone()]),
            c("bbbbbbbb", "Both", &[into.clone(), from.clone()]),
            c("cccccccc", "Neither", std::slice::from_ref(&other)),
        ];
        lib.apply(&Edit::Collections(list.clone()), 0).unwrap();
        let a = lib
            .apply(
                &Edit::Merge {
                    from: from.clone(),
                    into: into.clone(),
                },
                0,
            )
            .unwrap();
        assert!(a.stopped.is_none());
        let now = lib.collections().unwrap();
        assert_eq!(
            now[0].galleries,
            [into.clone(), other.clone()],
            "into took from's place (from is trashed)"
        );
        assert_eq!(now[1].galleries, std::slice::from_ref(&into), "already there: once");
        assert_eq!(now[2].galleries, std::slice::from_ref(&other));
        let b = lib.apply(&a.undo, 0).unwrap();
        assert_eq!(lib.collections().unwrap(), list, "undo puts them back");
        lib.apply(&b.undo, 0).unwrap();
        assert_eq!(lib.collections().unwrap(), now, "redo follows again");
    }
}
