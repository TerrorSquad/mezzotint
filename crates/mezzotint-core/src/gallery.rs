//! Galleries and their pictures, listed from the library folder, and starring. Answers come from an index
//! (`crate::index`) that is
//! read again from the files whenever a gallery's stamp changes.

use crate::index::Index;
use crate::key::Key;
use crate::paths::{Library, LibraryError};
use crate::sealed::{CHUNK, HEADER_BYTES, is_sealed, open_range};
use crate::stored::{read_stored, read_stored_json, write_stored};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::SystemTime;

#[allow(clippy::cast_precision_loss)] // a size to one decimal
/// A size as the CLI and the app show it: bytes, then KB, MB or GB to one decimal.
#[must_use]
pub fn size_label(bytes: u64) -> String {
    let mut n = bytes as f64;
    for unit in ["B", "KB", "MB", "GB"] {
        if n < 1024.0 || unit == "GB" {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{n:.1} {unit}")
            };
        }
        n /= 1024.0;
    }
    unreachable!()
}

#[derive(Debug, Clone, PartialEq)]
pub struct GallerySummary {
    /// The folder name.
    pub name: String,
    /// What the gallery is called: `shown_title`.
    pub title: String,
    pub count: usize,
    /// Everything in the folder (pictures, its JSON files, subfolders) and its thumbnails, as stored on disk;
    /// pictures in the trash left out.
    pub bytes: u64,
    /// A pinned cover that is still there, else the first picture in gallery order.
    pub cover: Option<String>,
    /// The newest `sources[].scrapedAt`.
    pub updated_at: Option<String>,
    pub tags: Vec<String>,
    pub note: Option<String>,
    /// The source addresses, as in `gallery.json`.
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub file: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// As stored on disk (sealed size with a key).
    pub bytes: u64,
    pub starred: bool,
    /// In `hidden.json`: listed with this flag; grids leave it out unless shown on purpose.
    pub hidden: bool,
    /// When the file was saved here (its mtime, ms): what "Newest first" sorts by.
    pub mtime_ms: i64,
    /// `gallery.json` `files[].src`: the address it was downloaded from.
    pub src: Option<String>,
    /// `gallery.json` `files[].page`: the web page it was found on.
    pub page: Option<String>,
}

/// What a gallery with no name of its own and no address is called.
pub const UNTITLED: &str = "Untitled gallery";

/// A folder name Mezzotint made up, not one a person would know the gallery by: a random 10-character id (with
/// `keyed`, a key's library, any 10 of a-z and 0-9; else one with both letters and digits, so `landscapes` stays a
/// name) or a hash (16 or more hex digits, letters and digits both).
#[must_use]
pub fn is_generated_name(name: &str, keyed: bool) -> bool {
    let b = name.as_bytes();
    let mixed = b.iter().any(u8::is_ascii_digit) && b.iter().any(u8::is_ascii_alphabetic);
    let id = b.len() == 10 && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) && (keyed || mixed);
    let hash = b.len() >= 16 && b.iter().all(u8::is_ascii_hexdigit) && mixed;
    id || hash
}

/// A name for a gallery made from its address: the last path segment that says something (decoded, its extension
/// and `-` / `_` taken out; a hash-like one skipped) and the site, `summer holiday (example.org)`; the site alone
/// when no segment says anything. None for what isn't an address with a host.
#[must_use]
pub fn title_from_url(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let host = u.host_str()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    let segment = u
        .path_segments()
        .into_iter()
        .flatten()
        .rev()
        .find(|s| !s.is_empty())
        .map(|s| percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned())
        .map(|s| match s.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() && (1..=4).contains(&ext.len()) => stem.to_string(),
            _ => s,
        })
        .map(|s| s.replace(['-', '_'], " ").trim().to_string())
        .filter(|s| !s.is_empty() && !is_generated_name(s, false));
    Some(segment.map_or_else(|| host.to_string(), |s| format!("{s} ({host})")))
}

