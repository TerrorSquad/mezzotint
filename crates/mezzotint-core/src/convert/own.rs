//! Mezzotint's own files in a conversion: every file under `<data>/stillroom/` sealed again with the new key, one at
//! a time and each atomically, so a stop anywhere leaves each file whole under one key or the other (a file the new
//! key opens is skipped on the next run). Job, subscription and favourites names made with the old key are made
//! again with the new one. The download archive keeps its digests: its own digest key is sealed again (or written,
//! the first time), so pictures removed before the conversion still don't download again.

#![allow(clippy::case_sensitive_file_extension_comparisons)] // names as Mezzotint writes them: lower case

use super::gallery::NAMES_DIR;
use super::{ConvertError, Ctx, Done, Kind, map_json, read_unconverted, sync_dir, unreadable};
use crate::download::archive::{DIGEST_KEY, DigestKey};
use crate::download::favourites::state::file_name as favourite_file;
use crate::download::job::job_id;
use crate::download::watch::watch_id;
use crate::ports::list_pages::list_page_of;
use crate::sealed::is_sealed;
use crate::stored::{read_stored, write_stored, write_stored_private};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// Fields that name a gallery folder, which an encryption renames to its new id: the file (under the data folder,
/// `*` one name) and the path in its JSON (`*` every element or value, `*key` every key of an object, last). Add a row when a file names galleries.
/// Subscriptions and favourites folders name addresses, not folders, so they have no row.
pub const FOLDER_REFS: &[(&str, &[&str])] = &[
    // `[{"id","name","galleries":[…]}]`
    ("collections.json", &["*", "galleries", "*"]),
    // a download's gallery folder
    ("stillroom/jobs/*.json", &["name"]),
    // `{"galleries":["<folder>", …],"pictures":[…]}`
    ("stillroom/seen.json", &["galleries", "*"]),
    // `{"galleries":{"<folder>":{…}},"pictures":{…}}`: the folder is the key (`*key`)
    ("stillroom/labels.json", &["galleries", "*key"]),
    // `{"galleries":{"<folder>":{"file","mode"}}}`: the folder is the key; the file follows by its picture rename
    ("stillroom/places.json", &["galleries", "*key"]),
    // `{"galleries":{"<folder>":{"sort","size","layout"}}}`: each gallery's own view
    ("stillroom/views.json", &["galleries", "*key"]),
];

/// Files under `<data>/stillroom/` left as they are: the index (dropped), the models, partial downloads (emptied),
/// the passphrase file (it wraps the key text, not sealed with it), the library's plain id, the journal, the
/// owner's plain site definitions, the archive (done apart), the conversion's own rename lists, and the window's
/// empty `lock` file (held while the conversion runs: sealing it again would swap its inode and let a second
/// Mezzotint in).
fn exempt(rel: &str) -> bool {
    let first = rel.split('/').next().unwrap_or("");
    rel.starts_with("index.db")
        || ["models", "partial", "archive", NAMES_DIR].contains(&first)
        || rel == crate::passphrase::FILE
        || rel == super::journal::FILE
        || rel == "lock"
        || rel == crate::backup::LIBRARY_ID
        || (first == "sites" && rel.ends_with(".toml"))
}

/// The own files Mezzotint makes, which a conversion seals again (`*` one name). Anything else under
/// `<data>/stillroom/` is converted only when it is sealed (it was written sealed, so it must stay readable); a plain
/// file not listed here is left exactly as it is, so a file that is plain by design (a lock, a marker) is never
/// rewritten. Add a row when Mezzotint writes a new own file.
const OWN_FILES: &[&str] = &[
    "prefs.json",
    "cookies.json",
    "subscriptions.json",
    "searches.json",
    "not-same.json",
    "labels.json",
    "tag-groups.json",
    "seen.json",
    "places.json",
    "smart-folders.json",
    // automation rules (ADR 0025)
    "rules.json",
    "site-health.json",
    "themes.json",
    "views.json",
    // the rebuild file's folder, salt and derived key (ADR 0031)
    "rebuild.json",
    // installed plugins and their grants (ADR 0023)
    "plugins.json",
    "plugins/*",
    "jobs/*.json",
    "favourites/*",
    "sites/*",
];

