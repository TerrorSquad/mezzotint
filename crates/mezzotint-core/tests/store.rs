//! Library writes: `gallery.json` byte for byte as snapshotted, pictures stored by content, setting
//! aside, the unplugged check and gallery naming.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::meta::{
    FileRecord, GalleryMeta, MetaUpdate, file_entry, meta_json, read_meta, source_entry, update_meta,
};
use mezzotint_core::download::store::{
    LARGEST_VIDEO_READ, Prepared, StoreError, Stored, extension, free_bytes, new_gallery_name, set_aside,
    store_picture, store_video,
};
use mezzotint_core::gallery::read_gallery;
use mezzotint_core::key::{Key, content_id};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::{Library, LibraryError};
use mezzotint_core::sealed::{is_sealed, seal};
use mezzotint_core::stored::{read_stored, write_stored, write_stored_new_with};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn no_env(_: &str) -> Option<String> {
    None
}

fn key(k: Option<&str>) -> Option<Key> {
    k.map(|k| Key::parse(k).unwrap())
}

/// An empty data folder (sealed with `k`'s key-check when given).
fn data(root: &Path, k: Option<&str>) -> PathBuf {
    let data = root.join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    if let Some(k) = key(k) {
        std::fs::write(
            data.join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    data
}

fn open(data: &Path, k: Option<&str>) -> OpenLibrary {
    OpenLibrary::open(data.to_path_buf(), &no_env, key(k)).unwrap()
}

fn locate(data: &Path, k: Option<&str>) -> Library {
    Library::locate(data.to_path_buf(), &no_env, key(k).as_ref()).unwrap()
}

fn obj(v: &Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn update_from(v: &Value) -> MetaUpdate {
    MetaUpdate {
        title: v.get("title").and_then(Value::as_str).map(String::from),
        fill_title: v.get("fillTitle").and_then(Value::as_str).map(String::from),
        source: v.get("source").map(obj),
        files: v
            .get("files")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(obj)
            .collect(),
        renumber: v.get("renumber").and_then(Value::as_bool).unwrap_or(false),
    }
}

const F1: &str = "aaaaaaaaaaaa.jpg";
const F2: &str = "bbbbbbbbbbbb.png";

fn record(file: &str, offset: u64, src: Option<&str>, page: Option<&str>) -> Value {
    Value::Object(file_entry(&FileRecord {
        file: file.into(),
        offset,
        via: "img".into(),
        width: Some(640),
        height: Some(480),
        bytes: Some(1234),
        src: src.map(String::from),
        page: page.map(String::from),
    }))
}

fn source(url: &str, stated: Option<u64>) -> Value {
    Value::Object(source_entry(url, None, "2026-11-29T10:00:00.000Z", 2, stated))
}

/// (what `gallery.json` holds first, the update)
fn meta_cases() -> Vec<(&'static str, Option<Value>, Value)> {
    let existing = json!({
        "title": "Kept",
        "extra": "dropped on write",
        "sources": [{ "url": "https://e.com/g/1", "selector": "img", "scrapedAt": "2026-01-01T00:00:00.000Z",
                      "saved": 1, "stated": null, "later": true }],
        "files": [
            { "file": F1, "offset": 0, "via": "img", "width": 1, "height": 2, "bytes": 3, "was": ["cccccccccccc.jpg"],
              "newer": { "x": [1, 2] } },
            { "file": F2, "offset": 1, "via": "a", "width": null, "height": null, "bytes": null, "src": "https://e.com/2.png" }
        ]
    });
    vec![
        (
            "new gallery",
            None,
            json!({ "title": "Two pictures", "source": source("https://e.com/g/1", Some(2)),
                    "files": [record(F1, 0, Some("https://e.com/1.jpg"), Some("https://e.com/g/1")),
                              record(F2, 1, None, None)] }),
        ),
        (
            "unknown keys and was",
            Some(existing.clone()),
            json!({ "files": [record("dddddddddddd.gif", 2, Some("https://e.com/3.gif"), None)] }),
        ),
        (
            "same source again moves last",
            Some(
                json!({ "sources": [source("https://e.com/g/1", None), source("https://e.com/g/2", None)],
                         "files": [] }),
            ),
            json!({ "source": source("https://e.com/g/1", Some(9)) }),
        ),
        (
            "renumber",
            Some(existing.clone()),
            json!({ "renumber": true, "files": [
                { "file": F1, "offset": 7, "via": "a", "page": "https://e.com/g/1?p=2", "src": "ignored" },
                { "file": F2, "offset": 8, "via": "img" }] }),
        ),
        (
            "src and page fill gaps",
            Some(existing.clone()),
            json!({ "files": [record(F1, 9, Some("https://e.com/new1.jpg"), Some("https://e.com/g/1?p=3")),
                              record(F2, 9, Some("https://e.com/other.png"), Some("https://e.com/g/1?p=4"))] }),
        ),
        (
            "stated null",
            Some(existing.clone()),
            json!({ "source": source("https://e.com/g/3", None) }),
        ),
        (
            "unicode title",
            Some(json!({ "sources": [], "files": [] })),
            json!({ "title": "Ünïcødé — Đorđe 写真 \"quoted\" \\ tab\t", "files": [record(F1, 0, None, None)] }),
        ),
        ("title kept, empty update", Some(existing), json!({})),
    ]
}

/// What each update leaves in `gallery.json` (`snapshots/it__store__meta@<case>.snap`), the same with a key or without.
#[test]
fn meta_cases_write_what_they_wrote() {
    for (name, initial, update) in meta_cases() {
        let mut texts = Vec::new();
        for k in [None, Some(K1)] {
            let d = tempfile::tempdir().unwrap();
            let base = data(&d.path().join("base"), k);
            if let Some(initial) = &initial {
                std::fs::create_dir_all(base.join("images/g")).unwrap();
                let bytes = serde_json::to_string_pretty(initial).unwrap();
                write_stored(&base.join("images/g/gallery.json"), bytes.as_bytes(), key(k).as_ref()).unwrap();
            }
            let lib = locate(&base, k);
            update_meta(&lib, key(k).as_ref(), "g", update_from(&update)).unwrap();
            let raw = std::fs::read(base.join("images/g/gallery.json")).unwrap();
            assert_eq!(is_sealed(&raw), k.is_some(), "{name}: sealed with a key");
            texts.push(
                String::from_utf8(read_stored(&base.join("images/g/gallery.json"), key(k).as_ref()).unwrap()).unwrap(),
            );
        }
        assert_eq!(texts[0], texts[1], "{name}: the same with a key");
        insta::assert_snapshot!(format!("meta@{}", name.replace([' ', ','], "_")), texts[0]);
    }
}

#[test]
fn meta_snapshot() {
    let d = tempfile::tempdir().unwrap();
    let data = data(d.path(), None);
    let lib = locate(&data, None);
    let (_, _, update) = meta_cases().remove(0);
    update_meta(&lib, None, "g", update_from(&update)).unwrap();
    let text = std::fs::read_to_string(data.join("images/g/gallery.json")).unwrap();
    insta::assert_snapshot!(text);
    // read back, then written again unchanged but for the title's place
    let meta = read_meta(&lib, None, "g").unwrap();
    assert_eq!(meta.title.as_deref(), Some("Two pictures"));
    assert_eq!(meta.files.len(), 2);
    assert!(meta_json(&meta).starts_with("{\n  \"title\": \"Two pictures\",\n  \"sources\": ["));
    assert_eq!(
        meta_json(&GalleryMeta::default()),
        "{\n  \"sources\": [],\n  \"files\": []\n}"
    );
}

fn prepared(bytes: &[u8], mime: &str) -> Prepared {
    Prepared {
        bytes: bytes.to_vec(),
        mime: mime.into(),
        width: Some(3),
        height: Some(4),
    }
}

fn gallery_files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn store_names_by_content() {
    // sha1("abc") = a9993e364706816aba3e25717850c26c9cd0d89d
    let d = tempfile::tempdir().unwrap();
    let lib = open(&data(d.path(), None), None);
    let s = store_picture(&lib, "g", &prepared(b"abc", "image/jpeg"), "https://e.com/x.png").unwrap();
    assert_eq!(s.file, "a9993e364706.jpg");
    assert_eq!(
        (s.status, s.bytes, s.width, s.height),
        (Stored::Saved, 3, Some(3), Some(4))
    );
    assert_eq!(
        std::fs::read(lib.paths().images_dir.join("g/a9993e364706.jpg")).unwrap(),
        b"abc"
    );

    assert_eq!(extension("image/x-odd", "https://e.com/a/B.PNG?x=1"), ".png");
    assert_eq!(extension("image/x-odd", "https://e.com/a/b"), ".img");
    assert_eq!(extension("image/x-odd", "not a url"), ".img");
    assert_eq!(extension("video/quicktime", "https://e.com/a.mp4"), ".mov");

    let d = tempfile::tempdir().unwrap();
    let lib = open(&data(d.path(), Some(K1)), Some(K1));
    let k = key(Some(K1)).unwrap();
    let s = store_picture(&lib, "g", &prepared(b"abc", "image/x-odd"), "https://e.com/x.WEBP").unwrap();
    assert_eq!(s.file, format!("{}.webp", k.name_hmac(b"abc")));
    assert_eq!(s.file, format!("{}.webp", content_id(b"abc", Some(&k))));
    let raw = std::fs::read(lib.paths().images_dir.join("g").join(&s.file)).unwrap();
    assert!(raw.starts_with(mezzotint_core::sealed::SEALED_MAGIC));
    assert_eq!(
        read_stored(&lib.paths().images_dir.join("g").join(&s.file), Some(&k)).unwrap(),
        b"abc"
    );
}

#[test]
fn duplicate_by_link() {
    for k in [None, Some(K1)] {
        let d = tempfile::tempdir().unwrap();
        let lib = open(&data(d.path(), k), k);
        let p = prepared(b"same bytes", "image/png");
        let a = store_picture(&lib, "g", &p, "https://e.com/1.png").unwrap();
        let b = store_picture(&lib, "g", &p, "https://e.com/2.png").unwrap();
        assert_eq!((a.status, b.status), (Stored::Saved, Stored::Duplicate));
        assert_eq!(a.file, b.file);
        assert_eq!(
            gallery_files(&lib.paths().images_dir.join("g")),
            vec![a.file],
            "one file, no temp"
        );
    }
}

#[test]
fn fallback_without_hard_links() {
    let d = tempfile::tempdir().unwrap();
    let target = d.path().join("aaaaaaaaaaaa.jpg");
    let eperm = |_: &Path, _: &Path| Err(std::io::Error::from_raw_os_error(1)); // EPERM on Linux and macOS
    assert!(write_stored_new_with(&target, b"one", None, eperm).unwrap(), "moved in");
    assert_eq!(std::fs::read(&target).unwrap(), b"one");
    assert!(
        !write_stored_new_with(&target, b"two", None, eperm).unwrap(),
        "already there"
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"one");
    assert_eq!(gallery_files(d.path()), vec!["aaaaaaaaaaaa.jpg"], "no temp left");
    // any other link error is an error, and still leaves no temp
    let eio = |_: &Path, _: &Path| Err(std::io::Error::from_raw_os_error(5));
    assert!(write_stored_new_with(&d.path().join("bbbbbbbbbbbb.jpg"), b"x", None, eio).is_err());
    assert_eq!(gallery_files(d.path()), vec!["aaaaaaaaaaaa.jpg"]);
}

#[test]
fn was_names_existing_picture() {
    let d = tempfile::tempdir().unwrap();
    let lib = open(&data(d.path(), None), None);
    let dir = lib.paths().images_dir.join("g");
    std::fs::create_dir_all(&dir).unwrap();
    let old = "a9993e364706.jpg"; // the bytes "abc" before they were converted
    let meta = json!({ "sources": [], "files": [
        { "file": "dddddddddddd.webp", "offset": 0, "via": "img", "width": 7, "height": 8, "bytes": 99, "was": [old] }] });
    write_stored(&dir.join("gallery.json"), meta.to_string().as_bytes(), None).unwrap();
    // the converted picture is gone: stored as new
    let s = store_picture(&lib, "g", &prepared(b"abc", "image/jpeg"), "https://e.com/1.jpg").unwrap();
    assert_eq!((s.status, s.file.as_str()), (Stored::Saved, old));
    std::fs::remove_file(dir.join(old)).unwrap();
    std::fs::write(dir.join("dddddddddddd.webp"), b"webp").unwrap();
    let s = store_picture(&lib, "g", &prepared(b"abc", "image/jpeg"), "https://e.com/1.jpg").unwrap();
    assert_eq!(s.status, Stored::Duplicate);
    assert_eq!(
        (s.file.as_str(), s.bytes, s.width, s.height),
        ("dddddddddddd.webp", 99, Some(7), Some(8))
    );
    assert!(!dir.join(old).exists(), "nothing written");
}

#[test]
fn video_streams_into_gallery() {
    for k in [None, Some(K1)] {
        let d = tempfile::tempdir().unwrap();
        let lib = open(&data(d.path(), k), k);
        let whole: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let piece = d.path().join("piece");
        write_stored(&piece, &whole, key(k).as_ref()).unwrap();
        LARGEST_VIDEO_READ.store(0, Ordering::Relaxed);
        let s = store_video(&lib, "g", &piece, ".mp4", 3_000_000).unwrap();
        let read = LARGEST_VIDEO_READ.load(Ordering::Relaxed);
        assert!(read > 0 && read <= 70_000, "read in chunks, largest {read}");
        assert_eq!(s.file, format!("{}.mp4", content_id(&whole, key(k).as_ref())));
        assert_eq!(
            (s.status, s.bytes, s.width, s.height),
            (Stored::Saved, 3_000_000, None, None)
        );
        assert!(!piece.exists(), "moved in");
        let stored = lib.paths().images_dir.join("g").join(&s.file);
        assert_eq!(is_sealed(&std::fs::read(&stored).unwrap()), k.is_some());
        assert_eq!(read_stored(&stored, key(k).as_ref()).unwrap(), whole);
        // the same video again: a duplicate, and its piece still goes
        write_stored(&piece, &whole, key(k).as_ref()).unwrap();
        let again = store_video(&lib, "g", &piece, ".mp4", 3_000_000).unwrap();
        assert_eq!((again.status, again.file), (Stored::Duplicate, s.file));
        assert!(!piece.exists());
    }
}

#[test]
fn set_aside_records_times_and_hides_pictures() {
    for k in [None, Some(K1)] {
        let d = tempfile::tempdir().unwrap();
        let data = data(d.path(), k);
        let lib = open(&data, k);
        let a = store_picture(&lib, "g", &prepared(b"one", "image/jpeg"), "https://e.com/1.jpg").unwrap();
        let b = store_picture(&lib, "g", &prepared(b"two", "image/jpeg"), "https://e.com/2.jpg").unwrap();
        let c = store_picture(&lib, "g", &prepared(b"three", "image/jpeg"), "https://e.com/3.jpg").unwrap();
        let dir = lib.paths().images_dir.join("g");
        // a hand-edited record: entries that aren't times go
        let junk = json!({ "gone.jpg": "yesterday", "neg.jpg": -5 });
        write_stored(&dir.join("deleted.json"), junk.to_string().as_bytes(), key(k).as_ref()).unwrap();
        set_aside(&lib, "g", &a.file).unwrap();
        assert!(dir.join(format!("{}.deleted", a.file)).exists() && !dir.join(&a.file).exists());
        let rec: Value =
            serde_json::from_slice(&read_stored(&dir.join("deleted.json"), key(k).as_ref()).unwrap()).unwrap();
        let ms = rec[&a.file].as_u64().unwrap();
        assert_eq!(rec.as_object().unwrap().len(), 1, "{rec}");
        let raw = String::from_utf8(read_stored(&dir.join("deleted.json"), key(k).as_ref()).unwrap()).unwrap();
        assert_eq!(raw, format!("{{\"{}\":{ms}}}", a.file), "compact, as JSON.stringify");
        assert!(
            matches!(set_aside(&lib, "g", &a.file), Err(LibraryError::Io(_))),
            "not there any more"
        );
        set_aside(&lib, "g", &b.file).unwrap();
        let rec: Value =
            serde_json::from_slice(&read_stored(&dir.join("deleted.json"), key(k).as_ref()).unwrap()).unwrap();
        assert_eq!(rec[&a.file].as_u64(), Some(ms), "{rec}");
        assert!(rec[&b.file].as_u64().unwrap() >= ms);
        assert_eq!(rec.as_object().unwrap().len(), 2);
        let files: Vec<String> = read_gallery(lib.paths(), key(k).as_ref(), "g")
            .unwrap()
            .into_iter()
            .map(|p| p.file)
            .collect();
        assert_eq!(
            files,
            std::slice::from_ref(&c.file),
            "neither set-aside picture is listed"
        );
    }
}

#[test]
fn set_aside_leaves_an_unreadable_record() {
    let d = tempfile::tempdir().unwrap();
    let lib = open(&data(d.path(), None), None);
    let a = store_picture(&lib, "g", &prepared(b"one", "image/jpeg"), "https://e.com/1.jpg").unwrap();
    let dir = lib.paths().images_dir.join("g");
    std::fs::create_dir(dir.join("deleted.json")).unwrap(); // a folder in its place
    set_aside(&lib, "g", &a.file).unwrap();
    assert!(
        dir.join(format!("{}.deleted", a.file)).exists(),
        "the rename still counts"
    );
    assert!(dir.join("deleted.json").is_dir());
}

#[test]
fn unplugged_never_recreated() {
    let d = tempfile::tempdir().unwrap();
    let dir = data(d.path(), None);
    let custom = d.path().join("drive/galleries");
    std::fs::create_dir_all(&custom).unwrap();
    let at = custom.to_str().unwrap().to_string();
    let env = move |k: &str| (k == "MEZZOTINT_IMAGES_DIR").then(|| at.clone());
    let lib = OpenLibrary::open(dir.clone(), &env, None).unwrap();
    assert_eq!(lib.paths().images_dir, custom);
    std::fs::remove_dir(&custom).unwrap(); // unplugged after it was opened
    let unplugged = |e: &LibraryError| matches!(e, LibraryError::Unplugged(p) if *p == custom);
    assert!(unplugged(&lib.paths().mkdir_in_library(&custom.join("g")).unwrap_err()));
    assert!(unplugged(
        &update_meta(lib.paths(), None, "g", update_from(&json!({ "title": "x" }))).unwrap_err()
    ));
    let err = store_picture(&lib, "g", &prepared(b"abc", "image/jpeg"), "https://e.com/1.jpg").unwrap_err();
    assert!(matches!(err, StoreError::Library(ref e) if unplugged(e)), "{err:?}");
    assert!(!custom.exists(), "never made again");
    // the default folder is simply made
    let d = tempfile::tempdir().unwrap();
    let data = data(d.path(), None);
    let lib = locate(&data, None);
    std::fs::remove_dir(data.join("images")).unwrap();
    lib.mkdir_in_library(&data.join("images/g")).unwrap();
    assert!(data.join("images/g").is_dir());
}

fn gallery_with(lib: &OpenLibrary, name: &str, meta: &Value) {
    let dir = lib.paths().images_dir.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    write_stored(
        &dir.join("gallery.json"),
        meta.to_string().as_bytes(),
        lib_key(lib).as_ref(),
    )
    .unwrap();
}

fn lib_key(lib: &OpenLibrary) -> Option<Key> {
    (lib.key_state() == mezzotint_core::key::KeyState::Ok).then(|| key(Some(K1)).unwrap())
}

#[test]
fn naming_rules() {
    let d = tempfile::tempdir().unwrap();
    let lib = open(&data(d.path(), None), None);
    let none = |_: &str| false;
    gallery_with(
        &lib,
        "old",
        &json!({ "sources": [{ "url": "https://e.com/gallery/7" }], "files": [] }),
    );
    let name =
        |title, from, url, taken: &dyn Fn(&str) -> bool| new_gallery_name(&lib, title, from, url, taken).unwrap();
    // the same gallery at its other address
    assert_eq!(
        name(Some("Anything"), "e-com-x", "https://e.com/pictures/7?gid=1", &none),
        "old"
    );
    // a folder named from the address
    std::fs::create_dir(lib.paths().images_dir.join("e-com-g-9")).unwrap();
    assert_eq!(
        name(Some("Title"), "e-com-g-9", "https://e.com/g/9", &none),
        "e-com-g-9"
    );
    assert_eq!(
        name(Some("My Gallery!"), "e-com-a", "https://e.com/a", &none),
        "my-gallery"
    );
    std::fs::create_dir(lib.paths().images_dir.join("my-gallery")).unwrap();
    assert_eq!(
        name(Some("My Gallery!"), "e-com-a", "https://e.com/a", &none),
        "my-gallery-2"
    );
    let claims_2 = |n: &str| n == "my-gallery-2";
    assert_eq!(
        name(Some("My Gallery!"), "e-com-a", "https://e.com/a", &claims_2),
        "my-gallery-3"
    );
    assert_eq!(
        name(Some("写真"), "e-com-a", "https://e.com/a", &none),
        "e-com-a",
        "nothing left of the title"
    );
    assert_eq!(name(None, "e-com-a", "https://e.com/a", &none), "e-com-a");

    let d = tempfile::tempdir().unwrap();
    let lib = open(&data(d.path(), Some(K1)), Some(K1));
    let id = new_gallery_name(&lib, Some("My Gallery!"), "e-com-a", "https://e.com/a", &none).unwrap();
    assert_eq!(id.len(), 10);
    assert!(id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()), "{id}");
    assert_eq!(
        gallery_files(&lib.paths().images_dir),
        Vec::<String>::new(),
        "naming makes no folder"
    );
    // a keyed gallery with the source still wins
    gallery_with(
        &lib,
        "abcdefghij",
        &json!({ "sources": [{ "url": "https://e.com/a" }], "files": [] }),
    );
    assert_eq!(
        new_gallery_name(&lib, Some("x"), "e-com-a", "https://e.com/a", &none).unwrap(),
        "abcdefghij"
    );
}

#[test]
fn picture_from_finds_other_gallery() {
    let d = tempfile::tempdir().unwrap();
    let lib = open(&data(d.path(), None), None);
    let a = store_picture(&lib, "a", &prepared(b"abc", "image/jpeg"), "https://e.com/1.jpg").unwrap();
    update_meta(
        lib.paths(),
        None,
        "a",
        MetaUpdate {
            files: vec![file_entry(&FileRecord {
                file: a.file.clone(),
                src: Some("https://e.com/1.jpg".into()),
                ..FileRecord::default()
            })],
            ..MetaUpdate::default()
        },
    )
    .unwrap();
    std::fs::create_dir(lib.paths().images_dir.join("b")).unwrap();
    lib.sync().unwrap();
    assert_eq!(
        lib.picture_from("https://e.com/1.jpg", "b").unwrap(),
        Some(("a".to_string(), a.file))
    );
    assert_eq!(lib.picture_from("https://e.com/1.jpg", "a").unwrap(), None);
    assert_eq!(lib.picture_from("https://e.com/2.jpg", "b").unwrap(), None);
}

#[test]
fn free_bytes_reads_disk() {
    let d = tempfile::tempdir().unwrap();
    let here = free_bytes(d.path()).unwrap();
    assert!(here > 0);
    // a folder not made yet: its nearest parent's disk (allowing for other writers meanwhile)
    let later = free_bytes(&d.path().join("not/yet")).unwrap();
    assert!(later.abs_diff(here) < 64 << 20, "{here} vs {later}");
}
