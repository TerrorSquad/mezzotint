#![allow(clippy::unwrap_used)]
use mezzotint_core::paths::{config_dir, forget_data_dir, remember_data_dir};
use mezzotint_core::recents::{FILE, KEPT, forget, moved, note_opened, read, same_library};
use std::path::{Path, PathBuf};

fn home() -> (tempfile::TempDir, impl Fn(&str) -> Option<String> + Clone) {
    let home = tempfile::tempdir().unwrap();
    let h = home.path().to_string_lossy().into_owned();
    let env = move |k: &str| match k {
        "HOME" => Some(h.clone()),
        "XDG_CONFIG_HOME" => Some(format!("{h}/.config")),
        _ => None,
    };
    (home, env)
}

fn file(env: &impl Fn(&str) -> Option<String>) -> PathBuf {
    config_dir(env).unwrap().join("mezzotint").join(FILE)
}

fn paths(env: &impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    read(env).into_iter().map(|r| r.path).collect()
}

#[test]
fn note_keeps_ten_newest_first() {
    let (_h, env) = home();
    for n in 0..12u64 {
        note_opened(&env, Path::new(&format!("/lib/{n}")), n % 2 == 0, n).unwrap();
    }
    let rows = read(&env);
    assert_eq!(rows.len(), KEPT);
    assert_eq!(rows[0].path, Path::new("/lib/11"));
    assert_eq!(rows[9].path, Path::new("/lib/2"));
    assert!(rows[1].encrypted && !rows[0].encrypted);
    // a repeat moves to the top, one row, the newest time
    note_opened(&env, Path::new("/lib/5"), false, 100).unwrap();
    let rows = read(&env);
    assert_eq!(rows.len(), KEPT);
    assert_eq!(rows[0].path, Path::new("/lib/5"));
    assert_eq!(rows[0].last_opened_ms, 100);
    assert_eq!(rows.iter().filter(|r| r.path == Path::new("/lib/5")).count(), 1);
}

#[test]
fn damaged_or_foreign_file_reads_empty() {
    let (_h, env) = home();
    let f = file(&env);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    for text in [
        "not json",
        r#"{"libraries":[{"path":"/a","id":null,"encrypted":false,"lastOpened":1}]}"#,
    ] {
        std::fs::write(&f, text).unwrap();
        assert!(read(&env).is_empty(), "{text}");
    }
    note_opened(&env, Path::new("/lib/a"), false, 1).unwrap();
    assert_eq!(paths(&env), [PathBuf::from("/lib/a")]);
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(text.contains(r#""marker": "mezzotint""#), "{text}");
    assert!(text.contains(r#""lastOpened": 1"#), "{text}");
}

#[test]
fn forget_takes_one_row() {
    let (_h, env) = home();
    let lib = tempfile::tempdir().unwrap();
    note_opened(&env, lib.path(), false, 1).unwrap();
    note_opened(&env, Path::new("/lib/b"), false, 2).unwrap();
    forget(&env, lib.path()).unwrap();
    assert_eq!(paths(&env), [PathBuf::from("/lib/b")]);
    assert!(lib.path().is_dir(), "the folder is never touched");
    forget(&env, Path::new("/lib/b")).unwrap();
    assert!(!file(&env).exists(), "emptied: the file goes");
}

#[test]
fn moved_rewrites_the_path() {
    let (_h, env) = home();
    note_opened(&env, Path::new("/lib/old"), true, 1).unwrap();
    note_opened(&env, Path::new("/lib/b"), false, 2).unwrap();
    moved(&env, Path::new("/lib/old"), Path::new("/lib/new")).unwrap();
    assert_eq!(paths(&env), [PathBuf::from("/lib/b"), PathBuf::from("/lib/new")]);
    assert!(read(&env)[1].encrypted);
}

#[cfg(unix)]
#[test]
fn file_is_0600() {
    use std::os::unix::fs::PermissionsExt;
    let (_h, env) = home();
    note_opened(&env, Path::new("/lib/a"), false, 1).unwrap();
    let mode = std::fs::metadata(file(&env)).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn start_over_takes_this_librarys_row() {
    let (_h, env) = home();
    let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    note_opened(&env, b.path(), false, 1).unwrap();
    note_opened(&env, a.path(), false, 2).unwrap();
    remember_data_dir(&env, a.path()).unwrap();
    forget_data_dir(&env, a.path()).unwrap();
    assert_eq!(paths(&env), [b.path().to_path_buf()], "another library's row stays");
    remember_data_dir(&env, b.path()).unwrap();
    forget_data_dir(&env, b.path()).unwrap();
    assert!(!file(&env).exists(), "its only row: the file goes");
    assert!(!file(&env).parent().unwrap().exists(), "and the emptied folder");
}

#[test]
fn same_library_by_id() {
    let lib = tempfile::tempdir().unwrap();
    // no id on either side: can't tell, counts as the same
    assert!(same_library(None, lib.path()));
    assert!(same_library(Some("00112233445566778899aabbccddeeff"), lib.path()));
    let id = mezzotint_core::backup::library_id_made(lib.path()).unwrap();
    assert!(same_library(Some(&id), lib.path()));
    assert!(!same_library(Some("00112233445566778899aabbccddeeff"), lib.path()));
    // moved: the file names the old folder, the id is still known
    let to = tempfile::tempdir().unwrap();
    let moved_to = to.path().join("moved");
    std::fs::rename(lib.path(), &moved_to).unwrap();
    assert!(same_library(Some(&id), &moved_to));
    std::fs::rename(&moved_to, lib.path()).unwrap();
}
