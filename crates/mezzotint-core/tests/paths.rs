#![allow(clippy::unwrap_used)]
use mezzotint_core::key::{Key, KeyState};
use mezzotint_core::paths::*;
use mezzotint_core::sealed::seal;
use std::collections::HashMap;
use std::path::Path;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";

fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
    let m: HashMap<String, String> = pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
    move |k| m.get(k).cloned()
}

#[test]
fn data_dir_prefers_mezzotint_data_dir() {
    let both = [("DATA_DIR", "/a"), ("MEZZOTINT_DATA_DIR", "/b")];
    assert_eq!(data_dir_from_env(&env(&both)).unwrap().to_str(), Some("/b"));
    // an empty one is unset
    assert_eq!(
        data_dir_from_env(&env(&[("DATA_DIR", "/a"), ("MEZZOTINT_DATA_DIR", "")]))
            .unwrap()
            .to_str(),
        Some("/a")
    );
    assert!(data_dir_from_env(&env(&[])).is_none());
}

#[test]
fn defaults_create_nothing() {
    let d = tempfile::tempdir().unwrap();
    let lib = Library::locate(d.path().to_path_buf(), &env(&[]), None).unwrap();
    assert_eq!(lib.images_dir, d.path().join("images"));
    assert_eq!(lib.thumbs_dir, d.path().join("thumbs"));
    assert_eq!(lib.own_dir, d.path().join("mezzotint"));
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
}

#[test]
fn env_images_dir_wins_and_thumbs_dir_is_honoured() {
    let d = tempfile::tempdir().unwrap();
    let pics = tempfile::tempdir().unwrap();
    let e = env(&[("IMAGES_DIR", pics.path().to_str().unwrap()), ("THUMBS_DIR", "/t")]);
    let lib = Library::locate(d.path().to_path_buf(), &e, None).unwrap();
    assert_eq!(lib.images_dir, pics.path());
    assert_eq!(lib.thumbs_dir.to_str(), Some("/t"));
    // the MEZZOTINT_ names win over the plain ones
    let ours = tempfile::tempdir().unwrap();
    let e = env(&[
        ("IMAGES_DIR", pics.path().to_str().unwrap()),
        ("MEZZOTINT_IMAGES_DIR", ours.path().to_str().unwrap()),
        ("THUMBS_DIR", "/t"),
        ("MEZZOTINT_THUMBS_DIR", "/u"),
    ]);
    let lib = Library::locate(d.path().to_path_buf(), &e, None).unwrap();
    assert_eq!(lib.images_dir, ours.path());
    assert_eq!(lib.thumbs_dir.to_str(), Some("/u"));
}

#[test]
fn missing_images_dir_is_not_created() {
    let d = tempfile::tempdir().unwrap();
    let gone = d.path().join("unplugged");
    let e = env(&[("IMAGES_DIR", gone.to_str().unwrap())]);
    assert!(matches!(Library::locate(d.path().to_path_buf(), &e, None), Err(LibraryError::Unplugged(p)) if p == gone));
    assert!(!gone.exists());
}

#[test]
fn missing_data_dir_is_an_error_and_not_created() {
    let d = tempfile::tempdir().unwrap();
    let gone = d.path().join("typo");
    assert!(matches!(Library::locate(gone.clone(), &env(&[]), None), Err(LibraryError::NotFound(p)) if p == gone));
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mezzotint-cli"))
        .args(["ls", "--data", gone.to_str().unwrap()])
        .env_remove("MEZZOTINT_KEY")
        .env_remove("MEZZOTINT_ENV_FILE")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no library"));
    assert!(!gone.exists());
}

#[test]
fn locked_library_is_reported() {
    let d = tempfile::tempdir().unwrap();
    let (k1, k2) = (Key::parse(K1).unwrap(), Key::parse(K2).unwrap());
    std::fs::write(
        d.path().join("key-check"),
        seal(mezzotint_core::key::CHECK_TEXT, k1.content()),
    )
    .unwrap();
    let at = |key| Library::locate(d.path().to_path_buf(), &env(&[]), key);
    assert!(matches!(at(None), Err(LibraryError::Locked(KeyState::Missing))));
    assert!(matches!(at(Some(&k2)), Err(LibraryError::Locked(KeyState::Wrong))));
    assert!(at(Some(&k1)).is_ok());
}

#[test]
fn why_missing_moved_unless_drive_gone() {
    let none = |_: &Path| false;
    let all = |_: &Path| true;
    // not under a removable-drive mount: moved, whatever exists
    assert_eq!(why_missing(Path::new("/home/a/Pictures/M"), &none), Missing::Moved);
    for (path, mount) in [
        ("/media/a/Disk/M", "/media/a/Disk"),
        ("/run/media/a/Disk/M", "/run/media/a/Disk"),
        ("/Volumes/Disk/M", "/Volumes/Disk"),
        ("/mnt/disk/M", "/mnt/disk"),
    ] {
        let only_mount_gone = |p: &Path| p != Path::new(mount);
        assert_eq!(
            why_missing(Path::new(path), &only_mount_gone),
            Missing::Unplugged,
            "{path}"
        );
        assert_eq!(why_missing(Path::new(path), &all), Missing::Moved, "{path}");
    }
    // a library at a drive's top is the drive's; the folder above a mount point is no drive
    assert_eq!(why_missing(Path::new("/media/a/Disk"), &none), Missing::Unplugged);
    assert_eq!(why_missing(Path::new("/media/a"), &none), Missing::Moved);
    assert_eq!(why_missing(Path::new("/mnt"), &none), Missing::Moved);
}
