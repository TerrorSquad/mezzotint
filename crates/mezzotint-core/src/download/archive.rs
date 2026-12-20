//! The download archive: every picture address Mezzotint has saved, so a picture the owner deleted or trashed is
//! never fetched again. It holds 16-byte digests, never addresses (keyed with the library's key), so a stolen disk
//! doesn't list every address ever saved.
//!
//! On disk it is append-only: `<data>/mezzotint/archive/*.seg`, each a whole sealed file of 16-byte records, written
//! once under a name that says nothing about its content. Every so often all segments are merged into one, written
//! before the old ones go, so a crash in between only leaves records twice (read into one set). A segment that won't
//! open is an error, never an empty archive: a default would let deleted pictures come back.
//!
//! A conversion (encrypting the library, or a new key) can't turn digests back into addresses, so instead it keeps
//! them: the archive's own digest key (`digest-key`, sealed with the library key) is written by the conversion and
//! sealed again with the new key. A keyed library without one digests under the key's names sub-key, as before.

use super::job::{ItemStatus, Job, JobItem, iso_now};
use crate::gallery::gallery_names;
use crate::key::Key;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::ports::scraper::picture_identity;
use crate::sealed::is_sealed;
use crate::stored::{StoredError, open_stored, read_stored, write_stored, write_stored_new};
use crate::text::plural;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The archive's folder in Mezzotint's own folder.
pub const DIR: &str = "archive";
/// Segments kept before they are merged into one.
pub const COMPACT_AT: usize = 32;
/// Written once the library's `gallery.json` files were taken in; deleting it forces another import.
const MARKER: &str = "imported";
/// The digest's version, kept in the marker: an archive made with another one is dropped and imported again once,
/// as its digests can't be turned into the new ones. 1 hashed the picture identity alone, so the same file name on
/// two sites (or two `?id=` values) collided.
const VERSION: u64 = 2;
/// A flush writes once this many records wait, or once `FLUSH_EVERY` has gone by since the last one.
const FLUSH_AT: usize = 256;
const FLUSH_EVERY: Duration = Duration::from_secs(5);
const RECORD: usize = 16;
/// The archive's own digest key, sealed with the library key; only a conversion writes it.
pub const DIGEST_KEY: &str = "digest-key";
/// A pause before each `gallery.json` the import reads; tests widen it to make the import long.
pub static IMPORT_PAUSE_MS: AtomicU64 = AtomicU64::new(0);
/// An archive hit's item error: how `add_with(ignore_archive)` knows which `Removed` items the archive made.
pub const ARCHIVED: &str = "Saved before and deleted since";
const NOTE_TAIL: &str = "saved before and deleted since; they stay deleted \
    (tick \"Fetch pictures I deleted before\" to fetch them)";

/// What the one-time import took in.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ImportReport {
    /// `gallery.json` files read (live galleries and trashed ones).
    pub galleries: usize,
    /// File entries with an address.
    pub addresses: usize,
    /// `gallery.json` files that wouldn't open or parse.
    pub skipped: usize,
}

/// The archive's own digest key: HMAC-SHA256 under `key` of `archive\0` and the address' identity (`over_sha256`
/// false: what the names sub-key always did, kept when a key changes) or of its plain SHA-256 digest (true: written
/// when a plain library is encrypted, so the plain digests already saved could be turned into keyed ones).
pub struct DigestKey {
    pub(crate) key: zeroize::Zeroizing<[u8; 32]>,
    pub(crate) over_sha256: bool,
}

impl DigestKey {
    /// What a keyed library without its own digest key digests with.
    pub(crate) fn from_names(k: &Key) -> DigestKey {
        DigestKey {
            key: zeroize::Zeroizing::new(*k.names_key()),
            over_sha256: false,
        }
    }

    /// A fresh random key over plain digests, for a library being encrypted.
    pub(crate) fn fresh_over_sha256() -> DigestKey {
        DigestKey {
            key: zeroize::Zeroizing::new(rand::random()),
            over_sha256: true,
        }
    }

    /// The keyed digest of 16 plain-digest bytes or of an identity's bytes.
    pub(crate) fn mac(&self, inner: &[u8]) -> u128 {
        let mut m = Hmac::<Sha256>::new_from_slice(&*self.key).expect("HMAC takes any key length");
        m.update(b"archive\0");
        m.update(inner);
        let mut out = [0u8; RECORD];
        out.copy_from_slice(&m.finalize().into_bytes()[..RECORD]);
        u128::from_be_bytes(out)
    }

