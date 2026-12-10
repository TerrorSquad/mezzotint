//! Importing a folder (ADR 0016): the folder and its direct subfolders become new galleries, each picture copied in
//! through the download's own path (checked to decode within the caps, EXIF taken out, named by content id, sealed
//! with a key). A picture already in the library is skipped. Nothing outside the library is touched, except that a
//! Move removes an original once its copy reads back with the same content id. No source path is recorded.

use crate::download::meta::{FileRecord, MetaUpdate, file_entry, update_meta};
use crate::download::prepare::{decodes, prepare_for_disk};
use crate::download::settings::{DownloadSettings, read_settings};
use crate::download::store::{EXT, extension, new_gallery_id};
use crate::edits::PictureBytes;
use crate::gallery::{gallery_name, gallery_names, is_video, picture_name};
use crate::key::{ContentHasher, Key, content_id};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::sealed::Sealer;
use crate::stored::{read_stored, write_stored_new};
use crate::verify::Progress;
use std::collections::{BTreeSet, HashSet};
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedGallery {
    pub source: PathBuf,
    pub title: String,
    pub pictures: usize,
    pub bytes: u64,
    /// Files in the folder that aren't pictures (or are hidden, or links): left where they are.
    pub skipped: usize,
}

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
    /// Why the import ended early, when it did after starting: what was made until then is in `made`, so the window
    /// can still say so and undo it. Plain words, no path.
    pub error: Option<String>,
}

/// Picture types stored as they come (no decoder here) that can carry EXIF: an import leaves them out, since their
/// EXIF can't be taken out.
const EXIF_UNSTRIPPABLE: &[&str] = &["image/avif"];

/// The kind of a file only a decoder plugin reads (M25): stored as it came, under its own extension.
const PLUGIN_KIND: &str = "application/x-stillroom-plugin";

/// The MIME type a picture file's extension stands for (`EXT`'s, plus `.jpeg`), or `PLUGIN_KIND` for an extension
/// an on decoder plugin claims.
fn mime_of(name: &str, claimed: &BTreeSet<String>) -> Option<&'static str> {
    let ext = name.rfind('.').map(|i| name[i..].to_ascii_lowercase())?;
    let ext = if ext == ".jpeg" { ".jpg" } else { ext.as_str() };
    EXT.iter()
        .find(|(_, e)| *e == ext)
        .map(|(m, _)| *m)
        .or_else(|| claimed.contains(&ext[1..]).then_some(PLUGIN_KIND))
}

/// A folder's pictures, sorted by name, as (path, MIME type, size), and how many other files it holds. Hidden
/// files, links and subfolders are left out; links are never followed.
/// A picture file found: its path, MIME type and size.
type Found = (PathBuf, &'static str, u64);

fn pictures_in(dir: &Path, seen: &mut usize, claimed: &BTreeSet<String>) -> std::io::Result<(Vec<Found>, usize)> {
    let mut out = Vec::new();
    let mut skipped = 0;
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
            _ => skipped += 1,
        }
    }
    out.sort();
    Ok((out, skipped))
}

/// The folder itself when it holds pictures, plus each direct subfolder that does (one level, no symlinks, hidden
/// files skipped); pictures by `store::EXT`'s extensions; at most 100,000 files.
pub fn plan_import(dir: &Path) -> std::io::Result<Vec<PlannedGallery>> {
    plan_import_claiming(dir, &BTreeSet::new())
}

/// `plan_import`, also counting files with an extension an on decoder plugin claims (`Decoders::extensions`).
pub fn plan_import_claiming(dir: &Path, claimed: &BTreeSet<String>) -> std::io::Result<Vec<PlannedGallery>> {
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
        let (pictures, skipped) = pictures_in(&folder, &mut seen, claimed)?;
        if pictures.is_empty() {
            continue;
        }
        let title = folder
            .file_name()
            .map_or_else(|| "Imported".to_string(), |n| n.to_string_lossy().into_owned());
        out.push(PlannedGallery {
            source: folder,
            title,
            pictures: pictures.len(),
            bytes: pictures.iter().map(|p| p.2).sum(),
            skipped,
        });
    }
    Ok(out)
}

