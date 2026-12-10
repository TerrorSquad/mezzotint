//! Installed plugins and grants on disk (M24 Task 4): `plugins/<id>.wasm` and `plugins.json`, per library, sealed
//! with its key, atomic, unknown keys kept; install checks before anything is written and never replaces another
//! plugin unasked; remove takes only what install wrote.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use mezzotint_core::key::{Key, KeyState};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::sealed::is_sealed;
use mezzotint_core::stored::{read_stored, write_stored};
use mezzotint_plugins::Permission;
use mezzotint_plugins::Undeclared;
use mezzotint_plugins::grants::{self, Damage, GrantsError, Installed, MAX_WASM};
use mezzotint_plugins::runtime::{LoadError, Runtime};

fn no_env(_: &str) -> Option<String> {
    None
}

/// An empty library in a temp folder, keyed when `key` is given (its `key-check` written with it).
fn library(key: Option<&Key>) -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    if let Some(k) = key {
        write_stored(&data.join("key-check"), mezzotint_core::key::CHECK_TEXT, Some(k)).unwrap();
    }
    (d, data)
}

fn open(data: &Path, key: Option<Key>) -> Result<OpenLibrary, LibraryError> {
    OpenLibrary::open(data.to_path_buf(), &no_env, key)
}

fn same(k: &Key) -> Key {
    Key::parse(&k.to_text()).unwrap()
}

/// A component with a manifest of `id`, `version` and `permissions`, and the component `imports` given.
fn component(id: &str, version: &str, permissions: &[&str], imports: &str) -> Vec<u8> {
    let asked: Vec<String> = permissions.iter().map(|p| format!("\\\"{p}\\\"")).collect();
    let manifest = format!(
        r#"id = \"{id}\"\nname = \"Test\"\nversion = \"{version}\"\npermissions = [{}]\n"#,
        asked.join(", ")
    );
    wat::parse_str(format!(
        r#"(component (@custom "mezzotint-plugin" "{manifest}") {imports})"#
    ))
    .unwrap()
}

fn set(ps: &[Permission]) -> BTreeSet<Permission> {
    ps.iter().copied().collect()
}

fn install(rt: &Runtime, lib: &OpenLibrary, bytes: Vec<u8>, granted: &[Permission]) {
    grants::install(rt, bytes)
        .unwrap()
        .commit(lib, &set(granted), false)
        .unwrap();
}

fn own(data: &Path) -> PathBuf {
    data.join("mezzotint")
}

#[test]
fn install_writes_sealed_with_key() {
    let rt = Runtime::new().unwrap();
    let key = Key::generate();
    let (_d, data) = library(Some(&key));
    let lib = open(&data, Some(same(&key))).unwrap();
    let wasm = component("tidy", "1.0.0", &["library.read", "library.write"], "");
    install(&rt, &lib, wasm.clone(), &[Permission::LibraryRead]);
    let file = std::fs::read(own(&data).join("plugins/tidy.wasm")).unwrap();
    let list = std::fs::read(own(&data).join("plugins.json")).unwrap();
    assert!(is_sealed(&file) && is_sealed(&list), "both sealed");
    assert!(!list.windows(4).any(|w| w == b"tidy"), "no id in clear");
    assert_eq!(
        read_stored(&own(&data).join("plugins/tidy.wasm"), Some(&key)).unwrap(),
        wasm
    );
    let installed = Installed::read(&lib).unwrap();
    let p = installed.get("tidy").unwrap();
    assert_eq!(p.version, "1.0.0");
    assert!(p.on && p.damage.is_none());
    assert_eq!(p.asked, set(&[Permission::LibraryRead, Permission::LibraryWrite]));
    assert_eq!(p.granted, set(&[Permission::LibraryRead]), "only what was granted");
    assert_eq!(Installed::bytes(&lib, "tidy").unwrap(), wasm);
    // no temp file left beside either
    for dir in [own(&data), own(&data).join("plugins")] {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            assert!(!e.file_name().to_string_lossy().ends_with(".tmp"));
        }
    }
}

