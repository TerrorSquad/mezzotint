//! The definition editor and import (ADR 0018): unsaved text checked by the one `parse` + `validate`, a Test's
//! pages kept for the editor's session so typing re-runs the walk without a request, a definition saved as the
//! owner's own plain file, and a file to import described before anything is written.

use super::def::{DefError, DefKind, SiteDef, Source, line_of, parse, validate};
use super::psl::same_site;
use super::walk::TestCache;
use super::{MAX_USER_DEFS, Registry, read_text};
use crate::download::net::Answer;
use indexmap::IndexMap;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// How errors name text typed in the editor.
const EDITOR: &str = "this definition";
/// The most pages the editor keeps, and their most bytes.
const MAX_PAGES: usize = 8;
const MAX_BYTES: usize = 8 * 1024 * 1024;

/// Parsed and validated as a file in the sites folder would be (ids of the other definitions given, so a clash is
/// an error): the definition, or every error with its line.
#[allow(clippy::implicit_hasher)]
pub fn check(text: &str, others: &HashSet<String>) -> Result<SiteDef, Vec<DefError>> {
    check_with(text, Source::User(EDITOR.into()), |_| others.clone())
}

/// `check`, the other ids chosen once the definition's own id is known (the file being edited, or the one an
/// import replaces, is no clash).
pub(crate) fn check_with(
    text: &str,
    source: Source,
    others: impl FnOnce(&SiteDef) -> HashSet<String>,
) -> Result<SiteDef, Vec<DefError>> {
    let def = parse(text, source).map_err(|e| vec![e])?;
    validate(&def, &others(&def)).map_err(|errors| with_lines(errors, text))?;
    Ok(def)
}

/// The validator's errors with the line of the first key or table they name, where the text has one.
fn with_lines(errors: Vec<DefError>, text: &str) -> Vec<DefError> {
    errors
        .into_iter()
        .map(|mut e| {
            if e.line.is_none() {
                let named: Vec<&str> = e.message.split('`').skip(1).step_by(2).collect();
                let tables = e.message.split('[').skip(1).filter_map(|s| s.split(']').next());
                // a key or table by its name, else a value (a selector, a host) where the text holds it
                e.line = named
                    .iter()
                    .copied()
                    .chain(tables)
                    .find_map(|k| line_of(text, k))
                    .or_else(|| {
                        named
                            .iter()
                            .find_map(|v| text.lines().position(|l| l.contains(v)).map(|i| i + 1))
                    });
            }
            e
        })
        .collect()
}

/// Pages a test fetched, kept for the editor's session: at most 8 pages and 8 MiB, oldest out first.
#[derive(Default)]
pub struct TestPages {
    pages: Mutex<IndexMap<(bool, String), Answer>>,
}

