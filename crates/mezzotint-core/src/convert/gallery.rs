//! One gallery's conversion: built whole under `images/.converting/`, every file read back, then swapped in. The
//! original moves to `.converting/<name>.old` and is removed only after the journal records the gallery.
#![allow(clippy::case_sensitive_file_extension_comparisons)] // names as the library format writes them: lower case

use super::{CONVERTING, ConvertError, Ctx, Kind, make_dir, map_json, sync_dir, unreadable};
use crate::gallery::{gallery_name, picture_name};
use crate::key::ContentHasher;
use crate::sealed::Sealer;
use crate::stored::{each_plain, read_stored, write_stored};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const TRASH: &str = ".trash";
/// Where each gallery's picture renames are kept (sealed with the new key) until the commit, for Mezzotint's own
/// files that name pictures (a job's items).
pub(super) const NAMES_DIR: &str = "convert-names";
const ID_CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

pub(super) enum Swap {
    Swapped,
    Stopped,
}

/// The entries of a folder, by name, refusing a symbolic link (never followed, never removed).
fn entries(dir: &Path) -> Result<Vec<(String, PathBuf, bool)>, ConvertError> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let t = e.file_type()?;
        if t.is_symlink() {
            return Err(ConvertError::Symlink);
        }
        out.push((e.file_name().to_string_lossy().into_owned(), e.path(), t.is_dir()));
    }
    out.sort();
    Ok(out)
}

/// The galleries to convert, as paths under the galleries folder: every folder not starting with a dot, and every
/// folder in `.trash`. Loose files and other dot-folders there aren't the library's.
pub(super) fn list(images: &Path) -> Result<Vec<String>, ConvertError> {
    let mut out = Vec::new();
    if missing(images)? {
        return Ok(out); // no galleries folder yet
    }
    let top = entries(images)?;
    for (name, path, dir) in top {
        if name == TRASH && dir {
            for (t, _, d) in entries(&path)? {
                // a gallery the purge already took: `begin` finishes deleting it, it is never converted
                if d && !crate::trash::purging_name(&t) {
                    out.push(format!("{TRASH}/{t}"));
                }
            }
        } else if dir && !name.starts_with('.') {
            out.push(name);
        }
    }
    Ok(out)
}

/// What is at the top of the galleries folder (and in its trash) that the library format doesn't make: loose files,
/// and dot-folders other than the trash. A conversion would leave them as they are, so `begin` refuses instead.
pub(super) fn unknown(images: &Path) -> Result<Vec<String>, ConvertError> {
    let mut out = Vec::new();
    if missing(images)? {
        return Ok(out);
    }
    let top = entries(images)?;
    for (name, path, dir) in top {
        if name == TRASH && dir {
            out.extend(
                entries(&path)?
                    .into_iter()
                    .filter(|(_, _, d)| !d)
                    .map(|(t, _, _)| format!("{TRASH}/{t}")),
            );
        } else if dir && (name == crate::backup::RESTORING || name == crate::regroup::STAGING) {
            // a restore's partial build, a merge's or split's staged links: `begin` removes them, never converted
        } else if !dir || name.starts_with('.') {
            out.push(name);
        }
    }
    Ok(out)
}

/// Only a folder that isn't there means "no galleries": any other failure to read it (permissions, a drive error)
/// is an error, never an empty library.
fn missing(dir: &Path) -> Result<bool, ConvertError> {
    match std::fs::metadata(dir) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e.into()),
    }
}

/// Bytes in a folder, all the way down.
pub(super) fn tree_bytes(dir: &Path) -> Result<u64, ConvertError> {
    let mut sum = 0;
    for (_, path, is_dir) in entries(dir)? {
        sum += if is_dir {
            tree_bytes(&path)?
        } else {
            std::fs::metadata(&path)?.len()
        };
    }
    Ok(sum)
}

fn files_in(dir: &Path) -> usize {
    entries(dir).map_or(0, |e| e.iter().map(|(_, p, d)| if *d { files_in(p) } else { 1 }).sum())
}

