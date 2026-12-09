//! Ratings, colour labels and tag groups (ADR 0017): what each edit writes (snapshots and sealed round trips),
//! unknown keys kept, a sealed file that won't open refused, every edit undone exactly, and an encryption sealing
//! the own files and renaming the gallery folders they name.
#![allow(clippy::unwrap_used)]
use crate::common;

use proptest::prelude::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use stillroom_core::convert::{Done, Kind, Progress, begin, finish_commit, resume};
use stillroom_core::edits::Edit;
use stillroom_core::key::Key;
use stillroom_core::labels::{Colour, MAX_GROUPS, Rated, TagGroup};
use stillroom_core::library::OpenLibrary;
use stillroom_core::paths::LibraryError;
use stillroom_core::sealed::{SEALED_MAGIC, is_sealed};
use stillroom_core::stored::{read_stored, write_stored};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";
const NOW: u64 = 1_800_000_000_000;
const PIC: &str = "aaaaaaaaaaaa.png";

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

fn first_gallery(lib: &OpenLibrary) -> String {
    lib.galleries().unwrap()[0].name.clone()
}

fn own(lib: &OpenLibrary, name: &str) -> Vec<u8> {
    std::fs::read(lib.paths().own_dir.join(name)).unwrap()
}

fn group(id: &str, name: &str, colour: Colour, tags: &[&str]) -> TagGroup {
    TagGroup {
        id: id.into(),
        name: name.into(),
        colour,
        tags: tags.iter().map(ToString::to_string).collect(),
    }
}

fn some_labels(g: &str) -> Vec<Edit> {
    vec![
        Edit::Ratings(vec![
            (Rated::Gallery(g.into()), 4),
            (Rated::Picture(PIC.into()), 5),
            (Rated::Picture("bbbbbbbbbbbb.jpg".into()), 2),
        ]),
        Edit::ColourLabels(vec![
            (g.into(), Some(Colour::Red)),
            ("other".into(), Some(Colour::Grey)),
        ]),
        // a cleared rating drops its key; an entry left empty drops itself
        Edit::Ratings(vec![(Rated::Picture("bbbbbbbbbbbb.jpg".into()), 0)]),
        Edit::ColourLabels(vec![("other".into(), None)]),
    ]
}

#[test]
fn labels_format() {
    let (_d, _data, lib) = fixture(None);
    for e in some_labels("alpha") {
        lib.apply(&e, NOW).unwrap();
    }
    insta::assert_snapshot!(String::from_utf8(own(&lib, "labels.json")).unwrap());
    let labels = lib.gallery_labels().unwrap();
    assert_eq!(labels, HashMap::from([("alpha".to_string(), (4, Some(Colour::Red)))]));
    assert_eq!(lib.picture_ratings().unwrap(), HashMap::from([(PIC.to_string(), 5)]));
}

#[test]
fn tag_groups_format() {
    let (_d, _data, lib) = fixture(None);
    let groups = vec![
        group("people01", "  People ", Colour::Blue, &["Anna", "  bob  "]),
        group("places01", "Places", Colour::Green, &["paris", "ANNA", ""]),
    ];
    let a = lib.apply(&Edit::TagGroups(groups), NOW).unwrap();
    assert_eq!(a.undo, Edit::TagGroups(Vec::new()));
    insta::assert_snapshot!(String::from_utf8(own(&lib, "tag-groups.json")).unwrap());
}

#[test]
fn labels_keyed_roundtrip() {
    let (_d, _data, lib) = fixture(Some(K1));
    let g = first_gallery(&lib);
    for e in some_labels(&g) {
        lib.apply(&e, NOW).unwrap();
    }
    lib.apply(
        &Edit::TagGroups(vec![group("people01", "People", Colour::Blue, &["anna"])]),
        NOW,
    )
    .unwrap();
    for f in ["labels.json", "tag-groups.json"] {
        let raw = own(&lib, f);
        assert!(is_sealed(&raw), "{f} sealed");
        for plain in [g.as_bytes(), PIC.as_bytes(), b"rating", b"anna", b"People"] {
            assert!(!raw.windows(plain.len()).any(|w| w == plain), "{f}: nothing plain");
        }
    }
    assert_eq!(lib.gallery_labels().unwrap()[&g], (4, Some(Colour::Red)));
    assert_eq!(lib.picture_ratings().unwrap()[PIC], 5);
    assert_eq!(lib.tag_groups().unwrap()[0].tags, ["anna"]);
}

