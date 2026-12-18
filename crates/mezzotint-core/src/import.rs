//! Importing a folder (ADR 0016): the folder and its direct subfolders become new galleries, each picture copied in
//! through the download's own path (checked to decode within the caps, EXIF taken out, named by content id, sealed
//! with a key). A picture already in the library is skipped. Nothing outside the library is touched, except that a
//! Move removes an original once its copy reads back with the same content id. No source path is recorded.

use crate::download::meta::{FileRecord, MetaUpdate, file_entry, update_meta};
use crate::download::prepare::{decodes, prepare_for_disk};
use crate::download::settings::{DownloadSettings, read_settings};
use crate::download::store::{EXT, Prepared, extension, new_gallery_id};
use crate::edits::PictureBytes;
use crate::gallery::{gallery_name, gallery_names, is_video, picture_name};
use crate::key::{ContentHasher, Key, content_id};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::sealed::Sealer;
use crate::sidecars::{GalleryCarried, PictureCarried};
use crate::stored::{read_stored, write_stored_new};
use crate::verify::Progress;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The most files a folder and its subfolders may hold for one import.
pub const MAX_FILES: usize = 100_000;

/// Test seam: a lower cap than `MAX_FILES` (0 means none), so a test can cross it without making 100,000 files.
/// Only with the `test-hooks` feature, which only dev-dependencies turn on (`pace_knob_test_only`).
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub static TEST_MAX_FILES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The cap in force: `MAX_FILES` (in a shipped build, always).
#[must_use]
pub fn max_files() -> usize {
    #[cfg(feature = "test-hooks")]
    match TEST_MAX_FILES.load(Ordering::SeqCst) {
        0 => {}
        n => return n,
    }
    MAX_FILES
}
/// A picture bigger than this is not read whole into memory: it fails (videos are streamed, whatever their size).
const MAX_PICTURE: u64 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Copy,
    /// The originals are removed once their copies read back.
    Move,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlannedGallery {
    pub source: PathBuf,
    pub title: String,
    pub pictures: usize,
    pub bytes: u64,
    /// Files in the folder that aren't pictures (or are hidden, or links): left where they are. Sidecars read for
    /// its pictures aren't counted.
    pub skipped: usize,
    /// The exact files to bring in, in order (an Eagle library's); `None`: the folder's pictures as found at import.
    pub files: Option<Vec<PathBuf>>,
    /// What the gallery carries (`gallery.xmp`, an Eagle folder's note); its title wins over `title` when brought.
    pub carried: GalleryCarried,
    /// What each picture carries, by its path; pictures carrying nothing aren't listed.
    pub pictures_carried: BTreeMap<PathBuf, PictureCarried>,
    /// Copied only, never moved (an Eagle library: Eagle would lose track of its pictures).
    pub copy_only: bool,
    /// Sidecars (or Eagle item files) that wouldn't read: left out and counted.
    pub sidecars_unread: usize,
    /// Eagle item annotations, which Mezzotint doesn't keep (its notes are per gallery).
    pub notes_left_out: usize,
}

impl PlannedGallery {
    /// Whether bringing it in would carry anything beside the pictures.
    #[must_use]
    pub fn carries(&self) -> bool {
        !self.carried.is_empty() || !self.pictures_carried.is_empty()
    }

    /// The new gallery's title: the carried one (`gallery.xmp`'s) when brought, else the folder's.
    #[must_use]
    pub fn title_to_make(&self, bring: bool) -> String {
        match &self.carried.title {
            Some(t) if bring => t.clone(),
            _ => self.title.clone(),
        }
    }
}

/// Why a Move of an Eagle library is refused.
pub const COPY_ONLY: &str = "Eagle libraries are copied, never moved";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// The new galleries' folder names.
    pub made: Vec<String>,
    /// Pictures copied into the library.
    pub imported: usize,
    /// Pictures already in the library (or twice in the folder): skipped.
    pub duplicates: usize,
    /// Files that didn't come in (they don't decode, or couldn't be read), and on a Move the originals kept because
    /// their copy didn't read back as itself.
    pub failed: usize,
    /// Pictures left out because their EXIF (camera, place) can't be taken out here (AVIF, a JPEG XL holding EXIF, or a file the stripper
    /// refuses): never stored with it.
    pub exif_kept_out: usize,
    /// On a Move, the originals removed (each after its copy read back as itself).
    pub removed: usize,
    /// Pictures that brought tags, a rating or a star along (a source alone isn't counted: it is no tag or rating).
    pub carried: usize,
    /// Eagle picture notes (annotations) not kept: Mezzotint keeps notes per gallery.
    pub notes_left_out: usize,
    /// Sidecars that wouldn't read: left out.
    pub sidecars_unread: usize,
    /// Why the import ended early, when it did after starting: what was made until then is in `made`, so the window
    /// can still say so and undo it. Plain words, no path.
    pub error: Option<String>,
}

