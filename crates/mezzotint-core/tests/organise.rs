//! The organising files (ADR 0014) on the fixture libraries, plain and keyed: what each edit writes (snapshots and
//! sealed round trips), unknown keys kept, a sealed file that won't open refused, and every edit undone exactly.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::edits::{Applied, Edit};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::sealed::is_sealed;
use mezzotint_core::stored::{read_stored, write_stored};
use proptest::prelude::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const NOW: u64 = 1_800_000_000_000;

fn key(k: Option<&str>) -> Option<Key> {
    k.map(|k| Key::parse(k).unwrap())
}

fn fixture(k: Option<&str>) -> (tempfile::TempDir, PathBuf, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if k.is_some() { "keyed" } else { "plain" }, &data);
    let lib = OpenLibrary::open(data.clone(), &|_| None, key(k)).unwrap();
    lib.sync().unwrap();
    (d, data, lib)
}

/// A file's plain text ("" when missing).
fn text(lib: &OpenLibrary, k: Option<&str>, g: &str, f: &str) -> String {
    let path = lib.paths().images_dir.join(g).join(f);
    read_stored(&path, key(k).as_ref()).map_or_else(|_| String::new(), |b| String::from_utf8(b).unwrap())
}

/// A JSON file parsed (`missing` when it isn't there).
fn parsed(lib: &OpenLibrary, k: Option<&str>, g: &str, f: &str, missing: Value) -> Value {
    let t = text(lib, k, g, f);
    if t.is_empty() {
        missing
    } else {
        serde_json::from_str(&t).unwrap()
    }
}

/// The gallery with the most pictures, and its pictures (hidden ones too) in gallery order.
fn biggest(lib: &OpenLibrary) -> (String, Vec<String>) {
    let g = lib
        .galleries()
        .unwrap()
        .into_iter()
        .max_by_key(|g| g.count)
        .unwrap()
        .name;
    let files = lib
        .play(Some(std::slice::from_ref(&g)))
        .unwrap()
        .into_iter()
        .map(|(_, p)| p.file)
        .collect();
    (g, files)
}

/// Pictures in the gallery folder (hidden ones too, set-aside ones not).
fn live(lib: &OpenLibrary, g: &str) -> usize {
    std::fs::read_dir(lib.paths().images_dir.join(g))
        .unwrap()
        .flatten()
        .filter(|e| {
            let n = e.file_name().into_string().unwrap();
            n.len() <= 17 && n.as_bytes().get(12) == Some(&b'.') && n[..12].bytes().all(|c| c.is_ascii_hexdigit())
        })
        .count()
}

fn apply(lib: &OpenLibrary, e: &Edit) -> Applied {
    lib.apply(e, NOW).unwrap()
}

/// One edit of each variant on one gallery; `order` is the whole order the Order edit writes.
fn one_of_each(g: &str, files: &[String], order: &[String]) -> Vec<Edit> {
    vec![
        Edit::Tags(vec![(
            g.into(),
            vec!["Cats".into(), " red  car ".into(), "cats".into()],
        )]),
        Edit::PictureTags(vec![
            (g.into(), files[1].clone(), vec!["b".into(), "a".into()]),
            (g.into(), files[0].clone(), vec!["Sky".into()]),
        ]),
        Edit::Note(g.into(), "Line one\r\nline two\n".into()),
        Edit::Cover(g.into(), Some(files[2].clone())),
        // a whole order, as `order_with` builds it
        Edit::Order(g.into(), order.to_vec()),
        Edit::Title(g.into(), "  Summer, 2026  ".into()),
    ]
}

const FILES: [&str; 6] = [
    "tags.json",
    "picture-tags.json",
    "note.txt",
    "cover.json",
    "order.json",
    "gallery.json",
];

