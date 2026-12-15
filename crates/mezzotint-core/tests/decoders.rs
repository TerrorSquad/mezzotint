//! Decoder plugins' core side (M25, ADR 0025 decision 3): the routing table (magic first, then extension, never a
//! format Mezzotint reads itself, first installed wins), the caps a decoder's answer is held to before anything is
//! built, thumbnails only through an on decoder, and import taking a claimed extension only while one is on. The
//! plugin runtime's side (a real sandboxed decoder) is in mezzotint-plugins' `tests/decoders.rs`.
#![allow(clippy::unwrap_used, clippy::case_sensitive_file_extension_comparisons)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mezzotint_core::decoders::{Claim, DecodeError, Decoded, Decoders, Magic, Route, Table, check};
use mezzotint_core::import::{Mode, plan_import_claiming};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::thumbs::Size;
use mezzotint_core::verify::Progress;

fn no_env(_: &str) -> Option<String> {
    None
}

fn claim(plugin: &str, decoder: &str, ext: &[&str], magic: &[(usize, &[u8])]) -> Claim {
    Claim {
        plugin: plugin.into(),
        plugin_name: plugin.to_uppercase(),
        decoder: decoder.into(),
        extensions: ext.iter().map(|e| (*e).to_owned()).collect(),
        magic: magic
            .iter()
            .map(|(offset, bytes)| Magic {
                offset: *offset,
                bytes: bytes.to_vec(),
            })
            .collect(),
    }
}

fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(4, 3, image::Rgb([1, 2, 3]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn magic_beats_extension() {
    let table = Table::new(vec![
        claim("by-ext", "raw", &["toy"], &[]),
        claim("by-magic", "toy", &[], &[(4, b"TOY!")]),
    ]);
    let r = table.route("abcdef012345.toy", b"\0\0\0\0TOY!rest").unwrap();
    assert_eq!(
        r.plugin, "by-magic",
        "a magic match wins over an earlier extension claim"
    );
    let r = table.route("abcdef012345.toy", b"nothing known").unwrap();
    assert_eq!(r.plugin, "by-ext", "no magic: the extension");
    assert!(table.route("abcdef012345.zzz", b"nothing known").is_none());
    // magic past the first 64 bytes never matches
    let far = Table::new(vec![claim("far", "far", &[], &[(64, b"X")])]);
    let mut head = vec![0u8; 80];
    head[64] = b'X';
    assert!(far.route("abcdef012345.bin", &head).is_none());
}

#[test]
fn builtin_formats_never_routed() {
    // a plugin claiming JPEG and PNG by extension and by magic, and everything at offset 0
    let table = Table::new(vec![claim(
        "greedy",
        "all",
        &["jpg", "jpeg", "png", "webp", "gif", "tif", "jxl", "mp4", "toy"],
        &[(0, b"\x89PNG"), (0, b"\xff\xd8")],
    )]);
    let jpeg = {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(2, 2, image::Rgb([9, 9, 9]))
            .write_to(&mut out, image::ImageFormat::Jpeg)
            .unwrap();
        out.into_inner()
    };
    assert!(table.route("abcdef012345.png", &png()).is_none());
    assert!(
        table.route("abcdef012345.toy", &png()).is_none(),
        "PNG bytes under another name"
    );
    assert!(table.route("abcdef012345.jpg", &jpeg).is_none());
    assert!(
        table.route("abcdef012345.jpg", b"not really").is_none(),
        "a built-in extension"
    );
    assert!(table.route("abcdef012345.mp4", b"video").is_none());
    assert!(table.route("abcdef012345.toy", b"toy").is_some());
    assert_eq!(
        table.extensions(),
        BTreeSet::from(["toy".to_owned()]),
        "only claims outside Mezzotint's own kinds are offered to import"
    );
}

#[test]
fn first_installed_claim_wins() {
    let table = Table::new(vec![
        claim("first", "a", &["toy"], &[(0, b"TOY")]),
        claim("second", "b", &["toy"], &[(0, b"TOY")]),
    ]);
    assert_eq!(table.route("abcdef012345.toy", b"TOY").unwrap().plugin, "first");
    assert_eq!(table.route("abcdef012345.toy", b"???").unwrap().plugin, "first");
    assert_eq!(
        table.also_claimed(),
        vec![("second".to_owned(), "b".to_owned(), "FIRST".to_owned())],
        "the other claim is shown, never switched to silently"
    );
}

#[test]
fn decoded_size_mismatch_refused() {
    let short = Decoded {
        width: 4,
        height: 4,
        rgba: vec![0; 15],
    };
    assert_eq!(check(short), Err(DecodeError::SizeMismatch));
    let long = Decoded {
        width: 1,
        height: 1,
        rgba: vec![0; 5],
    };
    assert_eq!(check(long), Err(DecodeError::SizeMismatch));
    let empty = Decoded {
        width: 0,
        height: 9,
        rgba: Vec::new(),
    };
    assert_eq!(check(empty), Err(DecodeError::Empty));
    let fine = check(Decoded {
        width: 2,
        height: 1,
        rgba: vec![1, 2, 3, 4, 5, 6, 7, 8],
    })
    .unwrap();
    assert_eq!(fine.get_pixel(1, 0).0, [5, 6, 7, 8]);
}

#[test]
fn decoded_over_max_pixels_refused() {
    let d = Decoded {
        width: 40_000,
        height: 40_000,
        rgba: vec![0; 16],
    };
    assert_eq!(check(d), Err(DecodeError::TooManyPixels));
    // u32::MAX squared can't overflow the maths
    let d = Decoded {
        width: u32::MAX,
        height: u32::MAX,
        rgba: Vec::new(),
    };
    assert_eq!(check(d), Err(DecodeError::TooManyPixels));
}

#[test]
fn decoded_over_max_alloc_refused() {
    // within the pixel cap, but 2 GiB and a bit of RGBA
    let d = Decoded {
        width: 32_768,
        height: 16_385,
        rgba: vec![0; 16],
    };
    assert_eq!(check(d), Err(DecodeError::TooLarge));
}

/// A port whose one decoder ("toy", `.toy` or `TOY!` at 0) answers with what the test put in, counting its calls.
struct Fake {
    table: Table,
    answer: Mutex<Result<Decoded, DecodeError>>,
    calls: Mutex<Vec<Option<u32>>>,
}

impl Fake {
    fn new(answer: Result<Decoded, DecodeError>) -> Arc<Fake> {
        Arc::new(Fake {
            table: Table::new(vec![claim("toys", "toy", &["toy"], &[(0, b"TOY!")])]),
            answer: Mutex::new(answer),
            calls: Mutex::new(Vec::new()),
        })
    }
}

impl Decoders for Fake {
    fn route(&self, name: &str, head: &[u8]) -> Option<Route> {
        self.table.route(name, head)
    }
    fn extensions(&self) -> BTreeSet<String> {
        self.table.extensions()
    }
    fn call(&self, _: &Route, _: &[u8], max_side: Option<u32>) -> Result<Decoded, DecodeError> {
        self.calls.lock().unwrap().push(max_side);
        self.answer.lock().unwrap().clone()
    }
}

/// 8x8 RGBA no file should ever hold: each byte its own.
fn pattern() -> Decoded {
    Decoded {
        width: 8,
        height: 8,
        rgba: (0..=255u8).map(|b| b.wrapping_mul(97).wrapping_add(13)).collect(),
    }
}

/// A plain library and a folder to import: `Toys/one.toy` (a toy picture), `Toys/two.png`.
fn setup(root: &Path) -> (OpenLibrary, PathBuf) {
    let data = root.join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    let src = root.join("Toys");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("one.toy"), b"TOY!0123456789").unwrap();
    std::fs::write(src.join("two.png"), png()).unwrap();
    (lib, src)
}

/// The import with the decoders set now; the gallery made and its file names.
fn import(lib: &OpenLibrary, src: &Path) -> (String, Vec<String>) {
    let claimed = lib.decoders().map_or_else(BTreeSet::new, |d| d.extensions());
    let plan = plan_import_claiming(src, &claimed).unwrap();
    let report = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
    let gallery = report.made[0].clone();
    let mut files: Vec<String> = std::fs::read_dir(lib.paths().images_dir.join(&gallery))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n != "gallery.json")
        .collect();
    files.sort();
    (gallery, files)
}

#[test]
fn import_takes_claimed_extension() {
    let tmp = tempfile::tempdir().unwrap();
    let (lib, src) = setup(tmp.path());
    lib.set_decoders(Some(Fake::new(Ok(pattern()))));
    let (gallery, files) = import(&lib, &src);
    assert_eq!(files.len(), 2, "{files:?}");
    let toy = files
        .iter()
        .find(|f| f.ends_with(".toy"))
        .expect("the toy picture came in");
    // stored as it came, never converted
    assert_eq!(lib.picture_bytes(&gallery, toy).unwrap(), b"TOY!0123456789");
    assert_eq!(&toy[..12], &mezzotint_core::key::content_id(b"TOY!0123456789", None));
}

