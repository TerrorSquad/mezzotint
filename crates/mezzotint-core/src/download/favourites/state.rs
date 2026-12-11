//! A folder's file in `<data>/mezzotint/favourites/`, the folders read before, where a found gallery already is, the
//! view of what was found, and Settings' title words.

use super::{FailedPhoto, FavouritesRead, FolderState, FolderSummary, FoundGallery, Known};
use crate::key::Key;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::ports::list_pages::{ListPage, list_id_of, list_label_of, list_page_of};
use crate::ports::port_util::{gallery_key, site_of};
use crate::stored::{read_stored, write_stored};
use indexmap::IndexMap;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const DIR: &str = "favourites";

/// A folder's file name: its site and `list_id_of` (the whole path, every parameter but the paging ones), every char
/// outside `[A-Za-z0-9_.-]` made `_` and cut to 80, then 16 hex digits of the whole name's SHA-256 (two lists that read
/// alike once made safe keep two files), plus `.json`. With a key the name is its keyed hash, so the folder doesn't
/// list sites.
pub fn file_name(url: &str, kind: &ListPage, key: Option<&Key>) -> Result<String, String> {
    let mut parts = vec![site_of(url)?];
    parts.extend(list_id_of(url, kind)?);
    let whole = parts.join("-");
    if let Some(k) = key {
        return Ok(format!("{}.json", k.name_hmac(whole.as_bytes())));
    }
    let safe: String = whole
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let digest = Sha256::digest(whole.as_bytes());
    Ok(format!("{safe}-{}.json", crate::key::hex(&digest[..8])))
}

fn dir(lib: &OpenLibrary) -> PathBuf {
    lib.paths().own_dir.join(DIR)
}

fn path_of(lib: &OpenLibrary, url: &str, kind: &ListPage) -> Result<PathBuf, LibraryError> {
    // the address stays out of the error: errors can reach a log
    let name = file_name(url, kind, lib.key()).map_err(|_| LibraryError::BadName("a list page's address".into()))?;
    Ok(dir(lib).join(name))
}