#[test]
fn format_snapshots() {
    let (_d, _data, lib) = fixture(None);
    let (g, files) = biggest(&lib);
    for (edit, file) in one_of_each(
        &g,
        &files,
        &lib.order_with(&g, &[files[2].clone(), files[0].clone()]).unwrap(),
    )
    .iter()
    .zip(FILES)
    {
        let a = apply(&lib, edit);
        assert_eq!(
            (a.done, a.skipped, a.stopped.is_none()),
            (edit.len(), 0, true),
            "{edit:?}"
        );
        insta::assert_snapshot!(file, text(&lib, None, &g, file));
    }
    // a cleared cover and a gallery with no tags on one picture
    apply(&lib, &Edit::Cover(g.clone(), None));
    assert_eq!(text(&lib, None, &g, "cover.json"), "{}");
    apply(&lib, &Edit::PictureTags(vec![(g.clone(), files[1].clone(), vec![])]));
    assert_eq!(
        text(&lib, None, &g, "picture-tags.json"),
        format!(r#"{{"{}":["sky"]}}"#, files[0])
    );
    apply(&lib, &Edit::Note(g.clone(), String::new()));
    assert!(
        lib.paths().images_dir.join(&g).join("note.txt").is_file(),
        "an empty note stays a file"
    );
}

#[test]
fn keyed_roundtrip() {
    let (_d, _data, lib) = fixture(Some(K1));
    let (g, files) = biggest(&lib);
    for (edit, file) in one_of_each(
        &g,
        &files,
        &lib.order_with(&g, &[files[2].clone(), files[0].clone()]).unwrap(),
    )
    .iter()
    .zip(FILES)
    {
        apply(&lib, edit);
        let raw = std::fs::read(lib.paths().images_dir.join(&g).join(file)).unwrap();
        assert!(is_sealed(&raw), "{file} is sealed");
    }
    assert_eq!(
        parsed(&lib, Some(K1), &g, "tags.json", Value::Null),
        json!(["cats", "red car"])
    );
    assert_eq!(
        parsed(&lib, Some(K1), &g, "picture-tags.json", Value::Null),
        json!({ files[0].clone(): ["sky"], files[1].clone(): ["b", "a"] })
    );
    assert_eq!(text(&lib, Some(K1), &g, "note.txt"), "Line one\nline two\n");
    assert_eq!(
        parsed(&lib, Some(K1), &g, "cover.json", Value::Null),
        json!({ "file": files[2] })
    );
    let order = parsed(&lib, Some(K1), &g, "order.json", Value::Null);
    assert_eq!(order[0], json!(files[2]));
    assert_eq!(order[1], json!(files[0]));
    assert_eq!(
        order.as_array().unwrap().len(),
        live(&lib, &g),
        "hidden pictures are in the order too"
    );
    assert_eq!(
        parsed(&lib, Some(K1), &g, "gallery.json", Value::Null)["title"],
        "Summer, 2026"
    );
    let mut want = std::collections::HashMap::new();
    want.insert(files[0].clone(), vec!["sky".to_string()]);
    want.insert(files[1].clone(), vec!["b".to_string(), "a".to_string()]);
    assert_eq!(lib.picture_tags(&g).unwrap(), want);
}

#[test]
fn unknown_keys_kept() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = biggest(&lib);
        let dir = lib.paths().images_dir.join(&g);
        let write = |f: &str, v: Value| write_stored(&dir.join(f), v.to_string().as_bytes(), key(k).as_ref()).unwrap();
        write("cover.json", json!({ "file": files[0], "crop": [1, 2] }));
        write(
            "picture-tags.json",
            json!({ "ffffffffffff.png": ["gone"], files[0].clone(): ["x"] }),
        );
        apply(&lib, &Edit::Cover(g.clone(), Some(files[1].clone())));
        assert_eq!(
            parsed(&lib, k, &g, "cover.json", Value::Null),
            json!({ "file": files[1], "crop": [1, 2] })
        );
        apply(&lib, &Edit::Cover(g.clone(), None));
        assert_eq!(
            parsed(&lib, k, &g, "cover.json", Value::Null),
            json!({ "crop": [1, 2] })
        );
        apply(
            &lib,
            &Edit::PictureTags(vec![(g.clone(), files[1].clone(), vec!["y".into()])]),
        );
        let pt = text(&lib, k, &g, "picture-tags.json");
        let mut want = BTreeMap::new();
        want.insert("ffffffffffff.png", vec!["gone"]);
        want.insert(files[0].as_str(), vec!["x"]);
        want.insert(files[1].as_str(), vec!["y"]);
        // files sorted, the gone one kept
        assert_eq!(pt, serde_json::to_string(&want).unwrap());
        assert!(
            !lib.picture_tags(&g).unwrap().contains_key("ffffffffffff.png"),
            "left out when read"
        );
        // gallery.json keeps every key it had, in place
        let before = parsed(&lib, k, &g, "gallery.json", json!({}));
        apply(&lib, &Edit::Title(g.clone(), "New".into()));
        let mut after = parsed(&lib, k, &g, "gallery.json", json!({}));
        assert_eq!(after["title"], "New");
        after.as_object_mut().unwrap().shift_remove("title");
        let mut before = before;
        before.as_object_mut().unwrap().shift_remove("title");
        assert_eq!(after, before);
    }
}