/// What a gallery is called wherever it shows (its row, search, sort by name, Rename, the viewer): `gallery.json`'s
/// `title`, else its folder name when a person chose it, else a name from its first address, else `UNTITLED`. A
/// made-up name is never shown, nor a title that is the folder's made-up name (written by an older Rename's undo). Shown
/// only: nothing is written.
#[must_use]
pub fn shown_title(meta: &Value, folder: &str, keyed: bool) -> String {
    let title = meta
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !(t.is_empty() || (*t == folder && is_generated_name(t, keyed))));
    if let Some(t) = title {
        return t.to_string();
    }
    if !is_generated_name(folder, keyed) {
        return folder.to_string();
    }
    meta.get("sources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| s.get("url").and_then(Value::as_str))
        .find_map(title_from_url)
        .unwrap_or_else(|| UNTITLED.to_string())
}

/// A gallery folder's name, `^[a-z0-9-]{1,80}$`.
pub(crate) fn gallery_name(n: &str) -> bool {
    (1..=80).contains(&n.len())
        && n.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

/// A picture's file name, `^[a-f0-9]{12}\.[a-z]{3,4}$`.
pub fn picture_name(n: &str) -> bool {
    let b = n.as_bytes();
    (16..=17).contains(&b.len())
        && b[..12].iter().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
        && b[12] == b'.'
        && b[13..].iter().all(u8::is_ascii_lowercase)
}

/// A video by its extension: no thumbnail, and the viewer shows a stand-in.
#[must_use]
pub fn is_video(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    VIDEO
        .iter()
        .any(|e| lower.rsplit_once('.').is_some_and(|(_, x)| x == *e))
}

/// The extensions `is_video` knows (`type:video` lists the same ones in SQL).
pub(crate) const VIDEO: [&str; 4] = ["mp4", "webm", "mov", "m4v"];

/// A sealed library with a missing or wrong key opens nothing.
pub(crate) fn unlocked(lib: &Library, key: Option<&Key>) -> Result<(), LibraryError> {
    crate::paths::unlocked_at(&lib.data_dir, key)
}

/// A folder's size: files at any depth, as stored; anything unreadable counts 0.
fn folder_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                folder_bytes(&e.path())
            } else {
                std::fs::metadata(e.path()).map_or(0, |m| m.len())
            }
        })
        .sum()
}

/// A list file: a JSON array, else empty. Only its strings matter here.
fn read_list(path: &Path, key: Option<&Key>) -> Result<Vec<String>, LibraryError> {
    let v: Value = read_stored_json(path, key, Value::Null)?;
    Ok(match v {
        Value::Array(a) => a.into_iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        _ => Vec::new(),
    })
}

