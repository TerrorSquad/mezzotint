//! Merge and split on the fixture libraries, plain and keyed: everything arrives, no file under `images/` ever
//! disappears, undo and redo give the same meaning back, and a gallery in use is refused with nothing written.
#![allow(clippy::unwrap_used)]
use crate::common;

use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use stillroom_core::edits::{Applied, Edit};
use stillroom_core::key::Key;
use stillroom_core::library::OpenLibrary;
use stillroom_core::sealed::is_sealed;
use stillroom_core::stored::read_stored;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const NOW: u64 = 1_800_000_000_000;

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

fn picture_name(n: &str) -> bool {
    n.len() <= 17 && n.as_bytes().get(12) == Some(&b'.') && n[..12].bytes().all(|c| c.is_ascii_hexdigit())
}

/// Live picture files of a gallery folder (hidden ones too), by name.
fn live(lib: &OpenLibrary, g: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(lib.paths().images_dir.join(g))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .filter(|n| picture_name(n))
        .collect();
    v.sort();
    v
}

/// A JSON file of a gallery, parsed (`missing` when it isn't there).
fn json(lib: &OpenLibrary, k: Option<&str>, g: &str, f: &str, missing: Value) -> Value {
    read_stored(&lib.paths().images_dir.join(g).join(f), key(k).as_ref())
        .map_or(missing, |b| serde_json::from_slice(&b).unwrap())
}

fn list(v: &Value) -> HashSet<String> {
    v.as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x.as_str().map(String::from))
        .collect()
}

