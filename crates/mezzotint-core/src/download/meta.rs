//! `gallery.json`, read and written. Entries stay ordered JSON maps, so keys Mezzotint doesn't know
//! (`was`, anything newer) survive where they are; snapshots hold the bytes written.

use crate::key::Key;
use crate::paths::{Library, LibraryError};
use crate::stored::{read_stored_json, write_stored};
use serde_json::{Map, Value};
use std::sync::Mutex;

/// One read-modify-write of a `gallery.json` at a time, in every gallery: two at once
/// in one file would lose one's change.
// ponytail: one lock for the whole library; per-gallery locks if many downloads ever queue on it
static LOCK: Mutex<()> = Mutex::new(());

/// The `gallery.json` lock, for a read-modify-write outside the engine (a title, a merge's or split's records). Lock
/// order: the index lock first, then this one (`update_meta` never takes the index lock).
pub(crate) fn meta_lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GalleryMeta {
    /// The gallery's name as people see it; only an encrypted library's galleries have one (their folder is an id).
    pub title: Option<String>,
    pub sources: Vec<Map<String, Value>>,
    pub files: Vec<Map<String, Value>>,
}

/// What is known about one stored picture, as the download records it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileRecord {
    pub file: String,
    pub offset: u64,
    pub via: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bytes: Option<u64>,
    /// The address it was downloaded from.
    pub src: Option<String>,
    /// The gallery page that listed it.
    pub page: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MetaUpdate {
    pub title: Option<String>,
    /// The title only when the gallery has none (a run's end: a new gallery whose first picture's write was lost).
    pub fill_title: Option<String>,
    pub source: Option<Map<String, Value>>,
    pub files: Vec<Map<String, Value>>,
    /// The files given were recognised again on the site's pages: their offset, via and page now win (a `page` of
    /// null drops the one recorded).
    pub renumber: bool,
}

fn objects(v: Option<&Value>) -> Vec<Map<String, Value>> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| e.as_object().cloned())
        .collect()
}

/// A gallery's meta: a missing file, bad JSON or a non-object is an empty meta; `title` only when it's a non-empty
/// string; other top-level keys are dropped. A sealed file that won't open is an error.
pub fn read_meta(lib: &Library, key: Option<&Key>, gallery: &str) -> Result<GalleryMeta, LibraryError> {
    let v: Value = read_stored_json(&lib.images_dir.join(gallery).join("gallery.json"), key, Value::Null)?;
    Ok(GalleryMeta {
        title: v
            .get("title")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .map(String::from),
        sources: objects(v.get("sources")),
        files: objects(v.get("files")),
    })
}

/// A source entry in `recordGallery`'s key order. `stated` is written even when null, so every entry has the same keys.
#[must_use]
pub fn source_entry(
    url: &str,
    selector: Option<&str>,
    scraped_at: &str,
    saved: u64,
    stated: Option<u64>,
) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("url".into(), url.into());
    m.insert("selector".into(), selector.map_or(Value::Null, Value::from));
    m.insert("scrapedAt".into(), scraped_at.into());
    m.insert("saved".into(), saved.into());
    m.insert("stated".into(), stated.map_or(Value::Null, Value::from));
    m
}

/// A file entry in its fixed key order; `src` and `page` only when known.
#[must_use]
pub fn file_entry(f: &FileRecord) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("file".into(), f.file.clone().into());
    m.insert("offset".into(), f.offset.into());
    m.insert("via".into(), f.via.clone().into());
    m.insert("width".into(), f.width.map_or(Value::Null, Value::from));
    m.insert("height".into(), f.height.map_or(Value::Null, Value::from));
    m.insert("bytes".into(), f.bytes.map_or(Value::Null, Value::from));
    if let Some(src) = &f.src {
        m.insert("src".into(), src.clone().into());
    }
    if let Some(page) = &f.page {
        m.insert("page".into(), page.clone().into());
    }
    m
}