/// Steps a resume will take for these galleries (for the progress bar): a file each, and four for the swap.
pub(super) fn steps(images: &Path, left: &[(String, String)]) -> usize {
    left.iter().map(|(g, _)| files_in(&images.join(g)) + 4).sum()
}

/// A trashed gallery's `<ms>` and folder name.
fn trash_parts(rel: &str) -> Option<(&str, &str)> {
    let (ms, name) = rel.strip_prefix(".trash/")?.split_once('-')?;
    (!ms.is_empty() && ms.bytes().all(|b| b.is_ascii_digit())).then_some((ms, name))
}

/// What each gallery is called after: the same for a rotation; a fresh 10-character id for an encryption (library
/// gallery folders and trashed ones; folders the library format doesn't make keep their names).
pub(super) fn new_names(kind: Kind, galleries: &[String], images: &Path) -> BTreeMap<String, String> {
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut fresh = || loop {
        let id: String = (0..10)
            .map(|_| char::from(ID_CHARS[rand::random_range(0..ID_CHARS.len())]))
            .collect();
        if !images.join(&id).exists() && taken.insert(id.clone()) {
            return id;
        }
    };
    galleries
        .iter()
        .map(|g| {
            let to = match (kind, trash_parts(g)) {
                (Kind::Encrypt, Some((ms, _))) => format!("{TRASH}/{ms}-{}", fresh()),
                (Kind::Encrypt, None) if gallery_name(g) => fresh(),
                _ => g.clone(),
            };
            (g.clone(), to)
        })
        .collect()
}

/// Folders an encryption can't give an id (not a gallery name, or a trashed folder not named `<ms>-<name>`): their
/// plain names would stay in the encrypted library, so `begin` refuses them.
pub(super) fn plain_named(galleries: &[String]) -> Vec<String> {
    galleries
        .iter()
        .filter(|g| {
            if g.starts_with(".trash/") {
                trash_parts(g).is_none()
            } else {
                !gallery_name(g)
            }
        })
        .cloned()
        .collect()
}

/// Whether `new` can be the key of a conversion whose `key-check-next` was lost: every sealed picture in a gallery
/// already swapped in (and in a build under `.converting`) was written with the new key, so one that opens with
/// `new` to its own name says yes; sealed pictures and none of them opening says no; none at all (nothing converted
/// yet) says yes, as anything sealed from now on is sealed with `new`.
pub(super) fn new_key_fits(images: &Path, j: &super::journal::Journal, new: &crate::key::Key) -> bool {
    let mut dirs: Vec<PathBuf> = j.done.iter().map(|g| images.join(&j.galleries[g])).collect();
    if let Ok(rd) = std::fs::read_dir(images.join(CONVERTING)) {
        dirs.extend(
            rd.flatten()
                .filter(|e| !e.file_name().to_string_lossy().ends_with(".old"))
                .map(|e| e.path()),
        );
    }
    let mut sealed = false;
    for dir in dirs {
        for (name, path, is_dir) in entries(&dir).unwrap_or_default() {
            if is_dir || picture_base(&name).is_none() {
                continue;
            }
            let Ok(raw) = std::fs::read(&path) else { continue };
            if !crate::sealed::is_sealed(&raw) {
                continue;
            }
            sealed = true;
            if crate::sealed::unseal(&raw, new.content())
                .is_ok_and(|plain| crate::key::content_id(&plain, Some(new)) == name[..12])
            {
                return true;
            }
        }
    }
    !sealed
}

/// The title an encrypted gallery keeps: its old folder name (a trashed one's without the time).
fn title_for(c: &Ctx<'_>, from: &str, to: &str) -> Option<String> {
    if c.kind != Kind::Encrypt || from == to {
        return None;
    }
    Some(trash_parts(from).map_or(from, |(_, n)| n).to_string())
}

