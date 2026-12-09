//! What a granted plugin reaches in the library (M24 Task 5): handles per call, listings that never show a hidden
//! gallery (not even during a reveal; only safe ones in Safe mode), plain picture bytes under caps, and writes
//! collected into one undoable edit applied only when the call ends cleanly. The prebuilt sample and the example
//! plugins run end to end through `PluginHost`.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use mezzotint_core::edits::Edit;
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::is_sealed;
use mezzotint_core::shown::Shown;
use mezzotint_core::stored::write_stored;
use mezzotint_plugins::Permission;
use mezzotint_plugins::caps::{ImportSource, LibraryCaps, ReadCaps};
use mezzotint_plugins::grants;
use mezzotint_plugins::host::{HostError, On, PluginHost, Run};
use mezzotint_plugins::runtime::{CallError, Capabilities, Error, Limits};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const NOW: u64 = 1_800_000_000_000;

fn png(w: u32, h: u32, seed: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([seed, u8::try_from(x % 256).unwrap(), u8::try_from(y % 256).unwrap()])
    });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn name(i: usize) -> String {
    format!("{:012x}.png", 0x00ab_c000 + i)
}

/// A gallery `g` titled `title` with pictures of the sizes given (named `name(base + i)`).
fn gallery(data: &Path, key: Option<&Key>, g: &str, title: &str, base: usize, sizes: &[(u32, u32)]) {
    let dir = data.join("images").join(g);
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    for (i, &(w, h)) in sizes.iter().enumerate() {
        let f = name(base + i);
        write_stored(&dir.join(&f), &png(w, h, u8::try_from(base + i).unwrap()), key).unwrap();
        files.push(serde_json::json!({"file": f, "offset": i, "via": "test", "width": w, "height": h}));
    }
    let meta = serde_json::json!({"title": title, "sources": [{"url": format!("https://{g}.example.org/g/1?x=secret")}], "files": files});
    write_stored(&dir.join("gallery.json"), meta.to_string().as_bytes(), key).unwrap();
}

struct Lib {
    _d: tempfile::TempDir,
    data: PathBuf,
    open: Arc<OpenLibrary>,
    host: PluginHost,
}

/// `land` (two landscapes), `port` (a portrait), `hid` (hidden), `safe` (marked safe).
fn library(keyed: bool) -> Lib {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let key = keyed.then(|| Key::parse(K1).unwrap());
    if let Some(k) = &key {
        write_stored(&data.join("key-check"), b"stillroom-key-check-v1", Some(k)).unwrap();
    }
    gallery(&data, key.as_ref(), "land", "Landscapes", 0, &[(40, 20), (30, 20)]);
    gallery(&data, key.as_ref(), "port", "Portrait", 10, &[(20, 40)]);
    gallery(&data, key.as_ref(), "hid", "Hidden", 20, &[(40, 20)]);
    gallery(&data, key.as_ref(), "safe", "Safe", 30, &[(40, 20)]);
    let lib = Arc::new(OpenLibrary::open(data.clone(), &|_| None, key).unwrap());
    lib.sync().unwrap();
    lib.apply(&Edit::Hide(vec![("hid".into(), true)]), NOW).unwrap();
    lib.apply(&Edit::Safe(vec![("safe".into(), true)]), NOW).unwrap();
    let host = PluginHost::new(Arc::clone(&lib)).unwrap();
    Lib {
        _d: d,
        data,
        open: lib,
        host,
    }
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()
}

fn example(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins/examples/dist")
            .join(name),
    )
    .unwrap()
}

fn install(l: &Lib, bytes: Vec<u8>, granted: &[Permission]) {
    let granted: BTreeSet<Permission> = granted.iter().copied().collect();
    grants::install(l.host.runtime(), bytes)
        .unwrap()
        .commit(&l.open, &granted, false)
        .unwrap();
}

const READ_WRITE: &[Permission] = &[
    Permission::LibraryRead,
    Permission::PicturesRead,
    Permission::LibraryWrite,
];

fn titles(caps: &mut LibraryCaps) -> BTreeSet<String> {
    caps.galleries(String::new())
        .unwrap()
        .into_iter()
        .map(|g| g.title)
        .collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(ToString::to_string).collect()
}

fn on_pictures(list: &[(&str, String)]) -> On {
    On::Pictures(list.iter().map(|(g, f)| ((*g).to_string(), f.clone())).collect())
}

