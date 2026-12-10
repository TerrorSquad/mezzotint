#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::key::*;
use mezzotint_core::sealed::seal;
use std::path::{Path, PathBuf};

// 32 bytes 0..31 as base64, and one with high bytes so the last-char bits matter.
const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";

// Non-canonical: the spare bits of the last character are set.
const K3: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA/=";

fn hex(b: &[u8]) -> String {
    b.iter().fold(String::new(), |s, x| s + &format!("{x:02x}"))
}

// Fixed values: a library's keyed names and its index key are derived this way, so a change here breaks every
// encrypted library already made.
#[test]
fn sub_keys_are_fixed() {
    for (k, content, db) in [
        (
            K1,
            "ea4972b8ed75cb904f0f4428fda5a4d945a21b32e560ae83cb3d95be28222327",
            "372e33c2e35b6b6265c99ff9e1ab7503b6c16f68537ff222e130a3a6039b06ee",
        ),
        (
            K2,
            "41e4dde07a8f0ede621a49badfc930925637ce2d0a6eaff115736dc3079ac3ae",
            "359778035e14106334780e12ed5fc7f929f9185cb1b638e10534918a86ebff64",
        ),
        (
            K3,
            "42f9375f08fe46e1f86aa8cb492b2a5fbbab44581519c3110fdff11be4a4e392",
            "584d6f4bce677a6ce28218ddd5b26f732825055ce1f9115c7199afab33ff1403",
        ),
    ] {
        let key = Key::parse(k).unwrap();
        assert_eq!(hex(key.content()), content);
        assert_eq!(key.db_hex().to_string(), db);
    }
}

#[test]
fn name_hmac_and_content_id_are_fixed() {
    let big = vec![0xff; 30_000];
    let inputs: [&[u8]; 4] = [b"", b"a", b"hello mezzotint", &big];
    for (k, want) in [
        (
            Some(K1),
            ["8d8ef45903b1", "deccef5e451d", "a44273601e2c", "38d9dcdd1f48"],
        ),
        (
            Some(K2),
            ["1b44efeb62fa", "b2d44f60a231", "3a98156c7b86", "925e685da705"],
        ),
        (None, ["da39a3ee5e6b", "86f7e437faa5", "071fee228a9d", "46f414fad4a7"]),
    ] {
        let key = k.map(|k| Key::parse(k).unwrap());
        let ids: Vec<_> = inputs.iter().map(|i| content_id(i, key.as_ref())).collect();
        assert_eq!(ids, want);
        if let Some(key) = &key {
            let h: Vec<_> = inputs.iter().map(|i| key.name_hmac(i)).collect();
            assert_eq!(h, want);
        }
    }
}

#[test]
fn parse_rejects_bad_keys() {
    for bad in [
        "",
        "abc",
        &K1[..43],
        &format!("{K1}A"),
        &K1.replace('=', "A"),
        &K1.replace('A', "-"),
        "=".repeat(44).as_str(),
    ] {
        assert!(Key::parse(bad).is_err(), "{bad}");
    }
    assert!(Key::parse(&format!("  {K1}\n")).is_ok());
    assert_eq!(format!("{:?}", Key::parse(K1).unwrap()), "Key(..)");
}

fn write_check(dir: &Path, key: &Key) {
    std::fs::write(
        dir.join("key-check"),
        seal(mezzotint_core::key::CHECK_TEXT, key.content()),
    )
    .unwrap();
}

#[test]
fn key_state_all_four() {
    let (k1, k2) = (Key::parse(K1).unwrap(), Key::parse(K2).unwrap());
    let d = tempfile::tempdir().unwrap();
    assert_eq!(key_state(d.path(), Some(&k1)), KeyState::Off);
    assert_eq!(key_state(d.path(), None), KeyState::Off);
    write_check(d.path(), &k1);
    assert_eq!(key_state(d.path(), Some(&k1)), KeyState::Ok);
    assert_eq!(key_state(d.path(), None), KeyState::Missing);
    assert_eq!(key_state(d.path(), Some(&k2)), KeyState::Wrong);
    // Sealed text that isn't the check text, and a plain file, are wrong too.
    std::fs::write(d.path().join("key-check"), seal(b"other", k1.content())).unwrap();
    assert_eq!(key_state(d.path(), Some(&k1)), KeyState::Wrong);
    std::fs::write(d.path().join("key-check"), b"plain").unwrap();
    assert_eq!(key_state(d.path(), Some(&k1)), KeyState::Wrong);
    // Not a file at all: a read error other than "missing" is wrong, never off.
    std::fs::remove_file(d.path().join("key-check")).unwrap();
    std::fs::create_dir(d.path().join("key-check")).unwrap();
    assert_eq!(key_state(d.path(), Some(&k1)), KeyState::Wrong);
}

