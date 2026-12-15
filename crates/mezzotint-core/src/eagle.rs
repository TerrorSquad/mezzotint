//! An Eagle library picked for Import (M48 decision 4): a folder named `*.library` holding `metadata.json` and
//! `images/`, picked itself or as a direct child of the picked folder. Each Eagle folder becomes a gallery ("Parent /
//! Child" for a nested one), the items in no folder one named after the library; an item in several folders goes to
//! its first listed one only, a deleted item nowhere. Read only, never a link followed, every file capped; the
//! parsing is `sidecars.rs`'s. An Eagle plan is Copy only: moving its files would leave Eagle pointing at nothing.

use crate::carried::read_capped;
use crate::import::{PlannedGallery, max_files, mime_of};
use crate::sidecars::{
    EagleFolder, EagleItem, MAX_EAGLE_LIBRARY, MAX_SIDECAR, PictureCarried, read_eagle_folders, read_eagle_item,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};

const SUFFIX: &str = ".library";

/// Whether `dir` (not a link) is an Eagle library: named `*.library`, with a `metadata.json` file and an `images`
/// folder.
fn is_library(dir: &Path) -> bool {
    let named = dir
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.len() > SUFFIX.len() && n.ends_with(SUFFIX));
    let kind = |p: &Path| std::fs::symlink_metadata(p).map(|m| m.file_type()).ok();
    named
        && kind(dir).is_some_and(|t| t.is_dir())
        && kind(&dir.join("metadata.json")).is_some_and(|t| t.is_file())
        && kind(&dir.join("images")).is_some_and(|t| t.is_dir())
}

/// The Eagle libraries `dir` stands for: itself when it is one, else its direct children that are, sorted. Empty
/// when there are none (an ordinary folder).
pub fn libraries_in(dir: &Path) -> io::Result<Vec<PathBuf>> {
    if is_library(dir) {
        return Ok(vec![dir.to_path_buf()]);
    }
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        if e.file_type()?.is_dir() && is_library(&e.path()) {
            out.push(e.path());
        }
    }
    out.sort();
    Ok(out)
}

/// One gallery being gathered: its items and what they leave out.
#[derive(Default)]
struct Gathering {
    items: Vec<(EagleItem, PathBuf, u64)>,
    skipped: usize,
    annotated: usize,
}

/// The galleries `lib` would make, in the order of its folders (depth first) and then the items in no folder; each
/// gallery's files in `btime`, then `id`, order. Deleted items and files that aren't pictures are counted as
/// skipped, item files that won't read as unread, annotations as notes left out.
pub fn plan(lib: &Path, claimed: &BTreeSet<String>) -> io::Result<Vec<PlannedGallery>> {
    let folders = read_capped(&lib.join("metadata.json"), MAX_EAGLE_LIBRARY)?
        .as_deref()
        .and_then(read_eagle_folders)
        .ok_or_else(|| io::Error::other("that Eagle library's list of folders can't be read"))?;
    let place: HashMap<&str, usize> = folders.iter().enumerate().map(|(i, f)| (f.id.as_str(), i)).collect();
    // one slot per folder, then the items in none
    let unfiled = folders.len();
    let mut slots: BTreeMap<usize, Gathering> = BTreeMap::new();
    let mut unread = 0;
    let mut seen = 0;
    let mut entries: Vec<_> = std::fs::read_dir(lib.join("images"))?.collect::<Result<_, _>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        seen += 1;
        if seen > max_files() {
            return Err(io::Error::other("that folder holds more than 100,000 files"));
        }
        // the entry itself: a linked item folder is never followed
        if !e.file_type()?.is_dir() || Path::new(&e.file_name()).extension().is_none_or(|x| x != "info") {
            continue;
        }
        let dir = e.path();
        let Some(item) = read_capped(&dir.join("metadata.json"), MAX_SIDECAR)
            .ok()
            .flatten()
            .as_deref()
            .and_then(read_eagle_item)
        else {
            unread += 1;
            continue;
        };
        let slot = item
            .folders
            .iter()
            .find_map(|f| place.get(f.as_str()).copied())
            .unwrap_or(unfiled);
        let g = slots.entry(slot).or_default();
        if item.deleted {
            g.skipped += 1;
            continue;
        }
        // `file` is one plain name (`read_eagle_item` refuses `/` and `..`): it stays in the item's folder
        let file = dir.join(&item.file);
        let Ok(meta) = std::fs::symlink_metadata(&file) else {
            g.skipped += 1;
            continue;
        };
        if !meta.file_type().is_file() || mime_of(&item.file, claimed).is_none() {
            g.skipped += 1;
            continue;
        }
        if item.annotated {
            g.annotated += 1;
        }
        g.items.push((item, file, meta.len()));
    }
    let library_title = lib
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(SUFFIX))
        .map_or_else(|| "Eagle".to_string(), crate::organise::clean_title);
    let mut out: Vec<PlannedGallery> = Vec::new();
    let mut left = 0;
    for (slot, mut g) in slots {
        if g.items.is_empty() {
            left += g.skipped;
            continue;
        }
        g.items.sort_by(|a, b| (a.0.added, &a.0.id).cmp(&(b.0.added, &b.0.id)));
        let folder: Option<&EagleFolder> = folders.get(slot);
        let mut planned = PlannedGallery {
            source: lib.to_path_buf(),
            title: folder.map_or_else(|| library_title.clone(), |f| f.title.clone()),
            pictures: g.items.len(),
            bytes: g.items.iter().map(|i| i.2).sum(),
            skipped: g.skipped,
            copy_only: true,
            notes_left_out: g.annotated,
            ..PlannedGallery::default()
        };
        planned.carried.note = folder.and_then(|f| f.note.clone());
        for (item, file, _) in &g.items {
            let carried = PictureCarried {
                tags: item.tags.clone(),
                rating: item.rating,
                starred: false,
                source: item.source.clone(),
            };
            if !carried.is_empty() {
                planned.pictures_carried.insert(file.clone(), carried);
            }
        }
        planned.files = Some(g.items.into_iter().map(|i| i.1).collect());
        out.push(planned);
    }
    // what no planned gallery holds (a folder of only deleted items, the unread item files) is still counted
    if let Some(first) = out.first_mut() {
        first.skipped += left;
        first.sidecars_unread += unread;
    }
    Ok(out)
}