/// Converts one gallery and swaps it in (not yet recorded). After a stop it carries on from where the files say:
/// an original already moved aside means the build was complete.
pub(super) fn convert(c: &Ctx<'_>, slot: usize, from: &str, to: &str) -> Result<Swap, ConvertError> {
    let images = &c.lib.images_dir;
    let conv = images.join(CONVERTING);
    let (src, dst) = (images.join(from), images.join(to));
    let build = conv.join(slot.to_string());
    let kept = conv.join(format!("{slot}.old"));
    if kept.exists() {
        if !dst.exists() {
            if !build.is_dir() {
                return Err(ConvertError::Journal);
            }
            std::fs::rename(&build, &dst)?;
            sync_dir(dst.parent().unwrap_or(images))?;
            sync_dir(&conv)?;
        }
        return Ok(Swap::Swapped);
    }
    if !src.is_dir() {
        return Err(ConvertError::Journal);
    }
    match std::fs::symlink_metadata(&build) {
        // only ever our own partial build, from a stop before the swap
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(&build)?,
        Ok(_) => return Err(ConvertError::Leftover),
        Err(_) => {}
    }
    make_dir(&conv)?;
    let Some(names) = build_gallery(c, &src, &build, to, title_for(c, from, to))? else {
        return Ok(Swap::Stopped);
    };
    // the renames, for the own files that name pictures: on disk before the original moves
    if !names.is_empty() {
        let dir = c.lib.own_dir.join(NAMES_DIR);
        make_dir(&dir)?;
        let json = serde_json::to_vec(&names).expect("strings serialize");
        write_stored(&dir.join(format!("{slot}.json")), &json, Some(c.new))?;
    }
    sync_dir(&conv)?;
    std::fs::rename(&src, &kept)?;
    sync_dir(src.parent().unwrap_or(images))?;
    sync_dir(&conv)?;
    if c.progress.step() {
        return Ok(Swap::Stopped);
    }
    std::fs::rename(&build, &dst)?;
    sync_dir(dst.parent().unwrap_or(images))?;
    sync_dir(&conv)?;
    if c.progress.step() {
        return Ok(Swap::Stopped);
    }
    Ok(Swap::Swapped)
}

/// After the journal recorded a gallery: its original and its thumbnails (a cache) go.
pub(super) fn finish(c: &Ctx<'_>, slot: usize, from: &str) -> Result<(), ConvertError> {
    let conv = c.lib.images_dir.join(CONVERTING);
    let kept = conv.join(format!("{slot}.old"));
    if std::fs::symlink_metadata(&kept).is_ok_and(|m| m.is_dir()) {
        std::fs::remove_dir_all(&kept)?;
        sync_dir(&conv)?;
    }
    if !from.starts_with('.') {
        super::empty_thumb_folder(&c.lib.thumbs_dir.join(from))?;
    }
    Ok(())
}

/// A picture by its name (`<12 hex>.<ext>`, or set aside with `.deleted`): its name without `.deleted`.
fn picture_base(name: &str) -> Option<&str> {
    let base = name.strip_suffix(".deleted").unwrap_or(name);
    picture_name(base).then_some(base)
}

