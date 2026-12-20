//! The rebuild file (ADR 0031): sealed with its own passphrase, bounded on read, written only when the record
//! changed, the newest 5 kept, and a library rebuilt from it on the fake site.
#![allow(
    clippy::unwrap_used,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::case_sensitive_file_extension_comparisons
)]
use crate::common;

use mezzotint_core::download::queue::{Downloads, Env};
use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::passphrase::{CHEAP_NEW_WRAPS, argon_runs};
use mezzotint_core::rebuild::{
    self, Contents, FileRef, Gallery, MAGIC, RebuildError, RebuildKey, Written, contents, open, read, read_file, seal,
    set_dir, set_passphrase, write_if_changed,
};
use mezzotint_core::sealed::SEALED_MAGIC;
use mezzotint_core::stored::write_stored;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const PASS: &str = "correct horse battery";
const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const NOW: u64 = 1_800_000_000_000;

fn cheap() {
    CHEAP_NEW_WRAPS.store(true, Ordering::SeqCst);
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn library(name: &str) -> (tempfile::TempDir, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library(name, &data);
    let key = (name == "keyed").then(|| Key::parse(K1).unwrap());
    let lib = OpenLibrary::open(data, &no_env, key).unwrap();
    lib.sync().unwrap();
    (d, lib)
}

fn one_gallery() -> Contents {
    Contents {
        version: 1,
        galleries: vec![Gallery {
            title: "Sea".into(),
            sources: vec!["https://example.org/g/1".into()],
            files: vec![FileRef {
                src: Some("https://example.org/p/1.jpg".into()),
                page: None,
            }],
            ..Gallery::default()
        }],
        ..Contents::default()
    }
}

fn sealed(c: &Contents) -> Vec<u8> {
    cheap();
    seal(&serde_json::to_vec(c).unwrap(), &RebuildKey::new(PASS).unwrap())
}

#[test]
fn round_trip() {
    let c = one_gallery();
    let bytes = sealed(&c);
    assert!(bytes.starts_with(MAGIC));
    assert!(
        !bytes.windows(7).any(|w| w == b"example"),
        "nothing readable in the file"
    );
    assert_eq!(read(&bytes, PASS).unwrap(), c);
    let s = c.summary();
    assert_eq!((s.galleries, s.with_source, s.pictures, s.sites), (1, 1, 1, 1));
}

#[test]
fn wrong_passphrase() {
    let bytes = sealed(&one_gallery());
    let e = read(&bytes, "another passphrase here").unwrap_err();
    assert!(matches!(e, RebuildError::Wrong));
    assert_eq!(e.to_string(), "wrong passphrase or not a rebuild file");
    assert!(!format!("{e:?}").contains("another"), "never the passphrase");
    assert!(matches!(
        read(b"PK\x03\x04 a zip, not ours", PASS),
        Err(RebuildError::Wrong)
    ));
}

#[test]
fn damaged() {
    let bytes = sealed(&one_gallery());
    // the ciphertext cut short: the tag doesn't check
    assert!(matches!(
        read(&bytes[..bytes.len() - 5], PASS),
        Err(RebuildError::Wrong)
    ));
    // the header cut short
    assert!(matches!(read(&bytes[..30], PASS), Err(RebuildError::Damaged)));
    // a flipped byte
    let mut flipped = bytes.clone();
    let last = flipped.len() - 1;
    flipped[last] ^= 1;
    assert!(matches!(read(&flipped, PASS), Err(RebuildError::Wrong)));
    // sealed, but not JSON inside
    cheap();
    let not_json = seal(b"not json", &RebuildKey::new(PASS).unwrap());
    assert!(matches!(read(&not_json, PASS), Err(RebuildError::Damaged)));
}

#[test]
fn newer_version_refused() {
    let mut c = one_gallery();
    c.version = rebuild::VERSION + 1;
    let e = read(&sealed(&c), PASS).unwrap_err();
    assert!(matches!(e, RebuildError::Newer));
    assert_eq!(e.to_string(), "this rebuild file was made by a newer Mezzotint");
    // unknown keys are ignored
    cheap();
    let mut v = serde_json::to_value(one_gallery()).unwrap();
    v["later"] = json!({"x": 1});
    v["galleries"][0]["stars"] = json!([1]);
    let bytes = seal(&serde_json::to_vec(&v).unwrap(), &RebuildKey::new(PASS).unwrap());
    assert_eq!(read(&bytes, PASS).unwrap(), one_gallery());
}

#[test]
fn bounds_before_argon() {
    let bytes = sealed(&one_gallery());
    for (at, value) in [(8, (1u32 << 20) + 1), (12, 21), (16, 17)] {
        let mut b = bytes.clone();
        b[at..at + 4].copy_from_slice(&value.to_le_bytes());
        let runs = argon_runs();
        assert!(matches!(open(&b, PASS), Err(RebuildError::Damaged)), "{at}");
        assert_eq!(argon_runs(), runs, "refused before Argon2 runs");
    }
    let mut huge = bytes;
    huge.resize(64 * 1024 * 1024 + 1, 0);
    assert!(matches!(open(&huge, PASS), Err(RebuildError::Damaged)));
}

#[test]
fn short_passphrase_refused() {
    let (_d, lib) = library("plain");
    assert!(matches!(set_passphrase(&lib, "  short  "), Err(RebuildError::Short)));
}

/// Every gallery, hidden ones with their mark; one with no address is in the file (title only) and listed by the
/// summary, never made by a rebuild.
#[test]
fn hidden_and_sourceless_galleries() {
    let (_d, lib) = library("plain");
    lib.apply(&Edit::Hide(vec![("beta".into(), true)]), NOW).unwrap();
    let c = contents(&lib).unwrap();
    let titles: Vec<&str> = c.galleries.iter().map(|g| g.title.as_str()).collect();
    let beta = c.galleries.iter().find(|g| g.title == "Beta Gallery").unwrap();
    assert!(beta.hidden, "{titles:?}");
    let alpha = c.galleries.iter().find(|g| g.title == "alpha").unwrap();
    assert_eq!(alpha.sources, ["https://example.com/alpha"]);
    assert!(!alpha.tags.is_empty() && !alpha.note.is_empty());
    let s = c.summary();
    assert!(
        s.without_source > 0 && s.no_source.contains(&"gamma".to_string()),
        "{s:?}"
    );
}

/// Only our names beyond the newest 5 go; another file in the folder and a link named like ours stay.
#[test]
fn keeps_five_and_nothing_else() {
    cheap();
    let (d, lib) = library("plain");
    let dir = d.path().join("sync");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), b"mine").unwrap();
    std::fs::write(dir.join("mezzotint-rebuild-old.mzrebuild"), b"mine too").unwrap();
    let target = d.path().join("target");
    std::fs::write(&target, b"pointed at").unwrap();
    std::os::unix::fs::symlink(&target, dir.join("mezzotint-rebuild-19990101-000000.mzrebuild")).unwrap();
    set_dir(&lib, &dir).unwrap();
    set_passphrase(&lib, PASS).unwrap();
    for i in 0..7 {
        let w = write_if_changed(&lib, NOW + i * 1000, true).unwrap();
        assert!(matches!(w, Written::Wrote { .. }), "{w:?}");
    }
    let mut ours: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .filter(|n| n.starts_with("mezzotint-rebuild-2"))
        .collect();
    ours.sort();
    assert_eq!(ours.len(), 5, "{ours:?}");
    let all: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(all.len(), 8, "five, the two of the owner's and the link");
    assert!(dir.join("notes.txt").exists() && dir.join("mezzotint-rebuild-old.mzrebuild").exists());
    assert!(std::fs::symlink_metadata(dir.join("mezzotint-rebuild-19990101-000000.mzrebuild")).is_ok());
    assert_eq!(std::fs::read(&target).unwrap(), b"pointed at");
    assert!(!all.iter().any(|e| e.file_name().to_string_lossy().ends_with(".part")));
}

