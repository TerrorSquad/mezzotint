//! The near-copy index: hashes from the own table, seeded read-only from `hashes.json`, computed otherwise; and the
//! nearest picture within the threshold.
#![allow(clippy::unwrap_used)]

use image::codecs::png::PngEncoder;
use image::{DynamicImage, RgbImage};
use mezzotint_core::download::similar::{DHASHED, NearIndex, NearPicture, near_index, nearest, pixels};
use mezzotint_core::download::store::{Prepared, store_picture};
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::write_stored;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::UNIX_EPOCH;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn key(k: Option<&str>) -> Option<Key> {
    k.map(|k| Key::parse(k).unwrap())
}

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
    OpenLibrary::open(data.to_path_buf(), &|_| None, key(k)).unwrap()
}

/// A PNG with a pattern `seed` picks, so each one hashes differently.
fn picture(seed: u32) -> Vec<u8> {
    let img = RgbImage::from_fn(64, 48, |x, y| {
        let v = u8::try_from((x * (seed + 3) + y * (seed * 7 + 1)) % 256).unwrap();
        image::Rgb([v, v.wrapping_mul(3), 255 - v])
    });
    let mut out = Vec::new();
    DynamicImage::ImageRgb8(img)
        .write_with_encoder(PngEncoder::new(&mut out))
        .unwrap();
    out
}

fn store(lib: &OpenLibrary, gallery: &str, bytes: Vec<u8>) -> String {
    let p = Prepared {
        bytes,
        mime: "image/png".into(),
        width: Some(64),
        height: Some(48),
    };
    store_picture(lib, gallery, &p, "https://example.com/a.png")
        .unwrap()
        .file
}

/// Node's `mtimeMs` and size of a file, as the reference writes them into `hashes.json`.
fn m_s(path: &Path) -> (f64, u64) {
    let meta = std::fs::metadata(path).unwrap();
    let d = meta.modified().unwrap().duration_since(UNIX_EPOCH).unwrap();
    #[allow(clippy::cast_precision_loss)]
    (
        d.as_secs() as f64 * 1000.0 + f64::from(d.subsec_nanos()) / 1e6,
        meta.len(),
    )
}

fn hashed() -> usize {
    DHASHED.load(Ordering::Relaxed)
}

fn seeds_from_hashes_json(k: Option<&str>) {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), k);
    let lib = open(&data, k);
    let fresh = store(&lib, "a", picture(1));
    let stale = store(&lib, "a", picture(2));
    let gallery = data.join("images/a");
    let (fm, fs) = m_s(&gallery.join(&fresh));
    let (sm, ss) = m_s(&gallery.join(&stale));
    let seed = json!({
        fresh.clone(): { "h": "f0f0f0f0f0f0f0f0", "m": fm, "s": fs },
        stale.clone(): { "h": "0f0f0f0f0f0f0f0f", "m": sm - 5.0, "s": ss },
    });
    let cache = gallery.join("hashes.json");
    write_stored(&cache, &serde_json::to_vec(&seed).unwrap(), key(k).as_ref()).unwrap();
    let before = (
        std::fs::read(&cache).unwrap(),
        std::fs::metadata(&cache).unwrap().modified().unwrap(),
    );

    let n = hashed();
    let idx = near_index(&lib, 6, &Stop::new()).unwrap().unwrap();
    assert_eq!(hashed() - n, 1, "only the stale one is decoded");
    let hash_of = |f: &str| idx.pictures.iter().find(|p| p.file == f).unwrap().hash.clone();
    assert_eq!(hash_of(&fresh), "f0f0f0f0f0f0f0f0", "the seed is used");
    let real = mezzotint_core::ports::dhash::dhash(&picture(2)).unwrap();
    assert_eq!(hash_of(&stale), real, "a stale m is hashed again");
    assert_eq!((idx.threshold, idx.pictures.len()), (6, 2));
    assert_eq!(idx.pictures[0].width, Some(64));

    let after = (
        std::fs::read(&cache).unwrap(),
        std::fs::metadata(&cache).unwrap().modified().unwrap(),
    );
    assert!(before == after, "hashes.json is never written");
}

