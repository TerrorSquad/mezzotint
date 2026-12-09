//! Each gallery's own view (sort, size, layout) in `views.json` (ADR 0021): what it holds (snapshot, sealed round
//! trip), unknown keys kept, a sealed file that won't open refused, and an encryption sealing it and renaming the
//! gallery folders it names.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::convert::{Done, Kind, Progress, begin, finish_commit, resume};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::{SEALED_MAGIC, is_sealed};
use mezzotint_core::stored::{read_stored, write_stored};
use mezzotint_core::views::GalleryView;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";
const FILE: &str = "views.json";

fn key(k: Option<&str>) -> Option<Key> {
    k.map(|k| Key::parse(k).unwrap())
}

fn no_env(_: &str) -> Option<String> {
    None
}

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

fn view(sort: Option<&str>, size: Option<&str>, layout: Option<&str>) -> GalleryView {
    GalleryView {
        sort: sort.map(String::from),
        size: size.map(String::from),
        layout: layout.map(String::from),
    }
}

fn own(lib: &OpenLibrary) -> Vec<u8> {
    std::fs::read(lib.paths().own_dir.join(FILE)).unwrap()
}

#[test]
fn views_format() {
    let (_d, _data, lib) = fixture(None);
    assert!(lib.gallery_views().unwrap().is_empty(), "nothing saved: no views");
    lib.set_gallery_view("alpha", Some(view(Some("newest"), None, Some("justified"))))
        .unwrap();
    lib.set_gallery_view("beta", Some(view(None, Some("large"), None)))
        .unwrap();
    insta::assert_snapshot!(String::from_utf8(own(&lib)).unwrap());
    assert_eq!(
        lib.gallery_views().unwrap(),
        HashMap::from([
            ("alpha".to_string(), view(Some("newest"), None, Some("justified"))),
            ("beta".to_string(), view(None, Some("large"), None)),
        ])
    );
    // all None, or None, removes the entry
    lib.set_gallery_view("beta", Some(GalleryView::default())).unwrap();
    lib.set_gallery_view("alpha", None).unwrap();
    assert!(lib.gallery_views().unwrap().is_empty());
    // a name the format doesn't allow is refused and writes nothing
    assert!(
        lib.set_gallery_view("../x", Some(view(Some("newest"), None, None)))
            .is_err()
    );
    assert!(lib.gallery_views().unwrap().is_empty());
}

#[test]
fn views_keyed_roundtrip() {
    let (_d, _data, lib) = fixture(Some(K1));
    let g = lib.galleries().unwrap()[0].name.clone();
    let v = view(Some("newest"), Some("small"), Some("shape"));
    lib.set_gallery_view(&g, Some(v.clone())).unwrap();
    assert!(is_sealed(&own(&lib)), "sealed with the key");
    assert_eq!(lib.gallery_views().unwrap(), HashMap::from([(g, v)]));
}

/// Keys this version doesn't know (at the top, beside a gallery's fields, a newer field's words) stay through a
/// change; a value that isn't a word is read as nothing set.
#[test]
fn unknown_keys_kept() {
    let (_d, _data, lib) = fixture(None);
    std::fs::write(
        lib.paths().own_dir.join(FILE),
        json!({
            "future": 1,
            "galleries": {
                "alpha": {"sort": "newest", "zoom": 3, "layout": 7},
                "gone-gallery": {"size": "large"}
            }
        })
        .to_string(),
    )
    .unwrap();
    let views = lib.gallery_views().unwrap();
    assert_eq!(views["alpha"], view(Some("newest"), None, None));
    assert_eq!(
        views["gone-gallery"],
        view(None, Some("large"), None),
        "kept, the app ignores it"
    );
    lib.set_gallery_view("alpha", Some(view(Some("newest"), None, Some("square"))))
        .unwrap();
    let v: Value = serde_json::from_slice(&own(&lib)).unwrap();
    assert_eq!(v["future"], 1);
    assert_eq!(
        v["galleries"]["alpha"],
        json!({"sort": "newest", "zoom": 3, "layout": "square"})
    );
    assert_eq!(v["galleries"]["gone-gallery"], json!({"size": "large"}));
}

#[test]
fn sealed_unreadable_is_error() {
    let (_d, _data, lib) = fixture(Some(K1));
    let path = lib.paths().own_dir.join(FILE);
    write_stored(&path, br#"{"galleries":{}}"#, key(Some(K2)).as_ref()).unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(lib.gallery_views().is_err());
    assert!(
        lib.set_gallery_view("alpha", Some(view(Some("newest"), None, None)))
            .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), before, "never replaced");
}

/// An Encrypt seals `views.json` and renames the gallery folders it names (its keys).
#[test]
fn folder_refs_rename_views() {
    let (_d, data, lib) = fixture(None);
    lib.set_gallery_view("alpha", Some(view(Some("newest"), Some("large"), Some("justified"))))
        .unwrap();
    drop(lib);
    let new = key(Some(K2)).unwrap();
    begin(&data, &no_env, Kind::Encrypt, None, &new).unwrap();
    assert_eq!(
        resume(&data, &no_env, None, &new, &Progress::default()).unwrap(),
        Done::Finished
    );
    finish_commit(&data, &new).unwrap();
    let raw = std::fs::read(data.join("stillroom").join(FILE)).unwrap();
    assert!(raw.starts_with(SEALED_MAGIC), "views.json is sealed under a key");
    assert!(
        !String::from_utf8(read_stored(&data.join("stillroom").join(FILE), Some(&new)).unwrap())
            .unwrap()
            .contains("\"alpha\""),
        "the old folder name is gone"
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
    assert_eq!(
        lib.gallery_views().unwrap(),
        HashMap::from([(alpha, view(Some("newest"), Some("large"), Some("justified")))])
    );
}

/// A views.json that isn't JSON (a hand-edit gone wrong) is an error, never replaced by the next change.
#[test]
fn damaged_plain_file_never_replaced() {
    let (_d, data, lib) = fixture(None);
    let path = data.join("stillroom").join(FILE);
    std::fs::write(&path, b"{ not json").unwrap();
    assert!(
        lib.set_gallery_view("alpha", Some(view(None, None, Some("shape"))))
            .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"{ not json");
}