/// `note.txt`: trimmed, empty when there is none.
fn read_note(path: &Path, key: Option<&Key>) -> Result<String, LibraryError> {
    match read_stored(path, key) {
        Ok(b) => Ok(String::from_utf8_lossy(&b).trim().to_string()),
        Err(e) if e.not_found() => Ok(String::new()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
thread_local! {
    /// Bytes `header_dims` read from files, so a test can see it stops at the first chunk.
    pub(crate) static READ: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// `starred.json` writes, so a test can see a batch is one.
    pub(crate) static STAR_WRITES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Fills `buf` from `offset` of `f`, counted under test.
pub(crate) fn read_exact_at(mut f: &std::fs::File, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    f.seek(SeekFrom::Start(offset))?;
    f.read_exact(buf)?;
    #[cfg(test)]
    READ.with(|r| r.set(r.get() + buf.len() as u64));
    Ok(())
}

/// The first 64 KiB of a picture (one sealed chunk), plain. None when it can't be read (sealed with no key, damaged).
pub(crate) fn head_bytes(path: &Path, key: Option<&Key>) -> Option<Vec<u8>> {
    let f = std::fs::File::open(path).ok()?;
    let total = f.metadata().ok()?.len();
    let mut head = vec![0u8; usize::try_from(total.min(CHUNK as u64)).ok()?];
    let first = head.len().min(HEADER_BYTES);
    read_exact_at(&f, 0, &mut head[..first]).ok()?;
    if !is_sealed(&head[..first]) {
        read_exact_at(&f, first as u64, &mut head[first..]).ok()?;
        return Some(head);
    }
    // the sealed header was just read: served from memory, not read twice
    let header: [u8; HEADER_BYTES] = head[..HEADER_BYTES].try_into().ok()?;
    let read_at = |offset: u64, buf: &mut [u8]| {
        if offset == 0 && buf.len() <= HEADER_BYTES {
            buf.copy_from_slice(&header[..buf.len()]);
            Ok(())
        } else {
            read_exact_at(&f, offset, buf)
        }
    };
    open_range(read_at, total, key?.content(), 0, CHUNK as u64 - 1).ok()
}

pub(crate) fn dims_of(bytes: &[u8]) -> Option<(u32, u32)> {
    if crate::jxl::is_jxl(bytes) {
        return crate::jxl::header(bytes).ok().map(|(w, h, _)| (w, h));
    }
    image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

/// Width and height from the picture's header (before EXIF rotation), for pictures
/// `gallery.json` has no size for. Only the first 64 KiB are read; the whole file only when they don't tell (a JPEG
/// with a big EXIF block before its size).
fn header_dims(path: &Path, key: Option<&Key>) -> (Option<u32>, Option<u32>) {
    let dims = head_bytes(path, key)
        .and_then(|b| dims_of(&b))
        .or_else(|| dims_of(&read_stored(path, key).ok()?));
    (dims.map(|d| d.0), dims.map(|d| d.1))
}

/// A picture with what orders it, as the index stores it.
pub(crate) struct Sorted {
    pub ord: Option<usize>,
    pub pos: Option<f64>,
    pub mtime: SystemTime,
    pub picture: Picture,
}

/// Gallery order: `ord IS NULL, ord, pos IS NULL, pos, mtime, file`.
fn in_gallery_order(pictures: &mut [Sorted]) {
    pictures.sort_by(|a, b| {
        (a.ord.is_none(), a.ord, a.pos.is_none())
            .cmp(&(b.ord.is_none(), b.ord, b.pos.is_none()))
            .then_with(|| a.pos.unwrap_or(0.0).total_cmp(&b.pos.unwrap_or(0.0)))
            .then_with(|| a.mtime.cmp(&b.mtime))
            .then_with(|| a.picture.file.cmp(&b.picture.file))
    });
}

/// Sizes already known by file name (names are content hashes, so a known picture never changes).
pub(crate) type KnownDims = HashMap<String, (Option<u32>, Option<u32>)>;

/// gallery.json's size when it has a width; else one already known, else the header (videos need ffprobe, which
/// isn't used here).
fn dims(
    info: Option<&Value>,
    known: &KnownDims,
    file: &str,
    path: &Path,
    key: Option<&Key>,
) -> (Option<u32>, Option<u32>) {
    let num = |k: &str| info.and_then(|i| i.get(k)).and_then(Value::as_u64);
    let size = |k: &str| num(k).and_then(|n| u32::try_from(n).ok());
    if num("width").is_some_and(|w| w != 0) {
        (size("width"), size("height"))
    } else if let Some(d) = known.get(file) {
        *d
    } else if is_video(file) {
        (None, None)
    } else {
        header_dims(path, key)
    }
}

/// One gallery read from its files, pictures in gallery order. Sizes `gallery.json` has none for
/// come from `known`, else the picture's header.
pub(crate) fn scan(
    lib: &Library,
    key: Option<&Key>,
    name: &str,
    known: &KnownDims,
) -> Result<(GallerySummary, Vec<Sorted>), LibraryError> {
    let dir = lib.images_dir.join(name);
    let entries = std::fs::read_dir(&dir)?;
    let meta: Value = read_stored_json(&dir.join("gallery.json"), key, Value::Null)?;
    let stars: HashSet<String> = read_list(&dir.join("starred.json"), key)?.into_iter().collect();
    let hidden: HashSet<String> = read_list(&dir.join("hidden.json"), key)?.into_iter().collect();
    let tags = read_list(&dir.join("tags.json"), key)?;
    let place: HashMap<String, usize> = read_list(&dir.join("order.json"), key)?
        .into_iter()
        .enumerate()
        .map(|(i, f)| (f, i))
        .collect();
    let note = read_note(&dir.join("note.txt"), key)?;
    let pinned: Value = read_stored_json(&dir.join("cover.json"), key, Value::Null)?;
    let pinned = pinned.get("file").and_then(Value::as_str);

    let title = shown_title(&meta, name, key.is_some());
    let sources = meta
        .get("sources")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let updated_at = sources
        .iter()
        .filter_map(|s| s.get("scrapedAt").and_then(Value::as_str))
        .max()
        .map(String::from);
    let sources = sources
        .iter()
        .filter_map(|s| s.get("url").and_then(Value::as_str).map(String::from))
        .collect();
    // by file name; the last entry wins
    let recorded: HashMap<&str, &Value> = meta
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|f| Some((f.get("file")?.as_str()?, f)))
        .collect();

    let mut bytes = folder_bytes(&lib.thumbs_dir.join(name));
    let mut pictures = Vec::new();
    for e in entries {
        let e = e?;
        let file = e.file_name().to_string_lossy().into_owned();
        // in the trash (and its record): counted there, not in the gallery
        if file.ends_with(".deleted") || file == "deleted.json" {
            continue;
        }
        if e.file_type()?.is_dir() {
            bytes += folder_bytes(&e.path());
            continue;
        }
        let Ok(md) = std::fs::metadata(e.path()) else { continue }; // gone meanwhile
        bytes += md.len();
        if !picture_name(&file) {
            continue;
        }
        let info = recorded.get(file.as_str()).copied();
        let (width, height) = dims(info, known, &file, &e.path(), key);
        let mtime = md.modified()?;
        pictures.push(Sorted {
            ord: place.get(&file).copied(),
            pos: info.and_then(|i| i.get("offset")).and_then(Value::as_f64),
            mtime,
            picture: Picture {
                starred: stars.contains(&file),
                hidden: hidden.contains(&file),
                src: info
                    .and_then(|i| i.get("src"))
                    .and_then(Value::as_str)
                    .map(String::from),
                page: info
                    .and_then(|i| i.get("page"))
                    .and_then(Value::as_str)
                    .map(String::from),
                mtime_ms: crate::index::nanos(mtime) / 1_000_000,
                file,
                width,
                height,
                bytes: md.len(),
            },
        });
    }
    in_gallery_order(&mut pictures);
    let cover = pinned
        .filter(|c| pictures.iter().any(|p| p.picture.file == *c))
        .map(String::from)
        .or_else(|| pictures.first().map(|p| p.picture.file.clone()));
    let summary = GallerySummary {
        name: name.to_string(),
        title,
        count: pictures.len(),
        bytes,
        cover,
        updated_at,
        tags,
        note: (!note.is_empty()).then_some(note),
        sources,
    };
    Ok((summary, pictures))
}

/// Gallery folders, by name. No folder yet: none (an unplugged custom folder was already reported by
/// `Library::locate`).
pub(crate) fn gallery_names(lib: &Library) -> Vec<String> {
    let Ok(dirs) = std::fs::read_dir(&lib.images_dir) else {
        return Vec::new();
    };
    dirs.flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| gallery_name(n))
        .collect()
}

/// Every gallery, newest first (galleries with no source last), then by folder name. Leaves out the trash, folders
/// the library format doesn't make, and a gallery that can't be read.
pub fn list_galleries(lib: &Library, key: Option<&Key>) -> Result<Vec<GallerySummary>, LibraryError> {
    unlocked(lib, key)?;
    let mut index = Index::open(lib, key)?;
    index.sync(lib, key)?;
    index.galleries(crate::shown::Shown::default())
}

/// A gallery's pictures in gallery order: `order.json`, then `gallery.json` offset, then when saved, then name.
pub fn read_gallery(lib: &Library, key: Option<&Key>, name: &str) -> Result<Vec<Picture>, LibraryError> {
    unlocked(lib, key)?;
    if !gallery_name(name) {
        return Err(LibraryError::BadName(name.to_string()));
    }
    let mut index = Index::open(lib, key)?;
    index.sync_gallery(lib, key, name)?;
    index.pictures(name)
}

/// Stars or unstars a picture: `starred.json`, a compact JSON array, a new star last.
pub fn set_starred(lib: &Library, key: Option<&Key>, name: &str, file: &str, on: bool) -> Result<(), LibraryError> {
    unlocked(lib, key)?;
    write_star(lib, key, name, file, on)
}

/// `set_starred` once the key is known to open the library.
pub(crate) fn write_star(
    lib: &Library,
    key: Option<&Key>,
    name: &str,
    file: &str,
    on: bool,
) -> Result<(), LibraryError> {
    // the names first, so nothing outside the library is even looked at; write_stars checks the folder
    if !gallery_name(name) || !picture_name(file) {
        return Err(LibraryError::BadName(format!("{name}/{file}")));
    }
    // a picture that isn't there is an error here (write_stars skips it), and nothing is written
    if lib.images_dir.join(name).is_dir() && !lib.images_dir.join(name).join(file).is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("no picture {file}")).into());
    }
    write_stars(lib, key, name, &[(file.to_string(), on)])?;
    Ok(())
}

