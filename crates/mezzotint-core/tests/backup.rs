//! Backups (ADR 0016): sealed bytes copied as they are with a sealed manifest, checked after copying, never deleting
//! at the destination; restore only adds galleries, under free names.
#![allow(clippy::unwrap_used, clippy::case_sensitive_file_extension_comparisons)]

use crate::common;

use mezzotint_core::backup::{BackupError, MANIFEST, open_backup};
use mezzotint_core::key::{Key, KeyState};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::sealed::is_sealed;
use mezzotint_core::stored::read_stored;
use mezzotint_core::verify::Progress;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";
/// The test clock: when a gallery is trashed, and a day of it.
const NOW: u64 = 1_800_000_000_000;
const DAY: u64 = 24 * 60 * 60 * 1000;

fn no_env(_: &str) -> Option<String> {
    None
}

fn k(s: &str) -> Key {
    Key::parse(s).unwrap()
}

fn key(name: &str) -> Option<Key> {
    (name == "keyed").then(|| k(K1))
}

/// A fixture library, opened, and an empty backup folder beside it.
fn setup(name: &str) -> (tempfile::TempDir, PathBuf, OpenLibrary, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(name, &data);
    if name == "plain" {
        // a folder whose name isn't a gallery's is fine to back up, but left out to keep the counts plain
        std::fs::remove_dir_all(data.join("images/Not_A_Gallery")).unwrap();
    }
    let lib = OpenLibrary::open(data.clone(), &no_env, key(name)).unwrap();
    let dest = d.path().join("backup");
    std::fs::create_dir(&dest).unwrap();
    (d, data, lib, dest)
}

/// Every file under `dir`, relative, with `/`.
fn files(dir: &Path, base: &Path, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            files(&e.path(), base, out);
        } else {
            out.push(
                e.path()
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}

fn manifest(dest: &Path, key: Option<&Key>) -> BTreeMap<String, Value> {
    let v: Value = serde_json::from_slice(&read_stored(&dest.join(MANIFEST), key).unwrap()).unwrap();
    serde_json::from_value(v["files"].clone()).unwrap()
}

fn backup(lib: &OpenLibrary, dest: &Path) -> mezzotint_core::backup::BackupReport {
    lib.backup(dest, &Progress::default()).unwrap().unwrap()
}

/// The library files a backup holds: the galleries, the trash, key-check, collections.json and the own files, not
/// the caches.
fn library_files(data: &Path) -> Vec<String> {
    let mut all = Vec::new();
    files(data, data, &mut all);
    all.retain(|f| {
        (f.starts_with("images/") || f == "key-check" || f == "collections.json" || f.starts_with("mezzotint/"))
            && !f.starts_with("mezzotint/index.db")
    });
    all.sort();
    all
}

#[test]
fn backup_bytes_equal_stored() {
    for name in ["plain", "keyed"] {
        let (_d, data, lib, dest) = setup(name);
        std::fs::create_dir_all(data.join("mezzotint/partial")).unwrap();
        std::fs::write(data.join("mezzotint/partial/x.part"), b"half").unwrap();
        let report = backup(&lib, &dest);
        let want = library_files(&data);
        let want: Vec<String> = want
            .into_iter()
            .filter(|f| !f.starts_with("mezzotint/partial"))
            .collect();
        assert_eq!(report.copied, want.len(), "{name}");
        assert_eq!(report.checked, report.copied);
        // the id file's copy leaves its folder out (`backup_copy_has_no_folder`)
        for f in want.iter().filter(|f| *f != "mezzotint/library-id.json") {
            assert_eq!(
                std::fs::read(dest.join(f)).unwrap(),
                std::fs::read(data.join(f)).unwrap(),
                "{name}: {f}"
            );
        }
        assert!(!dest.join("mezzotint/partial").exists() && !dest.join("mezzotint/index.db").exists());
        let m = manifest(&dest, key(name).as_ref());
        assert_eq!(m.keys().cloned().collect::<Vec<_>>(), want, "{name}");
        let raw = std::fs::read(dest.join(MANIFEST)).unwrap();
        if name == "keyed" {
            assert!(is_sealed(&raw), "sealed with the key");
            for g in lib.galleries().unwrap() {
                let t = g.title.as_bytes();
                assert!(!raw.windows(t.len()).any(|w| w == t), "no title in clear");
            }
            for f in &want {
                if f.starts_with("images/") {
                    assert!(is_sealed(&std::fs::read(dest.join(f)).unwrap()), "{f} stays sealed");
                }
            }
        }
    }
}

/// Installed plugins and their grants are the owner's choices (ADR 0023): a backup carries both, as stored (sealed
/// in a keyed library), and the backup's copy reads back with the key.
#[test]
fn backup_carries_plugins() {
    for name in ["plain", "keyed"] {
        let (_d, data, lib, dest) = setup(name);
        lib.write_plugin_file("tidy", b"\0asm component").unwrap();
        lib.save_own_json("plugins.json", &serde_json::json!({ "plugins": [{ "id": "tidy" }] }))
            .unwrap();
        backup(&lib, &dest);
        let m = manifest(&dest, key(name).as_ref());
        for f in ["mezzotint/plugins/tidy.wasm", "mezzotint/plugins.json"] {
            assert!(m.contains_key(f), "{name}: {f} in the manifest");
            let copy = std::fs::read(dest.join(f)).unwrap();
            assert_eq!(copy, std::fs::read(data.join(f)).unwrap(), "{name}: {f}");
            assert_eq!(is_sealed(&copy), name == "keyed", "{name}: {f}");
        }
        assert_eq!(
            read_stored(&dest.join("mezzotint/plugins/tidy.wasm"), key(name).as_ref()).unwrap(),
            b"\0asm component"
        );
    }
}

#[test]
fn backup_incremental() {
    let (_d, data, lib, dest) = setup("keyed");
    lib.sync().unwrap();
    let first = backup(&lib, &dest);
    let m1 = manifest(&dest, key("keyed").as_ref());
    let gallery = lib
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.count >= 2)
        .unwrap()
        .name;
    let pics = lib.pictures(&gallery).unwrap();
    let (kept, removed) = (&pics[0].file, &pics[1].file);
    let kept_rel = format!("images/{gallery}/{kept}");
    let removed_rel = format!("images/{gallery}/{removed}");
    let kept_time = std::fs::metadata(dest.join(&kept_rel)).unwrap().modified().unwrap();
    // changed: starred; new: a picture; removed: another picture
    lib.set_starred(&gallery, kept, true).unwrap();
    let k = key("keyed").unwrap();
    let new = b"a new picture's bytes".to_vec();
    let new_name = format!("{}.png", mezzotint_core::key::content_id(&new, Some(&k)));
    mezzotint_core::stored::write_stored(&data.join("images").join(&gallery).join(&new_name), &new, Some(&k)).unwrap();
    std::fs::remove_file(data.join(&removed_rel)).unwrap();
    let second = backup(&lib, &dest);
    assert_eq!(second.copied, 2, "starred.json and the new picture: {second:?}");
    assert_eq!(second.unchanged, first.copied - 1, "all but the removed one");
    assert_eq!(
        std::fs::metadata(dest.join(&kept_rel)).unwrap().modified().unwrap(),
        kept_time,
        "an unchanged file isn't written again"
    );
    let m2 = manifest(&dest, Some(&k));
    assert!(dest.join(&removed_rel).exists(), "nothing deleted at the backup");
    assert_eq!(m2[&removed_rel]["gone"], true);
    assert_eq!(m2[&removed_rel]["sha256"], m1[&removed_rel]["sha256"]);
    assert_eq!(m2[&kept_rel]["gone"], false);
    assert!(m2.contains_key(&format!("images/{gallery}/{new_name}")));
}