/// An own file Mezzotint always writes sealed in an encrypted library (`verify` reports a plain one).
pub(crate) fn always_sealed(rel: &str) -> bool {
    !exempt(rel) && OWN_FILES.iter().any(|p| glob(p, rel))
}

/// Whether the conversion takes this own file.
fn converted(own: &Path, rel: &str) -> bool {
    if exempt(rel) {
        return false;
    }
    OWN_FILES.iter().any(|p| glob(p, rel)) || {
        let mut head = [0u8; 8];
        std::fs::File::open(own.join(rel))
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
            .is_ok_and(|()| is_sealed(&head))
    }
}

/// Every folder under `<data>/stillroom/` (the own files' folders), the data folder and `sessions/` synced, so the
/// files the own pass renamed into place survive a power cut before the journal records the pass.
pub(super) fn sync_written(lib: &crate::paths::Library) -> Result<(), ConvertError> {
    fn walk(dir: &Path) -> Result<(), ConvertError> {
        let Ok(rd) = std::fs::read_dir(dir) else { return Ok(()) };
        for e in rd.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&e.path())?;
            }
        }
        sync_dir(dir)
    }
    walk(&lib.own_dir)?;
    if lib.data_dir.join("sessions").is_dir() {
        sync_dir(&lib.data_dir.join("sessions"))?;
    }
    sync_dir(&lib.data_dir)
}

/// `pattern` (with `*` for one name) matches `rel`.
fn glob(pattern: &str, rel: &str) -> bool {
    let (p, r): (Vec<&str>, Vec<&str>) = (pattern.split('/').collect(), rel.split('/').collect());
    p.len() == r.len()
        && p.iter().zip(&r).all(|(p, r)| {
            p.split_once('*').map_or(p == r, |(a, b)| {
                r.len() >= a.len() + b.len() && r.starts_with(a) && r.ends_with(b)
            })
        })
}

/// Renames the folders `FOLDER_REFS` names in a file's JSON.
fn map_folders(rel_to_data: &str, v: &mut Value, folders: &BTreeMap<String, String>) {
    fn walk(v: &mut Value, path: &[&str], folders: &BTreeMap<String, String>) {
        let Some((head, rest)) = path.split_first() else {
            if let Value::String(s) = v
                && let Some(n) = folders.get(s.as_str())
            {
                s.clone_from(n);
            }
            return;
        };
        match (v, *head) {
            (Value::Object(o), "*key") => {
                *o = std::mem::take(o)
                    .into_iter()
                    .map(|(k, x)| (folders.get(&k).cloned().unwrap_or(k), x))
                    .collect();
            }
            (Value::Array(a), "*") => a.iter_mut().for_each(|x| walk(x, rest, folders)),
            (Value::Object(o), "*") => o.values_mut().for_each(|x| walk(x, rest, folders)),
            (Value::Object(o), k) => {
                if let Some(x) = o.get_mut(k) {
                    walk(x, rest, folders);
                }
            }
            _ => {}
        }
    }
    for (file, path) in FOLDER_REFS {
        if glob(file, rel_to_data) {
            walk(v, path, folders);
        }
    }
}

/// Every gallery's picture renames, as the galleries' conversions kept them.
fn read_names(own: &Path, c: &Ctx<'_>) -> Result<BTreeMap<String, String>, ConvertError> {
    let mut names = BTreeMap::new();
    let Ok(dir) = std::fs::read_dir(own.join(NAMES_DIR)) else {
        return Ok(names);
    };
    for e in dir.flatten() {
        // only `<slot>.json`: a temp file a kill left (`.<slot>.json.<pid>.<n>.tmp`) is no rename list
        let name = e.file_name().to_string_lossy().into_owned();
        if !name
            .strip_suffix(".json")
            .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let m: BTreeMap<String, String> =
            serde_json::from_slice(&read_stored(&e.path(), Some(c.new))?).map_err(|_| ConvertError::ReadBack)?;
        names.extend(m);
    }
    Ok(names)
}

