//! Putting downloads into the library, as the reference does (server/utils/scraper.ts `storeImage`, `storeVideo`;
//! setAside.ts; storage.ts `freeBytes`; naming.ts `newGalleryName`). Pictures are named by their content, written
//! whole under a temp name and linked in; a picture replaced is set aside (`trash.rs`), never deleted.

use super::meta::read_meta;
use crate::gallery::{gallery_name, picture_name};
use crate::key::{ContentHasher, content_id};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::ports::naming::free_name;
use crate::ports::scraper::slug;
use crate::sealed::{CHUNK, is_sealed, open_range};
use crate::stored::{StoredError, write_stored_new};
use serde::Serialize;
use serde_json::{Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The reference's `EXT`: MIME type to file extension, videos included.
pub const EXT: &[(&str, &str)] = &[
    ("image/jpeg", ".jpg"),
    ("image/png", ".png"),
    ("image/gif", ".gif"),
    ("image/webp", ".webp"),
    ("image/avif", ".avif"),
    ("image/jxl", ".jxl"),
    ("image/svg+xml", ".svg"),
    ("video/mp4", ".mp4"),
    ("video/webm", ".webm"),
    ("video/quicktime", ".mov"),
    ("video/x-m4v", ".m4v"),
];

/// Node's `path.extname` of a URL path: the last segment's last `.` onwards, '' when there is none or the segment
/// is a leading dot name (`.hidden`) or `..`.
fn extname(path: &str) -> &str {
    let base = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    match base.rfind('.') {
        Some(i) if i > 0 && base != ".." => &base[i..],
        _ => "",
    }
}

/// The table's extension for `mime`, else the URL path's (lower-cased, so the name fits the library's picture
/// names), else `.img`, as `storeImage`.
#[must_use]
pub fn extension(mime: &str, src: &str) -> String {
    if let Some((_, ext)) = EXT.iter().find(|(m, _)| *m == mime) {
        return (*ext).to_string();
    }
    let path = url::Url::parse(src).map_or_else(|_| String::new(), |u| u.path().to_string());
    match extname(&path) {
        "" => ".img".into(),
        ext => ext.to_ascii_lowercase(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stored {
    Saved,
    Duplicate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPicture {
    pub status: Stored,
    pub file: String,
    pub bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// A picture as it goes to disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(thiserror::Error, Debug)]
pub enum StoreError {
    #[error("The disk is full")]
    DiskFull,
    #[error(transparent)]
    Library(#[from] LibraryError),
}

fn disk_full(e: &std::io::Error) -> bool {
    rustix::io::Errno::from_io_error(e) == Some(rustix::io::Errno::NOSPC)
}

impl From<StoredError> for StoreError {
    fn from(e: StoredError) -> StoreError {
        match e {
            StoredError::Io(io) if disk_full(&io) => StoreError::DiskFull,
            e => StoreError::Library(e.into()),
        }
    }
}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> StoreError {
        StoredError::Io(e).into()
    }
}

fn gallery_dir(lib: &OpenLibrary, gallery: &str) -> Result<PathBuf, LibraryError> {
    if !gallery_name(gallery) {
        return Err(LibraryError::BadName(gallery.to_string()));
    }
    let dir = lib.paths().images_dir.join(gallery);
    lib.paths().mkdir_in_library(&dir)?; // the drive may go away mid-download
    Ok(dir)
}

/// `storeImage` after `prepareForDisk`: named `content_id + extension`. Bytes a picture had before it was converted
/// or replaced (`was` in `gallery.json`) are that picture, when its file is still there; a name already there is a
/// duplicate. A full disk is `DiskFull`.
pub fn store_picture(lib: &OpenLibrary, gallery: &str, p: &Prepared, src: &str) -> Result<StoredPicture, StoreError> {
    let dir = gallery_dir(lib, gallery)?;
    let file = content_id(&p.bytes, lib.key()) + &extension(&p.mime, src);
    let num = |f: &Map<String, Value>, k: &str| f.get(k).and_then(Value::as_u64);
    let meta = read_meta(lib.paths(), lib.key(), gallery)?;
    let now = meta.files.iter().find(|f| {
        f.get("was")
            .and_then(Value::as_array)
            .is_some_and(|was| was.iter().any(|w| w.as_str() == Some(&file)))
    });
    if let Some(now) = now
        && let Some(name) = now.get("file").and_then(Value::as_str).filter(|n| picture_name(n))
        && dir.join(name).exists()
    {
        return Ok(StoredPicture {
            status: Stored::Duplicate,
            file: name.to_string(),
            bytes: num(now, "bytes").unwrap_or(0),
            width: num(now, "width").and_then(|n| u32::try_from(n).ok()),
            height: num(now, "height").and_then(|n| u32::try_from(n).ok()),
        });
    }
    // sealed with a key: a fresh salt each time, so a duplicate is told by its name alone
    let saved = write_stored_new(&dir.join(&file), &p.bytes, lib.key())?;
    Ok(StoredPicture {
        status: if saved { Stored::Saved } else { Stored::Duplicate },
        file,
        bytes: p.bytes.len() as u64,
        width: p.width,
        height: p.height,
    })
}

/// The largest single read `store_video` made, so a test can see a video is never read whole.
#[doc(hidden)]
pub static LARGEST_VIDEO_READ: AtomicUsize = AtomicUsize::new(0);

/// `content_id` of a stored file's plain bytes, read 64 KiB at a time (a sealed one chunk by chunk).
pub(crate) fn streamed_id(path: &Path, lib: &OpenLibrary) -> Result<String, StoreError> {
    let f = std::fs::File::open(path)?;
    let total = f.metadata()?.len();
    let mut hash = ContentHasher::new(lib.key());
    let mut head = Vec::new();
    (&f).take(8).read_to_end(&mut head)?;
    if is_sealed(&head) {
        let key = lib.key().ok_or(StoredError::Sealed)?;
        let plain = crate::sealed::plain_size(total).map_err(StoredError::from)?;
        let read_at = |offset: u64, buf: &mut [u8]| {
            LARGEST_VIDEO_READ.fetch_max(buf.len(), Ordering::Relaxed);
            crate::gallery::read_exact_at(&f, offset, buf)
        };
        for start in (0..plain).step_by(CHUNK) {
            let piece = open_range(read_at, total, key.content(), start, start + CHUNK as u64 - 1)
                .map_err(StoredError::from)?;
            hash.update(&piece);
        }
    } else {
        hash.update(&head);
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = (&f).read(&mut buf)?;
            if n == 0 {
                break;
            }
            LARGEST_VIDEO_READ.fetch_max(n, Ordering::Relaxed);
            hash.update(&buf[..n]);
        }
    }
    Ok(hash.finish())
}

/// `storeVideo`: hashed from disk in chunks and moved in, never held in memory. `piece` is the downloaded file
/// (sealed with a key, as it was written); it is gone afterwards either way. Width and height stay null: the
/// reference fills them in when it next reads the gallery.
pub fn store_video(
    lib: &OpenLibrary,
    gallery: &str,
    piece: &Path,
    ext: &str,
    bytes: u64,
) -> Result<StoredPicture, StoreError> {
    let result = (|| {
        if ext.contains(['/', '\\']) {
            return Err(LibraryError::BadName(ext.to_string()).into());
        }
        let dir = gallery_dir(lib, gallery)?;
        let file = streamed_id(piece, lib)? + ext;
        let stored = |status| StoredPicture {
            status,
            file: file.clone(),
            bytes,
            width: None,
            height: None,
        };
        let to = dir.join(&file);
        if to.exists() {
            return Ok(stored(Stored::Duplicate));
        }
        // ponytail: no link here, as the reference; two downloads of the same video at once both say saved
        if let Err(e) = crate::fsio::rename(piece, &to) {
            if rustix::io::Errno::from_io_error(&e) != Some(rustix::io::Errno::XDEV) {
                return Err(e.into());
            }
            // the library is on another disk: copied in under a name the library ignores, then put in place
            let part = PathBuf::from(format!("{}.part", to.display()));
            if let Err(e) = crate::fsio::copy(piece, &part).and_then(|_| crate::fsio::rename(&part, &to)) {
                let _ = std::fs::remove_file(&part);
                return Err(e.into());
            }
        }
        Ok(stored(Stored::Saved))
    })();
    let _ = std::fs::remove_file(piece);
    result
}

/// The engine keeps its call: the one set-aside, in `trash.rs`.
pub use crate::trash::set_aside_one as set_aside;

/// `freeBytes`: free bytes for us on the disk holding `path`, or its nearest existing parent before first use.
pub fn free_bytes(path: &Path) -> std::io::Result<u64> {
    let mut p = path;
    loop {
        match rustix::fs::statvfs(p) {
            Ok(s) => return Ok(s.f_bavail.saturating_mul(s.f_frsize)),
            Err(rustix::io::Errno::NOENT) if p.parent().is_some() => p = p.parent().expect("checked"),
            Err(e) => return Err(e.into()),
        }
    }
}

const ID_CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

/// `newGalleryId`: 10 characters of a-z and 0-9 that say nothing about the gallery, not a folder already there.
pub(crate) fn new_gallery_id(lib: &OpenLibrary) -> String {
    loop {
        let id: String = (0..10)
            .map(|_| char::from(ID_CHARS[rand::random_range(0..ID_CHARS.len())]))
            .collect();
        if !lib.paths().images_dir.join(&id).exists() {
            return id;
        }
    }
}

/// `newGalleryName`: a page already in the library keeps its gallery (also one named from its address, or saved
/// from its other address), so nothing is downloaded twice into a new folder. With a key a new gallery gets an id
/// (the download writes its title); otherwise its title's slug, or `from_url`, made free with `-2`, `-3` against the
/// folders there and the names `taken` claims (other downloads that haven't saved anything yet). Makes no folder.
pub fn new_gallery_name(
    lib: &OpenLibrary,
    title: Option<&str>,
    from_url: &str,
    url: &str,
    taken: &dyn Fn(&str) -> bool,
) -> Result<String, LibraryError> {
    if let Some(had) = lib.gallery_with_source(url)? {
        return Ok(had);
    }
    let exists = |name: &str| gallery_name(name) && lib.paths().images_dir.join(name).exists();
    if exists(from_url) {
        return Ok(from_url.to_string());
    }
    if lib.key().is_some() {
        return Ok(new_gallery_id(lib));
    }
    let base = title.map(slug).filter(|s| !s.is_empty());
    Ok(match base {
        Some(base) if base != from_url => free_name(&base, None, |n| exists(n) || taken(n)),
        _ => from_url.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::extname;

    #[test]
    fn extname_as_node() {
        for (path, ext) in [
            ("/a/b.jpg", ".jpg"),
            ("/a/b.tar.gz", ".gz"),
            ("/a/b", ""),
            ("/a/.hidden", ""),
            ("/a/..", ""),
            ("/a/b.", "."),
            ("/a/b.jpg/", ".jpg"),
            ("/a.d/b", ""),
            ("", ""),
            ("/a/..a", ".a"),
            ("/...", "."),
            ("/a..", "."),
            ("/.a.b", ".b"),
        ] {
            assert_eq!(extname(path), ext, "{path}");
        }
    }
}