#[test]
fn backup_refuses() {
    let (d, data, lib, _) = setup("keyed");
    let inside = data.join("backup-here");
    std::fs::create_dir(&inside).unwrap();
    assert!(matches!(
        lib.backup(&inside, &Progress::default()),
        Err(LibraryError::Backup(BackupError::Overlaps))
    ));
    assert!(matches!(
        lib.backup(d.path(), &Progress::default()),
        Err(LibraryError::Backup(BackupError::Overlaps))
    ));
    // another keyed library's backup: its key-check differs
    let (_o, _, other, other_dest) = setup("keyed");
    std::fs::write(other.paths().data_dir.join("key-check"), k(K2).sealed_check()).unwrap();
    let other = OpenLibrary::open(other.paths().data_dir.clone(), &no_env, Some(k(K2))).unwrap();
    backup(&other, &other_dest);
    assert!(matches!(
        lib.backup(&other_dest, &Progress::default()),
        Err(LibraryError::Backup(BackupError::OtherLibrary))
    ));
    // a plain library and a folder with files but no manifest
    let (_p, _, plain, plain_dest) = setup("plain");
    std::fs::write(plain_dest.join("mine.txt"), b"something of the owner's").unwrap();
    assert!(matches!(
        plain.backup(&plain_dest, &Progress::default()),
        Err(LibraryError::Backup(BackupError::OtherLibrary))
    ));
    assert_eq!(
        std::fs::read_dir(&plain_dest).unwrap().count(),
        1,
        "nothing written there"
    );
    // another plain library's backup: no key-check to tell them apart, the library id does
    let (_q, _, other_plain, _) = setup("plain");
    std::fs::remove_file(plain_dest.join("mine.txt")).unwrap();
    backup(&plain, &plain_dest);
    assert!(matches!(
        other_plain.backup(&plain_dest, &Progress::default()),
        Err(LibraryError::Backup(BackupError::OtherLibrary))
    ));
    backup(&plain, &plain_dest);
}

