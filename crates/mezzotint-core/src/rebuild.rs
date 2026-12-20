//! The rebuild file (ADR 0031): a sealed record of what the library downloaded (every gallery's title, sources and
//! picture addresses, its tags, note and marks, the collections, the subscriptions and the downloads that haven't
//! made their gallery yet), written into a folder the owner's sync program uploads, from which a library can be rebuilt by downloading it again.
//!
//! It is always sealed with a rebuild passphrase (Argon2id + AES-256-GCM, `passphrase.rs`'s wrap and bounds), never
//! the library key: a plain library has none, and a new machine shouldn't need the recovery key. To write on its own
//! Mezzotint keeps the derived key (never the passphrase) in the own file `<data>/mezzotint/rebuild.json`, sealed
//! with the library key when there is one. No request of any kind is made here.

use crate::collections::{Collection as LibCollection, new_collection_id};
use crate::download::job::iso;
use crate::download::meta::{GalleryMeta, meta_json, meta_lock, read_meta, source_entry};
use crate::download::queue::Downloads;
use crate::download::watch::{Subscription as Watch, WatchKind};
use crate::edits::Edit;
use crate::key::hex;
use crate::library::OpenLibrary;
use crate::passphrase::{NONCE_BYTES, Params, SALT_BYTES, bounded, derive, new_params, strong_enough, unhex};
use crate::paths::LibraryError;
use crate::stored::{StoredError, read_stored, write_stored};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use rand::TryRng;
use rand::rngs::SysRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// The own file: folder, salt, parameters, derived key and the last write.
pub const FILE: &str = "rebuild.json";
/// Format identifiers (ADR 0031): changing either makes older rebuild files unreadable.
pub const MAGIC: &[u8; 8] = b"MZREBLD1";
const AAD: &[u8] = b"mezzotint-rebuild-v1";
/// The plaintext's version this build writes. It reads every version up to it (2 added `downloads`, 3 `collages`).
pub const VERSION: u32 = 3;
/// A bigger file isn't read at all.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// The newest rebuild files kept in the folder.
pub const KEEP: usize = 5;
const PREFIX: &str = "mezzotint-rebuild-";
const SUFFIX: &str = ".mzrebuild";
/// Magic, three `u32`s, salt, nonce.
const HEADER: usize = 8 + 12 + SALT_BYTES + NONCE_BYTES;

#[derive(Debug, thiserror::Error)]
pub enum RebuildError {
    /// A GCM tag that doesn't check, or bytes that aren't a rebuild file: the same words, as they can't be told apart.
    #[error("wrong passphrase or not a rebuild file")]
    Wrong,
    #[error("the rebuild file is damaged")]
    Damaged,
    #[error("this rebuild file was made by a newer Mezzotint")]
    Newer,
    #[error("a rebuild passphrase is at least 12 characters")]
    Short,
    #[error("that folder isn't there")]
    NotAFolder,
    #[error("pick a folder outside the library")]
    InLibrary,
    #[error(transparent)]
    Library(#[from] LibraryError),
    #[error("{}", crate::paths::io_words(.0))]
    Io(#[from] std::io::Error),
}

impl From<StoredError> for RebuildError {
    fn from(e: StoredError) -> Self {
        RebuildError::Library(e.into())
    }
}

// ---- the sealed format ----

/// A key derived from the rebuild passphrase, with the salt and parameters it was derived under (written in every
/// file's header). `Debug` shows neither key nor salt.
#[derive(Clone)]
pub struct RebuildKey {
    key: Zeroizing<[u8; 32]>,
    salt: [u8; SALT_BYTES],
    params: Params,
}

impl std::fmt::Debug for RebuildKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RebuildKey(..)")
    }
}

impl RebuildKey {
    /// A new key for `passphrase` (at least 12 characters): a fresh salt, `passphrase::new_params` (cheap in tests
    /// behind `CHEAP_NEW_WRAPS`).
    pub fn new(passphrase: &str) -> Result<RebuildKey, RebuildError> {
        if !strong_enough(passphrase) {
            return Err(RebuildError::Short);
        }
        let mut salt = [0u8; SALT_BYTES];
        SysRng.try_fill_bytes(&mut salt).expect("the OS has randomness");
        let params = new_params();
        let key = derive(passphrase, &salt, bounded(params).map_err(|_| RebuildError::Damaged)?)
            .map_err(|_| RebuildError::Damaged)?;
        Ok(RebuildKey { key, salt, params })
    }
}