fn action(id: &str, on: On) -> Run {
    Run::Action { action: id.into(), on }
}

#[test]
fn plugin_never_lists_hidden() {
    let l = library(false);
    let mut caps = LibraryCaps::new(Arc::clone(&l.open));
    assert_eq!(titles(&mut caps), set(&["Landscapes", "Portrait", "Safe"]));
    let matching: BTreeSet<String> = caps
        .galleries("Hidden".into())
        .unwrap()
        .into_iter()
        .map(|g| g.title)
        .collect();
    assert!(matching.is_empty(), "a query can't reach it either");
    // a handle for the hidden gallery, as a target would be minted, reads nothing
    let h = caps.gallery_handle("hid");
    assert_eq!(caps.describe_gallery(h).map(|_| ()), Err(Error::UnknownHandle));
    assert_eq!(caps.pictures(h).map(|_| ()), Err(Error::UnknownHandle));
    let p = caps.picture_handle("hid", &name(20));
    assert_eq!(caps.read_picture(p).map(|_| ()), Err(Error::UnknownHandle));
    // the site's name only
    let land = caps.galleries("Landscapes".into()).unwrap().pop().unwrap();
    assert_eq!(land.site.as_deref(), Some("example.org"), "the site, not the address");
}

#[test]
fn reveal_not_passed_to_plugins() {
    let l = library(false);
    l.open.set_shown(Shown {
        reveal: true,
        safe_only: false,
    });
    assert!(
        l.open.galleries().unwrap().iter().any(|g| g.name == "hid"),
        "the window sees it"
    );
    let mut caps = LibraryCaps::new(Arc::clone(&l.open));
    assert_eq!(titles(&mut caps), set(&["Landscapes", "Portrait", "Safe"]));
    install(&l, fixture("sample.wasm"), READ_WRITE);
    let got = l
        .host
        .call("sample", action("tag-landscape", on_pictures(&[("hid", name(20))])));
    assert!(matches!(got, Err(HostError::NotShown)), "{got:?}");
    let got = l.host.call(
        "sample",
        action("tag-landscape", on_pictures(&[("land", name(0)), ("hid", name(20))])),
    );
    assert!(
        matches!(got, Err(HostError::NotShown)),
        "one hidden refuses the whole selection"
    );
}

#[test]
fn safe_mode_applies_to_plugins() {
    let l = library(false);
    l.open.set_shown(Shown {
        reveal: true,
        safe_only: true,
    });
    let mut caps = LibraryCaps::new(Arc::clone(&l.open));
    assert_eq!(titles(&mut caps), set(&["Safe"]));
    install(&l, fixture("sample.wasm"), READ_WRITE);
    let got = l
        .host
        .call("sample", action("tag-landscape", on_pictures(&[("land", name(0))])));
    assert!(matches!(got, Err(HostError::NotShown)), "{got:?}");
}

#[test]
fn handles_die_with_call() {
    let l = library(false);
    let mut first = LibraryCaps::new(Arc::clone(&l.open));
    let handles: Vec<u64> = first
        .galleries(String::new())
        .unwrap()
        .iter()
        .map(|g| g.handle)
        .collect();
    let pictures: Vec<u64> = first.pictures(handles[0]).unwrap().iter().map(|p| p.handle).collect();
    assert!(first.describe_gallery(handles[0]).is_ok());
    let mut next = LibraryCaps::new(Arc::clone(&l.open));
    for h in handles {
        assert_eq!(next.describe_gallery(h).map(|_| ()), Err(Error::UnknownHandle));
    }
    for p in pictures {
        assert_eq!(next.read_picture(p).map(|_| ()), Err(Error::UnknownHandle));
    }
    assert_eq!(next.describe_gallery(0).map(|_| ()), Err(Error::UnknownHandle));
    assert_eq!(next.describe_gallery(u64::MAX).map(|_| ()), Err(Error::UnknownHandle));
}

#[test]
fn pictures_read_is_plain_bytes() {
    let l = library(true);
    let file = l.data.join("images/land").join(name(0));
    assert!(is_sealed(&std::fs::read(&file).unwrap()), "sealed on disk");
    let mut caps = LibraryCaps::new(Arc::clone(&l.open));
    let h = caps.picture_handle("land", &name(0));
    assert_eq!(caps.read_picture(h).unwrap(), png(40, 20, 0), "the plain picture");
    let info = caps.describe_picture(h).unwrap();
    assert_eq!((info.width, info.height, info.kind.as_str()), (40, 20, "png"));
}

