//! Mezzotint's own index of the library (ADR 0002): `<data>/mezzotint/index.db`, `SQLCipher` with the db sub-key when a
//! key is loaded. A gallery's rows are read again
//! from its files whenever its stamp changes. It is only a cache: the files stay the truth.

use crate::gallery::{GallerySummary, KnownDims, Picture, Sorted, gallery_names, scan, unlocked};
use crate::key::Key;
use crate::labels::GalleryEntry;
use crate::organise::clean_tag;
use crate::paths::{Library, LibraryError};
use crate::ports::port_util::site_of;
use crate::query::colour_word;
use crate::query_sql::Sql;
use crate::shown::Shown;
use crate::stored::read_stored_json;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

/// Bump when the tables change. From version 3 on, a change is an additive migration in `MIGRATIONS` (a 50k library
/// keeps its picture sizes); an index older than 3 is dropped and read again from the files.
const VERSION: i32 = 10;
/// `MIGRATIONS[i]` takes an index from version `3 + i` to `4 + i`. A step that adds what a gallery's files hold clears
/// every stamp, so the next sync reads each gallery's files again while reusing the sizes already indexed
/// (`KnownDims`); version 7's and 8's tables are filled from Mezzotint's own files when the library opens. Version 9
/// reads again only the galleries listed under a folder name that may be a made-up one (`shown_title` no longer
/// shows those): a 10-character name or one of 16 or more.
const MIGRATIONS: [&str; 7] = [
    "ALTER TABLE pictures ADD COLUMN page TEXT; UPDATE galleries SET stamp = '';",
    "ALTER TABLE galleries ADD COLUMN search TEXT NOT NULL DEFAULT ''; {SITES} UPDATE galleries SET stamp = '';",
    "ALTER TABLE galleries ADD COLUMN note_folded TEXT NOT NULL DEFAULT ''; {TAGS} UPDATE galleries SET stamp = '';",
    "{LABELS}",
    "{MARKS}",
    "UPDATE galleries SET stamp = '' WHERE title = name AND (length(name) = 10 OR length(name) >= 16);",
    "{STARS}",
];
/// A cache of `labels.json` and `seen.json` (ADR 0017), so `rating:`, `label:` and `unseen` are index lookups:
/// reloaded whole when the library opens and after each write of either file. Names no longer in the library are
/// kept here as on disk; every search joins them with the galleries and pictures there are. `seen.kind`: 0 a gallery
/// (folder name), 1 a picture (file name). Each picture row also holds its rating and whether it was seen
/// (`PICTURE_LABELS`): a lookup per picture in a list of thousands is over budget on 50k pictures.
const LABELS: &str = "ALTER TABLE pictures ADD COLUMN rating INTEGER NOT NULL DEFAULT 0;
ALTER TABLE pictures ADD COLUMN seen INTEGER NOT NULL DEFAULT 0;
CREATE TABLE gallery_labels (
  gallery TEXT PRIMARY KEY, rating INTEGER NOT NULL DEFAULT 0, colour TEXT
) WITHOUT ROWID;
CREATE INDEX gallery_labels_colour ON gallery_labels (colour);
CREATE TABLE picture_labels (file TEXT PRIMARY KEY, rating INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE seen (kind INTEGER NOT NULL, name TEXT NOT NULL, PRIMARY KEY (kind, name)) WITHOUT ROWID;";
/// A gallery's hide and safe marks in `labels.json` (ADR 0019), beside its rating and colour, so the one filter
/// (`sight`) is an index lookup.
const MARKS: &str = "ALTER TABLE gallery_labels ADD COLUMN hide INTEGER NOT NULL DEFAULT 0;
ALTER TABLE gallery_labels ADD COLUMN safe INTEGER NOT NULL DEFAULT 0;";
/// A gallery's own star in `labels.json`, so `starred:yes` is an index lookup; filled with the other marks.
const STARS: &str = "ALTER TABLE gallery_labels ADD COLUMN star INTEGER NOT NULL DEFAULT 0;";
/// The one filter (ADR 0019): the galleries the window may list now, a condition on `g.name` (a gallery's folder
/// name). Fixed text with no value in it; each list is read once per query, then every row is a lookup in it.
const SIGHT_USUAL: &str = "g.name NOT IN (SELECT gallery FROM gallery_labels WHERE hide)";
const SIGHT_SAFE: &str = "g.name IN (SELECT gallery FROM gallery_labels WHERE safe AND NOT hide)";
const SIGHT_ALL: &str = "1";
/// Every text `sight` gives.
#[cfg(any(test, feature = "test-hooks"))]
pub(crate) const SIGHTS: [&str; 3] = [SIGHT_USUAL, SIGHT_SAFE, SIGHT_ALL];

/// The one filter's text for `s`: hidden galleries left out unless revealed; in safe mode only those marked safe and
/// not hidden, revealed or not.
#[must_use]
pub(crate) fn sight(s: Shown) -> &'static str {
    match s {
        Shown { safe_only: true, .. } => SIGHT_SAFE,
        Shown { reveal: true, .. } => SIGHT_ALL,
        Shown { .. } => SIGHT_USUAL,
    }
}

/// A query's `WHERE` (over `galleries g`) with the one filter before it.
#[must_use]
pub(crate) fn sight_and(s: Shown, filter: &str) -> String {
    format!("{} AND ({filter})", sight(s))
}

/// Each gallery's sites (`site_of` of its sources), so `site:` is an index lookup; and the galleries in library
/// order, so a search walks them newest first and sorts only each gallery's own pictures.
const SITES: &str =
    "CREATE TABLE gallery_sites (gallery TEXT NOT NULL, site TEXT NOT NULL, PRIMARY KEY (gallery, site))
  WITHOUT ROWID;
CREATE INDEX gallery_sites_site ON gallery_sites (site);";
/// Gallery and picture tags as `clean_tag` leaves them (the files are their truth), so `tag:` is an index lookup and
/// the tag suggestions one query.
const TAGS: &str = "CREATE TABLE gallery_tags (gallery TEXT NOT NULL, tag TEXT NOT NULL, PRIMARY KEY (gallery, tag))
  WITHOUT ROWID;
CREATE INDEX gallery_tags_tag ON gallery_tags (tag);
CREATE TABLE picture_tags (
  gallery TEXT NOT NULL, file TEXT NOT NULL, tag TEXT NOT NULL, PRIMARY KEY (gallery, file, tag)
) WITHOUT ROWID;
CREATE INDEX picture_tags_tag ON picture_tags (tag);";
/// Every picture row's `rating` and `seen` from the label and seen tables. Only rows that change are written (a third
/// of the time of all on 50k pictures).
const PICTURE_LABELS: &str = "UPDATE pictures SET (rating, seen) = ({OWN}) WHERE (rating, seen) IS NOT ({OWN})";
/// `PICTURE_LABELS` for one gallery's rows (`?1`), through the key: a gallery's refresh never scans the whole table.
const GALLERY_PICTURE_LABELS: &str =
    "UPDATE pictures SET (rating, seen) = ({OWN}) WHERE gallery = ?1 AND (rating, seen) IS NOT ({OWN})";