/// Stars and unstars many pictures of one gallery in one read-modify-write of `starred.json` (written even when
/// nothing changed, so a file that should be there is). Returns the (file, starred) pairs that changed, in the order
/// asked; a picture that isn't there, or is already so, is left out.
pub(crate) fn write_stars(
    lib: &Library,
    key: Option<&Key>,
    name: &str,
    changes: &[(String, bool)],
) -> Result<Vec<(String, bool)>, LibraryError> {
    if !gallery_name(name) {
        return Err(LibraryError::BadName(name.to_string()));
    }
    if let Some((f, _)) = changes.iter().find(|(f, _)| !picture_name(f)) {
        return Err(LibraryError::BadName(format!("{name}/{f}")));
    }
    let dir = lib.images_dir.join(name);
    if !dir.is_dir() {
        // never creates a gallery folder
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("no gallery {name}")).into());
    }
    let path = dir.join("starred.json");
    let mut seen = HashSet::new();
    let mut stars: Vec<String> = read_list(&path, key)?
        .into_iter()
        .filter(|s| seen.insert(s.clone()))
        .collect();
    // the last word on each picture that is there, in the order first asked
    let mut order: Vec<&str> = Vec::new();
    let mut last: HashMap<&str, bool> = HashMap::new();
    for (file, on) in changes {
        if last.insert(file, *on).is_none() {
            order.push(file);
        }
    }
    let flips: Vec<(String, bool)> = order
        .into_iter()
        .filter(|f| last[f] != seen.contains(*f) && dir.join(f).is_file())
        .map(|f| (f.to_string(), last[f]))
        .collect();
    if changes.is_empty() {
        return Ok(flips);
    }
    let off: HashSet<&str> = flips.iter().filter(|c| !c.1).map(|c| c.0.as_str()).collect();
    stars.retain(|s| !off.contains(s.as_str()));
    // new stars last
    stars.extend(flips.iter().filter(|c| c.1).map(|c| c.0.clone()));
    let json = serde_json::to_vec(&stars).expect("a list of strings always serializes");
    write_stored(&path, &json, key)?;
    #[cfg(test)]
    STAR_WRITES.with(|w| w.set(w.get() + 1));
    Ok(flips)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{READ, header_dims};
    use crate::key::Key;
    use crate::stored::write_stored;
    use image::{ImageFormat, RgbImage};
    use std::io::Cursor;

    const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn encode(img: &RgbImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn header_dims_reads_first_chunk() {
        // noise doesn't compress: about 3 MB of PNG
        let mut seed = 1u32;
        let img = RgbImage::from_fn(1000, 1000, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = seed.to_le_bytes();
            image::Rgb([a, b, c])
        });
        let png = encode(&img, ImageFormat::Png);
        assert!(png.len() > 2_900_000, "{}", png.len());
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("0123456789ab.png");
        let key = Key::parse(K1).unwrap();
        write_stored(&path, &png, Some(&key)).unwrap();
        READ.with(|r| r.set(0));
        assert_eq!(header_dims(&path, Some(&key)), (Some(1000), Some(1000)));
        let read = READ.with(std::cell::Cell::get);
        assert!(read <= 65552 + 40, "read {read} bytes");
        // plain: the first 64 KiB only
        write_stored(&path, &png, None).unwrap();
        READ.with(|r| r.set(0));
        assert_eq!(header_dims(&path, None), (Some(1000), Some(1000)));
        assert!(READ.with(std::cell::Cell::get) <= 65536);
    }

    #[test]
    fn header_dims_falls_back() {
        let jpeg = encode(&RgbImage::new(37, 21), ImageFormat::Jpeg);
        // 80 KB of APP1 (EXIF) segments between SOI and the frame header, so the size isn't in the first 64 KiB
        let mut big = jpeg[..2].to_vec();
        for len in [65533usize, 16_000] {
            big.extend([0xff, 0xe1]);
            big.extend(u16::try_from(len + 2).unwrap().to_be_bytes());
            big.extend(std::iter::repeat_n(0u8, len));
        }
        big.extend(&jpeg[2..]);
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("0123456789ab.jpg");
        std::fs::write(&path, &big).unwrap();
        assert_eq!(header_dims(&path, None), (Some(37), Some(21)));
    }
}