#[test]
fn pictures_read_caps() {
    let l = library(false);
    let one = u64::try_from(png(40, 20, 0).len()).unwrap();
    let mut caps = LibraryCaps::new(Arc::clone(&l.open)).with_read_caps(ReadCaps {
        per_picture: one - 1,
        per_call: u64::MAX,
    });
    let h = caps.picture_handle("land", &name(0));
    assert_eq!(
        caps.read_picture(h).map(|_| ()),
        Err(Error::TooLarge),
        "over the picture cap"
    );
    let mut caps = LibraryCaps::new(Arc::clone(&l.open)).with_read_caps(ReadCaps {
        per_picture: u64::MAX,
        per_call: one + 10,
    });
    let h = caps.picture_handle("land", &name(0));
    assert!(caps.read_picture(h).is_ok());
    assert_eq!(
        caps.read_picture(h).map(|_| ()),
        Err(Error::TooLarge),
        "over the call's cap"
    );
    assert_eq!(ReadCaps::default().per_picture, 128 << 20);
    assert_eq!(ReadCaps::default().per_call, 2 << 30);
}

#[test]
fn ungranted_call_denied() {
    let l = library(false);
    install(&l, fixture("sample.wasm"), &[]);
    let land = on_pictures(&[("land", name(0))]);
    let got = l.host.call("sample", action("tag-landscape", land.clone()));
    assert!(
        matches!(&got, Err(HostError::Call(CallError::Plugin(said))) if said.contains("denied")),
        "nothing granted: the plugin sees denied and carries on to its own error: {got:?}"
    );
    grants::grant(&l.open, "sample", Permission::LibraryRead).unwrap();
    let got = l.host.call("sample", action("tag-landscape", land));
    assert!(
        matches!(&got, Err(HostError::Call(CallError::Plugin(said))) if said.contains("denied")),
        "read granted, write not: {got:?}"
    );
    // misbehave writes without a grant: denied, no trap, nothing to apply
    install(&l, fixture("misbehave.wasm"), &[]);
    let got = l.host.call(
        "misbehave",
        action("write-ungranted", on_pictures(&[("land", name(0))])),
    );
    assert!(
        matches!(&got, Err(HostError::Call(CallError::Plugin(said))) if said.contains("denied")),
        "{got:?}"
    );
    assert!(l.open.picture_tags("land").unwrap().is_empty(), "nothing written");
}

#[test]
fn off_damaged_and_unknown_refused() {
    let l = library(false);
    install(&l, fixture("sample.wasm"), READ_WRITE);
    let land = on_pictures(&[("land", name(0))]);
    assert!(matches!(
        l.host.call("nope", action("x", land.clone())),
        Err(HostError::NotInstalled)
    ));
    assert!(matches!(
        l.host.call("sample", action("no-such", land.clone())),
        Err(HostError::NoSuch)
    ));
    assert!(matches!(
        l.host
            .call("sample", action("tag-landscape", On::Galleries(vec!["land".into()]))),
        Err(HostError::NoSuch)
    ));
    grants::set_on(&l.open, "sample", false).unwrap();
    assert!(matches!(
        l.host.call("sample", action("tag-landscape", land.clone())),
        Err(HostError::Off)
    ));
    grants::set_on(&l.open, "sample", true).unwrap();
    l.host.refuse(Some("Locked"));
    assert!(
        matches!(l.host.call("sample", action("tag-landscape", land.clone())), Err(HostError::Refused(r)) if r == "Locked")
    );
    l.host.refuse(None);
    std::fs::write(l.data.join("stillroom/plugins/sample.wasm"), b"changed").unwrap();
    assert!(matches!(
        l.host.call("sample", action("tag-landscape", land)),
        Err(HostError::Damaged)
    ));
}

