//! Start over (ADR 0028): what the plan lists, what goes and what stays, the refusals, links, crashes at every step
//! and disk faults (a clear error, a rerun or the next open finishes, nothing outside the plan removed), and the
//! fixture libraries starting over and opening again.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::fsio::{Fault, Faults, Op};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::{Library, LibraryError, forget_data_dir, remember_data_dir, remembered_data_dir};
use mezzotint_core::start_over::{
    CUT_PREFIX, KEY_LOST, Options, Plan, StartOverError, Why, carry_out, finish_interrupted, plan, plan_key_lost,
    plan_while_open,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const NOW: u64 = 1_800_000_000_000;

fn no_env(_: &str) -> Option<String> {
    None
}

fn key(k: Option<&str>) -> Option<Key> {
    k.map(|k| Key::parse(k).unwrap())
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// A plain library by hand: two galleries, a stray folder and file in `images/`, thumbnails, Mezzotint's own files
/// (an index made by opening it, prefs, a job, the owner's site definition), and the files Mezzotint only reads.
fn library() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    for g in ["cats", "dogs"] {
        write(
            &data.join(format!("images/{g}/gallery.json")),
            br#"{"title":"x","files":[]}"#,
        );
        write(&data.join(format!("images/{g}/0123456789ab.png")), b"picture");
        write(&data.join(format!("thumbs/{g}/0123456789ab.webp")), b"thumb");
        write(&data.join(format!("thumbs/{g}/0123456789ab@2x.webp")), b"thumb2");
    }
    write(&data.join("images/broken/gallery.json"), b"not json");
    write(&data.join("images/My Stuff/notes.txt"), b"mine");
    write(&data.join("images/readme.txt"), b"mine");
    write(&data.join("images/.trash/1700000000000-old/gallery.json"), b"{}");
    write(&data.join("thumbs/.DS_Store"), b"junk");
    write(&data.join("collections.json"), b"{}");
    write(&data.join("settings.json"), b"{}");
    write(&data.join("profiles.json"), b"{}");
    write(&data.join("cookies.txt"), b"# cookies");
    write(&data.join("sessions/a.json"), b"{}");
    write(&data.join(".env"), b"MEZZOTINT_KEY=x");
    let lib = OpenLibrary::open(data.clone(), &no_env, None).unwrap();
    lib.sync().unwrap();
    drop(lib);
    write(&data.join("stillroom/prefs.json"), b"{}");
    write(&data.join("stillroom/jobs/abc.json"), b"{}");
    write(&data.join("stillroom/sites/mine.toml"), b"# the owner's");
    mezzotint_core::backup::library_id_made(&data).unwrap();
    (d, data)
}

fn locate(data: &Path, k: Option<&str>) -> Library {
    Library::locate(data.to_path_buf(), &no_env, key(k).as_ref()).unwrap()
}

fn planned(data: &Path, k: Option<&str>, options: Options) -> Plan {
    plan(&locate(data, k), key(k).as_ref(), options).unwrap()
}

fn start_over(data: &Path, k: Option<&str>, options: Options) -> Plan {
    let p = planned(data, k, options);
    carry_out(&p, NOW).unwrap();
    p
}

fn removed(p: &Plan) -> BTreeSet<PathBuf> {
    p.remove.iter().map(|e| e.path.clone()).collect()
}

fn kept(p: &Plan, why: Why) -> BTreeSet<PathBuf> {
    p.keep
        .iter()
        .filter(|k| k.why == why)
        .map(|k| k.entry.path.clone())
        .collect()
}

/// Every file (and link) under `dir`, relative.
fn files(dir: &Path) -> BTreeSet<PathBuf> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeSet<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                walk(base, &p, out);
            } else {
                out.insert(p.strip_prefix(base).unwrap().to_path_buf());
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(dir, dir, &mut out);
    out
}

fn no_cut_left(data: &Path) -> bool {
    std::fs::read_dir(data)
        .unwrap()
        .flatten()
        .all(|e| !e.file_name().to_string_lossy().starts_with(CUT_PREFIX))
}

#[test]
fn plan_lists_only_ours() {
    let (_d, data) = library();
    let p = planned(&data, None, Options::default());
    let own = data.join("stillroom");
    let gone = removed(&p);
    for f in ["index.db", "prefs.json", "jobs", "library-id.json"] {
        assert!(gone.contains(&own.join(f)), "{f}: {gone:?}");
    }
    assert!(gone.contains(&data.join("thumbs")));
    // nothing else: no gallery, nothing Mezzotint only reads
    assert!(
        gone.iter().all(|p| p.starts_with(&own) || p == &data.join("thumbs")),
        "{gone:?}"
    );
    let theirs = kept(&p, Why::NotOurs);
    for f in ["settings.json", "profiles.json", "cookies.txt", "sessions", ".env"] {
        assert!(theirs.contains(&data.join(f)), "{f}: {theirs:?}");
    }
    assert!(p.bytes > 0 && p.bytes == p.remove.iter().map(|e| e.bytes).sum::<u64>());
    assert!(p.refused.is_empty(), "{:?}", p.refused);
    // plain: no key to forget, whatever is ticked
    assert!(!p.forgets_key());
    // reading changed nothing
    assert!(own.join("prefs.json").is_file());

    let before = files(&data);
    carry_out(&p, NOW).unwrap();
    let after = files(&data);
    let lost: Vec<_> = before.difference(&after).collect();
    assert!(
        lost.iter()
            .all(|f| f.starts_with("stillroom") || f.starts_with("thumbs")),
        "{lost:?}"
    );
    assert!(no_cut_left(&data));
}