#[test]
fn unknown_keys_kept() {
    let (_d, _data, lib) = fixture(None);
    lib.update_own_json("labels.json", |v| {
        *v = json!({"later": 1, "galleries": {"alpha": {"rating": 3, "hidden": true}}, "pictures": {}});
    })
    .unwrap();
    lib.update_own_json("tag-groups.json", |v| *v = json!({"groups": [], "later": [1]}))
        .unwrap();
    lib.apply(&Edit::Ratings(vec![(Rated::Gallery("alpha".into()), 0)]), NOW)
        .unwrap();
    lib.apply(&Edit::TagGroups(vec![group("people01", "P", Colour::Grey, &[])]), NOW)
        .unwrap();
    let labels: Value = serde_json::from_slice(&own(&lib, "labels.json")).unwrap();
    assert_eq!(
        labels,
        json!({"later": 1, "galleries": {"alpha": {"hidden": true}}, "pictures": {}}),
        "an entry with another key stays"
    );
    let groups: Value = serde_json::from_slice(&own(&lib, "tag-groups.json")).unwrap();
    assert_eq!(groups["later"], json!([1]));
    // unknown colours and ratings out of range read as none, and are left on disk
    lib.update_own_json("labels.json", |v| {
        v["galleries"]["beta"] = json!({"rating": 9, "colour": "pink"});
    })
    .unwrap();
    assert!(!lib.gallery_labels().unwrap().contains_key("beta"));
}

/// A group entry Stillroom can't read (a colour from a later version) stays where it was through an edit and its
/// undo; fields it doesn't know follow the group's id; an edit that changes nothing writes nothing.
#[test]
fn tag_groups_keep_what_they_cant_read() {
    let (_d, _data, lib) = fixture(None);
    lib.update_own_json("tag-groups.json", |v| {
        *v = json!({"groups": [
            {"id": "people01", "name": "People", "colour": "blue", "tags": ["anna"], "icon": "face"},
            {"id": "later001", "name": "Later", "colour": "teal", "tags": []},
            {"id": "places01", "name": "Places", "colour": "green", "tags": ["paris"]}
        ]});
    })
    .unwrap();
    let before: Value = serde_json::from_slice(&own(&lib, "tag-groups.json")).unwrap();
    let a = lib
        .apply(
            &Edit::TagGroups(vec![
                group("places01", "Places", Colour::Green, &["paris"]),
                group("new00001", "New", Colour::Red, &[]),
                group("people01", "Folk", Colour::Blue, &["anna"]),
            ]),
            NOW,
        )
        .unwrap();
    let after: Value = serde_json::from_slice(&own(&lib, "tag-groups.json")).unwrap();
    let ids: Vec<&str> = after["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["places01", "later001", "new00001", "people01"]);
    assert_eq!(after["groups"][3]["icon"], "face");
    lib.apply(&a.undo, NOW).unwrap();
    let back: Value = serde_json::from_slice(&own(&lib, "tag-groups.json")).unwrap();
    assert_eq!(back, before, "undone exactly, the unreadable entry in its place");
    let path = lib.paths().own_dir.join("tag-groups.json");
    let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(t)
        .unwrap();
    lib.apply(&Edit::TagGroups(lib.tag_groups().unwrap()), NOW).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        t,
        "a no-op writes nothing"
    );
}

#[test]
fn sealed_unreadable_is_error() {
    let (_d, _data, lib) = fixture(Some(K1));
    let other = key(Some(K2));
    for f in ["labels.json", "tag-groups.json"] {
        let path = lib.paths().own_dir.join(f);
        write_stored(&path, b"{}", other.as_ref()).unwrap();
    }
    let before = own(&lib, "labels.json");
    assert!(lib.gallery_labels().is_err());
    assert!(lib.picture_ratings().is_err());
    assert!(lib.tag_groups().is_err());
    let g = first_gallery(&lib);
    assert!(
        lib.apply(&Edit::Ratings(vec![(Rated::Gallery(g.clone()), 3)]), NOW)
            .is_err()
    );
    assert!(
        lib.apply(&Edit::ColourLabels(vec![(g, Some(Colour::Red))]), NOW)
            .is_err()
    );
    assert!(lib.apply(&Edit::TagGroups(Vec::new()), NOW).is_err());
    assert_eq!(own(&lib, "labels.json"), before, "never replaced with a default");
}

