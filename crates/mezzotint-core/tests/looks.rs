//! The `looks` table and the searches: the indexer resumes and redoes stale rows, colour / words / like-this / image
//! searches rank as Help says, hidden pictures stay out, a dropped picture is never written, rows are sealed.
#![allow(clippy::unwrap_used)]

use crate::common;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{DynamicImage, Rgb, RgbImage};
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::colours::{Closeness, dominant};
use mezzotint_core::looks::model::DIM;
use mezzotint_core::looks::{LIMIT, LookSearch, Progress, Vectors};
use mezzotint_core::sealed::seal;
use mezzotint_core::stored::write_stored;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, SystemTime};

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const RED: [u8; 3] = [220, 20, 20];
const BLUE: [u8; 3] = [20, 20, 220];

fn key(k: Option<&str>) -> Option<Key> {
    k.map(|k| Key::parse(k).unwrap())
}

fn data(root: &Path, k: Option<&str>) -> PathBuf {
    let data = root.join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    if let Some(k) = key(k) {
        std::fs::write(data.join("key-check"), seal(b"stillroom-key-check-v1", k.content())).unwrap();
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

/// `share` of the picture (its left part) in `a`, the rest in `b`.
fn split(a: [u8; 3], share: f32, b: [u8; 3]) -> RgbImage {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cut = (100.0 * share).round() as u32;
    RgbImage::from_fn(100, 100, |x, _| Rgb(if x < cut { a } else { b }))
}

/// A pattern `seed` picks, so each one hashes differently.
fn pattern(seed: u32) -> RgbImage {
    RgbImage::from_fn(160, 120, |x, y| {
        let v = u8::try_from((x * (seed + 3) + y * (seed * 7 + 1)) % 256).unwrap();
        Rgb([v, v.wrapping_mul(3), 255 - v])
    })
}

/// Writes a picture as `<n as 12 hex>.<ext>` in `gallery` (sealed with the key).
fn put(data: &Path, k: Option<&str>, gallery: &str, n: u32, ext: &str, bytes: &[u8]) -> String {
    let dir = data.join("images").join(gallery);
    std::fs::create_dir_all(&dir).unwrap();
    let file = format!("{n:012x}.{ext}");
    write_stored(&dir.join(&file), bytes, key(k).as_ref()).unwrap();
    file
}

/// The mean colour as a vector: a stand-in for the model.
fn mean_vector(img: &DynamicImage) -> [f32; DIM] {
    let rgb = img.to_rgb8();
    let mut v = [0.0f32; DIM];
    for p in rgb.pixels() {
        for c in 0..3 {
            v[c] += f32::from(p[c]) + 1.0;
        }
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.map(|x| x / norm)
}

fn index_all(lib: &OpenLibrary) {
    let todo = lib.looks_todo(false).unwrap();
    lib.index_looks(&todo, None, &Progress::default()).unwrap();
}

fn files(hits: &[mezzotint_core::looks::LookHit]) -> Vec<&str> {
    hits.iter().map(|h| h.file.as_str()).collect()
}

#[test]
fn index_looks_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    for n in 0..8u8 {
        put(
            &data,
            None,
            "g",
            u32::from(n),
            "png",
            &png(&RgbImage::from_pixel(20, 20, Rgb([n * 30, 0, 0]))),
        );
    }
    let lib = open(&data, None);
    let calls = AtomicUsize::new(0);
    let progress = Progress::default();
    let embed = |img: &DynamicImage| {
        if calls.fetch_add(1, Ordering::SeqCst) + 1 == 4 {
            progress.stop.store(true, Ordering::SeqCst);
        }
        Some(mean_vector(img))
    };
    let todo = lib.looks_todo(true).unwrap();
    assert_eq!(todo.len(), 8);
    lib.index_looks(&todo, Some(&embed), &progress).unwrap();
    let first = calls.load(Ordering::SeqCst);
    assert!((4..8).contains(&first), "stopped halfway: {first}");
    assert_eq!(progress.done.load(Ordering::SeqCst), first);

    progress.stop.store(false, Ordering::SeqCst);
    let rest = lib.looks_todo(true).unwrap();
    assert_eq!(rest.len(), 8 - first);
    calls.store(100, Ordering::SeqCst);
    lib.index_looks(&rest, Some(&embed), &progress).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst) - 100, 8 - first, "no row computed twice");
    assert_eq!(lib.looks_todo(true).unwrap(), []);
    assert_eq!(lib.load_vectors().unwrap().0.len(), 8);
}