#[test]
fn install_plain_without_key() {
    let rt = Runtime::new().unwrap();
    let (_d, data) = library(None);
    let lib = open(&data, None).unwrap();
    let wasm = component("tidy", "1.0.0", &["ui.menu"], "");
    install(&rt, &lib, wasm.clone(), &[Permission::UiMenu, Permission::LibraryWrite]);
    assert_eq!(
        std::fs::read(own(&data).join("plugins/tidy.wasm")).unwrap(),
        wasm,
        "byte for byte"
    );
    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(own(&data).join("plugins.json")).unwrap()).unwrap();
    assert_eq!(v["plugins"][0]["id"], "tidy");
    assert_eq!(
        v["plugins"][0]["granted"],
        serde_json::json!(["ui.menu"]),
        "never more than asked"
    );
}

#[test]
fn checked_before_anything_is_written() {
    let rt = Runtime::new().unwrap();
    let (_d, data) = library(None);
    let lib = open(&data, None).unwrap();
    assert!(matches!(
        grants::install(&rt, vec![0; MAX_WASM + 1]),
        Err(GrantsError::TooLarge)
    ));
    assert!(matches!(
        grants::install(&rt, b"\0asm junk".to_vec()),
        Err(GrantsError::Load(LoadError::NotComponent))
    ));
    // checking writes nothing; a pending install dropped writes nothing either
    drop(grants::install(&rt, component("tidy", "1", &[], "")).unwrap());
    assert!(!own(&data).join("plugins").exists() && !own(&data).join("plugins.json").exists());
    drop(lib);
}

#[test]
fn undeclared_import_refused() {
    let rt = Runtime::new().unwrap();
    let (_d, data) = library(None);
    let _lib = open(&data, None).unwrap();
    let import = r#"(import "mezzotint:plugin/library@0.1.0" (instance))"#;
    let err = grants::install(&rt, component("peek", "1", &[], import)).err().unwrap();
    assert!(
        matches!(err, GrantsError::Load(LoadError::Import(Undeclared::NotDeclared { permission, .. }))
            if permission == Permission::LibraryRead),
        "{err:?}"
    );
    // declared, it installs
    grants::install(&rt, component("peek", "1", &["library.read"], import)).unwrap();
    assert!(!own(&data).join("plugins").exists());
}

#[test]
fn second_plugin_with_same_id_refused_unless_update() {
    let rt = Runtime::new().unwrap();
    let (_d, data) = library(None);
    let lib = open(&data, None).unwrap();
    let first = component("tidy", "1.0.0", &[], "");
    install(&rt, &lib, first.clone(), &[]);
    let other = component("tidy", "2.0.0", &[], "");
    let err = grants::install(&rt, other.clone())
        .unwrap()
        .commit(&lib, &set(&[]), false);
    assert!(matches!(err, Err(GrantsError::Exists(id)) if id == "tidy"));
    assert_eq!(
        std::fs::read(own(&data).join("plugins/tidy.wasm")).unwrap(),
        first,
        "untouched"
    );
    // a component in its file that no entry lists is another plugin's too
    std::fs::write(own(&data).join("plugins/stray.wasm"), b"someone else's").unwrap();
    let err = grants::install(&rt, component("stray", "1", &[], ""))
        .unwrap()
        .commit(&lib, &set(&[]), false);
    assert!(matches!(err, Err(GrantsError::Exists(_))));
    assert_eq!(
        std::fs::read(own(&data).join("plugins/stray.wasm")).unwrap(),
        b"someone else's"
    );
    // confirmed, it replaces
    grants::install(&rt, other.clone())
        .unwrap()
        .commit(&lib, &set(&[]), true)
        .unwrap();
    assert_eq!(Installed::read(&lib).unwrap().get("tidy").unwrap().version, "2.0.0");
    assert_eq!(Installed::read(&lib).unwrap().plugins.len(), 1);
}