/// `plaintext` sealed under `k`: `MAGIC`, m, t, p (little-endian `u32`s), the salt, a fresh nonce, then the
/// AES-256-GCM ciphertext with `AAD`.
#[must_use]
pub fn seal(plaintext: &[u8], k: &RebuildKey) -> Vec<u8> {
    let mut nonce = [0u8; NONCE_BYTES];
    SysRng.try_fill_bytes(&mut nonce).expect("the OS has randomness");
    let ct = Aes256Gcm::new(&(*k.key).into())
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: plaintext,
                aad: AAD,
            },
        )
        .expect("AES-GCM encrypt does not fail under 64 GiB");
    let mut out = Vec::with_capacity(HEADER + ct.len());
    out.extend_from_slice(MAGIC);
    for n in [k.params.m_kib, k.params.t, k.params.p] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out.extend_from_slice(&k.salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

/// The plaintext of a rebuild file. The header is checked against the bounds before Argon2 runs, so a planted file
/// can't make it allocate or loop without limit. Argon2 runs whatever the passphrase, so every wrong one takes as
/// long and says the same.
pub fn open(bytes: &[u8], passphrase: &str) -> Result<Zeroizing<Vec<u8>>, RebuildError> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(RebuildError::Damaged);
    }
    if bytes.len() < MAGIC.len() || &bytes[..MAGIC.len()] != MAGIC {
        return Err(RebuildError::Wrong);
    }
    if bytes.len() < HEADER {
        return Err(RebuildError::Damaged);
    }
    let u = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"));
    let params = Params {
        m_kib: u(8),
        t: u(12),
        p: u(16),
    };
    let argon = bounded(params).map_err(|_| RebuildError::Damaged)?;
    let salt = &bytes[20..20 + SALT_BYTES];
    let nonce: [u8; NONCE_BYTES] = bytes[20 + SALT_BYTES..HEADER].try_into().expect("nonce bytes");
    let key = derive(passphrase, salt, argon).map_err(|_| RebuildError::Damaged)?;
    Aes256Gcm::new(&(*key).into())
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &bytes[HEADER..],
                aad: AAD,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| RebuildError::Wrong)
}

// ---- the contents ----

/// What a rebuild file holds (version 3). Unknown keys are ignored on read; a newer version is refused.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Contents {
    pub version: u32,
    /// When it was written (ms); not part of the digest that says whether anything changed.
    #[serde(default)]
    pub made: u64,
    #[serde(default)]
    pub galleries: Vec<Gallery>,
    #[serde(default)]
    pub collections: Vec<Collection>,
    #[serde(default)]
    pub subscriptions: Vec<Subscription>,
    /// Downloads queued, running, paused or failed that haven't made their gallery yet.
    #[serde(default)]
    pub downloads: Vec<Download>,
    /// Collage galleries (ADR 0039): not in `galleries` (they have no address to fetch); rebuilt empty, holding their
    /// recipe, for **Make again**.
    #[serde(default)]
    pub collages: Vec<Collage>,
}

/// A collage gallery: its title, marks and recipe, and the gallery it was made from as an index into
/// `Contents::galleries` (folder names change on a rebuild); `None` when that gallery isn't in the file.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Collage {
    pub title: String,
    #[serde(default)]
    pub source: Option<usize>,
    pub recipe: crate::collage::Recipe,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub safe: bool,
}

/// An unfinished download: the address it was added with. (Adding has no choice of gallery: an address already in
/// the library goes into that gallery by itself.)
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub url: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Gallery {
    pub title: String,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub files: Vec<FileRef>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub safe: bool,
}

/// One picture's addresses, as `gallery.json` `files[]` records them.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct FileRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    /// Indexes into `Contents::galleries`.
    #[serde(default)]
    pub galleries: Vec<usize>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Subscription {
    pub url: String,
    pub kind: WatchKind,
    pub every_hours: u32,
    #[serde(default)]
    pub night_only: bool,
}

