//! Writes the sealed fixtures in `tests/fixtures/` (and the `sealed_open` fuzz seeds) in the current format: the
//! keyed library from the plain one, `key-check-k1` and `sealed-<size>.bin`. Run it by hand after a change to the
//! format's identifiers, then commit what it wrote:
//!
//! `cargo nextest run -p mezzotint-core --test it --run-ignored only -E 'test(write_sealed_fixtures)'`
//!
//! Salts are random, so every run writes other bytes holding the same content.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::key::{Key, content_id};
use mezzotint_core::sealed::{SEALED_MAGIC, seal};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// The plain library's galleries and the keyed library's folders for them (a keyed library names a gallery folder by
/// a random 10-character id; these are fixed so snapshots and tests can name them).
const FOLDERS: [(&str, &str); 4] = [
    ("alpha", "eod6s3b9y2"),
    ("beta", "ukbyrvhpfs"),
    ("gamma", "zfnjcwwi0k"),
    ("delta", "jnt798klk1"),
];

#[test]
#[ignore = "writes tests/fixtures: run by hand after a format change"]
fn write_sealed_fixtures() {
    let key = Key::parse(K1).unwrap();
    let seeds = common::root().join("fuzz/seeds/sealed_open");
    for n in [0, 1, 65536, 65537] {
        let sealed = seal(&crate::sealed::plain(n), &crate::sealed::KEY);
        std::fs::write(common::fixture(&format!("sealed-{n}.bin")), &sealed).unwrap();
        std::fs::write(seeds.join(format!("sealed-{n}.bin")), &sealed).unwrap();
    }
    std::fs::write(seeds.join("magic-only"), SEALED_MAGIC).unwrap();
    std::fs::write(common::fixture("key-check-k1"), key.sealed_check()).unwrap();
    keyed_library(&key);
}

/// `library-keyed` (and its `.mtimes`) from `library-plain`: the same galleries under fixed ids, each picture named by
/// its keyed content id (the names in its folder's files following), a title in every `gallery.json`, every file
/// sealed under K1, plus `key-check`. Each path takes its plain twin's time.
fn keyed_library(key: &Key) {
    let keyed = common::fixture("library-keyed");
    if keyed.exists() {
        std::fs::remove_dir_all(&keyed).unwrap();
    }
    // (the plain path whose time it takes, the keyed path), in the order written
    let mut written = Vec::new();
    write_dir(Path::new(""), Path::new(""), key, &mut written);
    std::fs::write(keyed.join("key-check"), key.sealed_check()).unwrap();
    written.insert(0, ("images".into(), "key-check".into()));
    let times: BTreeMap<PathBuf, String> = std::fs::read_to_string(common::fixture("library-plain.mtimes"))
        .unwrap()
        .lines()
        .map(|l| l.split_once('\t').unwrap())
        .map(|(p, t)| (PathBuf::from(p), t.to_string()))
        .collect();
    let lines = written.iter().fold(String::new(), |mut s, (from, to)| {
        use std::fmt::Write;
        let _ = writeln!(s, "{}\t{}", to.display(), times[from]);
        s
    });
    std::fs::write(common::fixture("library-keyed.mtimes"), lines).unwrap();
}

fn write_dir(from: &Path, to: &Path, key: &Key, written: &mut Vec<(PathBuf, PathBuf)>) {
    let (plain, keyed) = (common::fixture("library-plain"), common::fixture("library-keyed"));
    std::fs::create_dir_all(keyed.join(to)).unwrap();
    let mut entries: Vec<_> = std::fs::read_dir(plain.join(from))
        .unwrap()
        .map(|e| e.unwrap())
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    // This folder's pictures' content ids, plain to keyed.
    let ids: BTreeMap<String, String> = entries
        .iter()
        .map(|e| e.file_name().into_string().unwrap())
        .filter(|n| is_picture(n))
        .map(|n| {
            (
                n[..12].to_string(),
                content_id(&std::fs::read(plain.join(from).join(&n)).unwrap(), Some(key)),
            )
        })
        .collect();
    let rename = |s: &str| ids.iter().fold(s.to_string(), |s, (a, b)| s.replace(a.as_str(), b));
    let gallery_of = |name: &str| {
        let top = from == Path::new("images") || from == Path::new("thumbs");
        FOLDERS.iter().find(|(p, _)| top && *p == name).map(|(_, k)| *k)
    };
    let title = FOLDERS
        .iter()
        .find(|(p, _)| from == Path::new("images").join(p))
        .map(|(p, _)| *p);
    let mut has_gallery_json = false;
    for e in &entries {
        let name = e.file_name().into_string().unwrap();
        let f = from.join(&name);
        let t = to.join(gallery_of(&name).map_or_else(|| rename(&name), str::to_string));
        written.push((f.clone(), t.clone()));
        if e.file_type().unwrap().is_dir() {
            write_dir(&f, &t, key, written);
            continue;
        }
        let mut bytes = std::fs::read(e.path()).unwrap();
        if matches!(
            Path::new(&name).extension().and_then(|x| x.to_str()),
            Some("json" | "txt")
        ) {
            let mut text = rename(&String::from_utf8(bytes).unwrap());
            if name == "gallery.json" {
                has_gallery_json = true;
                text = titled(&text, title);
            }
            bytes = text.into_bytes();
        }
        std::fs::write(keyed.join(&t), seal(&bytes, key.content())).unwrap();
    }
    if let (Some(title), false) = (title, has_gallery_json) {
        let text = titled(r#"{"sources":[],"files":[]}"#, Some(title));
        std::fs::write(
            keyed.join(to).join("gallery.json"),
            seal(text.as_bytes(), key.content()),
        )
        .unwrap();
        written.push((from.into(), to.join("gallery.json")));
    }
}

/// A gallery's `gallery.json` with its title (the plain folder's name when it had none).
fn titled(text: &str, title: Option<&str>) -> String {
    let Some(title) = title else { return text.to_string() };
    let mut v: serde_json::Value = serde_json::from_str(text).unwrap();
    v.as_object_mut()
        .unwrap()
        .entry("title")
        .or_insert_with(|| title.into());
    serde_json::to_string_pretty(&v).unwrap()
}

/// A picture file as the library names it: 12 hex, then its extension (and `.deleted` when set aside).
fn is_picture(name: &str) -> bool {
    name.len() > 13 && name[..12].bytes().all(|b| b.is_ascii_hexdigit()) && name.as_bytes()[12] == b'.'
}