#[cfg(unix)]
#[test]
fn backup_refuses_links_and_unknown_entries() {
    let (_d, data, lib, dest) = setup("plain");
    std::os::unix::fs::symlink("/etc/hostname", data.join("images/alpha/linked.txt")).unwrap();
    assert!(matches!(
        lib.backup(&dest, &Progress::default()),
        Err(LibraryError::Backup(BackupError::Symlink))
    ));
    std::fs::remove_file(data.join("images/alpha/linked.txt")).unwrap();
    std::fs::write(data.join("images/loose.txt"), b"x").unwrap();
    let Err(LibraryError::Backup(BackupError::Unknown(names))) = lib.backup(&dest, &Progress::default()) else {
        panic!("loose file not refused")
    };
    assert_eq!(names, ["loose.txt"]);
}

/// The library is in use while it backs up: a file gone by its turn is skipped (counted), not a failure, and the
/// next run marks it gone.
#[test]
fn backup_while_the_library_changes() {
    let (_d, data, lib, dest) = setup("plain");
    let mut all = library_files(&data);
    all.retain(|f| f.starts_with("images/") && f.ends_with(".jpg") || f.ends_with(".png"));
    let victim = data.join(&all[0]);
    let p = Progress::default();
    *p.vanish.lock().unwrap() = Some(victim.clone());
    let report = lib.backup(&dest, &p).unwrap().unwrap();
    assert_eq!(report.changed_during, 1);
    assert!(!victim.exists() && !dest.join(&all[0]).exists());
    assert!(!manifest(&dest, None).contains_key(&all[0]));
    assert_eq!(backup(&lib, &dest).changed_during, 0);
}

#[test]
fn backup_detects_damage() {
    let (_d, _data, lib, dest) = setup("keyed");
    backup(&lib, &dest);
    let b = open_backup(&dest, Some(&k(K1))).unwrap();
    assert_eq!(b.check(&Progress::default()).unwrap().unwrap(), Vec::<String>::new());
    let m = manifest(&dest, Some(&k(K1)));
    let victim = m
        .keys()
        .find(|f| f.starts_with("images/") && f.ends_with(".png"))
        .unwrap()
        .clone();
    let mut raw = std::fs::read(dest.join(&victim)).unwrap();
    raw[45] ^= 1;
    std::fs::write(dest.join(&victim), raw).unwrap();
    assert_eq!(b.check(&Progress::default()).unwrap().unwrap(), [victim]);

    // a copy that reads back wrong fails the run and leaves no renamed file
    let (_d, _data, lib, dest) = setup("keyed");
    let p = Progress::default();
    p.flip_read_back.store(true, Ordering::SeqCst);
    assert!(matches!(
        lib.backup(&dest, &p),
        Err(LibraryError::Backup(BackupError::ReadBack))
    ));
    let mut left = Vec::new();
    files(&dest, &dest, &mut left);
    assert_eq!(
        left,
        [MANIFEST],
        "only the (empty) manifest: no copy took a name, no .part stayed"
    );
    assert!(manifest(&dest, Some(&k(K1))).is_empty());
    // and the folder is still ours: the next run carries on
    backup(&lib, &dest);
}

#[test]
fn restore_never_overwrites() {
    for name in ["plain", "keyed"] {
        let (_d, data, lib, dest) = setup(name);
        lib.sync().unwrap();
        backup(&lib, &dest);
        let b = open_backup(&dest, key(name).as_ref()).unwrap();
        let g = b.galleries().into_iter().find(|g| g.count > 0).unwrap();
        let before: Vec<_> = lib.pictures(&g.name).unwrap().into_iter().map(|p| p.file).collect();
        let done = lib
            .restore_backup(&b, std::slice::from_ref(&g.name), &Progress::default())
            .unwrap()
            .galleries;
        let (from, to) = &done[0];
        assert_eq!(from, &g.name);
        assert_ne!(to, &g.name, "{name}: the gallery still there is never replaced");
        if name == "plain" {
            assert_eq!(to, &format!("{}-2", g.name));
        } else {
            assert_eq!(to.len(), 10, "a new id");
        }
        // both open, with the same pictures
        assert_eq!(
            lib.pictures(&g.name)
                .unwrap()
                .into_iter()
                .map(|p| p.file)
                .collect::<Vec<_>>(),
            before
        );
        let mut restored: Vec<_> = lib.pictures(to).unwrap().into_iter().map(|p| p.file).collect();
        let mut want = before.clone();
        restored.sort();
        want.sort();
        assert_eq!(restored, want, "{name}");
        for f in &before {
            assert_eq!(
                lib.picture_bytes(to, f).unwrap(),
                lib.picture_bytes(&g.name, f).unwrap()
            );
        }
        assert!(!data.join("images/.restoring").exists(), "the staging folder goes");
    }
}