impl Gallery {
    /// Whether Repair can fetch anything for it.
    #[must_use]
    pub fn has_source(&self) -> bool {
        !self.sources.is_empty()
    }
}

/// What the rebuild dialog shows before Download.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    pub galleries: usize,
    pub with_source: usize,
    pub without_source: usize,
    /// Picture addresses recorded in the galleries with a source.
    pub pictures: usize,
    /// Distinct sites among the sources.
    pub sites: usize,
    pub collections: usize,
    pub subscriptions: usize,
    /// Unfinished downloads, queued again by a rebuild.
    pub downloads: usize,
    /// The titles of the galleries with no address: listed, never made.
    pub no_source: Vec<String>,
}

impl Contents {
    #[must_use]
    pub fn summary(&self) -> Summary {
        let (with, without): (Vec<&Gallery>, Vec<&Gallery>) = self.galleries.iter().partition(|g| g.has_source());
        let sites: BTreeSet<String> = with
            .iter()
            .flat_map(|g| &g.sources)
            .filter_map(|u| crate::ports::port_util::site_of(u).ok())
            .collect();
        Summary {
            galleries: self.galleries.len(),
            with_source: with.len(),
            without_source: without.len(),
            pictures: with
                .iter()
                .map(|g| g.files.iter().filter(|f| f.src.is_some()).count())
                .sum(),
            sites: sites.len(),
            collections: self.collections.len(),
            subscriptions: self.subscriptions.len(),
            downloads: self.downloads.len(),
            no_source: without.iter().map(|g| g.title.clone()).collect(),
        }
    }
}

/// A rebuild file's contents, opened with its passphrase. Reads no disk: the app reads the picked file with
/// `read_file`.
pub fn read(bytes: &[u8], passphrase: &str) -> Result<Contents, RebuildError> {
    #[derive(Deserialize)]
    struct Head {
        version: u32,
    }
    let plain = open(bytes, passphrase)?;
    let head: Head = serde_json::from_slice(&plain).map_err(|_| RebuildError::Damaged)?;
    match head.version {
        1..=VERSION => serde_json::from_slice(&plain).map_err(|_| RebuildError::Damaged),
        v if v > VERSION => Err(RebuildError::Newer),
        _ => Err(RebuildError::Damaged),
    }
}

/// `read` of the file at `path`, read once with a bound (a file swapped for a huge one is never read whole).
pub fn read_file(path: &Path, passphrase: &str) -> Result<Contents, RebuildError> {
    let mut raw = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut raw)?;
    read(&raw, passphrase)
}