#[test]
fn galleries_kept_by_default() {
    let (_d, data) = library();
    let images_before = files(&data.join("images"));
    let p = start_over(&data, None, Options::default());
    let galleries = kept(&p, Why::Galleries);
    assert!(galleries.contains(&data.join("images")) && galleries.contains(&data.join("collections.json")));
    assert_eq!(
        files(&data.join("images")),
        images_before,
        "every picture, the trash, the strays"
    );
    assert!(data.join("collections.json").is_file());
    // Mezzotint's folder is gone (only the owner's site definitions are back in a fresh one)
    assert_eq!(
        files(&data.join("stillroom")),
        BTreeSet::from([PathBuf::from("sites/mine.toml")])
    );
    assert!(!data.join("thumbs").exists());
    // and the galleries open again in a fresh index
    let lib = OpenLibrary::open(data.clone(), &no_env, None).unwrap();
    lib.sync().unwrap();
    let names: BTreeSet<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
    assert!(names.contains("cats") && names.contains("dogs"), "{names:?}");
}

#[test]
fn galleries_option_takes_gallery_shapes_only() {
    let (_d, data) = library();
    let p = planned(
        &data,
        None,
        Options {
            galleries: true,
            ..Options::default()
        },
    );
    assert_eq!(p.galleries, 2);
    let gone = removed(&p);
    for f in ["images/cats", "images/dogs", "images/.trash", "collections.json"] {
        assert!(gone.contains(&data.join(f)), "{f}");
    }
    carry_out(&p, NOW).unwrap();
    // a gallery.json that doesn't parse, a folder with a name the format doesn't make, a loose file: listed and left
    assert_eq!(
        files(&data.join("images")),
        BTreeSet::from([
            PathBuf::from("broken/gallery.json"),
            PathBuf::from("My Stuff/notes.txt"),
            PathBuf::from("readme.txt"),
        ])
    );
    assert!(!data.join("collections.json").exists());
    assert!(data.join("settings.json").is_file() && data.join("sessions/a.json").is_file());
}

#[test]
fn stray_files_listed_and_kept() {
    let (_d, data) = library();
    let p = planned(
        &data,
        None,
        Options {
            galleries: true,
            ..Options::default()
        },
    );
    let strays = kept(&p, Why::NotOurs);
    for f in ["images/broken", "images/My Stuff", "images/readme.txt"] {
        assert!(strays.contains(&data.join(f)), "{f}: {strays:?}");
    }
    carry_out(&p, NOW).unwrap();
    // the galleries folder still holds them, so it stays
    assert!(data.join("images").is_dir());
    // with nothing left in it, it goes
    for f in ["broken", "My Stuff", "readme.txt"] {
        let path = data.join("images").join(f);
        if path.is_dir() {
            std::fs::remove_dir_all(path).unwrap();
        } else {
            std::fs::remove_file(path).unwrap();
        }
    }
    start_over(
        &data,
        None,
        Options {
            galleries: true,
            ..Options::default()
        },
    );
    assert!(!data.join("images").exists());
}

#[test]
fn site_definitions_kept_unless_ticked() {
    let (_d, data) = library();
    let p = start_over(&data, None, Options::default());
    assert_eq!(
        kept(&p, Why::SiteDefinitions),
        BTreeSet::from([data.join("stillroom/sites")])
    );
    assert_eq!(
        std::fs::read(data.join("stillroom/sites/mine.toml")).unwrap(),
        b"# the owner's"
    );

    let (_d, data) = library();
    let p = start_over(
        &data,
        None,
        Options {
            site_definitions: true,
            ..Options::default()
        },
    );
    assert!(removed(&p).contains(&data.join("stillroom/sites")));
    assert!(!data.join("stillroom").exists(), "nothing kept: no fresh folder");
}

