#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::gallery::*;
use mezzotint_core::key::{Key, KeyState};
use mezzotint_core::paths::{Library, LibraryError};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";

/// The fixture library (tests/fixtures/library-*), plain or sealed with `key`.
fn fixture(key: Option<&str>) -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(if key.is_some() { "keyed" } else { "plain" }, &data);
    (d, data)
}

fn open(data: &Path, key: Option<&Key>) -> Library {
    Library::locate(data.to_path_buf(), &|_| None, key).unwrap()
}

fn picture_json(p: &Picture) -> Value {
    json!({ "file": p.file, "width": p.width, "height": p.height, "bytes": p.bytes, "starred": p.starred,
        "hidden": p.hidden })
}

fn our_view(lib: &Library, key: Option<&Key>) -> (Value, Value) {
    let list = list_galleries(lib, key).unwrap();
    let galleries = list
        .iter()
        .map(|g| {
            json!({ "name": g.name, "title": g.title, "count": g.count, "bytes": g.bytes, "cover": g.cover,
                "updated_at": g.updated_at, "tags": g.tags, "note": g.note, "sources": g.sources })
        })
        .collect();
    let pictures = list
        .iter()
        .map(|g| {
            let pics = read_gallery(lib, key, &g.name).unwrap();
            (g.name.clone(), pics.iter().map(picture_json).collect())
        })
        .collect();
    (Value::Array(galleries), Value::Object(pictures))
}

fn check_listing(key_b64: Option<&str>) {
    let (_d, data) = fixture(key_b64);
    let key = key_b64.map(|k| Key::parse(k).unwrap());
    let lib = open(&data, key.as_ref());
    let ours = our_view(&lib, key.as_ref());
    let label = if key.is_some() { "keyed" } else { "plain" };
    insta::assert_snapshot!(format!("listing@{label}"), serde_json::to_string_pretty(&ours).unwrap());

    // and what the fixture was made to show: the trash and other folders left out, titles, newest first
    let titles: Vec<&str> = ours
        .0
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Beta Gallery", "alpha", "delta", "gamma"]);
    let alpha = &ours.0[1];
    assert_eq!(alpha["count"], 6); // the trashed picture left out, the hidden one counted
    let pics = ours.1[alpha["name"].as_str().unwrap()].as_array().unwrap();
    assert_eq!(pics.iter().filter(|p| p["hidden"] == true).count(), 1);
    assert_eq!(pics.iter().filter(|p| p["starred"] == true).count(), 2);
    assert!(
        pics.iter().all(|p| !p["width"].is_null()),
        "every size known, from gallery.json or the header"
    );
    assert_eq!(pics[0]["file"], alpha["cover"]); // order.json first, and the cover is the first picture
}

#[test]
fn fixture_listing() {
    check_listing(None);
    check_listing(Some(K1));
}

#[test]
fn star_round_trip() {
    for key_b64 in [None, Some(K1)] {
        let (_d, data) = fixture(key_b64);
        let key = key_b64.map(|k| Key::parse(k).unwrap());
        let lib = open(&data, key.as_ref());
        let list = list_galleries(&lib, key.as_ref()).unwrap();
        let gamma = list.iter().find(|g| g.title == "gamma").unwrap();
        let alpha = list.iter().find(|g| g.title == "alpha").unwrap();
        let first = read_gallery(&lib, key.as_ref(), &gamma.name).unwrap()[0].file.clone();
        set_starred(&lib, key.as_ref(), &gamma.name, &first, true).unwrap();
        set_starred(&lib, key.as_ref(), &gamma.name, &first, true).unwrap(); // twice: still one star
        let starred = read_gallery(&lib, key.as_ref(), &alpha.name).unwrap();
        let unstar = starred.iter().find(|p| p.starred).unwrap().file.clone();
        set_starred(&lib, key.as_ref(), &alpha.name, &unstar, false).unwrap();
        if key.is_none() {
            let raw = std::fs::read_to_string(data.join("images/gamma/starred.json")).unwrap();
            assert_eq!(raw, format!(r#"["{first}"]"#)); // compact
        }

        // a fresh look at the folder sees both changes
        let again = open(&data, key.as_ref());
        let star = |g: &str, f: &str| {
            read_gallery(&again, key.as_ref(), g)
                .unwrap()
                .into_iter()
                .find(|p| p.file == f)
                .unwrap()
                .starred
        };
        assert!(star(&gamma.name, &first));
        assert!(!star(&alpha.name, &unstar));
    }
}

/// Every file under `dir` with its bytes and modification time.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            out.extend(snapshot(&e.path()));
        } else {
            out.push((
                e.path(),
                std::fs::read(e.path()).unwrap(),
                e.metadata().unwrap().modified().unwrap(),
            ));
        }
    }
    out.sort();
    out
}