    fn digest(&self, identity: &str) -> u128 {
        if self.over_sha256 {
            self.mac(&digest(identity, None).to_be_bytes())
        } else {
            self.mac(identity.as_bytes())
        }
    }

    /// Its file's JSON, sealed by the caller: `{"v":1,"key":"<64 hex>","over":"sha256"|"identity"}`.
    pub(crate) fn to_json(&self) -> zeroize::Zeroizing<Vec<u8>> {
        let over = if self.over_sha256 { "sha256" } else { "identity" };
        let hex = zeroize::Zeroizing::new(crate::key::hex(&*self.key));
        zeroize::Zeroizing::new(format!(r#"{{"v":1,"key":"{}","over":"{over}"}}"#, hex.as_str()).into_bytes())
    }

    /// Reads its file's JSON; anything else is `None` (the caller says the archive is broken).
    pub(crate) fn from_json(bytes: &[u8]) -> Option<DigestKey> {
        let mut v: Value = serde_json::from_slice(bytes).ok()?;
        // the hex text taken out of the parsed value, so it is wiped when dropped
        let hex = zeroize::Zeroizing::new(match v.get_mut("key").map(Value::take) {
            Some(Value::String(s)) => s,
            _ => return None,
        });
        if v.get("v")?.as_u64()? != 1 {
            return None;
        }
        let hex = hex.as_bytes();
        if hex.len() != 64 {
            return None;
        }
        let mut key = zeroize::Zeroizing::new([0u8; 32]);
        for (i, b) in key.iter_mut().enumerate() {
            *b = u8::from_str_radix(std::str::from_utf8(&hex[2 * i..2 * i + 2]).ok()?, 16).ok()?;
        }
        let over_sha256 = match v.get("over")?.as_str()? {
            "sha256" => true,
            "identity" => false,
            _ => return None,
        };
        Some(DigestKey { key, over_sha256 })
    }
}

pub struct Archive {
    /// The archive's own digest key (keyed libraries a conversion wrote one for); `None` digests as `digest` does.
    own_key: Option<DigestKey>,
    seen: HashSet<u128>,
    unflushed: Vec<u128>,
    segments: Vec<PathBuf>,
    imported: bool,
    /// Its segments were made with an older digest, or are plain in a keyed library: the import drops them.
    stale: bool,
    last_flush: Option<Instant>,
    /// A compaction couldn't remove a segment it replaced: no more tries this run, so a stuck file can't make every
    /// flush write the whole archive again.
    compact_stuck: bool,
}

/// An address with an image file name at the end of its path (the scraper's `IMAGE_LINK`).
static IMAGE_NAME: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i-u)\.(jpe?g|pjpeg|png|gif|webp|avif|svg|mp4|webm|mov|m4v)$").expect("a fixed pattern")
});

/// What the archive keeps of one picture address: its host, its `picture_identity`, and its query sorted (so the
/// same picture asked with the parameters in another order is one), unless the identity was read from a query value
/// (`view.php?img=cat.jpg`). The host and query keep `a.example/001.jpg` apart from `b.example/001.jpg`, and
/// `view.php?id=1` apart from `?id=2`. `None` for an address with no identity.
#[must_use]
pub fn archive_id(address: &str) -> Option<String> {
    let u = url::Url::parse(address).ok()?;
    let identity = picture_identity(address).filter(|i| !i.is_empty())?;
    let last = u.path().rsplit('/').next().unwrap_or("");
    let from_query = !IMAGE_NAME.is_match(last)
        && u.query_pairs()
            .any(|(_, v)| IMAGE_NAME.is_match(v.split(['?', '#']).next().unwrap_or("")));
    let query = if from_query {
        String::new()
    } else {
        let mut pairs: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        pairs.sort();
        pairs
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("&")
    };
    Some(format!(
        "{}\0{identity}\0{query}",
        u.host_str().unwrap_or("").to_ascii_lowercase()
    ))
}

/// `archive_id` of each address that has one.
#[must_use]
pub fn archive_ids<'a>(addresses: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    addresses
        .into_iter()
        .filter(|a| !a.is_empty())
        .filter_map(archive_id)
        .collect()
}

/// The digest of one `picture_identity`: keyed with a key, else the first 16 bytes of SHA-256.
#[must_use]
pub fn digest(identity: &str, key: Option<&Key>) -> u128 {
    let bytes = if let Some(k) = key {
        k.archive_digest(identity.as_bytes())
    } else {
        let mut out = [0u8; RECORD];
        out.copy_from_slice(&Sha256::digest(identity.as_bytes())[..RECORD]);
        out
    };
    u128::from_be_bytes(bytes)
}