#[test]
fn sealed_unreadable_is_error() {
    let (_d, _data, lib) = fixture(Some(K1));
    let (g, _) = biggest(&lib);
    let path = lib.paths().images_dir.join(&g).join("tags.json");
    let mut raw = std::fs::read(&path).unwrap();
    let last = raw.len() - 1;
    raw[last] ^= 1;
    std::fs::write(&path, &raw).unwrap();
    assert!(
        lib.apply(&Edit::Tags(vec![(g.clone(), vec!["x".into()])]), NOW)
            .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), raw, "nothing written");
    // a plain file that isn't JSON is refused too, never replaced with a default
    let (_d, _data, lib) = fixture(None);
    let (g, _) = biggest(&lib);
    let path = lib.paths().images_dir.join(&g).join("gallery.json");
    std::fs::write(&path, b"{ not json").unwrap();
    assert!(lib.apply(&Edit::Title(g, "x".into()), NOW).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"{ not json");
}

#[test]
fn order_keeps_the_rest() {
    let (_d, _data, lib) = fixture(None);
    let (g, files) = biggest(&lib);
    let last = files.last().unwrap().clone();
    let whole = lib
        .order_with(&g, &[last.clone(), "ffffffffffff.png".into(), last.clone()])
        .unwrap();
    apply(&lib, &Edit::Order(g.clone(), whole));
    let mut want = vec![last.clone()];
    want.extend(files.iter().filter(|f| **f != last).cloned());
    let order = parsed(&lib, None, &g, "order.json", Value::Null);
    let order: Vec<String> = serde_json::from_value(order).unwrap();
    assert_eq!(
        order.len(),
        live(&lib, &g),
        "every picture, hidden ones too, no stranger"
    );
    // the hidden one keeps its place among the rest; the shown ones are in this order
    let shown: Vec<String> = order.into_iter().filter(|f| files.contains(f)).collect();
    assert_eq!(shown, want);
    assert!(matches!(
        lib.apply(&Edit::Order(g, vec!["../x.png".into()]), NOW),
        Err(LibraryError::BadName(_))
    ));
}

#[test]
fn cover_refuses_strangers() {
    let (_d, _data, lib) = fixture(None);
    let (g, _) = biggest(&lib);
    let before = text(&lib, None, &g, "cover.json");
    for f in ["ffffffffffff.png", "../../x.png"] {
        assert!(matches!(
            lib.apply(&Edit::Cover(g.clone(), Some(f.into())), NOW),
            Err(LibraryError::BadName(_))
        ));
    }
    assert_eq!(text(&lib, None, &g, "cover.json"), before);
}

#[test]
fn title_cleaned() {
    let (_d, _data, lib) = fixture(None);
    let (g, _) = biggest(&lib);
    let long = format!("  A\ttitle {}  ", "x".repeat(300));
    apply(&lib, &Edit::Title(g.clone(), long));
    let t = parsed(&lib, None, &g, "gallery.json", Value::Null)["title"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(t.starts_with("Atitle x"), "{t}");
    assert_eq!(t.chars().count(), mezzotint_core::organise::MAX_TITLE);
    // a blank title is refused (the window asks for one), nothing written
    let before = text(&lib, None, &g, "gallery.json");
    assert!(lib.apply(&Edit::Title(g.clone(), " \t ".into()), NOW).is_err());
    assert_eq!(text(&lib, None, &g, "gallery.json"), before);
    // a gallery with no title: the undo names the folder, which shows the same
    let bare = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|s| s.title == s.name)
        .unwrap()
        .name;
    let a = apply(&lib, &Edit::Title(bare.clone(), "Named".into()));
    assert_eq!(a.undo, Edit::Title(bare.clone(), bare.clone()));
    apply(&lib, &a.undo);
    assert_eq!(
        lib.galleries().unwrap().iter().find(|s| s.name == bare).unwrap().title,
        bare
    );
}