#[test]
fn written_only_when_changed() {
    cheap();
    let (d, lib) = library("plain");
    assert_eq!(write_if_changed(&lib, NOW, true).unwrap(), Written::NotSetUp);
    let dir = d.path().join("sync");
    std::fs::create_dir(&dir).unwrap();
    set_dir(&lib, &dir).unwrap();
    assert_eq!(write_if_changed(&lib, NOW, false).unwrap(), Written::NotSetUp);
    set_passphrase(&lib, PASS).unwrap();
    let Written::Wrote { path, size } = write_if_changed(&lib, NOW, false).unwrap() else {
        panic!("the first one is written")
    };
    assert_eq!(std::fs::metadata(&path).unwrap().len(), size);
    assert_eq!(read_file(&path, PASS).unwrap().made, NOW);
    assert_eq!(write_if_changed(&lib, NOW + 1000, false).unwrap(), Written::Unchanged);
    assert!(matches!(
        write_if_changed(&lib, NOW + 2000, true).unwrap(),
        Written::Wrote { .. }
    ));
    lib.apply(&Edit::Note("beta".into(), "changed".into()), NOW).unwrap();
    assert!(matches!(
        write_if_changed(&lib, NOW + 3000, false).unwrap(),
        Written::Wrote { .. }
    ));
    let s = rebuild::settings(&lib).unwrap();
    assert!(s.ready() && s.last_ms == Some(NOW + 3000) && s.last_size.is_some());
}

