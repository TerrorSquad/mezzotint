//! Checking the library: the fixtures are clean, and each kind of damage is found and named with its gallery.
#![allow(clippy::unwrap_used)]

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use stillroom_core::key::{Key, content_id};
use stillroom_core::library::OpenLibrary;
use stillroom_core::stored::write_stored;
use stillroom_core::verify::{Damaged, Problem, Progress};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn no_env(_: &str) -> Option<String> {
    None
}

fn key(name: &str) -> Option<Key> {
    (name == "keyed").then(|| Key::parse(K1).unwrap())
}

fn library(name: &str) -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(name, &data);
    (d, data)
}

fn verify(data: &Path, name: &str) -> Vec<Damaged> {
    let lib = OpenLibrary::open(data.to_path_buf(), &no_env, key(name)).unwrap();
    let p = Progress::default();
    let out = lib.verify(&p).unwrap().unwrap();
    assert_eq!(p.done.load(Ordering::SeqCst), p.total.load(Ordering::SeqCst));
    out
}

/// The pictures at the top of a gallery folder, by name.
fn pictures(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.len() == 16 && n.as_bytes()[12] == b'.')
        .collect();
    out.sort();
    out
}

#[test]
fn verify_clean_fixture() {
    for name in ["plain", "keyed"] {
        let (_d, data) = library(name);
        assert_eq!(verify(&data, name), [], "{name}");
    }
}

#[test]
fn verify_finds_damage() {
    // plain: a picture renamed, a gallery.json cut off
    let (_d, data) = library("plain");
    let alpha = data.join("images/alpha");
    let first = pictures(&alpha)[0].clone();
    let renamed = format!("000000000000{}", &first[12..]);
    std::fs::rename(alpha.join(&first), alpha.join(&renamed)).unwrap();
    let meta = std::fs::read(data.join("images/beta/gallery.json")).unwrap();
    std::fs::write(data.join("images/beta/gallery.json"), &meta[..meta.len() / 2]).unwrap();
    let mut found = verify(&data, "plain");
    found.sort_by(|a, b| a.file.cmp(&b.file));
    assert_eq!(
        found,
        [
            Damaged {
                gallery: Some("alpha".into()),
                file: renamed,
                problem: Problem::WrongName
            },
            Damaged {
                gallery: Some("beta".into()),
                file: "gallery.json".into(),
                problem: Problem::BadJson
            },
        ]
    );

    // keyed: a flipped byte in a sealed picture, a sealed video damaged in its last chunk
    let (_d, data) = library("keyed");
    let k = key("keyed").unwrap();
    let gallery = std::fs::read_dir(data.join("images"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.len() == 10 && !pictures(&data.join("images").join(n)).is_empty())
        .min()
        .unwrap();
    let dir = data.join("images").join(&gallery);
    let picture = pictures(&dir)[0].clone();
    let mut sealed = std::fs::read(dir.join(&picture)).unwrap();
    sealed[50] ^= 1;
    std::fs::write(dir.join(&picture), &sealed).unwrap();
    let video: Vec<u8> = (0..200_000u32).map(|i| u8::try_from(i % 251).unwrap()).collect();
    let vname = format!("{}.mp4", content_id(&video, Some(&k)));
    write_stored(&dir.join(&vname), &video, Some(&k)).unwrap();
    let mut raw = std::fs::read(dir.join(&vname)).unwrap();
    let at = raw.len() - 20;
    raw[at] ^= 1;
    std::fs::write(dir.join(&vname), &raw).unwrap();
    let mut found = verify(&data, "keyed");
    found.sort_by(|a, b| a.file.cmp(&b.file));
    let mut want = vec![
        Damaged {
            gallery: Some(gallery.clone()),
            file: picture,
            problem: Problem::WontOpen,
        },
        Damaged {
            gallery: Some(gallery),
            file: vname,
            problem: Problem::WontOpen,
        },
    ];
    want.sort_by(|a, b| a.file.cmp(&b.file));
    assert_eq!(found, want);
}

#[test]
fn verify_own_files_and_stop() {
    let (_d, data) = library("keyed");
    let own = data.join("stillroom");
    std::fs::create_dir_all(&own).unwrap();
    write_stored(&own.join("prefs.json"), b"{not json", key("keyed").as_ref()).unwrap();
    let found = verify(&data, "keyed");
    assert_eq!(
        found,
        [Damaged {
            gallery: None,
            file: "stillroom/prefs.json".into(),
            problem: Problem::BadJson
        }]
    );
    let lib = OpenLibrary::open(data, &no_env, key("keyed")).unwrap();
    let p = Progress::default();
    p.stop.store(true, Ordering::SeqCst);
    assert_eq!(lib.verify(&p).unwrap(), None, "stopped");
}

/// What a check can't call damage but the owner should hear of: something at the top of the galleries folder the
/// library format doesn't make (a loose file, a link), and a plain file where an encrypted library writes it sealed.
#[test]
fn verify_reports_unknown_and_not_sealed() {
    let (_d, data) = library("keyed");
    std::fs::write(data.join("images/loose.txt"), b"x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(data.join("images/loose.txt"), data.join("images/linked")).unwrap();
    std::fs::create_dir_all(data.join("stillroom")).unwrap();
    std::fs::write(data.join("stillroom/prefs.json"), b"{}").unwrap();
    let g = std::fs::read_dir(data.join("images"))
        .unwrap()
        .flatten()
        .find(|e| e.file_type().unwrap().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .unwrap()
        .file_name()
        .to_string_lossy()
        .into_owned();
    std::fs::write(data.join("images").join(&g).join("note.txt"), b"plain note").unwrap();
    let found = verify(&data, "keyed");
    let has = |file: &str, problem: Problem| found.iter().any(|d| d.file == file && d.problem == problem);
    assert!(has("images/loose.txt", Problem::Unknown), "{found:?}");
    #[cfg(unix)]
    assert!(has("images/linked", Problem::Unknown), "{found:?}");
    assert!(has("stillroom/prefs.json", Problem::NotSealed), "{found:?}");
    assert!(has("note.txt", Problem::NotSealed), "{found:?}");
    // a plain library has nothing to seal
    let (_p, plain) = library("plain");
    assert!(!verify(&plain, "plain").iter().any(|d| d.problem == Problem::NotSealed));
}

/// With the galleries folder moved elsewhere, a loose file in it is named where it really is.
#[test]
fn unknown_under_the_real_galleries_folder() {
    let (d, data) = library("plain");
    let moved = d.path().join("pictures");
    std::fs::rename(data.join("images"), &moved).unwrap();
    std::fs::write(moved.join("loose.txt"), b"x").unwrap();
    let dir = moved.to_str().unwrap().to_string();
    let env = move |k: &str| (k == "STILLROOM_IMAGES_DIR").then(|| dir.clone());
    let lib = OpenLibrary::open(data.clone(), &env, None).unwrap();
    let found = lib.verify(&Progress::default()).unwrap().unwrap();
    let want = format!("{}/loose.txt", moved.display());
    assert!(
        found.iter().any(|f| f.file == want && f.problem == Problem::Unknown),
        "{found:?}"
    );
}