/// Every file under `images/` (`.trash` included): path → bytes.
fn listing(lib: &OpenLibrary) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                walk(root, &p, out);
            } else {
                out.insert(p.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(&p).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(&lib.paths().images_dir, &lib.paths().images_dir, &mut out);
    out
}

/// No file disappeared: there are at least as many files, and every picture's bytes (live or set aside) are still
/// somewhere under its name.
fn none_removed(before: &BTreeMap<PathBuf, Vec<u8>>, after: &BTreeMap<PathBuf, Vec<u8>>) {
    assert!(
        after.len() >= before.len(),
        "{} files before, {} after",
        before.len(),
        after.len()
    );
    let pictures = |m: &BTreeMap<PathBuf, Vec<u8>>| {
        let mut c: HashMap<(String, Vec<u8>), usize> = HashMap::new();
        for (p, b) in m {
            let n = p.file_name().unwrap().to_str().unwrap();
            let n = n.strip_suffix(".deleted").unwrap_or(n);
            if picture_name(n) {
                *c.entry((n.to_string(), b.clone())).or_default() += 1;
            }
        }
        c
    };
    let after = pictures(after);
    for ((n, b), count) in pictures(before) {
        assert!(
            after.get(&(n.clone(), b)).copied().unwrap_or(0) >= count,
            "{n} went missing"
        );
    }
}

/// The biggest gallery and one with two pictures.
fn pair(lib: &OpenLibrary) -> (String, String) {
    let mut gs = lib.galleries().unwrap();
    gs.sort_by_key(|g| (std::cmp::Reverse(g.count), g.name.clone()));
    let into = gs.iter().find(|g| g.count == 2).unwrap().name.clone();
    (gs[0].name.clone(), into)
}

fn merge(from: &str, into: &str) -> Edit {
    Edit::Merge {
        from: from.into(),
        into: into.into(),
    }
}

fn apply(lib: &OpenLibrary, e: &Edit) -> Applied {
    let a = lib.apply(e, NOW).unwrap();
    assert!(a.stopped.is_none(), "{:?}", a.stopped);
    a
}

/// What the library shows: per live gallery its title, tags, note, cover and pictures with their stars and tags.
type Shown = BTreeMap<String, (String, Vec<String>, Option<String>, Vec<(String, bool, Vec<String>)>)>;

fn shown(lib: &OpenLibrary) -> Shown {
    lib.sync().unwrap();
    lib.galleries()
        .unwrap()
        .into_iter()
        .map(|s| {
            let tags = lib.picture_tags(&s.name).unwrap();
            let pictures = lib
                .pictures(&s.name)
                .unwrap()
                .into_iter()
                .map(|p| {
                    let t = tags.get(&p.file).cloned().unwrap_or_default();
                    (p.file, p.starred, t)
                })
                .collect();
            (s.name, (s.title, s.tags, s.note, pictures))
        })
        .collect()
}

fn merge_moves(k: Option<&str>) {
    let (_d, lib) = fixture(k);
    let (from, into) = pair(&lib);
    let images = lib.paths().images_dir.clone();
    // one picture both galleries have: the same file under the same name
    let shared = live(&lib, &from)[0].clone();
    std::fs::copy(images.join(&from).join(&shared), images.join(&into).join(&shared)).unwrap();
    let tagged = live(&lib, &from)[1].clone();
    apply(
        &lib,
        &Edit::PictureTags(vec![(from.clone(), tagged.clone(), vec!["red".into()])]),
    );
    apply(&lib, &Edit::Note(into.clone(), "Into's note".into()));
    let (from_files, into_files) = (live(&lib, &from), live(&lib, &into));
    let stars = list(&json(&lib, k, &from, "starred.json", Value::Null));
    let hidden = list(&json(&lib, k, &from, "hidden.json", Value::Null));
    let tags = list(&json(&lib, k, &from, "tags.json", Value::Null));
    assert!(
        !stars.is_empty() && !hidden.is_empty() && !tags.is_empty(),
        "the fixture has them"
    );
    #[cfg(unix)]
    let inodes: HashMap<String, u64> = {
        use std::os::unix::fs::MetadataExt;
        from_files
            .iter()
            .map(|f| (f.clone(), std::fs::metadata(images.join(&from).join(f)).unwrap().ino()))
            .collect()
    };

    let plain = lib.picture_bytes(&from, &from_files[1]).unwrap();
    let a = apply(&lib, &merge(&from, &into));
    assert_eq!(
        lib.picture_bytes(&into, &from_files[1]).unwrap(),
        plain,
        "reads the same, keyed or not"
    );
    assert!(!images.join(&from).exists(), "from left the library");
    let entry = std::fs::read_dir(images.join(".trash"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .find(|n| n.ends_with(&format!("-{from}")))
        .expect("from is in the trash");
    assert_eq!(
        live(&lib, &entry_path(&entry)).len(),
        from_files.len(),
        "whole in the trash"
    );
    let now = live(&lib, &into);
    assert_eq!(
        now.len(),
        from_files.len() + into_files.len() - 1,
        "the shared one once"
    );
    assert!(from_files.iter().all(|f| now.contains(f)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        for f in from_files.iter().filter(|f| **f != shared) {
            let linked_ino = std::fs::metadata(images.join(&into).join(f)).unwrap().ino();
            assert_eq!(linked_ino, inodes[f], "{f} is a link, not a copy");
        }
    }
    let into_stars = list(&json(&lib, k, &into, "starred.json", Value::Null));
    assert!(stars.iter().filter(|s| **s != shared).all(|s| into_stars.contains(s)));
    let into_hidden = list(&json(&lib, k, &into, "hidden.json", Value::Null));
    assert!(hidden.iter().filter(|s| **s != shared).all(|s| into_hidden.contains(s)));
    assert!(tags.is_subset(&list(&json(&lib, k, &into, "tags.json", Value::Null))));
    assert_eq!(lib.picture_tags(&into).unwrap()[&tagged], ["red"]);
    let note = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.name == into)
        .unwrap()
        .note
        .unwrap();
    assert!(note.starts_with("Into's note\n\n"), "{note:?}");
    let records = json(&lib, k, &into, "gallery.json", Value::Null)["files"].clone();
    assert!(
        records
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["file"] == from_files[1].as_str())
    );
    for f in ["gallery.json", "starred.json", "tags.json", "note.txt"] {
        let raw = std::fs::read(images.join(&into).join(f)).unwrap();
        assert_eq!(is_sealed(&raw), k.is_some(), "{f}");
    }
    match &a.undo {
        Edit::Batch(parts) => {
            assert!(matches!(&parts[0], Edit::RestoreGalleries(e) if *e == [entry.clone()]));
            assert!(
                matches!(&parts[1], Edit::Unlink { gallery, twin, files } if *gallery == into && *twin == from
                    && files.len() == from_files.len() - 1)
            );
        }
        other => panic!("{other:?}"),
    }
}

/// A `.trash` entry as a path `live` can list (relative to the images folder).
fn entry_path(entry: &str) -> String {
    format!(".trash/{entry}")
}

#[test]
fn merge_moves_everything() {
    merge_moves(None);
}

#[test]
fn merge_moves_everything_keyed() {
    merge_moves(Some(K1));
}

#[test]
fn merge_never_removes() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let (from, into) = pair(&lib);
        let before = listing(&lib);
        let a = apply(&lib, &merge(&from, &into));
        none_removed(&before, &listing(&lib));
        apply(&lib, &a.undo);
        // the undo takes out only the links the merge made: everything there was before is still there
        none_removed(&before, &listing(&lib));
    }
}