#[test]
fn indexer_stops_on_stop() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    for n in 0..6 {
        put(&data, None, "g", n, "png", &png(&pattern(n)));
    }
    let lib = std::sync::Arc::new(open(&data, None));
    let weak = std::sync::Arc::downgrade(&lib);
    let todo = lib.looks_todo(false).unwrap();
    let progress = std::sync::Arc::new(Progress::default());
    progress.paused.store(true, Ordering::SeqCst);
    let worker = {
        let (lib, progress) = (lib.clone(), progress.clone());
        std::thread::spawn(move || lib.index_looks(&todo, None, &progress))
    };
    std::thread::sleep(std::time::Duration::from_millis(300));
    let asked = Instant::now();
    progress.stop.store(true, Ordering::SeqCst);
    worker.join().unwrap().unwrap();
    assert!(asked.elapsed().as_millis() < 1000, "stops within a pause step");
    assert_eq!(
        progress.done.load(Ordering::SeqCst),
        0,
        "nothing looked at while paused"
    );
    assert_eq!(lib.looks_todo(false).unwrap().len(), 6, "nothing recorded");

    // working, not paused: a stop after the first picture ends the run with the rest left for next time
    let todo = lib.looks_todo(false).unwrap();
    let progress = Progress::default();
    let embed = |_: &DynamicImage| {
        progress.stop.store(true, Ordering::SeqCst);
        None
    };
    lib.index_looks(&todo, Some(&embed), &progress).unwrap();
    let done = progress.done.load(Ordering::SeqCst);
    assert!(
        (1..=mezzotint_core::looks::THREADS).contains(&done),
        "stopped after {done}"
    );
    assert_eq!(lib.looks_todo(false).unwrap().len(), 6 - done, "the rest still to do");
    drop(lib);
    assert!(weak.upgrade().is_none(), "the indexer lets the library go");
}

#[test]
fn model_failure_marked() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    for n in 0..3 {
        put(&data, None, "g", n, "png", &png(&pattern(n)));
    }
    let lib = open(&data, None);
    let todo = lib.looks_todo(true).unwrap();
    let calls = AtomicUsize::new(0);
    let failing = |_: &DynamicImage| {
        calls.fetch_add(1, Ordering::SeqCst);
        None
    };
    lib.index_looks(&todo, Some(&failing), &Progress::default()).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(
        lib.looks_todo(true).unwrap(),
        [],
        "a picture the model failed on isn't decoded again"
    );
    assert!(lib.load_vectors().unwrap().0.is_empty(), "and has no vector");
}

#[test]
fn unplugged_folder_keeps_looks() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let custom = dir.path().join("drive");
    std::fs::create_dir_all(&custom).unwrap();
    let pics = custom.join("pictures");
    let env = {
        let pics = pics.to_str().unwrap().to_string();
        move |k: &str| (k == "MEZZOTINT_IMAGES_DIR").then(|| pics.clone())
    };
    let dir_g = pics.join("g");
    std::fs::create_dir_all(&dir_g).unwrap();
    for n in 0..3u32 {
        std::fs::write(dir_g.join(format!("{n:012x}.png")), png(&pattern(n))).unwrap();
    }
    let lib = OpenLibrary::open(data.clone(), &env, None).unwrap();
    index_all(&lib);
    assert_eq!(lib.looks_todo(false).unwrap(), []);
    // the drive unplugged: refused, nothing pruned
    std::fs::rename(&pics, custom.join("away")).unwrap();
    assert!(matches!(
        lib.looks_todo(false),
        Err(mezzotint_core::paths::LibraryError::Unplugged(_))
    ));
    assert!(lib.prune_looks().is_err());
    std::fs::rename(custom.join("away"), &pics).unwrap();
    assert_eq!(lib.looks_todo(false).unwrap(), [], "every row still there");
}