/// A keyed library's gallery with no title: Rename's undo is the name it showed, never its folder's id, so undoing
/// a Rename writes no id as its title.
#[test]
fn title_undo_never_writes_an_id() {
    let (_d, data, lib) = fixture(Some(K1));
    let k = key(Some(K1));
    let (g, _) = biggest(&lib);
    let meta = data.join("images").join(&g).join("gallery.json");
    let untitled = json!({ "sources": [{ "url": "https://example.org/albums/old-trip" }], "files": [] });
    write_stored(&meta, untitled.to_string().as_bytes(), k.as_ref()).unwrap();
    lib.sync().unwrap();
    let a = apply(&lib, &Edit::Title(g.clone(), "Named".into()));
    assert_eq!(a.undo, Edit::Title(g.clone(), "old trip (example.org)".into()));
}

#[test]
fn rename_tag_everywhere() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let mut gs: Vec<String> = lib
            .galleries()
            .unwrap()
            .into_iter()
            .filter(|g| g.count > 0)
            .map(|g| g.name)
            .collect();
        gs.sort();
        let (a, b) = (gs[0].clone(), gs[1].clone());
        let (fa, fb) = (lib.play(Some(std::slice::from_ref(&a))).unwrap()[0].1.file.clone(), {
            lib.play(Some(std::slice::from_ref(&b))).unwrap()[0].1.file.clone()
        });
        let s = |v: &[&str]| v.iter().map(|t| (*t).to_string()).collect::<Vec<_>>();
        apply(
            &lib,
            &Edit::Tags(vec![(a.clone(), s(&["cat", "dog"])), (b.clone(), s(&["cats", "cat"]))]),
        );
        apply(
            &lib,
            &Edit::PictureTags(vec![
                (a.clone(), fa.clone(), s(&["cat"])),
                (b.clone(), fb.clone(), s(&["x", "cat", "cats"])),
            ]),
        );
        let before = meaning(&lib, k);
        let edit = lib.rename_tag_edit("Cat", " CATS ").unwrap();
        assert!(matches!(&edit, Edit::Batch(p) if p.len() == 2), "{edit:?}");
        let done = apply(&lib, &edit);
        let tags = |g: &str| parsed(&lib, k, g, "tags.json", Value::Null);
        assert_eq!(tags(&a), json!(["cats", "dog"]));
        assert_eq!(tags(&b), json!(["cats"]), "merged where both were there");
        assert_eq!(lib.picture_tags(&a).unwrap()[&fa], ["cats"]);
        assert_eq!(lib.picture_tags(&b).unwrap()[&fb], ["x", "cats"]);
        assert!(matches!(&done.undo, Edit::Batch(_)), "undoes as one");
        apply(&lib, &done.undo);
        assert_eq!(meaning(&lib, k), before);
        assert_eq!(lib.rename_tag_edit("nothing", "x").unwrap(), Edit::Batch(Vec::new()));
    }
}

#[test]
fn order_undo_is_the_file_as_it_was() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = biggest(&lib);
        let had = parsed(&lib, k, &g, "order.json", json!([]));
        let a = apply(&lib, &Edit::Order(g.clone(), vec![files[3].clone()]));
        assert_eq!(parsed(&lib, k, &g, "order.json", Value::Null), json!([files[3]]));
        apply(&lib, &a.undo);
        assert_eq!(
            parsed(&lib, k, &g, "order.json", Value::Null),
            had,
            "a partial order comes back as it was"
        );
        // a gallery with no order.json: its undo is `[]`, no place for anyone, as no file
        let bare = lib
            .galleries()
            .unwrap()
            .into_iter()
            .find(|s| s.count > 1 && !lib.paths().images_dir.join(&s.name).join("order.json").exists())
            .unwrap()
            .name;
        let shown = || lib.play(Some(std::slice::from_ref(&bare))).unwrap();
        let before: Vec<String> = shown().into_iter().map(|(_, p)| p.file).collect();
        let a = apply(&lib, &Edit::Order(bare.clone(), vec![before[1].clone()]));
        assert_eq!(a.undo, Edit::Order(bare.clone(), Vec::new()));
        apply(&lib, &a.undo);
        assert_eq!(text(&lib, k, &bare, "order.json"), "[]");
        assert_eq!(shown().into_iter().map(|(_, p)| p.file).collect::<Vec<_>>(), before);
    }
}