/// Builds the converted gallery; `None` when stopped. Returns the picture renames.
fn build_gallery(
    c: &Ctx<'_>,
    src: &Path,
    build: &Path,
    to: &str,
    title: Option<String>,
) -> Result<Option<BTreeMap<String, String>>, ConvertError> {
    std::fs::create_dir(build)?;
    let mut names = BTreeMap::new();
    // pictures first: the JSON files are written with their new names. A batch is read, sealed and read back on
    // every core but one; each is then placed and counted in order, so a stop lands on the same step as before (a
    // stopped build is removed whole when the conversion resumes)
    let pictures: Vec<_> = entries(src)?
        .into_iter()
        .filter(|(name, _, dir)| !dir && picture_base(name).is_some())
        .collect();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1).max(2));
    let mut halted = false;
    for chunk in pictures.chunks(threads * 2) {
        let copied = crate::par_map(chunk, threads, |(_, path, _)| copy_stream(c, path, build, true));
        let mut copied = copied.into_iter();
        for (name, path, _) in chunk {
            let base = picture_base(name).expect("filtered");
            let copy = copied.next().expect("one per picture");
            // after a stop the rest of the batch is only cleaned up
            if halted {
                if let Ok((tmp, _)) = copy {
                    let _ = std::fs::remove_file(tmp);
                }
                continue;
            }
            let (tmp, id) = match copy {
                Err(e) if unreadable(&e) => {
                    // unreadable before too: kept as it is, under its old name, for the owner to look at
                    carry_raw(path, &build.join(name))?;
                    c.progress.carried(format!("{to}/{name}"));
                    halted = c.progress.step();
                    continue;
                }
                r => r?,
            };
            let new_base = format!("{}{}", id.expect("hashed"), &base[12..]);
            let new_name = if base == name {
                new_base.clone()
            } else {
                format!("{new_base}.deleted")
            };
            place(&tmp, &build.join(&new_name))?;
            names.insert(base.to_string(), new_base.clone());
            names.insert(name.clone(), new_name);
            halted = c.progress.step();
        }
        if halted {
            return Ok(None);
        }
    }
    let mut title = title;
    if !copy_rest(c, src, build, &names, true, &mut title, to)? {
        return Ok(None);
    }
    // an encrypted gallery without a gallery.json keeps its old folder name as its title
    // (one that isn't JSON was copied as it is and stays)
    if let Some(t) = title.filter(|_| !build.join("gallery.json").exists()) {
        write_json(c, &build.join("gallery.json"), &serde_json::json!({ "title": t }))?;
    }
    sync_tree(build)?;
    Ok(Some(names))
}

