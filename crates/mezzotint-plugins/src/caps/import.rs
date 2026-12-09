//! The source the owner picked for an importer, read only: its entries by names relative to the pick (never a path
//! above it), symlinks skipped and never followed, at most `MAX_ENTRIES`, `MAX_READ` per read. Nothing here writes,
//! moves or removes a source file, and no path is recorded anywhere.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::runtime::{Entry, Error};

/// The most entries a source lists.
pub const MAX_ENTRIES: usize = 10_000;
/// The most one read returns.
pub const MAX_READ: u64 = 128 << 20;
/// How deep a picked folder is walked.
const MAX_DEPTH: usize = 16;

/// A picked file or folder, listed once when picked.
#[derive(Debug)]
pub struct ImportSource {
    /// The folder names are relative to: the pick itself, or a picked file's folder.
    root: PathBuf,
    /// Each regular file by its relative name ('/' between parts), with its size.
    files: BTreeMap<String, u64>,
}

impl ImportSource {
    /// Lists `pick`: a file is one entry, a folder every regular file under it. Links are skipped, hidden files too.
    ///
    /// # Errors
    /// When the pick can't be read, or is itself a link.
    pub fn open(pick: &Path) -> std::io::Result<ImportSource> {
        let meta = std::fs::symlink_metadata(pick)?;
        let mut files = BTreeMap::new();
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::other("the picked source is a link"));
        }
        if meta.is_file() {
            let name = pick
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| std::io::Error::other("the picked file's name isn't text"))?;
            files.insert(name.to_owned(), meta.len());
            let root = pick.parent().unwrap_or(Path::new(".")).to_path_buf();
            return Ok(ImportSource { root, files });
        }
        walk(pick, "", 0, &mut files);
        Ok(ImportSource {
            root: pick.to_path_buf(),
            files,
        })
    }

    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        self.files
            .iter()
            .map(|(name, &size)| Entry {
                name: name.clone(),
                size,
            })
            .collect()
    }

    /// An entry's bytes, by its listed name only: a name that wasn't listed (`..`, an absolute path, a link) is
    /// refused, and so is one that became a link since.
    ///
    /// # Errors
    /// `Invalid` for a name not listed or a file that changed into something else, `TooLarge` over `MAX_READ`.
    pub fn read(&self, name: &str) -> Result<Vec<u8>, Error> {
        if !self.files.contains_key(name) {
            return Err(Error::Invalid);
        }
        let mut path = self.root.clone();
        // each part checked again: a folder swapped for a link since the listing is refused
        for part in name.split('/') {
            path.push(part);
            let meta = std::fs::symlink_metadata(&path).map_err(|_| Error::Invalid)?;
            if meta.file_type().is_symlink() {
                return Err(Error::Invalid);
            }
        }
        let file = std::fs::File::open(&path).map_err(|_| Error::Invalid)?;
        let meta = file.metadata().map_err(|_| Error::Invalid)?;
        if !meta.is_file() {
            return Err(Error::Invalid);
        }
        if meta.len() > MAX_READ {
            return Err(Error::TooLarge);
        }
        let mut out = Vec::new();
        file.take(MAX_READ + 1)
            .read_to_end(&mut out)
            .map_err(|_| Error::Invalid)?;
        if out.len() as u64 > MAX_READ {
            return Err(Error::TooLarge);
        }
        Ok(out)
    }
}

fn walk(dir: &Path, prefix: &str, depth: usize, files: &mut BTreeMap<String, u64>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        if files.len() >= MAX_ENTRIES {
            return;
        }
        let Some(name) = e.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        // `DirEntry::file_type` doesn't follow links
        let Ok(kind) = e.file_type() else { continue };
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if kind.is_file() {
            if let Ok(meta) = e.metadata() {
                files.insert(rel, meta.len());
            }
        } else if kind.is_dir() {
            walk(&e.path(), &rel, depth + 1, files);
        }
    }
}
