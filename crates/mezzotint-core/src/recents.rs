//! The libraries opened lately (ADR 0037): `recent-libraries.json` in Mezzotint's per-user folder, beside the
//! remembered `data-dir`. Plain like it (paths and ids, no library content), 0600, written whole and atomically, at
//! most `KEPT` rows, newest first. A file that won't parse, or isn't marked ours, reads as no rows and is only ever
//! replaced whole by a fresh list.

use crate::paths::{OWN_DIR, config_dir};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// The file's name in Mezzotint's per-user folder.
pub const FILE: &str = "recent-libraries.json";
/// At most this many rows.
pub const KEPT: usize = 10;
const MARKER: &str = "mezzotint";

/// One library opened lately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    pub path: PathBuf,
    /// Its `library-id.json` id when it had one made for that folder, to tell it again after a move.
    pub id: Option<String>,
    pub encrypted: bool,
    #[serde(rename = "lastOpened")]
    pub last_opened_ms: u64,
}

#[derive(Serialize, Deserialize)]
struct File {
    marker: String,
    libraries: Vec<Recent>,
}

fn file(env: &impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    Some(config_dir(env)?.join(OWN_DIR).join(FILE))
}

/// The rows, newest first. Missing, damaged or not ours: none.
pub fn read(env: &impl Fn(&str) -> Option<String>) -> Vec<Recent> {
    let Some(raw) = file(env).and_then(|f| std::fs::read(f).ok()) else {
        return Vec::new();
    };
    match serde_json::from_slice::<File>(&raw) {
        Ok(f) if f.marker == MARKER => f.libraries,
        _ => Vec::new(),
    }
}

/// Writes `rows` whole (0600, atomic), or removes the file when there are none.
fn write(env: &impl Fn(&str) -> Option<String>, rows: Vec<Recent>) -> io::Result<()> {
    let path = file(env).ok_or_else(|| io::Error::other("no HOME to remember the libraries in"))?;
    if rows.is_empty() {
        return match crate::fsio::remove_file(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        };
    }
    let text = serde_json::to_vec_pretty(&File {
        marker: MARKER.into(),
        libraries: rows,
    })
    .map_err(io::Error::other)?;
    std::fs::create_dir_all(path.parent().expect("the file is inside mezzotint/"))?;
    crate::stored::write_stored_private(&path, &text, None).map_err(|e| match e {
        crate::stored::StoredError::Io(e) => e,
        e => io::Error::other(e),
    })
}

/// `data_dir` opened now: its row on top (one row per path), the oldest past `KEPT` dropped.
pub fn note_opened(
    env: &impl Fn(&str) -> Option<String>,
    data_dir: &Path,
    encrypted: bool,
    now_ms: u64,
) -> io::Result<()> {
    let mut rows = read(env);
    rows.retain(|r| r.path != data_dir);
    rows.insert(
        0,
        Recent {
            path: data_dir.to_path_buf(),
            id: crate::backup::read_library_id(data_dir).ok().flatten(),
            encrypted,
            last_opened_ms: now_ms,
        },
    );
    rows.truncate(KEPT);
    write(env, rows)
}

/// Drops `path`'s row (the folder itself is never touched); the file goes when that empties it.
pub fn forget(env: &impl Fn(&str) -> Option<String>, path: &Path) -> io::Result<()> {
    let mut rows = read(env);
    let before = rows.len();
    rows.retain(|r| r.path != path);
    if rows.len() == before {
        return Ok(());
    }
    write(env, rows)
}

/// The library at `from` is now at `to` (Find it…): its row follows, and any row already at `to` gives way.
pub fn moved(env: &impl Fn(&str) -> Option<String>, from: &Path, to: &Path) -> io::Result<()> {
    let mut rows = read(env);
    if !rows.iter().any(|r| r.path == from) {
        return Ok(());
    }
    rows.retain(|r| r.path != to);
    for r in &mut rows {
        if r.path == from {
            r.path = to.to_path_buf();
        }
    }
    write(env, rows)
}

/// Whether the library in `folder` is the one whose id was `id`: its own id, or the one its file was made under
/// before a move or copy (`backup::earlier_library_ids`). Unknown on either side (a plain library that never needed
/// an id): it can't be told apart, so it counts as the same.
#[must_use]
pub fn same_library(id: Option<&str>, folder: &Path) -> bool {
    let Some(id) = id else { return true };
    let own = crate::backup::read_library_id(folder).ok().flatten();
    let earlier = crate::backup::earlier_library_ids(folder);
    if own.is_none() && earlier.is_empty() {
        return true;
    }
    own.as_deref() == Some(id) || earlier.iter().any(|e| e == id)
}
