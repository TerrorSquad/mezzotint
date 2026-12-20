//! The organising files of a gallery folder Mezzotint writes (ADR 0014): `tags.json`, `picture-tags.json`,
//! `note.txt`, `cover.json`, `order.json` and `gallery.json`'s `title`, the tag cleaning rules, and the `apply` arms of
//! their `Edit` variants. Every write is a read-modify-write under the index lock (unknown keys kept, a file that
//! won't open or isn't the shape expected is an error, never a default), one write per gallery file per edit, then
//! the gallery's rows are read again. Nothing is deleted: an empty note is an empty `note.txt`, a cleared cover `{}`.

use crate::edits::{Applied, Edit, by_gallery, stop};
use crate::index::Index;
use crate::key::Key;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::stored::{read_stored, write_stored};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Characters in a tag, after cleaning.
pub const MAX_TAG: usize = 64;
/// Tags on one gallery or picture.
pub const MAX_TAGS: usize = 200;
/// Characters in a note.
pub const MAX_NOTE: usize = 20_000;
/// Characters in a title.
pub const MAX_TITLE: usize = 200;

/// Trimmed, inner whitespace runs as one space, Unicode lower case (`str::to_lowercase`), control and format
/// characters (zero-width, bidi marks, BOM) and commas removed, NFC, cut to `MAX_TAG` characters on a char boundary;
/// None when nothing is left.
#[must_use]
pub fn clean_tag(raw: &str) -> Option<String> {
    use unicode_normalization::UnicodeNormalization;
    use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};
    let kept: String = raw
        .to_lowercase()
        .chars()
        .filter(|c| *c != ',' && !c.is_control() && c.general_category() != GeneralCategory::Format)
        .nfc()
        .collect();
    let one_space = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = one_space.chars().take(MAX_TAG).collect();
    // a cut can end on the space between two words
    let cut = cut.trim_end();
    (!cut.is_empty()).then(|| cut.to_string())
}

/// Cleaned, deduplicated, first occurrence's position kept, at most `MAX_TAGS`.
pub fn clean_tags<'a>(raw: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen = HashSet::new();
    raw.into_iter()
        .filter_map(clean_tag)
        .filter(|t| seen.insert(t.clone()))
        .take(MAX_TAGS)
        .collect()
}

/// `cats, red car` → `["cats", "red car"]`: what the tag field's text means.
#[must_use]
pub fn split_tags(text: &str) -> Vec<String> {
    clean_tags(text.split([',', '\n']))
}

/// Trimmed, control characters removed, at most `MAX_TITLE` characters.
pub(crate) fn clean_title(raw: &str) -> String {
    let kept: String = raw.chars().filter(|c| !c.is_control()).collect();
    kept.trim()
        .chars()
        .take(MAX_TITLE)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// LF line ends, at most `MAX_NOTE` characters; true when it was cut (the window says so).
#[must_use]
pub fn clean_note(raw: &str) -> (String, bool) {
    let lf = raw.replace("\r\n", "\n").replace('\r', "\n");
    let cut = lf.chars().count() > MAX_NOTE;
    (lf.chars().take(MAX_NOTE).collect(), cut)
}

fn not_shaped(path: &Path) -> LibraryError {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("{name} isn't in the shape expected"),
    )
    .into()
}

/// A JSON file Mezzotint rewrites: None when missing. One that won't open, isn't JSON or isn't the shape `shaped`
/// wants is an error, so it is never overwritten with a default.
pub(crate) fn read_json(
    path: &Path,
    key: Option<&Key>,
    shaped: fn(&Value) -> bool,
) -> Result<Option<Value>, LibraryError> {
    match read_stored(path, key) {
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) if shaped(&v) => Ok(Some(v)),
            _ => Err(not_shaped(path)),
        },
        Err(e) if e.not_found() => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn read_object(path: &Path, key: Option<&Key>) -> Result<Map<String, Value>, LibraryError> {
    Ok(match read_json(path, key, Value::is_object)? {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    })
}

