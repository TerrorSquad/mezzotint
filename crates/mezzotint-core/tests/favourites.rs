//! A favourites folder's file on disk: saved and read back in folder order, set aside when it can't be read back,
//! sealed with a keyed name, listed newest first, forgotten and restored.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::favourites::state::{
    folder_file, forget_folder_file, list_folders, load_folder, restore_folder_file, save_folder,
};
use mezzotint_core::download::favourites::{FolderState, Photo, Walk};
use mezzotint_core::key::Key;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::ports::favourites::{Gallery, Holds};
use mezzotint_core::ports::list_pages::{ListPage, list_page_of};
use mezzotint_core::sealed::seal;
use std::path::PathBuf;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
const F1: &str = "https://www.example.com/showfavorites.php?userid=1&folderid=2";
const F2: &str = "https://www.example.com/organizer/7/name";

fn no_env(_: &str) -> Option<String> {
    None
}

fn open(keyed: bool) -> (tempfile::TempDir, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("images")).unwrap();
    let key = keyed.then(|| Key::parse(K1).unwrap());
    if let Some(k) = &key {
        std::fs::write(
            d.path().join("key-check"),
            seal(mezzotint_core::key::CHECK_TEXT, k.content()),
        )
        .unwrap();
    }
    let lib = OpenLibrary::open(d.path().to_path_buf(), &no_env, key).unwrap();
    (d, lib)
}

fn kind(url: &str) -> &'static ListPage {
    list_page_of(url).unwrap()
}

fn photo(n: u32, gallery: Option<u32>) -> (String, Photo) {
    let url = format!("https://www.example.com/photo/{n}");
    let p = Photo {
        url: url.clone(),
        gallery: gallery.map(|g| Gallery {
            url: format!("https://www.example.com/gallery/{g}"),
            title: Some(format!("G{g}")),
        }),
        failed: None,
        suspect: None,
    };
    (url, p)
}

fn state(url: &str) -> FolderState {
    FolderState {
        url: url.into(),
        // not in key order, to show the order is kept
        photos: [photo(9, Some(1)), photo(2, Some(1)), photo(5, Some(3)), photo(1, None)]
            .into_iter()
            .collect(),
        walk: Some(Walk {
            todo: vec![format!("{url}&page=3")],
            seen: vec![url.into(), format!("{url}&page=2")],
            photos: vec!["https://www.example.com/photo/9".into()],
            pages: 2,
            zero: false,
            empties: Vec::new(),
            hole: None,
        }),
        stopped_on: Some([("https://www.example.com/photo/1".to_string(), "refused".to_string())].into()),
        holds: Some(Holds::Photos),
        ..FolderState::default()
    }
}

#[test]
fn load_save_round_trip() {
    let (_d, lib) = open(false);
    let (fresh, problem) = load_folder(&lib, F1, kind(F1)).unwrap();
    assert_eq!((fresh.url.as_str(), fresh.photos.len(), problem), (F1, 0, None));
    let s = state(F1);
    save_folder(&lib, F1, kind(F1), &s).unwrap();
    let (back, problem) = load_folder(&lib, F1, kind(F1)).unwrap();
    assert_eq!(problem, None);
    assert_eq!(back, s);
    let keys: Vec<&str> = back.photos.keys().map(|k| k.rsplit('/').next().unwrap()).collect();
    assert_eq!(keys, ["9", "2", "5", "1"], "folder order kept");
    let file = folder_file(&lib, F1).unwrap();
    assert_eq!(file.parent().unwrap(), lib.paths().own_dir.join("favourites"));
    assert!(
        file.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("example.com-_showfavorites.php-")
    );
    let raw = std::fs::read_to_string(&file).unwrap();
    assert!(
        !raw.contains('\n') && raw.contains("\"stoppedOn\""),
        "compact JSON in camelCase names"
    );
}

