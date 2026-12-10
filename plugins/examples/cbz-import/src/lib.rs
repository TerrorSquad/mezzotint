//! A first-party example plugin (M24): an importer making one gallery of each `.cbz` or `.zip` comic archive in the
//! picked source, its pictures in reading order ("page2" before "page10"). It reads the archive only through the
//! import interface's bytes, and caps entries, each picture's size and the total against zip bombs. Built by
//! `tools/plugin-examples.sh`.

use std::cmp::Ordering;
use std::io::{Cursor, Read};

/// At most this many pictures per archive.
pub const MAX_PAGES: usize = 2_000;
/// At most this many entries of any kind (folders, notes) per archive.
pub const MAX_ENTRIES: usize = 10_000;
/// One picture, unpacked.
pub const MAX_PAGE_BYTES: u64 = 64 << 20;
/// Every picture of one archive together, unpacked: the plugin's memory is capped at 512 MiB, the archive itself
/// up to 128 MiB of it.
pub const MAX_TOTAL_BYTES: u64 = 192 << 20;

/// The archives this importer reads, by name.
#[must_use]
pub fn is_archive(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cbz") || e.eq_ignore_ascii_case("zip"))
}

/// The picture kinds the library takes, by an entry's name.
#[must_use]
pub fn is_picture(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    // macOS's resource forks (`__MACOSX/`, `._page1.jpg`) and other hidden files are not pages.
    if base.starts_with('.') || lower.starts_with("__macosx/") || lower.contains("/__macosx/") {
        return false;
    }
    [".jpg", ".jpeg", ".png", ".gif", ".webp", ".avif", ".bmp"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// A gallery title from an archive's name: its file name without the extension.
#[must_use]
pub fn title_of(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem).trim();
    if stem.is_empty() { "Comic".into() } else { stem.into() }
}

/// Natural order: runs of digits compare as numbers, the rest without case, so "Page 2" < "page 10".
#[must_use]
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (na, ra) = digits(a);
                let (nb, rb) = digits(b);
                // By value, leading zeros dropped, whatever the length: no overflow.
                let (ta, tb) = (trim_zeros(na), trim_zeros(nb));
                match ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb)) {
                    Ordering::Equal => (a, b) = (ra, rb),
                    other => return other,
                }
            }
            (Some(x), Some(y)) => match x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase()) {
                Ordering::Equal => (a, b) = (&a[1..], &b[1..]),
                other => return other,
            },
        }
    }
}

fn digits(s: &[u8]) -> (&[u8], &[u8]) {
    let n = s.iter().take_while(|c| c.is_ascii_digit()).count();
    s.split_at(n)
}

fn trim_zeros(s: &[u8]) -> &[u8] {
    let n = s.iter().take_while(|&&c| c == b'0').count();
    &s[n..]
}

/// Why an archive was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    NotZip(String),
    TooManyEntries,
    TooManyPages,
    PageTooLarge(String),
    TooLarge,
    NoPages,
    Unreadable(String, String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::NotZip(why) => write!(f, "not a zip archive: {why}"),
            Refused::TooManyEntries => write!(f, "more than {MAX_ENTRIES} entries"),
            Refused::TooManyPages => write!(f, "more than {MAX_PAGES} pictures"),
            Refused::PageTooLarge(name) => write!(f, "{name} is over {} MiB", MAX_PAGE_BYTES >> 20),
            Refused::TooLarge => write!(f, "the pictures come to over {} MiB", MAX_TOTAL_BYTES >> 20),
            Refused::NoPages => write!(f, "no pictures in it"),
            Refused::Unreadable(name, why) => write!(f, "{name} won't unpack: {why}"),
        }
    }
}