#[test]
fn thumbs_by_shape_only() {
    let (_d, data) = library();
    write(&data.join("thumbs/cats/notes.txt"), b"mine");
    write(&data.join("thumbs/cats/.0123456789ab.webp.1.tmp"), b"temp");
    write(&data.join("thumbs/cats/deeper/x.webp"), b"mine");
    write(&data.join("thumbs/old.avif"), b"loose");
    let p = planned(&data, None, Options::default());
    let thumbs = p.remove.iter().find(|e| e.path == data.join("thumbs")).unwrap();
    // four thumbnails, a temp file and .DS_Store
    assert_eq!(thumbs.files, 6);
    let strays = kept(&p, Why::NotOurs);
    for f in ["thumbs/cats/notes.txt", "thumbs/cats/deeper", "thumbs/old.avif"] {
        assert!(strays.contains(&data.join(f)), "{f}: {strays:?}");
    }
    carry_out(&p, NOW).unwrap();
    assert_eq!(
        files(&data.join("thumbs")),
        BTreeSet::from([
            PathBuf::from("cats/deeper/x.webp"),
            PathBuf::from("cats/notes.txt"),
            PathBuf::from("old.avif"),
        ])
    );
    assert!(!data.join("thumbs/dogs").exists(), "an emptied folder goes");
}

#[test]
fn shared_thumbs_dir_left() {
    let (d, data) = library();
    let shared = d.path().join("shared");
    write(&shared.join("cats/0123456789ab.webp"), b"thumb");
    write(&shared.join("someone-else.png"), b"theirs");
    write(&shared.join("other-app/cache.bin"), b"theirs");
    let env = |k: &str| (k == "MEZZOTINT_THUMBS_DIR").then(|| shared.to_string_lossy().into_owned());
    let lib = Library::locate(data.clone(), &env, None).unwrap();
    let p = plan(&lib, None, Options::default()).unwrap();
    carry_out(&p, NOW).unwrap();
    assert_eq!(
        files(&shared),
        BTreeSet::from([PathBuf::from("other-app/cache.bin"), PathBuf::from("someone-else.png")])
    );
    // the default thumbnails folder isn't this library's here: not ours to touch
    assert!(data.join("thumbs/cats/0123456789ab.webp").is_file());

    // a thumbnails folder that holds the galleries is refused whole
    let env = |k: &str| (k == "MEZZOTINT_THUMBS_DIR").then(|| data.to_string_lossy().into_owned());
    let lib = Library::locate(data.clone(), &env, None).unwrap();
    assert!(matches!(
        plan(&lib, None, Options::default()),
        Err(StartOverError::Overlap)
    ));
}

/// Review 2026-12-02's charter (Start over with a keyed library and a shared thumbnails folder): in a custom
/// `THUMBS_DIR` only this library's galleries' folders are Mezzotint's. Another program's `.webp` pictures, another
/// library's thumbnails, a file browser's `.DS_Store` and a link in another program's folder are all left, and the
/// link refuses nothing.
#[cfg(unix)]
#[test]
fn shared_thumbs_takes_only_this_librarys_galleries() {
    let (d, data) = keyed();
    let outside = tempfile::tempdir().unwrap();
    let shared = d.path().join("shared");
    // the keyed fixture's one gallery, and one in the Trash
    write(&shared.join("eod6s3b9y2/0123456789ab.webp"), b"ours");
    write(&data.join("images/.trash/1700000000000-zz9trashed/gallery.json"), b"{}");
    write(&shared.join("zz9trashed/0123456789ab@2x.webp"), b"ours, trashed");
    // not ours
    write(&shared.join("holiday/beach.webp"), b"another program's picture");
    write(
        &shared.join("x7otherlib/0123456789cd.webp"),
        b"another library's thumbnail",
    );
    write(&shared.join(".DS_Store"), b"the file browser's");
    std::os::unix::fs::symlink(outside.path(), shared.join("holiday/link")).unwrap();
    let env = |k: &str| (k == "MEZZOTINT_THUMBS_DIR").then(|| shared.to_string_lossy().into_owned());
    let lib = Library::locate(data.clone(), &env, key(Some(K1)).as_ref()).unwrap();
    let p = plan(&lib, key(Some(K1)).as_ref(), Options::default()).unwrap();
    assert!(
        p.refused.is_empty(),
        "a link in another program's folder: {:?}",
        p.refused
    );
    let thumbs = p.remove.iter().find(|e| e.path == shared).unwrap();
    assert_eq!(thumbs.files, 2, "this library's two thumbnails only");
    carry_out(&p, NOW).unwrap();
    assert_eq!(
        files(&shared),
        BTreeSet::from([
            PathBuf::from(".DS_Store"),
            PathBuf::from("holiday/beach.webp"),
            PathBuf::from("holiday/link"),
            PathBuf::from("x7otherlib/0123456789cd.webp"),
        ])
    );
    assert!(!shared.join("eod6s3b9y2").exists() && !shared.join("zz9trashed").exists());
    assert!(data.join("key-check").is_file(), "the galleries stay");
}