#[test]
fn corrupt_file_set_aside() {
    let (_d, lib) = open(false);
    let file = folder_file(&lib, F1).unwrap();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    for bad in ["{nope", r#"{"url":"x"}"#] {
        std::fs::write(&file, bad).unwrap();
        let (s, problem) = load_folder(&lib, F1, kind(F1)).unwrap();
        assert_eq!((s.url.as_str(), s.photos.len()), (F1, 0));
        let aside = PathBuf::from(format!("{}.corrupt", file.display()));
        let p = problem.unwrap();
        assert!(
            p.starts_with("What was read of this folder couldn't be read back ("),
            "{p}"
        );
        assert!(p.ends_with(&format!(
            "so it was set aside as {}. Carry on starts it afresh.",
            aside.display()
        )));
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), bad);
        assert!(!file.exists());
    }

    // the set-aside name is taken by a non-empty folder: the rename fails, so an error and the file stays
    let aside = PathBuf::from(format!("{}.corrupt", file.display()));
    std::fs::remove_file(&aside).unwrap();
    std::fs::create_dir_all(aside.join("full")).unwrap();
    std::fs::write(&file, "{nope").unwrap();
    assert!(load_folder(&lib, F1, kind(F1)).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{nope");
}

#[test]
fn folder_file_sealed_and_keyed() {
    let (d, lib) = open(true);
    let s = state(F1);
    save_folder(&lib, F1, kind(F1), &s).unwrap();
    let file = folder_file(&lib, F1).unwrap();
    let name = file.file_name().unwrap().to_str().unwrap().to_string();
    assert_eq!(
        name,
        format!(
            "{}.json",
            Key::parse(K1)
                .unwrap()
                .name_hmac(b"example.com-/showfavorites.php-folderid=2-userid=1")
        )
    );
    assert!(!name.contains("example"));
    let bytes = std::fs::read(&file).unwrap();
    assert!(bytes.starts_with(mezzotint_core::sealed::SEALED_MAGIC));
    assert_eq!(load_folder(&lib, F1, kind(F1)).unwrap().0, s);
    assert_eq!(list_folders(&lib).unwrap()[0].url, F1);

    // a file sealed with another key: an error, left as it is
    let other = seal(b"{\"url\":\"x\",\"photos\":{}}", Key::parse(K2).unwrap().content());
    std::fs::write(&file, &other).unwrap();
    assert!(load_folder(&lib, F1, kind(F1)).is_err());
    assert!(list_folders(&lib).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), other);
    let names: Vec<_> = std::fs::read_dir(d.path().join("mezzotint/favourites"))
        .unwrap()
        .collect();
    assert_eq!(names.len(), 1, "nothing set aside");
}

#[test]
fn list_folders_newest_first() {
    let (_d, lib) = open(false);
    assert!(list_folders(&lib).unwrap().is_empty(), "no folder yet");
    let mut first = state(F1);
    first.read_at = Some("2026-11-29T00:00:00.000Z".into());
    first.walk = None;
    save_folder(&lib, F1, kind(F1), &first).unwrap();
    save_folder(&lib, F2, kind(F2), &state(F2)).unwrap();
    // explicit times: F1 is older whatever the filesystem's clock resolution
    let now = std::time::SystemTime::now();
    let older = now - std::time::Duration::from_secs(10);
    let set = |url: &str, t| {
        let f = std::fs::File::options()
            .write(true)
            .open(folder_file(&lib, url).unwrap())
            .unwrap();
        f.set_modified(t).unwrap();
    };
    set(F1, older);
    set(F2, now);
    let dir = lib.paths().own_dir.join("favourites");
    std::fs::write(
        dir.join("stray.json"),
        r#"{"url":"https://a.example/gallery/1","photos":{}}"#,
    )
    .unwrap();
    std::fs::write(dir.join("bad.json"), "{nope").unwrap();
    std::fs::write(dir.join("x.json.forgotten"), "{}").unwrap();
    let got = list_folders(&lib).unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(
        (got[0].url.as_str(), got[0].what, got[0].folder.as_str()),
        (F2, "organizer", "organizer 7")
    );
    assert_eq!((got[0].photos, got[0].galleries, got[0].unfinished), (4, 2, true));
    assert_eq!(got[0].site, "example.com");
    assert_eq!(
        (got[1].url.as_str(), got[1].folder.as_str()),
        (F1, "userid 1, folderid 2")
    );
    assert_eq!(
        (got[1].unfinished, got[1].read_at.as_deref()),
        (false, Some("2026-11-29T00:00:00.000Z"))
    );
    assert_eq!(got[1].holds, Some(Holds::Photos));
    assert_eq!((got[0].changed_at, got[1].changed_at), (now, older));
}

#[test]
fn forget_and_restore() {
    let (_d, lib) = open(false);
    assert!(!forget_folder_file(&lib, F1), "nothing to forget");
    assert!(!restore_folder_file(&lib, F1), "nothing to restore");
    assert!(
        !forget_folder_file(&lib, "https://a.example/gallery/1"),
        "not a list page"
    );
    let s = state(F1);
    save_folder(&lib, F1, kind(F1), &s).unwrap();
    assert!(forget_folder_file(&lib, F1));
    let file = folder_file(&lib, F1).unwrap();
    assert!(PathBuf::from(format!("{}.forgotten", file.display())).exists());
    assert_eq!(
        load_folder(&lib, F1, kind(F1)).unwrap().0.photos.len(),
        0,
        "fresh after forget"
    );
    assert!(restore_folder_file(&lib, F1));
    assert_eq!(load_folder(&lib, F1, kind(F1)).unwrap().0, s);
    assert!(!restore_folder_file(&lib, F1));
}
