#![allow(clippy::unwrap_used)]

use stillroom_core::key::Key;
use stillroom_core::sealed::{is_sealed, seal};
use stillroom_core::stored::*;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";

#[test]
fn plain_and_sealed_read() {
    let d = tempfile::tempdir().unwrap();
    let key = Key::parse(K1).unwrap();
    let p = d.path().join("a");
    std::fs::write(&p, b"plain").unwrap();
    assert_eq!(read_stored(&p, None).unwrap(), b"plain");
    assert_eq!(read_stored(&p, Some(&key)).unwrap(), b"plain");
    std::fs::write(&p, seal(b"secret", key.content())).unwrap();
    assert_eq!(read_stored(&p, Some(&key)).unwrap(), b"secret");
    assert!(matches!(read_stored(&p, None), Err(StoredError::Sealed)));
    let wrong = Key::parse(K2).unwrap();
    assert!(matches!(read_stored(&p, Some(&wrong)), Err(StoredError::Unseal(_))));
}

#[test]
fn json_fallback_rules() {
    let d = tempfile::tempdir().unwrap();
    let key = Key::parse(K1).unwrap();
    let p = d.path().join("a.json");
    assert_eq!(read_stored_json(&p, None, 7).unwrap(), 7); // missing
    std::fs::write(&p, b"{nope").unwrap();
    assert_eq!(read_stored_json(&p, None, 7).unwrap(), 7); // bad JSON
    std::fs::write(&p, seal(b"5", key.content())).unwrap();
    assert_eq!(read_stored_json(&p, Some(&key), 7).unwrap(), 5);
    let wrong = Key::parse(K2).unwrap();
    assert!(read_stored_json(&p, Some(&wrong), 7).is_err()); // wrong key
    assert!(read_stored_json(&p, None, 7).is_err()); // no key
    assert!(read_stored_json(d.path(), None, 7).is_err()); // a directory
}

#[test]
fn write_is_atomic_and_sealed_with_key() {
    let d = tempfile::tempdir().unwrap();
    let key = Key::parse(K1).unwrap();
    let p = d.path().join("a");
    write_stored(&p, b"one", None).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"one");
    write_stored(&p, b"two", Some(&key)).unwrap();
    let raw = std::fs::read(&p).unwrap();
    assert!(is_sealed(&raw));
    assert_eq!(read_stored(&p, Some(&key)).unwrap(), b"two");
    assert_eq!(stored_size(&p).unwrap(), 3);
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1); // no temp left
}

#[test]
fn failed_write_leaves_no_temp() {
    let d = tempfile::tempdir().unwrap();
    let target = d.path().join("dir");
    std::fs::create_dir(&target).unwrap(); // renaming a file over a directory fails
    assert!(write_stored(&target, b"x", None).is_err());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
}