#[test]
fn rating_out_of_range() {
    let (_d, _data, lib) = fixture(None);
    let e = Edit::Ratings(vec![
        (Rated::Gallery("alpha".into()), 3),
        (Rated::Picture(PIC.into()), 6),
    ]);
    assert!(matches!(lib.apply(&e, NOW), Err(LibraryError::BadValue(_))));
    for bad in [
        Edit::Ratings(vec![(Rated::Gallery("../x".into()), 3)]),
        Edit::Ratings(vec![(Rated::Picture("x/../y.png".into()), 3)]),
        Edit::ColourLabels(vec![("A B".into(), Some(Colour::Red))]),
        Edit::TagGroups(vec![group("../x", "P", Colour::Red, &[])]),
    ] {
        assert!(matches!(lib.apply(&bad, NOW), Err(LibraryError::BadName(_))), "{bad:?}");
    }
    assert!(!lib.paths().own_dir.join("labels.json").exists(), "nothing written");
    assert!(!lib.paths().own_dir.join("tag-groups.json").exists());
}

#[test]
fn tag_in_one_group() {
    let (_d, _data, lib) = fixture(None);
    let mut groups = vec![
        group("first001", "First", Colour::Red, &["cats", "Dogs"]),
        group("second01", "Second", Colour::Blue, &["dogs", "birds", "CATS"]),
        group("first001", "Same id", Colour::Grey, &["fish"]),
    ];
    groups.extend((0..60).map(|i| group(&format!("g{i:07}"), &"n".repeat(50), Colour::Grey, &[])));
    lib.apply(&Edit::TagGroups(groups), NOW).unwrap();
    let got = lib.tag_groups().unwrap();
    assert_eq!(got.len(), MAX_GROUPS);
    assert_eq!(got[0].tags, ["cats", "dogs"]);
    assert_eq!(got[1].tags, ["birds"], "the later group loses a tag the earlier holds");
    assert_eq!(got[2].name.chars().count(), stillroom_core::labels::MAX_GROUP_NAME);
    assert!(!got.iter().any(|g| g.name == "Same id"), "an id once: the first");
}

/// What the labels mean: each gallery's labels, each picture's rating, the groups.
type Meaning = (Vec<(String, (u8, Option<Colour>))>, Vec<(String, u8)>, Vec<TagGroup>);

fn meaning(lib: &OpenLibrary) -> Meaning {
    let mut g: Vec<_> = lib.gallery_labels().unwrap().into_iter().collect();
    let mut p: Vec<_> = lib.picture_ratings().unwrap().into_iter().collect();
    g.sort_by(|a, b| a.0.cmp(&b.0));
    p.sort();
    (g, p, lib.tag_groups().unwrap())
}

fn colour() -> impl Strategy<Value = Option<Colour>> {
    prop::option::of(prop::sample::select(vec![
        Colour::Red,
        Colour::Orange,
        Colour::Yellow,
        Colour::Green,
        Colour::Blue,
        Colour::Purple,
        Colour::Grey,
    ]))
}

fn step() -> impl Strategy<Value = Edit> {
    let gallery = prop::sample::select(vec!["alpha", "beta", "gone"]).prop_map(String::from);
    let picture = prop::sample::select(vec![PIC, "bbbbbbbbbbbb.jpg"]).prop_map(String::from);
    let rated = prop_oneof![
        gallery.clone().prop_map(Rated::Gallery),
        picture.prop_map(Rated::Picture)
    ];
    let tag = prop::sample::select(vec!["cats", "dogs", "Birds"]).prop_map(String::from);
    let group = (
        prop::sample::select(vec!["aaaaaaaa", "bbbbbbbb"]),
        colour(),
        prop::collection::vec(tag, 0..3),
    )
        .prop_map(|(id, c, tags)| TagGroup {
            id: id.into(),
            name: id.to_uppercase(),
            colour: c.unwrap_or(Colour::Grey),
            tags,
        });
    prop_oneof![
        prop::collection::vec((rated, 0u8..=5), 1..4).prop_map(Edit::Ratings),
        prop::collection::vec((gallery, colour()), 1..4).prop_map(Edit::ColourLabels),
        prop::collection::vec(group, 0..3).prop_map(Edit::TagGroups),
    ]
}