const PICTURE_OWN: &str = "SELECT coalesce((SELECT l.rating FROM picture_labels l WHERE l.file = pictures.file), 0),
  EXISTS (SELECT 1 FROM seen s WHERE s.kind = 1 AND s.name = pictures.file)";
/// Made on every open rather than in a migration, so an index already at version 5 without it (made while version 5
/// was being written) gets it too.
const ORDER_INDEX: &str = "CREATE INDEX IF NOT EXISTS galleries_order ON galleries (updated_at DESC, name);";
const FIRST_MIGRATED: i32 = 3;
const SCHEMA: &str = "
CREATE TABLE galleries (
  name TEXT PRIMARY KEY, title TEXT NOT NULL, count INTEGER NOT NULL, bytes INTEGER NOT NULL, cover TEXT,
  updated_at TEXT, tags TEXT NOT NULL, note TEXT, sources TEXT NOT NULL, stamp TEXT NOT NULL,
  search TEXT NOT NULL DEFAULT '', note_folded TEXT NOT NULL DEFAULT ''
);
CREATE TABLE pictures (
  gallery TEXT NOT NULL, file TEXT NOT NULL, width INTEGER, height INTEGER, bytes INTEGER NOT NULL,
  ord INTEGER, pos REAL, mtime INTEGER NOT NULL, starred INTEGER NOT NULL, hidden INTEGER NOT NULL, src TEXT,
  page TEXT, PRIMARY KEY (gallery, file)
) WITHOUT ROWID;
CREATE INDEX pictures_src ON pictures (src);
{SITES}
{TAGS}
{LABELS}
{MARKS}
{STARS}";
/// Each picture's dHash for the near-copy index (`download::similar`), with the file's mtime (ns) and size it holds
/// for. Not dropped when VERSION changes: hashing a big library again takes minutes.
const HASHES: &str = "CREATE TABLE IF NOT EXISTS hashes (
  gallery TEXT NOT NULL, file TEXT NOT NULL, mtime INTEGER NOT NULL, size INTEGER NOT NULL, hash TEXT,
  PRIMARY KEY (gallery, file)
) WITHOUT ROWID;";
/// Gallery order, mtime in nanoseconds.
const ORDER: &str = "ord IS NULL, ord, pos IS NULL, pos, mtime, file";
/// Pictures across galleries (`p` joined with `g`): galleries newest first, each in gallery order.
/// With `galleries g CROSS JOIN pictures p`: galleries walked newest first through `galleries_order`, so only each
/// gallery's own pictures are sorted.
const LIBRARY_ORDER: &str = "g.updated_at DESC, g.name, p.ord IS NULL, p.ord, p.pos IS NULL, p.pos, p.mtime, p.file";
const PLAIN_HEADER: &[u8] = b"SQLite format 3\0";

/// A time from the last 2 s isn't trusted (another change in the same clock tick would leave it
/// as is), so the stamp is '' and the gallery is read again next time too.
const SETTLE_MS: u128 = 2000;
/// The files a gallery's rows are built from.
const STAMPED: [&str; 9] = [
    "gallery.json",
    "starred.json",
    "hidden.json",
    "tags.json",
    "picture-tags.json",
    "note.txt",
    "cover.json",
    "order.json",
    "censor.json",
];

fn ms(t: SystemTime) -> u128 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// A gallery's stamp: modification times (ms) of the gallery folder, each STAMPED file (0 when missing) and
/// `thumbs/<gallery>` (0 when missing), joined with ':'. '' when any is from the last 2 s, or the folder is gone:
/// read again.
// ponytail: any write in the folder counts, so writing a file the index doesn't read resyncs the
// gallery; skip files the index doesn't read if that shows up after a big library's edits.
#[must_use]
pub fn stamp(lib: &Library, gallery: &str) -> String {
    let dir = lib.images_dir.join(gallery);
    let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).map_or(0, ms);
    let mut times = vec![time(&dir)];
    times.extend(STAMPED.iter().map(|f| time(&dir.join(f))));
    times.push(time(&lib.thumbs_dir.join(gallery)));
    let newest = times.iter().copied().max().unwrap_or(0);
    if times[0] == 0 || newest + SETTLE_MS > ms(SystemTime::now()) {
        return String::new();
    }
    times.iter().map(u128::to_string).collect::<Vec<_>>().join(":")
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SyncReport {
    /// Read again from the files (stamp changed, new, or not yet settled).
    pub synced: usize,
    /// Stamp unchanged: rows kept as they were.
    pub kept: usize,
    /// Gone from disk (or unreadable): rows dropped.
    pub removed: usize,
}

/// A `hashes` row: the file's mtime (ns) and size, and its dHash (None: it didn't read).
pub(crate) type HashRow = (i64, i64, Option<String>);
/// (gallery, file, width, height).
pub(crate) type PictureSize = (String, String, Option<u32>, Option<u32>);

pub struct Index {
    db: Connection,
}

fn remove_db(path: &Path) -> std::io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Removes the index at `path` (and its -wal/-shm) when it is a plain database.
pub(crate) fn remove_plain(path: &Path) -> std::io::Result<()> {
    if is_plain(path) == Some(true) {
        remove_db(path)?;
    }
    Ok(())
}

/// Whether the file at `path` is a plain database (or empty): None when there is no file.
fn is_plain(path: &Path) -> Option<bool> {
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(16).read_to_end(&mut head).ok()?;
    Some(head.is_empty() || head == PLAIN_HEADER)
}

pub(crate) fn nanos(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_nanos()).unwrap_or(i64::MAX))
}

impl Index {
    /// The connection, for tables kept outside `VERSION` by their own modules (`looks`).
    pub(crate) fn db(&self) -> &Connection {
        &self.db
    }

    /// Opens (or makes) `<own_dir>/index.db`. A locked library never opens or creates it. Once the key is known to open
    /// the library, an index that won't open (damaged, made with another key or none) is a stale cache: built again.
    pub fn open(lib: &Library, key: Option<&Key>) -> Result<Index, LibraryError> {
        unlocked(lib, key)?;
        Self::open_unlocked(lib, key)
    }

    /// `open` once the key is known to open the library (`key-check` already read).
    pub(crate) fn open_unlocked(lib: &Library, key: Option<&Key>) -> Result<Index, LibraryError> {
        let path = lib.own_dir.join("index.db");
        if key.is_some() {
            // a plain index meeting a key: built again, encrypted
            remove_plain(&path)?;
        }
        // not create_dir_all: a data folder that went away is never made again
        match std::fs::create_dir(&lib.own_dir) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        match Self::connect(&path, key) {
            // another connection holding the lock past the timeout is not a stale index: never deleted under it
            Err(LibraryError::Index(e)) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => {
                Err(e.into())
            }
            Err(_) => {
                remove_db(&path)?;
                Self::connect(&path, key)
            }
            ok => ok,
        }
    }