#[test]
fn merge_undo_roundtrip() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let (from, into) = pair(&lib);
        let before = shown(&lib);
        let a = apply(&lib, &merge(&from, &into));
        let merged = shown(&lib);
        assert!(!merged.contains_key(&from));
        let b = apply(&lib, &a.undo);
        assert_eq!(shown(&lib), before, "both galleries as they were");
        apply(&lib, &b.undo);
        assert_eq!(shown(&lib), merged, "redo merges again");
    }
}

fn split_edit(lib: &OpenLibrary) -> (String, Vec<String>, Edit) {
    let (from, _) = pair(lib);
    let shown: Vec<String> = lib.pictures(&from).unwrap().into_iter().map(|p| p.file).collect();
    let files = vec![shown[0].clone(), shown[1].clone()];
    let e = Edit::Split {
        from: from.clone(),
        files: files.clone(),
        title: "  Best of  ".into(),
    };
    (from, files, e)
}

#[test]
fn split_moves_files() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let (from, files, e) = split_edit(&lib);
        let images = lib.paths().images_dir.clone();
        let names: HashSet<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
        let starred: HashSet<String> = lib
            .pictures(&from)
            .unwrap()
            .into_iter()
            .filter(|p| p.starred)
            .map(|p| p.file)
            .collect();
        apply(
            &lib,
            &Edit::PictureTags(vec![(from.clone(), files[1].clone(), vec!["sky".into()])]),
        );
        let from_sources = lib
            .galleries()
            .unwrap()
            .into_iter()
            .find(|g| g.name == from)
            .unwrap()
            .sources;
        let plain = lib.picture_bytes(&from, &files[0]).unwrap();
        let a = apply(&lib, &e);
        let new = lib
            .galleries()
            .unwrap()
            .into_iter()
            .find(|g| !names.contains(&g.name))
            .unwrap();
        if k.is_some() {
            assert_eq!(new.name.len(), 10, "a fresh id");
            let raw = std::fs::read(images.join(&new.name).join("gallery.json")).unwrap();
            assert!(is_sealed(&raw));
            assert!(
                !raw.windows(4).any(|w| w == b"Best"),
                "the title is never plain on disk"
            );
        } else {
            assert_eq!(new.name, "best-of");
        }
        assert_eq!(new.title, "Best of");
        assert_eq!(lib.picture_bytes(&new.name, &files[0]).unwrap(), plain);
        assert_eq!(new.sources, from_sources);
        assert_eq!(live(&lib, &new.name), {
            let mut f = files.clone();
            f.sort();
            f
        });
        for f in &files {
            assert!(!images.join(&from).join(f).exists());
            assert!(images.join(&from).join(format!("{f}.deleted")).exists(), "set aside");
        }
        let got = lib.pictures(&new.name).unwrap();
        for p in &got {
            assert_eq!(p.starred, starred.contains(&p.file), "{}", p.file);
        }
        assert_eq!(lib.picture_tags(&new.name).unwrap()[&files[1]], ["sky"]);
        let records = json(&lib, k, &new.name, "gallery.json", Value::Null)["files"].clone();
        let recorded: HashSet<&str> = records
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["file"].as_str())
            .collect();
        let from_meta = json(&lib, k, &from, "gallery.json", Value::Null);
        let had: HashSet<&str> = from_meta["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["file"].as_str())
            .collect();
        assert!(!had.is_empty(), "the fixture records its files");
        for f in files.iter().filter(|f| had.contains(f.as_str())) {
            assert!(recorded.contains(f.as_str()), "{f}'s record came along");
        }
        assert!(matches!(&a.undo, Edit::Batch(p) if p.len() == 3));
    }
}