#[test]
fn locked_library_is_read_only() {
    let (_d, data) = fixture(Some(K1));
    let good = Key::parse(K1).unwrap();
    let lib = open(&data, Some(&good));
    let alpha = list_galleries(&lib, Some(&good))
        .unwrap()
        .into_iter()
        .find(|g| g.title == "alpha")
        .unwrap();
    let file = read_gallery(&lib, Some(&good), &alpha.name).unwrap()[0].file.clone();
    let before = snapshot(&data);
    let wrong = Key::parse(K2).unwrap();
    for (key, state) in [(Some(&wrong), KeyState::Wrong), (None, KeyState::Missing)] {
        let e = set_starred(&lib, key, &alpha.name, &file, true).unwrap_err();
        assert!(matches!(e, LibraryError::Locked(s) if s == state), "{e:?}");
        assert!(matches!(list_galleries(&lib, key), Err(LibraryError::Locked(_))));
        assert!(matches!(
            read_gallery(&lib, key, &alpha.name),
            Err(LibraryError::Locked(_))
        ));
    }
    assert_eq!(snapshot(&data), before);
}

#[test]
fn bad_names_are_refused() {
    let d = tempfile::tempdir().unwrap();
    let lib = open(d.path(), None);
    std::fs::create_dir_all(d.path().join("images/abc")).unwrap();
    for (g, f) in [
        ("../abc", "0123456789ab.png"),
        ("abc", "../x.png"),
        ("ABC", "0123456789ab.png"),
    ] {
        assert!(matches!(
            set_starred(&lib, None, g, f, true),
            Err(LibraryError::BadName(_))
        ));
    }
    // a gallery that isn't there is never created
    assert!(set_starred(&lib, None, "nope", "0123456789ab.png", true).is_err());
    assert!(!d.path().join("images/nope").exists());
}

#[test]
fn cli_ls_snapshot() {
    let (d, data) = fixture(None);
    let env_file = d.path().join("empty.env");
    std::fs::write(&env_file, "").unwrap();
    let run = |args: &[&str]| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
            .args(args)
            .arg("--data")
            .arg(&data)
            .env_remove("MEZZOTINT_KEY")
            .env_remove("MEZZOTINT_DATA_DIR")
            .env_remove("MEZZOTINT_DATA_DIR")
            .env("MEZZOTINT_ENV_FILE", &env_file)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    insta::assert_snapshot!(run(&["ls"]));
    let show = run(&["show", "Beta Gallery"]);
    assert_eq!(show.lines().count(), 2);
    assert!(show.contains("10x10") && show.contains("11x11"));
}

#[test]
fn star_refuses_an_unreadable_starred_file_and_a_missing_picture() {
    let good = Key::parse(K1).unwrap();
    let other = Key::parse(K2).unwrap();
    let file = "0123456789ab.png";
    // (key the library is opened with, key starred.json was sealed with)
    for (open_key, sealed_with) in [(Some(&good), &other), (None, &good)] {
        let d = tempfile::tempdir().unwrap();
        let gdir = d.path().join("images/abc");
        std::fs::create_dir_all(&gdir).unwrap();
        std::fs::write(gdir.join(file), b"x").unwrap();
        let lib = open(d.path(), open_key);
        mezzotint_core::stored::write_stored(
            &gdir.join("starred.json"),
            br#"["aaaaaaaaaaaa.png"]"#,
            Some(sealed_with),
        )
        .unwrap();
        let before = std::fs::read(gdir.join("starred.json")).unwrap();
        assert!(set_starred(&lib, open_key, "abc", file, true).is_err());
        assert!(set_starred(&lib, open_key, "abc", file, false).is_err());
        assert_eq!(std::fs::read(gdir.join("starred.json")).unwrap(), before);
    }
    // a picture that isn't there: not found, nothing written
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("images/abc")).unwrap();
    let lib = open(d.path(), None);
    let e = set_starred(&lib, None, "abc", file, true).unwrap_err();
    assert!(
        matches!(&e, LibraryError::Io(io) if io.kind() == std::io::ErrorKind::NotFound),
        "{e:?}"
    );
    assert!(!d.path().join("images/abc/starred.json").exists());
}