#[test]
fn folder_inside_the_library_refused() {
    let (d, lib) = library("plain");
    for inside in [lib.paths().data_dir.clone(), lib.paths().images_dir.join("alpha")] {
        assert!(matches!(set_dir(&lib, &inside), Err(RebuildError::InLibrary)));
    }
    assert!(matches!(
        set_dir(&lib, &d.path().join("nowhere")),
        Err(RebuildError::NotAFolder)
    ));
}

/// In an encrypted library `rebuild.json` is sealed with the library key; the derived key isn't the passphrase.
#[test]
fn settings_sealed_with_a_key() {
    cheap();
    let (d, lib) = library("keyed");
    let dir = d.path().join("sync");
    std::fs::create_dir(&dir).unwrap();
    set_dir(&lib, &dir).unwrap();
    set_passphrase(&lib, PASS).unwrap();
    let raw = std::fs::read(lib.paths().own_dir.join(rebuild::FILE)).unwrap();
    assert!(raw.starts_with(SEALED_MAGIC));
    let Written::Wrote { path, .. } = write_if_changed(&lib, NOW, false).unwrap() else {
        panic!()
    };
    assert_ne!(read_file(&path, PASS).unwrap().galleries.len(), 0);
    // a plain library's is plain and holds no passphrase
    let (d, lib) = library("plain");
    let dir = d.path().join("sync");
    std::fs::create_dir(&dir).unwrap();
    set_dir(&lib, &dir).unwrap();
    set_passphrase(&lib, PASS).unwrap();
    let text = std::fs::read_to_string(lib.paths().own_dir.join(rebuild::FILE)).unwrap();
    assert!(!text.contains("horse"));
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["key"].as_str().unwrap().len(), 64);
}

// ---- end to end on the fake site ----

struct Engine {
    dl: Arc<Downloads>,
    lib: Arc<OpenLibrary>,
    data: PathBuf,
}

fn engine(root: &Path) -> Engine {
    let data = root.join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let settings = json!({ "pageDelayMs": 0, "imageDelayMs": 0, "skipSimilar": 0, "minFreeMB": 0 });
    write_stored(&data.join("test-downloads.json"), settings.to_string().as_bytes(), None).unwrap();
    let lib = Arc::new(OpenLibrary::open(data.clone(), &no_env, None).unwrap());
    let env: Env = Arc::new(|k: &str| (k == "MEZZOTINT_ALLOW_PRIVATE_NETWORK").then(|| "1".to_string()));
    let dl = Downloads::start(lib.clone(), &env).unwrap();
    Engine { dl, lib, data }
}