#[test]
fn one_call_one_undo() {
    let l = library(false);
    install(&l, fixture("sample.wasm"), READ_WRITE);
    let on = on_pictures(&[("land", name(0)), ("land", name(1)), ("port", name(10))]);
    let edit = l.host.call("sample", action("tag-landscape", on)).unwrap().unwrap();
    assert!(matches!(edit, Edit::Batch(_)), "one edit: {edit:?}");
    let a = l.open.apply(&edit, NOW).unwrap();
    let tags = l.open.picture_tags("land").unwrap();
    assert_eq!(tags.len(), 2);
    assert!(tags.values().all(|t| t == &["landscape".to_string()]));
    assert!(
        l.open.picture_tags("port").unwrap().is_empty(),
        "the portrait isn't tagged"
    );
    l.open.apply(&a.undo, NOW).unwrap();
    assert!(
        l.open.picture_tags("land").unwrap().is_empty(),
        "one undo takes the whole call back"
    );
}

#[test]
fn add_picture_sealed_and_undone() {
    let l = library(true);
    install(&l, fixture("sample.wasm"), READ_WRITE);
    let before = l.open.pictures("land").unwrap().len();
    let edit = l
        .host
        .call("sample", action("mirror-copy", on_pictures(&[("land", name(0))])))
        .unwrap()
        .unwrap();
    let a = l.open.apply(&edit, NOW).unwrap();
    let after = l.open.pictures("land").unwrap();
    assert_eq!(after.len(), before + 1);
    let new = after.iter().find(|p| p.file != name(0) && p.file != name(1)).unwrap();
    assert_eq!((new.width, new.height), (Some(40), Some(20)));
    let path = l.data.join("images/land").join(&new.file);
    assert!(is_sealed(&std::fs::read(&path).unwrap()), "sealed with the key");
    let plain = l.open.picture_bytes("land", &new.file).unwrap();
    let mirrored = image::load_from_memory(&plain).unwrap().to_rgb8();
    let original = image::load_from_memory(&png(40, 20, 0)).unwrap().fliph().to_rgb8();
    assert_eq!(mirrored, original, "the plugin's mirror");
    l.open.apply(&a.undo, NOW).unwrap();
    assert_eq!(l.open.pictures("land").unwrap().len(), before, "undo sets it aside");
    assert!(
        path.with_file_name(format!("{}.deleted", new.file)).is_file(),
        "never deleted"
    );
}

#[test]
fn crop_example_adds_and_undo_removes() {
    let l = library(false);
    install(
        &l,
        example("crop.wasm"),
        &[
            Permission::LibraryRead,
            Permission::PicturesRead,
            Permission::LibraryWrite,
        ],
    );
    let edit = l
        .host
        .call("crop", action("crop-square", on_pictures(&[("land", name(0))])))
        .unwrap()
        .unwrap();
    let a = l.open.apply(&edit, NOW).unwrap();
    let pictures = l.open.pictures("land").unwrap();
    assert_eq!(pictures.len(), 3);
    assert!(
        pictures.iter().any(|p| (p.width, p.height) == (Some(20), Some(20))),
        "a square"
    );
    l.open.apply(&a.undo, NOW).unwrap();
    assert_eq!(l.open.pictures("land").unwrap().len(), 2);
    // already square: nothing to apply
    let none = l
        .host
        .call("crop", action("trim-borders", on_pictures(&[("land", name(0))])))
        .unwrap();
    assert!(none.is_none(), "{none:?}");
}

#[test]
fn add_picture_rejects_non_picture() {
    let l = library(false);
    let mut caps = LibraryCaps::new(Arc::clone(&l.open));
    let g = caps.gallery_handle("land");
    assert_eq!(
        caps.add_picture(g, b"<html>".to_vec(), "x.png".into()),
        Err(Error::Invalid)
    );
    assert_eq!(caps.add_picture(g, vec![0; 16], "x.png".into()), Err(Error::Invalid));
    assert_eq!(caps.add_picture(g, png(4, 4, 1), "x.png".into()), Ok(()));
    // no new gallery outside an importer
    assert_eq!(caps.new_gallery("New".into()), Err(Error::Denied));
}

#[test]
fn trap_applies_nothing() {
    let l = library(false);
    // a large plain picture: tiny as a PNG, 3000 x 3000 x 4 bytes once decoded
    gallery(&l.data, None, "big", "Big", 40, &[(3000, 3000)]);
    l.open.sync().unwrap();
    install(&l, fixture("sample.wasm"), READ_WRITE);
    let before: Vec<_> = ["land", "big"]
        .iter()
        .map(|g| l.open.pictures(g).unwrap().len())
        .collect();
    let limits = Limits {
        deadline: Duration::from_secs(30),
        memory: 24 << 20,
    };
    // the first copy is collected, then the second picture's decode passes the memory cap
    let got = l.host.call_with(
        "sample",
        action("mirror-copy", on_pictures(&[("land", name(0)), ("big", name(40))])),
        limits,
    );
    assert!(matches!(got, Err(HostError::Call(CallError::Memory))), "{got:?}");
    let after: Vec<_> = ["land", "big"]
        .iter()
        .map(|g| l.open.pictures(g).unwrap().len())
        .collect();
    assert_eq!(before, after, "nothing applied");
}

