#![allow(clippy::unwrap_used)]
use crate::common;

use std::path::{Path, PathBuf};
use stillroom_core::key::*;
use stillroom_core::sealed::seal;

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
            "24d87ce37bafac8f4a569b2fecf41c6b3bb0a2dc88707a20d5a27d3504dd8e5f",
            "e62c5f4c2247fb2e821e5d915b37c2b90fccda3c5f4f9676da4692cec8fbe11b",
        ),
        (
            K2,
            "f00a1c49fbc4ec120a27175611a6ad797545386042879be3b6b5b4036c72c92f",
            "2f39f476cd0e1ee5bf4b664c4353fcb145de279e56276c251cbaa0db46ed47af",
        ),
        (
            K3,
            "edf3a911d3ddd117681e325225ddf8793dacc711adb3784ae6c3a07b12ab2112",
            "74da3a9961995880731163d6b035dd28bbdc4cbc5d877c3009371b272499b68f",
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
    let inputs: [&[u8]; 4] = [b"", b"a", b"hello stillroom", &big];
    for (k, want) in [
        (
            Some(K1),
            ["beada5209312", "683cd6e7fa32", "99b2967136d8", "04db72713199"],
        ),
        (
            Some(K2),
            ["cef7a800258b", "76aa5599081c", "c7fffee0fa6e", "4f92ac2fe57e"],
        ),
        (None, ["da39a3ee5e6b", "86f7e437faa5", "e66455b1c831", "46f414fad4a7"]),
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
    std::fs::write(dir.join("key-check"), seal(b"stillroom-key-check-v1", key.content())).unwrap();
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

/// A key-check written earlier (tests/fixtures/key-check-k1, sealed under K1) still opens.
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
    assert_eq!(dotenv(&format!("STILLROOM_KEY={K1}\n")), w);
    assert_eq!(dotenv(&format!("X=1\r\nexport STILLROOM_KEY = {K1}\r\n")), w);
    assert_eq!(dotenv(&format!("STILLROOM_KEY=\"{K1}\" # note\n")), w);
    assert_eq!(dotenv(&format!("STILLROOM_KEY='{K1}'")), w);
    assert_eq!(dotenv(&format!("  STILLROOM_KEY={K1}   # why")), w);
    assert_eq!(dotenv(&format!("STILLROOM_KEY={K1}#nospace")), None);
    assert_eq!(dotenv(&format!("# STILLROOM_KEY={K1}")), None);
    assert_eq!(dotenv(&format!("NOT_STILLROOM_KEY={K1}")), None);
    // The first STILLROOM_KEY line decides, even when empty.
    assert_eq!(dotenv(&format!("STILLROOM_KEY=\nSTILLROOM_KEY={K1}")), None);
    assert_eq!(dotenv("STILLROOM_KEY=garbage"), None);
    // A byte order mark at the start (skipped), and a bad UTF-8 byte elsewhere (read lossily).
    assert_eq!(dotenv(&format!("\u{feff}STILLROOM_KEY={K1}\n")), w);
    std::fs::write(
        app.join(".env"),
        [b"X=\xff\n".as_slice(), format!("STILLROOM_KEY={K1}").as_bytes()].concat(),
    )
    .unwrap();
    assert_eq!(found(&[], Some(&app)), w);

    // Order: env var, then STILLROOM_ENV_FILE alone (not .env), then .env.
    std::fs::write(app.join(".env"), format!("STILLROOM_KEY={K1}")).unwrap();
    let other = d.path().join("other.env");
    std::fs::write(&other, format!("STILLROOM_KEY={K2}")).unwrap();
    let file = ("STILLROOM_ENV_FILE", other.to_str().unwrap().to_string());
    let k2 = Key::parse(K2).unwrap().db_hex();
    assert_eq!(found(std::slice::from_ref(&file), Some(&app)), Some(k2));
    assert_eq!(found(&[file, ("STILLROOM_KEY", K1.to_string())], Some(&app)), w);
    // An invalid STILLROOM_KEY is skipped: the file's key is used. None valid: no key.
    assert_eq!(found(&[("STILLROOM_KEY", "bad".to_string())], Some(&app)), w);
    std::fs::write(app.join(".env"), "STILLROOM_KEY=garbage").unwrap();
    assert_eq!(found(&[("STILLROOM_KEY", "bad".to_string())], Some(&app)), None);
    assert_eq!(found(&[], None), None);
}