#[test]
fn generated_names_are_told_apart() {
    // a random 10-character id (a keyed library's folders), a hash
    for n in [
        "eod6s3b9y2",
        "jnt798klk1",
        "0f3a9c2b7d1e4f56",
        "a94a8fe5ccb19ba61c4c0873d391e987982fbbd3",
    ] {
        assert!(is_generated_name(n, false), "{n}");
    }
    // with a key every 10-character id is one, letters only too
    assert!(is_generated_name("ukbyrvhpfs", true));
    // names people give: kept, even 10 letters in a plain library
    for n in [
        "alpha",
        "landscapes",
        "beta-gallery",
        "summer-2024",
        "2024",
        "example-org-g-1234",
        "deadbeef",
    ] {
        assert!(!is_generated_name(n, false), "{n}");
    }
    assert!(!is_generated_name("summer2024-trip", true));
}

#[test]
fn a_title_from_the_address() {
    for (url, title) in [
        (
            "https://www.example.org/albums/summer-holiday/",
            Some("summer holiday (example.org)"),
        ),
        (
            "https://example.org/pics/cat_photo.jpg",
            Some("cat photo (example.org)"),
        ),
        ("https://example.org/g/1234", Some("1234 (example.org)")),
        ("https://example.org/p/0f3a9c2b7d1e4f56", Some("example.org")),
        ("https://example.org/", Some("example.org")),
        ("https://example.org/a%20b", Some("a b (example.org)")),
        ("not an address", None),
    ] {
        assert_eq!(title_from_url(url).as_deref(), title, "{url}");
    }
}

/// A keyed library's gallery whose gallery.json has no title (a download whose title write was lost, or an older
/// version's): what the library shows is never its folder's id.
#[test]
fn an_untitled_gallery_never_shows_its_id() {
    let (_d, data) = fixture(Some(K1));
    let key = Key::parse(K1).unwrap();
    let lib = open(&data, Some(&key));
    let id = "eod6s3b9y2"; // alpha
    let meta = data.join("images").join(id).join("gallery.json");
    let write = |v: Value| {
        mezzotint_core::stored::write_stored(&meta, v.to_string().as_bytes(), Some(&key)).unwrap();
    };
    let title = || {
        let list = list_galleries(&lib, Some(&key)).unwrap();
        list.into_iter().find(|g| g.name == id).unwrap().title
    };
    write(json!({ "sources": [{ "url": "https://example.com/albums/alpha-trip" }], "files": [] }));
    assert_eq!(title(), "alpha trip (example.com)");
    // the one evaluator finds it by that name: search and sort by name read the same title
    let open_lib =
        mezzotint_core::library::OpenLibrary::open(data.clone(), &|_| None, Some(Key::parse(K1).unwrap())).unwrap();
    open_lib.sync().unwrap();
    let q = mezzotint_core::query::parse("trip").unwrap();
    let found = open_lib.galleries_matching(&q, &jiff::ZonedDateTime::now()).unwrap();
    assert!(found.contains(id), "{found:?}");
    drop(open_lib);
    // an id written as the title (an undone Rename, a rebuild of an untitled gallery) is no title either
    write(json!({ "title": id, "sources": [], "files": [] }));
    assert_eq!(title(), UNTITLED);
    write(json!({ "sources": [], "files": [] }));
    assert_eq!(title(), UNTITLED);
    write(json!({ "title": "Alpha", "sources": [], "files": [] }));
    assert_eq!(title(), "Alpha");
}