#[test]
fn split_never_removes() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let (_, _, e) = split_edit(&lib);
        let before = listing(&lib);
        let a = apply(&lib, &e);
        none_removed(&before, &listing(&lib));
        apply(&lib, &a.undo);
        // the undo takes out only the links the split made: everything there was before is still there
        none_removed(&before, &listing(&lib));
    }
}

#[test]
fn split_undo_roundtrip() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let (_, _, e) = split_edit(&lib);
        let before = shown(&lib);
        let a = apply(&lib, &e);
        let split = shown(&lib);
        let b = apply(&lib, &a.undo);
        assert_eq!(shown(&lib), before);
        apply(&lib, &b.undo);
        assert_eq!(shown(&lib), split, "redo splits again");
    }
}

#[test]
fn refused_in_use() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let (from, into) = pair(&lib);
        let (_, _, split) = split_edit(&lib);
        let before = listing(&lib);
        for busy in [&from, &into] {
            let in_use: HashSet<String> = [busy.clone()].into();
            assert!(lib.apply_in(&merge(&from, &into), NOW, &in_use).is_err());
            assert!(
                lib.apply_in(&Edit::Batch(vec![merge(&from, &into)]), NOW, &in_use)
                    .is_err()
            );
        }
        let in_use: HashSet<String> = [from.clone()].into();
        assert!(lib.apply_in(&split, NOW, &in_use).is_err());
        assert!(
            lib.apply_in(&Edit::Title(from.clone(), "x".into()), NOW, &in_use)
                .is_err()
        );
        assert_eq!(listing(&lib), before, "nothing written");
        // and a merge with itself, or of pictures it doesn't have, is refused too
        assert!(lib.apply(&merge(&from, &from), NOW).is_err());
        let stranger = Edit::Split {
            from: into.clone(),
            files: vec!["ffffffffffff.png".into()],
            title: "x".into(),
        };
        assert!(lib.apply(&stranger, NOW).is_err());
        assert_eq!(listing(&lib), before, "nothing written");
    }
}

/// After a merge's undo, `into`'s files are as they were: no source of `from` left for a watch check to download from,
/// no records, stars, hidden flags, tags or order places of the pictures that went, and none of them in its Trash.
#[test]
fn merge_undo_restores_into() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let (from, into) = pair(&lib);
        let files = live(&lib, &from);
        apply(
            &lib,
            &Edit::PictureTags(vec![(from.clone(), files[0].clone(), vec!["red".into()])]),
        );
        apply(&lib, &Edit::Order(into.clone(), live(&lib, &into)));
        let read = |f: &str| json(&lib, k, &into, f, Value::Null);
        let norm = |v: Value| {
            if v == Value::Null || v == json_empty(&v) {
                Value::Null
            } else {
                v
            }
        };
        let names = [
            "gallery.json",
            "starred.json",
            "hidden.json",
            "picture-tags.json",
            "order.json",
        ];
        let before: Vec<Value> = names.iter().map(|f| norm(read(f))).collect();
        let a = apply(&lib, &merge(&from, &into));
        assert!(
            read("gallery.json")["sources"].as_array().unwrap().len()
                > before[0]["sources"].as_array().map_or(0, Vec::len),
            "from's sources joined"
        );
        apply(&lib, &a.undo);
        let after: Vec<Value> = names.iter().map(|f| norm(read(f))).collect();
        for ((f, b), a) in names.iter().zip(&before).zip(&after) {
            assert_eq!(a, b, "{f}");
        }
        assert!(
            !lib.trash().unwrap().pictures.iter().any(|p| p.gallery == into),
            "none in into's Trash"
        );
        assert_eq!(live(&lib, &from), files);
    }
}

/// `[]` or `{}` like `v`: what an emptied file holds.
fn json_empty(v: &Value) -> Value {
    match v {
        Value::Array(_) => Value::Array(Vec::new()),
        Value::Object(_) => Value::Object(serde_json::Map::new()),
        _ => Value::Null,
    }
}