#[test]
fn tags_keep_entries_that_arent_strings() {
    let (_d, _data, lib) = fixture(None);
    let (g, _) = biggest(&lib);
    let dir = lib.paths().images_dir.join(&g);
    write_stored(&dir.join("tags.json"), br#"["a",7,{"x":1}]"#, None).unwrap();
    let a = apply(&lib, &Edit::Tags(vec![(g.clone(), vec!["b".into()])]));
    assert_eq!(
        parsed(&lib, None, &g, "tags.json", Value::Null),
        json!(["b", 7, {"x": 1}])
    );
    assert_eq!(a.undo, Edit::Tags(vec![(g, vec!["a".into()])]));
}

#[test]
fn note_not_utf8_refused() {
    let (_d, _data, lib) = fixture(None);
    let (g, _) = biggest(&lib);
    let path = lib.paths().images_dir.join(&g).join("note.txt");
    std::fs::write(&path, b"caf\xe9").unwrap();
    assert!(lib.apply(&Edit::Note(g, "x".into()), NOW).is_err());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"caf\xe9",
        "kept: an undo couldn't put it back"
    );
}

#[test]
fn index_sees_changes() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = biggest(&lib);
        let summary = || lib.galleries().unwrap().into_iter().find(|s| s.name == g).unwrap();
        apply(&lib, &Edit::Tags(vec![(g.clone(), vec!["Zebra".into()])]));
        assert_eq!(summary().tags, ["zebra"]);
        apply(&lib, &Edit::Note(g.clone(), "Fresh note".into()));
        assert_eq!(summary().note.as_deref(), Some("Fresh note"));
        apply(&lib, &Edit::Cover(g.clone(), Some(files[3].clone())));
        assert_eq!(summary().cover.as_deref(), Some(files[3].as_str()));
        apply(&lib, &Edit::Title(g.clone(), "Fresh title".into()));
        assert_eq!(summary().title, "Fresh title");
        apply(&lib, &Edit::Order(g.clone(), vec![files[4].clone()]));
        assert_eq!(lib.play(Some(std::slice::from_ref(&g))).unwrap()[0].1.file, files[4]);
    }
}

#[test]
fn gone_gallery_skipped() {
    let (_d, _data, lib) = fixture(None);
    let a = apply(&lib, &Edit::Note("no-such".into(), "x".into()));
    assert_eq!((a.done, a.skipped), (0, 1));
    assert!(a.undo.is_empty());
    assert!(!lib.paths().images_dir.join("no-such").exists(), "never made");
}

/// What the organising files mean in one gallery: values as read, a stale cover pin as none, the index's view.
#[derive(Debug, PartialEq)]
struct Meaning {
    tags: Value,
    picture_tags: Value,
    note: String,
    cover: Value,
    meta: Value,
    order: Vec<String>,
    title: String,
    shown_cover: Option<String>,
    shown_tags: Vec<String>,
    shown_note: Option<String>,
}

fn meaning(lib: &OpenLibrary, k: Option<&str>) -> BTreeMap<String, Meaning> {
    lib.galleries()
        .unwrap()
        .into_iter()
        .map(|s| {
            let g = s.name.clone();
            let dir = lib.paths().images_dir.join(&g);
            let mut cover = parsed(lib, k, &g, "cover.json", json!({}));
            let live = |f: &Value| f.as_str().is_some_and(|f| dir.join(f).is_file());
            if !cover.get("file").is_some_and(live) {
                cover.as_object_mut().unwrap().shift_remove("file");
            }
            let mut meta = parsed(lib, k, &g, "gallery.json", json!({}));
            // a missing title and the folder name as title mean the same: the title shown
            let title = s.title.clone();
            meta.as_object_mut().unwrap().shift_remove("title");
            let m = Meaning {
                tags: parsed(lib, k, &g, "tags.json", json!([])),
                picture_tags: parsed(lib, k, &g, "picture-tags.json", json!({})),
                note: text(lib, k, &g, "note.txt"),
                cover,
                meta,
                order: lib
                    .play(Some(std::slice::from_ref(&g)))
                    .unwrap()
                    .into_iter()
                    .map(|(_, p)| p.file)
                    .collect(),
                title,
                shown_cover: s.cover,
                shown_tags: s.tags,
                shown_note: s.note,
            };
            (g, m)
        })
        .collect()
}

