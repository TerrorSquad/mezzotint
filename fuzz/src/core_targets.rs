//! The fuzz targets' bodies over mezzotint-core (M32, decision 10). Each takes the fuzzer's bytes and panics only on
//! a real bug: bad input must come back as an error or be ignored, never a panic, and each body asserts what its
//! code promises on top of that. The same file is a module of `fuzz/` (nightly, `cargo fuzz`) and of core's `it`
//! test binary (stable, `fuzz_corpus_replays`), so a found crash stays an ordinary test once its input is a seed.
#![allow(clippy::missing_panics_doc, clippy::unwrap_used)]

use mezzotint_core::library::OpenLibrary;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The search box's text: whatever parses prints back to text that parses to the same query (the saved searches
/// and the filter bar keep only the text).
pub fn query_parse(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else { return };
    if let Ok(q) = mezzotint_core::query::parse(text) {
        let again = q.to_string();
        assert_eq!(
            mezzotint_core::query::parse(&again).as_ref(),
            Ok(&q),
            "{again:?} from {text:?}"
        );
    }
}

/// Every `WHERE` a parsed query compiles to is fixed fragments with bound values (`sql_has_no_user_text`).
pub fn query_sql(data: &[u8]) {
    let Ok(text) = std::str::from_utf8(data) else { return };
    if let Ok(q) = mezzotint_core::query::parse(text) {
        let now = jiff::Timestamp::from_second(1_800_000_000)
            .unwrap()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC);
        if let Err(sql) = mezzotint_core::query_sql::fixed_fragments_only(&q, &now) {
            panic!("user text in the SQL of {text:?}: {sql}");
        }
    }
}

/// A site definition as the owner's `sites/*.toml`: read, then checked.
pub fn site_def(data: &[u8]) {
    use mezzotint_core::download::sites::def;
    let Ok(text) = std::str::from_utf8(data) else { return };
    if let Ok(d) = def::parse(text, def::Source::User(PathBuf::from("fuzz.toml"))) {
        let ids = std::collections::HashSet::from([d.id.clone()]);
        let _ = def::validate(&d, &ids);
    }
}

/// `rules.json` through the library's own reader, then each rule run over the fixture library (a plan only:
/// nothing is written).
pub fn rules(data: &[u8]) {
    let lib = library(&RULES_LIB);
    std::fs::write(lib.paths().own_dir.join("rules.json"), data).unwrap();
    let Ok(rules) = lib.rules() else { return };
    assert!(rules.len() <= mezzotint_core::rules::MAX_RULES);
    let now = jiff::Timestamp::from_second(1_800_000_000)
        .unwrap()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC);
    for rule in &rules {
        assert!(rule.actions.len() <= mezzotint_core::rules::MAX_ACTIONS);
        let _ = mezzotint_core::rules::plan::run_now(rule, lib, &now);
    }
}

/// The metadata readers: a picture's EXIF, XMP and generation text, and `gallery.json` and `labels.json` through
/// the library's readers.
pub fn meta(data: &[u8]) {
    use mezzotint_core::meta_read;
    let _ = meta_read::read(data);
    let _ = meta_read::read_exif_block(data);
    let text = String::from_utf8_lossy(data);
    let _ = meta_read::parse_a1111(&text);
    let _ = meta_read::parse_comfy_prompt(&text);
    let _ = meta_read::parse_novelai(Some(&text), &text);
    let _ = meta_read::parse_invoke(&text);
    let lib = library(&META_LIB);
    let gallery = lib.paths().images_dir.join("alpha");
    std::fs::write(gallery.join("gallery.json"), data).unwrap();
    let _ = mezzotint_core::download::meta::read_meta(lib.paths(), None, "alpha");
    std::fs::write(lib.paths().own_dir.join("labels.json"), data).unwrap();
    let _ = lib.gallery_labels();
    let _ = lib.picture_ratings();
    std::fs::write(lib.paths().own_dir.join("tag-groups.json"), data).unwrap();
    let _ = lib.tag_groups();
}

/// A plugin decoder's answer (`decoders::check`): the first 8 bytes are its width and height, the rest its pixels.
/// Whatever passes is exactly the size it says.
pub fn decoder_output(data: &[u8]) {
    use mezzotint_core::decoders::{Decoded, check};
    if data.len() < 8 {
        return;
    }
    let width = u32::from_le_bytes(data[..4].try_into().unwrap());
    let height = u32::from_le_bytes(data[4..8].try_into().unwrap());
    let rgba = data[8..].to_vec();
    let len = rgba.len();
    if let Ok(img) = check(Decoded { width, height, rgba }) {
        assert_eq!((img.width(), img.height()), (width, height));
        assert_eq!(u64::from(width) * u64::from(height) * 4, len as u64);
    }
}