/// Opens a regular file without following a link (one put there since the plan is refused). Non-blocking, so a
/// FIFO put in its place can't hang the import; anything but a regular file is refused once open.
fn open_nofollow(path: &Path) -> std::io::Result<std::fs::File> {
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
        if EXIF_UNSTRIPPABLE.contains(&mime) {
            return Ok(Outcome::ExifKept);
        }
        if file.metadata().map_or(true, |m| m.len() > MAX_PICTURE) {
            return Ok(Outcome::Failed);
        }
        let mut bytes = Vec::new();
        // bounded: a file grown since its size was read can't take more than the cap
        if (&mut file).take(MAX_PICTURE + 1).read_to_end(&mut bytes).is_err()
            || bytes.len() as u64 > MAX_PICTURE
            || !decodes(&bytes, mime)
        {
            return Ok(Outcome::Failed);
        }
        // a JPEG XL is stored as it came (ADR 0024): one holding EXIF can't be taken in with it taken out
        if mime == "image/jxl" && crate::jxl::carries_exif(&bytes) {
            return Ok(Outcome::ExifKept);
        }
        // its one failure: EXIF that can't be taken out
        let Ok(p) = prepare_for_disk(bytes, mime, settings) else {
            return Ok(Outcome::ExifKept);
        };
        let name = content_id(&p.bytes, key) + &extension(&p.mime, "");
        if names.contains(&name) || !write_stored_new(&dir.join(&name), &p.bytes, key)? {
            return Ok(Outcome::Duplicate);
        }
        names.insert(name.clone());
        let checked = read_stored(&dir.join(&name), key).is_ok_and(|back| name.starts_with(&content_id(&back, key)));
        let rec = record(name, Some(p.bytes.len() as u64), p.width.zip(p.height));
        Ok(Outcome::Saved(rec, checked && !flipped(progress)))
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
    /// and skipped. Move removes the source file only after the written copy reads back with the same content id.
    /// A stop ends it between files; what was imported until then stays, in its galleries. An error after the
    /// start ends it too, and is in the report (`error`) beside what was made, so that can still be undone.
    pub fn import(
        &self,
        plan: &[PlannedGallery],
        mode: Mode,
        progress: &Progress,
    ) -> Result<ImportReport, LibraryError> {
        let mut report = ImportReport::default();
        progress
            .total
            .store(plan.iter().map(|g| g.pictures).sum(), Ordering::SeqCst);
        let mut names = self.picture_names();
        // the download's own preparation, with the EXIF (camera, GPS) always taken out and nothing converted
        let settings = self.import_settings()?;
        if let Err(e) = self.import_galleries(plan, mode, progress, &settings, &mut names, &mut report) {
            report.error = Some(e.to_string());
        }
        Ok(report)
    }

    fn import_galleries(
        &self,
        plan: &[PlannedGallery],
        mode: Mode,
        progress: &Progress,
        settings: &DownloadSettings,
        names: &mut HashSet<String>,
        report: &mut ImportReport,
    ) -> Result<(), LibraryError> {
        // the decoders on now: a claim that went since the plan isn't taken on its promise
        let claimed = self.decoders().map_or_else(BTreeSet::new, |d| d.extensions());
        for g in plan {
            if progress.stopped() {
                break;
            }
            // the folder itself is never followed either: one swapped for a link since the plan is refused
            if std::fs::symlink_metadata(&g.source)?.file_type().is_symlink() {
                return Err(std::io::Error::other("a folder to import became a link").into());
            }
            let (files, _) = pictures_in(&g.source, &mut 0, &claimed)?;
            let gallery = self.new_folder(&g.title)?;
            let dir = self.paths().images_dir.join(&gallery);
            let mut records = Vec::new();
            // a Move's originals whose copies read back as themselves: removed only once the whole gallery, its
            // gallery.json and the folder entries are on the disk
            let mut originals = Vec::new();
            let mut failure = None;
            for (src, mime, _) in &files {
                if progress.stopped() {
                    break;
                }
                match self.import_one(src, mime, &dir, names, settings, progress) {
                    Ok(Outcome::Saved(mut rec, checked)) => {
                        rec.offset = records.len() as u64;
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
                let update = MetaUpdate {
                    title: Some(g.title.clone()),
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
                // for rules (ADR 0025): only when the window set a bus
                self.publish(crate::rules::events::Event::GalleryAdded {
                    gallery: gallery.clone(),
                    how: crate::rules::events::How::Import,
                    depth: 0,
                });
                report.made.push(gallery);
                // the copies' names in their folder, and the folder's in the galleries folder, reach the disk before
                // any original goes: a power cut can't leave a picture in neither place
                sync_dir(&dir)?;
                sync_dir(&self.paths().images_dir)?;
                for src in originals {
                    if std::fs::remove_file(src).is_ok() {
                        report.removed += 1;
                    }
                }
            }
            if let Some(e) = failure {
                return Err(e);
            }
        }
        Ok(())
    }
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
        let mut settings = read_settings(self.paths(), self.key(), &|_| None)?;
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