#[test]
fn restore_roundtrip() {
    let (_d, data, lib, dest) = setup("keyed");
    lib.sync().unwrap();
    let g = lib.galleries().unwrap().into_iter().find(|g| g.count > 0).unwrap();
    let pictures: Vec<(String, Vec<u8>)> = lib
        .pictures(&g.name)
        .unwrap()
        .into_iter()
        .map(|p| (p.file.clone(), lib.picture_bytes(&g.name, &p.file).unwrap()))
        .collect();
    backup(&lib, &dest);
    // trashed, then purged 30 days later (the test clock)
    let entry = data
        .join("images/.trash")
        .join(lib.trash_gallery(&g.name, NOW).unwrap());
    assert!(entry.is_dir());
    let stop = std::sync::atomic::AtomicBool::new(false);
    lib.purge(NOW + (mezzotint_core::trash::KEEP_DAYS + 1) * DAY, &stop);
    assert!(!entry.exists(), "purged");
    lib.sync().unwrap();
    assert!(lib.galleries().unwrap().iter().all(|x| x.name != g.name));
    let b = open_backup(&dest, Some(&k(K1))).unwrap();
    let listed = b.galleries().into_iter().find(|x| x.name == g.name).unwrap();
    assert_eq!(listed.title, g.title, "its title from the sealed gallery.json");
    let done = lib
        .restore_backup(&b, std::slice::from_ref(&g.name), &Progress::default())
        .unwrap()
        .galleries;
    assert_eq!(done, [(g.name.clone(), g.name.clone())], "its own name, free again");
    let back: Vec<(String, Vec<u8>)> = lib
        .pictures(&g.name)
        .unwrap()
        .into_iter()
        .map(|p| (p.file.clone(), lib.picture_bytes(&g.name, &p.file).unwrap()))
        .collect();
    assert_eq!(back, pictures);
    // a damaged backup restores nothing
    let m = manifest(&dest, Some(&k(K1)));
    let victim = m
        .keys()
        .find(|f| f.starts_with(&format!("images/{}/", g.name)))
        .unwrap()
        .clone();
    let mut raw = std::fs::read(dest.join(&victim)).unwrap();
    raw[41] ^= 1;
    std::fs::write(dest.join(&victim), raw).unwrap();
    let galleries_before = std::fs::read_dir(data.join("images")).unwrap().count();
    assert!(matches!(
        lib.restore_backup(&b, std::slice::from_ref(&g.name), &Progress::default()),
        Err(LibraryError::Backup(BackupError::Damaged))
    ));
    assert_eq!(
        std::fs::read_dir(data.join("images")).unwrap().count(),
        galleries_before
    );
}

#[test]
fn open_backup_wrong_key() {
    let (_d, _data, lib, dest) = setup("keyed");
    backup(&lib, &dest);
    assert!(matches!(
        open_backup(&dest, Some(&k(K2))),
        Err(LibraryError::Locked(KeyState::Wrong))
    ));
    assert!(matches!(
        open_backup(&dest, None),
        Err(LibraryError::Locked(KeyState::Missing))
    ));
    let empty = tempfile::tempdir().unwrap();
    assert!(matches!(
        open_backup(empty.path(), Some(&k(K1))),
        Err(LibraryError::Backup(BackupError::NotABackup))
    ));
    // a plain library's backup with a key
    let (_p, _, plain, plain_dest) = setup("plain");
    backup(&plain, &plain_dest);
    assert!(open_backup(&plain_dest, None).is_ok());
    assert!(open_backup(&plain_dest, Some(&k(K1))).is_err());
}

/// A restore's partial build left by a crash is our own: backup and convert never trip over it, and the next
/// restore removes it (only that folder, never through a link).
#[test]
fn leftover_restoring_folder() {
    let (_d, data, lib, dest) = setup("plain");
    lib.sync().unwrap();
    let leftover = data.join("images/.restoring/123-0");
    std::fs::create_dir_all(&leftover).unwrap();
    std::fs::write(leftover.join("half.png"), b"half a copy").unwrap();
    let report = backup(&lib, &dest);
    assert!(!dest.join("images/.restoring").exists(), "never backed up");
    assert!(report.copied > 0);
    assert_eq!(lib.verify(&Progress::default()).unwrap().unwrap(), []);
    mezzotint_core::convert::check(&data, &no_env, mezzotint_core::convert::Kind::Encrypt, None).unwrap();
    let b = open_backup(&dest, None).unwrap();
    let g = b.galleries().into_iter().find(|g| g.count > 0).unwrap();
    lib.restore_backup(&b, std::slice::from_ref(&g.name), &Progress::default())
        .unwrap();
    assert!(!data.join("images/.restoring").exists(), "removed by the next restore");

    // a link in its place is refused and left alone
    #[cfg(unix)]
    {
        let elsewhere = tempfile::tempdir().unwrap();
        std::fs::write(elsewhere.path().join("keep.txt"), b"not ours").unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), data.join("images/.restoring")).unwrap();
        assert!(matches!(
            lib.restore_backup(&b, std::slice::from_ref(&g.name), &Progress::default()),
            Err(LibraryError::Backup(BackupError::Symlink))
        ));
        assert!(elsewhere.path().join("keep.txt").exists());
        std::fs::remove_file(data.join("images/.restoring")).unwrap();
    }

    // an encryption removes a leftover build before anything is sealed
    std::fs::create_dir_all(&leftover).unwrap();
    std::fs::write(leftover.join("half.png"), b"plain bytes").unwrap();
    let k2 = k(K2);
    mezzotint_core::convert::begin(&data, &no_env, mezzotint_core::convert::Kind::Encrypt, None, &k2).unwrap();
    assert!(!data.join("images/.restoring").exists());
}