/// Removes the half-written temp files (`.<slot>.json.<pid>.<n>.tmp`, as `write_atomic` names them) a kill left in
/// the rename lists' folder; nothing else there is touched.
pub(super) fn clear_stray_temps(own: &Path) {
    let Ok(dir) = std::fs::read_dir(own.join(NAMES_DIR)) else {
        return;
    };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if is_names_temp(&name) && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// `write_atomic`'s temp name for a rename list: `.<digits>.json.<digits>.<digits>.tmp`, nothing looser.
fn is_names_temp(name: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Some(inner) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".tmp")) else {
        return false;
    };
    matches!(inner.split('.').collect::<Vec<_>>()[..], [slot, "json", pid, n] if digits(slot) && digits(pid) && digits(n))
}

/// Removes the rename lists (only the conversion's own folder), once nothing needs them.
pub(super) fn forget_names(own: &Path) -> Result<(), ConvertError> {
    let dir = own.join(NAMES_DIR);
    if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

/// Files under `dir`, all the way down, as paths relative to `base` with `/`; a symbolic link is refused. A folder
/// `skip` says yes to (by its path relative to `base`) isn't entered, so a link inside it never stops anything.
fn files_but(base: &Path, dir: &Path, skip: &dyn Fn(&str) -> bool, out: &mut Vec<String>) -> Result<(), ConvertError> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(()) };
    let mut list: Vec<_> = rd.collect::<Result<_, _>>()?;
    list.sort_by_key(std::fs::DirEntry::file_name);
    for e in list {
        let rel = e
            .path()
            .strip_prefix(base)
            .expect("inside")
            .to_string_lossy()
            .replace('\\', "/");
        if skip(&rel) {
            continue;
        }
        let t = e.file_type()?;
        if t.is_symlink() {
            return Err(ConvertError::Symlink);
        }
        if t.is_dir() {
            files_but(base, &e.path(), skip, out)?;
        } else {
            out.push(rel);
        }
    }
    Ok(())
}

fn files(base: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), ConvertError> {
    files_but(base, dir, &|_| false, out)
}

/// The own files a conversion takes, listed; a symbolic link outside the folders it leaves alone (models, partial
/// downloads, the index) is refused. The archive's folder is listed apart (`archive`), with the same rule.
fn own_files(own: &Path) -> Result<Vec<String>, ConvertError> {
    let mut list = Vec::new();
    let archive = |rel: &str| rel.split('/').next() == Some(crate::download::archive::DIR);
    files_but(own, own, &|rel| exempt(rel) && !archive(rel), &mut list)?;
    list.retain(|r| !archive(r) && converted(own, r));
    Ok(list)
}

/// `begin`'s check before anything changes: the own pass will meet no symbolic link (it would stop after every
/// gallery was done).
pub(super) fn check_links(own: &Path) -> Result<(), ConvertError> {
    own_files(own).map(|_| ())
}

/// Writes `bytes` sealed with the new key and reads them back.
fn write_checked(c: &Ctx<'_>, path: &Path, bytes: &[u8], private: bool) -> Result<(), ConvertError> {
    if private {
        write_stored_private(path, bytes, Some(c.new))?;
    } else {
        write_stored(path, bytes, Some(c.new))?;
    }
    if *zeroize::Zeroizing::new(read_stored(path, Some(c.new))?) != bytes {
        return Err(ConvertError::ReadBack);
    }
    Ok(())
}