/// Picture types stored as they come (no decoder here) that can carry EXIF: an import leaves them out, since their
/// EXIF can't be taken out.
const EXIF_UNSTRIPPABLE: &[&str] = &["image/avif"];

/// The kind of a file only a decoder plugin reads (M25): stored as it came, under its own extension.
const PLUGIN_KIND: &str = "application/x-mezzotint-plugin";

/// The MIME type a picture file's extension stands for (`EXT`'s, plus `.jpeg`), or `PLUGIN_KIND` for an extension
/// an on decoder plugin claims.
pub(crate) fn mime_of(name: &str, claimed: &BTreeSet<String>) -> Option<&'static str> {
    let ext = name.rfind('.').map(|i| name[i..].to_ascii_lowercase())?;
    let ext = if ext == ".jpeg" { ".jpg" } else { ext.as_str() };
    EXT.iter()
        .find(|(_, e)| *e == ext)
        .map(|(m, _)| *m)
        .or_else(|| claimed.contains(&ext[1..]).then_some(PLUGIN_KIND))
}

/// A picture file found: its path, MIME type and size.
type Found = (PathBuf, &'static str, u64);

/// A folder's pictures, sorted by name, as (path, MIME type, size), how many other files it holds, and which of those
/// are its pictures' sidecars (`carried::sidecars_among`: not counted as other files). Hidden files, links and
/// subfolders are left out; links are never followed.
fn pictures_in(
    dir: &Path,
    seen: &mut usize,
    claimed: &BTreeSet<String>,
) -> std::io::Result<(Vec<Found>, usize, BTreeSet<String>)> {
    let mut out = Vec::new();
    let mut skipped = 0;
    // regular files that aren't pictures: a sidecar is one of them
    let mut others = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        *seen += 1;
        if *seen > max_files() {
            return Err(std::io::Error::other("that folder holds more than 100,000 files"));
        }
        let t = e.file_type()?; // the entry itself: a link is a link here
        let name = e.file_name().to_string_lossy().into_owned();
        if t.is_dir() {
            continue;
        }
        match mime_of(&name, claimed) {
            Some(mime) if t.is_file() && !name.starts_with('.') => out.push((e.path(), mime, e.metadata()?.len())),
            None if t.is_file() && !name.starts_with('.') => others.push(name),
            _ => skipped += 1,
        }
    }
    out.sort();
    let names: Vec<String> = out
        .iter()
        .filter_map(|p| p.0.file_name().and_then(|n| n.to_str()).map(String::from))
        .collect();
    let sidecars = crate::carried::sidecars_among(&names, &others);
    skipped += others.len() - sidecars.len();
    Ok((out, skipped, sidecars))
}

/// The folder itself when it holds pictures, plus each direct subfolder that does (one level, no symlinks, hidden
/// files skipped); pictures by `store::EXT`'s extensions; at most 100,000 files.
pub fn plan_import(dir: &Path) -> std::io::Result<Vec<PlannedGallery>> {
    plan_import_claiming(dir, &BTreeSet::new())
}

/// `plan_import`, also counting files with an extension an on decoder plugin claims (`Decoders::extensions`). An
/// Eagle library (the folder itself, or its direct `*.library` children) is planned as one (`eagle::plan`); any other
/// folder's pictures carry what their sidecars say (`carried::carried_in`).
pub fn plan_import_claiming(dir: &Path, claimed: &BTreeSet<String>) -> std::io::Result<Vec<PlannedGallery>> {
    let libraries = crate::eagle::libraries_in(dir)?;
    if !libraries.is_empty() {
        let mut out = Vec::new();
        for lib in libraries {
            out.extend(crate::eagle::plan(&lib, claimed)?);
        }
        return Ok(out);
    }
    let mut seen = 0;
    let mut subdirs = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        if e.file_type()?.is_dir() && !name.starts_with('.') {
            subdirs.push(e.path());
        }
    }
    subdirs.sort();
    let mut out = Vec::new();
    for folder in std::iter::once(dir.to_path_buf()).chain(subdirs) {
        let (pictures, skipped, sidecars) = pictures_in(&folder, &mut seen, claimed)?;
        if pictures.is_empty() {
            continue;
        }
        let title = folder
            .file_name()
            .map_or_else(|| "Imported".to_string(), |n| n.to_string_lossy().into_owned());
        let paths: Vec<PathBuf> = pictures.iter().map(|p| p.0.clone()).collect();
        let carried = crate::carried::carried_in(&folder, &paths, &sidecars);
        out.push(PlannedGallery {
            source: folder,
            title,
            pictures: pictures.len(),
            bytes: pictures.iter().map(|p| p.2).sum(),
            skipped,
            carried: carried.gallery,
            pictures_carried: carried.pictures,
            sidecars_unread: carried.unread,
            ..PlannedGallery::default()
        });
    }
    Ok(out)
}