#[cfg(unix)]
#[test]
fn symlink_refuses_all() {
    let outside = tempfile::tempdir().unwrap();
    write(&outside.path().join("precious.txt"), b"keep me");
    for (at, options) in [
        ("stillroom/jobs/link", Options::default()),
        ("thumbs/cats/0123456789ff.webp", Options::default()),
        (
            "images/cats/link",
            Options {
                galleries: true,
                ..Options::default()
            },
        ),
        (
            "images/.trash/link",
            Options {
                galleries: true,
                ..Options::default()
            },
        ),
    ] {
        let (_d, data) = library();
        std::os::unix::fs::symlink(outside.path(), data.join(at)).unwrap();
        let before = files(&data);
        let p = planned(&data, None, options);
        assert_eq!(p.refused, vec![data.join(at)], "{at}");
        match carry_out(&p, NOW) {
            Err(e @ StartOverError::Links(_)) => {
                assert_eq!(
                    e.to_string(),
                    "Mezzotint won't remove through a link: remove these yourself"
                );
            }
            other => panic!("{at}: {other:?}"),
        }
        assert_eq!(files(&data), before, "{at}: nothing removed");
        assert!(outside.path().join("precious.txt").is_file());
    }
    // the own folder a link, too
    let (_d, data) = library();
    std::fs::rename(data.join("stillroom"), outside.path().join("own")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("own"), data.join("stillroom")).unwrap();
    let p = plan(
        &Library::locate(data.clone(), &no_env, None).unwrap(),
        None,
        Options::default(),
    )
    .unwrap();
    assert_eq!(p.refused, vec![data.join("stillroom")]);
    assert!(matches!(carry_out(&p, NOW), Err(StartOverError::Links(_))));
    assert!(outside.path().join("own/prefs.json").is_file());
}

#[test]
fn refused_while_converting() {
    let (_d, data) = library();
    let lib = locate(&data, None);
    let p = plan(&lib, None, Options::default()).unwrap();
    write(&mezzotint_core::convert::journal_path(&data), b"{}");
    assert!(matches!(
        plan(&lib, None, Options::default()),
        Err(StartOverError::Converting)
    ));
    assert!(matches!(carry_out(&p, NOW), Err(StartOverError::Converting)));
    assert!(data.join("stillroom/prefs.json").is_file());
}

#[test]
fn refused_while_locked_elsewhere() {
    let (_d, data) = library();
    let lib = locate(&data, None);
    let p = plan(&lib, None, Options::default()).unwrap();
    let held = mezzotint_core::instance::lock_library(&data).unwrap().unwrap();
    let busy = plan(&lib, None, Options::default()).unwrap_err();
    assert!(matches!(busy, StartOverError::Busy));
    assert_eq!(busy.to_string(), mezzotint_core::instance::LIBRARY_BUSY);
    assert!(matches!(carry_out(&p, NOW), Err(StartOverError::Busy)));
    assert!(data.join("stillroom/prefs.json").is_file());
    drop(held);
    carry_out(&p, NOW).unwrap();
}

/// The window reads its plan while it holds the lock itself: only `carry_out`, after it lets go, refuses a holder.
#[test]
fn plan_while_open_reads_past_its_own_lock() {
    let (_d, data) = library();
    let lib = locate(&data, None);
    let held = mezzotint_core::instance::lock_library(&data).unwrap().unwrap();
    let p = plan_while_open(&lib, None, Options::default()).unwrap();
    assert_eq!(
        removed(&p),
        removed(&plan_while_open(&lib, None, Options::default()).unwrap())
    );
    assert!(matches!(carry_out(&p, NOW), Err(StartOverError::Busy)));
    drop(held);
    carry_out(&p, NOW).unwrap();
    assert!(!data.join("stillroom/prefs.json").exists());
    assert!(
        data.join("stillroom/sites/mine.toml").exists(),
        "the owner's definitions stay"
    );
}

/// A crash at each step: the run stops there (a fault that stays, standing for the power going), and the next open
/// finishes what the cut started. Before the cut nothing changed.
mod crash_after_rename_finishes_on_open {
    use super::*;

    /// Stops the run with a fault on `ops` after `skip` such calls, then opens the library.
    fn crash(options: Options, ops: &[Op], skip: usize) -> (tempfile::TempDir, PathBuf) {
        let (d, data) = library();
        let p = planned(&data, None, options);
        {
            let faults = Faults::under(&data);
            faults.add(ops, skip, None, Fault::Io);
            carry_out(&p, NOW).unwrap_err();
        }
        (d, data)
    }

    fn opens_clean(data: &Path) {
        let lib = OpenLibrary::open(data.to_path_buf(), &no_env, None).unwrap();
        lib.sync().unwrap();
        assert!(no_cut_left(data));
        assert!(lib.galleries().unwrap().iter().any(|g| g.name == "cats"));
    }

