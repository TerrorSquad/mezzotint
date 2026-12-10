//! Backups (ADR 0016): the library's stored bytes copied as they are (sealed files stay sealed, never opened) to a
//! folder the owner picked, in the data folder's own layout, with a manifest of each file's size, time and SHA-256,
//! sealed with the key. Every copy is read back before it takes its name; nothing at the destination is ever
//! removed (a file gone from the library stays there, marked `gone`). Restore copies galleries back under free names.

use crate::gallery::{gallery_name, picture_name};
use crate::key::{Key, KeyState, key_state};
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::sealed::is_sealed;
use crate::stored::{open_stored, read_stored_json, write_stored};
use crate::verify::{Progress, items};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The manifest, at the top of the backup folder; sealed with the key.
pub const MANIFEST: &str = "mezzotint-backup.json";
/// Where restored galleries are built inside the galleries folder before they take their names.
pub const RESTORING: &str = ".restoring";

/// Removes `images/.restoring`, a restore's own partial build left by a crash (its files are copies of what the
/// backup still holds). Only that exact folder, and never through a symbolic link: a link there is refused.
pub(crate) fn clear_restoring(images: &Path) -> Result<(), LibraryError> {
    let path = images.join(RESTORING);
    match std::fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_symlink() => Err(BackupError::Symlink.into()),
        Ok(m) if m.is_dir() => Ok(std::fs::remove_dir_all(&path)?),
        Ok(_) => Err(BackupError::Unknown(vec![RESTORING.into()]).into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// No error names a file or a title: they may reach a log.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("the backup folder and the library overlap")]
    Overlaps,
    #[error("that folder holds something else (another library's backup, or other files); pick an empty folder")]
    OtherLibrary,
    #[error("that folder isn't a Mezzotint backup")]
    NotABackup,
    #[error("a copied file didn't read back the same")]
    ReadBack,
    #[error("a file in the backup is damaged")]
    Damaged,
    #[error("the library's own id file is damaged; move mezzotint/library-id.json aside to make a new one")]
    IdDamaged,
    #[error("the library holds a symbolic link; move it out and try again")]
    Symlink,
    /// Its names are for the window only, never in the message.
    #[error("the galleries folder holds {} things Mezzotint didn't make; move them out and try again", .0.len())]
    Unknown(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    size: u64,
    /// The library file's modification time when copied, in nanoseconds: with the size, what "unchanged" means.
    mtime: u64,
    sha256: String,
    #[serde(default)]
    gone: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Manifest {
    v: u32,
    /// The library this folder backs up (`LIBRARY_ID` in its own folder): another library's backup is refused even
    /// when neither is encrypted. Empty in a backup made before it was written: the next backup claims it.
    #[serde(default)]
    library: String,
    files: BTreeMap<String, Entry>,
}

/// The library's own random id, in its own folder, made on its first backup or the first key saved in the keychain.
/// Plain even in an encrypted library: it is no secret (random hex digits and a digest of the folder's path salted
/// with them), and it names this library's keychain entries, which are read before any key is known (ADR 0016).
pub const LIBRARY_ID: &str = "library-id.json";

/// How many earlier ids (of this folder before a move, or of the folder it was copied from) are remembered.
const WAS_KEPT: usize = 8;

/// `library-id.json`: the id, the folder it belongs to (`folder_of`: a copy or a move is another folder), and the
/// ids it had before. A backup's copy has no `folder` (ADR 0019).
#[derive(Debug, Default, Serialize, Deserialize)]
struct IdFile {
    id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    folder: String,
    #[serde(default)]
    was: Vec<String>,
}

fn is_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// What the folder digest starts with, keeping it apart from every other digest of a path.
pub const FOLDER_LABEL: &[u8] = b"mezzotint/library-folder\0";

/// The data folder's identity: a digest of its real path (the path itself never goes into the file), salted with the
/// library's own random id, so the same path digests differently in every library and no table of common paths
/// fits them all (ADR 0019).
fn folder_of(data_dir: &Path, id: &str) -> String {
    let mut sha = Sha256::new();
    sha.update(FOLDER_LABEL);
    sha.update(id.as_bytes());
    sha.update(b"\0");
    sha.update(real(data_dir).to_string_lossy().as_bytes());
    hex(&sha.finalize()[..16])
}

/// The digest every id file held before ADR 0019: the real path's alone. Only read, to upgrade such a file.
fn unsalted_folder_of(data_dir: &Path) -> String {
    hex(&Sha256::digest(real(data_dir).to_string_lossy().as_bytes())[..16])
}

/// Writes the id file (plain, atomically).
fn write_id_file(data_dir: &Path, f: &IdFile) -> Result<(), LibraryError> {
    let own = data_dir.join(crate::paths::OWN_DIR);
    match std::fs::create_dir(&own) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
        _ => {}
    }
    write_stored(
        &own.join(LIBRARY_ID),
        &serde_json::to_vec(f).map_err(std::io::Error::other)?,
        None,
    )?;
    Ok(())
}

/// The id file and whether it is this folder's own. One holding the unsalted digest of this very folder (written
/// before ADR 0019) is its own too, and is rewritten with the salted digest and the same id, so the keychain entries
/// and backups naming that id still find it. A rewrite that fails is tried again on the next read: the id is this
/// folder's either way.
fn own_id_file(data_dir: &Path) -> Result<Option<(IdFile, bool)>, BackupError> {
    let Some(mut f) = read_id_file(data_dir)? else {
        return Ok(None);
    };
    let salted = folder_of(data_dir, &f.id);
    if f.folder == salted {
        return Ok(Some((f, true)));
    }
    if f.folder != unsalted_folder_of(data_dir) {
        return Ok(Some((f, false)));
    }
    f.folder = salted;
    let _ = write_id_file(data_dir, &f);
    Ok(Some((f, true)))
}

/// The backup's copy of the id file: the id and the earlier ones, never the folder digest. Its salt sits beside it,
/// so only leaving it off stops a lost drive confirming a guessed path (ADR 0019).
fn id_copy(id: &str, was: &[String]) -> std::io::Result<Vec<u8>> {
    serde_json::to_vec(&IdFile {
        id: id.to_string(),
        folder: String::new(),
        was: was.to_vec(),
    })
    .map_err(std::io::Error::other)
}

/// The id file, when there is one: `Err` when it is there but damaged.
fn read_id_file(data_dir: &Path) -> Result<Option<IdFile>, BackupError> {
    let path = data_dir.join(crate::paths::OWN_DIR).join(LIBRARY_ID);
    let raw = match std::fs::read(&path) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(BackupError::IdDamaged),
    };
    let f = serde_json::from_slice::<IdFile>(&raw)
        .or_else(|_| {
            serde_json::from_slice::<String>(&raw).map(|id| IdFile {
                id,
                ..IdFile::default()
            })
        })
        .map_err(|_| BackupError::IdDamaged)?;
    if is_id(&f.id) && f.was.iter().all(|w| is_id(w)) {
        Ok(Some(f))
    } else {
        Err(BackupError::IdDamaged)
    }
}

/// The library's id, when it has one made for this very folder (a copied or moved folder's file names another
/// folder: `None` until `library_id_made` gives it its own). `Err` when the file is damaged.
pub fn read_library_id(data_dir: &Path) -> Result<Option<String>, BackupError> {
    Ok(own_id_file(data_dir)?.filter(|(_, own)| *own).map(|(f, _)| f.id))
}

/// Ids this folder's file knows that aren't this folder's own: the copied or moved folder's id, and earlier ones.
/// A key found under one of them must still open this library before it is used.
#[must_use]
pub fn earlier_library_ids(data_dir: &Path) -> Vec<String> {
    let Ok(Some((f, own))) = own_id_file(data_dir) else {
        return Vec::new();
    };
    let mut out = f.was;
    if !own {
        out.insert(0, f.id);
    }
    out
}

/// The library's id, made (plain, atomically) when it has none, or a new one when the file was made for another
/// folder (this is a copy, or it moved), the old one remembered in `was`. A damaged file is reported, never
/// replaced: a new id would make every backup of this library look like another library's.
pub fn library_id_made(data_dir: &Path) -> Result<String, LibraryError> {
    let mut was = match own_id_file(data_dir)? {
        Some((f, true)) => return Ok(f.id),
        Some((f, false)) => {
            let mut was = f.was;
            was.insert(0, f.id);
            was.truncate(WAS_KEPT);
            was
        }
        None => Vec::new(),
    };
    was.dedup();
    let id = hex(&rand::random::<[u8; 16]>());
    let file = IdFile {
        folder: folder_of(data_dir, &id),
        id: id.clone(),
        was,
    };
    write_id_file(data_dir, &file)?;
    Ok(id)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BackupReport {
    pub copied: usize,
    pub unchanged: usize,
    pub bytes: u64,
    pub checked: usize,
    /// Files listed that were gone by the time their turn came (the library is in use while it backs up: a picture
    /// set aside, a gallery moved): skipped this run, not a failure. What took their place is copied next time.
    pub changed_during: usize,
}

/// A backup opened with the library's key.
pub struct Backup {
    dest: PathBuf,
    manifest: Manifest,
    key: Option<Key>,
}

/// What a restore brought back: (backup name, new name) per gallery, and why it ended early when it did after the
/// first gallery was back.
#[derive(Debug)]
pub struct Restored {
    pub galleries: Vec<(String, String)>,
    pub error: Option<LibraryError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackedUpGallery {
    pub name: String,
    pub title: String,
    pub count: usize,
}

/// A manifest path is plain folder names only: nothing in it can reach outside the backup or the library.
fn safe(rel: &str) -> bool {
    !rel.is_empty() && !rel.contains('\\') && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Reads the manifest with `key`: sealed exactly when a key is in use, and every path safe.
fn read_manifest(dest: &Path, key: Option<&Key>) -> Result<Manifest, BackupError> {
    let raw = std::fs::read(dest.join(MANIFEST)).map_err(|_| BackupError::NotABackup)?;
    if is_sealed(&raw) != key.is_some() {
        return Err(BackupError::OtherLibrary);
    }
    let bytes = open_stored(raw, key).map_err(|_| BackupError::OtherLibrary)?;
    let m: Manifest = serde_json::from_slice(&bytes).map_err(|_| BackupError::NotABackup)?;
    if m.v != 1 || !m.files.keys().all(|k| safe(k)) {
        return Err(BackupError::NotABackup);
    }
    Ok(m)
}

fn save_manifest(dest: &Path, m: &Manifest, key: Option<&Key>) -> Result<(), LibraryError> {
    let json = serde_json::to_vec(m).map_err(std::io::Error::other)?;
    write_stored(&dest.join(MANIFEST), &json, key)?;
    sync_dir(dest)
}

fn sync_dir(dir: &Path) -> Result<(), LibraryError> {
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    let _ = dir;
    Ok(())
}

fn real(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn hex(bytes: &[u8]) -> String {
    crate::key::hex(bytes)
}

/// SHA-256 of a file's bytes, read in pieces.
fn digest(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let (mut sha, mut buf) = (Sha256::new(), vec![0u8; crate::sealed::CHUNK]);
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(hex(&sha.finalize()));
        }
        sha.update(&buf[..n]);
    }
}

/// The passphrase's wrap, by its path in a backup.
fn wrap_rel() -> String {
    format!("{}/{}", crate::paths::OWN_DIR, crate::passphrase::FILE)
}

static PART: AtomicU64 = AtomicU64::new(0);

/// Restores run one at a time (`restore_backup`).
static RESTORE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Copies `src` to `<to>.part`, on disk, read back against the SHA-256 taken while copying, then renamed to `to`.
/// A copy that reads back wrong is removed (only ever our own `.part`) and nothing takes the name. The digest and
/// the bytes copied.
fn copy_checked(src: &Path, to: &Path, progress: &Progress) -> Result<(String, u64), LibraryError> {
    copy_from(std::fs::File::open(src)?, to, progress)
}

/// `copy_checked` from any reader.
fn copy_from(mut from: impl Read, to: &Path, progress: &Progress) -> Result<(String, u64), LibraryError> {
    if let Some(parent) = to.parent() {
        crate::fsio::create_dir_all(parent)?;
    }
    let mut name = to.as_os_str().to_owned();
    name.push(".part");
    let part = PathBuf::from(name);
    let result = (|| {
        // through `fsio`, so a test can fill the backup drive mid-copy (M32 Task 12)
        let mut out = crate::fsio::create(&part)?;
        let (mut sha, mut buf, mut bytes) = (Sha256::new(), vec![0u8; crate::sealed::CHUNK], 0u64);
        loop {
            let n = from.read(&mut buf)?;
            if n == 0 {
                break;
            }
            sha.update(&buf[..n]);
            out.write_all(&buf[..n])?;
            bytes += n as u64;
        }
        out.sync_all()?;
        let sha = hex(&sha.finalize());
        let mut back = digest(&part)?;
        if progress.flipped() {
            back.replace_range(..1, if back.starts_with('0') { "1" } else { "0" });
        }
        if back != sha {
            return Err(BackupError::ReadBack.into());
        }
        crate::fsio::rename(&part, to)?;
        if let Some(parent) = to.parent() {
            sync_dir(parent)?;
        }
        Ok((sha, bytes))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

fn mtime_ns(m: &std::fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| u64::try_from(d.as_nanos()).ok())
        .unwrap_or(0)
}

/// Whether the copy `entry` records at `to` is still the library file's (`size` and `mtime`): skipped this run.
fn unchanged(entry: Option<&Entry>, size: u64, mtime: u64, to: &Path) -> bool {
    entry.is_some_and(|e| {
        !e.gone
            && e.size == size
            && e.mtime == mtime
            && std::fs::symlink_metadata(to).is_ok_and(|t| t.is_file() && t.len() == size)
    })
}

/// The manifest to carry on with at `dest`, or a refusal when the folder holds anything else: another library's
/// backup (its `key-check` differs, or its manifest doesn't open with this key), or files without a manifest. An
/// empty folder gets an empty manifest first, so a run cut short still leaves a folder recognised as ours.
fn claim(
    dest: &Path,
    data_dir: &Path,
    key: Option<&Key>,
    id: &str,
    earlier: &[String],
) -> Result<Manifest, LibraryError> {
    let ours = std::fs::read(data_dir.join("key-check")).ok();
    let theirs = std::fs::read(dest.join("key-check")).ok();
    if theirs.is_some() && theirs != ours {
        return Err(BackupError::OtherLibrary.into());
    }
    if dest.join(MANIFEST).exists() {
        let mut m = read_manifest(dest, key)?;
        if !m.library.is_empty() && m.library != id && !earlier.contains(&m.library) {
            return Err(BackupError::OtherLibrary.into());
        }
        m.library = id.to_string();
        return Ok(m);
    }
    if std::fs::read_dir(dest)?.next().is_some() {
        return Err(BackupError::OtherLibrary.into());
    }
    let m = Manifest {
        v: 1,
        library: id.to_string(),
        ..Manifest::default()
    };
    save_manifest(dest, &m, key)?;
    Ok(m)
}

/// Opens a backup with the open library's key: the manifest unseals and `key-check` opens.
pub fn open_backup(dest: &Path, key: Option<&Key>) -> Result<Backup, LibraryError> {
    if !dest.join(MANIFEST).is_file() {
        return Err(BackupError::NotABackup.into());
    }
    match (key.is_some(), key_state(dest, key)) {
        (true, KeyState::Ok) | (false, KeyState::Off) => {}
        (_, state) => return Err(LibraryError::Locked(state)),
    }
    let manifest = read_manifest(dest, key).map_err(|e| match e {
        BackupError::OtherLibrary => LibraryError::Locked(KeyState::Wrong),
        e => e.into(),
    })?;
    Ok(Backup {
        dest: dest.to_path_buf(),
        manifest,
        key: key.map(|k| Key::parse(&k.to_text()).expect("a key's own text")),
    })
}

impl Backup {
    /// The galleries the backup holds (not the trash), by folder name; titles from their sealed `gallery.json`. A
    /// gallery since removed from the library is listed too: its files are kept here for exactly that.
    #[must_use]
    pub fn galleries(&self) -> Vec<BackedUpGallery> {
        let names: std::collections::BTreeSet<&str> = self
            .manifest
            .files
            .keys()
            .filter_map(|rel| rel.strip_prefix("images/")?.split_once('/').map(|(g, _)| g))
            .filter(|g| gallery_name(g))
            .collect();
        let out = names.into_iter().map(|g| {
            let count = self.restored(g).iter().filter(|(f, _)| picture_name(f)).count();
            (g.to_string(), count)
        });
        out.into_iter()
            .map(|(name, count)| {
                let meta: serde_json::Value = read_stored_json(
                    &self.dest.join("images").join(&name).join("gallery.json"),
                    self.key.as_ref(),
                    serde_json::Value::Null,
                )
                .unwrap_or_default();
                let title = meta
                    .get("title")
                    .and_then(serde_json::Value::as_str)
                    .filter(|t| !t.is_empty())
                    .map_or_else(|| name.clone(), String::from);
                BackedUpGallery { name, title, count }
            })
            .collect()
    }

    /// The galleries hidden in the backup's own copy of the marks (ADR 0019), so one hidden when the backup was made
    /// stays out of the Restore list even when the library no longer has it. None when the copy is there but
    /// doesn't read.
    #[must_use]
    pub fn hidden_galleries(&self) -> Option<std::collections::HashSet<String>> {
        crate::labels::hidden_in(
            &self.dest.join(crate::paths::OWN_DIR).join(crate::labels::LABELS),
            self.key.as_ref(),
        )
    }

    /// The files a restore of `gallery` brings back, by their path in it: those still in the library at the last
    /// backup, or every one when the whole gallery has gone since.
    fn restored(&self, gallery: &str) -> Vec<(String, &Entry)> {
        let prefix = format!("images/{gallery}/");
        let all: Vec<(String, &Entry)> = self
            .manifest
            .files
            .iter()
            .filter_map(|(rel, e)| rel.strip_prefix(&prefix).map(|f| (f.to_string(), e)))
            .collect();
        if all.iter().any(|(_, e)| !e.gone) {
            all.into_iter().filter(|(_, e)| !e.gone).collect()
        } else {
            all
        }
    }

    /// Every manifest entry's digest checked, and the passphrase's wrap read within its bounds (ADR 0016, amended
    /// 2026-12-22): the damaged paths. None when stopped.
    pub fn check(&self, progress: &Progress) -> Result<Option<Vec<String>>, LibraryError> {
        let wrap = wrap_rel();
        progress.total.store(self.manifest.files.len(), Ordering::SeqCst);
        let mut damaged = Vec::new();
        for (rel, e) in &self.manifest.files {
            if progress.stopped() {
                return Ok(None);
            }
            let path = self.dest.join(rel);
            let fine = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == e.size)
                && digest(&path).is_ok_and(|d| d == e.sha256)
                && (*rel != wrap || crate::passphrase::read_checked(&self.dest.join(crate::paths::OWN_DIR)).is_ok());
            if !fine {
                damaged.push(rel.clone());
            }
            progress.step();
        }
        Ok(Some(damaged))
    }
}

impl OpenLibrary {
    /// `open_backup` with this library's own key.
    pub fn open_backup(&self, dest: &Path) -> Result<Backup, LibraryError> {
        open_backup(dest, self.key())
    }

    /// Copies the stored bytes of `images/` (trash included), `key-check`, `collections.json` and the own files
    /// (`passphrase.json` too; not `index.db*`, `partial/`, `models/`, `convert.json`, `seen.json`, `places.json`) to `dest`: a file whose size and
    /// mtime match the manifest is skipped; others go to `<path>.part`, are synced, read back and checked against the
    /// SHA-256 taken while copying, then renamed. Never deletes at `dest`: files gone from the library are kept and marked `gone`.
    /// Refuses `dest` inside the data folder (or the reverse), and a `dest` holding another library's backup
    /// (keyed: its `key-check` bytes differ; plain: no manifest but files present). None when stopped.
    pub fn backup(&self, dest: &Path, progress: &Progress) -> Result<Option<BackupReport>, LibraryError> {
        let lib = self.paths();
        if !dest.is_dir() {
            return Err(LibraryError::NotFound(dest.to_path_buf()));
        }
        let d = real(dest);
        for p in [&lib.data_dir, &lib.images_dir] {
            let r = real(p);
            if d.starts_with(&r) || r.starts_with(&d) {
                return Err(BackupError::Overlaps.into());
            }
        }
        // before the listing, so the id's own file is backed up with the rest
        let id = self.library_id()?;
        // the ids this folder had before (it moved): their backups are still this library's
        let earlier = earlier_library_ids(&lib.data_dir);
        // this folder's own file now, so `earlier` is its `was`
        let (id_rel, id_copy) = (
            format!("{}/{}", crate::paths::OWN_DIR, LIBRARY_ID),
            id_copy(&id, &earlier)?,
        );
        let (mut items, unknown) = items(lib)?;
        // the passphrase's wrap goes too (ADR 0016, amended 2026-12-22): a backup opens with the passphrase alone, at
        // the cost of offline guesses against Argon2id by whoever holds the drive. What was opened is history, not
        // the owner's work (ADR 0017)
        let seen = format!("{}/{}", crate::paths::OWN_DIR, crate::seen::FILE);
        let places = format!("{}/{}", crate::paths::OWN_DIR, crate::places::FILE);
        items.retain(|i| i.rel != seen && i.rel != places);
        if items.iter().any(|i| i.link) {
            return Err(BackupError::Symlink.into());
        }
        if !unknown.is_empty() {
            return Err(BackupError::Unknown(unknown).into());
        }
        let key = self.key();
        let mut m = claim(dest, &lib.data_dir, key, &id, &earlier)?;
        progress.total.store(items.len(), Ordering::SeqCst);
        let mut report = BackupReport::default();
        let mut seen = HashSet::new();
        let run = (|| {
            for it in &items {
                if progress.stopped() {
                    return Ok(false);
                }
                progress.before(&it.path);
                let meta = match std::fs::symlink_metadata(&it.path) {
                    Ok(m) => m,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        report.changed_during += 1;
                        progress.step();
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                };
                let copy = (it.rel == id_rel).then_some(&id_copy[..]);
                let size = copy.map_or(meta.len(), |c| c.len() as u64);
                let mtime = mtime_ns(&meta);
                let to = dest.join(&it.rel);
                if unchanged(m.files.get(&it.rel), size, mtime, &to) {
                    report.unchanged += 1;
                } else {
                    let copied = match copy {
                        Some(c) => copy_from(c, &to, progress),
                        None => copy_checked(&it.path, &to, progress),
                    };
                    let (sha256, bytes) = match copied {
                        Ok(c) => c,
                        Err(LibraryError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound && !it.path.exists() => {
                            report.changed_during += 1;
                            progress.step();
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    m.files.insert(
                        it.rel.clone(),
                        Entry {
                            size: bytes,
                            mtime,
                            sha256,
                            gone: false,
                        },
                    );
                    report.copied += 1;
                    report.checked += 1;
                    report.bytes += bytes;
                }
                seen.insert(it.rel.clone());
                progress.step();
            }
            Ok::<_, LibraryError>(true)
        })();
        // what was copied is recorded whatever happened, so the next run skips it
        let finished = match run {
            Ok(f) => f,
            Err(e) => {
                let _ = save_manifest(dest, &m, key);
                return Err(e);
            }
        };
        if finished {
            for (rel, e) in &mut m.files {
                e.gone = !seen.contains(rel);
            }
        }
        save_manifest(dest, &m, key)?;
        Ok(finished.then_some(report))
    }

    /// Copies galleries back through `images/.restoring/`, checked against the manifest, then renamed to the name
    /// they had or a free one (`<name>-2` plain, a new id with a key). Never overwrites. Returns (backup name, new
    /// name) for each gallery restored (those before a stop). A failure after a gallery was restored is in the
    /// answer's `error`, beside the galleries already back (they stay, and can be undone); `Err` only when nothing
    /// changed.
    pub fn restore_backup(
        &self,
        backup: &Backup,
        names: &[String],
        progress: &Progress,
    ) -> Result<Restored, LibraryError> {
        let mut out = Vec::new();
        let mut result = self.restore_into(backup, names, progress, &mut out);
        if !out.is_empty() {
            result = result.and(self.restore_passphrase(backup));
        }
        match result {
            Ok(()) => Ok(Restored {
                galleries: out,
                error: None,
            }),
            Err(e) if out.is_empty() => Err(e),
            Err(e) => Ok(Restored {
                galleries: out,
                error: Some(e),
            }),
        }
    }

    fn restore_into(
        &self,
        backup: &Backup,
        names: &[String],
        progress: &Progress,
        out: &mut Vec<(String, String)>,
    ) -> Result<(), LibraryError> {
        if backup.key.as_ref().map(Key::content) != self.key().map(Key::content) {
            return Err(LibraryError::Locked(KeyState::Wrong));
        }
        let held: Vec<String> = backup.galleries().into_iter().map(|g| g.name).collect();
        if let Some(bad) = names.iter().find(|n| !gallery_name(n) || !held.contains(n)) {
            return Err(LibraryError::BadName(bad.clone()));
        }
        let images = &self.paths().images_dir;
        let plan: Vec<(String, Vec<(String, &Entry)>)> =
            names.iter().map(|n| (n.clone(), backup.restored(n))).collect();
        progress
            .total
            .store(plan.iter().map(|(_, f)| f.len()).sum(), Ordering::SeqCst);
        self.paths().mkdir_in_library(images)?;
        // one restore at a time in this process (the instance lock keeps other processes out): clearing
        // `.restoring` below would otherwise take a running restore's build from under it
        let _one = RESTORE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // a build a crash left is redone from the backup, not trusted
        clear_restoring(images)?;
        let staging = images.join(RESTORING);
        std::fs::create_dir(&staging)?;
        for (name, files) in plan {
            let stage = staging.join(format!(
                "{}-{}",
                std::process::id(),
                PART.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&stage)?;
            let built = (|| {
                for (file, e) in &files {
                    if progress.stopped() {
                        return Ok(false);
                    }
                    let src = backup.dest.join("images").join(&name).join(file);
                    if !std::fs::symlink_metadata(&src).is_ok_and(|m| m.is_file()) {
                        return Err(BackupError::Damaged.into());
                    }
                    let (sha, _) = copy_checked(&src, &stage.join(file), progress)?;
                    if sha != e.sha256 {
                        return Err(BackupError::Damaged.into());
                    }
                    progress.step();
                }
                Ok::<_, LibraryError>(true)
            })();
            match built {
                Ok(true) => {}
                other => {
                    // only the folder this call made
                    let _ = std::fs::remove_dir_all(&stage);
                    let _ = std::fs::remove_dir(&staging);
                    return other.map(|_| ());
                }
            }
            let to = self.claim_name(&name)?;
            // onto the empty folder just claimed: a name taken meanwhile was never overwritten
            if let Err(e) = std::fs::rename(&stage, images.join(&to)) {
                // the claimed folder is still empty and ours: it goes, and the build with it
                let _ = std::fs::remove_dir(images.join(&to));
                let _ = std::fs::remove_dir_all(&stage);
                let _ = std::fs::remove_dir(&staging);
                return Err(e.into());
            }
            sync_dir(images)?;
            self.sync_gallery(&to)?;
            out.push((name, to));
        }
        let _ = std::fs::remove_dir(&staging);
        Ok(())
    }

    /// The backup's passphrase wrap placed in this library when it has none (ADR 0016, amended 2026-12-22), so
    /// galleries restored into a fresh folder of the same library open with the passphrase alone. Never over a wrap
    /// already here, and not one the library had dropped by its last backup (`gone`). The key is the backup's own
    /// (`restore_into` refuses any other), so the wrap opens this library; a restore into a library under another
    /// key never gets here, as galleries are never sealed again on the way in. The copy must match the manifest's
    /// digest and read within the wrap's bounds; it is written 0600, as `passphrase::set` writes it.
    fn restore_passphrase(&self, backup: &Backup) -> Result<(), LibraryError> {
        let Some(e) = backup.manifest.files.get(&wrap_rel()).filter(|e| !e.gone) else {
            return Ok(());
        };
        let own = self.paths().data_dir.join(crate::paths::OWN_DIR);
        // one restore at a time, and Mezzotint's lock keeps other processes out: nothing sets one meanwhile
        if self.key().is_none() || crate::passphrase::has_passphrase(&own) {
            return Ok(());
        }
        let raw = crate::passphrase::read_checked(&backup.dest.join(crate::paths::OWN_DIR))
            .map_err(|_| BackupError::Damaged)?;
        if hex(&Sha256::digest(&raw)) != e.sha256 {
            return Err(BackupError::Damaged.into());
        }
        crate::fsio::create_dir_all(&own)?;
        crate::stored::write_stored_private(&own.join(crate::passphrase::FILE), &raw, None)?;
        Ok(())
    }

    /// The library's random id (`LIBRARY_ID`), made and saved the first time it is asked for.
    fn library_id(&self) -> Result<String, LibraryError> {
        library_id_made(&self.paths().data_dir)
    }

    /// Makes an empty folder under the name a restored gallery takes: its own when free, else `<name>-2`, … (plain)
    /// or a new id (keyed). `create_dir` fails when the name is taken, so nothing is ever replaced.
    fn claim_name(&self, name: &str) -> Result<String, LibraryError> {
        let images = &self.paths().images_dir;
        let mut candidate = name.to_string();
        loop {
            match std::fs::create_dir(images.join(&candidate)) {
                Ok(()) => return Ok(candidate),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
            candidate = if self.key().is_some() {
                crate::download::store::new_gallery_id(self)
            } else {
                crate::ports::naming::free_name(name, None, |n| images.join(n).exists())
            };
        }
    }
}