/// Opens a regular file without following a link (one put there since the plan is refused). Non-blocking, so a
/// FIFO put in its place can't hang the import; anything but a regular file is refused once open.
pub(crate) fn open_nofollow(path: &Path) -> std::io::Result<std::fs::File> {
    use rustix::fs::{Mode as FsMode, OFlags, open};
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        FsMode::empty(),
    )?;
    let file = std::fs::File::from(fd);
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    Ok(file)
}

static TMP: AtomicU64 = AtomicU64::new(0);

/// Streams a video into a dot-named temp file in `dir` (sealed with a key), hashing its plain bytes on the way: the
/// temp file and the content id.
fn stream_in(mut from: std::fs::File, dir: &Path, key: Option<&Key>) -> std::io::Result<(PathBuf, String)> {
    let tmp = dir.join(format!(
        ".import-{}-{}.tmp",
        std::process::id(),
        TMP.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let mut hash = ContentHasher::new(key);
        let mut buf = vec![0u8; crate::sealed::CHUNK];
        let file = if let Some(k) = key {
            let mut sealer = Sealer::new(BufWriter::new(file), k.content())?;
            loop {
                let n = from.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
                sealer.write(&buf[..n])?;
            }
            sealer
                .finish()?
                .into_inner()
                .map_err(std::io::IntoInnerError::into_error)?
        } else {
            let mut out = BufWriter::new(file);
            loop {
                let n = from.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
                out.write_all(&buf[..n])?;
            }
            out.into_inner().map_err(std::io::IntoInnerError::into_error)?
        };
        file.sync_all()?;
        Ok(hash.finish())
    })();
    match result {
        Ok(id) => Ok((tmp, id)),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// A file before anything is written (`ready_one`).
enum Ready {
    /// Named by content id, prepared for the disk.
    Picture(String, Prepared),
    /// Settled already: failed, or its EXIF kept.
    Done(Outcome),
    /// A video or a plugin's file: `import_one` takes it, in order.
    Serial,
}

/// A file of a batch, its name reserved: written next, or settled.
enum Slot {
    Write(String, Prepared),
    Done(Result<Outcome, LibraryError>),
}

/// What became of one file.
enum Outcome {
    /// Written under this name, with its record; `checked` when it read back with its content id.
    Saved(FileRecord, bool),
    Duplicate,
    Failed,
    /// Its EXIF can't be taken out: left where it is.
    ExifKept,
}

impl OpenLibrary {
    /// Every picture name in the library's galleries (not the trash, not what was set aside).
    fn picture_names(&self) -> HashSet<String> {
        let images = &self.paths().images_dir;
        gallery_names(self.paths())
            .into_iter()
            .filter_map(|g| std::fs::read_dir(images.join(g)).ok())
            .flat_map(Iterator::flatten)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| picture_name(n))
            .collect()
    }

    /// Makes an empty folder for a new gallery: a random id with a key, else a free slug of its title.
    pub(crate) fn new_folder(&self, title: &str) -> Result<String, LibraryError> {
        let images = &self.paths().images_dir;
        self.paths().mkdir_in_library(images)?;
        loop {
            let name = if self.key().is_some() {
                new_gallery_id(self)
            } else {
                let mut base: String = crate::ports::scraper::slug(title).chars().take(60).collect();
                base = base.trim_matches('-').to_string();
                if !gallery_name(&base) {
                    base = "imported".into();
                }
                crate::ports::naming::free_name(&base, None, |n| images.join(n).exists())
            };
            match std::fs::create_dir(images.join(&name)) {
                Ok(()) => return Ok(name),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Copies one file into the gallery folder `dir`: checked, named by content id, written whole, then read back.
    fn import_one(
        &self,
        src: &Path,
        mime: &str,
        dir: &Path,
        names: &mut HashSet<String>,
        settings: &DownloadSettings,
        progress: &Progress,
    ) -> Result<Outcome, LibraryError> {
        let key = self.key();
        let Ok(mut file) = open_nofollow(src) else {
            return Ok(Outcome::Failed);
        };
        let ext = extension(mime, "");
        if is_video(&ext) {
            let Ok((tmp, id)) = stream_in(file, dir, key) else {
                return Ok(Outcome::Failed);
            };
            let name = id + &ext;
            let to = dir.join(&name);
            let renamed = if names.contains(&name) {
                Err(std::io::ErrorKind::AlreadyExists.into())
            } else {
                crate::trash::rename_new(&tmp, &to)
            };
            if let Err(e) = renamed {
                let _ = std::fs::remove_file(&tmp); // only our own temp file
                return Ok(if e.kind() == std::io::ErrorKind::AlreadyExists {
                    Outcome::Duplicate
                } else {
                    Outcome::Failed
                });
            }
            names.insert(name.clone());
            let bytes = crate::stored::stored_size(&to).ok();
            let checked = crate::download::store::streamed_id(&to, self).is_ok_and(|id| name.starts_with(&id));
            return Ok(Outcome::Saved(record(name, bytes, None), checked && !flipped(progress)));
        }
        if mime == PLUGIN_KIND {
            return self.import_for_plugin(src, &mut file, dir, names, progress);
        }
        drop(file);
        // a picture: made ready, its name reserved, then written, as `import_planned` does a batch of them
        match self.ready_one(src, mime, settings) {
            Ready::Picture(name, p) => {
                if !names.insert(name.clone()) {
                    return Ok(Outcome::Duplicate);
                }
                let written = match self.write_one(dir, &name, &p) {
                    Ok(true) => Ok(self.read_back(dir, &name, &p, progress)),
                    Ok(false) => Ok(Outcome::Duplicate),
                    Err(e) => Err(e),
                };
                if !matches!(written, Ok(Outcome::Saved(..))) {
                    names.remove(&name);
                }
                written
            }
            Ready::Done(o) => Ok(o),
            Ready::Serial => Ok(Outcome::Failed),
        }
    }

    /// A gallery's files taken in, in order: what became of each, up to and with the first that failed (anything
    /// written after it is removed again).
    fn import_files<'f>(
        &self,
        files: &'f [Found],
        dir: &Path,
        names: &mut HashSet<String>,
        settings: &DownloadSettings,
        progress: &Progress,
    ) -> Vec<(&'f PathBuf, Result<Outcome, LibraryError>)> {
        // a batch at a time: each picture made ready on its own core (read, decode check, EXIF out, content
        // id), its name reserved in order (the same picture twice is the same duplicate as one at a time), then
        // written and read back in order, the outcomes taken in order. A video or a plugin's file
        // is taken whole in its place. At most `batch` pictures in memory
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1).max(2));
        let mut taken: Vec<(&PathBuf, Result<Outcome, LibraryError>)> = Vec::with_capacity(files.len());
        for chunk in files.chunks(threads * 2) {
            if progress.stopped() {
                break;
            }
            let ready = crate::par_map(chunk, threads, |(src, mime, _)| self.ready_one(src, mime, settings));
            let mut slots: Vec<Slot> = Vec::with_capacity(chunk.len());
            for ((src, mime, _), r) in chunk.iter().zip(ready) {
                slots.push(match r {
                    Ready::Serial => Slot::Done(self.import_one(src, mime, dir, names, settings, progress)),
                    Ready::Done(o) => Slot::Done(Ok(o)),
                    Ready::Picture(name, p) if names.insert(name.clone()) => Slot::Write(name, p),
                    Ready::Picture(..) => Slot::Done(Ok(Outcome::Duplicate)),
                });
            }
            // written one after another, in their order: a picture's save time is what Newest first sorts by and what
            // orders a gallery whose gallery.json lists no places, so it must follow the source's order
            let mut written: Vec<Option<Result<bool, LibraryError>>> = Vec::with_capacity(slots.len());
            for s in &slots {
                let failed = written.iter().any(|w| matches!(w, Some(Err(_))));
                written.push(match s {
                    // nothing more written after a failure in the batch
                    Slot::Write(..) if failed => Some(Ok(false)),
                    Slot::Write(name, p) => Some(self.write_one(dir, name, p)),
                    Slot::Done(_) => None,
                });
            }
            // the read-backs (a read and a hash each, no save time) at once
            let back = crate::par_map(
                &slots.iter().zip(&written).collect::<Vec<_>>(),
                threads,
                |(s, w)| match (s, w) {
                    (Slot::Write(name, p), Some(Ok(true))) => Some(self.read_back(dir, name, p, progress)),
                    _ => None,
                },
            );
            let written: Vec<Option<Result<Outcome, LibraryError>>> = written
                .into_iter()
                .zip(back)
                .map(|(w, b)| {
                    w.map(|w| match (w, b) {
                        (Ok(true), Some(o)) => Ok(o),
                        (Ok(_), _) => Ok(Outcome::Duplicate),
                        (Err(e), _) => Err(e),
                    })
                })
                .collect();
            let mut failed = false;
            for (((src, _, _), slot), w) in chunk.iter().zip(slots).zip(written) {
                let outcome = match (slot, w) {
                    (Slot::Done(o), _) => o,
                    (Slot::Write(name, _), w) => {
                        let w = w.unwrap_or(Ok(Outcome::Failed));
                        if !matches!(w, Ok(Outcome::Saved(..))) {
                            names.remove(&name);
                        }
                        w
                    }
                };
                failed |= outcome.is_err();
                taken.push((src, outcome));
            }
            if failed {
                break;
            }
        }
        // written after the file that failed, in its batch: taken away again, since no record will list them (a
        // failing disk leaves no loose files, M32 Task 12)
        if let Some(at) = taken.iter().position(|(_, o)| o.is_err()) {
            for (_, outcome) in taken.drain(at + 1..) {
                if let Ok(Outcome::Saved(rec, _)) = outcome {
                    let _ = std::fs::remove_file(dir.join(&rec.file));
                    names.remove(&rec.file);
                }
            }
        }
        taken
    }

    /// A picture file read, checked to decode, its EXIF taken out and named by content id, with nothing written: the
    /// computer's part of an import, run on several files at once (`import_planned`). A video or a plugin's file is
    /// `Serial`: streamed, or routed, one at a time by `import_one`.
    fn ready_one(&self, src: &Path, mime: &str, settings: &DownloadSettings) -> Ready {
        let Ok(mut file) = open_nofollow(src) else {
            return Ready::Done(Outcome::Failed);
        };
        if is_video(&extension(mime, "")) || mime == PLUGIN_KIND {
            return Ready::Serial;
        }
        if EXIF_UNSTRIPPABLE.contains(&mime) {
            return Ready::Done(Outcome::ExifKept);
        }
        if file.metadata().map_or(true, |m| m.len() > MAX_PICTURE) {
            return Ready::Done(Outcome::Failed);
        }
        let mut bytes = Vec::new();
        // bounded: a file grown since its size was read can't take more than the cap
        if (&mut file).take(MAX_PICTURE + 1).read_to_end(&mut bytes).is_err()
            || bytes.len() as u64 > MAX_PICTURE
            || !decodes(&bytes, mime)
        {
            return Ready::Done(Outcome::Failed);
        }
        // a JPEG XL is stored as it came (ADR 0024): one holding EXIF can't be taken in with it taken out
        if mime == "image/jxl" && crate::jxl::carries_exif(&bytes) {
            return Ready::Done(Outcome::ExifKept);
        }
        // its one failure: EXIF that can't be taken out
        let Ok(p) = prepare_for_disk(bytes, mime, settings) else {
            return Ready::Done(Outcome::ExifKept);
        };
        let name = content_id(&p.bytes, self.key()) + &extension(&p.mime, "");
        Ready::Picture(name, p)
    }

    /// A ready picture written whole under `name` (reserved by the caller): false when a file of that name is
    /// already there (a duplicate).
    fn write_one(&self, dir: &Path, name: &str, p: &Prepared) -> Result<bool, LibraryError> {
        Ok(write_stored_new(&dir.join(name), &p.bytes, self.key())?)
    }

    /// A picture just written, read back: saved, `checked` when it read back with its content id.
    fn read_back(&self, dir: &Path, name: &str, p: &Prepared, progress: &Progress) -> Outcome {
        let key = self.key();
        let checked = read_stored(&dir.join(name), key).is_ok_and(|back| name.starts_with(&content_id(&back, key)));
        let rec = record(name.to_string(), Some(p.bytes.len() as u64), p.width.zip(p.height));
        Outcome::Saved(rec, checked && !flipped(progress))
    }

    /// A file only a decoder plugin reads: taken only while an on decoder routes it (magic or extension, never a
    /// format Mezzotint reads itself), stored as it came (never converted), named by content id and its extension.
    fn import_for_plugin(
        &self,
        src: &Path,
        file: &mut std::fs::File,
        dir: &Path,
        names: &mut HashSet<String>,
        progress: &Progress,
    ) -> Result<Outcome, LibraryError> {
        let key = self.key();
        let Some(decoders) = self.decoders() else {
            return Ok(Outcome::Failed);
        };
        let Some(ext) = src.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase) else {
            return Ok(Outcome::Failed);
        };
        let cap = MAX_PICTURE_BYTES as u64;
        let mut bytes = Vec::new();
        if file.metadata().map_or(true, |m| m.len() > cap)
            || file.take(cap + 1).read_to_end(&mut bytes).is_err()
            || bytes.len() as u64 > cap
        {
            return Ok(Outcome::Failed);
        }
        let name = content_id(&bytes, key) + "." + &ext;
        if !picture_name(&name) || decoders.route(&name, crate::decoders::head(&bytes)).is_none() {
            return Ok(Outcome::Failed);
        }
        if names.contains(&name) || !write_stored_new(&dir.join(&name), &bytes, key)? {
            return Ok(Outcome::Duplicate);
        }
        names.insert(name.clone());
        let checked = read_stored(&dir.join(&name), key).is_ok_and(|back| name.starts_with(&content_id(&back, key)));
        Ok(Outcome::Saved(
            record(name, Some(bytes.len() as u64), None),
            checked && !flipped(progress),
        ))
    }

    /// Each planned gallery becomes a new gallery (`mkdir_in_library`; a random id with a key, else a free slug of
    /// its title), `gallery.json` with the title and each file's size and dimensions (no source path). Each picture
    /// is checked to decode (`prepare::decodes`; videos by extension), named by content id and written with
    /// `write_stored_new` (sealed with a key; videos streamed); a name already anywhere in the library is a duplicate
    /// and skipped, with what it carried. Move removes the source file only after the written copy reads back with
    /// the same content id; a Move of a `copy_only` gallery (an Eagle library's) is refused before anything is
    /// written. With `bring`, what the plan carries lands in the same call: the gallery's title and source, each
    /// picture's source as its `page`, and one `Edit::Batch` of tags, note, ratings and stars applied before the
    /// rules hear of the gallery (its undo isn't kept: the import's own undo moves the gallery to the Trash).
    /// A stop ends it between files; what was imported until then stays, in its galleries. An error after the
    /// start ends it too, and is in the report (`error`) beside what was made, so that can still be undone.
    pub fn import(
        &self,
        plan: &[PlannedGallery],
        mode: Mode,
        bring: bool,
        progress: &Progress,
    ) -> Result<ImportReport, LibraryError> {
        if mode == Mode::Move && plan.iter().any(|g| g.copy_only) {
            return Err(std::io::Error::other(COPY_ONLY).into());
        }
        let mut report = ImportReport::default();
        progress
            .total
            .store(plan.iter().map(|g| g.pictures).sum(), Ordering::SeqCst);
        let mut names = self.picture_names();
        // the download's own preparation, with the EXIF (camera, GPS) always taken out and nothing converted
        let settings = self.import_settings()?;
        let how = How { mode, bring };
        if let Err(e) = self.import_galleries(plan, how, progress, &settings, &mut names, &mut report) {
            report.error = Some(e.to_string());
        }
        Ok(report)
    }

    fn import_galleries(
        &self,
        plan: &[PlannedGallery],
        how: How,
        progress: &Progress,
        settings: &DownloadSettings,
        names: &mut HashSet<String>,
        report: &mut ImportReport,
    ) -> Result<(), LibraryError> {
        let How { mode, bring } = how;
        // the decoders on now: a claim that went since the plan isn't taken on its promise
        let claimed = self.decoders().map_or_else(BTreeSet::new, |d| d.extensions());
        let now = now_ms();
        for g in plan {
            if progress.stopped() {
                break;
            }
            // the folder itself is never followed either: one swapped for a link since the plan is refused
            if std::fs::symlink_metadata(&g.source)?.file_type().is_symlink() {
                return Err(std::io::Error::other("a folder to import became a link").into());
            }
            let files = match &g.files {
                Some(list) => exact_files(list, &claimed, &mut report.failed),
                None => pictures_in(&g.source, &mut 0, &claimed)?.0,
            };
            let title = g.title_to_make(bring);
            let gallery = self.new_folder(&title)?;
            let dir = self.paths().images_dir.join(&gallery);
            let mut records = Vec::new();
            // each stored picture's name and what it carried, for the landing below
            let mut carried: Vec<(String, &PictureCarried)> = Vec::new();
            // a Move's originals whose copies read back as themselves: removed only once the whole gallery, its
            // gallery.json and the folder entries are on the disk
            let mut originals = Vec::new();
            let mut failure = None;
            let taken = self.import_files(&files, &dir, names, settings, progress);
            for (src, outcome) in taken {
                match outcome {
                    Ok(Outcome::Saved(mut rec, checked)) => {
                        rec.offset = records.len() as u64;
                        if bring && let Some(c) = g.pictures_carried.get(src) {
                            rec.page.clone_from(&c.source);
                            carried.push((rec.file.clone(), c));
                        }
                        records.push(rec);
                        report.imported += 1;
                        if mode == Mode::Move && checked {
                            originals.push(src.clone());
                        } else if mode == Mode::Move {
                            report.failed += 1;
                        }
                    }
                    Ok(Outcome::Duplicate) => report.duplicates += 1,
                    Ok(Outcome::Failed) => report.failed += 1,
                    Ok(Outcome::ExifKept) => report.exif_kept_out += 1,
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                }
                progress.step();
            }
            if records.is_empty() {
                // nothing of it came in: the empty folder this call made goes again
                let _ = std::fs::remove_dir(&dir);
            } else {
                let source = g
                    .carried
                    .source
                    .as_deref()
                    .filter(|_| bring)
                    .map(|url| source_entry(url, now, records.len()));
                let update = MetaUpdate {
                    title: Some(title),
                    source,
                    files: records.iter().map(file_entry).collect(),
                    ..MetaUpdate::default()
                };
                #[cfg(feature = "test-hooks")]
                if progress.fail_before_meta.load(Ordering::SeqCst) {
                    return Err(std::io::Error::other("a test failure before gallery.json").into());
                }
                if let Err(e) = update_meta(self.paths(), self.key(), &gallery, update) {
                    // no gallery.json, so no gallery: the pictures this call wrote into the folder it made go again,
                    // and the folder, rather than leave loose files nothing lists (M32 Task 12: a disk that fails
                    // mid-import); a Move's originals are all still where they were
                    for rec in &records {
                        let _ = std::fs::remove_file(dir.join(&rec.file));
                    }
                    let _ = std::fs::remove_dir(&dir);
                    report.imported -= records.len();
                    return Err(e);
                }
                self.sync_gallery(&gallery)?;
                // a whole gallery from here on: listed, so the import's undo can take it whatever follows
                report.made.push(gallery.clone());
                report.sidecars_unread += g.sidecars_unread;
                let landed = if bring {
                    self.land(&gallery, g, &carried, now, report)
                } else {
                    Ok(())
                };
                // for rules (ADR 0025): only when the window set a bus; a gallery whose carried data didn't land is
                // still made (listed, and the import's undo takes it), so the rules hear of it too
                self.publish(crate::rules::events::Event::GalleryAdded {
                    gallery: gallery.clone(),
                    how: crate::rules::events::How::Import,
                    depth: 0,
                });
                // the landing failed: the import ends here, a Move's originals kept
                landed?;
                report.removed += self.remove_originals(&dir, originals)?;
            }
            if let Some(e) = failure {
                return Err(e);
            }
        }
        Ok(())
    }
}