fn dir_of(lib: &OpenLibrary) -> PathBuf {
    lib.paths().own_dir.join(DIR)
}

/// Makes a folder, never its parents: a data folder that vanished is not recreated around it.
fn make_dir(d: &Path) -> std::io::Result<()> {
    match std::fs::create_dir(d) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    }
}

fn broken(path: &Path, why: &dyn std::fmt::Display) -> LibraryError {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    LibraryError::Archive(format!("segment {name}: {why}"))
}

/// A gallery's file entries, `None` when it has no `gallery.json`; `Err` when it won't open or isn't JSON.
fn file_entries(path: &Path, key: Option<&Key>) -> Result<Option<Vec<Map<String, Value>>>, ()> {
    let bytes = match read_stored(path, key) {
        Ok(b) => b,
        Err(StoredError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
    };
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| ())?;
    Ok(Some(
        v.get("files")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|f| f.as_object().cloned())
            .collect(),
    ))
}

impl Archive {
    /// Reads every segment. A segment that won't unseal or isn't whole records is an error naming the archive.
    pub fn open(lib: &OpenLibrary) -> Result<Archive, LibraryError> {
        let dir = dir_of(lib);
        // read once: whether it is sealed matters too
        let raw_marker = match std::fs::read(dir.join(MARKER)) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(broken(&dir.join(MARKER), &e)),
        };
        let marker = match raw_marker.clone().map(|b| open_stored(b, lib.key())).transpose() {
            Ok(m) => m,
            Err(e) => return Err(broken(&dir.join(MARKER), &e)),
        };
        let version = marker
            .as_ref()
            .and_then(|b| serde_json::from_slice::<Value>(b).ok())
            .and_then(|v| v.get("v").and_then(Value::as_u64));
        let plain_marker = lib.key().is_some() && raw_marker.as_deref().is_some_and(|b| !is_sealed(b));
        let own_key = match lib.key() {
            None => None,
            Some(k) => match read_stored(&dir.join(DIGEST_KEY), Some(k)) {
                Ok(b) => Some(
                    DigestKey::from_json(&zeroize::Zeroizing::new(b))
                        .ok_or_else(|| broken(&dir.join(DIGEST_KEY), &"not a digest key"))?,
                ),
                Err(e) if e.not_found() => None,
                Err(e) => return Err(broken(&dir.join(DIGEST_KEY), &e)),
            },
        };
        let mut a = Archive {
            own_key,
            seen: HashSet::new(),
            unflushed: Vec::new(),
            segments: Vec::new(),
            imported: marker.is_some() && version == Some(VERSION) && !plain_marker,
            stale: (marker.is_some() && version != Some(VERSION)) || plain_marker,
            last_flush: None,
            compact_stuck: false,
        };
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(a),
            Err(e) => return Err(e.into()),
        };
        for e in entries {
            let path = e?.path();
            // a dot-temp left by a crash mid-write is not a segment; we only ever write lower-case `.seg`
            let dot = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
            if dot || path.extension().is_none_or(|e| e != "seg") {
                continue;
            }
            // a plain segment in a keyed library holds unkeyed digests (or was put there): never trusted, the
            // archive is imported again from the library instead
            if lib.key().is_some() && !std::fs::read(&path).is_ok_and(|b| is_sealed(&b)) {
                a.stale = true;
                a.imported = false;
                a.segments.push(path);
                continue;
            }
            let bytes = read_stored(&path, lib.key()).map_err(|e| broken(&path, &e))?;
            if bytes.len() % RECORD != 0 {
                return Err(broken(&path, &"cut off"));
            }
            for r in bytes.as_chunks::<RECORD>().0 {
                a.seen.insert(u128::from_be_bytes(*r));
            }
            a.segments.push(path);
        }
        if a.stale {
            a.seen.clear();
        }
        Ok(a)
    }

    /// Digests known.
    #[must_use]
    pub fn len(&self) -> usize {
        self.seen.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    /// Segment files on disk, as this archive knows them.
    #[must_use]
    pub fn segments(&self) -> usize {
        self.segments.len()
    }

    /// Whether any of a picture's `archive_ids` was saved before.
    #[must_use]
    pub fn has_any(&self, identities: &[String], key: Option<&Key>) -> bool {
        identities.iter().any(|i| self.seen.contains(&self.digest_of(i, key)))
    }

    /// One identity's digest: under the archive's own key when it has one, else as `digest`.
    fn digest_of(&self, identity: &str, key: Option<&Key>) -> u128 {
        match (&self.own_key, key) {
            (Some(own), Some(_)) => own.digest(identity),
            _ => digest(identity, key),
        }
    }

    /// A saved picture's `archive_ids`, kept in memory until the next `flush`.
    pub fn record(&mut self, identities: &[String], key: Option<&Key>) {
        for i in identities {
            let d = self.digest_of(i, key);
            if self.seen.insert(d) {
                self.unflushed.push(d);
            }
        }
    }

    /// The addresses of a gallery's file entries (`src`; set-aside files are still listed, so they count too).
    pub fn absorb(&mut self, files: &[Map<String, Value>], key: Option<&Key>) {
        for f in files {
            if let Some(src) = f.get("src").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                self.record(&archive_ids([src]), key);
            }
        }
    }

    /// Whether a flush is worth writing now: enough records wait, or the last flush was a while ago.
    #[must_use]
    pub fn flush_due(&self) -> bool {
        !self.unflushed.is_empty()
            && (self.unflushed.len() >= FLUSH_AT || self.last_flush.is_none_or(|t| t.elapsed() >= FLUSH_EVERY))
    }

    /// Writes what was recorded since the last flush as one new segment. A failed write keeps the records for the
    /// next flush.
    pub fn flush(&mut self, lib: &OpenLibrary) -> Result<(), LibraryError> {
        if self.unflushed.is_empty() {
            return Ok(());
        }
        let records: Vec<u8> = self.unflushed.iter().flat_map(|d| d.to_be_bytes()).collect();
        let path = Self::write_segment(lib, &records)?;
        self.unflushed.clear();
        self.segments.push(path);
        self.last_flush = Some(Instant::now());
        Ok(())
    }

    fn write_segment(lib: &OpenLibrary, records: &[u8]) -> Result<PathBuf, LibraryError> {
        let dir = dir_of(lib);
        make_dir(&lib.paths().own_dir)?;
        make_dir(&dir)?;
        loop {
            let ms = jiff::Timestamp::now().as_millisecond();
            let path = dir.join(format!("{ms}-{:08x}.seg", rand::random::<u32>()));
            if write_stored_new(&path, records, lib.key())? {
                return Ok(path);
            }
        }
    }

    /// At `COMPACT_AT` segments or more, everything as one merged segment, then the old ones go. Called when the
    /// engine is idle and at shutdown, never per save. A segment that won't go stays listed (it is still on disk),
    /// and compaction isn't tried again this run.
    pub fn compact(&mut self, lib: &OpenLibrary) -> Result<(), LibraryError> {
        self.flush(lib)?;
        if self.segments.len() < COMPACT_AT || self.compact_stuck {
            return Ok(());
        }
        let records: Vec<u8> = self.seen.iter().flat_map(|d| d.to_be_bytes()).collect();
        let path = Self::write_segment(lib, &records)?;
        // the merged segment is on disk first: a crash here leaves records twice, never lost
        self.remove_segments();
        self.segments.push(path);
        Ok(())
    }

    /// Forgets every picture saved before, on the disk too: one deleted since is fetched again when a download meets it.
    /// The marker stays, so nothing is imported again. A segment that won't go is an error, its records still known at
    /// the next start.
    pub fn clear(&mut self) -> Result<(), LibraryError> {
        self.seen.clear();
        self.unflushed.clear();
        self.remove_segments();
        match self.segments.first() {
            Some(p) => Err(broken(p, &"couldn't be removed")),
            None => Ok(()),
        }
    }

    /// Removes every listed segment; those that won't go stay listed.
    fn remove_segments(&mut self) {
        let old = std::mem::take(&mut self.segments);
        for p in old {
            match std::fs::remove_file(&p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    self.compact_stuck = true;
                    self.segments.push(p);
                }
                _ => {}
            }
        }
    }

    /// Takes in the addresses in the library's `gallery.json` files once (live galleries and `images/.trash/*/`),
    /// reading them only. A file that won't open is skipped and counted. Then flushes and writes the marker.
    pub fn import(&mut self, lib: &OpenLibrary) -> Result<ImportReport, LibraryError> {
        self.import_until(lib, &AtomicBool::new(false))
    }

    /// `import`, given up between two galleries once `stop` is set (a lock or a quit): no marker is written, so the
    /// next start imports again, and the library (with its key) isn't held for the rest of a long first import.
    pub fn import_until(&mut self, lib: &OpenLibrary, stop: &AtomicBool) -> Result<ImportReport, LibraryError> {
        let mut report = ImportReport::default();
        if self.imported {
            return Ok(report);
        }
        // made with another digest (or plain in a keyed library): those records can't be read as today's
        let stale = if self.stale {
            self.seen.clear();
            self.unflushed.clear();
            std::mem::take(&mut self.segments)
        } else {
            Vec::new()
        };
        let images = &lib.paths().images_dir;
        let mut files: Vec<PathBuf> = gallery_names(lib.paths())
            .into_iter()
            .map(|g| images.join(g).join("gallery.json"))
            .collect();
        if let Ok(trash) = std::fs::read_dir(images.join(".trash")) {
            files.extend(trash.flatten().map(|e| e.path().join("gallery.json")));
        }
        for path in files {
            let pause = IMPORT_PAUSE_MS.load(Ordering::Relaxed);
            if pause > 0 {
                std::thread::sleep(Duration::from_millis(pause));
            }
            if stop.load(Ordering::SeqCst) {
                return Ok(report);
            }
            match file_entries(&path, lib.key()) {
                Ok(None) => {}
                Ok(Some(entries)) => {
                    report.galleries += 1;
                    report.addresses += entries
                        .iter()
                        .filter(|f| f.get("src").and_then(Value::as_str).is_some_and(|s| !s.is_empty()))
                        .count();
                    self.absorb(&entries, lib.key());
                }
                Err(()) => report.skipped += 1,
            }
        }
        self.flush(lib)?;
        // the new records are on disk before the stale ones go
        let kept = std::mem::replace(&mut self.segments, stale);
        self.remove_segments();
        self.segments.extend(kept);
        let dir = dir_of(lib);
        make_dir(&lib.paths().own_dir)?;
        make_dir(&dir)?;
        let at = serde_json::json!({ "at": iso_now(), "v": VERSION }).to_string();
        write_stored(&dir.join(MARKER), at.as_bytes(), lib.key())?;
        self.imported = true;
        self.stale = false;
        Ok(report)
    }
}