/// A split's undo after its leftovers were purged never sends the only copies to the Trash: the new gallery keeps
/// them, stays live, and the undo says it couldn't put them back.
#[test]
fn split_undo_after_purge_keeps_pictures() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let (from, files, e) = split_edit(&lib);
        let names: HashSet<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
        let a = apply(&lib, &e);
        let new = lib
            .galleries()
            .unwrap()
            .into_iter()
            .find(|g| !names.contains(&g.name))
            .unwrap()
            .name;
        let images = lib.paths().images_dir.clone();
        // the first picture's leftover purged, the second's still in the Trash
        std::fs::remove_file(images.join(&from).join(format!("{}.deleted", files[0]))).unwrap();
        let u = lib.apply(&a.undo, NOW).unwrap();
        assert!(u.stopped.is_some(), "the undo says it stopped");
        assert!(images.join(&new).join(&files[0]).is_file(), "the only copy stays live");
        assert!(
            lib.galleries().unwrap().iter().any(|g| g.name == new),
            "the new gallery isn't trashed"
        );
        assert!(images.join(&from).join(&files[1]).is_file(), "the other went back");
        assert!(!images.join(&new).join(&files[1]).exists());

        // with every leftover gone, nothing changes at all
        let (_d, lib) = fixture(k);
        let (from, files, e) = split_edit(&lib);
        let a = apply(&lib, &e);
        let images = lib.paths().images_dir.clone();
        for f in &files {
            std::fs::remove_file(images.join(&from).join(format!("{f}.deleted"))).unwrap();
        }
        let before = listing(&lib);
        assert!(lib.apply(&a.undo, NOW).is_err());
        none_removed(&before, &listing(&lib));
        assert!(files.iter().all(|f| live_anywhere(&lib, f)), "every picture still live");
    }
}

/// Whether a live gallery holds `file`.
fn live_anywhere(lib: &OpenLibrary, file: &str) -> bool {
    lib.galleries()
        .unwrap()
        .iter()
        .any(|g| lib.paths().images_dir.join(&g.name).join(file).is_file())
}

/// A merge keeps both orders: `into`'s pictures first as they were ordered, then `from`'s in `from`'s order; one
/// `order.json` write, undone exactly, also after an order undo left an empty `order.json` behind.
#[test]
fn merge_keeps_order() {
    for k in [None, Some(K1)] {
        for custom in [false, true] {
            let (_d, lib) = fixture(k);
            let (from, into) = pair(&lib);
            let order = |g: &str| -> Vec<String> { lib.pictures(g).unwrap().into_iter().map(|p| p.file).collect() };
            if custom {
                // both reversed, and an order edit undone (`[]` left in `into`)
                let mut f = order(&from);
                f.reverse();
                apply(&lib, &Edit::Order(from.clone(), f));
                let mut i = order(&into);
                i.reverse();
                let a = apply(&lib, &Edit::Order(into.clone(), i.clone()));
                apply(&lib, &a.undo);
                apply(&lib, &Edit::Order(into.clone(), i));
            }
            let (into_before, from_before) = (order(&into), order(&from));
            let a = apply(&lib, &merge(&from, &into));
            let mut want = into_before.clone();
            want.extend(from_before.iter().filter(|f| !into_before.contains(f)).cloned());
            assert_eq!(order(&into), want, "custom {custom}");
            apply(&lib, &a.undo);
            assert_eq!(order(&into), into_before);
            assert_eq!(order(&from), from_before);
        }
    }
}

/// A picture both galleries hold keeps the star `from` gave it: it doesn't go to the Trash with `from` (found by the
/// model-based tests, M32). Its undo takes the star out of `into` again, and `from` comes back starred.
#[test]
fn merge_keeps_star_of_shared_picture() {
    for k in [None, Some(K1)] {
        let (_d, lib) = fixture(k);
        let (from, into) = pair(&lib);
        let images = lib.paths().images_dir.clone();
        let f = live(&lib, &from)[0].clone();
        // the same picture in `into` too (one file under its content name, as a download of it there would be)
        std::fs::copy(images.join(&from).join(&f), images.join(&into).join(&f)).unwrap();
        lib.sync().unwrap();
        let star = |g: &str, on: bool| Edit::Stars(vec![(g.to_string(), f.clone(), on)]);
        apply(&lib, &star(&into, false));
        apply(&lib, &star(&from, true));
        let starred = |g: &str| lib.pictures(g).unwrap().into_iter().any(|p| p.file == f && p.starred);
        let a = apply(&lib, &merge(&from, &into));
        lib.sync().unwrap();
        assert!(starred(&into), "the star joined `into`");
        apply(&lib, &a.undo);
        lib.sync().unwrap();
        assert!(!starred(&into), "the undo took it out");
        assert!(starred(&from), "and `from` came back starred");
    }
}