/// A sealed file opened with a fixed key (`tests/sealed.rs`'s): whole and by ranges. What opens whole is the size
/// `plain_size` says, and a range is the same bytes as the whole.
pub fn sealed_open(data: &[u8]) {
    use mezzotint_core::sealed::{open_range, plain_size, unseal};
    const KEY: [u8; 32] = [7; 32];
    let whole = unseal(data, &KEY);
    if let Ok(plain) = &whole {
        assert_eq!(plain_size(data.len() as u64).ok(), Some(plain.len() as u64));
    }
    let read_at = |offset: u64, buf: &mut [u8]| {
        let start = usize::try_from(offset).map_err(|_| std::io::ErrorKind::InvalidInput)?;
        let end = start.checked_add(buf.len()).ok_or(std::io::ErrorKind::InvalidInput)?;
        let src = data.get(start..end).ok_or(std::io::ErrorKind::UnexpectedEof)?;
        buf.copy_from_slice(src);
        Ok(())
    };
    let len = data.len() as u64;
    for (start, end) in [(0, u64::MAX), (1, 100), (65_535, 65_537), (len / 2, len)] {
        let part = open_range(read_at, len, &KEY, start, end);
        if let (Ok(part), Ok(plain)) = (&part, &whole) {
            let s = usize::try_from(start).unwrap_or(usize::MAX).min(plain.len());
            let e = usize::try_from(end.saturating_add(1))
                .unwrap_or(usize::MAX)
                .min(plain.len());
            let want = if s < e { &plain[s..e] } else { &[][..] };
            assert_eq!(part.as_slice(), want, "range {start}..={end}");
        }
    }
}

/// Every sidecar reader on the same bytes: none panics, and what comes out is within its caps.
pub fn sidecar(data: &[u8]) {
    use mezzotint_core::organise::MAX_TAGS;
    use mezzotint_core::sidecars::{
        read_eagle_folders, read_eagle_item, read_json_tags, read_txt, read_xmp_gallery, read_xmp_picture,
    };
    let mut pictures = vec![read_txt(data)];
    pictures.extend(read_xmp_picture(data));
    pictures.extend(read_json_tags(data));
    for p in pictures {
        assert!(p.tags.len() <= MAX_TAGS && p.rating <= 5);
        assert!(p.source.is_none_or(|s| s.starts_with("http")));
    }
    if let Some(g) = read_xmp_gallery(data) {
        assert!(g.tags.len() <= MAX_TAGS && g.rating <= 5);
    }
    if let Some(i) = read_eagle_item(data) {
        assert!(!i.file.contains('/') && !i.file.contains('\\') && i.rating <= 5);
    }
    let _ = read_eagle_folders(data);
}

/// A paste, a `mezzotint://send` link and arguments: only http(s) addresses, within the caps.
pub fn send_parse(data: &[u8]) {
    use mezzotint_core::send::{MAX_ADDRESS, MAX_ADDRESSES, parse_args, parse_send, parse_text};
    let text = String::from_utf8_lossy(data);
    let args: Vec<String> = text.split('\n').map(String::from).collect();
    for arrival in [parse_text(&text), parse_send(&text), parse_args(&args)] {
        assert!(arrival.addresses.len() <= MAX_ADDRESSES);
        for a in &arrival.addresses {
            assert!(a.len() <= MAX_ADDRESS, "{a}");
            assert!(a.starts_with("http://") || a.starts_with("https://"), "{a}");
        }
    }
}

static RULES_LIB: OnceLock<(tempfile::TempDir, OpenLibrary)> = OnceLock::new();
static META_LIB: OnceLock<(tempfile::TempDir, OpenLibrary)> = OnceLock::new();

/// A copy of core's plain fixture library, opened once per process.
fn library(cell: &'static OnceLock<(tempfile::TempDir, OpenLibrary)>) -> &'static OpenLibrary {
    &cell
        .get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            copy_dir(
                &repo().join("crates/mezzotint-core/tests/fixtures/library-plain"),
                dir.path(),
            );
            let lib = OpenLibrary::open(dir.path().to_path_buf(), &|_| None, None).unwrap();
            lib.sync().unwrap();
            std::fs::create_dir_all(&lib.paths().own_dir).unwrap();
            (dir, lib)
        })
        .1
}

/// The repository's root, from whichever crate includes this file.
pub fn repo() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    while !dir.join("crates/mezzotint-core").is_dir() {
        assert!(dir.pop(), "not inside the repository");
    }
    dir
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

/// Each target's name and body, for the corpus replay.
/// A target's name and its body.
pub type Target = (&'static str, fn(&[u8]));

pub const TARGETS: &[Target] = &[
    ("query_parse", query_parse),
    ("query_sql", query_sql),
    ("site_def", site_def),
    ("rules", rules),
    ("meta", meta),
    ("decoder_output", decoder_output),
    ("sealed_open", sealed_open),
    ("send_parse", send_parse),
    ("sidecar", sidecar),
];

/// Runs every seed of every target in `TARGETS` (`fuzz/seeds/<target>/`), naming the one that panics.
pub fn replay(targets: &[Target]) -> usize {
    let mut n = 0;
    for (name, body) in targets {
        let dir = repo().join("fuzz/seeds").join(name);
        let mut seeds: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|e| e.unwrap().path())
            .collect();
        seeds.sort();
        assert!(!seeds.is_empty(), "{name} has no seeds");
        for seed in seeds {
            let bytes = std::fs::read(&seed).unwrap();
            let caught = std::panic::catch_unwind(|| body(&bytes));
            assert!(caught.is_ok(), "{name} panicked on {}", seed.display());
            n += 1;
        }
    }
    n
}