/// A damaged library id is reported, not replaced: a new id would make this library's backups look like another's.
#[test]
fn damaged_library_id_reported() {
    let (_d, data, lib, dest) = setup("plain");
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    std::fs::write(
        data.join("mezzotint").join(mezzotint_core::backup::LIBRARY_ID),
        b"\"short\"",
    )
    .unwrap();
    let e = lib.backup(&dest, &Progress::default()).unwrap_err();
    assert!(e.to_string().contains("id file is damaged"), "{e}");
    assert_eq!(
        std::fs::read(data.join("mezzotint").join(mezzotint_core::backup::LIBRARY_ID)).unwrap(),
        b"\"short\"",
        "left as it was"
    );
}

const PASS: &str = "a passphrase I remember";
const FAST: mezzotint_core::passphrase::Params = mezzotint_core::passphrase::Params { m_kib: 64, t: 1, p: 1 };

/// The keyed fixture with a passphrase set, backed up.
fn backed_up_with_passphrase() -> (tempfile::TempDir, PathBuf, OpenLibrary, PathBuf) {
    let (d, data, lib, dest) = setup("keyed");
    lib.sync().unwrap();
    mezzotint_core::passphrase::set(&data, &k(K1), PASS, FAST).unwrap();
    backup(&lib, &dest);
    (d, data, lib, dest)
}

/// The passphrase's wrap goes into a backup as stored (ADR 0016, amended 2026-12-22), and the backup's folder opens
/// with the passphrase alone.
#[test]
fn backup_carries_passphrase() {
    let (_d, data, _lib, dest) = backed_up_with_passphrase();
    assert_eq!(
        std::fs::read(dest.join("mezzotint/passphrase.json")).unwrap(),
        std::fs::read(data.join("mezzotint/passphrase.json")).unwrap()
    );
    assert!(manifest(&dest, Some(&k(K1))).contains_key("mezzotint/passphrase.json"));
    let key = mezzotint_core::passphrase::unlock(&dest, PASS).unwrap();
    assert_eq!(key.content(), k(K1).content());
}

/// A backup's check reads the wrap within its bounds: one the library held damaged is reported, though its digest
/// matches what was copied.
#[test]
fn backup_check_reads_passphrase() {
    let (_d, data, lib, dest) = backed_up_with_passphrase();
    let b = open_backup(&dest, Some(&k(K1))).unwrap();
    assert_eq!(b.check(&Progress::default()).unwrap().unwrap(), Vec::<String>::new());
    let mut v: Value = serde_json::from_slice(&std::fs::read(data.join("mezzotint/passphrase.json")).unwrap()).unwrap();
    v["m"] = 2_000_000_000u32.into();
    std::fs::write(data.join("mezzotint/passphrase.json"), serde_json::to_vec(&v).unwrap()).unwrap();
    backup(&lib, &dest);
    let b = open_backup(&dest, Some(&k(K1))).unwrap();
    assert_eq!(
        b.check(&Progress::default()).unwrap().unwrap(),
        ["mezzotint/passphrase.json"]
    );
}