/// The library's record as it is now (`made` 0). Every gallery, hidden or not: the rebuild file is the owner's own
/// record, sealed, like a backup, so it reads through the engine-side `every_gallery` and carries each gallery's
/// hidden and safe marks for a rebuild to set again. The Trash is left out. The downloads come from the job files:
/// each one not done whose gallery folder isn't there yet (a Repair or a subscription's check is left out: the gallery
/// or the subscription brings it back).
pub fn contents(lib: &OpenLibrary) -> Result<Contents, RebuildError> {
    let galleries = lib.every_gallery()?;
    let images = &lib.paths().images_dir;
    let mut jobs: Vec<_> = crate::download::job::load_jobs(lib)?
        .into_iter()
        .filter(|j| j.status != crate::download::job::JobStatus::Done && !j.repair && j.watch.is_none())
        .filter(|j| j.name.as_ref().is_none_or(|n| !images.join(n).is_dir()))
        .collect();
    // in the order they were added, so a rebuild queues them as they were
    jobs.sort_by(|a, b| (&a.created_at, &a.url).cmp(&(&b.created_at, &b.url)));
    let downloads = jobs.into_iter().map(|j| Download { url: j.url }).collect();
    let marks = lib.gallery_marks()?;
    let mut out = Contents {
        version: VERSION,
        downloads,
        ..Contents::default()
    };
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut collages = Vec::new();
    for g in galleries {
        let m = marks.get(&g.name).copied().unwrap_or_default();
        // a recipe that won't read leaves the gallery an ordinary one
        if let Ok(Some((source, recipe))) = crate::collage::read_recipe(lib, &g.name) {
            collages.push((
                source,
                Collage {
                    title: g.title,
                    source: None,
                    recipe,
                    hidden: m.hide,
                    safe: m.safe,
                },
            ));
            continue;
        }
        let meta = read_meta(lib.paths(), lib.key(), &g.name)?;
        let text = |f: &serde_json::Map<String, serde_json::Value>, k: &str| {
            f.get(k)
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.is_empty())
                .map(String::from)
        };
        let files = meta
            .files
            .iter()
            .map(|f| FileRef {
                src: text(f, "src"),
                page: text(f, "page"),
            })
            .filter(|f| f.src.is_some())
            .collect();
        at.insert(g.name.clone(), out.galleries.len());
        out.galleries.push(Gallery {
            title: g.title,
            sources: g.sources,
            files,
            tags: g.tags,
            note: g.note.unwrap_or_default(),
            hidden: m.hide,
            safe: m.safe,
        });
    }
    out.collages = collages
        .into_iter()
        .map(|(source, mut c)| {
            c.source = source.and_then(|s| at.get(&s).copied());
            c
        })
        .collect();
    for c in lib.collections()? {
        out.collections.push(Collection {
            name: c.name,
            galleries: c.galleries.iter().filter_map(|g| at.get(g).copied()).collect(),
        });
    }
    let (subs, _) = crate::download::watch::load(lib)?;
    out.subscriptions = subs
        .into_iter()
        .map(|s| Subscription {
            url: s.url,
            kind: s.kind,
            every_hours: s.every_hours,
            night_only: s.night_only,
        })
        .collect();
    Ok(out)
}

// ---- the settings and the scheduled write ----

/// `rebuild.json`. The key is the derived one, never the passphrase; zeroized on drop, never in `Debug`.
#[derive(Serialize, Deserialize, Default, Zeroize, ZeroizeOnDrop)]
#[serde(rename_all = "camelCase")]
struct Stored {
    #[serde(default)]
    #[zeroize(skip)]
    dir: Option<PathBuf>,
    #[serde(default)]
    salt: Option<String>,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    params: Option<[u32; 3]>,
    #[serde(default)]
    last_digest: Option<String>,
    #[serde(default)]
    last_ms: Option<u64>,
    #[serde(default)]
    last_size: Option<u64>,
}

impl Stored {
    fn key(&self) -> Option<RebuildKey> {
        let [m_kib, t, p] = self.params?;
        Some(RebuildKey {
            key: Zeroizing::new(unhex::<32>(self.key.as_deref()?).ok()?),
            salt: unhex::<SALT_BYTES>(self.salt.as_deref()?).ok()?,
            params: Params { m_kib, t, p },
        })
    }
}

fn load(lib: &OpenLibrary) -> Result<Stored, RebuildError> {
    match read_stored(&lib.paths().own_dir.join(FILE), lib.key()) {
        Ok(raw) => Ok(serde_json::from_slice(&Zeroizing::new(raw)).unwrap_or_default()),
        Err(e) if e.not_found() => Ok(Stored::default()),
        Err(e) => Err(e.into()),
    }
}

fn save(lib: &OpenLibrary, s: &Stored) -> Result<(), RebuildError> {
    let json = Zeroizing::new(serde_json::to_vec(s).map_err(std::io::Error::other)?);
    Ok(lib.save_own_bytes(FILE, &json)?)
}

/// What Settings › Backup › Rebuild file shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    pub dir: Option<PathBuf>,
    pub has_passphrase: bool,
    pub last_ms: Option<u64>,
    pub last_size: Option<u64>,
}

impl Settings {
    /// A folder and a passphrase: the schedule writes.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.dir.is_some() && self.has_passphrase
    }
}

pub fn settings(lib: &OpenLibrary) -> Result<Settings, RebuildError> {
    let s = load(lib)?;
    Ok(Settings {
        dir: s.dir.clone(),
        has_passphrase: s.key().is_some(),
        last_ms: s.last_ms,
        last_size: s.last_size,
    })
}