fn roundtrip(k: Option<&str>, steps: &[Edit]) {
    let (_d, _data, lib) = fixture(k);
    let before = meaning(&lib);
    let mut undos = Vec::new();
    for s in steps {
        undos.push(lib.apply(s, NOW).unwrap().undo);
    }
    for undo in undos.iter().rev() {
        lib.apply(undo, NOW).unwrap();
    }
    assert_eq!(meaning(&lib), before, "{steps:?}");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn labels_undo_roundtrip(steps in prop::collection::vec(step(), 1..8), keyed in any::<bool>()) {
        roundtrip(keyed.then_some(K1), &steps);
    }
}

/// Redo after undo too: each step's undo of its undo means the step again.
#[test]
fn labels_redo_is_the_edit() {
    let (_d, _data, lib) = fixture(None);
    for e in some_labels("alpha") {
        let before = meaning(&lib);
        let a = lib.apply(&e, NOW).unwrap();
        let after = meaning(&lib);
        let redo = lib.apply(&a.undo, NOW).unwrap().undo;
        assert_eq!(meaning(&lib), before);
        lib.apply(&redo, NOW).unwrap();
        assert_eq!(meaning(&lib), after);
    }
}

fn encrypt(data: &Path, new: &Key) {
    begin(data, &no_env, Kind::Encrypt, None, new).unwrap();
    assert_eq!(
        resume(data, &no_env, None, new, &Progress::default()).unwrap(),
        Done::Finished
    );
    finish_commit(data, new).unwrap();
}

/// An Encrypt seals every new own file (`nothing_plain_left` for them), renames the gallery folders `labels.json`
/// (its keys) and `seen.json` name, and the picture names both hold follow the new content ids.
#[test]
fn folder_refs_rename_labels() {
    let (_d, data, lib) = fixture(None);
    let picture = lib.pictures("alpha").unwrap()[0].file.clone();
    lib.apply(
        &Edit::Ratings(vec![
            (Rated::Gallery("alpha".into()), 3),
            (Rated::Picture(picture.clone()), 5),
        ]),
        NOW,
    )
    .unwrap();
    lib.apply(&Edit::ColourLabels(vec![("beta".into(), Some(Colour::Blue))]), NOW)
        .unwrap();
    lib.apply(
        &Edit::TagGroups(vec![group("people01", "People", Colour::Blue, &["anna"])]),
        NOW,
    )
    .unwrap();
    let seen = stillroom_core::seen::SeenWriter::default();
    seen.gallery("alpha");
    seen.picture(&picture);
    seen.flush(&lib).unwrap();
    lib.update_own_json("smart-folders.json", |v| v["folders"] = json!([]))
        .unwrap();
    drop(lib);

    let new = key(Some(K2)).unwrap();
    encrypt(&data, &new);
    for f in ["labels.json", "tag-groups.json", "seen.json", "smart-folders.json"] {
        let raw = std::fs::read(data.join("stillroom").join(f)).unwrap();
        assert!(raw.starts_with(SEALED_MAGIC), "{f} is plain");
    }
    let lib = OpenLibrary::open(data.clone(), &no_env, key(Some(K2))).unwrap();
    lib.sync().unwrap();
    let by_title = |t: &str| {
        lib.galleries()
            .unwrap()
            .into_iter()
            .find(|g| g.title == t)
            .unwrap()
            .name
    };
    let (alpha, beta) = (by_title("alpha"), by_title("Beta Gallery"));
    let labels = lib.gallery_labels().unwrap();
    assert_eq!(
        labels,
        HashMap::from([(alpha.clone(), (3, None)), (beta, (0, Some(Colour::Blue)))])
    );
    let ratings = lib.picture_ratings().unwrap();
    let (file, rating) = ratings.into_iter().next().unwrap();
    assert_eq!(rating, 5);
    assert_ne!(file, picture, "the new content id");
    assert!(lib.pictures(&alpha).unwrap().iter().any(|p| p.file == file));
    let (galleries, pictures) = lib.seen().unwrap();
    assert_eq!(galleries.into_iter().collect::<Vec<_>>(), [alpha]);
    assert_eq!(pictures.into_iter().collect::<Vec<_>>(), [file]);
    let raw = read_stored(&data.join("stillroom/labels.json"), Some(&new)).unwrap();
    assert!(!String::from_utf8(raw).unwrap().contains("\"alpha\""));
}