impl OpenLibrary {
    /// A Move's originals removed once their gallery is whole: how many went.
    fn remove_originals(&self, dir: &Path, originals: Vec<PathBuf>) -> Result<usize, LibraryError> {
        // the copies' names in their folder, and the folder's in the galleries folder, reach the disk before any
        // original goes: a power cut can't leave a picture in neither place
        sync_dir(dir)?;
        sync_dir(&self.paths().images_dir)?;
        Ok(originals
            .into_iter()
            .filter(|src| std::fs::remove_file(src).is_ok())
            .count())
    }

    /// What a new gallery carried, as one edit applied here, before the rules hear of the gallery (so a rule on a
    /// carried tag sees it, ADR 0025), and counted once it landed. Its undo isn't kept: the import's own undo moves
    /// the gallery to the Trash.
    fn land(
        &self,
        gallery: &str,
        g: &PlannedGallery,
        pictures: &[(String, &PictureCarried)],
        now: u64,
        report: &mut ImportReport,
    ) -> Result<(), LibraryError> {
        if let Some(edit) = crate::carried::landing(gallery, &g.carried, pictures)
            && let Some(e) = self.apply(&edit, now)?.stopped
        {
            return Err(e);
        }
        // a source alone isn't "tags and ratings": only what the toast says came along is counted
        report.carried += pictures
            .iter()
            .filter(|(_, p)| !p.tags.is_empty() || p.rating > 0 || p.starred)
            .count();
        report.notes_left_out += g.notes_left_out;
        Ok(())
    }
}