/// Sets (or changes) the rebuild passphrase: a new salt and derived key are kept, the passphrase isn't. The next
/// write happens whether or not anything changed, under the new passphrase. Runs Argon2: off the UI thread.
pub fn set_passphrase(lib: &OpenLibrary, passphrase: &str) -> Result<(), RebuildError> {
    let k = RebuildKey::new(passphrase)?;
    let mut s = load(lib)?;
    s.salt = Some(hex(&k.salt));
    s.key = Some(hex(&*k.key));
    s.params = Some([k.params.m_kib, k.params.t, k.params.p]);
    s.last_digest = None;
    save(lib, &s)
}

/// Sets the folder rebuild files go to: an existing folder outside the library (as Export refuses one inside).
pub fn set_dir(lib: &OpenLibrary, dir: &Path) -> Result<(), RebuildError> {
    check_dir(lib, dir)?;
    let mut s = load(lib)?;
    s.dir = Some(dir.to_path_buf());
    s.last_digest = None;
    save(lib, &s)
}

/// Turns rebuild files off: the folder, the derived key and what was last written are forgotten. Files already written
/// stay, and open with the passphrase they were sealed with.
pub fn turn_off(lib: &OpenLibrary) -> Result<(), RebuildError> {
    save(lib, &Stored::default())
}

fn check_dir(lib: &OpenLibrary, dir: &Path) -> Result<(), RebuildError> {
    if !dir.is_dir() {
        return Err(RebuildError::NotAFolder);
    }
    if lib.holds(dir) {
        return Err(RebuildError::InLibrary);
    }
    Ok(())
}

/// What `write_if_changed` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Written {
    /// No folder or no passphrase yet: nothing to do.
    NotSetUp,
    /// The record is what the last file holds.
    Unchanged,
    Wrote {
        path: PathBuf,
        size: u64,
    },
}

/// `mezzotint-rebuild-<yyyymmdd-hhmmss>.mzrebuild`, by the local clock.
fn file_name(now_ms: u64) -> String {
    let t = jiff::Timestamp::from_millisecond(i64::try_from(now_ms).unwrap_or(i64::MAX))
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_zoned_datetime(jiff::tz::TimeZone::system());
    format!("{PREFIX}{}{SUFFIX}", t.strftime("%Y%m%d-%H%M%S"))
}

/// Exactly `mezzotint-rebuild-\d{8}-\d{6}\.mzrebuild`: the only names the folder's pruning ever removes.
fn ours(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .and_then(|r| r.strip_suffix(SUFFIX))
        .is_some_and(|s| {
            let b = s.as_bytes();
            b.len() == 15 && b[8] == b'-' && b.iter().enumerate().all(|(i, c)| i == 8 || c.is_ascii_digit())
        })
}

/// Writes a rebuild file when the record differs from the last one written (by SHA-256), or always with `force`
/// (**Write now**): atomically in the folder (a dot-temp, then renamed), then only files named exactly as ours
/// beyond the newest `KEEP` are removed (never a link, never anything else). Reads the library: off the UI thread.
pub fn write_if_changed(lib: &OpenLibrary, now_ms: u64, force: bool) -> Result<Written, RebuildError> {
    let mut s = load(lib)?;
    let (Some(dir), Some(key)) = (s.dir.clone(), s.key()) else {
        return Ok(Written::NotSetUp);
    };
    check_dir(lib, &dir)?;
    let mut c = contents(lib)?;
    let digest = hex(&Sha256::digest(&*Zeroizing::new(
        serde_json::to_vec(&c).map_err(std::io::Error::other)?,
    )));
    if !force && s.last_digest.as_deref() == Some(digest.as_str()) {
        return Ok(Written::Unchanged);
    }
    c.made = now_ms;
    let plain = Zeroizing::new(serde_json::to_vec(&c).map_err(std::io::Error::other)?);
    let sealed = seal(&plain, &key);
    let name = file_name(now_ms);
    let path = dir.join(&name);
    let tmp = dir.join(format!(".{name}.{}.part", std::process::id()));
    let written = crate::fsio::open(
        &tmp,
        std::fs::OpenOptions::new().write(true).create(true).truncate(true),
    )
    .and_then(|mut f| f.write_all(&sealed).and_then(|()| f.sync_all()))
    .and_then(|()| crate::fsio::rename(&tmp, &path));
    if let Err(e) = written {
        let _ = crate::fsio::remove_file(&tmp);
        return Err(e.into());
    }
    prune(&dir)?;
    s.last_digest = Some(digest);
    s.last_ms = Some(now_ms);
    s.last_size = Some(sealed.len() as u64);
    save(lib, &s)?;
    Ok(Written::Wrote {
        path,
        size: sealed.len() as u64,
    })
}