/// An own file that won't open at the next open empties the label cache: no stale rating or label matches.
#[test]
fn cache_cleared_when_unreadable_at_open() {
    let (_d, data, lib) = fixture(Some(K1));
    let g = first_gallery(&lib);
    lib.apply(&Edit::Ratings(vec![(Rated::Gallery(g.clone()), 4)]), NOW)
        .unwrap();
    lib.apply(&Edit::ColourLabels(vec![(g, Some(Colour::Red))]), NOW)
        .unwrap();
    let now = jiff::ZonedDateTime::now();
    let q = |t: &str| stillroom_core::query::parse(t).unwrap();
    assert_eq!(lib.galleries_matching(&q("rating:>=4"), &now).unwrap().len(), 1);
    drop(lib);
    write_stored(&data.join("stillroom/labels.json"), b"{}", key(Some(K2)).as_ref()).unwrap();
    let lib = OpenLibrary::open(data, &no_env, key(Some(K1))).unwrap();
    assert!(lib.galleries_matching(&q("rating:>=4"), &now).unwrap().is_empty());
    assert!(lib.galleries_matching(&q("label:red"), &now).unwrap().is_empty());
}

/// A label file that won't fill the cache empties the label cache only: what was seen still reads as seen.
#[test]
fn unreadable_labels_keep_seen() {
    let (_d, data, lib) = fixture(Some(K1));
    let g = first_gallery(&lib);
    lib.apply(&Edit::Ratings(vec![(Rated::Gallery(g.clone()), 4)]), NOW)
        .unwrap();
    let seen = stillroom_core::seen::SeenWriter::default();
    seen.gallery(&g);
    seen.flush(&lib).unwrap();
    let now = jiff::ZonedDateTime::now();
    let q = |t: &str| stillroom_core::query::parse(t).unwrap();
    let unseen = |lib: &OpenLibrary| lib.galleries_matching(&q("unseen"), &now).unwrap();
    assert!(!unseen(&lib).contains(&g));
    drop(lib);
    write_stored(&data.join("stillroom/labels.json"), b"{}", key(Some(K2)).as_ref()).unwrap();
    let lib = OpenLibrary::open(data, &no_env, key(Some(K1))).unwrap();
    assert!(lib.galleries_matching(&q("rating:>=4"), &now).unwrap().is_empty());
    assert!(!unseen(&lib).contains(&g), "still seen");
}

/// A purge that deletes a trashed gallery forgets its labels and seen mark, so a new gallery taking its name later
/// starts unlabelled and unseen. Until then (while it can come back) they stay, and another gallery's never go.
#[test]
fn purge_forgets_gallery_labels() {
    const DAY: u64 = 86_400_000;
    for k in [None, Some(K1)] {
        let (_d, _data, lib) = fixture(k);
        let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
        let (g, other) = (names[0].clone(), names[1].clone());
        lib.apply(
            &Edit::Ratings(vec![(Rated::Gallery(g.clone()), 4), (Rated::Gallery(other.clone()), 3)]),
            NOW,
        )
        .unwrap();
        let seen = stillroom_core::seen::SeenWriter::default();
        seen.gallery(&g);
        seen.gallery(&other);
        seen.flush(&lib).unwrap();
        let mine = stillroom_core::views::GalleryView {
            layout: Some("justified".into()),
            ..Default::default()
        };
        lib.set_gallery_view(&g, Some(mine.clone())).unwrap();
        lib.set_gallery_view(&other, Some(mine.clone())).unwrap();
        lib.apply(&Edit::TrashGalleries(vec![g.clone()]), NOW).unwrap();
        let stop = std::sync::atomic::AtomicBool::new(false);
        lib.purge(NOW + DAY, &stop);
        assert!(
            lib.gallery_labels().unwrap().contains_key(&g),
            "kept while it can come back"
        );
        assert!(lib.seen().unwrap().0.contains(&g));
        assert!(lib.gallery_views().unwrap().contains_key(&g), "its view too");
        let report = lib.purge(NOW + 31 * DAY, &stop);
        assert_eq!(report.galleries, 1);
        let labels = lib.gallery_labels().unwrap();
        assert!(!labels.contains_key(&g), "{labels:?}");
        assert_eq!(labels.get(&other), Some(&(3, None)), "another gallery's stay");
        let views = lib.gallery_views().unwrap();
        assert!(!views.contains_key(&g) && views.contains_key(&other), "{views:?}");
        let (seen, _) = lib.seen().unwrap();
        assert!(!seen.contains(&g) && seen.contains(&other), "{seen:?}");
    }
}