/// The own files, the archive and the data folder's sealed files. `Stopped` when asked to stop between two files.
pub(super) fn convert(c: &Ctx<'_>, galleries: &BTreeMap<String, String>) -> Result<Done, ConvertError> {
    let own = &c.lib.own_dir;
    let names = read_names(own, c)?;
    let folders: BTreeMap<String, String> = galleries
        .iter()
        .filter(|(a, b)| a != b && !a.starts_with('.'))
        .map(|(a, b)| (a.clone(), b.clone()))
        .collect();
    let list = own_files(own)?;
    c.progress.total.fetch_add(list.len() + 8, Ordering::SeqCst);

    if archive(c)? == Done::Stopped {
        return Ok(Done::Stopped);
    }
    let subs = subscription_ids(c)?;
    for rel in list {
        let path = own.join(&rel);
        let bytes = match read_unconverted(&path, c.old, c.new) {
            Ok(Some(b)) => b,
            Ok(None) => continue,
            // unreadable before too: left where it is, as it is, and listed for the owner
            Err(e) if unreadable(&e) => {
                c.progress.carried(format!("stillroom/{rel}"));
                continue;
            }
            Err(e) => return Err(e),
        };
        let json = rel
            .ends_with(".json")
            .then(|| serde_json::from_slice::<Value>(&bytes).ok())
            .flatten()
            .or_else(|| {
                rel.starts_with("favourites/")
                    .then(|| serde_json::from_slice(&bytes).ok())
                    .flatten()
            });
        match json {
            None => write_checked(c, &path, &bytes, false)?,
            Some(mut v) => {
                map_json(&mut v, &names);
                map_folders(&format!("stillroom/{rel}"), &mut v, &folders);
                let to = if rel.starts_with("jobs/") {
                    job(c, &mut v, &subs, &path)
                } else if rel == crate::download::watch::FILE {
                    for s in v.as_array_mut().into_iter().flatten() {
                        if let Some(id) = s.get("id").and_then(Value::as_str)
                            && let Some(n) = subs.get(id)
                        {
                            s["id"] = n.clone().into();
                        }
                    }
                    path.clone()
                } else if rel.starts_with("favourites/") {
                    favourite(c, &v, &path)
                } else {
                    path.clone()
                };
                let out = serde_json::to_vec(&v).expect("JSON values serialize");
                let private = rel == "cookies.json";
                write_checked(c, &to, &out, private)?;
                if to != path {
                    // the new name is on disk and read back before the old one goes
                    std::fs::remove_file(&path)?;
                }
            }
        }
        if c.progress.step() {
            return Ok(Done::Stopped);
        }
    }
    empty_partial(own)?;
    data_files(c, &folders)?;
    Ok(Done::Finished)
}

/// Each subscription's old id and its id under the new key, from its address (so the map is the same whichever key
/// its file is sealed with now).
fn subscription_ids(c: &Ctx<'_>) -> Result<BTreeMap<String, String>, ConvertError> {
    let path = c.lib.own_dir.join(crate::download::watch::FILE);
    let raw = match std::fs::read(&path) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(e.into()),
    };
    let bytes = if !is_sealed(&raw) {
        raw
    } else if let Ok(b) = crate::sealed::unseal(&raw, c.new.content()) {
        b
    } else {
        // an unreadable file is carried over by the loop; it names no subscription to map
        match c.old.map(|k| crate::sealed::unseal(&raw, k.content())) {
            Some(Ok(b)) => b,
            _ => return Ok(BTreeMap::new()),
        }
    };
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok(v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.get("url").and_then(Value::as_str))
        .map(|u| (watch_id(u, c.old), watch_id(u, Some(c.new))))
        .collect())
}