/// `folderFile`: the file a folder is kept in, by its address; `None` when it isn't a list page.
#[must_use]
pub fn folder_file(lib: &OpenLibrary, url: &str) -> Option<PathBuf> {
    path_of(lib, url, list_page_of(url)?).ok()
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Bad JSON, or no `photos` object: a file that couldn't be read back.
fn parse_state(bytes: &[u8]) -> Result<FolderState, String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if !v.get("photos").is_some_and(Value::is_object) {
        return Err("no photos in it".into());
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// `folderState` (without the in-memory cache): the folder as kept. No file: a fresh state. A file that can't be
/// read back is set aside as `<file>.corrupt` rather than written over, and said. A sealed file that won't open is
/// an error and is left alone.
pub fn load_folder(
    lib: &OpenLibrary,
    url: &str,
    kind: &ListPage,
) -> Result<(FolderState, Option<String>), LibraryError> {
    let file = path_of(lib, url, kind)?;
    let fresh = || FolderState {
        url: url.to_string(),
        ..FolderState::default()
    };
    let bytes = match read_stored(&file, lib.key()) {
        Ok(b) => b,
        Err(e) if e.not_found() => return Ok((fresh(), None)),
        Err(e) => return Err(e.into()),
    };
    match parse_state(&bytes) {
        Ok(state) => Ok((state, None)),
        Err(why) => {
            let aside = with_suffix(&file, ".corrupt");
            let problem = format!(
                "What was read of this folder couldn't be read back ({why}), so it was set aside as {}. Carry on \
                 starts it afresh.",
                aside.display()
            );
            // not set aside: an error, so the next save can't write over what couldn't be read
            std::fs::rename(&file, &aside)?;
            Ok((fresh(), Some(problem)))
        }
    }
}

/// The folder as kept, read only: `None` when nothing is saved, or what is there doesn't read back (left as it is
/// for the next read to set aside). A sealed file that won't open is an error.
pub fn peek_folder(lib: &OpenLibrary, url: &str, kind: &ListPage) -> Result<Option<FolderState>, LibraryError> {
    let file = path_of(lib, url, kind)?;
    match read_stored(&file, lib.key()) {
        Ok(b) => Ok(parse_state(&b).ok()),
        Err(e) if e.not_found() => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Makes a folder, never its parents: a data folder that vanished is not recreated around it.
fn make_dir(d: &Path) -> std::io::Result<()> {
    match std::fs::create_dir(d) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    }
}

/// `save`: the folder's state as compact JSON, atomic and sealed with a key.
pub fn save_folder(lib: &OpenLibrary, url: &str, kind: &ListPage, s: &FolderState) -> Result<(), LibraryError> {
    let file = path_of(lib, url, kind)?;
    make_dir(&lib.paths().own_dir)?;
    make_dir(&dir(lib))?;
    let json = serde_json::to_string(s).map_err(std::io::Error::other)?;
    Ok(write_stored(&file, json.as_bytes(), lib.key())?)
}

/// `favouriteFolders`: the folders read before, newest first. Every `*.json` whatever its name (with a key the
/// names are hashes): the kind comes from the address inside, and a file that isn't a list page's state is skipped.
/// Bad JSON is skipped; a sealed file that won't open is an error.
pub fn list_folders(lib: &OpenLibrary) -> Result<Vec<FolderSummary>, LibraryError> {
    let entries = match std::fs::read_dir(dir(lib)) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|x| x != "json") || !entry.file_type()?.is_file() {
            continue;
        }
        let bytes = match read_stored(&path, lib.key()) {
            Ok(b) => b,
            Err(e) if e.not_found() => continue,
            Err(e) => return Err(e.into()),
        };
        let Ok(state) = parse_state(&bytes) else { continue };
        let Some(kind) = list_page_of(&state.url) else { continue };
        let (Ok(site), Ok(folder)) = (site_of(&state.url), list_label_of(&state.url, kind)) else {
            continue;
        };
        let Ok(changed_at) = entry.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        let galleries: HashSet<&str> = state
            .photos
            .values()
            .filter_map(|p| p.gallery.as_ref().map(|g| g.url.as_str()))
            .collect();
        out.push(FolderSummary {
            site,
            what: kind.what,
            folder,
            holds: state.holds,
            photos: state.photos.len(),
            galleries: galleries.len(),
            read_at: state.read_at.clone(),
            unfinished: state.walk.is_some(),
            changed_at,
            url: state.url,
        });
    }
    // newest first; the address keeps ties in one order
    out.sort_by(|a, b| b.changed_at.cmp(&a.changed_at).then_with(|| a.url.cmp(&b.url)));
    Ok(out)
}

fn rename_folder(lib: &OpenLibrary, url: &str, forget: bool) -> bool {
    let Some(file) = folder_file(lib, url) else {
        return false;
    };
    let aside = with_suffix(&file, ".forgotten");
    let (from, to) = if forget { (file, aside) } else { (aside, file) };
    std::fs::rename(from, to).is_ok()
}

/// `forgetFavourites`' rename: what was read is set aside as `<file>.forgotten` (one per folder; a newer forget
/// replaces it) for Undo. `false` when nothing was there.
#[must_use]
pub fn forget_folder_file(lib: &OpenLibrary, url: &str) -> bool {
    rename_folder(lib, url, true)
}

/// `restoreFavourites`' rename: Undo of Forget. `false` when nothing was set aside. Callers stop any read of
/// that folder first (and wait for its last save), so a running read's saves don't land on what comes back.
#[must_use]
pub fn restore_folder_file(lib: &OpenLibrary, url: &str) -> bool {
    rename_folder(lib, url, false)
}

/// `keysOf`: a gallery's address and its number on its site (one gallery, several addresses).
fn keys_of(url: &str) -> impl Iterator<Item = String> {
    [Some(url.to_string()), gallery_key(url)].into_iter().flatten()
}

/// `whereIn`: the library's sources and the download list as sets, made once: the view asks for every gallery.
#[derive(Clone, Debug, Default)]
pub struct Where {
    library: HashSet<String>,
    list: HashSet<String>,
}

#[must_use]
pub fn where_in(library: &[String], list: &[String]) -> Where {
    Where {
        library: library.iter().flat_map(|u| keys_of(u)).collect(),
        list: list.iter().flat_map(|u| keys_of(u)).collect(),
    }
}

impl Where {
    /// The library wins over the list.
    #[must_use]
    pub fn known(&self, url: &str) -> Option<Known> {
        let keys: Vec<String> = keys_of(url).collect();
        if keys.iter().any(|k| self.library.contains(k)) {
            Some(Known::Library)
        } else if keys.iter().any(|k| self.list.contains(k)) {
            Some(Known::List)
        } else {
            None
        }
    }
}

/// JS's `||`: an empty string counts as nothing.
fn truthy(s: Option<&str>) -> Option<&str> {
    s.filter(|s| !s.is_empty())
}

/// `view`: the folder as known now. Galleries come out deduplicated in photo order, with how many photos point at
/// each and the first title; `done` counts photos with a gallery or a failure.
pub fn view(state: &FolderState, read: &mut FavouritesRead, w: &Where, words: &TitleWords) {
    let mut galleries: IndexMap<&str, FoundGallery> = IndexMap::new();
    let mut failed = Vec::new();
    let mut done = 0;
    for p in state.photos.values() {
        let reason = truthy(p.failed.as_deref());
        if let Some(r) = reason {
            failed.push(FailedPhoto {
                url: p.url.clone(),
                reason: r.to_string(),
            });
        }
        if reason.is_some() || p.gallery.is_some() {
            done += 1;
        }
        let Some(g) = &p.gallery else { continue };
        if let Some(found) = galleries.get_mut(g.url.as_str()) {
            found.favourites += 1;
            if truthy(found.title.as_deref()).is_none() {
                found.title.clone_from(&g.title);
            }
        } else {
            galleries.insert(
                &g.url,
                FoundGallery {
                    url: g.url.clone(),
                    title: g.title.clone(),
                    favourites: 1,
                    known: None,
                    skipped: None,
                },
            );
        }
    }
    read.galleries = galleries.into_values().collect();
    relabel(read, w, words);
    read.seq += 1;
    read.photos = state.photos.len();
    read.done = done;
    read.failed = failed;
    read.read_at.clone_from(&state.read_at);
    read.holds = state.holds;
}

/// Where each found gallery already is, and why it starts unticked when it is nowhere yet: worked out again when the
/// library or the download list changes, without the folder's photos.
pub fn relabel(read: &mut FavouritesRead, w: &Where, words: &TitleWords) {
    for g in &mut read.galleries {
        g.known = w.known(&g.url);
        g.skipped = if g.known.is_none() {
            title_words_skip(g.title.as_deref(), words)
        } else {
            None
        };
    }
}

/// Settings' word lists for favourites folders (`skipWords`, `onlyWords`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TitleWords {
    pub skip: Vec<String>,
    pub only: Vec<String>,
}

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Whether a title has the word or phrase: in any case, only where neither neighbour is a letter or digit (its
/// `\p{L}\p{N}` lookarounds). Every start is tried, so a match rejected for its neighbours doesn't hide a later
/// one that overlaps it.
fn has(title: &[char], word: &str) -> bool {
    let word: Vec<char> = word.chars().collect();
    if word.iter().all(|c| c.is_whitespace()) || word.len() > title.len() {
        return false;
    }
    (0..=title.len() - word.len()).any(|i| {
        let end = i + word.len();
        title[i..end].iter().zip(&word).all(|(&a, &b)| same(a, b))
            && !(i > 0 && title[i - 1].is_alphanumeric())
            && !title.get(end).is_some_and(|c| c.is_alphanumeric())
    })
}

/// `titleWordsSkip`: why a found gallery starts unticked, or `None` when the lists let it through. A skip word
/// wins; then, with only words, the title must have one.
#[must_use]
pub fn title_words_skip(title: Option<&str>, w: &TitleWords) -> Option<String> {
    let t: Vec<char> = title.unwrap_or("").chars().collect();
    if let Some(bad) = w.skip.iter().find(|word| has(&t, word)) {
        return Some(format!("Has “{bad}”"));
    }
    if w.only.is_empty() || w.only.iter().any(|word| has(&t, word)) {
        return None;
    }
    Some(
        if truthy(title).is_some() {
            "None of your only words"
        } else {
            "No title to check"
        }
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::{TitleWords, file_name, title_words_skip, view, where_in};
    use crate::download::favourites::{FavouritesRead, FolderState, Known, Photo};
    use crate::key::Key;
    use crate::ports::favourites::Gallery;
    use crate::ports::list_pages::list_page_of;

    fn name(url: &str, key: Option<&Key>) -> String {
        file_name(url, list_page_of(url).unwrap(), key).unwrap()
    }

    #[test]
    fn file_name_is_site_and_list() {
        let plain = name("https://www.example.com/showfavorites.php?userid=1&folderid=2", None);
        assert!(
            plain.starts_with("example.com-_showfavorites.php-folderid_2-userid_1-"),
            "{plain}"
        );
        assert_eq!(
            plain.len(),
            "example.com-_showfavorites.php-folderid_2-userid_1-".len() + 16 + 5
        );
        // a page of it, a trailing slash and another order are the same folder
        for same in [
            "https://www.example.com/showfavorites.php?folderid=2&userid=1&page=2",
            "https://example.com/showfavorites.php?userid=1&folderid=2&p=3&start=40",
        ] {
            assert_eq!(name(same, None), plain, "{same}");
        }
        assert_eq!(
            name("https://a.example/organizer/12/its-name/", None),
            name("https://a.example/organizer/12/its-name?page=1", None)
        );
        // another parameter, or another name in the path, is another list, even where both read alike once made safe
        for other in [
            "https://www.example.com/showfavorites.php?userid=1&folderid=2&list=9",
            "https://www.example.com/showfavorites.php?userid=1&folderid=2_",
        ] {
            assert_ne!(name(other, None), plain, "{other}");
        }
        assert_ne!(
            name("https://a.example/organizer/12/a-b", None),
            name("https://a.example/organizer/12/a_b", None)
        );
        assert_ne!(
            name("https://a.example/organizer/12/a%20b", None),
            name("https://a.example/organizer/12/a%2Ab", None)
        );
        // a long address stays a short name
        let long = format!(
            "https://a.example/showfavorites.php?userid=1&folderid=2&x={}",
            "y".repeat(500)
        );
        assert!(name(&long, None).len() < 120);
        let k = Key::parse("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
        let keyed = name(
            "https://www.example.com/showfavorites.php?userid=1&folderid=2",
            Some(&k),
        );
        assert_eq!(
            keyed,
            format!(
                "{}.json",
                k.name_hmac(b"example.com-/showfavorites.php-folderid=2-userid=1")
            )
        );
        assert!(!keyed.contains("example"));
    }

    #[test]
    fn where_in_by_gallery_key() {
        let g = |n: u32| format!("https://a.example/gallery/{n}");
        let library = vec![g(5), "https://a.example/pictures/9000?view=1".to_string()];
        let list = vec![g(10), g(5)];
        let w = where_in(&library, &list);
        assert_eq!(w.known(&g(5)), Some(Known::Library), "library wins over list");
        assert_eq!(w.known("https://a.example/gallery/5/first"), Some(Known::Library));
        assert_eq!(
            w.known(&g(9000)),
            Some(Known::Library),
            "the same gallery at another address"
        );
        assert_eq!(w.known(&g(10)), Some(Known::List));
        assert_eq!(w.known("https://b.example/gallery/5"), None, "another site's gallery 5");
        assert_eq!(w.known(&g(11)), None);
    }

    fn photo(n: u32, gallery: Option<(u32, Option<&str>)>, failed: Option<&str>) -> (String, Photo) {
        let url = format!("https://a.example/photo/{n}");
        let p = Photo {
            url: url.clone(),
            gallery: gallery.map(|(g, t)| Gallery {
                url: format!("https://a.example/gallery/{g}"),
                title: t.map(str::to_string),
            }),
            failed: failed.map(str::to_string),
            suspect: None,
        };
        (url, p)
    }

    #[test]
    fn view_counts_favourites() {
        let state = FolderState {
            url: "https://a.example/showfavorites.php?userid=1&folderid=2".into(),
            photos: [
                photo(1, Some((2, None)), None),
                photo(2, Some((1, Some("One"))), None),
                photo(3, Some((2, Some("Two party"))), None),
                photo(4, None, Some("No gallery link on the page")),
                photo(5, None, None),
                photo(6, Some((1, Some("Later"))), None),
                photo(7, Some((3, Some("Three"))), None),
            ]
            .into_iter()
            .collect(),
            read_at: Some("2026-11-29T00:00:00.000Z".into()),
            ..FolderState::default()
        };
        let w = where_in(&["https://a.example/gallery/3".into()], &[]);
        let words = TitleWords {
            skip: vec!["party".into(), "three".into()],
            only: vec![],
        };
        let mut read = FavouritesRead {
            seq: 4,
            ..FavouritesRead::default()
        };
        view(&state, &mut read, &w, &words);
        let got: Vec<_> = read
            .galleries
            .iter()
            .map(|g| {
                (
                    g.url.rsplit('/').next().unwrap(),
                    g.title.as_deref(),
                    g.favourites,
                    g.known,
                    g.skipped.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("2", Some("Two party"), 2, None, Some("Has “party”")),
                ("1", Some("One"), 2, None, None),
                ("3", Some("Three"), 1, Some(Known::Library), None),
            ],
            "deduplicated in photo order, first title wins, skipped only when not known"
        );
        assert_eq!((read.photos, read.done, read.seq), (7, 6, 5));
        assert_eq!(read.failed.len(), 1);
        assert_eq!(read.failed[0].url, "https://a.example/photo/4");
        assert_eq!(read.failed[0].reason, "No gallery link on the page");
        assert_eq!(read.read_at.as_deref(), Some("2026-11-29T00:00:00.000Z"));
    }

    #[test]
    fn title_words_table() {
        let w = |skip: &[&str], only: &[&str]| TitleWords {
            skip: skip.iter().map(|s| (*s).to_string()).collect(),
            only: only.iter().map(|s| (*s).to_string()).collect(),
        };
        let t = |title: Option<&str>, skip: &[&str], only: &[&str]| title_words_skip(title, &w(skip, only));
        let s = |r: &str| Some(r.to_string());
        // a word, a phrase, a neighbour that blocks
        assert_eq!(t(Some("Beach Party 2024"), &[], &[]), None);
        assert_eq!(t(Some("Beach Party 2024"), &["party"], &[]), s("Has “party”"));
        assert_eq!(t(Some("Beach Party 2024"), &["art"], &[]), None);
        assert_eq!(
            t(Some("Beach Party 2024"), &["beach party"], &[]),
            s("Has “beach party”")
        );
        assert_eq!(t(Some("Été à Nice"), &["été"], &[]), s("Has “été”"));
        assert_eq!(t(Some("C++ (draft)"), &["(draft)"], &[]), s("Has “(draft)”"));
        assert_eq!(t(Some("Beach Party"), &[], &["beach", "forest"]), None);
        assert_eq!(
            t(Some("City Lights"), &[], &["beach", "forest"]),
            s("None of your only words")
        );
        assert_eq!(t(None, &[], &["beach"]), s("No title to check"));
        assert_eq!(t(None, &["beach"], &[]), None);
        // a blank word never skips a title
        assert_eq!(t(Some("Beach Party"), &["", " "], &[]), None);
        assert_eq!(t(Some(""), &[""], &[]), None);
        assert_eq!(t(Some("Beach Party"), &["party"], &["beach"]), s("Has “party”"));
        // more
        assert_eq!(t(Some("party"), &["art"], &[]), None, "\"art\" doesn't skip \"party\"");
        assert_eq!(t(Some("Le CAFÉ du coin"), &["café"], &[]), s("Has “café”"));
        assert_eq!(t(Some("cafés"), &["café"], &[]), None);
        assert_eq!(
            t(Some("2024party"), &["party"], &[]),
            None,
            "a digit is a neighbour too"
        );
        // the first match is rejected (x before it), a later one overlapping it isn't
        assert_eq!(t(Some("xa-a-a"), &["a-a"], &[]), s("Has “a-a”"));
        assert_eq!(t(Some("xa-ab"), &["a-a"], &[]), None);
        assert_eq!(t(Some(""), &[], &["beach"]), s("No title to check"));
    }
}