/// The archive's pictures, in natural order of their names, unpacked under the caps (`page`, `total`): a declared
/// size over a cap refuses before anything is unpacked, and an entry that unpacks to more than it declared is cut
/// at the cap and refused.
///
/// # Errors
/// A [`Refused`] saying why.
pub fn pages_with_caps(archive: &[u8], page: u64, total: u64) -> Result<Vec<(String, Vec<u8>)>, Refused> {
    let mut zip = zip::ZipArchive::new(Cursor::new(archive)).map_err(|e| Refused::NotZip(e.to_string()))?;
    if zip.len() > MAX_ENTRIES {
        return Err(Refused::TooManyEntries);
    }
    let mut names = Vec::new();
    let mut declared = 0u64;
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(|e| Refused::NotZip(e.to_string()))?;
        let name = entry.name().to_owned();
        if entry.is_dir() || !is_picture(&name) {
            continue;
        }
        if entry.size() > page {
            return Err(Refused::PageTooLarge(name));
        }
        declared = declared.saturating_add(entry.size());
        if declared > total {
            return Err(Refused::TooLarge);
        }
        names.push((name, i));
        if names.len() > MAX_PAGES {
            return Err(Refused::TooManyPages);
        }
    }
    if names.is_empty() {
        return Err(Refused::NoPages);
    }
    names.sort_by(|(a, _), (b, _)| natural(a, b).then_with(|| a.cmp(b)));
    let mut unpacked = 0u64;
    let mut pages = Vec::with_capacity(names.len());
    for (name, i) in names {
        let unreadable = |e: &dyn std::fmt::Display| Refused::Unreadable(name.clone(), e.to_string());
        let entry = zip.by_index(i).map_err(|e| unreadable(&e))?;
        // Never trust the declared size: read one byte past the cap to see whether it lied.
        let mut bytes = Vec::new();
        entry
            .take(page + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| unreadable(&e))?;
        let len = bytes.len() as u64;
        if len > page {
            return Err(Refused::PageTooLarge(name));
        }
        unpacked += len;
        if unpacked > total {
            return Err(Refused::TooLarge);
        }
        pages.push((name, bytes));
    }
    Ok(pages)
}

/// [`pages_with_caps`] under the plugin's own caps.
///
/// # Errors
/// A [`Refused`] saying why.
pub fn pages(archive: &[u8]) -> Result<Vec<(String, Vec<u8>)>, Refused> {
    pages_with_caps(archive, MAX_PAGE_BYTES, MAX_TOTAL_BYTES)
}

// The component's side: bindings and the hook, built for wasm32 only (native builds run the tests below).
#[cfg(target_arch = "wasm32")]
mod plugin {
    // wit-bindgen's generated lifting code trips it.
    #![allow(clippy::same_length_and_capacity)]

    use exports::mezzotint::plugin::exporter;
    use exports::mezzotint::plugin::importer::{self, NewGallery, PictureFrom};
    use exports::mezzotint::plugin::picture_action::{self, Target};
    use mezzotint::plugin::import;
    use mezzotint::plugin::types::Gallery;

    use super::{is_archive, natural, pages, title_of};

    wit_bindgen::generate!({
        path: "../../../crates/mezzotint-plugins/wit",
        world: "plugin",
    });

    struct CbzImport;

    impl importer::Guest for CbzImport {
        fn run(importer: String) -> Result<Vec<NewGallery>, String> {
            if importer != "cbz" {
                return Err(format!("no importer {importer}"));
            }
            let mut archives: Vec<String> = import::entries()
                .map_err(|e| format!("{e:?}"))?
                .into_iter()
                .map(|e| e.name)
                .filter(|n| is_archive(n))
                .collect();
            if archives.is_empty() {
                return Err("no .cbz or .zip archive there".into());
            }
            archives.sort_by(|a, b| natural(a, b));
            let mut galleries = Vec::new();
            for name in archives {
                let bytes = import::read(&name).map_err(|e| format!("{name}: {e:?}"))?;
                let pictures = pages(&bytes).map_err(|e| format!("{name}: {e}"))?;
                drop(bytes);
                galleries.push(NewGallery {
                    title: title_of(&name),
                    tags: vec!["comic".into()],
                    pictures: pictures.into_iter().map(|(_, b)| PictureFrom::Bytes(b)).collect(),
                });
            }
            Ok(galleries)
        }
    }

    // The world asks every plugin for all three hooks; this one offers only an importer.
    impl picture_action::Guest for CbzImport {
        fn run(action: String, _: Target) -> Result<(), String> {
            Err(format!("no action {action}"))
        }
    }

    impl exporter::Guest for CbzImport {
        fn run(exporter: String, _: Vec<Gallery>) -> Result<(), String> {
            Err(format!("no exporter {exporter}"))
        }
    }

    // The world asks every plugin for every hook; this one reads no site.
    impl exports::mezzotint::plugin::site::Guest for CbzImport {
        fn read(
            site: String,
            _: String,
            _: Vec<exports::mezzotint::plugin::site::Page>,
        ) -> Result<exports::mezzotint::plugin::site::SiteAnswer, String> {
            Err(format!("no site {site}"))
        }
    }

    export!(CbzImport);
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use zip::write::SimpleFileOptions;