impl TestPages {
    /// A copy of the kept pages on `url`'s site, for one walk: a page kept for another address' site is never read.
    pub(crate) fn copy(&self, url: &str) -> TestCache {
        self.lock()
            .iter()
            .filter(|(k, _)| same_site(&k.1, url))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// Keeps the pages a walk had: new ones go in last, then the oldest go until the caps hold.
    pub(crate) fn keep(&self, seen: TestCache) {
        let mut pages = self.lock();
        for (k, v) in seen {
            if !pages.contains_key(&k) {
                pages.insert(k, v);
            }
        }
        let size =
            |p: &IndexMap<(bool, String), Answer>| p.iter().map(|(k, a)| k.1.len() + a.body.len()).sum::<usize>();
        while pages.len() > MAX_PAGES || size(&pages) > MAX_BYTES {
            pages.shift_remove_index(0);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, IndexMap<(bool, String), Answer>> {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A definition file to import, as the preview shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preview {
    pub id: String,
    pub name: String,
    pub kind: DefKind,
    pub hosts: Vec<String>,
    pub paths: Vec<String>,
    /// The owner's file it would replace (same id): adding it asks first.
    pub replaces: Option<PathBuf>,
    pub problems: Vec<DefError>,
}

/// A file to import: read with `MAX_FILE`, checked, described. Nothing is written.
pub fn preview_file(path: &Path, reg: &Registry, sites_dir: &Path) -> Result<Preview, String> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let text = read_text(path).map_err(|m| format!("{name}: {m}"))?;
    Ok(preview_text(path, &text, reg, sites_dir))
}

/// `preview_file` of text already read from `path`: what Add saves is the text the preview described.
#[must_use]
pub fn preview_text(path: &Path, text: &str, reg: &Registry, sites_dir: &Path) -> Preview {
    let mut replaces = None;
    let checked = check_with(text, Source::User(path.to_path_buf()), |d| {
        let target = sites_dir.join(format!("{}.toml", d.id));
        let own = reg
            .get(&d.id)
            .and_then(|o| match &o.source {
                Source::User(p) => Some(p.clone()),
                Source::Builtin => None,
            })
            .or_else(|| target.symlink_metadata().is_ok().then_some(target));
        replaces = own;
        // the owner's file of the same id is the one replaced, never a clash; a built-in's id still is
        reg.defs()
            .iter()
            .filter(|o| !(o.id == d.id && matches!(o.source, Source::User(_))))
            .map(|o| o.id.clone())
            .collect()
    });
    let (def, problems) = match checked {
        Ok(d) => (Some(d), Vec::new()),
        // the text as it parsed, to describe it beside its problems
        Err(e) => (parse(text, Source::User(path.to_path_buf())).ok(), e),
    };
    let def = def.unwrap_or_default();
    Preview {
        id: def.id,
        name: def.name,
        kind: def.kind,
        hosts: def.hosts,
        paths: def.paths,
        replaces,
        problems,
    }
}

/// Writes `<sites>/<id>.toml` (plain, atomic): refuses a symlink, a full folder, and an existing file unless it is
/// `replacing` (the file being edited, or one the owner confirmed). A `replacing` file directly in the sites folder
/// is written in place whatever its name, so an edited `foo.toml` holding id `bar` never leaves a second file of
/// that id beside it.
pub fn save(sites_dir: &Path, def_text: &str, id: &str, replacing: Option<&Path>) -> Result<PathBuf, String> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("A definition's id is a-z, 0-9 and -".into());
    }
    let link = |p: &Path| p.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink());
    if link(sites_dir) {
        return Err("The sites folder is a link, and Mezzotint never writes through one".into());
    }
    let in_place = replacing.filter(|r| {
        r.parent() == Some(sites_dir) && r.extension().is_some_and(|x| x == "toml") && r.symlink_metadata().is_ok()
    });
    let target = in_place.map_or_else(|| sites_dir.join(format!("{id}.toml")), Path::to_path_buf);
    let file = target
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    if link(&target) {
        return Err(format!("{file} is a link, and Mezzotint never writes through one"));
    }
    let exists = target.symlink_metadata().is_ok();
    let confirmed = replacing == Some(target.as_path());
    if exists && !confirmed {
        return Err(already(&file));
    }
    if !exists {
        let n = std::fs::read_dir(sites_dir)
            .map_err(|e| format!("The sites folder couldn't be read: {e}"))?
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "toml"))
            .count();
        if n >= MAX_USER_DEFS {
            return Err(format!(
                "The sites folder holds {MAX_USER_DEFS} definitions, the most Mezzotint reads: remove one first"
            ));
        }
    }
    // plain, as the owner's own files are: the owner may open and edit it. A new file is linked in only where no
    // file is, so one made meanwhile is never written over.
    let wrote = if confirmed {
        crate::stored::write_stored(&target, def_text.as_bytes(), None).map(|()| true)
    } else {
        crate::stored::write_stored_new(&target, def_text.as_bytes(), None)
    };
    match wrote {
        Ok(true) => Ok(target),
        Ok(false) => Err(already(&file)),
        Err(e) => Err(format!("{file} couldn't be written: {e}")),
    }
}

/// Removes the owner's definition file `path`: only a `.toml` directly in the sites folder, never a link or anything
/// through one.
pub fn remove(sites_dir: &Path, path: &Path) -> Result<(), String> {
    let file = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let link = |p: &Path| p.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink());
    if path.parent() != Some(sites_dir) || path.extension().is_none_or(|x| x != "toml") {
        return Err(format!("{file} isn't a definition in the sites folder"));
    }
    if link(sites_dir) || link(path) {
        return Err(format!("{file} is a link, and Mezzotint never removes one"));
    }
    crate::fsio::remove_file(path).map_err(|e| format!("{file} couldn't be removed: {e}"))
}

fn already(file: &str) -> String {
    format!("{file} is already in the sites folder: replace it, or change the id")
}

#[cfg(test)]
mod tests {
    use super::{Answer, TestPages};

    fn page(n: usize, bytes: usize) -> ((bool, String), Answer) {
        let url = format!("https://example.org/{n}");
        let a = Answer {
            status: 200,
            url: url.clone(),
            body: "x".repeat(bytes),
        };
        ((false, url), a)
    }

    #[test]
    fn caps_drop_the_oldest() {
        let p = TestPages::default();
        for n in 0..9 {
            p.keep([page(n, 10)].into());
        }
        let kept = p.copy("https://example.org/a");
        assert_eq!(kept.len(), 8);
        assert!(!kept.contains_key(&page(0, 0).0));
        // 8 MiB: two 5 MiB pages don't both stay
        p.keep([page(20, 5 << 20)].into());
        p.keep([page(21, 5 << 20)].into());
        let kept = p.copy("https://example.org/a");
        assert!(kept.contains_key(&page(21, 0).0) && !kept.contains_key(&page(20, 0).0));
    }

    #[test]
    fn another_sites_pages_never_copied() {
        let p = TestPages::default();
        p.keep([page(1, 10)].into());
        assert_eq!(p.copy("https://example.org/album/3").len(), 1);
        assert!(p.copy("https://example.net/album/3").is_empty());
        assert!(p.copy("not an address").is_empty());
    }
}