/// JavaScript's truthiness (a non-empty string, a non-zero number, true, an array or object), for whether an
/// entry has a `src` a merge may fill in.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `JSON.stringify(meta, null, 2)`: 2-space indent, no trailing newline. `title_last`: a title set on a meta that
/// had none lands after `files`, where JavaScript adds a new key.
fn to_json(m: &GalleryMeta, title_last: bool) -> String {
    let mut out = Map::new();
    let title = m.title.clone().map(Value::from);
    if !title_last && let Some(t) = &title {
        out.insert("title".into(), t.clone());
    }
    out.insert("sources".into(), m.sources.iter().cloned().map(Value::Object).collect());
    out.insert("files".into(), m.files.iter().cloned().map(Value::Object).collect());
    if title_last && let Some(t) = title {
        out.insert("title".into(), t);
    }
    serde_json::to_string_pretty(&Value::Object(out)).expect("JSON values always serialize")
}

/// `writeGalleryMeta`'s text for a meta as read: `{ title?, sources, files }`.
#[must_use]
pub fn meta_json(m: &GalleryMeta) -> String {
    to_json(m, false)
}

/// `updateGalleryMeta`, line for line: the folder made through `mkdir_in_library`, one source per URL (the newest
/// moved last), files merged by name with the first record winning. `renumber` overwrites `offset`, `via` and
/// `page`; otherwise `src` and `page` only fill gaps.
pub fn update_meta(lib: &Library, key: Option<&Key>, gallery: &str, u: MetaUpdate) -> Result<(), LibraryError> {
    if !crate::gallery::gallery_name(gallery) {
        return Err(LibraryError::BadName(gallery.to_string()));
    }
    let _guard = meta_lock();
    let dir = lib.images_dir.join(gallery);
    lib.mkdir_in_library(&dir)?;
    let mut meta = read_meta(lib, key, gallery)?;
    let mut title_last = false;
    if let Some(t) = u
        .title
        .or(u.fill_title.filter(|_| meta.title.is_none()))
        .filter(|t| !t.is_empty())
    {
        title_last = meta.title.is_none();
        meta.title = Some(t);
    }
    if let Some(source) = u.source {
        let url = source.get("url").cloned();
        meta.sources.retain(|s| s.get("url") != url.as_ref());
        meta.sources.push(source);
    }
    // a rebuild's record of an address with no picture yet (ADR 0031) gives way to the picture saved from it
    let saved: std::collections::HashSet<&Value> = u
        .files
        .iter()
        .filter(|f| f.contains_key("file"))
        .filter_map(|f| f.get("src"))
        .collect();
    meta.files
        .retain(|f| f.contains_key("file") || f.get("src").is_none_or(|s| !saved.contains(s)));
    // by file name, the last entry winning; a name is keyed by its JSON so "1" and 1 differ
    let name = |f: &Map<String, Value>| f.get("file").map(Value::to_string);
    let mut known: std::collections::HashMap<Option<String>, usize> =
        meta.files.iter().enumerate().map(|(i, f)| (name(f), i)).collect();
    for f in u.files {
        let Some(&i) = known.get(&name(&f)) else {
            known.insert(name(&f), meta.files.len());
            meta.files.push(f);
            continue;
        };
        let had = &mut meta.files[i];
        if u.renumber {
            // Object.assign: a key set to undefined is dropped by JSON.stringify
            for k in ["offset", "via"] {
                match f.get(k) {
                    Some(v) => had.insert(k.into(), v.clone()),
                    None => had.shift_remove(k),
                };
            }
            if truthy(f.get("page")) {
                had.insert("page".into(), f["page"].clone());
            } else if f.get("page") == Some(&Value::Null) {
                // a picture a stopped-early check moved: the page it was on is no longer where it is
                had.shift_remove("page");
            }
        } else {
            for k in ["src", "page"] {
                if truthy(f.get(k)) && !truthy(had.get(k)) {
                    had.insert(k.into(), f[k].clone());
                }
            }
        }
    }
    Ok(write_stored(
        &dir.join("gallery.json"),
        to_json(&meta, title_last).as_bytes(),
        key,
    )?)
}