/// A key-check written earlier (tests/fixtures/key-check-k1, sealed under K1 by `fixtures_write`) still opens.
#[test]
fn existing_key_check_opens() {
    let d = tempfile::tempdir().unwrap();
    std::fs::copy(common::fixture("key-check-k1"), d.path().join("key-check")).unwrap();
    assert_eq!(key_state(d.path(), Some(&Key::parse(K1).unwrap())), KeyState::Ok);
    assert_eq!(key_state(d.path(), Some(&Key::parse(K2).unwrap())), KeyState::Wrong);
}

fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            let b = std::fs::read(&p).unwrap_or_default();
            (p, b)
        })
        .collect();
    v.sort();
    v
}

#[test]
fn wrong_key_writes_nothing() {
    let d = tempfile::tempdir().unwrap();
    write_check(d.path(), &Key::parse(K1).unwrap());
    let before = snapshot(d.path());
    let k2 = Key::parse(K2).unwrap();
    assert_eq!(key_state(d.path(), Some(&k2)), KeyState::Wrong);
    assert_eq!(key_state(d.path(), None), KeyState::Missing);
    assert_eq!(snapshot(d.path()), before);
}

#[test]
fn env_file_parsing() {
    let d = tempfile::tempdir().unwrap();
    let app = d.path().join("app");
    std::fs::create_dir(&app).unwrap();
    let want = Key::parse(K1).unwrap().db_hex();
    let found = |env: &[(&str, String)], app: Option<&Path>| {
        find_key(&|n| env.iter().find(|(k, _)| *k == n).map(|(_, v)| v.clone()), app).map(|k| k.db_hex())
    };
    let dotenv = |text: &str| {
        std::fs::write(app.join(".env"), text).unwrap();
        found(&[], Some(&app))
    };
    let w = Some(want.clone());
    assert_eq!(dotenv(&format!("MEZZOTINT_KEY={K1}\n")), w);
    assert_eq!(dotenv(&format!("X=1\r\nexport MEZZOTINT_KEY = {K1}\r\n")), w);
    assert_eq!(dotenv(&format!("MEZZOTINT_KEY=\"{K1}\" # note\n")), w);
    assert_eq!(dotenv(&format!("MEZZOTINT_KEY='{K1}'")), w);
    assert_eq!(dotenv(&format!("  MEZZOTINT_KEY={K1}   # why")), w);
    assert_eq!(dotenv(&format!("MEZZOTINT_KEY={K1}#nospace")), None);
    assert_eq!(dotenv(&format!("# MEZZOTINT_KEY={K1}")), None);
    assert_eq!(dotenv(&format!("NOT_MEZZOTINT_KEY={K1}")), None);
    // The first MEZZOTINT_KEY line decides, even when empty.
    assert_eq!(dotenv(&format!("MEZZOTINT_KEY=\nMEZZOTINT_KEY={K1}")), None);
    assert_eq!(dotenv("MEZZOTINT_KEY=garbage"), None);
    // A byte order mark at the start (skipped), and a bad UTF-8 byte elsewhere (read lossily).
    assert_eq!(dotenv(&format!("\u{feff}MEZZOTINT_KEY={K1}\n")), w);
    std::fs::write(
        app.join(".env"),
        [b"X=\xff\n".as_slice(), format!("MEZZOTINT_KEY={K1}").as_bytes()].concat(),
    )
    .unwrap();
    assert_eq!(found(&[], Some(&app)), w);

    // Order: env var, then MEZZOTINT_ENV_FILE alone (not .env), then .env.
    std::fs::write(app.join(".env"), format!("MEZZOTINT_KEY={K1}")).unwrap();
    let other = d.path().join("other.env");
    std::fs::write(&other, format!("MEZZOTINT_KEY={K2}")).unwrap();
    let file = ("MEZZOTINT_ENV_FILE", other.to_str().unwrap().to_string());
    let k2 = Key::parse(K2).unwrap().db_hex();
    assert_eq!(found(std::slice::from_ref(&file), Some(&app)), Some(k2));
    assert_eq!(found(&[file, ("MEZZOTINT_KEY", K1.to_string())], Some(&app)), w);
    // An invalid MEZZOTINT_KEY is skipped: the file's key is used. None valid: no key.
    assert_eq!(found(&[("MEZZOTINT_KEY", "bad".to_string())], Some(&app)), w);
    std::fs::write(app.join(".env"), "MEZZOTINT_KEY=garbage").unwrap();
    assert_eq!(found(&[("MEZZOTINT_KEY", "bad".to_string())], Some(&app)), None);
    assert_eq!(found(&[], None), None);
}