#[test]
fn trash_purge_prunes_looks() {
    const DAY: u64 = 86_400_000;
    let now = 1_800_000_000_000u64;
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let a = put(&data, None, "g", 1, "png", &png(&pattern(1)));
    put(&data, None, "g", 2, "png", &png(&pattern(2)));
    let lib = open(&data, None);
    let todo = lib.looks_todo(true).unwrap();
    let embed = |img: &DynamicImage| Some(mean_vector(img));
    lib.index_looks(&todo, Some(&embed), &Progress::default()).unwrap();
    assert_eq!(lib.load_vectors().unwrap().0.len(), 2);
    lib.set_aside("g", std::slice::from_ref(&a), now).unwrap();
    let report = lib.purge(now + 31 * DAY, &std::sync::atomic::AtomicBool::new(false));
    assert_eq!(report.pictures, 1);
    let left = lib.load_vectors().unwrap().0;
    assert_eq!(left.len(), 1, "the purged picture's row went with it");
    assert_ne!(left[0].0, a);
}

#[test]
fn looks_errors_are_plain_words() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let lib = open(&data, None);
    let err = lib
        .search_looks(&LookSearch::Words("a cat".into()), None, None, &Stop::new())
        .unwrap_err();
    assert!(
        matches!(&err, mezzotint_core::paths::LibraryError::Looks(t) if *t == err.to_string()),
        "{err:?}"
    );
}

#[test]
fn big_pictures_decoded_one_at_a_time() {
    use mezzotint_core::thumbs::{BIG_PIXELS, big_picture_turn};
    let small = png(&RgbImage::new(4, 4));
    assert!(big_picture_turn(&small).is_none());
    // 6000 × 5000 by its header: 30 megapixels
    let header = common::png_sized(small, 6000, 5000);
    const { assert!(6000 * 5000 > BIG_PIXELS) };
    let turn = big_picture_turn(&header).unwrap();

    // a real big picture in the library: the indexer waits for the turn before decoding it
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let big = image::GrayImage::from_pixel(5200, 5000, image::Luma([90]));
    let mut bytes = Vec::new();
    DynamicImage::ImageLuma8(big)
        .write_with_encoder(PngEncoder::new(&mut bytes))
        .unwrap();
    put(&data, None, "g", 1, "png", &bytes);
    let lib = std::sync::Arc::new(open(&data, None));
    let todo = lib.looks_todo(false).unwrap();
    let progress = std::sync::Arc::new(Progress::default());
    let worker = {
        let (lib, progress) = (lib.clone(), progress.clone());
        std::thread::spawn(move || lib.index_looks(&todo, None, &progress))
    };
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!worker.is_finished(), "waits while another big picture is held");
    assert_eq!(progress.done.load(Ordering::SeqCst), 0);
    drop(turn);
    worker.join().unwrap().unwrap();
    assert_eq!(progress.done.load(Ordering::SeqCst), 1);
    assert_eq!(lib.looks_todo(false).unwrap(), []);
}

#[test]
fn stale_rows_redone() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let a = put(
        &data,
        None,
        "g",
        1,
        "png",
        &png(&RgbImage::from_pixel(20, 20, Rgb(RED))),
    );
    put(
        &data,
        None,
        "g",
        2,
        "png",
        &png(&RgbImage::from_pixel(20, 20, Rgb(BLUE))),
    );
    let lib = open(&data, None);
    index_all(&lib);
    assert_eq!(lib.looks_todo(false).unwrap(), []);
    // same name, new bytes: the red picture is blue now
    std::fs::write(
        data.join("images/g").join(&a),
        png(&RgbImage::from_pixel(30, 30, Rgb(BLUE))),
    )
    .unwrap();
    assert_eq!(lib.looks_todo(false).unwrap(), vec![("g".to_string(), a.clone())]);
    index_all(&lib);
    let blue = lib
        .search_looks(&LookSearch::Colour(BLUE, Closeness::Same), None, None, &Stop::new())
        .unwrap();
    assert_eq!(blue.len(), 2, "the new row holds the new colour");
    // the model coming later: rows without a vector are looked at again
    assert_eq!(lib.looks_todo(true).unwrap().len(), 2);
}