impl Engine {
    fn idle(&self) {
        assert!(self.dl.wait_idle(Duration::from_secs(60)), "{:?}", self.dl.snapshot());
    }

    /// Each gallery's pictures by title: file name to bytes (the JSON files and note left out).
    fn pictures(&self) -> BTreeMap<String, BTreeMap<String, Vec<u8>>> {
        self.lib.sync().unwrap();
        self.lib
            .every_gallery()
            .unwrap()
            .into_iter()
            .map(|g| {
                let dir = self.data.join("images").join(&g.name);
                let files = std::fs::read_dir(&dir)
                    .unwrap()
                    .flatten()
                    .map(|e| e.file_name().into_string().unwrap())
                    .filter(|n| !n.ends_with(".json") && !n.ends_with(".txt"))
                    .map(|n| (n.clone(), std::fs::read(dir.join(&n)).unwrap()))
                    .collect();
                (g.title, files)
            })
            .collect()
    }
}

#[test]
fn rebuild_on_the_fake_site() {
    cheap();
    mezzotint_core::download::fetch::RETRY_DELAY_MS.store(10, Ordering::Relaxed);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let site = rt.block_on(mezzotint_fake_site::start("127.0.0.1"));
    let d = tempfile::tempdir().unwrap();

    // the library as it was: two galleries, tagged, noted, one hidden, a collection and a subscription
    let a = engine(&d.path().join("a"));
    let urls = [site.url("/g/sea-3-800-0"), site.url("/g/hill-2-800-0")];
    let mut names = Vec::new();
    for u in &urls {
        let id = a.dl.add(std::slice::from_ref(u)).remove(0).unwrap().id;
        a.idle();
        names.push(a.dl.job(&id).unwrap().name.unwrap());
    }
    a.lib
        .apply(
            &Edit::Batch(vec![
                Edit::Tags(vec![(names[0].clone(), vec!["blue".into(), "water".into()])]),
                Edit::Note(names[0].clone(), "the first one".into()),
                Edit::Hide(vec![(names[1].clone(), true)]),
                Edit::Collections(vec![mezzotint_core::collections::Collection {
                    id: "abcdefgh".into(),
                    name: "Trips".into(),
                    galleries: names.clone(),
                }]),
            ]),
            NOW,
        )
        .unwrap();
    a.dl.watch(&urls[1], 24, true).unwrap();
    let before = a.pictures();
    assert_eq!(before.values().map(BTreeMap::len).sum::<usize>(), 5, "{before:?}");

    let sync = d.path().join("sync");
    std::fs::create_dir(&sync).unwrap();
    set_dir(&a.lib, &sync).unwrap();
    set_passphrase(&a.lib, PASS).unwrap();
    let Written::Wrote { path, .. } = write_if_changed(&a.lib, NOW, false).unwrap() else {
        panic!()
    };
    let c = read_file(&path, PASS).unwrap();
    let s = c.summary();
    assert_eq!(
        (s.galleries, s.with_source, s.pictures, s.subscriptions),
        (2, 2, 5, 1),
        "{s:?}"
    );

    // a fresh library on another machine
    let b = engine(&d.path().join("b"));
    let applied = rebuild::apply(&b.lib, &b.dl, &c, NOW).unwrap();
    assert_eq!(applied.made.len(), 2);
    assert_eq!(applied.subscriptions, 1);
    assert!(applied.undo.is_some());
    let hits = site.hits().len();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(site.hits().len(), hits, "apply asks the site for nothing");
    for name in &applied.made {
        b.dl.repair(name).unwrap();
    }
    b.idle();
    assert_eq!(b.pictures(), before, "every picture back, byte for byte");

    let marks = b.lib.gallery_marks().unwrap();
    let by_title: BTreeMap<String, String> = b
        .lib
        .every_gallery()
        .unwrap()
        .into_iter()
        .map(|g| (g.title, g.name))
        .collect();
    let first = a
        .lib
        .every_gallery()
        .unwrap()
        .into_iter()
        .find(|g| g.name == names[0])
        .unwrap();
    let rebuilt = b
        .lib
        .every_gallery()
        .unwrap()
        .into_iter()
        .find(|g| g.title == first.title)
        .unwrap();
    assert_eq!(rebuilt.tags, ["blue", "water"]);
    assert_eq!(rebuilt.note.as_deref(), Some("the first one"));
    let second = a
        .lib
        .every_gallery()
        .unwrap()
        .into_iter()
        .find(|g| g.name == names[1])
        .unwrap();
    assert!(marks[&by_title[&second.title]].hide, "hidden again");
    let cols = b.lib.collections().unwrap();
    assert_eq!(cols.len(), 1);
    assert_eq!(cols[0].name, "Trips");
    assert_eq!(cols[0].galleries.len(), 2);
    let watches = b.dl.watches();
    assert_eq!(watches.len(), 1);
    assert_eq!(
        (watches[0].url.as_str(), watches[0].every_hours, watches[0].night_only),
        (urls[1].as_str(), 24, true)
    );
    // the rebuild's address records gave way to the pictures saved from them
    for name in &applied.made {
        let meta: Value =
            serde_json::from_slice(&std::fs::read(b.data.join("images").join(name).join("gallery.json")).unwrap())
                .unwrap();
        assert!(
            meta["files"]
                .as_array()
                .unwrap()
                .iter()
                .all(|f| f.get("file").is_some()),
            "{meta}"
        );
    }

    // the undo sets the made galleries aside and takes the collection back out
    b.lib.apply(&applied.undo.unwrap(), NOW).unwrap();
    b.lib.sync().unwrap();
    assert_eq!(b.lib.every_gallery().unwrap().len(), 0);
    assert_eq!(b.lib.collections().unwrap().len(), 0);
    drop(rt);
}