/// A job file named and identified again under the new key, its subscription by its new id. Returns its new path.
fn job(c: &Ctx<'_>, v: &mut Value, subs: &BTreeMap<String, String>, path: &Path) -> PathBuf {
    if let Some(w) = v.get("watch").and_then(Value::as_str)
        && let Some(n) = subs.get(w)
    {
        v["watch"] = n.clone().into();
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
    let (Some(url), Some(sel), Some(show)) = (s("url"), s("selector"), s("slideshowSelector")) else {
        return path.to_path_buf();
    };
    let id = job_id(&url, &sel, &show, Some(c.new));
    v["id"] = id.clone().into();
    path.with_file_name(format!("{id}.json"))
}

/// A favourites folder's file named under the new key, from its address; any suffix (a forgotten folder's) kept.
fn favourite(c: &Ctx<'_>, v: &Value, path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let suffix = name.find(".json").map_or("", |i| &name[i + 5..]);
    let url = v.get("url").and_then(Value::as_str).unwrap_or("");
    match list_page_of(url).map(|kind| favourite_file(url, kind, Some(c.new))) {
        Some(Ok(n)) => path.with_file_name(format!("{n}{suffix}")),
        _ => path.to_path_buf(),
    }
}

/// The archive: its digest key first (sealed again; or written: the names sub-key's, or for an encryption a fresh
/// one over the plain digests), then each segment and the marker. An encryption turns each plain digest into the
/// keyed one; a rotation keeps the records. A plain segment in an encrypted library isn't trusted by the archive
/// (it imports again), so a rotation leaves it as it is.
fn archive(c: &Ctx<'_>) -> Result<Done, ConvertError> {
    let dir = c.lib.own_dir.join(crate::download::archive::DIR);
    if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
        return Ok(Done::Finished);
    }
    let key_path = dir.join(DIGEST_KEY);
    let dk = match std::fs::metadata(&key_path) {
        Ok(_) => {
            let bytes = zeroize::Zeroizing::new(match read_unconverted(&key_path, c.old, c.new)? {
                Some(b) => b,
                None => read_stored(&key_path, Some(c.new))?,
            });
            DigestKey::from_json(&bytes).ok_or(ConvertError::ReadBack)?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => match (c.kind, c.old) {
            (Kind::Rotate, Some(old)) => DigestKey::from_names(old),
            _ => DigestKey::fresh_over_sha256(),
        },
        Err(e) => return Err(e.into()),
    };
    if !std::fs::read(&key_path).is_ok_and(|b| is_sealed(&b) && read_stored(&key_path, Some(c.new)).is_ok()) {
        write_checked(c, &key_path, &dk.to_json(), true)?;
    }
    let mut segs = Vec::new();
    files(&dir, &dir, &mut segs)?;
    for rel in segs {
        let path = dir.join(&rel);
        if rel == DIGEST_KEY || rel.starts_with('.') {
            continue;
        }
        let raw = std::fs::read(&path)?;
        if c.kind == Kind::Rotate && !is_sealed(&raw) {
            continue;
        }
        let Some(bytes) = read_unconverted(&path, c.old, c.new)? else {
            continue;
        };
        let out = if rel.ends_with(".seg") && c.kind == Kind::Encrypt {
            if bytes.len() % 16 != 0 {
                return Err(crate::paths::LibraryError::Archive("a segment is cut off".into()).into());
            }
            bytes
                .as_chunks::<16>()
                .0
                .iter()
                .flat_map(|r| dk.mac(r).to_be_bytes())
                .collect()
        } else {
            bytes
        };
        write_checked(c, &path, &out, false)?;
        if c.progress.step() {
            return Ok(Done::Stopped);
        }
    }
    Ok(Done::Finished)
}

/// Partial downloads restart: their names and pieces are under the old key.
fn empty_partial(own: &Path) -> Result<(), ConvertError> {
    let Ok(rd) = std::fs::read_dir(own.join("partial")) else {
        return Ok(());
    };
    for e in rd {
        let e = e?;
        if e.file_type()?.is_dir() {
            std::fs::remove_dir_all(e.path())?;
        } else {
            std::fs::remove_file(e.path())?;
        }
    }
    Ok(())
}

/// The data folder's own sealed files: `collections.json` (Mezzotint writes it: sealed by an encryption too, its
/// galleries renamed) and `sessions/*.json` (a site's sign-in cookies: an encryption seals them, so no cookie stays
/// readable); `settings.json` and `profiles.json` only sealed again when sealed (they are read, never made, so a
/// plain one stays plain), or the library wouldn't read them after the key changed.
fn data_files(c: &Ctx<'_>, folders: &BTreeMap<String, String>) -> Result<(), ConvertError> {
    let data = &c.lib.data_dir;
    let mut list = vec![
        ("collections.json".to_string(), true),
        ("settings.json".into(), false),
        ("profiles.json".into(), false),
    ];
    if let Ok(rd) = std::fs::read_dir(data.join("sessions")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.ends_with(".json") && e.file_type().is_ok_and(|t| t.is_file()) {
                list.push((format!("sessions/{n}"), true));
            }
        }
    }
    for (rel, ours) in list {
        let path = data.join(&rel);
        // a symbolic link is never followed: it would seal a file outside the data folder
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(ConvertError::Symlink);
        }
        let Ok(raw) = std::fs::read(&path) else { continue };
        if !ours && !is_sealed(&raw) {
            continue;
        }
        let bytes = match read_unconverted(&path, c.old, c.new) {
            Ok(Some(b)) => b,
            Ok(None) => continue,
            Err(e) if unreadable(&e) => {
                c.progress.carried(rel);
                continue;
            }
            Err(e) => return Err(e),
        };
        let out = match serde_json::from_slice::<Value>(&bytes) {
            Ok(mut v) if ours && rel == "collections.json" => {
                map_folders(&rel, &mut v, folders);
                serde_json::to_vec(&v).expect("JSON values serialize")
            }
            _ => bytes,
        };
        write_checked(c, &path, &out, rel.starts_with("sessions/"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{NAMES_DIR, clear_stray_temps, exempt, glob, map_folders};
    use serde_json::json;
    use std::collections::BTreeMap;

    #[test]
    fn globs_and_exempt() {
        assert!(glob("stillroom/jobs/*.json", "stillroom/jobs/abc.json"));
        assert!(!glob("stillroom/jobs/*.json", "stillroom/jobs/x/abc.json"));
        assert!(glob("collections.json", "collections.json"));
        for e in [
            "index.db",
            "index.db-wal",
            "models/x.onnx",
            "partial/a",
            "archive/x.seg",
            "passphrase.json",
            "convert.json",
            "sites/mine.toml",
            "lock",
            "library-id.json",
        ] {
            assert!(exempt(e), "{e}");
        }
        for e in ["prefs.json", "jobs/a.json", "sites/notes.txt", "cookies.json"] {
            assert!(!exempt(e), "{e}");
        }
    }

    #[test]
    fn folder_refs_follow_the_table() {
        let f: BTreeMap<String, String> = [("alpha".to_string(), "abcdefghij".to_string())].into();
        let mut cols = json!([{"id": "1", "name": "alpha", "galleries": ["alpha", "beta"]}]);
        map_folders("collections.json", &mut cols, &f);
        assert_eq!(
            cols,
            json!([{"id": "1", "name": "alpha", "galleries": ["abcdefghij", "beta"]}])
        );
        let mut job = json!({"name": "alpha", "title": "alpha"});
        map_folders("stillroom/jobs/0123456789ab.json", &mut job, &f);
        assert_eq!(job, json!({"name": "abcdefghij", "title": "alpha"}));
        let mut labels =
            json!({"galleries": {"beta": {"rating": 2}, "alpha": {"rating": 4}}, "pictures": {"alpha": 1}});
        map_folders("stillroom/labels.json", &mut labels, &f);
        assert_eq!(
            labels.to_string(),
            r#"{"galleries":{"beta":{"rating":2},"abcdefghij":{"rating":4}},"pictures":{"alpha":1}}"#,
            "keys renamed in place, values and other sections untouched"
        );
        let mut seen = json!({"galleries": ["alpha", "beta"], "pictures": ["alpha"]});
        map_folders("stillroom/seen.json", &mut seen, &f);
        assert_eq!(
            seen,
            json!({"galleries": ["abcdefghij", "beta"], "pictures": ["alpha"]})
        );
        let mut other = json!({"name": "alpha"});
        map_folders("stillroom/prefs.json", &mut other, &f);
        assert_eq!(other, json!({"name": "alpha"}));
    }

    /// Only `write_atomic`'s own temp shape (`.<slot>.json.<pid>.<n>.tmp`) goes: any other dot-`.tmp`, a stranger's
    /// file and a link stay.
    #[test]
    fn clears_only_shaped_temps() {
        let d = tempfile::tempdir().unwrap();
        let names = d.path().join(NAMES_DIR);
        std::fs::create_dir_all(&names).unwrap();
        for f in [
            ".0.json.1.0.tmp",
            ".x.tmp",
            ".0.json.tmp",
            ".a.json.1.0.tmp",
            "keep.txt",
            "0.json",
        ] {
            std::fs::write(names.join(f), b"").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(names.join("keep.txt"), names.join(".1.json.2.3.tmp")).unwrap();
        clear_stray_temps(d.path());
        let mut left: Vec<String> = std::fs::read_dir(&names)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        let mut want = vec![".0.json.tmp", ".a.json.1.0.tmp", ".x.tmp", "0.json", "keep.txt"];
        if cfg!(unix) {
            want.push(".1.json.2.3.tmp");
        }
        want.sort_unstable();
        assert_eq!(left, want);
    }
}