#[test]
fn colour_search_ranks() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let all = put(&data, None, "g", 1, "png", &png(&split(RED, 1.0, BLUE)));
    let most = put(&data, None, "g", 2, "png", &png(&split(RED, 0.6, BLUE)));
    let some = put(&data, None, "g", 3, "png", &png(&split(RED, 0.3, BLUE)));
    put(&data, None, "g", 4, "png", &png(&split(RED, 0.1, BLUE)));
    // a darker red: Similar, not Same
    let near = put(
        &data,
        None,
        "g",
        5,
        "png",
        &png(&RgbImage::from_pixel(50, 50, Rgb([170, 25, 25]))),
    );
    let lib = open(&data, None);
    index_all(&lib);
    let exact = lib
        .search_looks(&LookSearch::Colour(RED, Closeness::Same), None, None, &Stop::new())
        .unwrap();
    assert_eq!(
        files(&exact),
        [&all, &most, &some],
        "biggest share first; 10 % doesn't dominate"
    );
    assert!(exact[0].score > 0.99 && (exact[2].score - 0.3).abs() < 0.02);
    let similar = lib
        .search_looks(&LookSearch::Colour(RED, Closeness::Similar), None, None, &Stop::new())
        .unwrap();
    assert_eq!(
        files(&similar),
        [&all, &near, &most, &some],
        "an equal share: the closer colour first"
    );
    // through the hex form the colour box takes
    let hex = mezzotint_core::looks::colours::parse_hex("#dc1414").unwrap();
    assert_eq!(hex, RED);
}

#[test]
fn words_need_model() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    put(&data, None, "g", 1, "png", &png(&pattern(1)));
    let lib = open(&data, None);
    let err = lib
        .search_looks(&LookSearch::Words("red car at night".into()), None, None, &Stop::new())
        .unwrap_err()
        .to_string();
    assert!(err.contains("needs the look-search model"), "{err}");
    assert!(!err.contains("red car"), "never echoes what was typed: {err}");
}

#[test]
fn like_this_falls_back_to_dhash() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let a = put(&data, None, "g", 1, "jpg", &jpeg(&pattern(1), 92));
    put(&data, None, "g", 2, "jpg", &jpeg(&pattern(5), 92));
    let copy = put(&data, None, "h", 3, "jpg", &jpeg(&pattern(1), 40));
    put(&data, None, "h", 4, "jpg", &jpeg(&pattern(9), 92));
    let lib = open(&data, None);
    for vectors in [None, Some(&Vectors::default())] {
        let hits = lib
            .search_looks(
                &LookSearch::LikeThis("g".into(), a.clone()),
                None,
                vectors,
                &Stop::new(),
            )
            .unwrap();
        assert_eq!(hits.first().map(|h| h.file.as_str()), Some(copy.as_str()), "{hits:?}");
        assert!(hits.iter().all(|h| h.file != a), "not the picture itself");
    }
    // with vectors for it, they rank instead
    index_with_vectors(&lib);
    let vs = lib.load_vectors().unwrap();
    let hits = lib
        .search_looks(
            &LookSearch::LikeThis("g".into(), a.clone()),
            None,
            Some(&vs),
            &Stop::new(),
        )
        .unwrap();
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[0].file, copy);
}

/// A 16×16 grey thumbnail, less its mean: a stand-in for the model that tells patterns apart.
fn thumb_vector(img: &DynamicImage) -> [f32; DIM] {
    let small = img
        .resize_exact(16, 16, image::imageops::FilterType::Triangle)
        .to_luma8();
    let mean = small.pixels().map(|p| f32::from(p[0])).sum::<f32>() / 256.0;
    let mut v = [0.0f32; DIM];
    for (o, p) in v.iter_mut().zip(small.pixels()) {
        *o = f32::from(p[0]) - mean;
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
    v.map(|x| x / norm)
}

fn index_with_vectors(lib: &OpenLibrary) {
    let todo = lib.looks_todo(true).unwrap();
    let embed = |img: &DynamicImage| Some(thumb_vector(img));
    lib.index_looks(&todo, Some(&embed), &Progress::default()).unwrap();
}

#[test]
fn hidden_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let shown = put(&data, None, "g", 1, "png", &png(&split(RED, 1.0, BLUE)));
    let hidden = put(&data, None, "g", 2, "png", &png(&split(RED, 0.8, BLUE)));
    let other = put(&data, None, "g", 3, "png", &png(&pattern(2)));
    write_stored(
        &data.join("images/g/hidden.json"),
        serde_json::to_vec(&[&hidden]).unwrap().as_slice(),
        None,
    )
    .unwrap();
    let lib = open(&data, None);
    index_with_vectors(&lib);
    let red = lib
        .search_looks(&LookSearch::Colour(RED, Closeness::Same), None, None, &Stop::new())
        .unwrap();
    assert_eq!(files(&red), [&shown]);
    let like = lib
        .search_looks(
            &LookSearch::LikeThis("g".into(), other.clone()),
            None,
            None,
            &Stop::new(),
        )
        .unwrap();
    assert!(like.iter().all(|h| h.file != hidden) && like.iter().any(|h| h.file == shown));
}