#[test]
fn near_index_seeds_from_hashes_json() {
    seeds_from_hashes_json(None);
    seeds_from_hashes_json(Some(K1));
}

#[test]
fn near_index_reuses_own_table() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let lib = open(&data, None);
    let one = store(&lib, "a", picture(3));
    store(&lib, "b", picture(3)); // the same file in another gallery
    store(&lib, "b", picture(4));
    let broken = store(&lib, "b", b"not a picture at all".to_vec());
    std::fs::write(data.join("images/b/abcdefabcdef.mp4"), b"video").unwrap();

    let n = hashed();
    let idx = near_index(&lib, 4, &Stop::new()).unwrap().unwrap();
    assert_eq!(hashed() - n, 3, "the shared file once, the other, the broken one");
    // a file that didn't read is left out; videos aren't hashed
    assert_eq!(idx.pictures.len(), 3);
    assert!(
        idx.pictures
            .iter()
            .all(|p| p.file != broken && p.file != "abcdefabcdef.mp4")
    );
    assert_eq!(idx.pictures.iter().filter(|p| p.file == one).count(), 2);

    let n = hashed();
    assert_eq!(near_index(&lib, 4, &Stop::new()).unwrap().unwrap(), idx);
    assert_eq!(hashed() - n, 0, "a second call hashes nothing, not even the broken one");
    assert_eq!(near_index(&lib, 0, &Stop::new()).unwrap(), None);
}

#[test]
fn near_index_honours_stop() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let lib = open(&data, None);
    store(&lib, "a", picture(6));
    store(&lib, "a", picture(7));
    let stop = Stop::new();
    stop.stop(StopWhy::Shutdown);
    let n = hashed();
    assert_eq!(near_index(&lib, 4, &stop).unwrap(), None, "stopped: no index");
    assert_eq!(hashed() - n, 0, "no picture hashed after the stop");
    // nothing recorded as unreadable: a later run hashes both
    let n = hashed();
    assert_eq!(near_index(&lib, 4, &Stop::new()).unwrap().unwrap().pictures.len(), 2);
    assert_eq!(hashed() - n, 2);
}

#[test]
fn hashes_survive_index_version_bump() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let lib = open(&data, None);
    store(&lib, "a", picture(5));
    near_index(&lib, 4, &Stop::new()).unwrap();
    drop(lib);
    let db = rusqlite::Connection::open(data.join("mezzotint/index.db")).unwrap();
    db.execute_batch("PRAGMA user_version = 1").unwrap();
    drop(db);
    let lib = open(&data, None);
    let n = hashed();
    assert_eq!(near_index(&lib, 4, &Stop::new()).unwrap().unwrap().pictures.len(), 1);
    assert_eq!(
        hashed() - n,
        0,
        "the hashes table is kept when the pictures are dropped"
    );
}

fn near(file: &str, hash: &str) -> NearPicture {
    NearPicture {
        gallery: "g".into(),
        file: file.into(),
        width: Some(10),
        height: None,
        hash: hash.into(),
    }
}

#[test]
fn nearest_threshold() {
    let idx = NearIndex {
        threshold: 2,
        pictures: vec![near("flat", "0000000000000003"), near("busy", "f0f0f0f0f0f0f0f0")],
    };
    assert_eq!(nearest(&idx, "f0f0f0f0f0f0f0f1").unwrap().file, "busy");
    assert_eq!(nearest(&idx, "f0f0f0f0f0f0f0ff").map(|p| &p.file), None, "4 bits away");
    // flat on either side: every flat colour looks alike
    assert_eq!(nearest(&idx, "0000000000000007"), None);
    assert_eq!(nearest(&idx, "0000000000000001"), None);
    assert_eq!(pixels(Some(10), None), 0);
    assert_eq!(pixels(Some(10), Some(20)), 200);
}