#[test]
fn import_refuses_unclaimed_extension() {
    let tmp = tempfile::tempdir().unwrap();
    let (lib, src) = setup(tmp.path());
    // no decoder: only today's kinds
    let (_, files) = import(&lib, &src);
    assert!(files.iter().all(|f| f.ends_with(".png")), "{files:?}");
    // a claimed extension whose bytes are a built-in format isn't taken as the plugin's
    std::fs::write(src.join("one.toy"), png()).unwrap();
    std::fs::write(src.join("two.png"), b"not a png").unwrap();
    lib.set_decoders(Some(Fake::new(Ok(pattern()))));
    let claimed = lib.decoders().unwrap().extensions();
    let plan = plan_import_claiming(&src, &claimed).unwrap();
    // the decoder went between the plan and the import: its claim isn't taken on its promise
    lib.set_decoders(None);
    let report = lib.import(&plan, Mode::Copy, true, &Progress::default()).unwrap();
    assert_eq!(report.imported, 0, "{report:?}");
}

#[test]
fn no_decoder_no_thumbnail() {
    let tmp = tempfile::tempdir().unwrap();
    let (lib, src) = setup(tmp.path());
    let fake = Fake::new(Ok(pattern()));
    lib.set_decoders(Some(fake.clone()));
    let (gallery, files) = import(&lib, &src);
    let toy = files.iter().find(|f| f.ends_with(".toy")).unwrap();
    lib.set_decoders(None);
    assert!(lib.thumbnail(&gallery, toy, Size::Normal).is_err());
    let thumb = mezzotint_core::thumbs::thumb_path(lib.paths(), &gallery, toy, Size::Normal);
    assert!(!thumb.exists(), "no thumbnail is written without a decoder");
    // a failing decoder writes nothing either
    let failing = Fake::new(Err(DecodeError::Failed("no".into())));
    lib.set_decoders(Some(failing));
    assert!(lib.thumbnail(&gallery, toy, Size::Normal).is_err());
    assert!(!thumb.exists());
    // a lying one neither
    lib.set_decoders(Some(Fake::new(Ok(Decoded {
        width: 4,
        height: 4,
        rgba: vec![0; 15],
    }))));
    assert!(lib.thumbnail(&gallery, toy, Size::Normal).is_err());
    assert!(!thumb.exists());
}

#[test]
fn thumbnail_made_after_decoder_on() {
    let tmp = tempfile::tempdir().unwrap();
    let (lib, src) = setup(tmp.path());
    let fake = Fake::new(Ok(pattern()));
    lib.set_decoders(Some(fake.clone()));
    let (gallery, files) = import(&lib, &src);
    let toy = files.iter().find(|f| f.ends_with(".toy")).unwrap();
    lib.set_decoders(None);
    assert!(lib.thumbnail(&gallery, toy, Size::Normal).is_err());
    lib.set_decoders(Some(fake.clone()));
    let webp = lib.thumbnail(&gallery, toy, Size::Normal).unwrap();
    let img = image::load_from_memory(&webp).unwrap();
    assert_eq!((img.width(), img.height()), (8, 8), "never enlarged");
    assert_eq!(
        *fake.calls.lock().unwrap(),
        vec![Some(mezzotint_core::decoders::THUMB_MAX_SIDE)],
        "asked once, at the reduced size"
    );
    // made once: the next asks read it back
    lib.thumbnail(&gallery, toy, Size::Normal).unwrap();
    lib.thumbnail(&gallery, toy, Size::Lqip).unwrap();
    assert_eq!(fake.calls.lock().unwrap().len(), 1);
    // a PNG never goes to the plugin
    let png_file = files.iter().find(|f| f.ends_with(".png")).unwrap();
    lib.thumbnail(&gallery, png_file, Size::Normal).unwrap();
    assert_eq!(fake.calls.lock().unwrap().len(), 1);
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

#[test]
fn decoded_bytes_never_written() {
    let tmp = tempfile::tempdir().unwrap();
    let (lib, src) = setup(tmp.path());
    lib.set_decoders(Some(Fake::new(Ok(pattern()))));
    let (gallery, files) = import(&lib, &src);
    let toy = files.iter().find(|f| f.ends_with(".toy")).unwrap();
    lib.thumbnail(&gallery, toy, Size::Double).unwrap();
    let rgba = pattern().rgba;
    let mut all = Vec::new();
    walk(tmp.path(), &mut all);
    for f in all {
        let bytes = std::fs::read(&f).unwrap();
        assert!(
            !bytes.windows(32).any(|w| rgba.windows(32).any(|r| r == w)),
            "{} holds the decoded pixels",
            f.display()
        );
    }
    // and nothing in the routing and caps writes at all
    let code = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/decoders.rs")).unwrap();
    for word in ["std::fs", "write_stored", "File::create", "tracing::"] {
        assert!(!code.contains(word), "decoders.rs names {word}");
    }
}