/// Moves every file's and folder's time an hour back, so the index sees settled galleries (as a real library is).
fn settle(dir: &Path) {
    let then = SystemTime::now() - std::time::Duration::from_secs(3600);
    for path in listing(dir).keys().chain([&dir.to_path_buf()]) {
        std::fs::File::open(path).unwrap().set_modified(then).unwrap();
    }
}

/// Every file under `dir` with its size and time.
fn listing(dir: &Path) -> BTreeMap<PathBuf, (u64, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let meta = e.metadata().unwrap();
            if meta.is_dir() {
                stack.push(e.path());
            }
            out.insert(e.path(), (meta.len(), meta.modified().unwrap()));
        }
    }
    out
}

#[test]
fn dropped_picture_never_written() {
    for k in [None, Some(K1)] {
        let dir = tempfile::tempdir().unwrap();
        let data = data(dir.path(), k);
        let a = put(&data, k, "g", 1, "jpg", &jpeg(&pattern(1), 92));
        put(&data, k, "g", 2, "jpg", &jpeg(&pattern(5), 92));
        settle(&data.join("images"));
        let lib = open(&data, k);
        index_all(&lib);
        // the first near-copy search hashes the library; the dropped picture's comes after
        lib.search_looks(&LookSearch::LikeThis("g".into(), a.clone()), None, None, &Stop::new())
            .unwrap();
        let before = listing(&data);
        let dropped = jpeg(&pattern(1), 50);
        let hits = lib
            .search_looks(&LookSearch::Image(dropped), None, None, &Stop::new())
            .unwrap();
        assert_eq!(hits.first().map(|h| h.file.as_str()), Some(a.as_str()));
        assert_eq!(listing(&data), before, "nothing written, nothing touched");

        let huge = vec![0u8; 65 << 20];
        let err = lib
            .search_looks(&LookSearch::Image(huge), None, None, &Stop::new())
            .unwrap_err();
        assert!(err.to_string().contains("64 MB"), "{err}");
        let started = Instant::now();
        let header = common::png_sized(png(&RgbImage::new(4, 4)), 20_000, 20_000);
        let err = lib
            .search_looks(&LookSearch::Image(header), None, None, &Stop::new())
            .unwrap_err();
        assert!(err.to_string().contains("100 megapixels"), "{err}");
        assert!(started.elapsed().as_millis() < 500, "refused from the header alone");
        assert_eq!(listing(&data), before);
    }
}

#[test]
fn keyed_rows_in_sqlcipher() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), Some(K1));
    let img = RgbImage::from_pixel(40, 40, Rgb(RED));
    let file = put(&data, Some(K1), "g", 0xabc, "png", &png(&img));
    let lib = open(&data, Some(K1));
    index_with_vectors(&lib);
    assert_eq!(
        files(
            &lib.search_looks(&LookSearch::Colour(RED, Closeness::Same), None, None, &Stop::new())
                .unwrap()
        ),
        [&file]
    );
    // the row's colour bytes, as the indexer wrote them
    let (lab, _) = dominant(&DynamicImage::ImageRgb8(img))[0];
    let mut row: Vec<u8> = lab.iter().flat_map(|v| v.to_le_bytes()).collect();
    row.push(255);
    drop(lib);
    let own = data.join("stillroom");
    let mut seen = 0;
    for name in ["index.db", "index.db-wal"] {
        let Ok(bytes) = std::fs::read(own.join(name)) else {
            continue;
        };
        seen += 1;
        assert!(!bytes.starts_with(b"SQLite format 3"), "{name} is plain");
        let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        assert!(!has(&row), "{name} holds the colour row in clear");
        assert!(!has(file.as_bytes()), "{name} holds the file name in clear");
        assert!(!has(b"looks"), "{name} holds the table's name in clear");
    }
    assert!(seen > 0);
}