pub(crate) fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(String::from))
        .collect()
}

pub(crate) fn read_strings(path: &Path, key: Option<&Key>) -> Result<Vec<String>, LibraryError> {
    Ok(strings(read_json(path, key, Value::is_array)?.as_ref()))
}

/// `current` with `moving` (those in it, once each, in the order given) taken out and put back just before `before`,
/// else just after `after`, else last; the rest keep their order.
#[must_use]
pub fn move_within(current: &[String], moving: &[String], before: Option<&str>, after: Option<&str>) -> Vec<String> {
    let there: HashSet<&String> = current.iter().collect();
    let mut taken = HashSet::new();
    let moving: Vec<String> = moving
        .iter()
        .filter(|f| there.contains(f) && taken.insert(*f))
        .cloned()
        .collect();
    let mut rest: Vec<String> = current.iter().filter(|f| !taken.contains(f)).cloned().collect();
    let at = before
        .and_then(|b| rest.iter().position(|f| f == b))
        .or_else(|| after.and_then(|a| rest.iter().position(|f| f == a)).map(|i| i + 1))
        .unwrap_or(rest.len());
    rest.splice(at..at, moving);
    rest
}

#[cfg(test)]
thread_local! {
    /// JSON writes, so a test can see a batch is one per gallery file.
    static WRITES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub(crate) fn write_json(path: &Path, v: &impl serde::Serialize, key: Option<&Key>) -> Result<(), LibraryError> {
    let json = serde_json::to_vec(v).expect("JSON values always serialize");
    #[cfg(test)]
    WRITES.with(|w| w.set(w.get() + 1));
    Ok(write_stored(path, &json, key)?)
}

/// `note.txt` as written (not trimmed), "" when there is none. One that isn't UTF-8 is an error: an undo couldn't
/// put its bytes back, so it is never replaced.
pub(crate) fn read_note_raw(path: &Path, key: Option<&Key>) -> Result<String, LibraryError> {
    match read_stored(path, key) {
        Ok(b) => String::from_utf8(b).map_err(|_| not_shaped(path)),
        Err(e) if e.not_found() => Ok(String::new()),
        Err(e) => Err(e.into()),
    }
}

/// What one gallery's write did: items done and their undo items.
type Wrote<U> = (usize, Vec<U>);

impl OpenLibrary {
    /// Every tag with how many galleries and pictures shown (`shown`) carry it, most used first, then by name: the
    /// suggestions. From
    /// the index as last synced, in memory only.
    pub fn all_tags(&self) -> Result<Vec<(String, usize)>, LibraryError> {
        self.index().tags(self.view())
    }

    /// Every tagged picture's tags by (gallery, file), from the index as last synced: the grids' tag lines. `gallery`:
    /// only that gallery's pictures.
    pub fn tagged_pictures(
        &self,
        gallery: Option<&str>,
    ) -> Result<HashMap<(String, String), Vec<String>>, LibraryError> {
        self.index().tagged_pictures(self.view(), gallery)
    }

    /// `picture-tags.json` of a gallery: file → tags (entries for files not there are kept on disk, left out here).
    pub fn picture_tags(&self, gallery: &str) -> Result<HashMap<String, Vec<String>>, LibraryError> {
        if !crate::gallery::gallery_name(gallery) {
            return Err(LibraryError::BadName("gallery".into()));
        }
        let dir = self.paths().images_dir.join(gallery);
        let map = read_object(&dir.join("picture-tags.json"), self.key())?;
        Ok(map
            .iter()
            .filter(|(f, _)| crate::gallery::picture_name(f) && dir.join(f).is_file())
            .map(|(f, t)| (f.clone(), strings(Some(t))))
            .filter(|(_, t)| !t.is_empty())
            .collect())
    }

    /// The gallery has an `order.json` naming at least one picture (a custom Gallery order).
    pub fn has_order(&self, gallery: &str) -> Result<bool, LibraryError> {
        let path = self.paths().images_dir.join(gallery).join("order.json");
        Ok(path.is_file() && !read_strings(&path, self.key())?.is_empty())
    }

    /// A gallery's whole order with `front` first and every other picture (hidden ones too) after, in the order they
    /// have now: what a drag in a grid that shows only some pictures sends as `Edit::Order`.
    pub fn order_with(&self, gallery: &str, front: &[String]) -> Result<Vec<String>, LibraryError> {
        if !crate::gallery::gallery_name(gallery) {
            return Err(LibraryError::BadName("gallery".into()));
        }
        let current: Vec<String> = {
            let mut index = self.index();
            index.sync_gallery(self.paths(), self.key(), gallery)?;
            index.pictures(gallery)?.into_iter().map(|p| p.file).collect()
        };
        let there: HashSet<&String> = current.iter().collect();
        let mut placed = HashSet::new();
        let mut order: Vec<String> = front
            .iter()
            .filter(|f| there.contains(f) && placed.insert(*f))
            .cloned()
            .collect();
        order.extend(current.iter().filter(|f| !placed.contains(f)).cloned());
        Ok(order)
    }

    /// A gallery's whole order (hidden pictures too) with `moving` taken out and put back just before `before`, else
    /// just after `after`, else last: what a drag sends as `Edit::Order`. Every other picture keeps its place, so a
    /// drag in a searched grid moves the dragged pictures among the shown ones and nothing it doesn't show.
    pub fn order_moving(
        &self,
        gallery: &str,
        moving: &[String],
        before: Option<&str>,
        after: Option<&str>,
    ) -> Result<Vec<String>, LibraryError> {
        let current = self.order_with(gallery, &[])?;
        Ok(move_within(&current, moving, before, after))
    }

    /// The edit renaming tag `from` to `to` on every gallery and picture that has it (where both were there, one is
    /// kept), as one `Batch` so it undoes as one. Nothing to rename: an empty batch.
    pub fn rename_tag_edit(&self, from: &str, to: &str) -> Result<Edit, LibraryError> {
        match clean_tag(to) {
            Some(to) => self.retag_edit(from, Some(&to)),
            None => Ok(Edit::Batch(Vec::new())),
        }
    }

    /// The edit taking tag `tag` off every gallery and picture that has it, as `rename_tag_edit`.
    pub fn delete_tag_edit(&self, tag: &str) -> Result<Edit, LibraryError> {
        self.retag_edit(tag, None)
    }

    /// Tag `from` becomes `to`, or goes; in its tag group too, so a renamed tag keeps its colour (one whose new name is
    /// in a group already keeps that group's).
    fn retag_edit(&self, from: &str, to: Option<&str>) -> Result<Edit, LibraryError> {
        let Some(from) = clean_tag(from) else {
            return Ok(Edit::Batch(Vec::new()));
        };
        let renamed = |tags: &[String]| -> Option<Vec<String>> {
            tags.contains(&from).then(|| {
                clean_tags(
                    tags.iter()
                        .filter_map(|t| if *t == from { to } else { Some(t.as_str()) }),
                )
            })
        };
        let (mut galleries, mut pictures) = (Vec::new(), Vec::new());
        let mut names = crate::gallery::gallery_names(self.paths());
        names.sort();
        for g in names {
            let dir = self.paths().images_dir.join(&g);
            if let Some(t) = renamed(&read_strings(&dir.join("tags.json"), self.key())?) {
                galleries.push((g.clone(), t));
            }
            let mut files: Vec<(String, Vec<String>)> = self.picture_tags(&g)?.into_iter().collect();
            files.sort();
            pictures.extend(
                files
                    .into_iter()
                    .filter_map(|(f, t)| Some((g.clone(), f, renamed(&t)?))),
            );
        }
        let mut parts = Vec::new();
        if to != Some(from.as_str()) {
            if !galleries.is_empty() {
                parts.push(Edit::Tags(galleries));
            }
            if !pictures.is_empty() {
                parts.push(Edit::PictureTags(pictures));
            }
            let mut groups = self.tag_groups()?;
            if groups.iter().any(|g| g.tags.contains(&from)) {
                let grouped = to.is_some_and(|to| groups.iter().any(|g| g.tags.iter().any(|t| t == to)));
                for g in &mut groups {
                    match to.filter(|_| !grouped) {
                        Some(to) => g
                            .tags
                            .iter_mut()
                            .filter(|t| **t == from)
                            .for_each(|t| *t = to.to_string()),
                        None => g.tags.retain(|t| *t != from),
                    }
                }
                parts.push(Edit::TagGroups(groups));
            }
        }
        Ok(Edit::Batch(parts))
    }

    /// Adds cleaned tags to a gallery's `tags.json` (a union, order kept, under the index lock): the engine's writer
    /// for Save the source's tags. The tags already there stay first and none goes (`MAX_TAGS` cuts the added ones
    /// first); entries that aren't strings are kept, the file is sealed with a key as every write is. How many were
    /// new; 0, with nothing written, when none was or the gallery isn't there.
    pub fn add_tags(&self, gallery: &str, tags: &[String]) -> Result<usize, LibraryError> {
        let adding = clean_tags(tags.iter().map(String::as_str));
        if adding.is_empty() {
            return Ok(0);
        }
        let key = self.key();
        let ((added, _), stopped) = self.per_gallery([(gallery.to_string(), ())], |_, dir, _, ()| {
            let path = dir.join("tags.json");
            let raw = read_json(&path, key, Value::is_array)?;
            let had = clean_tags(strings(raw.as_ref()).iter().map(String::as_str));
            let merged = clean_tags(had.iter().chain(&adding).map(String::as_str));
            let new = merged.len() - had.len();
            if new > 0 {
                put_tags(&path, key, raw.as_ref(), merged)?;
            }
            Ok((new, Vec::<()>::new()))
        })?;
        stopped.map_or(Ok(added), Err)
    }

    /// Runs `write` for each gallery under the index lock, then reads its rows again. A gallery that isn't there is
    /// skipped; any other error stops the batch (an error when nothing was done yet).
    fn per_gallery<T, U>(
        &self,
        groups: impl IntoIterator<Item = (String, T)>,
        mut write: impl FnMut(&mut Index, &Path, &str, T) -> Result<Wrote<U>, LibraryError>,
    ) -> Result<(Wrote<U>, Option<LibraryError>), LibraryError> {
        let (mut done, mut undo, mut stopped) = (0, Vec::new(), None);
        for (gallery, item) in groups {
            let mut index = self.index();
            let dir = self.paths().images_dir.join(&gallery);
            if !dir.is_dir() {
                continue;
            }
            match write(&mut index, &dir, &gallery, item) {
                Ok((n, u)) => {
                    done += n;
                    undo.extend(u);
                }
                Err(e) => {
                    stopped = Some(stop(e, done)?);
                    break;
                }
            }
            if let Err(e) = index.sync_gallery(self.paths(), self.key(), &gallery) {
                stopped = Some(stop(e, done)?);
                break;
            }
        }
        Ok(((done, undo), stopped))
    }

    /// The `apply` arm of the organising variants.
    #[allow(clippy::too_many_lines)] // one arm per file, read as a table
    pub(crate) fn apply_organise(&self, edit: &Edit) -> Result<Applied, LibraryError> {
        let key = self.key();
        let ((done, undo), stopped) = match edit {
            Edit::Tags(items) => {
                // the last list given for a gallery wins
                let groups = by_gallery(items.iter().map(|(g, t)| (g, t)));
                let groups = groups
                    .into_iter()
                    .filter_map(|(g, mut t)| Some((g.to_string(), t.pop()?)));
                let ((done, undo), stopped) = self.per_gallery(groups, |_, dir, g, tags| {
                    let path = dir.join("tags.json");
                    let raw = read_json(&path, key, Value::is_array)?;
                    let old = strings(raw.as_ref());
                    let new = clean_tags(tags.iter().map(String::as_str));
                    // the same tags again change nothing: no write, and no undo step that would undo nothing
                    if new == old {
                        return Ok((0, Vec::new()));
                    }
                    // ponytail: entries that aren't strings (another tool's) are kept, at the end; Edit::Tags holds
                    // strings only, so an undo can't put them back where they were
                    put_tags(&path, key, raw.as_ref(), new)?;
                    Ok((1, vec![(g.to_string(), old)]))
                })?;
                ((done, Edit::Tags(undo)), stopped)
            }
            Edit::PictureTags(items) => {
                let groups = by_gallery(items.iter().map(|(g, f, t)| (g, (f, t))));
                let groups = groups.into_iter().map(|(g, v)| (g.to_string(), v));
                let ((done, undo), stopped) = self.per_gallery(groups, |_, dir, g, changes| {
                    let path = dir.join("picture-tags.json");
                    let mut map = read_object(&path, key)?;
                    let mut undo = Vec::new();
                    let mut seen = HashSet::new();
                    for (file, tags) in changes {
                        if !dir.join(file).is_file() {
                            continue;
                        }
                        // the first time a file is named, what it had: the undo puts that back
                        if seen.insert(file.clone()) {
                            undo.push((g.to_string(), file.clone(), strings(map.get(file.as_str()))));
                        }
                        let tags = clean_tags(tags.iter().map(String::as_str));
                        if tags.is_empty() {
                            map.shift_remove(file.as_str());
                        } else {
                            map.insert(file.clone(), tags.into());
                        }
                    }
                    if !undo.is_empty() {
                        map.sort_keys();
                        write_json(&path, &map, key)?;
                    }
                    Ok((undo.len(), undo))
                })?;
                ((done, Edit::PictureTags(undo)), stopped)
            }
            Edit::Note(gallery, text) => {
                let r = self.per_gallery([(gallery.clone(), text)], |_, dir, g, text| {
                    let path = dir.join("note.txt");
                    let old = read_note_raw(&path, key)?;
                    write_stored(&path, clean_note(text).0.as_bytes(), key)?;
                    Ok((1, vec![Edit::Note(g.to_string(), old)]))
                })?;
                one(r)
            }
            Edit::Cover(gallery, file) => {
                let r = self.per_gallery([(gallery.clone(), file)], |_, dir, g, file| {
                    if let Some(f) = file
                        && !dir.join(f).is_file()
                    {
                        return Err(LibraryError::BadName("picture".into()));
                    }
                    let path = dir.join("cover.json");
                    let mut cover = read_object(&path, key)?;
                    // a pin on a picture that's gone means no pin: the undo of it is no pin
                    let old = cover
                        .get("file")
                        .and_then(Value::as_str)
                        .filter(|f| crate::gallery::picture_name(f) && dir.join(f).is_file())
                        .map(String::from);
                    match file {
                        Some(f) => cover.insert("file".into(), f.clone().into()),
                        None => cover.shift_remove("file"),
                    };
                    write_json(&path, &cover, key)?;
                    Ok((1, vec![Edit::Cover(g.to_string(), old)]))
                })?;
                one(r)
            }
            Edit::Order(gallery, files) => {
                let r = self.per_gallery([(gallery.clone(), files)], |_, dir, g, files| {
                    let path = dir.join("order.json");
                    // the file as it was (a partial one, none as `[]`: no place for anyone), so the undo puts back
                    // exactly what later downloads sort against
                    let old: Vec<String> = read_strings(&path, key)?
                        .into_iter()
                        .filter(|f| crate::gallery::picture_name(f))
                        .collect();
                    let mut placed = HashSet::new();
                    let order: Vec<&String> = files.iter().filter(|f| placed.insert(*f)).collect();
                    write_json(&path, &order, key)?;
                    Ok((1, vec![Edit::Order(g.to_string(), old)]))
                })?;
                one(r)
            }
            Edit::Title(gallery, title) => {
                let r = self.per_gallery([(gallery.clone(), title)], |_, dir, g, title| {
                    let title = clean_title(title);
                    if title.is_empty() {
                        // the window asks for one instead
                        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "the title is empty").into());
                    }
                    // the engine rewrites gallery.json while it downloads: one read-modify-write at a time
                    let _meta = crate::download::meta::meta_lock();
                    let path = dir.join("gallery.json");
                    let mut meta = read_object(&path, key)?;
                    // no title shows a name: the undo of a missing one is the name shown, never a made-up folder id
                    let old = crate::gallery::shown_title(&Value::Object(meta.clone()), g, key.is_some());
                    // the same title again changes nothing: no write, and no undo step that would undo nothing
                    if old == title {
                        return Ok((0, Vec::new()));
                    }
                    meta.insert("title".into(), title.into());
                    // the engine's layout: JSON.stringify(meta, null, 2)
                    let json = serde_json::to_string_pretty(&meta).expect("JSON values always serialize");
                    write_stored(&path, json.as_bytes(), key)?;
                    Ok((1, vec![Edit::Title(g.to_string(), old)]))
                })?;
                one(r)
            }
            _ => unreachable!("apply sends only the organising variants here"),
        };
        Ok(Applied {
            undo,
            done,
            skipped: edit.len().saturating_sub(done),
            already: 0,
            stopped,
        })
    }
}