    #[test]
    fn rename() {
        // the cut made, the run stopped before the owner's definitions were moved back: the open moves them back
        let (_d, data) = crash(Options::default(), &[Op::Rename], 1);
        assert!(!data.join("stillroom/sites").exists());
        opens_clean(&data);
        assert!(data.join("stillroom/sites/mine.toml").is_file());
        assert!(!data.join("stillroom/prefs.json").exists());
        // moved back, but the mark not written yet: the same
        let (_d, data) = crash(Options::default(), &[Op::Open], 0);
        opens_clean(&data);
        assert!(data.join("stillroom/sites/mine.toml").is_file());
        // the cut never made: nothing changed
        let (_d, data) = crash(Options::default(), &[Op::Rename], 0);
        assert!(data.join("stillroom/prefs.json").is_file() && no_cut_left(&data));
    }

    #[test]
    fn half_the_tree() {
        let (_d, data) = crash(Options::default(), &[Op::Remove], 3);
        assert!(!no_cut_left(&data), "the cut folder is still there");
        opens_clean(&data);
        assert!(!data.join("stillroom/prefs.json").exists());
        assert!(data.join("stillroom/sites/mine.toml").is_file());
    }

    #[test]
    fn thumbs() {
        let (_d, data) = library();
        let p = planned(&data, None, Options::default());
        {
            let faults = Faults::under(&data.join("thumbs"));
            faults.add(&[Op::Remove], 2, None, Fault::Io);
            carry_out(&p, NOW).unwrap_err();
        }
        assert!(data.join("thumbs").is_dir());
        opens_clean(&data);
        // a rerun takes the rest
        start_over(&data, None, Options::default());
        assert!(!data.join("thumbs").exists());
    }

    #[test]
    fn galleries() {
        let options = Options {
            galleries: true,
            ..Options::default()
        };
        let (_d, data) = library();
        let p = planned(&data, None, options);
        {
            let faults = Faults::under(&data.join("images/.trash"));
            faults.add(&[Op::Remove], 1, None, Fault::Io);
            carry_out(&p, NOW).unwrap_err();
        }
        // each gallery left the listing in one rename: none is half there
        let lib = OpenLibrary::open(data.clone(), &no_env, None).unwrap();
        lib.sync().unwrap();
        let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
        assert!(!names.iter().any(|n| n == "cats" || n == "dogs"), "{names:?}");
        assert!(no_cut_left(&data));
        drop(lib);
        start_over(&data, None, options);
        assert!(!data.join("images/.trash").exists() && !data.join("collections.json").exists());
    }
}

#[test]
fn finish_takes_only_its_shape() {
    let (_d, data) = library();
    let ours = data.join(format!("{CUT_PREFIX}1800000000000"));
    write(&ours.join("index.db"), b"x");
    write(&ours.join(".kept-moved"), b"");
    for other in [
        CUT_PREFIX.to_string(),
        format!("{CUT_PREFIX}12x"),
        ".mezzotint-start-over".to_string(),
        "mezzotint-start-over-1".to_string(),
    ] {
        write(&data.join(&other).join("mine.txt"), b"mine");
    }
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        write(&outside.path().join("precious.txt"), b"keep me");
        std::os::unix::fs::symlink(outside.path(), data.join(format!("{CUT_PREFIX}1"))).unwrap();
        finish_interrupted(&data).unwrap();
        assert!(outside.path().join("precious.txt").is_file());
        assert!(std::fs::symlink_metadata(data.join(format!("{CUT_PREFIX}1"))).is_ok());
    }
    finish_interrupted(&data).unwrap();
    assert!(!ours.exists());
    for other in [CUT_PREFIX.to_string(), format!("{CUT_PREFIX}12x")] {
        assert!(data.join(other).join("mine.txt").is_file());
    }
    assert!(data.join("stillroom/prefs.json").is_file(), "the live folder untouched");
}

/// The keyed fixture plus a passphrase file and the library's id.
fn keyed() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library("keyed", &data);
    let lib = OpenLibrary::open(data.clone(), &no_env, key(Some(K1))).unwrap();
    lib.sync().unwrap();
    drop(lib);
    write(&data.join("stillroom/passphrase.json"), b"{\"wrap\":1}");
    mezzotint_core::backup::library_id_made(&data).unwrap();
    (d, data)
}

#[test]
fn encrypted_keeps_passphrase_and_key_check() {
    let (_d, data) = keyed();
    let id = mezzotint_core::backup::read_library_id(&data).unwrap().unwrap();
    let p = start_over(&data, Some(K1), Options::default());
    assert!(!p.forgets_key());
    assert_eq!(
        kept(&p, Why::Key),
        BTreeSet::from([
            data.join("stillroom/library-id.json"),
            data.join("stillroom/passphrase.json")
        ])
    );
    assert!(data.join("key-check").is_file());
    assert_eq!(
        files(&data.join("stillroom")),
        BTreeSet::from([PathBuf::from("library-id.json"), PathBuf::from("passphrase.json")])
    );
    // the same id names the keychain entries, and the key still opens the galleries
    assert_eq!(mezzotint_core::backup::read_library_id(&data).unwrap(), Some(id));
    let lib = OpenLibrary::open(data.clone(), &no_env, key(Some(K1))).unwrap();
    lib.sync().unwrap();
    let galleries = lib.galleries().unwrap();
    assert!(!galleries.is_empty(), "{galleries:?}");
}