/// 50k pictures with generated vectors and colours: a words-sized vector search < 150 ms median, colour < 100 ms.
/// `cargo nextest run -p mezzotint-core --test looks --run-ignored only --release --no-capture bench_looks_50k`
#[test]
#[ignore = "bench: release build, about a minute to set up"]
fn bench_looks_50k() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), Some(K1));
    let colours = [RED, BLUE, [20, 200, 20], [240, 240, 240], [30, 30, 30]];
    let mut n = 0u32;
    for g in 0..100 {
        for i in 0..500u32 {
            let c = colours[(i % 5) as usize];
            let img = RgbImage::from_fn(4, 4, |x, _| Rgb(if x < 2 { c } else { colours[(i as usize / 5) % 5] }));
            put(&data, Some(K1), &format!("g{g:03}"), n, "png", &png(&img));
            n += 1;
        }
    }
    let lib = open(&data, Some(K1));
    let todo = lib.looks_todo(true).unwrap();
    // generated vectors: a fixed pseudo-random unit vector per picture
    let seed = AtomicUsize::new(1);
    let embed = |_: &DynamicImage| {
        let mut s = seed.fetch_add(1, Ordering::SeqCst) as u64 * 0x9E37_79B9_7F4A_7C15;
        let mut v = [0.0f32; DIM];
        for x in &mut v {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            #[allow(clippy::cast_precision_loss)]
            {
                *x = (s % 2001) as f32 / 1000.0 - 1.0;
            }
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        Some(v.map(|x| x / norm))
    };
    lib.index_looks(&todo, Some(&embed), &Progress::default()).unwrap();
    let vectors = lib.load_vectors().unwrap();
    assert_eq!(vectors.0.len(), 50_000);
    let median = |q: &LookSearch, vs: Option<&Vectors>| {
        let mut times: Vec<u128> = (0..9)
            .map(|_| {
                let t = Instant::now();
                let hits = lib.search_looks(q, None, vs, &Stop::new()).unwrap();
                assert_eq!(hits.len(), LIMIT);
                t.elapsed().as_millis()
            })
            .collect();
        times.sort_unstable();
        times[4]
    };
    // a words or image search is an embedding then this ranking
    let like = median(
        &LookSearch::LikeThis("g000".into(), format!("{:012x}.png", 7)),
        Some(&vectors),
    );
    let colour = median(&LookSearch::Colour(RED, Closeness::Same), None);
    println!("vector search {like} ms, colour search {colour} ms (medians)");
    assert!(like < 150, "vector search {like} ms");
    assert!(colour < 100, "colour search {colour} ms");
}

#[test]
fn like_this_stops() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    let a = put(&data, None, "g", 1, "jpg", &jpeg(&pattern(1), 92));
    put(&data, None, "g", 2, "jpg", &jpeg(&pattern(1), 60));
    settle(&data.join("images"));
    let lib = open(&data, None);
    // no vectors: More like this reads every dHash, and a Stop ends that with no hits
    let stop = Stop::new();
    stop.stop(StopWhy::Stop);
    let q = LookSearch::LikeThis("g".into(), a);
    assert_eq!(lib.search_looks(&q, None, None, &stop).unwrap().len(), 0);
    assert_eq!(lib.search_looks(&q, None, None, &Stop::new()).unwrap().len(), 1);
}

#[test]
fn looks_survive_index_rebuild() {
    let dir = tempfile::tempdir().unwrap();
    let data = data(dir.path(), None);
    put(&data, None, "g", 1, "jpg", &jpeg(&pattern(1), 92));
    put(&data, None, "g", 2, "jpg", &jpeg(&pattern(5), 92));
    settle(&data.join("images"));
    let lib = open(&data, None);
    index_all(&lib);
    assert_eq!(lib.looks_todo(false).unwrap().len(), 0);
    drop(lib);
    // an index version change rebuilds the pictures from the files; the looks rows stay, and the first round's
    // sync lists the pictures again before its prune, so nothing is looked at again
    let db = rusqlite::Connection::open(data.join("stillroom/index.db")).unwrap();
    db.execute_batch("PRAGMA user_version = 1").unwrap();
    drop(db);
    let lib = open(&data, None);
    assert_eq!(lib.looks_todo(false).unwrap().len(), 0, "every picture still looked at");
}