/// A disk that fails part-way: the gallery made before it is still reported, with an undo for it and the reason in
/// plain words, so the window can queue its Repair and offer Undo; the rest isn't made.
#[test]
fn partial_rebuild_keeps_what_it_made() {
    use mezzotint_core::fsio::{Fault, Faults, Op};
    cheap();
    let d = tempfile::tempdir().unwrap();
    let b = engine(d.path());
    let mut c = one_gallery();
    for t in ["Hill", "Wood"] {
        let mut g = c.galleries[0].clone();
        g.title = t.into();
        c.galleries.push(g);
    }
    c.collections.push(rebuild::Collection {
        name: "Trips".into(),
        galleries: vec![0, 1, 2],
    });
    let faults = Faults::under(&b.data.join("images"));
    // the first gallery.json goes through; the second fails, as on a full disk
    faults.add(&[Op::Open], 1, None, Fault::Full);
    let applied = rebuild::apply(&b.lib, &b.dl, &c, NOW).unwrap();
    drop(faults);
    assert_eq!(applied.made.len(), 1, "{applied:?}");
    let failed = applied.failed.clone().unwrap();
    assert!(
        failed.starts_with(char::is_uppercase) && failed.ends_with('.'),
        "{failed}"
    );
    b.lib.sync().unwrap();
    let all = b.lib.every_gallery().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, applied.made[0]);
    let entries: Vec<_> = std::fs::read_dir(b.data.join("images"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .filter(|n| !n.to_string_lossy().starts_with('.'))
        .collect();
    assert_eq!(entries.len(), 1, "no empty folder left behind: {entries:?}");
    b.lib.apply(&applied.undo.unwrap(), NOW).unwrap();
    b.lib.sync().unwrap();
    assert_eq!(b.lib.every_gallery().unwrap().len(), 0);
}

/// Nothing made at all: an error, nothing to undo.
#[test]
fn rebuild_failing_at_once_is_an_error() {
    use mezzotint_core::fsio::{Fault, Faults, Op};
    cheap();
    let d = tempfile::tempdir().unwrap();
    let b = engine(d.path());
    let faults = Faults::under(&b.data.join("images"));
    faults.add(&[Op::Open], 0, None, Fault::Full);
    assert!(rebuild::apply(&b.lib, &b.dl, &one_gallery(), NOW).is_err());
}

/// Downloads queued but not yet a gallery are in the file, and a rebuild queues them again as ordinary downloads,
/// beside the galleries it makes. Both engines are paused: nothing is requested.
#[test]
fn unfinished_downloads_queued_again() {
    cheap();
    let d = tempfile::tempdir().unwrap();
    let a = engine(&d.path().join("a"));
    a.dl.set_paused_all(true);
    let made = rebuild::apply(&a.lib, &a.dl, &one_gallery(), NOW).unwrap();
    assert_eq!((made.made.len(), made.downloads), (1, 0));
    let urls = [
        "https://example.org/g/queued-1".to_string(),
        "https://example.org/g/queued-2".to_string(),
    ];
    assert!(a.dl.add(&urls).iter().all(Result::is_ok));
    let c = contents(&a.lib).unwrap();
    assert_eq!(c.version, rebuild::VERSION);
    assert_eq!(c.galleries.len(), 1);
    let listed: Vec<&str> = c.downloads.iter().map(|d| d.url.as_str()).collect();
    assert_eq!(listed, urls.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(c.summary().downloads, 2);
    // through the sealed file and back
    let back = read(&sealed(&c), PASS).unwrap();
    assert_eq!(back, c);

    let b = engine(&d.path().join("b"));
    b.dl.set_paused_all(true);
    let applied = rebuild::apply(&b.lib, &b.dl, &back, NOW).unwrap();
    assert_eq!((applied.made.len(), applied.downloads), (1, 2));
    let mut queued: Vec<String> = b.dl.snapshot().into_iter().map(|j| j.url).collect();
    queued.sort();
    assert_eq!(queued, urls);
    a.dl.shutdown();
    b.dl.shutdown();
}

// ---- collages (ADR 0039) ----

/// A collage of `source` made into `lib`; its gallery's folder.
fn collage_of(lib: &OpenLibrary, source: &str, recipe: &mezzotint_core::collage::Recipe) -> String {
    let all: &dyn Fn(&str, &str, &mut image::RgbaImage) -> bool = &|_, _, _| true;
    let pictures = mezzotint_core::collage::make(lib, source, recipe, all, &|_| {}, &|| false).unwrap();
    let a = lib
        .apply(
            &Edit::Collage {
                source: source.into(),
                title: "Beta collages".into(),
                recipe: Box::new(recipe.clone()),
                pictures,
                into: None,
            },
            NOW,
        )
        .unwrap();
    let Edit::TrashGalleries(made) = a.undo else { panic!() };
    made[0].clone()
}

fn small_recipe() -> mezzotint_core::collage::Recipe {
    mezzotint_core::collage::Recipe {
        count: 1,
        pieces: 2,
        seed: 5,
        canvas: mezzotint_core::collage::Canvas::Custom { w: 640, h: 640 },
        ..Default::default()
    }
}

#[test]
fn rebuild_v3_round_trips_collages() {
    let (_d, lib) = library("plain");
    lib.apply(&Edit::Hide(vec![("beta".into(), true)]), NOW).unwrap();
    lib.set_shown(mezzotint_core::shown::Shown {
        reveal: true,
        safe_only: false,
    });
    let r = small_recipe();
    collage_of(&lib, "beta", &r);
    let c = contents(&lib).unwrap();
    assert_eq!(c.version, 3);
    assert!(
        c.galleries.iter().all(|g| g.title != "Beta collages"),
        "a collage gallery has nothing to fetch: not a gallery here"
    );
    let beta = c.galleries.iter().position(|g| g.title == "Beta Gallery").unwrap();
    assert_eq!(
        c.collages,
        vec![rebuild::Collage {
            title: "Beta collages".into(),
            source: Some(beta),
            recipe: r,
            hidden: true,
            safe: false,
        }]
    );
    assert_eq!(read(&sealed(&c), PASS).unwrap(), c);
}

#[test]
fn rebuild_v2_still_reads() {
    cheap();
    let mut v = serde_json::to_value(one_gallery()).unwrap();
    v["version"] = json!(2);
    v.as_object_mut().unwrap().remove("collages");
    let bytes = seal(&serde_json::to_vec(&v).unwrap(), &RebuildKey::new(PASS).unwrap());
    let c = read(&bytes, PASS).unwrap();
    assert_eq!((c.version, c.collages.len(), c.galleries.len()), (2, 0, 1));
}

#[test]
fn rebuilt_collage_is_empty_with_recipe() {
    cheap();
    let d = tempfile::tempdir().unwrap();
    let b = engine(d.path());
    b.dl.set_paused_all(true);
    let mut c = one_gallery();
    let r = small_recipe();
    c.collages = vec![
        rebuild::Collage {
            title: "Sea collages".into(),
            source: Some(0),
            recipe: r.clone(),
            hidden: true,
            safe: true,
        },
        rebuild::Collage {
            title: "Lost collages".into(),
            source: Some(7),
            recipe: r.clone(),
            hidden: false,
            safe: false,
        },
    ];
    let applied = rebuild::apply(&b.lib, &b.dl, &c, NOW).unwrap();
    assert_eq!(
        (applied.made.len(), applied.collages.len(), applied.failed.as_deref()),
        (1, 2, None)
    );
    b.lib.sync().unwrap();
    let all = b.lib.every_gallery().unwrap();
    let sea = all.iter().find(|g| g.title == "Sea collages").unwrap();
    assert_eq!(sea.count, 0, "empty, for Make again");
    assert_eq!(
        mezzotint_core::collage::read_recipe(&b.lib, &sea.name).unwrap(),
        Some((Some(applied.made[0].clone()), r.clone()))
    );
    let lost = all.iter().find(|g| g.title == "Lost collages").unwrap();
    assert_eq!(
        mezzotint_core::collage::read_recipe(&b.lib, &lost.name).unwrap(),
        Some((None, r))
    );
    let marks = b.lib.gallery_marks().unwrap();
    assert_eq!((marks[&sea.name].hide, marks[&sea.name].safe), (true, true));
    // the undo takes the collage galleries too
    b.lib.apply(&applied.undo.unwrap(), NOW).unwrap();
    b.lib.sync().unwrap();
    assert_eq!(b.lib.every_gallery().unwrap().len(), 0);
}

/// Turned off: nothing more is written, the key is forgotten, and the files already written stay and still open.
#[test]
fn turn_off_keeps_the_files() {
    cheap();
    let (d, lib) = library("plain");
    let dir = d.path().join("sync");
    std::fs::create_dir(&dir).unwrap();
    set_dir(&lib, &dir).unwrap();
    set_passphrase(&lib, PASS).unwrap();
    write_if_changed(&lib, NOW, true).unwrap();
    let files = || {
        std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect::<Vec<_>>()
    };
    let before = files();
    assert_eq!(before.len(), 1);
    rebuild::turn_off(&lib).unwrap();
    let s = rebuild::settings(&lib).unwrap();
    assert!(!s.ready() && s.dir.is_none() && !s.has_passphrase, "{s:?}");
    let _ = write_if_changed(&lib, NOW + 1000, true);
    assert_eq!(files(), before);
    read_file(&before[0], PASS).unwrap();
}