    fn connect(path: &Path, key: Option<&Key>) -> Result<Index, LibraryError> {
        let db = Connection::open(path)?;
        if let Some(k) = key {
            // must be the first statement: a raw 32-byte key (no passphrase stretching) and SQLCipher 4 defaults, so
            // any SQLCipher 4 reader opens it
            db.execute_batch(&Zeroizing::new(format!("PRAGMA key = \"x'{}'\";", k.db_hex().as_str())))?;
        }
        db.busy_timeout(Duration::from_secs(5))?;
        // room for a 50k library's pictures table in the page cache (SQLite's default is 2 MB): a search scans it, and
        // with a key every page read from the file is decrypted again
        // ponytail: a fixed 32 MB cap, filled only as pages are read; scale with the library if one outgrows it
        db.execute_batch("PRAGMA cache_size = -32768;")?;
        // the first read is where a wrong key or a file that isn't a database shows
        db.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))?;
        let check: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if check != "ok" {
            return Err(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT),
                Some(check),
            )
            .into());
        }
        let version: i32 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if (FIRST_MIGRATED..VERSION).contains(&version) {
            let from = usize::try_from(version - FIRST_MIGRATED).expect("in range");
            let steps = MIGRATIONS[from..]
                .concat()
                .replace("{SITES}", SITES)
                .replace("{TAGS}", TAGS)
                .replace("{LABELS}", LABELS)
                .replace("{MARKS}", MARKS)
                .replace("{STARS}", STARS);
            db.execute_batch(&format!("BEGIN; {steps} PRAGMA user_version = {VERSION}; COMMIT;"))?;
        } else if version != VERSION {
            db.execute_batch(&format!(
                "PRAGMA journal_mode = WAL; DROP TABLE IF EXISTS pictures; DROP TABLE IF EXISTS galleries;
                 DROP TABLE IF EXISTS gallery_sites; DROP TABLE IF EXISTS gallery_tags;
                 DROP TABLE IF EXISTS picture_tags; DROP TABLE IF EXISTS gallery_labels;
                 DROP TABLE IF EXISTS picture_labels; DROP TABLE IF EXISTS seen; {} PRAGMA user_version = {VERSION};",
                SCHEMA
                    .replace("{SITES}", SITES)
                    .replace("{TAGS}", TAGS)
                    .replace("{LABELS}", LABELS)
                    .replace("{MARKS}", MARKS)
                    .replace("{STARS}", STARS)
            ))?;
        }
        db.execute_batch(HASHES)?;
        db.execute_batch(ORDER_INDEX)?;
        Ok(Index { db })
    }

    /// Every gallery in step with its files: new and changed ones read again, removed ones dropped. A gallery that
    /// can't be read is left out.
    pub fn sync(&mut self, lib: &Library, key: Option<&Key>) -> Result<SyncReport, LibraryError> {
        let names: HashSet<String> = gallery_names(lib).into_iter().collect();
        // immediate: the write lock is taken before the first read, so another connection's commit in between can't
        // fail the later writes with SQLITE_BUSY_SNAPSHOT (busy_timeout waits for the lock instead)
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let stamps: HashMap<String, String> = tx
            .prepare("SELECT name, stamp FROM galleries")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut report = SyncReport::default();
        for name in stamps.keys().filter(|n| !names.contains(*n)) {
            drop_gallery(&tx, name)?;
            report.removed += 1;
        }
        let stamped: Vec<(&str, String)> = names.iter().map(|n| (n.as_str(), stamp(lib, n))).collect();
        let todo: Vec<(&str, &str)> = stamped
            .iter()
            .filter(|(name, stamp)| stamp.is_empty() || stamps.get(*name) != Some(stamp))
            .map(|(name, stamp)| (*name, stamp.as_str()))
            .collect();
        report.kept = stamped.len() - todo.len();
        for ((name, _), r) in todo.iter().zip(refresh_many(&tx, lib, key, &todo)?) {
            match r {
                Ok(()) => report.synced += 1,
                // a database error is the index failing, not the gallery: reported, never a silent drop
                Err(e @ LibraryError::Index(_)) => return Err(e),
                Err(_) => {
                    drop_gallery(&tx, name)?;
                    report.removed += 1;
                }
            }
        }
        tx.commit()?;
        Ok(report)
    }

    /// One gallery in step with its files; an error when it can't be read (its rows are dropped).
    pub fn sync_gallery(&mut self, lib: &Library, key: Option<&Key>, name: &str) -> Result<(), LibraryError> {
        match self.sync_galleries(lib, key, &[name])?.pop().flatten() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// `sync_gallery` for each of `names` in one transaction (a commit waits for the disk): the error of each that
    /// couldn't be read (its rows dropped), in the order given. An error when the transaction fails.
    pub fn sync_galleries(
        &mut self,
        lib: &Library,
        key: Option<&Key>,
        names: &[&str],
    ) -> Result<Vec<Option<LibraryError>>, LibraryError> {
        let stamps: Vec<String> = names.iter().map(|n| stamp(lib, n)).collect();
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut out: Vec<Option<LibraryError>> = names.iter().map(|_| None).collect();
        let (mut todo, mut at) = (Vec::new(), Vec::new());
        for (i, (name, stamp)) in names.iter().zip(&stamps).enumerate() {
            let was: Option<String> = tx
                .query_row("SELECT stamp FROM galleries WHERE name = ?", [name], |r| r.get(0))
                .optional()?;
            if stamp.is_empty() || was.as_ref() != Some(stamp) {
                todo.push((*name, stamp.as_str()));
                at.push(i);
            }
        }
        for (i, r) in at.into_iter().zip(refresh_many(&tx, lib, key, &todo)?) {
            if let Err(e) = r {
                drop_gallery(&tx, names[i])?;
                out[i] = Some(e);
            }
        }
        tx.commit()?;
        Ok(out)
    }

    /// The galleries `shown` lists, as indexed, newest first (no source last), then by folder name.
    pub fn galleries(&self, shown: Shown) -> Result<Vec<GallerySummary>, LibraryError> {
        let json = |s: String| serde_json::from_str::<Vec<String>>(&s).unwrap_or_default();
        let rows = self
            .db
            .prepare(&format!(
                "SELECT name, title, count, bytes, cover, updated_at, tags, note, sources FROM galleries g
                 WHERE {} ORDER BY updated_at DESC, name",
                sight(shown)
            ))?
            .query_map([], |r| {
                Ok(GallerySummary {
                    name: r.get(0)?,
                    title: r.get(1)?,
                    count: r.get(2)?,
                    bytes: r.get(3)?,
                    cover: r.get(4)?,
                    updated_at: r.get(5)?,
                    tags: json(r.get(6)?),
                    note: r.get(7)?,
                    sources: json(r.get(8)?),
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// A gallery's pictures as indexed, in gallery order, whatever is shown (the engine's and the editors' read).
    pub fn pictures(&self, name: &str) -> Result<Vec<Picture>, LibraryError> {
        let rows = self
            .db
            .prepare(&format!(
                "SELECT {PICTURE} FROM pictures p WHERE gallery = ? ORDER BY {ORDER}"
            ))?
            .query_map([name], picture_row)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Every starred picture of the galleries `shown` lists, with its gallery: galleries newest first, each in
    /// gallery order.
    pub(crate) fn starred(&self, shown: Shown) -> Result<Vec<(String, Picture)>, LibraryError> {
        let rows = self
            .db
            .prepare(&format!(
                "SELECT {PICTURE}, p.gallery FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name
                 WHERE {} ORDER BY {LIBRARY_ORDER}",
                sight_and(shown, "p.starred")
            ))?
            .query_map([], |r| Ok((r.get(9)?, picture_row(r)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// A picture of another gallery than `except` downloaded from `src`, as indexed.
    pub(crate) fn picture_from(&self, src: &str, except: &str) -> Result<Option<(String, String)>, LibraryError> {
        Ok(self
            .db
            .query_row(
                "SELECT gallery, file FROM pictures WHERE src = ? AND gallery != ? LIMIT 1",
                [src, except],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }

    /// Every indexed picture (hidden ones too) as (gallery, file, width, height), for the near-copy index.
    pub(crate) fn all_pictures(&self) -> Result<Vec<PictureSize>, LibraryError> {
        let rows = self
            .db
            .prepare("SELECT gallery, file, width, height FROM pictures ORDER BY gallery, file")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// The `hashes` table: (gallery, file) to (mtime ns, size, hash; None when the picture didn't read).
    pub(crate) fn hashes(&self) -> Result<HashMap<(String, String), HashRow>, LibraryError> {
        let rows = self
            .db
            .prepare("SELECT gallery, file, mtime, size, hash FROM hashes")?
            .query_map([], |r| Ok(((r.get(0)?, r.get(1)?), (r.get(2)?, r.get(3)?, r.get(4)?))))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// One picture's hash, recorded as it arrives (a download): unlike `save_hashes`, nothing else is dropped, since
    /// the picture itself may not be indexed yet. The next `save_hashes` drops it if its picture never is.
    pub(crate) fn save_hash(
        &mut self,
        gallery: &str,
        file: &str,
        (mtime, size, hash): &HashRow,
    ) -> Result<(), LibraryError> {
        self.db.execute(
            "INSERT OR REPLACE INTO hashes (gallery, file, mtime, size, hash) VALUES (?, ?, ?, ?, ?)",
            params![gallery, file, mtime, size, hash],
        )?;
        Ok(())
    }

    /// Records new hashes, and drops those of pictures no longer indexed.
    pub(crate) fn save_hashes(&mut self, rows: &[((String, String), HashRow)]) -> Result<(), LibraryError> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut put =
                tx.prepare("INSERT OR REPLACE INTO hashes (gallery, file, mtime, size, hash) VALUES (?, ?, ?, ?, ?)")?;
            for ((gallery, file), (mtime, size, hash)) in rows {
                put.execute(params![gallery, file, mtime, size, hash])?;
            }
        }
        tx.execute(
            "DELETE FROM hashes WHERE NOT EXISTS
             (SELECT 1 FROM pictures p WHERE p.gallery = hashes.gallery AND p.file = hashes.file)",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Folder names of the galleries `shown` lists matching `filter` (a `WHERE` over `galleries g`).
    pub(crate) fn galleries_where(&self, shown: Shown, filter: &Sql) -> Result<HashSet<String>, LibraryError> {
        let sql = format!(
            "SELECT g.name FROM galleries g WHERE {}",
            sight_and(shown, &filter.text)
        );
        let rows = self
            .db
            .prepare(&sql)?
            .query_map(rusqlite::params_from_iter(&filter.params), |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// The pictures matching `filter` (a `WHERE` over `pictures p` joined with `galleries g`) as (gallery, file),
    /// galleries newest first, each in gallery order. Lean on purpose: a library-wide match can be tens of thousands
    /// of rows, and the grid already holds each picture's details.
    pub(crate) fn pictures_where(&self, shown: Shown, filter: &Sql) -> Result<Vec<(String, String)>, LibraryError> {
        // galleries first: a gallery fact is asked once per gallery
        let sql = format!(
            "SELECT p.gallery, p.file FROM galleries g CROSS JOIN pictures p ON p.gallery = g.name WHERE {}
             ORDER BY {LIBRARY_ORDER}",
            sight_and(shown, &filter.text)
        );
        let rows = self
            .db
            .prepare(&sql)?
            .query_map(rusqlite::params_from_iter(&filter.params), |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Every site of the galleries `shown` lists with their count, most galleries first, then by name.
    pub(crate) fn sites(&self, shown: Shown) -> Result<Vec<(String, usize)>, LibraryError> {
        let rows = self
            .db
            .prepare(&format!(
                "SELECT s.site, count(*) AS n FROM gallery_sites s JOIN galleries g ON g.name = s.gallery WHERE {}
                 GROUP BY s.site ORDER BY n DESC, s.site",
                sight(shown)
            ))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Every tag with how many galleries and pictures `shown` lists carry it, most used first, then by name.
    pub(crate) fn tags(&self, shown: Shown) -> Result<Vec<(String, usize)>, LibraryError> {
        let rows = self
            .db
            .prepare(&format!(
                "SELECT tag, count(*) AS n FROM (
                 SELECT t.tag FROM gallery_tags t JOIN galleries g ON g.name = t.gallery WHERE {s} UNION ALL
                 SELECT t.tag FROM picture_tags t JOIN pictures p ON p.gallery = t.gallery AND p.file = t.file
                 JOIN galleries g ON g.name = t.gallery WHERE {s} AND p.hidden = 0)
                 GROUP BY tag ORDER BY n DESC, tag",
                s = sight(shown)
            ))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Every tagged picture's tags in the galleries `shown` lists, by (gallery, file), each list sorted.
    /// `gallery`: one gallery's rows only (a gallery grid needn't read the whole library's).
    pub(crate) fn tagged_pictures(
        &self,
        shown: Shown,
        gallery: Option<&str>,
    ) -> Result<HashMap<(String, String), Vec<String>>, LibraryError> {
        let mut out: HashMap<(String, String), Vec<String>> = HashMap::new();
        let mut stmt = self.db.prepare(&format!(
            "SELECT t.gallery, t.file, t.tag FROM picture_tags t JOIN galleries g ON g.name = t.gallery
             WHERE {} ORDER BY t.gallery, t.file, t.tag",
            sight_and(shown, "?1 IS NULL OR t.gallery = ?1")
        ))?;
        let rows = stmt.query_map([gallery], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?;
        for row in rows {
            let (at, tag): ((String, String), String) = row?;
            out.entry(at).or_default().push(tag);
        }
        Ok(out)
    }

    /// The label tables, replaced whole: each gallery's (rating, colour label, marks), each picture's rating.
    pub(crate) fn load_labels(
        &mut self,
        galleries: &HashMap<String, GalleryEntry>,
        pictures: &HashMap<String, u8>,
    ) -> Result<(), LibraryError> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch("DELETE FROM gallery_labels; DELETE FROM picture_labels;")?;
        {
            let mut put = tx.prepare(
                "INSERT INTO gallery_labels (gallery, rating, colour, hide, safe, star) VALUES (?, ?, ?, ?, ?, ?)",
            )?;
            for (name, (rating, colour, marks)) in galleries {
                put.execute(params![
                    name,
                    rating,
                    colour.map(colour_word),
                    marks.hide,
                    marks.safe,
                    marks.star
                ])?;
            }
            let mut put = tx.prepare("INSERT INTO picture_labels (file, rating) VALUES (?, ?)")?;
            for (file, rating) in pictures {
                put.execute(params![file, rating])?;
            }
        }
        tx.execute(&PICTURE_LABELS.replace("{OWN}", PICTURE_OWN), [])?;
        tx.commit()?;
        Ok(())
    }

    /// The label tables emptied (and every picture row's rating), for a `labels.json` that won't fill them: no stale
    /// label or star ever shows. A `hide` mark stays (a hidden gallery never shows because its file broke) and every `safe`
    /// goes (a safe mark only lets a gallery show). The seen cache is left as it is.
    pub(crate) fn clear_labels(&mut self) -> Result<(), LibraryError> {
        self.db.execute_batch(
            "BEGIN IMMEDIATE; DELETE FROM gallery_labels WHERE NOT hide;
             UPDATE gallery_labels SET rating = 0, colour = NULL, safe = 0, star = 0; DELETE FROM picture_labels;
             UPDATE pictures SET rating = 0 WHERE rating != 0; COMMIT;",
        )?;
        Ok(())
    }

    /// The galleries marked seen.
    pub(crate) fn seen_galleries(&self) -> Result<std::collections::HashSet<String>, LibraryError> {
        let mut q = self.db.prepare("SELECT name FROM seen WHERE kind = 0")?;
        let names = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(names)
    }

    /// The seen table emptied (and every picture row's seen mark), for a `seen.json` that won't fill it.
    pub(crate) fn clear_seen(&mut self) -> Result<(), LibraryError> {
        self.db.execute_batch(
            "BEGIN IMMEDIATE; DELETE FROM seen; UPDATE pictures SET seen = 0 WHERE seen != 0; COMMIT;",
        )?;
        Ok(())
    }

    /// The seen table, replaced whole.
    pub(crate) fn load_seen(
        &mut self,
        galleries: &BTreeSet<String>,
        pictures: &BTreeSet<String>,
    ) -> Result<(), LibraryError> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM seen", [])?;
        {
            let mut put = tx.prepare("INSERT INTO seen (kind, name) VALUES (?, ?)")?;
            for (kind, names) in [(0, galleries), (1, pictures)] {
                for name in names {
                    put.execute(params![kind, name])?;
                }
            }
        }
        tx.execute(&PICTURE_LABELS.replace("{OWN}", PICTURE_OWN), [])?;
        tx.commit()?;
        Ok(())
    }

    /// Marks added to the seen table (a flush only ever adds; a clear reloads it whole with `load_seen`), and the
    /// picture rows they make seen: no rating is recomputed, so a 30 s flush on 50k pictures holds the lock briefly.
    pub(crate) fn add_seen(
        &mut self,
        galleries: &BTreeSet<String>,
        pictures: &BTreeSet<String>,
    ) -> Result<(), LibraryError> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut put = tx.prepare("INSERT OR IGNORE INTO seen (kind, name) VALUES (?, ?)")?;
            for (kind, names) in [(0, galleries), (1, pictures)] {
                for name in names {
                    put.execute(params![kind, name])?;
                }
            }
        }
        if !pictures.is_empty() {
            tx.execute(
                "UPDATE pictures SET seen = 1 WHERE seen = 0 AND file IN (SELECT name FROM seen WHERE kind = 1)",
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Whether `shown` lists gallery `name` (any name: indexed or not).
    pub(crate) fn in_sight(&self, shown: Shown, name: &str) -> Result<bool, LibraryError> {
        let sql = format!(
            "SELECT EXISTS (SELECT 1 FROM (SELECT ?1 AS name) g WHERE {})",
            sight(shown)
        );
        Ok(self.db.query_row(&sql, [name], |r| r.get(0))?)
    }

    /// The names `shown` leaves out, among the galleries indexed and the names the label table holds.
    pub(crate) fn out_of_sight(&self, shown: Shown) -> Result<HashSet<String>, LibraryError> {
        let sql = format!(
            "SELECT g.name FROM (SELECT name FROM galleries UNION SELECT gallery FROM gallery_labels) g WHERE NOT ({})",
            sight(shown)
        );
        let rows = self
            .db
            .prepare(&sql)?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Drops a gallery's rows (after its folder moved to the trash), so `galleries()` leaves it out at once.
    pub fn forget_gallery(&mut self, name: &str) -> Result<(), LibraryError> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        drop_gallery(&tx, name)?;
        tx.commit()?;
        Ok(())
    }

    /// Marks a picture starred or not in its row, after `starred.json` was written.
    pub(crate) fn set_starred(&mut self, gallery: &str, file: &str, on: bool) -> Result<(), LibraryError> {
        self.set_starred_many(gallery, &[(file.to_string(), on)])
    }

    /// Marks many pictures of a gallery starred or not, in one transaction, after `starred.json` was written.
    pub(crate) fn set_starred_many(&mut self, gallery: &str, changes: &[(String, bool)]) -> Result<(), LibraryError> {
        let tx = self.db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut put = tx.prepare("UPDATE pictures SET starred = ? WHERE gallery = ? AND file = ?")?;
            for (file, on) in changes {
                put.execute(params![on, gallery, file])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// A picture's columns, the table named `p`.
const PICTURE: &str = "p.file, p.width, p.height, p.bytes, p.starred, p.hidden, p.mtime, p.src, p.page";

fn picture_row(r: &rusqlite::Row) -> rusqlite::Result<Picture> {
    Ok(Picture {
        file: r.get(0)?,
        width: r.get(1)?,
        height: r.get(2)?,
        bytes: r.get(3)?,
        starred: r.get(4)?,
        hidden: r.get(5)?,
        mtime_ms: r.get::<_, i64>(6)? / 1_000_000,
        src: r.get(7)?,
        page: r.get(8)?,
    })
}

fn drop_gallery(tx: &Transaction, name: &str) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM pictures WHERE gallery = ?", [name])?;
    tx.execute("DELETE FROM gallery_sites WHERE gallery = ?", [name])?;
    tx.execute("DELETE FROM gallery_tags WHERE gallery = ?", [name])?;
    tx.execute("DELETE FROM picture_tags WHERE gallery = ?", [name])?;
    tx.execute("DELETE FROM galleries WHERE name = ?", [name])?;
    Ok(())
}

/// Between the fields of a gallery's `search` text: the unit separator.
pub(crate) const FIELD_SEP: char = '\u{1f}';

/// What words match: title, tags, sources and note, `FIELD_SEP` between them, in Unicode lower case (SQLite folds
/// ASCII only).
#[must_use]
pub(crate) fn search_text(g: &GallerySummary) -> String {
    let mut parts = vec![g.title.as_str()];
    parts.extend(g.tags.iter().map(String::as_str));
    parts.extend(g.sources.iter().map(String::as_str));
    parts.extend(g.note.as_deref());
    // fields joined by a character none of them holds, and a word holding it matches nothing (`query_sql`), so a
    // word never matches across two fields
    parts
        .iter()
        .map(|p| p.replace(FIELD_SEP, ""))
        .collect::<Vec<_>>()
        .join(&FIELD_SEP.to_string())
        .to_lowercase()
}

/// Galleries whose files `refresh_many` reads at once: `scan` waits mostly on the disk (500 galleries of 100
/// pictures took 400 ms on one thread).
const READERS: usize = 8;

/// What a gallery's files say: its summary, its pictures and its `picture-tags.json`.
type GalleryFiles = (GallerySummary, Vec<Sorted>, serde_json::Value);

/// Galleries read before their rows are written: what a sync holds in memory at once stays a few galleries' worth
/// however big the library (a first sync reads every gallery).
const READ_AHEAD: usize = READERS * 8;

/// Reads each gallery's files into its rows: the files read on `READERS` threads, `READ_AHEAD` galleries at a time,
/// the rows written here in turn. Sizes already indexed are reused, not read from headers again. A result per
/// gallery, in the order given; an error when the index fails.
fn refresh_many(
    tx: &Transaction,
    lib: &Library,
    key: Option<&Key>,
    galleries: &[(&str, &str)],
) -> Result<Vec<Result<(), LibraryError>>, LibraryError> {
    let mut out = Vec::with_capacity(galleries.len());
    for chunk in galleries.chunks(READ_AHEAD) {
        out.extend(refresh_chunk(tx, lib, key, chunk)?);
    }
    Ok(out)
}

fn refresh_chunk(
    tx: &Transaction,
    lib: &Library,
    key: Option<&Key>,
    galleries: &[(&str, &str)],
) -> Result<Vec<Result<(), LibraryError>>, LibraryError> {
    let known = galleries
        .iter()
        .map(|(name, _)| {
            tx.prepare("SELECT file, width, height FROM pictures WHERE gallery = ?")?
                .query_map([name], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
                .collect::<Result<KnownDims, _>>()
        })
        .collect::<Result<Vec<_>, _>>()?;
    let jobs: Vec<(&str, &KnownDims)> = galleries.iter().map(|(name, _)| *name).zip(&known).collect();
    let read = crate::par_map(&jobs, READERS, |(name, known)| read_gallery(lib, key, name, known));
    Ok(galleries
        .iter()
        .zip(read)
        .map(|((name, stamp), read)| write_gallery(tx, name, stamp, read?))
        .collect())
}

fn read_gallery(lib: &Library, key: Option<&Key>, name: &str, known: &KnownDims) -> Result<GalleryFiles, LibraryError> {
    let (g, pictures) = scan(lib, key, name, known)?;
    // read before anything is dropped: a sealed file that won't open leaves the gallery out, as `scan` does
    let picture_tags: serde_json::Value = read_stored_json(
        &lib.images_dir.join(name).join("picture-tags.json"),
        key,
        serde_json::Value::Null,
    )?;
    Ok((g, pictures, picture_tags))
}

/// A gallery's rows, in place of the ones it had.
fn write_gallery(
    tx: &Transaction,
    name: &str,
    stamp: &str,
    (g, pictures, picture_tags): GalleryFiles,
) -> Result<(), LibraryError> {
    drop_gallery(tx, name)?;
    let list = |v: &[String]| serde_json::to_string(v).expect("a list of strings always serializes");
    tx.execute(
        "INSERT INTO galleries (name, title, count, bytes, cover, updated_at, tags, note, sources, stamp, search,
         note_folded) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            g.name,
            g.title,
            g.count,
            g.bytes,
            g.cover,
            g.updated_at,
            list(&g.tags),
            g.note,
            list(&g.sources),
            stamp,
            search_text(&g),
            g.note.as_deref().unwrap_or("").to_lowercase()
        ],
    )?;
    let mut tag = tx.prepare("INSERT OR IGNORE INTO gallery_tags (gallery, tag) VALUES (?, ?)")?;
    for t in g.tags.iter().filter_map(|t| clean_tag(t)) {
        tag.execute([name, t.as_str()])?;
    }
    // only pictures that are there: an entry outlives its picture in the file
    let files: HashSet<&str> = pictures.iter().map(|s| s.picture.file.as_str()).collect();
    let mut picture_tag = tx.prepare("INSERT OR IGNORE INTO picture_tags (gallery, file, tag) VALUES (?, ?, ?)")?;
    for (file, tags) in picture_tags.as_object().into_iter().flatten() {
        if !files.contains(file.as_str()) {
            continue;
        }
        for t in tags
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| clean_tag(t.as_str()?))
        {
            picture_tag.execute([name, file.as_str(), t.as_str()])?;
        }
    }
    let mut site = tx.prepare("INSERT OR IGNORE INTO gallery_sites (gallery, site) VALUES (?, ?)")?;
    for s in g
        .sources
        .iter()
        .filter_map(|u| site_of(u).ok())
        .filter(|s| !s.is_empty())
    {
        site.execute([name, s.as_str()])?;
    }
    let mut insert = tx.prepare(
        "INSERT INTO pictures (gallery, file, width, height, bytes, ord, pos, mtime, starred, hidden, src, page)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )?;
    for Sorted {
        ord,
        pos,
        mtime,
        picture: p,
    } in pictures
    {
        insert.execute(params![
            name,
            p.file,
            p.width,
            p.height,
            p.bytes,
            ord,
            pos,
            nanos(mtime),
            p.starred,
            p.hidden,
            p.src,
            p.page
        ])?;
    }
    tx.execute(&GALLERY_PICTURE_LABELS.replace("{OWN}", PICTURE_OWN), [name])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use crate::gallery::READ;
    use crate::library::OpenLibrary;
    use image::{ImageFormat, RgbImage};

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        RgbImage::new(w, h).write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// A library with one gallery of two pictures `gallery.json` has no size for, the first with its page.
    fn library() -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let dir = data.join("images/g");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("aaaaaaaaaaaa.png"), png(30, 20)).unwrap();
        std::fs::write(dir.join("bbbbbbbbbbbb.png"), png(7, 9)).unwrap();
        let meta = serde_json::json!({"files": [
            {"file": "aaaaaaaaaaaa.png", "page": "https://example.org/p/1"},
            {"file": "bbbbbbbbbbbb.png"}
        ]});
        std::fs::write(dir.join("gallery.json"), meta.to_string()).unwrap();
        (d, data)
    }

    /// A gallery's refresh updates its own picture rows through the primary key, never a scan of every picture.
    #[test]
    fn gallery_labels_use_the_key() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE pictures (gallery TEXT NOT NULL, file TEXT NOT NULL, rating INTEGER NOT NULL DEFAULT 0,
               seen INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (gallery, file)) WITHOUT ROWID;
             CREATE TABLE picture_labels (file TEXT PRIMARY KEY, rating INTEGER NOT NULL) WITHOUT ROWID;
             CREATE TABLE seen (kind INTEGER NOT NULL, name TEXT NOT NULL, PRIMARY KEY (kind, name)) WITHOUT ROWID;",
        )
        .unwrap();
        let sql = format!(
            "EXPLAIN QUERY PLAN {}",
            super::GALLERY_PICTURE_LABELS.replace("{OWN}", super::PICTURE_OWN)
        );
        let mut q = db.prepare(&sql).unwrap();
        let plan: Vec<String> = q
            .query_map(["g"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let outer = plan.iter().find(|p| p.contains("pictures")).unwrap();
        assert!(outer.contains("SEARCH"), "through the key: {plan:?}");
    }

    #[test]
    fn migration_keeps_sizes() {
        let (_d, data) = library();
        {
            let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
            lib.sync().unwrap();
            // the index as version 3 left it: no page column, every gallery stamped
            lib.index()
                .db
                .execute_batch(
                    &"ALTER TABLE pictures DROP COLUMN page; ALTER TABLE galleries DROP COLUMN search;
                     DROP TABLE gallery_sites; DROP INDEX galleries_order; {V6_UNDONE} PRAGMA user_version = 3;"
                        .replace("{V6_UNDONE}", V6_UNDONE)
                        .replace("{V7_UNDONE}", V7_UNDONE),
                )
                .unwrap();
        }
        READ.with(|r| r.set(0));
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        let version: i32 = lib
            .index()
            .db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, super::VERSION);
        let stamps: Vec<String> = lib
            .index()
            .db
            .prepare("SELECT stamp FROM galleries")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(stamps, vec![String::new()], "every stamp cleared");
        lib.sync().unwrap();
        let pictures = lib.pictures("g").unwrap();
        let sizes: Vec<_> = pictures.iter().map(|p| (p.width, p.height)).collect();
        assert_eq!(sizes, vec![(Some(30), Some(20)), (Some(7), Some(9))]);
        assert_eq!(READ.with(std::cell::Cell::get), 0, "no picture header read");
        assert_eq!(pictures[0].page.as_deref(), Some("https://example.org/p/1"));
        assert_eq!(pictures[1].page, None);
    }

    #[test]
    fn order_index_made_on_open() {
        let (_d, data) = library();
        {
            let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
            lib.index().db.execute_batch("DROP INDEX galleries_order;").unwrap();
        }
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        let n: i64 = lib
            .index()
            .db
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'galleries_order'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "a version 5 index without it gets it");
    }

    #[test]
    fn migration_v5_keeps_sizes() {
        let (_d, data) = library();
        let meta = serde_json::json!({
            "title": "Ärger", "sources": [{"url": "https://www.Example.org/g/1"}, {"url": "https://cdn.example.org/x"}],
            "files": [{"file": "aaaaaaaaaaaa.png", "page": "https://example.org/p/1"}, {"file": "bbbbbbbbbbbb.png"}]
        });
        std::fs::write(data.join("images/g/gallery.json"), meta.to_string()).unwrap();
        {
            let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
            lib.sync().unwrap();
            // the index as version 4 left it: no search column, no sites table, every gallery stamped
            lib.index()
                .db
                .execute_batch(
                    &"ALTER TABLE galleries DROP COLUMN search; DROP TABLE gallery_sites; DROP INDEX galleries_order;
                     {V6_UNDONE} PRAGMA user_version = 4;"
                        .replace("{V6_UNDONE}", V6_UNDONE)
                        .replace("{V7_UNDONE}", V7_UNDONE),
                )
                .unwrap();
        }
        READ.with(|r| r.set(0));
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        let db = |sql: &str| -> Vec<String> {
            lib.index()
                .db
                .prepare(sql)
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(
            db("SELECT CAST(user_version AS TEXT) FROM pragma_user_version"),
            vec![super::VERSION.to_string()]
        );
        assert_eq!(
            db("SELECT stamp FROM galleries"),
            vec![String::new()],
            "every stamp cleared"
        );
        assert_eq!(db("SELECT search FROM galleries"), vec![String::new()]);
        lib.sync().unwrap();
        assert_eq!(
            db("SELECT search FROM galleries"),
            vec!["ärger\u{1f}https://www.example.org/g/1\u{1f}https://cdn.example.org/x".to_string()]
        );
        assert_eq!(db("SELECT site FROM gallery_sites"), vec!["example.org".to_string()]);
        assert_eq!(lib.sites().unwrap(), vec![("example.org".to_string(), 1)]);
        let pictures = lib.pictures("g").unwrap();
        let sizes: Vec<_> = pictures.iter().map(|p| (p.width, p.height)).collect();
        assert_eq!(sizes, vec![(Some(30), Some(20)), (Some(7), Some(9))]);
        assert_eq!(READ.with(std::cell::Cell::get), 0, "no picture header read");
        assert_eq!(pictures[0].page.as_deref(), Some("https://example.org/p/1"));
        lib.index().forget_gallery("g").unwrap();
        assert!(lib.sites().unwrap().is_empty(), "a dropped gallery's sites go with it");
    }

    /// What versions 6 and 7 added, taken away again: the index as version 5 left it.
    const V6_UNDONE: &str =
        "ALTER TABLE galleries DROP COLUMN note_folded; DROP TABLE gallery_tags; DROP TABLE picture_tags;
         {V7_UNDONE}";
    /// What version 7 added, taken away again: the index as version 6 left it.
    const V7_UNDONE: &str = "DROP TABLE gallery_labels; DROP TABLE picture_labels; DROP TABLE seen;
        ALTER TABLE pictures DROP COLUMN rating; ALTER TABLE pictures DROP COLUMN seen;";

    #[test]
    fn migration_v6_keeps_sizes() {
        let (_d, data) = library();
        let dir = data.join("images/g");
        std::fs::write(dir.join("tags.json"), r#"["Cats", "red  car", 7, "cats"]"#).unwrap();
        std::fs::write(
            dir.join("picture-tags.json"),
            r#"{"aaaaaaaaaaaa.png": ["Cats", "Beach"], "cccccccccccc.png": ["gone"]}"#,
        )
        .unwrap();
        std::fs::write(dir.join("note.txt"), "  Summer at the SEA\n").unwrap();
        {
            let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
            lib.sync().unwrap();
            lib.index()
                .db
                .execute_batch(&format!("{V6_UNDONE} PRAGMA user_version = 5;").replace("{V7_UNDONE}", V7_UNDONE))
                .unwrap();
        }
        READ.with(|r| r.set(0));
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        let db = |sql: &str| -> Vec<String> {
            lib.index()
                .db
                .prepare(sql)
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(
            db("SELECT CAST(user_version AS TEXT) FROM pragma_user_version"),
            vec![super::VERSION.to_string()]
        );
        assert_eq!(
            db("SELECT stamp FROM galleries"),
            vec![String::new()],
            "every stamp cleared"
        );
        assert_eq!(db("SELECT tag FROM gallery_tags"), Vec::<String>::new());
        lib.sync().unwrap();
        assert_eq!(db("SELECT tag FROM gallery_tags ORDER BY tag"), vec!["cats", "red car"]);
        assert_eq!(
            db("SELECT file || ' ' || tag FROM picture_tags ORDER BY file, tag"),
            vec!["aaaaaaaaaaaa.png beach", "aaaaaaaaaaaa.png cats"],
            "cleaned, and only pictures that are there"
        );
        assert_eq!(db("SELECT note_folded FROM galleries"), vec!["summer at the sea"]);
        let sizes: Vec<_> = lib.pictures("g").unwrap().iter().map(|p| (p.width, p.height)).collect();
        assert_eq!(sizes, vec![(Some(30), Some(20)), (Some(7), Some(9))]);
        assert_eq!(READ.with(std::cell::Cell::get), 0, "no picture header read");
        lib.index().forget_gallery("g").unwrap();
        assert_eq!(
            db("SELECT tag FROM gallery_tags UNION ALL SELECT tag FROM picture_tags"),
            Vec::<String>::new()
        );
    }

    /// Version 6 to 7: the label and seen tables are made and filled from Mezzotint's own files, no gallery is read
    /// again and no picture header is read.
    #[test]
    fn migration_v7_keeps_sizes() {
        use crate::edits::Edit;
        use crate::labels::{Colour, Rated};
        let (_d, data) = library();
        {
            let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
            lib.sync().unwrap();
            lib.apply(
                &Edit::Ratings(vec![
                    (Rated::Gallery("g".into()), 4),
                    (Rated::Picture("aaaaaaaaaaaa.png".into()), 2),
                ]),
                0,
            )
            .unwrap();
            lib.apply(&Edit::ColourLabels(vec![("g".into(), Some(Colour::Red))]), 0)
                .unwrap();
            let seen = crate::seen::SeenWriter::default();
            seen.picture("bbbbbbbbbbbb.png");
            seen.flush(&lib).unwrap();
            lib.index()
                .db
                .execute_batch(&format!(
                    "{V7_UNDONE} UPDATE galleries SET stamp = 'kept'; PRAGMA user_version = 6;"
                ))
                .unwrap();
        }
        READ.with(|r| r.set(0));
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        let db = |sql: &str| -> Vec<String> {
            lib.index()
                .db
                .prepare(sql)
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(
            db("SELECT CAST(user_version AS TEXT) FROM pragma_user_version"),
            vec![super::VERSION.to_string()]
        );
        assert_eq!(db("SELECT stamp FROM galleries"), vec!["kept"], "no stamp cleared");
        assert_eq!(
            db("SELECT gallery || ' ' || rating || ' ' || colour FROM gallery_labels"),
            vec!["g 4 red"]
        );
        assert_eq!(
            db("SELECT file || ' ' || rating FROM picture_labels"),
            vec!["aaaaaaaaaaaa.png 2"]
        );
        assert_eq!(db("SELECT kind || ' ' || name FROM seen"), vec!["1 bbbbbbbbbbbb.png"]);
        assert_eq!(
            db("SELECT file || ' ' || rating || ' ' || seen FROM pictures ORDER BY file"),
            vec!["aaaaaaaaaaaa.png 2 0", "bbbbbbbbbbbb.png 0 1"],
            "each picture row holds its own"
        );
        lib.sync().unwrap();
        let sizes: Vec<_> = lib.pictures("g").unwrap().iter().map(|p| (p.width, p.height)).collect();
        assert_eq!(sizes, vec![(Some(30), Some(20)), (Some(7), Some(9))]);
        assert_eq!(READ.with(std::cell::Cell::get), 0, "no picture header read");
    }

    /// Version 7 to 8 (and 9 to 10): the hide, safe and star columns are added and filled from `labels.json` when the
    /// library opens; the ratings and colour labels stay, no gallery is read again.
    #[test]
    fn migration_step_keeps_labels() {
        use crate::edits::Edit;
        use crate::labels::{Colour, Rated};
        let (_d, data) = library();
        std::fs::create_dir_all(data.join("images/h")).unwrap();
        {
            let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
            lib.sync().unwrap();
            lib.apply(&Edit::Ratings(vec![(Rated::Gallery("g".into()), 4)]), 0)
                .unwrap();
            lib.apply(&Edit::ColourLabels(vec![("g".into(), Some(Colour::Red))]), 0)
                .unwrap();
            lib.apply(&Edit::Hide(vec![("h".into(), true)]), 0).unwrap();
            lib.apply(&Edit::Safe(vec![("g".into(), true)]), 0).unwrap();
            lib.apply(&Edit::GalleryStars(vec![("g".into(), true)]), 0).unwrap();
            lib.index()
                .db
                .execute_batch(
                    "ALTER TABLE gallery_labels DROP COLUMN hide; ALTER TABLE gallery_labels DROP COLUMN safe;
                     ALTER TABLE gallery_labels DROP COLUMN star; UPDATE galleries SET stamp = 'kept'; PRAGMA user_version = 7;",
                )
                .unwrap();
        }
        READ.with(|r| r.set(0));
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        let db = |sql: &str| -> Vec<String> {
            lib.index()
                .db
                .prepare(sql)
                .unwrap()
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(
            db("SELECT CAST(user_version AS TEXT) FROM pragma_user_version"),
            vec![super::VERSION.to_string()]
        );
        assert_eq!(db("SELECT stamp FROM galleries ORDER BY name"), vec!["kept", "kept"]);
        assert_eq!(
            db(
                "SELECT gallery || ' ' || rating || ' ' || coalesce(colour, '-') || ' ' || hide || safe || star
                FROM gallery_labels ORDER BY gallery"
            ),
            vec!["g 4 red 011", "h 0 - 100"]
        );
        let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
        assert_eq!(names, vec!["g".to_string()], "h hidden at once");
        assert_eq!(READ.with(std::cell::Cell::get), 0, "no picture header read");
    }

    /// Version 8 to 9: a gallery an older index listed under its made-up folder name is read again and shows a
    /// name; the others keep their stamps.
    #[test]
    fn migration_v9_drops_made_up_titles() {
        let (_d, data) = library();
        std::fs::create_dir_all(data.join("images/ab12cd34ef")).unwrap();
        std::fs::write(
            data.join("images/ab12cd34ef/gallery.json"),
            r#"{"sources": [{"url": "https://example.org/albums/old-trip"}], "files": []}"#,
        )
        .unwrap();
        {
            let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
            lib.sync().unwrap();
            lib.index()
                .db
                .execute_batch(
                    "ALTER TABLE gallery_labels DROP COLUMN star; UPDATE galleries SET stamp = 'kept', title = name;
                     PRAGMA user_version = 8;",
                )
                .unwrap();
        }
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        let stamps: Vec<String> = lib
            .index()
            .db
            .prepare("SELECT stamp FROM galleries ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(stamps, vec![String::new(), "kept".into()]);
        lib.sync().unwrap();
        let titles: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.title).collect();
        assert!(titles.contains(&"old trip (example.org)".to_string()), "{titles:?}");
    }

    #[test]
    fn old_index_rebuilt() {
        let (_d, data) = library();
        {
            let lib = OpenLibrary::open(data.clone(), &|_| None, None).unwrap();
            lib.sync().unwrap();
            lib.index()
                .db
                .execute_batch(
                    "INSERT INTO galleries (name, title, count, bytes, tags, sources, stamp)
                     VALUES ('ghost', 'Ghost', 0, 0, '[]', '[]', 'x');
                     PRAGMA user_version = 2;",
                )
                .unwrap();
        }
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        assert!(lib.galleries().unwrap().is_empty(), "the tables were dropped");
        let version: i32 = lib
            .index()
            .db
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, super::VERSION);
        lib.sync().unwrap();
        let names: Vec<String> = lib.galleries().unwrap().into_iter().map(|g| g.name).collect();
        assert_eq!(names, vec!["g".to_string()]);
    }
}