#[test]
fn forget_key_removes_passphrase() {
    let (_d, data) = keyed();
    let id = mezzotint_core::backup::read_library_id(&data).unwrap();
    let p = start_over(
        &data,
        Some(K1),
        Options {
            forget_key: true,
            ..Options::default()
        },
    );
    assert!(p.forgets_key());
    assert_eq!(p.library_id, id, "read before it goes, for the keychain step");
    assert!(!data.join("stillroom").exists());
    assert!(data.join("key-check").is_file(), "the galleries stay sealed");

    // with the galleries, everything goes, the key's places too
    let (_d, data) = keyed();
    let p = start_over(
        &data,
        Some(K1),
        Options {
            galleries: true,
            ..Options::default()
        },
    );
    assert!(p.forgets_key());
    assert!(p.galleries > 0);
    assert!(!data.join("key-check").exists() && !data.join("stillroom").exists());
    // the fixture's stray folder stays, so the galleries folder does; no gallery.json is left
    let left = files(&data.join("images"));
    assert!(left.contains(Path::new("Not_A_Gallery/47fefc7aae7b.png")), "{left:?}");
    assert!(left.iter().all(|f| !f.ends_with("gallery.json")), "{left:?}");
}

/// The plan names keychain entries by this folder's own id only: a copied folder (its id file made for another
/// folder) has none of its own yet, so nothing in another library's entries is named.
#[test]
fn keychain_named_only_for_this_library() {
    let (d, data) = keyed();
    let own = mezzotint_core::backup::read_library_id(&data).unwrap().unwrap();
    assert_eq!(
        planned(&data, Some(K1), Options::default()).library_id.as_deref(),
        Some(own.as_str())
    );
    let copy = d.path().join("copy");
    std::fs::rename(&data, &copy).unwrap();
    let p = planned(&copy, Some(K1), Options::default());
    assert_eq!(
        p.library_id, None,
        "the id file names the other folder: not this library's entries"
    );
}

#[test]
fn faults_leave_a_finishable_state() {
    for fault in [Fault::Full, Fault::Io] {
        for skip in 0..40 {
            let (_d, data) = library();
            let options = Options {
                galleries: true,
                ..Options::default()
            };
            let p = planned(&data, None, options);
            let allowed: Vec<PathBuf> = p.remove.iter().map(|e| e.path.clone()).collect();
            let before = files(&data);
            let failed = {
                let faults = Faults::under(&data);
                faults.add(&[Op::Remove], skip, None, fault);
                carry_out(&p, NOW).is_err()
            };
            // nothing outside the plan went (a cut folder and the purge's names are the plan's own moves)
            let inside = |f: &PathBuf| {
                let abs = data.join(f);
                allowed.iter().any(|a| abs.starts_with(a))
            };
            for f in before.difference(&files(&data)) {
                if !inside(f) {
                    // moved, not removed: a definition moved back into the fresh folder
                    assert!(f.starts_with("stillroom/sites"), "{fault:?} at {skip}: {f:?}");
                    assert!(data.join(f).is_file());
                }
            }
            if failed {
                // a clear error, then a rerun finishes
                let lib = Library::locate(data.clone(), &no_env, None).unwrap();
                let again = plan(&lib, None, options).unwrap();
                carry_out(&again, NOW + 1).unwrap();
            }
            assert!(no_cut_left(&data), "{fault:?} at {skip}");
            assert_eq!(
                files(&data.join("images")),
                BTreeSet::from([
                    PathBuf::from("broken/gallery.json"),
                    PathBuf::from("My Stuff/notes.txt"),
                    PathBuf::from("readme.txt"),
                ]),
                "{fault:?} at {skip}"
            );
            assert_eq!(
                files(&data.join("stillroom")),
                BTreeSet::from([PathBuf::from("sites/mine.toml")])
            );
            assert!(!data.join("thumbs").exists());
            if !failed {
                break;
            }
        }
    }
}

#[test]
fn faults_read_in_plain_words() {
    let (_d, data) = library();
    let p = planned(&data, None, Options::default());
    let faults = Faults::under(&data);
    faults.add(&[Op::Remove], 0, None, Fault::Full);
    let e = carry_out(&p, NOW).unwrap_err();
    assert_eq!(e.to_string(), "the disk is full");
}