/// A carried gallery source as `gallery.json` records one: found now, with `saved` pictures.
fn source_entry(url: &str, now: u64, saved: usize) -> serde_json::Map<String, serde_json::Value> {
    let at = jiff::Timestamp::from_millisecond(i64::try_from(now).unwrap_or(0)).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    crate::download::meta::source_entry(url, None, &crate::download::job::iso(at), saved as u64, None)
}

/// How an import brings its galleries in.
#[derive(Clone, Copy)]
struct How {
    mode: Mode,
    /// What the plan carries comes along.
    bring: bool,
}

/// A plan's exact files (an Eagle library's) still to bring in, each a picture by its name in an item folder and an
/// `images` folder that aren't links (never followed, as the plan found them); those that no longer are count as
/// `failed`.
fn exact_files(list: &[PathBuf], claimed: &BTreeSet<String>, failed: &mut usize) -> Vec<Found> {
    let found: Vec<Found> = list
        .iter()
        .filter(|p| {
            let dir = |d: Option<&Path>| {
                d.and_then(|d| std::fs::symlink_metadata(d).ok())
                    .is_some_and(|m| m.file_type().is_dir())
            };
            let item = p.parent();
            dir(item) && dir(item.and_then(Path::parent))
        })
        .filter_map(|p| Some((p.clone(), mime_of(p.file_name()?.to_str()?, claimed)?, 0)))
        .collect();
    *failed += list.len() - found.len();
    found
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The library's MIME type for a picture's bytes, by their header (not their name): JPEG, PNG, GIF, WebP or JPEG XL.
/// `None` for anything else (AVIF too: nothing here decodes it), so a plugin can't add a file that isn't a picture
/// the library already takes.
#[must_use]
pub fn picture_mime(bytes: &[u8]) -> Option<&'static str> {
    use image::ImageFormat as F;
    // before the image crate's guess, which doesn't know JPEG XL
    if crate::jxl::is_jxl(bytes) {
        return Some("image/jxl");
    }
    match image::guess_format(bytes).ok()? {
        F::Jpeg => Some("image/jpeg"),
        F::Png => Some("image/png"),
        F::Gif => Some("image/gif"),
        F::WebP => Some("image/webp"),
        _ => None,
    }
}