/// Removes our files beyond the newest `KEEP` (the stamp sorts by time): plain files only, by their own name.
fn prune(dir: &Path) -> std::io::Result<()> {
    let mut names: Vec<String> = std::fs::read_dir(dir)?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file())) // the entry itself: a link is never a file here
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| ours(n))
        .collect();
    names.sort_unstable_by(|a, b| b.cmp(a));
    for n in names.iter().skip(KEEP) {
        crate::fsio::remove_file(&dir.join(n))?;
    }
    Ok(())
}

// ---- rebuilding ----

/// What `apply` made.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Applied {
    /// The new galleries' folder names, in the file's order: the app queues each one's Repair
    /// (`Downloads::repair`) and records `undo`. Always every gallery made, even when `failed` says it stopped.
    pub made: Vec<String>,
    /// The collage galleries made, empty with their recipe (no Repair: nothing to fetch).
    pub collages: Vec<String>,
    /// Titles of the galleries with no address: not made.
    pub without_source: Vec<String>,
    /// Subscriptions added (those already watched are left as they are).
    pub subscriptions: usize,
    /// Unfinished downloads queued again (through `Downloads::add`, as a click adds them).
    pub downloads: usize,
    /// Sets the made galleries aside and puts the collections back as they were, as an import's undo does. The
    /// subscriptions added stay. Covers what was made when it stopped part-way too.
    pub undo: Option<Edit>,
    /// Why it stopped part-way, in plain words: the galleries in `made` stay (Repair and Undo still reach them),
    /// the rest weren't made, or their tags, notes, marks or collections weren't all set.
    pub failed: Option<String>,
}