/// Galleries restored into a fresh folder of the same library bring the passphrase's wrap with them: it opens with
/// the passphrase alone, no key anywhere.
#[test]
fn restore_opens_with_passphrase_only() {
    let (d, _data, old, dest) = backed_up_with_passphrase();
    // a fresh folder of the same library: its key-check, nothing else of the old one (the fixture's galleries go)
    let fresh = d.path().join("fresh");
    common::fixture_library("keyed", &fresh);
    std::fs::remove_dir_all(fresh.join("images")).unwrap();
    std::fs::create_dir(fresh.join("images")).unwrap();
    assert!(!fresh.join("mezzotint/passphrase.json").exists());
    let lib = OpenLibrary::open(fresh.clone(), &no_env, Some(k(K1))).unwrap();
    let b = open_backup(&dest, Some(&k(K1))).unwrap();
    let g = b.galleries().into_iter().find(|g| g.count > 0).unwrap();
    let done = lib
        .restore_backup(&b, std::slice::from_ref(&g.name), &Progress::default())
        .unwrap();
    assert!(done.error.is_none(), "{:?}", done.error);
    drop(lib);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(fresh.join("mezzotint/passphrase.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let key = mezzotint_core::passphrase::unlock(&fresh, PASS).unwrap();
    let lib = OpenLibrary::open(fresh, &no_env, Some(key)).unwrap();
    lib.sync().unwrap();
    let back = lib.pictures(&done.galleries[0].1).unwrap();
    assert_eq!(back.len(), old.pictures(&g.name).unwrap().len());
}

/// A passphrase the library already has is never replaced by the backup's, nor one it dropped since brought back.
#[test]
fn restore_keeps_existing_passphrase() {
    let (_d, data, lib, dest) = backed_up_with_passphrase();
    mezzotint_core::passphrase::set(&data, &k(K1), "the passphrase I use now", FAST).unwrap();
    let now = std::fs::read(data.join("mezzotint/passphrase.json")).unwrap();
    let b = open_backup(&dest, Some(&k(K1))).unwrap();
    let g = b.galleries().into_iter().find(|g| g.count > 0).unwrap();
    lib.restore_backup(&b, std::slice::from_ref(&g.name), &Progress::default())
        .unwrap();
    assert_eq!(std::fs::read(data.join("mezzotint/passphrase.json")).unwrap(), now);

    // removed, then backed up: the backup's copy is `gone`, and a restore leaves the library without one
    mezzotint_core::passphrase::remove(&data.join("mezzotint")).unwrap();
    backup(&lib, &dest);
    assert!(
        dest.join("mezzotint/passphrase.json").exists(),
        "never deleted at the destination"
    );
    let b = open_backup(&dest, Some(&k(K1))).unwrap();
    lib.restore_backup(&b, std::slice::from_ref(&g.name), &Progress::default())
        .unwrap();
    assert!(!data.join("mezzotint/passphrase.json").exists());
}

/// A restore that fails on its second gallery still answers with the first, already back (to report and undo).
#[test]
fn restore_failing_partway_reports_what_came_back() {
    let (_d, data, lib, dest) = setup("plain");
    lib.sync().unwrap();
    backup(&lib, &dest);
    let b = open_backup(&dest, None).unwrap();
    let mut names: Vec<String> = b
        .galleries()
        .into_iter()
        .filter(|g| g.count > 0)
        .map(|g| g.name)
        .collect();
    names.sort();
    assert!(names.len() >= 2, "{names:?}");
    let names = &names[..2];
    // the second gallery's pictures are damaged on the backup drive
    let m = manifest(&dest, None);
    let victim = m
        .keys()
        .find(|f| f.starts_with(&format!("images/{}/", names[1])) && !f.ends_with(".json"))
        .unwrap()
        .clone();
    let mut raw = std::fs::read(dest.join(&victim)).unwrap();
    raw[0] ^= 1;
    std::fs::write(dest.join(&victim), raw).unwrap();
    let got = lib.restore_backup(&b, names, &Progress::default()).unwrap();
    assert_eq!(got.galleries.len(), 1);
    assert_eq!(got.galleries[0].0, names[0]);
    assert!(matches!(got.error, Some(LibraryError::Backup(BackupError::Damaged))));
    assert!(
        data.join("images").join(&got.galleries[0].1).is_dir(),
        "the first stays, to undo"
    );
}

/// The id belongs to its folder: a copy (or a move) reads as having no id of its own until it makes one, remembers
/// the folder's earlier id, and still backs up into the backup it had.
#[cfg(unix)]
#[test]
fn library_id_tied_to_its_folder() {
    use mezzotint_core::backup::{earlier_library_ids, library_id_made, read_library_id};
    let (d, data, lib, dest) = setup("plain");
    backup(&lib, &dest);
    let id = read_library_id(&data).unwrap().unwrap();
    drop(lib);
    let moved = d.path().join("moved");
    std::fs::rename(&data, &moved).unwrap();
    assert_eq!(read_library_id(&moved).unwrap(), None, "made for another folder");
    assert_eq!(earlier_library_ids(&moved), std::slice::from_ref(&id));
    let new = library_id_made(&moved).unwrap();
    assert_ne!(new, id);
    assert_eq!(read_library_id(&moved).unwrap().as_deref(), Some(new.as_str()));
    assert_eq!(earlier_library_ids(&moved), [id]);
    let lib = OpenLibrary::open(moved, &no_env, None).unwrap();
    backup(&lib, &dest);
}

/// A merge leaves no `images/.staging` behind, and one left by a crash is never backed up, verified or converted:
/// Back up, Verify and Encrypt all work after a merge, and an encryption clears it first.
#[test]
fn merge_then_backup_verify_and_encrypt() {
    use mezzotint_core::edits::Edit;
    let (_d, data, lib, dest) = setup("plain");
    lib.sync().unwrap();
    let mut names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    names.sort();
    let edit = Edit::Merge {
        from: names[0].clone(),
        into: names[1].clone(),
    };
    lib.apply(&edit, NOW).unwrap();
    assert!(!data.join("images/.staging").exists(), "nothing staged is left");
    assert!(backup(&lib, &dest).copied > 0);

    let leftover = data.join("images/.staging/123-deadbeef");
    std::fs::create_dir_all(&leftover).unwrap();
    std::fs::write(leftover.join("aaaaaaaaaaaa.png"), b"a staged link").unwrap();
    backup(&lib, &dest);
    assert!(!dest.join("images/.staging").exists(), "never backed up");
    assert_eq!(lib.verify(&Progress::default()).unwrap().unwrap(), []);
    mezzotint_core::convert::check(&data, &no_env, mezzotint_core::convert::Kind::Encrypt, None).unwrap();
    drop(lib);
    let k2 = k(K2);
    mezzotint_core::convert::begin(&data, &no_env, mezzotint_core::convert::Kind::Encrypt, None, &k2).unwrap();
    assert!(
        !data.join("images/.staging").exists(),
        "cleared before anything is sealed"
    );
}

fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    b.iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

fn id_path(data: &Path) -> PathBuf {
    data.join("mezzotint").join(mezzotint_core::backup::LIBRARY_ID)
}

fn id_json(data: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(id_path(data)).unwrap()).unwrap()
}

/// The folder digest every `library-id.json` held before ADR 0019: the real path's SHA-256, unsalted, 16 bytes.
fn unsalted(data: &Path) -> String {
    use sha2::Digest;
    let real = std::fs::canonicalize(data).unwrap();
    hex(&sha2::Sha256::digest(real.to_string_lossy().as_bytes())[..16])
}

/// ADR 0019's digest: salted with the library's own id.
fn salted(data: &Path, id: &str) -> String {
    use sha2::Digest;
    let real = std::fs::canonicalize(data).unwrap();
    let mut sha = sha2::Sha256::new();
    sha.update(mezzotint_core::backup::FOLDER_LABEL);
    sha.update(id.as_bytes());
    sha.update(b"\0");
    sha.update(real.to_string_lossy().as_bytes());
    hex(&sha.finalize()[..16])
}

/// Writes `library-id.json` exactly as Mezzotint wrote it before ADR 0019 (`{"id","folder","was"}`, compact, the
/// unsalted digest of `folder_for`'s real path).
fn write_old_id(data: &Path, folder_for: &Path, id: &str, was: &[&str]) {
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    let was: Vec<String> = was.iter().map(|w| format!("\"{w}\"")).collect();
    std::fs::write(
        id_path(data),
        format!(
            "{{\"id\":\"{id}\",\"folder\":\"{}\",\"was\":[{}]}}",
            unsalted(folder_for),
            was.join(",")
        ),
    )
    .unwrap();
}

const OLD_ID: &str = "0123456789abcdef0123456789abcdef";
const OLDER_ID: &str = "fedcba9876543210fedcba9876543210";

/// The same path in two libraries digests differently: no table of common paths fits every library's file.
#[test]
fn id_digest_salted() {
    use mezzotint_core::backup::library_id_made;
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let first = library_id_made(&data).unwrap();
    let a = id_json(&data)["folder"].as_str().unwrap().to_string();
    assert_eq!(a, salted(&data, &first));
    assert_ne!(a, unsalted(&data));
    std::fs::remove_dir_all(&data).unwrap();
    std::fs::create_dir(&data).unwrap();
    let second = library_id_made(&data).unwrap();
    assert_ne!(first, second);
    assert_ne!(
        id_json(&data)["folder"].as_str().unwrap(),
        a,
        "same path, another library"
    );
}

/// A file written before ADR 0019 (the unsalted digest of this very folder) is still this folder's: the same id, so
/// its keychain entries and backups still name it, and the file is rewritten in place with the salted digest.
#[test]
fn old_digest_upgraded_same_id() {
    use mezzotint_core::backup::{earlier_library_ids, library_id_made, read_library_id};
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    write_old_id(&data, &data, OLD_ID, &[OLDER_ID]);
    assert_eq!(read_library_id(&data).unwrap().as_deref(), Some(OLD_ID));
    let now = id_json(&data);
    assert_eq!(now["id"], OLD_ID);
    assert_eq!(now["folder"].as_str().unwrap(), salted(&data, OLD_ID));
    assert_eq!(now["was"], serde_json::json!([OLDER_ID]), "the earlier ids kept");
    assert_eq!(earlier_library_ids(&data), [OLDER_ID]);
    assert_eq!(library_id_made(&data).unwrap(), OLD_ID);
    // every way in finds the same id, the file untouched once upgraded
    let before = std::fs::read(id_path(&data)).unwrap();
    assert_eq!(read_library_id(&data).unwrap().as_deref(), Some(OLD_ID));
    assert_eq!(std::fs::read(id_path(&data)).unwrap(), before);
    // and an old file asked first for its earlier ids upgrades the same way
    let other = d.path().join("other");
    write_old_id(&other, &other, OLD_ID, &[]);
    assert!(
        earlier_library_ids(&other).is_empty(),
        "its own id isn't an earlier one"
    );
    assert_eq!(id_json(&other)["folder"].as_str().unwrap(), salted(&other, OLD_ID));
}

/// A copy (or a move) still reads as another folder, whether its file was written before ADR 0019 or after: no id
/// of its own until it makes one, the earlier one remembered.
#[cfg(unix)]
#[test]
fn copy_still_gets_new_id() {
    use mezzotint_core::backup::{earlier_library_ids, library_id_made, read_library_id};
    let d = tempfile::tempdir().unwrap();
    let (data, copy) = (d.path().join("data"), d.path().join("copy"));
    std::fs::create_dir(&data).unwrap();
    // the old shape, copied: its digest is the original folder's
    write_old_id(&copy, &data, OLD_ID, &[]);
    assert_eq!(read_library_id(&copy).unwrap(), None);
    assert!(
        id_json(&copy)["folder"].as_str().unwrap() == unsalted(&data),
        "left alone"
    );
    assert_eq!(earlier_library_ids(&copy), [OLD_ID]);
    let new = library_id_made(&copy).unwrap();
    assert_ne!(new, OLD_ID);
    assert_eq!(earlier_library_ids(&copy), [OLD_ID]);
    // the new shape, copied
    let id = library_id_made(&data).unwrap();
    let again = d.path().join("again");
    std::fs::create_dir_all(again.join("mezzotint")).unwrap();
    std::fs::copy(id_path(&data), id_path(&again)).unwrap();
    assert_eq!(read_library_id(&again).unwrap(), None);
    assert_ne!(library_id_made(&again).unwrap(), id);
    assert_eq!(earlier_library_ids(&again), [id]);
}

/// The backup's copy of the id file carries the id and the earlier ones only: the folder digest, salt and all,
/// stays off the drive. The manifest records the copy, and the next run leaves it be.
#[test]
fn backup_copy_has_no_folder() {
    use sha2::Digest;
    for name in ["plain", "keyed"] {
        let (_d, data, lib, dest) = setup(name);
        backup(&lib, &dest);
        let own = id_json(&data);
        assert!(
            own["folder"].as_str().is_some_and(|f| !f.is_empty()),
            "{name}: the library keeps its own"
        );
        let copy: Value = serde_json::from_slice(&std::fs::read(id_path(&dest)).unwrap()).unwrap();
        assert_eq!(copy.get("folder"), None, "{name}: {copy}");
        assert_eq!(copy["id"], own["id"]);
        assert_eq!(copy["was"], own["was"]);
        let raw = std::fs::read(id_path(&dest)).unwrap();
        let entry = &manifest(&dest, key(name).as_ref())["mezzotint/library-id.json"];
        assert_eq!(entry["sha256"].as_str().unwrap(), hex(&sha2::Sha256::digest(&raw)));
        assert_eq!(entry["size"].as_u64().unwrap(), raw.len() as u64);
        let again = backup(&lib, &dest);
        assert_eq!(again.copied, 0, "{name}: nothing copied again");
        let damaged = open_backup(&dest, key(name).as_ref())
            .unwrap()
            .check(&Progress::default())
            .unwrap();
        assert_eq!(damaged, Some(Vec::new()), "{name}");
    }
}

/// A backup made before ADR 0019 (its copy of the id file has the folder digest, the library's file the unsalted
/// one) is still this library's: backing up again goes into it, and replaces the copy with one without a folder.
#[test]
/// An older backup still takes this library: the point is the id, which the upgrade must keep (`claim` also
/// accepts earlier ids, so without the id assert this would pass however the upgrade went).
fn old_backup_keeps_the_id_and_loses_the_digest() {
    let (_d, data, lib, dest) = setup("plain");
    backup(&lib, &dest);
    let id = id_json(&data)["id"].as_str().unwrap().to_string();
    drop(lib);
    // as the library and the backup were before: the unsalted digest in both
    write_old_id(&data, &data, &id, &[]);
    std::fs::copy(id_path(&data), id_path(&dest)).unwrap();
    let mut m: Value = serde_json::from_slice(&std::fs::read(dest.join(MANIFEST)).unwrap()).unwrap();
    let raw = std::fs::read(id_path(&dest)).unwrap();
    {
        use sha2::Digest;
        let e = &mut m["files"]["mezzotint/library-id.json"];
        e["sha256"] = hex(&sha2::Sha256::digest(&raw)).into();
        e["size"] = raw.len().into();
    }
    std::fs::write(dest.join(MANIFEST), serde_json::to_vec(&m).unwrap()).unwrap();
    let lib = OpenLibrary::open(data.clone(), &no_env, None).unwrap();
    let report = backup(&lib, &dest);
    assert_eq!(report.copied, 1, "only the id file");
    assert_eq!(id_json(&data)["id"], id.as_str());
    let copy: Value = serde_json::from_slice(&std::fs::read(id_path(&dest)).unwrap()).unwrap();
    assert_eq!(copy.get("folder"), None);
    assert_eq!(copy["id"], id.as_str());
}

/// Neither the id file nor its backup copy holds the data folder's path, or its unsalted digest.
#[test]
fn id_file_never_holds_path() {
    let (_d, data, lib, dest) = setup("plain");
    backup(&lib, &dest);
    let real = std::fs::canonicalize(&data).unwrap().to_string_lossy().into_owned();
    for f in [id_path(&data), id_path(&dest)] {
        let text = String::from_utf8(std::fs::read(&f).unwrap()).unwrap();
        for needle in [real.as_str(), &data.to_string_lossy(), "data", &unsalted(&data)] {
            assert!(!text.contains(needle), "{}: {needle} in {text}", f.display());
        }
    }
}