/// A zip archive of stored (uncompressed) entries.
fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    fn crc32(b: &[u8]) -> u32 {
        let mut c = 0xffff_ffff_u32;
        for &x in b {
            c ^= u32::from(x);
            for _ in 0..8 {
                c = if c & 1 == 1 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 };
            }
        }
        !c
    }
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, data) in entries {
        let offset = u32::try_from(out.len()).unwrap();
        let (crc, size, n) = (
            crc32(data),
            u32::try_from(data.len()).unwrap(),
            u16::try_from(name.len()).unwrap(),
        );
        out.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        central.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&n.to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let at = u32::try_from(out.len()).unwrap();
    let count = u16::try_from(entries.len()).unwrap();
    let size = u32::try_from(central.len()).unwrap();
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    out
}

/// Every file under `dir` with its bytes.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(snapshot(&p));
        } else {
            out.push((p.clone(), std::fs::read(&p).unwrap_or_default()));
        }
    }
    out.sort();
    out
}

#[test]
fn cbz_import_makes_a_gallery() {
    let l = library(true);
    install(&l, example("cbz-import.wasm"), &[Permission::LibraryWrite]);
    let src = tempfile::tempdir().unwrap();
    let (p2, p10) = (png(8, 8, 2), png(8, 8, 10));
    std::fs::write(
        src.path().join("My Comic.cbz"),
        zip(&[("page10.png", &p10), ("page2.png", &p2), ("notes.txt", b"hi")]),
    )
    .unwrap();
    let before = snapshot(src.path());
    let run = Run::Import {
        importer: "cbz".into(),
        source: src.path().to_path_buf(),
    };
    let edit = l.host.call("cbz-import", run).unwrap().unwrap();
    let galleries_before = l.open.galleries().unwrap().len();
    let a = l.open.apply(&edit, NOW).unwrap();
    let made = l
        .open
        .galleries()
        .unwrap()
        .into_iter()
        .find(|g| g.title == "My Comic")
        .unwrap();
    assert_eq!(made.count, 2);
    let order: Vec<Vec<u8>> = l
        .open
        .pictures(&made.name)
        .unwrap()
        .iter()
        .map(|p| l.open.picture_bytes(&made.name, &p.file).unwrap())
        .collect();
    let first = image::load_from_memory(&order[0]).unwrap().to_rgb8();
    assert_eq!(first.get_pixel(0, 0).0[0], 2, "page2 before page10");
    assert_eq!(snapshot(src.path()), before, "the source untouched");
    l.open.apply(&a.undo, NOW).unwrap();
    assert_eq!(l.open.galleries().unwrap().len(), galleries_before, "undo trashes it");
}

#[test]
fn importer_adds_free_names() {
    let l = library(false);
    install(&l, fixture("sample.wasm"), READ_WRITE);
    let mut made = Vec::new();
    for seed in [1, 2] {
        let src = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("list.txt"), "Land\na.png\n").unwrap();
        std::fs::write(src.path().join("a.png"), png(10, 10, 100 + seed)).unwrap();
        let run = Run::Import {
            importer: "list-txt".into(),
            source: src.path().to_path_buf(),
        };
        let edit = l.host.call("sample", run).unwrap().unwrap();
        let a = l.open.apply(&edit, NOW).unwrap();
        let Edit::Batch(parts) = a.undo else { panic!() };
        let Some(Edit::TrashGalleries(names)) = parts.first() else {
            panic!("{parts:?}")
        };
        made.extend(names.clone());
    }
    assert_eq!(made.len(), 2);
    assert!(
        !made.contains(&"land".to_string()),
        "never over an existing gallery: {made:?}"
    );
    assert_ne!(made[0], made[1]);
    let land = l
        .open
        .galleries()
        .unwrap()
        .into_iter()
        .filter(|g| g.title == "Land")
        .count();
    assert_eq!(land, 2);
    assert!(
        l.open
            .galleries()
            .unwrap()
            .iter()
            .any(|g| g.name == "land" && g.title == "Landscapes")
    );
}