/// Every file but the gallery's pictures, all the way down: JSON with the renames applied, the rest sealed again
/// as it is. `false` when stopped.
fn copy_rest(
    c: &Ctx<'_>,
    src: &Path,
    dst: &Path,
    names: &BTreeMap<String, String>,
    top: bool,
    title: &mut Option<String>,
    rel: &str,
) -> Result<bool, ConvertError> {
    for (name, path, dir) in entries(src)? {
        if dir {
            std::fs::create_dir(dst.join(&name))?;
            if !copy_rest(
                c,
                &path,
                &dst.join(&name),
                names,
                false,
                title,
                &format!("{rel}/{name}"),
            )? {
                return Ok(false);
            }
            continue;
        }
        if top && picture_base(&name).is_some() {
            continue;
        }
        let out = dst.join(names.get(&name).unwrap_or(&name));
        let json = if name.ends_with(".json") {
            match read_stored(&path, c.old) {
                Ok(b) => serde_json::from_slice::<Value>(&b).ok(),
                Err(crate::stored::StoredError::Unseal(_) | crate::stored::StoredError::Sealed) => {
                    carry_raw(&path, &dst.join(&name))?;
                    c.progress.carried(format!("{rel}/{name}"));
                    continue;
                }
                Err(e) => return Err(e.into()),
            }
        } else {
            None
        };
        if let Some(mut v) = json {
            map_json(&mut v, names);
            if top {
                // a gallery file that names another gallery (`FOLDER_REFS`'s `images/` rows)
                super::own::map_folders(&format!("images/{rel}/{name}"), &mut v, c.folders);
            }
            if top
                && name == "gallery.json"
                && let Some(t) = title.take()
                && let Some(o) = v.as_object_mut()
                && o.get("title").and_then(Value::as_str).is_none_or(str::is_empty)
            {
                o.insert("title".into(), t.into());
            }
            write_json(c, &out, &v)?;
        } else {
            match copy_stream(c, &path, dst, false) {
                Ok((tmp, _)) => place(&tmp, &out)?,
                Err(e) if unreadable(&e) => {
                    carry_raw(&path, &dst.join(&name))?;
                    c.progress.carried(format!("{rel}/{name}"));
                }
                Err(e) => return Err(e),
            }
        }
        if c.progress.step() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Writes a JSON file sealed with the new key and reads it back.
fn write_json(c: &Ctx<'_>, path: &Path, v: &Value) -> Result<(), ConvertError> {
    write_stored(
        path,
        &serde_json::to_vec(v).expect("JSON values serialize"),
        Some(c.new),
    )?;
    let back: Value = serde_json::from_slice(&read_stored(path, Some(c.new))?).map_err(|_| ConvertError::ReadBack)?;
    if back != *v {
        return Err(ConvertError::ReadBack);
    }
    Ok(())
}

static TMP: AtomicU64 = AtomicU64::new(0);

/// Streams a file's plain bytes into a sealed temp file in `dir`, on disk and read back the same; with `hash`, also
/// the picture's content id under the new key.
fn copy_stream(c: &Ctx<'_>, src: &Path, dir: &Path, hash: bool) -> Result<(PathBuf, Option<String>), ConvertError> {
    let tmp = dir.join(format!(".convert-{}.tmp", TMP.fetch_add(1, Ordering::Relaxed)));
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let mut sealer = Sealer::new(BufWriter::new(file), c.new.content())?;
    let (mut sha, mut id) = (Sha256::new(), hash.then(|| ContentHasher::new(Some(c.new))));
    let result = (|| {
        each_plain(src, c.old, |b| {
            sha.update(b);
            if let Some(h) = id.as_mut() {
                h.update(b);
            }
            sealer.write(b)
        })?;
        let file = sealer
            .finish()?
            .into_inner()
            .map_err(std::io::IntoInnerError::into_error)?;
        // the original's save time kept: Newest first, and the order of a gallery that lists no places, follow it
        if let Ok(t) = std::fs::metadata(src).and_then(|m| m.modified()) {
            file.set_modified(t)?;
        }
        file.sync_all()?;
        let mut back = Sha256::new();
        each_plain(&tmp, Some(c.new), |b| {
            back.update(b);
            Ok(())
        })?;
        if back.finalize() != sha.finalize() {
            return Err(ConvertError::ReadBack);
        }
        Ok(id.map(ContentHasher::finish))
    })();
    match result {
        Ok(id) => Ok((tmp, id)),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Copies an unreadable file's bytes as they are to `to`, on disk and read back the same.
fn carry_raw(src: &Path, to: &Path) -> Result<(), ConvertError> {
    let raw = std::fs::read(src)?;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    std::io::Write::write_all(&mut f, &raw)?;
    f.sync_all()?;
    if std::fs::read(to)? != raw {
        return Err(ConvertError::ReadBack);
    }
    Ok(())
}

/// Moves a written temp file to its name; one already there holds the same plain bytes (the name is their content
/// id), so the temp goes.
fn place(tmp: &Path, to: &Path) -> Result<(), ConvertError> {
    if to.exists() {
        std::fs::remove_file(tmp)?;
    } else {
        std::fs::rename(tmp, to)?;
    }
    Ok(())
}

/// Every folder of a built tree synced, so its entries survive a power cut before the swap.
fn sync_tree(dir: &Path) -> Result<(), ConvertError> {
    for (_, path, is_dir) in entries(dir)? {
        if is_dir {
            sync_tree(&path)?;
        }
    }
    sync_dir(dir)
}

#[cfg(test)]
mod tests {
    use super::{picture_base, plain_named, trash_parts};

    #[test]
    fn names() {
        assert_eq!(trash_parts(".trash/1700-old-one"), Some(("1700", "old-one")));
        assert_eq!(trash_parts(".trash/x-old"), None);
        assert_eq!(trash_parts("alpha"), None);
        let found = plain_named(&[
            "alpha".into(),
            "Not_A_Gallery".into(),
            ".trash/1700-old".into(),
            ".trash/x".into(),
        ]);
        assert_eq!(found, ["Not_A_Gallery", ".trash/x"]);
        assert_eq!(picture_base("0123456789ab.png.deleted"), Some("0123456789ab.png"));
        assert_eq!(picture_base("0123456789ab.png"), Some("0123456789ab.png"));
        assert_eq!(picture_base("note.txt"), None);
    }
}