#[test]
fn update_drops_grants_not_asked() {
    let rt = Runtime::new().unwrap();
    let (_d, data) = library(None);
    let lib = open(&data, None).unwrap();
    let v1 = component("tidy", "1", &["library.read", "pictures.read"], "");
    install(&rt, &lib, v1, &[Permission::LibraryRead, Permission::PicturesRead]);
    grants::set_on(&lib, "tidy", false).unwrap();
    let v2 = grants::install(&rt, component("tidy", "2", &["library.read", "ui.menu"], "")).unwrap();
    let installed = Installed::read(&lib).unwrap();
    let carried = v2.carried(&installed);
    assert_eq!(
        carried,
        set(&[Permission::LibraryRead]),
        "pictures.read isn't asked any more"
    );
    // ui.menu is new: asked again, so not carried; the owner's answer here is no
    v2.commit(&lib, &carried, true).unwrap();
    let p = Installed::read(&lib).unwrap().get("tidy").unwrap().clone();
    assert_eq!(p.granted, set(&[Permission::LibraryRead]));
    assert_eq!(p.asked, set(&[Permission::LibraryRead, Permission::UiMenu]));
    assert!(!p.on, "an update keeps it off");
}

#[test]
fn grant_and_revoke() {
    let rt = Runtime::new().unwrap();
    let (_d, data) = library(None);
    let lib = open(&data, None).unwrap();
    install(&rt, &lib, component("tidy", "1", &["library.read"], ""), &[]);
    assert!(
        Installed::read(&lib).unwrap().get("tidy").unwrap().granted.is_empty(),
        "nothing by default"
    );
    grants::grant(&lib, "tidy", Permission::LibraryRead).unwrap();
    assert!(matches!(
        grants::grant(&lib, "tidy", Permission::LibraryWrite),
        Err(GrantsError::NotAsked(Permission::LibraryWrite))
    ));
    assert_eq!(
        Installed::read(&lib).unwrap().get("tidy").unwrap().granted,
        set(&[Permission::LibraryRead])
    );
    grants::revoke(&lib, "tidy", Permission::LibraryRead).unwrap();
    assert!(Installed::read(&lib).unwrap().get("tidy").unwrap().granted.is_empty());
    assert!(matches!(
        grants::set_on(&lib, "nobody", true),
        Err(GrantsError::NotInstalled(_))
    ));
}

#[test]
fn digest_mismatch_is_damaged() {
    let rt = Runtime::new().unwrap();
    let (_d, data) = library(None);
    let lib = open(&data, None).unwrap();
    install(&rt, &lib, component("tidy", "1", &[], ""), &[]);
    install(&rt, &lib, component("gone", "1", &[], ""), &[]);
    std::fs::write(own(&data).join("plugins/tidy.wasm"), component("tidy", "6", &[], "")).unwrap();
    std::fs::remove_file(own(&data).join("plugins/gone.wasm")).unwrap();
    // an entry that doesn't read is listed, damaged; the others still read
    let mut v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(own(&data).join("plugins.json")).unwrap()).unwrap();
    v["plugins"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({ "id": "odd", "on": "yes" }));
    std::fs::write(own(&data).join("plugins.json"), serde_json::to_vec(&v).unwrap()).unwrap();
    let installed = Installed::read(&lib).unwrap();
    assert_eq!(installed.get("tidy").unwrap().damage, Some(Damage::Digest));
    assert_eq!(installed.get("gone").unwrap().damage, Some(Damage::Missing));
    assert_eq!(installed.get("odd").unwrap().damage, Some(Damage::Entry));
    assert!(
        matches!(Installed::bytes(&lib, "tidy"), Err(GrantsError::Damaged)),
        "never compiled"
    );
}