#[test]
fn remembered_only_when_ours() {
    let home = tempfile::tempdir().unwrap();
    let h = home.path().to_string_lossy().into_owned();
    let env = move |k: &str| match k {
        "HOME" => Some(h.clone()),
        "XDG_CONFIG_HOME" => Some(format!("{h}/.config")),
        _ => None,
    };
    let (_d, data) = library();
    let (_e, other) = library();
    remember_data_dir(&env, &other).unwrap();
    assert!(!forget_data_dir(&env, &data).unwrap());
    assert_eq!(remembered_data_dir(&env), Some(other.clone()));

    remember_data_dir(&env, &data).unwrap();
    let config = mezzotint_core::paths::config_dir(&env).unwrap().join("stillroom");
    write(&config.join("desktop.json"), b"{}");
    assert!(forget_data_dir(&env, &data).unwrap());
    assert_eq!(remembered_data_dir(&env), None);
    assert!(
        config.join("desktop.json").is_file(),
        "the folder isn't empty: it stays"
    );
    std::fs::remove_file(config.join("desktop.json")).unwrap();
    remember_data_dir(&env, &data).unwrap();
    assert!(forget_data_dir(&env, &data).unwrap());
    assert!(!config.exists(), "emptied: it goes");
    // nothing remembered: nothing to do
    assert!(!forget_data_dir(&env, &data).unwrap());
}

#[test]
fn fixture_starts_over_and_reopens() {
    for k in [None, Some(K1)] {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        common::fixture_library(if k.is_some() { "keyed" } else { "plain" }, &data);
        let lib = OpenLibrary::open(data.clone(), &no_env, key(k)).unwrap();
        lib.sync().unwrap();
        let mut before: Vec<_> = lib
            .galleries()
            .unwrap()
            .into_iter()
            .map(|g| (g.name, g.count))
            .collect();
        before.sort();
        assert!(!before.is_empty(), "{before:?}");
        drop(lib);
        start_over(&data, k, Options::default());
        assert!(!data.join("stillroom/index.db").exists());
        assert!(!data.join("thumbs").exists());
        let lib = OpenLibrary::open(data.clone(), &no_env, key(k)).unwrap();
        lib.sync().unwrap();
        let mut after: Vec<_> = lib
            .galleries()
            .unwrap()
            .into_iter()
            .map(|g| (g.name, g.count))
            .collect();
        after.sort();
        assert_eq!(after, before, "{k:?}");
    }
}

/// `Library::locate` finishes a cut too, and a locked library's open still finishes it (what stays may be what
/// opens it).
#[test]
fn locate_and_a_locked_open_finish() {
    let (_d, data) = keyed();
    let cut = data.join(format!("{CUT_PREFIX}1"));
    std::fs::rename(data.join("stillroom"), &cut).unwrap();
    assert!(matches!(
        OpenLibrary::open(data.clone(), &no_env, None),
        Err(LibraryError::Locked(_))
    ));
    assert!(!cut.exists());
    assert!(data.join("stillroom/passphrase.json").is_file() && data.join("stillroom/library-id.json").is_file());

    let (_d, data) = library();
    let cut = data.join(format!("{CUT_PREFIX}2"));
    std::fs::rename(data.join("stillroom"), &cut).unwrap();
    locate(&data, None);
    assert!(!cut.exists());
}

// ---- the key lost (ADR 0028 amended 2026-12-22): Key needed's Delete this library…, with no key at all ----

/// The keyed fixture with a passphrase, an id, a site definition and two folders that aren't galleries: one whose
/// `gallery.json` is neither sealed nor JSON, one with none.
fn lost() -> (tempfile::TempDir, PathBuf) {
    let (d, data) = keyed();
    write(&data.join("stillroom/sites/mine.toml"), b"# the owner's");
    write(&data.join("images/broken/gallery.json"), b"not json");
    write(&data.join("images/readme.txt"), b"mine");
    (d, data)
}

fn plan_lost(data: &Path) -> Plan {
    plan_key_lost(data, &no_env).unwrap()
}

