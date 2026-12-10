//! The duplicate finder: resized and recompressed copies pair with their original, flat and unrelated pictures
//! don't, the same file in two galleries is an identical pair, "not the same" hides a pair (sealed with a key), a
//! stop records nothing.
#![allow(clippy::unwrap_used)]

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{DynamicImage, Rgb, RgbImage};
use mezzotint_core::download::similar::DHASHED;
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::duplicates::{NEAR_BITS, Pair, pairs_within};
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::write_stored;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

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

fn png(img: &RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    DynamicImage::ImageRgb8(img.clone())
        .write_with_encoder(PngEncoder::new(&mut out))
        .unwrap();
    out
}

fn jpeg(img: &RgbImage, quality: u8) -> Vec<u8> {
    let mut out = Vec::new();
    DynamicImage::ImageRgb8(img.clone())
        .write_with_encoder(JpegEncoder::new_with_quality(&mut out, quality))
        .unwrap();
    out
}

/// Soft blobs `seed` places, so a resize or recompress keeps the dHash and each seed hashes differently.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn scene(seed: u32, width: u32, height: u32) -> RgbImage {
    let s = seed as f32;
    RgbImage::from_fn(width, height, |x, y| {
        let (u, v) = (x as f32 / width as f32 * 6.0, y as f32 / height as f32 * 6.0);
        let red = ((u * (1.0 + s * 0.7)).sin() + (v * (1.3 + s * 0.4) + s).cos()) * 60.0 + 128.0;
        let green = ((u + v) * (0.5 + s * 0.3)).sin() * 100.0 + 128.0;
        Rgb([red as u8, green as u8, (255.0 - red) as u8])
    })
}

/// Writes `bytes` as `<n as 12 hex>.<ext>` in `gallery` (sealed with the key).
fn put(data: &Path, k: Option<&str>, gallery: &str, n: u32, ext: &str, bytes: &[u8]) -> String {
    let dir = data.join("images").join(gallery);
    std::fs::create_dir_all(&dir).unwrap();
    let file = format!("{n:012x}.{ext}");
    write_stored(&dir.join(&file), bytes, key(k).as_ref()).unwrap();
    file
}

fn pairs(lib: &OpenLibrary) -> Vec<Pair> {
    lib.duplicate_pairs(&Stop::new()).unwrap().unwrap()
}

fn names(p: &Pair) -> (&str, &str) {
    (p.a.1.as_str(), p.b.1.as_str())
}

fn pairs_found(k: Option<&str>) {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), k);
    let original = scene(1, 320, 240);
    let o = put(&data, k, "g", 1, "png", &png(&original));
    let small = DynamicImage::ImageRgb8(original.clone()).resize_exact(160, 120, image::imageops::FilterType::Triangle);
    let resized = put(&data, k, "g", 2, "png", &png(&small.to_rgb8()));
    let recompressed = put(&data, k, "h", 3, "jpg", &jpeg(&original, 40));
    put(&data, k, "g", 4, "png", &png(&scene(7, 320, 240)));
    put(
        &data,
        k,
        "g",
        5,
        "png",
        &png(&RgbImage::from_pixel(50, 50, Rgb([200, 30, 30]))),
    );
    put(
        &data,
        k,
        "h",
        6,
        "png",
        &png(&RgbImage::from_pixel(80, 40, Rgb([30, 30, 200]))),
    );
    let lib = open(&data, k);
    let found = pairs(&lib);
    let mut got: Vec<(&str, &str)> = found.iter().map(names).collect();
    got.sort_unstable();
    let mut want = vec![
        (o.as_str(), resized.as_str()),
        (o.as_str(), recompressed.as_str()),
        (resized.as_str(), recompressed.as_str()),
    ];
    want.sort_unstable();
    assert_eq!(got, want, "only the copies pair: {found:?}");
    assert!(found.iter().all(|p| p.distance <= NEAR_BITS && !p.identical));
    assert!(
        found.windows(2).all(|w| w[0].distance <= w[1].distance),
        "closest first"
    );
    let rec = found
        .iter()
        .find(|p| p.b.1 == recompressed || p.a.1 == recompressed)
        .unwrap();
    assert!(rec.a.0 == "h" || rec.b.0 == "h", "each picture with its gallery");
}

#[test]
fn pairs_found_plain() {
    pairs_found(None);
}

#[test]
fn pairs_found_keyed() {
    pairs_found(Some(K1));
}