#[test]
fn unknown_keys_kept() {
    let rt = Runtime::new().unwrap();
    let (_d, data) = library(None);
    let lib = open(&data, None).unwrap();
    install(&rt, &lib, component("tidy", "1", &["library.read"], ""), &[]);
    let path = own(&data).join("plugins.json");
    let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    v["later"] = serde_json::json!({ "x": 1 });
    v["plugins"][0]["laterKey"] = serde_json::json!(["example.org"]);
    std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    grants::grant(&lib, "tidy", Permission::LibraryRead).unwrap();
    grants::set_on(&lib, "tidy", false).unwrap();
    grants::install(&rt, component("tidy", "2", &["library.read"], ""))
        .unwrap()
        .commit(&lib, &set(&[Permission::LibraryRead]), true)
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(v["later"], serde_json::json!({ "x": 1 }));
    assert_eq!(v["plugins"][0]["laterKey"], serde_json::json!(["example.org"]));
    assert_eq!(v["plugins"][0]["version"], "2");
    // a file that isn't shaped is an error, never replaced
    std::fs::write(&path, b"[1, 2]").unwrap();
    assert!(Installed::read(&lib).is_err());
    assert!(grants::set_on(&lib, "tidy", true).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"[1, 2]");
}

#[test]
fn remove_only_ours() {
    let rt = Runtime::new().unwrap();
    let (_d, data) = library(None);
    let lib = open(&data, None).unwrap();
    install(&rt, &lib, component("tidy", "1", &[], ""), &[]);
    install(&rt, &lib, component("keep", "1", &[], ""), &[]);
    std::fs::write(own(&data).join("plugins/notes.txt"), b"the owner's").unwrap();
    grants::remove(&lib, "tidy").unwrap();
    let mut left: Vec<String> = std::fs::read_dir(own(&data).join("plugins"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, ["keep.wasm", "notes.txt"]);
    let installed = Installed::read(&lib).unwrap();
    assert!(installed.get("tidy").is_none() && installed.get("keep").is_some());
    // not installed: nothing removed, even a file under its name
    std::fs::write(own(&data).join("plugins/loose.wasm"), b"x").unwrap();
    assert!(matches!(
        grants::remove(&lib, "loose"),
        Err(GrantsError::NotInstalled(_))
    ));
    assert!(own(&data).join("plugins/loose.wasm").exists());
    // names never leave the folder
    assert!(lib.read_plugin_file("../prefs").is_err());
}

/// The format rule: without the key, or with a wrong one, nothing opens and nothing is written; a `plugins.json`
/// sealed under another key reads as an error, never as no plugins, and is never replaced.
#[test]
fn wrong_key_opens_nothing_writes_nothing() {
    let rt = Runtime::new().unwrap();
    let key = Key::generate();
    let (_d, data) = library(Some(&key));
    {
        let lib = open(&data, Some(same(&key))).unwrap();
        install(&rt, &lib, component("tidy", "1", &[], ""), &[]);
    }
    let path = own(&data).join("plugins.json");
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        open(&data, None),
        Err(LibraryError::Locked(KeyState::Missing))
    ));
    assert!(matches!(
        open(&data, Some(Key::generate())),
        Err(LibraryError::Locked(KeyState::Wrong))
    ));
    // a list sealed under another key, in a library this key opens
    write_stored(&path, br#"{"plugins":[]}"#, Some(&Key::generate())).unwrap();
    let foreign = std::fs::read(&path).unwrap();
    let lib = open(&data, Some(same(&key))).unwrap();
    assert!(matches!(Installed::read(&lib), Err(GrantsError::Library(_))));
    let err = grants::install(&rt, component("more", "1", &[], ""))
        .unwrap()
        .commit(&lib, &set(&[]), false);
    assert!(err.is_err());
    assert!(grants::remove(&lib, "tidy").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), foreign, "never replaced");
    assert!(!own(&data).join("plugins/more.wasm").exists(), "nothing written");
    assert!(own(&data).join("plugins/tidy.wasm").exists());
    assert_ne!(before, foreign);
}