/// The most a picture handed in as bytes (a plugin's) may weigh.
pub const MAX_PICTURE_BYTES: usize = 128 << 20;

impl OpenLibrary {
    /// The import's preparation: EXIF always taken out, nothing converted.
    fn import_settings(&self) -> Result<DownloadSettings, LibraryError> {
        let mut settings = read_settings(self.paths(), self.key())?;
        settings.strip_exif = true;
        settings.convert_to_webp = false;
        Ok(settings)
    }

    /// One picture's bytes into `dir` as an import stores a file: a picture kind sniffed from its header, checked to
    /// decode, EXIF taken out, named by content id, written whole (sealed with a key). `None` when it isn't one, or
    /// its name is taken in `names`.
    fn store_bytes(
        &self,
        bytes: &[u8],
        dir: &Path,
        names: &mut HashSet<String>,
        settings: &DownloadSettings,
    ) -> Result<Option<FileRecord>, LibraryError> {
        let Some(mime) = picture_mime(bytes) else {
            return Ok(None);
        };
        if bytes.len() > MAX_PICTURE_BYTES
            || !decodes(bytes, mime)
            || (mime == "image/jxl" && crate::jxl::carries_exif(bytes))
        {
            return Ok(None);
        }
        let Ok(p) = prepare_for_disk(bytes.to_vec(), mime, settings) else {
            return Ok(None);
        };
        let key = self.key();
        let name = content_id(&p.bytes, key) + &extension(&p.mime, "");
        if names.contains(&name) || !write_stored_new(&dir.join(&name), &p.bytes, key)? {
            return Ok(None);
        }
        names.insert(name.clone());
        Ok(Some(record(name, Some(p.bytes.len() as u64), p.width.zip(p.height))))
    }