/// `tags.json` written as `tags` (cleaned already), then the entries of `raw` that aren't strings (another tool's).
fn put_tags(path: &Path, key: Option<&Key>, raw: Option<&Value>, tags: Vec<String>) -> Result<(), LibraryError> {
    let mut list: Vec<Value> = tags.into_iter().map(Value::from).collect();
    list.extend(
        raw.iter()
            .flat_map(|v| v.as_array().into_iter().flatten())
            .filter(|v| !v.is_string())
            .cloned(),
    );
    write_json(path, &list, key)
}

/// A one-gallery edit's result: its undo, or an empty edit when nothing was done (the gallery isn't there).
fn one(((done, mut undo), stopped): (Wrote<Edit>, Option<LibraryError>)) -> ((usize, Edit), Option<LibraryError>) {
    ((done, undo.pop().unwrap_or(Edit::Batch(Vec::new()))), stopped)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::{MAX_TAG, WRITES, clean_tag, clean_tags, split_tags};
    use crate::edits::Edit;
    use crate::library::OpenLibrary;
    use std::time::{Duration, SystemTime};

    #[test]
    fn one_write_per_gallery() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let dir = data.join("images/big");
        std::fs::create_dir_all(&dir).unwrap();
        let files: Vec<String> = (0..300).map(|i| format!("{i:012x}.png")).collect();
        for f in &files {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let path = dir.join("picture-tags.json");
        std::fs::write(&path, b"{}").unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::open(&path).unwrap().set_modified(long_ago).unwrap();
        let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
        lib.sync().unwrap();

        WRITES.with(|w| w.set(0));
        let edit = Edit::PictureTags(
            files
                .iter()
                .map(|f| ("big".to_string(), f.clone(), vec!["cats".to_string()]))
                .collect(),
        );
        let a = lib.apply(&edit, 0).unwrap();
        assert_eq!((a.done, a.skipped), (300, 0));
        assert_eq!(WRITES.with(std::cell::Cell::get), 1, "one write for the whole batch");
        assert!(std::fs::metadata(&path).unwrap().modified().unwrap() > long_ago);
        assert_eq!(lib.picture_tags("big").unwrap().len(), 300);
        lib.apply(&a.undo, 0).unwrap();
        assert_eq!(WRITES.with(std::cell::Cell::get), 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
    }

    #[test]
    fn clean_tag_table() {
        assert_eq!(clean_tag("  Red   Car ").as_deref(), Some("red car"));
        assert_eq!(clean_tag("ÄRGER").as_deref(), Some("ärger"));
        assert_eq!(clean_tag("a,b").as_deref(), Some("ab"));
        assert_eq!(clean_tag("a\tb\u{7}c").as_deref(), Some("abc"));
        assert_eq!(clean_tag("   "), None);
        assert_eq!(clean_tag(",\u{7}"), None);
        // 63 letters and a 4-byte emoji make 64 characters; one more letter is cut
        let edge = format!("{}😀x", "a".repeat(63));
        assert_eq!(edge.chars().count(), 65);
        let cut = clean_tag(&edge).unwrap();
        assert_eq!(cut.chars().count(), MAX_TAG);
        assert!(cut.ends_with('😀'));
        // a cut landing on a space doesn't keep it
        assert_eq!(clean_tag(&format!("{} b", "a".repeat(63))).unwrap(), "a".repeat(63));
    }

    #[test]
    fn clean_tag_format_and_nfc() {
        // zero-width space, a bidi mark and a BOM go; a decomposed é is composed
        assert_eq!(clean_tag("ca\u{200b}t\u{202e}s\u{feff}").as_deref(), Some("cats"));
        assert_eq!(clean_tag("cafe\u{301}").as_deref(), Some("caf\u{e9}"));
        assert_eq!(clean_tag("\u{200d}"), None);
    }

    #[test]
    fn note_cut_is_reported() {
        assert_eq!(super::clean_note("a\r\nb"), ("a\nb".to_string(), false));
        let (text, cut) = super::clean_note(&"x".repeat(super::MAX_NOTE + 1));
        assert!(cut);
        assert_eq!(text.chars().count(), super::MAX_NOTE);
        assert!(!super::clean_note(&"x".repeat(super::MAX_NOTE)).1);
    }

    #[test]
    fn title_and_engine_both_survive() {
        use crate::download::meta::{MetaUpdate, read_meta, update_meta};
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        std::fs::create_dir_all(data.join("images/g")).unwrap();
        std::fs::write(data.join("images/g/aaaaaaaaaaaa.png"), b"x").unwrap();
        let lib = std::sync::Arc::new(OpenLibrary::open(data, &|_| None, None).unwrap());
        lib.sync().unwrap();
        let engine = {
            let lib = lib.clone();
            std::thread::spawn(move || {
                for i in 0..60 {
                    let mut f = serde_json::Map::new();
                    f.insert("file".into(), format!("{i:012x}.png").into());
                    let u = MetaUpdate {
                        files: vec![f],
                        ..MetaUpdate::default()
                    };
                    update_meta(lib.paths(), None, "g", u).unwrap();
                }
            })
        };
        for i in 0..60 {
            lib.apply(&Edit::Title("g".into(), format!("Title {i}")), 0).unwrap();
        }
        engine.join().unwrap();
        let meta = read_meta(lib.paths(), None, "g").unwrap();
        assert_eq!(meta.files.len(), 60, "every record the engine wrote");
        assert_eq!(meta.title.as_deref(), Some("Title 59"));
    }

    #[test]
    fn split_tags_table() {
        assert_eq!(split_tags("cats, red car"), ["cats", "red car"]);
        assert_eq!(split_tags("a\nb,,\n ,c"), ["a", "b", "c"]);
        assert_eq!(split_tags("Cats, cats ,CATS"), ["cats"]);
        assert_eq!(split_tags(" , \n"), Vec::<String>::new());
        assert_eq!(clean_tags((0..300).map(|_| "x")).len(), 1);
        let many: Vec<String> = (0..300).map(|i| i.to_string()).collect();
        assert_eq!(clean_tags(many.iter().map(String::as_str)).len(), super::MAX_TAGS);
    }
}