/// Rebuilds from `c` into `lib`: each gallery with a source a new folder under a free name (a random id with a key),
/// its `gallery.json` the title, sources and recorded picture addresses (`files` entries with `src` and `page` but
/// no `file`: Repair counts them lost and fetches them past the archive); then tags, note and marks, and the
/// collections, as one `Edit::Batch` through the library's ordinary writers; then the subscriptions not already
/// watched, through the engine (`dl`), their first check one interval away so it doesn't race the Repair; then the
/// unfinished downloads, added as ordinary downloads (`Downloads::add`), which start on the usual lanes and pace.
/// The caller queues each made gallery's Repair. Writes the library: off the UI thread.
///
/// A failure part-way (a full disk, a folder that can't be made) never loses what was made: it stops making
/// galleries, says why in `failed`, and still returns the names made and an undo for them. Only a failure before
/// anything was made is an `Err`.
#[allow(clippy::too_many_lines)] // the steps in order: folders, their files, the batch, subscriptions, downloads
pub fn apply(lib: &OpenLibrary, dl: &Downloads, c: &Contents, now_ms: u64) -> Result<Applied, RebuildError> {
    let mut out = Applied {
        without_source: c
            .galleries
            .iter()
            .filter(|g| !g.has_source())
            .map(|g| g.title.clone())
            .collect(),
        ..Applied::default()
    };
    let mut folder_of: HashMap<usize, String> = HashMap::new();
    let mut parts = Vec::new();
    let (mut tags, mut hide, mut safe) = (Vec::new(), Vec::new(), Vec::new());
    let mut failed: Option<RebuildError> = None;
    let scraped =
        iso(jiff::Timestamp::from_millisecond(i64::try_from(now_ms).unwrap_or(0))
            .unwrap_or(jiff::Timestamp::UNIX_EPOCH));
    for (i, g) in c.galleries.iter().enumerate().filter(|(_, g)| g.has_source()) {
        let name = match lib.new_folder(&g.title) {
            Ok(n) => n,
            Err(e) => {
                failed = Some(e.into());
                break;
            }
        };
        let meta = GalleryMeta {
            title: Some(crate::organise::clean_title(&g.title)).filter(|t| !t.is_empty()),
            sources: g
                .sources
                .iter()
                .map(|u| source_entry(u, None, &scraped, 0, None))
                .collect(),
            files: g
                .files
                .iter()
                .filter_map(|f| {
                    let mut m = serde_json::Map::new();
                    m.insert("src".into(), f.src.clone()?.into());
                    if let Some(p) = &f.page {
                        m.insert("page".into(), p.clone().into());
                    }
                    Some(m)
                })
                .collect(),
        };
        let written = {
            let _guard = meta_lock();
            write_stored(
                &lib.paths().images_dir.join(&name).join("gallery.json"),
                meta_json(&meta).as_bytes(),
                lib.key(),
            )
        };
        if let Err(e) = written {
            // no gallery.json, no gallery: the empty folder this call made goes again
            let _ = crate::fsio::remove_dir(&lib.paths().images_dir.join(&name));
            failed = Some(e.into());
            break;
        }
        if !g.tags.is_empty() {
            tags.push((name.clone(), g.tags.clone()));
        }
        if !g.note.is_empty() {
            parts.push(Edit::Note(name.clone(), g.note.clone()));
        }
        if g.hidden {
            hide.push((name.clone(), true));
        }
        if g.safe {
            safe.push((name.clone(), true));
        }
        folder_of.insert(i, name.clone());
        out.made.push(name);
    }
    if failed.is_none() {
        for c in &c.collages {
            match make_collage(lib, c, &folder_of) {
                Ok(name) => {
                    if c.hidden {
                        hide.push((name.clone(), true));
                    }
                    if c.safe {
                        safe.push((name.clone(), true));
                    }
                    out.collages.push(name);
                }
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
    }
    if out.made.is_empty()
        && out.collages.is_empty()
        && let Some(e) = failed
    {
        return Err(e);
    }
    for name in out.made.iter().chain(&out.collages) {
        if let Err(e) = lib.sync_gallery(name) {
            failed.get_or_insert(e.into());
        }
    }
    if !tags.is_empty() {
        parts.push(Edit::Tags(tags));
    }
    if !hide.is_empty() {
        parts.push(Edit::Hide(hide));
    }
    if !safe.is_empty() {
        parts.push(Edit::Safe(safe));
    }
    match merged_collections(lib, c, &folder_of) {
        Ok(Some(list)) => parts.push(Edit::Collections(list)),
        Ok(None) => {}
        Err(e) => {
            failed.get_or_insert(e);
        }
    }
    let mut undo = vec![Edit::TrashGalleries(
        out.made.iter().chain(&out.collages).cloned().collect(),
    )];
    if !parts.is_empty() {
        // a batch that stops part-way still returns the undo of what it did; one that does nothing is an error
        match lib.apply(&Edit::Batch(parts), now_ms) {
            Ok(applied) => {
                if let Some(e) = applied.stopped {
                    failed.get_or_insert(e.into());
                }
                undo.push(applied.undo);
            }
            Err(e) => {
                failed.get_or_insert(e.into());
            }
        }
    }
    // the batch's undo first (collections as they were), then the galleries aside
    undo.reverse();
    out.undo = (!out.made.is_empty() || !out.collages.is_empty()).then_some(Edit::Batch(undo));
    out.subscriptions = add_subscriptions(dl, c, now_ms);
    // after the galleries: an address one of them holds goes into it, as any added address does
    let urls: Vec<String> = c.downloads.iter().map(|d| d.url.clone()).collect();
    out.downloads = dl.add(&urls).iter().filter(|r| r.is_ok()).count();
    out.failed = failed.map(|e| sentence(&e.to_string()));
    Ok(out)
}

/// An empty collage gallery: its folder, `gallery.json` with its title, and `collage.json` with its recipe and the
/// rebuilt folder of the gallery it was made from. A failure removes what this call made.
fn make_collage(lib: &OpenLibrary, c: &Collage, folder_of: &HashMap<usize, String>) -> Result<String, RebuildError> {
    let name = lib.new_folder(&c.title)?;
    let meta = GalleryMeta {
        title: Some(crate::organise::clean_title(&c.title)).filter(|t| !t.is_empty()),
        ..GalleryMeta::default()
    };
    let dir = lib.paths().images_dir.join(&name);
    let written = {
        let _guard = meta_lock();
        write_stored(&dir.join("gallery.json"), meta_json(&meta).as_bytes(), lib.key())
            .map_err(LibraryError::from)
            .and_then(|()| {
                let source = c.source.and_then(|i| folder_of.get(&i)).map(String::as_str);
                crate::collage::write_recipe(&lib.paths().images_dir, lib.key(), &name, source, &c.recipe)
            })
    };
    if let Err(e) = written {
        let _ = crate::fsio::remove_file(&dir.join("gallery.json"));
        let _ = crate::fsio::remove_dir(&dir);
        return Err(e.into());
    }
    Ok(name)
}

/// An error's words as a sentence: a capital first, a full stop last.
fn sentence(s: &str) -> String {
    let mut c = s.chars();
    let mut out = c
        .next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect());
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

/// The library's collections with the file's added: into one of the same name when there is one, else a new one.
/// `None` when nothing changes.
fn merged_collections(
    lib: &OpenLibrary,
    c: &Contents,
    folder_of: &HashMap<usize, String>,
) -> Result<Option<Vec<LibCollection>>, RebuildError> {
    let mut list = lib.collections()?;
    let before = list.clone();
    for rc in &c.collections {
        let galleries: Vec<String> = rc.galleries.iter().filter_map(|i| folder_of.get(i).cloned()).collect();
        if galleries.is_empty() {
            continue;
        }
        if let Some(have) = list.iter_mut().find(|l| l.name == rc.name) {
            have.galleries.extend(galleries);
        } else {
            let id = new_collection_id(&list);
            list.push(LibCollection {
                id,
                name: rc.name.clone(),
                galleries,
            });
        }
    }
    Ok((list != before).then_some(list))
}

fn add_subscriptions(dl: &Downloads, c: &Contents, now_ms: u64) -> usize {
    let have: BTreeSet<String> = dl.watches().into_iter().map(|w| w.url).collect();
    let now =
        jiff::Timestamp::from_millisecond(i64::try_from(now_ms).unwrap_or(0)).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    let mut added = 0;
    for s in c.subscriptions.iter().filter(|s| !have.contains(&s.url)) {
        let hours = crate::download::watch::snap_hours(s.every_hours);
        let next = now
            .checked_add(jiff::SignedDuration::from_hours(i64::from(hours)))
            .unwrap_or(now);
        let sub = Watch {
            id: String::new(), // the engine makes it from the address
            url: s.url.clone(),
            kind: s.kind,
            every_hours: hours,
            night_only: s.night_only,
            paused: false,
            paused_why: None,
            last_checked: None,
            last_new: None,
            next_at: Some(iso(next)),
            fails: 0,
            bot_check: None,
            bot_check_seq: 0,
            seen: None,
            definition: None,
            held: Vec::new(),
            created_at: iso(now),
        };
        if dl.watch_restore(sub).is_ok() {
            added += 1;
        }
    }
    added
}

#[cfg(test)]
mod tests {
    use super::{file_name, ours};

    #[test]
    fn names() {
        assert!(ours("mezzotint-rebuild-20261210-142233.mzrebuild"));
        assert!(ours(&file_name(1_800_000_000_000)));
        for n in [
            "mezzotint-rebuild-20261210-14223.mzrebuild",
            "mezzotint-rebuild-20261210_142233.mzrebuild",
            "mezzotint-rebuild-2026121a-142233.mzrebuild",
            "mezzotint-rebuild-20261210-142233.mzrebuild.part",
            ".mezzotint-rebuild-20261210-142233.mzrebuild",
            "x-mezzotint-rebuild-20261210-142233.mzrebuild",
            "notes.txt",
        ] {
            assert!(!ours(n), "{n}");
        }
    }
}