    use super::*;

    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).expect("start");
            zip.write_all(bytes).expect("write");
        }
        zip.finish().expect("finish").into_inner()
    }

    #[test]
    fn natural_order_reads_numbers_as_numbers() {
        let mut names = vec![
            "page10.jpg",
            "Page2.jpg",
            "page1.jpg",
            "page01b.jpg",
            "cover.jpg",
            "page001.jpg",
        ];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(
            names,
            [
                "cover.jpg",
                "page1.jpg",
                "page001.jpg",
                "page01b.jpg",
                "Page2.jpg",
                "page10.jpg"
            ]
        );
        assert_eq!(natural("ch2/p1", "ch10/p1"), Ordering::Less);
        assert_eq!(
            natural("a99999999999999999999999", "a100000000000000000000000"),
            Ordering::Less
        );
        assert_eq!(natural("x", "x"), Ordering::Equal);
    }

    #[test]
    fn only_pictures_count_as_pages() {
        assert!(is_picture("ch1/001.JPG"));
        assert!(is_picture("p.webp"));
        assert!(!is_picture("ComicInfo.xml"));
        assert!(!is_picture("__MACOSX/ch1/._001.jpg"));
        assert!(!is_picture("ch1/._001.jpg"));
        assert!(!is_picture(".hidden.png"));
    }

    #[test]
    fn archives_and_titles() {
        assert!(is_archive("Issue 3.CBZ"));
        assert!(is_archive("a.zip"));
        assert!(!is_archive("a.cbr"));
        assert_eq!(title_of("comics/Issue 3.cbz"), "Issue 3");
        assert_eq!(title_of(".cbz"), "Comic");
    }

    #[test]
    fn pages_come_out_in_reading_order_without_the_rest() {
        let zip = archive(&[
            ("p10.png", b"ten"),
            ("ComicInfo.xml", b"<x/>"),
            ("p2.png", b"two"),
            ("__MACOSX/._p2.png", b"fork"),
            ("p1.png", b"one"),
        ]);
        let got = pages(&zip).expect("pages");
        let bytes: Vec<&[u8]> = got.iter().map(|(_, b)| b.as_slice()).collect();
        assert_eq!(bytes, [b"one".as_slice(), b"two", b"ten"]);
    }

    #[test]
    fn a_page_over_the_cap_is_refused() {
        let big = vec![0u8; 1000];
        let zip = archive(&[("a.png", &big)]);
        assert_eq!(
            pages_with_caps(&zip, 999, 10_000),
            Err(Refused::PageTooLarge("a.png".into()))
        );
        assert!(pages_with_caps(&zip, 1000, 10_000).is_ok());
    }

    #[test]
    fn the_total_is_capped() {
        let page = vec![7u8; 600];
        let zip = archive(&[("a.png", &page), ("b.png", &page)]);
        assert_eq!(pages_with_caps(&zip, 1000, 1000), Err(Refused::TooLarge));
        assert_eq!(pages_with_caps(&zip, 1000, 1200).map(|p| p.len()), Ok(2));
    }

    #[test]
    fn a_bomb_lying_about_its_size_is_cut_at_the_cap() {
        // A highly compressible page whose declared size we shrink in both headers after writing.
        let page = vec![0u8; 100_000];
        let mut zip = archive(&[("bomb.png", &page)]);
        let real = 100_000u32.to_le_bytes();
        let small = 10u32.to_le_bytes();
        let mut patched = 0;
        let mut at = 0;
        while let Some(i) = zip[at..].windows(4).position(|w| w == real) {
            zip[at + i..at + i + 4].copy_from_slice(&small);
            at += i + 4;
            patched += 1;
        }
        assert!(patched >= 2, "both headers declare the size");
        let got = pages_with_caps(&zip, 1000, 1_000_000);
        assert!(
            matches!(got, Err(Refused::PageTooLarge(_) | Refused::Unreadable(..))),
            "{got:?}"
        );
    }

    #[test]
    fn too_many_pages_is_refused() {
        let names: Vec<String> = (0..=MAX_PAGES).map(|i| format!("{i}.png")).collect();
        let entries: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), b"x".as_slice())).collect();
        assert_eq!(pages(&archive(&entries)), Err(Refused::TooManyPages));
    }

    #[test]
    fn not_a_zip_or_no_pages() {
        assert!(matches!(pages(b"not a zip"), Err(Refused::NotZip(_))));
        assert_eq!(pages(&archive(&[("notes.txt", b"hi")])), Err(Refused::NoPages));
    }
}
