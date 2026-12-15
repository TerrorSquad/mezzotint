//! Shared test helpers: the checked-in fixtures (tests/fixtures) and hand-built pictures.
#![allow(dead_code, clippy::unwrap_used)]
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

pub mod ways_in;
pub use ways_in::{eagle_library, gallery_dl_folder, hydrus_folder};

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A file in tests/fixtures.
pub fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Copies a fixture library (tests/fixtures/library-plain, written plain, or library-keyed, sealed under K1 with
/// 10-character gallery ids) to `dest`, with every file's and folder's time as it was written (git keeps none).
/// They stand for libraries already on disk.
pub fn fixture_library(name: &str, dest: &Path) {
    let src = fixture(&format!("library-{name}"));
    copy_dir(&src, dest);
    let times = std::fs::read_to_string(fixture(&format!("library-{name}.mtimes"))).unwrap();
    for line in times.lines() {
        let (path, secs) = line.split_once('\t').unwrap();
        let t = UNIX_EPOCH + Duration::from_secs_f64(secs.parse().unwrap());
        std::fs::File::open(dest.join(path)).unwrap().set_modified(t).unwrap();
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

/// PNG chunk checksums, for pictures built by hand.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in bytes {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 == 1 { (c >> 1) ^ 0xedb8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// Rewrites a PNG's IHDR size (and its CRC): the header lies about the picture.
pub fn png_sized(mut png: Vec<u8>, w: u32, h: u32) -> Vec<u8> {
    png[16..20].copy_from_slice(&w.to_be_bytes());
    png[20..24].copy_from_slice(&h.to_be_bytes());
    let crc = crc32(&png[12..29]);
    png[29..33].copy_from_slice(&crc.to_be_bytes());
    png
}

/// The library's cookie jar (`<data>/mezzotint/cookies.json`, sealed with `key`) holding one cookie for `site`.
pub fn jar_cookie(data: &Path, key: Option<&mezzotint_core::key::Key>, site: &str, name: &str, value: &str) {
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    let doc = serde_json::json!({ site: { "cookies": [{ "name": name, "value": value, "domain": site, "path": "/",
        "expires": -1, "httpOnly": false, "secure": false, "sameSite": "Lax" }] } });
    mezzotint_core::stored::write_stored(&data.join("mezzotint/cookies.json"), doc.to_string().as_bytes(), key)
        .unwrap();
}