#[derive(Debug, Clone)]
enum Step {
    Tags(usize, Vec<usize>),
    PictureTags(usize, Vec<(usize, Vec<usize>)>),
    Note(usize, usize),
    Cover(usize, Option<usize>),
    Order(usize, Vec<usize>),
    Title(usize, usize),
}

const WORDS: [&str; 6] = ["cats", "Red car", "", "  sky ", "ÄRGER", "line\r\nend"];

fn step() -> impl Strategy<Value = Step> {
    let words = || prop::collection::vec(0usize..WORDS.len(), 0..4);
    prop_oneof![
        (0usize..8, words()).prop_map(|(g, w)| Step::Tags(g, w)),
        (0usize..8, prop::collection::vec((0usize..8, words()), 0..4)).prop_map(|(g, v)| Step::PictureTags(g, v)),
        (0usize..8, 0usize..WORDS.len()).prop_map(|(g, w)| Step::Note(g, w)),
        (0usize..8, prop::option::of(0usize..8)).prop_map(|(g, f)| Step::Cover(g, f)),
        (0usize..8, prop::collection::vec(0usize..8, 0..8)).prop_map(|(g, f)| Step::Order(g, f)),
        (0usize..8, 0usize..WORDS.len()).prop_map(|(g, w)| Step::Title(g, w)),
    ]
}

fn edit_for(lib: &OpenLibrary, s: &Step) -> Edit {
    let galleries: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    let g = |i: usize| galleries[i % galleries.len()].clone();
    let files = |g: &str| -> Vec<String> {
        lib.play(Some(&[g.to_string()]))
            .unwrap()
            .into_iter()
            .map(|(_, p)| p.file)
            .collect()
    };
    let pick = |fs: &[String], i: usize| (!fs.is_empty()).then(|| fs[i % fs.len()].clone());
    let words = |w: &[usize]| w.iter().map(|i| WORDS[*i].to_string()).collect::<Vec<_>>();
    match s {
        Step::Tags(i, w) => Edit::Tags(vec![(g(*i), words(w))]),
        Step::PictureTags(i, v) => {
            let g = g(*i);
            let fs = files(&g);
            Edit::PictureTags(
                v.iter()
                    .filter_map(|(f, w)| Some((g.clone(), pick(&fs, *f)?, words(w))))
                    .collect(),
            )
        }
        Step::Note(i, w) => Edit::Note(g(*i), WORDS[*w].into()),
        Step::Cover(i, f) => {
            let g = g(*i);
            let fs = files(&g);
            Edit::Cover(g, f.and_then(|f| pick(&fs, f)))
        }
        Step::Order(i, at) => {
            let g = g(*i);
            let fs = files(&g);
            let order = at.iter().filter_map(|f| pick(&fs, *f)).collect();
            Edit::Order(g, order)
        }
        // a blank title is refused, not an edit
        Step::Title(i, w) => Edit::Title(g(*i), WORDS[*w].replace(['\r', '\n'], "").trim().to_string() + "t"),
    }
}

fn roundtrip(k: Option<&str>, steps: &[Step]) {
    let (_d, _data, lib) = fixture(k);
    let before = meaning(&lib, k);
    let mut undos = Vec::new();
    for s in steps {
        let edit = edit_for(&lib, s);
        let a = lib.apply(&edit, NOW).unwrap();
        assert_eq!(a.done + a.skipped, edit.len(), "{edit:?}");
        assert_eq!(a.undo.len(), a.done, "{edit:?} -> {:?}", a.undo);
        undos.push(a.undo);
    }
    for undo in undos.iter().rev() {
        let back = lib.apply(undo, NOW).unwrap();
        assert_eq!(back.done, undo.len(), "{undo:?}");
    }
    assert_eq!(meaning(&lib, k), before, "{steps:?}");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn organise_undo_roundtrip(steps in prop::collection::vec(step(), 1..8), keyed in any::<bool>()) {
        roundtrip(keyed.then_some(K1), &steps);
    }
}