    /// New pictures in an existing gallery from their bytes (`Edit::AddPictures`): stored as an import stores them,
    /// appended to `gallery.json` `files` with no `sources` entry (so Repair never fetches them). Returns the names
    /// written; bytes that aren't a picture, or one the gallery holds already, are left out.
    pub(crate) fn add_pictures(&self, gallery: &str, pictures: &[PictureBytes]) -> Result<Vec<String>, LibraryError> {
        let dir = self.paths().images_dir.join(gallery);
        if !gallery_name(gallery) || !dir.is_dir() {
            return Err(LibraryError::BadName("gallery".into()));
        }
        let settings = self.import_settings()?;
        let mut names: HashSet<String> = std::fs::read_dir(&dir)?
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        let offset = crate::download::meta::read_meta(self.paths(), self.key(), gallery)?
            .files
            .len() as u64;
        let mut records = Vec::new();
        for p in pictures {
            if let Some(mut rec) = self.store_bytes(&p.0, &dir, &mut names, &settings)? {
                rec.offset = offset + records.len() as u64;
                records.push(rec);
            }
        }
        if !records.is_empty() {
            let update = MetaUpdate {
                files: records.iter().map(file_entry).collect(),
                ..MetaUpdate::default()
            };
            update_meta(self.paths(), self.key(), gallery, update)?;
            self.sync_gallery(gallery)?;
        }
        Ok(records.into_iter().map(|r| r.file).collect())
    }