#[test]
fn identical_across_galleries() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let bytes = png(&scene(2, 200, 150));
    let f = put(&data, None, "a", 1, "png", &bytes);
    put(&data, None, "b", 1, "png", &bytes);
    // a flat picture copied is still the same file
    let flat = png(&RgbImage::from_pixel(30, 30, Rgb([9, 9, 9])));
    let g = put(&data, None, "a", 2, "png", &flat);
    put(&data, None, "c", 2, "png", &flat);
    let lib = open(&data, None);
    let found = pairs(&lib);
    let want = |file: &str, other: &str| Pair {
        a: ("a".into(), file.into()),
        b: (other.into(), file.into()),
        distance: 0,
        identical: true,
    };
    assert_eq!(found, vec![want(&f, "b"), want(&g, "c")]);
}

fn not_same_hides(k: Option<&str>) {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), k);
    let original = scene(3, 320, 240);
    let a = put(&data, k, "g", 1, "png", &png(&original));
    let b = put(&data, k, "h", 2, "jpg", &jpeg(&original, 50));
    let lib = open(&data, k);
    assert_eq!(pairs(&lib).len(), 1);
    let pair = (("h".to_string(), b.clone()), ("g".to_string(), a.clone()));
    lib.set_not_same(std::slice::from_ref(&pair), true).unwrap();
    assert_eq!(pairs(&lib), vec![], "marked: hidden");

    let file = data.join("mezzotint/not-same.json");
    let raw = std::fs::read(&file).unwrap();
    let text = String::from_utf8_lossy(&raw);
    if k.is_some() {
        assert!(!text.contains(&a) && !text.contains("pairs"), "sealed: {text}");
    } else {
        let v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        let (lo, hi) = if a < b { (&a, &b) } else { (&b, &a) };
        assert_eq!(
            v,
            serde_json::json!({ "pairs": [[lo, hi]] }),
            "file names sorted, no galleries"
        );
    }

    // a gallery renamed: still dismissed, by file name
    std::fs::rename(data.join("images/h"), data.join("images/h2")).unwrap();
    let lib = open(&data, k);
    assert_eq!(pairs(&lib), vec![]);

    let pair = (("h2".to_string(), b), ("g".to_string(), a));
    lib.set_not_same(&[pair], false).unwrap();
    assert_eq!(pairs(&lib).len(), 1, "cleared: shown again");
}

#[test]
fn not_same_hides_plain() {
    not_same_hides(None);
}

#[test]
fn not_same_hides_keyed() {
    not_same_hides(Some(K1));
}

#[test]
fn set_not_same_refuses_bad_names() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let lib = open(&data, None);
    let bad = (
        ("g".to_string(), "../x".to_string()),
        ("g".to_string(), "000000000001.png".to_string()),
    );
    assert!(lib.set_not_same(&[bad], true).is_err());
    assert!(!data.join("mezzotint/not-same.json").exists());
}

#[test]
fn stop_records_nothing_partial() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    for n in 0..4 {
        put(&data, None, "g", n, "png", &png(&scene(n, 64, 48)));
    }
    let lib = open(&data, None);
    let stop = Stop::new();
    stop.stop(StopWhy::Shutdown);
    let before = DHASHED.load(Ordering::Relaxed);
    assert_eq!(lib.duplicate_pairs(&stop).unwrap(), None, "stopped: no pairs");
    assert_eq!(DHASHED.load(Ordering::Relaxed), before, "nothing hashed after the stop");
    assert!(!data.join("mezzotint/not-same.json").exists());
    // nothing was recorded as hashed (or as unreadable): all four are hashed now
    let before = DHASHED.load(Ordering::Relaxed);
    assert!(lib.duplicate_pairs(&Stop::new()).unwrap().is_some());
    assert_eq!(DHASHED.load(Ordering::Relaxed) - before, 4);
}

/// `MEZZOTINT_BENCH=1 cargo nextest run --release -p mezzotint-core --test duplicates --run-ignored only`
#[test]
#[ignore = "bench: release build"]
fn bench_duplicates_50k() {
    // generated hashes (xorshift), with a near copy of every 100th
    let mut x = 0x9e37_79b9_7f4a_7c15_u64;
    let mut hashes: Vec<u64> = (0..50_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        })
        .collect();
    for i in (0..50_000).step_by(100) {
        hashes[i + 1] = hashes[i] ^ 0b1011;
    }
    let mut times = Vec::new();
    for _ in 0..3 {
        let t = std::time::Instant::now();
        let pairs = pairs_within(&hashes, NEAR_BITS, &Stop::new()).unwrap();
        times.push(t.elapsed());
        assert!(pairs.len() >= 500);
    }
    times.sort();
    eprintln!("duplicates over 50k hashes: median {:?}", times[1]);
    assert!(times[1].as_secs_f64() < 5.0, "{:?}", times[1]);
}