#[test]
fn all_tags_counts() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    for g in ["a", "b", "c"] {
        let dir = data.join("images").join(g);
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["aaaaaaaaaaaa.png", "bbbbbbbbbbbb.png"] {
            std::fs::write(dir.join(f), format!("{g}{f}")).unwrap();
        }
    }
    let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
    lib.sync().unwrap();
    assert_eq!(lib.all_tags().unwrap(), Vec::new());
    let tags = |v: &[&str]| v.iter().map(ToString::to_string).collect::<Vec<_>>();
    lib.apply(
        &Edit::Tags(vec![
            ("a".into(), tags(&["Cats", "dogs"])),
            ("b".into(), tags(&["cats"])),
        ]),
        NOW,
    )
    .unwrap();
    lib.apply(
        &Edit::PictureTags(vec![
            ("c".into(), "aaaaaaaaaaaa.png".into(), tags(&["cats", "zoo"])),
            ("a".into(), "bbbbbbbbbbbb.png".into(), tags(&["dogs", "beach"])),
        ]),
        NOW,
    )
    .unwrap();
    let want = [("cats", 3), ("dogs", 2), ("beach", 1), ("zoo", 1)];
    let want: Vec<(String, usize)> = want.iter().map(|(t, n)| ((*t).to_string(), *n)).collect();
    assert_eq!(lib.all_tags().unwrap(), want, "most used first, ties by name");
    lib.apply(&Edit::TrashGalleries(vec!["c".into()]), NOW).unwrap();
    assert_eq!(
        lib.all_tags().unwrap()[0],
        ("cats".to_string(), 2),
        "a trashed gallery's tags go"
    );
}

#[test]
fn all_tags_leave_out_hidden_pictures() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let dir = data.join("images").join("a");
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["aaaaaaaaaaaa.png", "bbbbbbbbbbbb.png"] {
        std::fs::write(dir.join(f), f).unwrap();
    }
    std::fs::write(dir.join("hidden.json"), r#"["bbbbbbbbbbbb.png"]"#).unwrap();
    let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
    lib.sync().unwrap();
    lib.apply(
        &Edit::PictureTags(vec![
            ("a".into(), "aaaaaaaaaaaa.png".into(), vec!["seen".into()]),
            (
                "a".into(),
                "bbbbbbbbbbbb.png".into(),
                vec!["secret".into(), "seen".into()],
            ),
        ]),
        NOW,
    )
    .unwrap();
    assert_eq!(
        lib.all_tags().unwrap(),
        vec![("seen".to_string(), 1)],
        "a hidden picture's tags are neither suggested nor counted"
    );
    let lines = lib.tagged_pictures(None).unwrap();
    assert_eq!(
        lines.get(&("a".to_string(), "bbbbbbbbbbbb.png".to_string())),
        Some(&vec!["secret".to_string(), "seen".to_string()]),
        "the grids' tag lines, sorted"
    );
    assert_eq!(lib.tagged_pictures(Some("a")).unwrap(), lines, "one gallery's lines");
    assert!(
        lib.tagged_pictures(Some("zz")).unwrap().is_empty(),
        "another gallery's lines are left out"
    );
}