    /// A new gallery under a free name from pictures' bytes (`Edit::Imported`), titled and tagged; a picture already
    /// anywhere in the library is skipped, as an import skips it. `None` when none of them came in (nothing made).
    pub(crate) fn import_bytes(
        &self,
        title: &str,
        tags: &[String],
        pictures: &[PictureBytes],
    ) -> Result<Option<String>, LibraryError> {
        let settings = self.import_settings()?;
        let mut names = self.picture_names();
        let gallery = self.new_folder(title)?;
        let dir = self.paths().images_dir.join(&gallery);
        let mut records = Vec::new();
        for p in pictures {
            match self.store_bytes(&p.0, &dir, &mut names, &settings) {
                Ok(Some(mut rec)) => {
                    rec.offset = records.len() as u64;
                    records.push(rec);
                }
                Ok(None) => {}
                Err(e) => {
                    if records.is_empty() {
                        let _ = std::fs::remove_dir(&dir);
                    }
                    return Err(e);
                }
            }
        }
        if records.is_empty() {
            // nothing came in: the empty folder this call made goes again
            let _ = std::fs::remove_dir(&dir);
            return Ok(None);
        }
        let update = MetaUpdate {
            title: Some(title.to_owned()),
            files: records.iter().map(file_entry).collect(),
            ..MetaUpdate::default()
        };
        update_meta(self.paths(), self.key(), &gallery, update)?;
        self.sync_gallery(&gallery)?;
        if !tags.is_empty() {
            self.apply_organise(&crate::edits::Edit::Tags(vec![(gallery.clone(), tags.to_vec())]))?;
        }
        sync_dir(&dir)?;
        Ok(Some(gallery))
    }
}

fn sync_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    let _ = dir;
    Ok(())
}

/// Tests: a read-back that sees the copy changed, as a bad drive would show it.
fn flipped(progress: &Progress) -> bool {
    progress.flipped()
}

fn record(file: String, bytes: Option<u64>, dims: Option<(u32, u32)>) -> FileRecord {
    FileRecord {
        file,
        via: "import".into(),
        width: dims.map(|d| d.0),
        height: dims.map(|d| d.1),
        bytes,
        ..FileRecord::default()
    }
}