/// An item the archive kept from being fetched.
#[must_use]
pub fn archived(i: &JobItem) -> bool {
    i.status == ItemStatus::Removed && i.error.as_deref() == Some(ARCHIVED)
}

/// The job's one note on archive hits, counted again (gone when there are none).
pub fn note_archived(job: &mut Job) {
    job.notes.retain(|n| !n.ends_with(NOTE_TAIL));
    let n = job.items.iter().filter(|i| archived(i)).count();
    if n > 0 {
        job.notes
            .push(format!("{} {NOTE_TAIL}", plural(n, "picture was", "pictures were")));
    }
}

#[cfg(test)]
mod tests {
    use super::digest;
    use crate::key::Key;

    const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    const K2: &str = "HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=";

    #[test]
    fn own_digest_key() {
        use super::DigestKey;
        let k1 = Key::parse(K1).unwrap();
        let id = "p/e2e-0-800-0";
        // a key from the names sub-key digests exactly as before, so a rotation keeps every record
        assert_eq!(DigestKey::from_names(&k1).digest(id), digest(id, Some(&k1)));
        // over SHA-256: the plain digest, keyed afterwards (what an encryption turns each record into)
        let fresh = DigestKey::fresh_over_sha256();
        assert_eq!(fresh.digest(id), fresh.mac(&digest(id, None).to_be_bytes()));
        let back = DigestKey::from_json(&fresh.to_json()).unwrap();
        assert_eq!((back.digest(id), back.over_sha256), (fresh.digest(id), true));
        assert!(DigestKey::from_json(br#"{"v":1,"key":"00","over":"sha256"}"#).is_none());
        assert!(DigestKey::from_json(b"{}").is_none());
    }

    #[test]
    fn digest_keyed_and_plain() {
        let (k1, k2) = (Key::parse(K1).unwrap(), Key::parse(K2).unwrap());
        let id = "p/e2e-0-800-0";
        let (a, b, plain) = (digest(id, Some(&k1)), digest(id, Some(&k2)), digest(id, None));
        assert_ne!(a, b);
        assert_ne!(a, plain);
        assert_ne!(b, plain);
        // stable across runs: pinned (HMAC-SHA256 under the names sub-key, worked out apart from this code)
        assert_eq!(format!("{a:032x}"), "1a6e6bc5d99929c314c593fe2fac7306");
        assert_eq!(
            format!("{plain:032x}"),
            crate::key::hex(&<sha2::Sha256 as sha2::Digest>::digest(id.as_bytes())[..16])
        );
        // apart from the keyed names
        assert!(!format!("{a:032x}").starts_with(&k1.name_hmac(id.as_bytes())));
    }
}