/// Save the source's tags on a gallery already at `MAX_TAGS`: nothing added, nothing written, all 200 kept.
#[test]
fn add_tags_at_cap_keeps_all() {
    let (_d, _data, lib) = fixture(None);
    let (g, _) = biggest(&lib);
    let tags: Vec<String> = (0..mezzotint_core::organise::MAX_TAGS)
        .map(|i| format!("t{i}"))
        .collect();
    let path = lib.paths().images_dir.join(&g).join("tags.json");
    write_stored(&path, json!(tags).to_string().as_bytes(), None).unwrap();
    let before = std::fs::read(&path).unwrap();
    assert_eq!(lib.add_tags(&g, &["new".into(), "t0".into()]).unwrap(), 0);
    assert_eq!(std::fs::read(&path).unwrap(), before, "not written");
    assert_eq!(parsed(&lib, None, &g, "tags.json", Value::Null), json!(tags));
    // one below the cap: one added, the rest cut, none of the 199 dropped
    write_stored(&path, json!(tags[..199]).to_string().as_bytes(), None).unwrap();
    assert_eq!(lib.add_tags(&g, &["a".into(), "b".into()]).unwrap(), 1);
    let now = parsed(&lib, None, &g, "tags.json", Value::Null);
    assert_eq!(now.as_array().unwrap().len(), 200);
    assert_eq!(
        now.as_array().unwrap()[..199],
        json!(tags[..199]).as_array().unwrap()[..]
    );
}

/// The same tags or the same title again change nothing: no write and an empty undo, so the window records no undo
/// step that would undo nothing (found by the model-based tests, M32; a rating already did this).
#[test]
fn same_again_records_nothing() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, _) = biggest(&lib);
        let tags = Edit::Tags(vec![(g.clone(), vec!["red".into(), "sea".into()])]);
        assert!(!apply(&lib, &tags).undo.is_empty(), "the first time is a change");
        let before = std::fs::read(lib.paths().images_dir.join(&g).join("tags.json")).unwrap();
        let again = apply(&lib, &tags);
        assert!(again.undo.is_empty() && again.done == 0, "{:?}", again.undo);
        let after = std::fs::read(lib.paths().images_dir.join(&g).join("tags.json")).unwrap();
        assert_eq!(before, after, "not written again");
        // the same tags in another order are a change: a gallery shows its tags in their order
        let turned = Edit::Tags(vec![(g.clone(), vec!["sea".into(), "red".into()])]);
        assert!(!apply(&lib, &turned).undo.is_empty());

        let title = Edit::Title(g.clone(), "A title".into());
        assert!(!apply(&lib, &title).undo.is_empty());
        let again = apply(&lib, &Edit::Title(g.clone(), "  A title ".into()));
        assert!(again.undo.is_empty() && again.done == 0, "{:?}", again.undo);
    }
}

/// A tag deleted everywhere, its tag group included; a renamed one keeps its group's colour. Each undoes as one.
#[test]
fn delete_tag_everywhere_and_groups_follow() {
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let (g, files) = biggest(&lib);
        let s = |v: &[&str]| v.iter().map(|t| (*t).to_string()).collect::<Vec<_>>();
        let group = |id: &str, tags: &[&str]| mezzotint_core::labels::TagGroup {
            id: id.into(),
            name: id.into(),
            colour: mezzotint_core::labels::Colour::Red,
            tags: s(tags),
        };
        apply(&lib, &Edit::Tags(vec![(g.clone(), s(&["cat", "dog"]))]));
        apply(
            &lib,
            &Edit::PictureTags(vec![(g.clone(), files[0].clone(), s(&["cat"]))]),
        );
        let groups = vec![group("aaaaaaaa", &["cat", "dog"]), group("bbbbbbbb", &["bird"])];
        apply(&lib, &Edit::TagGroups(groups.clone()));

        let gone = apply(&lib, &lib.delete_tag_edit(" CAT ").unwrap());
        assert!(!lib.all_tags().unwrap().iter().any(|(t, _)| t == "cat"));
        assert_eq!(lib.tag_groups().unwrap()[0].tags, ["dog"]);
        apply(&lib, &gone.undo);
        assert_eq!(lib.tag_groups().unwrap(), groups);
        assert_eq!(lib.picture_tags(&g).unwrap()[&files[0]], ["cat"]);

        let renamed = apply(&lib, &lib.rename_tag_edit("cat", "lynx").unwrap());
        assert_eq!(lib.tag_groups().unwrap()[0].tags, ["lynx", "dog"], "the group follows");
        apply(&lib, &renamed.undo);
        // a new name grouped already keeps its own group
        apply(&lib, &lib.rename_tag_edit("cat", "bird").unwrap());
        let now = lib.tag_groups().unwrap();
        assert_eq!((now[0].tags.clone(), now[1].tags.clone()), (s(&["dog"]), s(&["bird"])));
    }
}