#[test]
fn key_lost_takes_sealed_galleries_without_a_key() {
    let (_d, data) = lost();
    write(&data.join("stillroom/sites/mine.toml"), b"# the owner's");
    let id = mezzotint_core::backup::read_library_id(&data).unwrap();
    let with_key = planned(
        &data,
        Some(K1),
        Options {
            galleries: true,
            ..Options::default()
        },
    );
    let p = plan_lost(&data);
    assert_eq!(p.options(), KEY_LOST);
    assert!(p.forgets_key());
    assert_eq!(p.library_id, id, "read from the plain id file, for the keychain step");
    assert!(p.refused.is_empty(), "{:?}", p.refused);
    // the same galleries the key would have found, told apart by their sealed magic alone
    assert_eq!(p.galleries, with_key.galleries);
    assert!(p.galleries >= 4, "{}", p.galleries);
    let theirs = kept(&p, Why::NotOurs);
    for f in ["images/Not_A_Gallery", "images/broken", "images/readme.txt"] {
        assert!(theirs.contains(&data.join(f)), "{f}: {theirs:?}");
    }
    assert!(kept(&p, Why::Key).is_empty());
    carry_out(&p, NOW).unwrap();
    assert_eq!(
        std::fs::read(data.join("stillroom/sites/mine.toml")).unwrap(),
        b"# the owner's",
        "the site definitions stay"
    );
    let own: Vec<_> = std::fs::read_dir(data.join("stillroom"))
        .map_or_else(|_| Vec::new(), |d| d.map(|e| e.unwrap().file_name()).collect());
    assert!(
        own.iter().all(|n| n == "sites"),
        "the own folder goes, passphrase and id too, but the site definitions stay: {own:?}"
    );
    assert!(!data.join("key-check").exists() && !data.join("images/.trash").exists());
    let left = files(&data.join("images"));
    assert_eq!(
        left,
        BTreeSet::from([
            PathBuf::from("Not_A_Gallery/47fefc7aae7b.png"),
            PathBuf::from("broken/gallery.json"),
            PathBuf::from("readme.txt"),
        ])
    );
    assert!(no_cut_left(&data));
    // what is left opens as a new plain library, with no key
    let lib = OpenLibrary::open(data.clone(), &no_env, None).unwrap();
    lib.sync().unwrap();
}

#[test]
fn key_lost_symlink_refuses_all() {
    let outside = tempfile::tempdir().unwrap();
    write(&outside.path().join("precious.txt"), b"keep me");
    for at in ["stillroom/link", "images/.trash/link", "images/eod6s3b9y2/link"] {
        let (_d, data) = lost();
        std::os::unix::fs::symlink(outside.path(), data.join(at)).unwrap();
        let before = files(&data);
        let p = plan_lost(&data);
        assert_eq!(p.refused, vec![data.join(at)], "{at}");
        assert!(matches!(carry_out(&p, NOW), Err(StartOverError::Links(_))), "{at}");
        assert_eq!(files(&data), before, "{at}: nothing removed");
        assert!(outside.path().join("precious.txt").is_file());
    }
}

#[test]
fn key_lost_refused_while_converting_or_held() {
    let (_d, data) = lost();
    let p = plan_lost(&data);
    write(&mezzotint_core::convert::journal_path(&data), b"{}");
    assert!(matches!(plan_key_lost(&data, &no_env), Err(StartOverError::Converting)));
    assert!(matches!(carry_out(&p, NOW), Err(StartOverError::Converting)));
    std::fs::remove_file(mezzotint_core::convert::journal_path(&data)).unwrap();
    let held = mezzotint_core::instance::lock_library(&data).unwrap().unwrap();
    assert!(matches!(plan_key_lost(&data, &no_env), Err(StartOverError::Busy)));
    assert!(matches!(carry_out(&p, NOW), Err(StartOverError::Busy)));
    assert!(data.join("key-check").is_file() && data.join("stillroom/passphrase.json").is_file());
    drop(held);
    carry_out(&p, NOW).unwrap();
    assert!(!data.join("key-check").exists());
}

/// A sealed `settings.json` hides where the galleries are: refused, nothing read or removed.
#[test]
fn key_lost_refused_when_settings_sealed() {
    let (_d, data) = lost();
    let sealed = mezzotint_core::sealed::seal(b"{}", Key::parse(K1).unwrap().content());
    write(&data.join("settings.json"), &sealed);
    assert!(matches!(plan_key_lost(&data, &no_env), Err(StartOverError::Library(_))));
}

/// A run cut short after the cut (a disk fault) leaves a cut folder the next open finishes, and a second run the
/// rest; nothing the plan didn't list goes, and no kept file comes back.
#[test]
fn key_lost_interrupted_is_finished() {
    for skip in [0, 3, 12] {
        let (_d, data) = lost();
        let p = plan_lost(&data);
        let failed = {
            let faults = Faults::under(&data);
            faults.add(&[Op::Remove], skip, None, Fault::Io);
            carry_out(&p, NOW).is_err()
        };
        assert!(failed, "{skip}");
        finish_interrupted(&data).unwrap();
        assert!(no_cut_left(&data), "{skip}");
        assert!(
            !data.join("stillroom/passphrase.json").exists(),
            "{skip}: nothing kept to move back"
        );
        carry_out(&plan_lost(&data), NOW + 1).unwrap();
        assert!(!data.join("key-check").exists(), "{skip}");
        // only the owner's site definitions may be left in Mezzotint's folder
        let own: Vec<_> = std::fs::read_dir(data.join("stillroom"))
            .map_or_else(|_| Vec::new(), |d| d.map(|e| e.unwrap().file_name()).collect());
        assert!(own.iter().all(|n| n == "sites"), "{skip}: {own:?}");
        assert!(data.join("images/Not_A_Gallery/47fefc7aae7b.png").is_file(), "{skip}");
    }
}