#[test]
fn importer_never_touches_source() {
    let l = library(false);
    install(&l, fixture("sample.wasm"), READ_WRITE);
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("list.txt"), "Kept\nb.png\n").unwrap();
    std::fs::write(src.path().join("b.png"), png(12, 10, 77)).unwrap();
    let before = snapshot(src.path());
    let run = Run::Import {
        importer: "list-txt".into(),
        source: src.path().to_path_buf(),
    };
    let edit = l.host.call("sample", run).unwrap().unwrap();
    l.open.apply(&edit, NOW).unwrap();
    assert_eq!(snapshot(src.path()), before);
    // no source path recorded anywhere in the library
    let where_from = src.path().to_string_lossy().into_owned();
    for (_, bytes) in snapshot(&l.data) {
        assert!(!String::from_utf8_lossy(&bytes).contains(&where_from));
    }
}

#[test]
fn import_source_no_path_above_pick() {
    let outer = tempfile::tempdir().unwrap();
    std::fs::write(outer.path().join("secret.txt"), b"secret").unwrap();
    let pick = outer.path().join("pick");
    std::fs::create_dir_all(pick.join("sub")).unwrap();
    std::fs::write(pick.join("a.png"), b"a").unwrap();
    std::fs::write(pick.join("sub/b.png"), b"b").unwrap();
    std::fs::write(pick.join(".hidden"), b"h").unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outer.path().join("secret.txt"), pick.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(outer.path(), pick.join("up")).unwrap();
    }
    let s = ImportSource::open(&pick).unwrap();
    let names: Vec<String> = s.entries().into_iter().map(|e| e.name).collect();
    assert_eq!(
        names,
        ["a.png", "sub/b.png"],
        "relative names, links and hidden files skipped"
    );
    assert_eq!(s.read("sub/b.png").unwrap(), b"b");
    for bad in [
        "../secret.txt",
        "link.txt",
        "up/secret.txt",
        "/etc/passwd",
        "sub/../a.png",
        ".hidden",
    ] {
        assert_eq!(s.read(bad), Err(Error::Invalid), "{bad}");
    }
    // a picked file: only itself
    let one = ImportSource::open(&pick.join("a.png")).unwrap();
    assert_eq!(one.entries().len(), 1);
    assert_eq!(one.read("a.png").unwrap(), b"a");
    assert_eq!(one.read("sub/b.png"), Err(Error::Invalid));
}

#[test]
fn manifest_reads_without_compiling() {
    let m = mezzotint_plugins::runtime::read_manifest(&fixture("sample.wasm")).unwrap();
    assert_eq!((m.id.as_str(), m.name.as_str()), ("sample", "Sample"));
    assert!(mezzotint_plugins::runtime::read_manifest(b"not wasm").is_err());
}

#[test]
fn sample_net_call_denied_without_grant() {
    let l = library(false);
    let fetch = || {
        l.host
            .call("sample", action("fetch-page", On::Galleries(vec!["land".into()])))
    };
    let denied = |got: &Result<Option<Edit>, HostError>| matches!(got, Err(HostError::Call(CallError::Plugin(said))) if said == "net denied");
    install(&l, fixture("sample.wasm"), &[Permission::UiMenu]);
    let got = fetch();
    assert!(denied(&got), "net not granted: denied, no trap: {got:?}");
    // net granted, but no host ticked, and an engine to go through: still denied, before any request
    let env: mezzotint_core::download::queue::Env = Arc::new(|_: &str| None);
    let dl = mezzotint_core::download::queue::Downloads::start(Arc::clone(&l.open), env, l.data.clone()).unwrap();
    l.host.set_downloads(Some(Arc::clone(&dl)));
    grants::grant(&l.open, "sample", Permission::Net).unwrap();
    let p = grants::Installed::read(&l.open).unwrap().get("sample").unwrap().clone();
    assert_eq!(p.asked_hosts, set(&["example.org"]));
    assert!(p.net_hosts.is_empty());
    let got = fetch();
    assert!(denied(&got), "no host granted: {got:?}");
    // the host granted but no engine (locked, closed): denied too
    grants::grant_host(&l.open, "sample", "example.org").unwrap();
    l.host.set_downloads(None);
    let got = fetch();
    assert!(denied(&got), "no engine: {got:?}");
}
