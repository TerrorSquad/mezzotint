//! The passphrase file: Argon2id wraps the key text, bounded on read, 0600, no key bytes in clear.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::key::{Key, KeyState, key_state};
use mezzotint_core::passphrase::{DEFAULT, FILE, Params, PassError, argon_runs, has_passphrase, remove, set, unlock};
use serde_json::{Value, json};
use std::path::Path;

const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
/// Cheap parameters, so the tests run in milliseconds; one test uses `DEFAULT`.
const FAST: Params = Params { m_kib: 64, t: 1, p: 1 };
const PASS: &str = "correct horse battery";

/// The keyed fixture library (sealed under K1) in a temp folder.
fn keyed() -> (tempfile::TempDir, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library("keyed", &data);
    (d, data)
}

fn file(data: &Path) -> std::path::PathBuf {
    data.join("mezzotint").join(FILE)
}

fn same(a: &Key, b: &Key) -> bool {
    a.content() == b.content() && a.name_hmac(b"x") == b.name_hmac(b"x")
}

fn roundtrip(params: Params) {
    let (_d, data) = keyed();
    let own = data.join("mezzotint");
    assert!(!has_passphrase(&own));
    let k1 = Key::parse(K1).unwrap();
    set(&data, &k1, PASS, params).unwrap();
    assert!(has_passphrase(&own));
    let key = unlock(&data, PASS).unwrap();
    assert!(same(&key, &k1));
    assert_eq!(
        key_state(&data, Some(&key)),
        KeyState::Ok,
        "the unwrapped key opens key-check"
    );

    let raw = std::fs::read(file(&data)).unwrap();
    let text = String::from_utf8(raw.clone()).unwrap();
    // the key in no form a reader could pick out: its text, any 8 characters of it, its bytes, their hex
    for i in 0..K1.len() - 8 {
        assert!(!text.contains(&K1[i..i + 8]), "a piece of the key text is in the file");
    }
    let secret: Vec<u8> = (0u8..32).collect();
    assert!(!raw.windows(8).any(|w| secret.windows(8).any(|s| s == w)));
    let hex = secret.iter().fold(String::new(), |s, b| s + &format!("{b:02x}"));
    assert!(!text.contains(&hex[..16]) && !text.contains(&hex[16..32]));
    let v: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(v["v"], 1);
    assert_eq!(v["kdf"], "argon2id");
    assert_eq!(v["m"], params.m_kib);
    assert_eq!(v["salt"].as_str().unwrap().len(), 32);
    assert_eq!(v["nonce"].as_str().unwrap().len(), 24);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(file(&data)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    remove(&own).unwrap();
    assert!(!has_passphrase(&own));
    remove(&own).unwrap();
    assert_eq!(unlock(&data, PASS).err(), Some(PassError::None));
}

#[test]
fn passphrase_roundtrip() {
    roundtrip(FAST);
}

#[test]
fn passphrase_roundtrip_default_params() {
    roundtrip(DEFAULT);
}

/// The real cost is RFC 9106's 64 MiB, 3 passes, 4 lanes, and a new wrap uses it unless a test turned on the
/// cheap seam (`CHEAP_NEW_WRAPS`, test-hooks only); `set_for` records it in passphrase.json, and a file
/// written cheap still opens with its own stored parameters once the seam is off.
#[test]
fn new_wraps_use_the_real_cost() {
    use mezzotint_core::passphrase::{CHEAP_NEW_WRAPS, new_params, set_for};
    use std::sync::atomic::Ordering;
    assert_eq!(
        DEFAULT,
        Params {
            m_kib: 65_536,
            t: 3,
            p: 4
        }
    );
    assert_eq!(new_params(), DEFAULT);
    let (_d, data) = keyed();
    let k1 = Key::parse(K1).unwrap();
    let lib =
        mezzotint_core::library::OpenLibrary::open(data.clone(), &|_| None, Some(Key::parse(K1).unwrap())).unwrap();
    set_for(&lib, PASS).unwrap();
    let recorded = || -> Value { serde_json::from_slice(&std::fs::read(file(&data)).unwrap()).unwrap() };
    let v = recorded();
    assert_eq!(
        (v["m"].clone(), v["t"].clone(), v["p"].clone()),
        (json!(65_536), json!(3), json!(4))
    );
    // the seam: cheap while on, and the cheap file still opens by what it records after it's off
    CHEAP_NEW_WRAPS.store(true, Ordering::SeqCst);
    assert_eq!(new_params(), Params { m_kib: 64, t: 1, p: 1 });
    set_for(&lib, PASS).unwrap();
    CHEAP_NEW_WRAPS.store(false, Ordering::SeqCst);
    let v = recorded();
    assert_eq!(
        (v["m"].clone(), v["t"].clone(), v["p"].clone()),
        (json!(64), json!(1), json!(1))
    );
    assert!(unlock(&data, PASS).is_ok_and(|k| k.content() == k1.content()));
}

#[test]
fn set_replaces_the_earlier_wrap() {
    let (_d, data) = keyed();
    let k1 = Key::parse(K1).unwrap();
    set(&data, &k1, PASS, FAST).unwrap();
    set(&data, &k1, "another passphrase", FAST).unwrap();
    assert_eq!(unlock(&data, PASS).err(), Some(PassError::Wrong));
    assert!(unlock(&data, "another passphrase").is_ok());
}

#[test]
fn wrong_passphrase() {
    let (_d, data) = keyed();
    set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    // every wrong one runs Argon2 and says the same, whatever its length: no early return on a short one
    for wrong in [
        "",
        "x",
        "correct horse batter",
        "correct horse battery!",
        &"a".repeat(500),
    ] {
        let before = argon_runs();
        assert_eq!(unlock(&data, wrong).err(), Some(PassError::Wrong), "{wrong:?}");
        assert_eq!(argon_runs(), before + 1, "Argon2 ran for {wrong:?}");
    }
}

#[test]
fn params_bounded() {
    let (_d, data) = keyed();
    set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let good: Value = serde_json::from_slice(&std::fs::read(file(&data)).unwrap()).unwrap();
    let with = |field: &str, value: Value| {
        let mut v = good.clone();
        v[field] = value;
        v
    };
    let bad = [
        with("m", json!(2u64 * 1024 * 1024)), // 2 GiB
        with("t", json!(100)),
        with("p", json!(64)),
        with("t", json!(0)),
        with("m", json!(1)),
        with("salt", json!("00112233")), // 4 bytes
        with("salt", json!("zz112233445566778899aabbccddeeff")),
        with("nonce", json!("0011")),
        with("wrapped", json!("00")),
        with(
            "wrapped",
            json!(format!("{}g", &good["wrapped"].as_str().unwrap()[1..])),
        ),
        with("v", json!(2)),
        with("kdf", json!("scrypt")),
        json!("not an object"),
    ];
    for v in bad {
        std::fs::write(file(&data), v.to_string()).unwrap();
        let before = argon_runs();
        assert_eq!(unlock(&data, PASS).err(), Some(PassError::Damaged), "{v}");
        assert_eq!(argon_runs(), before, "no Argon2 run for {v}");
    }
    // a huge file isn't read at all
    std::fs::write(file(&data), vec![b' '; 1 << 20]).unwrap();
    assert_eq!(unlock(&data, PASS).err(), Some(PassError::Damaged));
    // set refuses parameters a reader would refuse
    let huge = Params {
        m_kib: 2 << 20,
        t: 1,
        p: 1,
    };
    assert_eq!(
        set(&data, &Key::parse(K1).unwrap(), PASS, huge),
        Err(PassError::Damaged)
    );
}

#[test]
fn set_refuses_wrong_key() {
    let (_d, data) = keyed();
    assert_eq!(set(&data, &Key::parse(K2).unwrap(), PASS, FAST), Err(PassError::Wrong));
    assert!(!file(&data).exists(), "nothing written");
    // a plain library has no key-check to check against, so nothing to wrap
    let plain = tempfile::tempdir().unwrap();
    common::fixture_library("plain", plain.path());
    assert_eq!(
        set(plain.path(), &Key::parse(K1).unwrap(), PASS, FAST),
        Err(PassError::Wrong)
    );
}

#[test]
fn short_refused() {
    let (_d, data) = keyed();
    let k1 = Key::parse(K1).unwrap();
    assert_eq!(set(&data, &k1, "12345678901", FAST), Err(PassError::Short));
    // characters, not bytes: eleven accented letters are still too short
    assert_eq!(set(&data, &k1, &"é".repeat(11), FAST), Err(PassError::Short));
    assert!(set(&data, &k1, "123456789012", FAST).is_ok());
}

/// At least 12 characters once trimmed (ADR 0016, amended 2026-12-22). Four real words are longer than that
/// anyway; four one-letter ones are not.
#[test]
fn strong_enough_is_twelve_characters() {
    use mezzotint_core::passphrase::strong_enough;
    for good in [
        "123456789012",
        "éééééééééééé",
        "correct horse battery staple",
        "  four\twords\nin here ",
    ] {
        assert!(strong_enough(good), "{good:?}");
    }
    for bad in [
        "",
        "12345678901",
        "ééééééééééé",
        "one two six",
        "a b c d",
        "            ",
        "  eleven ch  ",
    ] {
        assert!(!strong_enough(bad), "{bad:?}");
    }
}

/// A passphrase set before the rule rose (10 characters) still opens the library: the rule applies only when one is
/// set or changed.
#[test]
fn old_short_passphrase_still_opens() {
    let (_d, data) = keyed();
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    // a wrap of K1 under "1234567890", written by Mezzotint before M34
    std::fs::copy(common::fixture("passphrase-short.json"), file(&data)).unwrap();
    assert!(same(&unlock(&data, "1234567890").unwrap(), &Key::parse(K1).unwrap()));
    assert_eq!(
        set(&data, &Key::parse(K1).unwrap(), "1234567890", FAST),
        Err(PassError::Short),
        "but not set again"
    );
}

#[test]
fn a_wrap_of_another_key_is_wrong() {
    // the library's key changed and the passphrase file wasn't: it no longer opens the library
    let (_d, data) = keyed();
    set(&data, &Key::parse(K1).unwrap(), PASS, FAST).unwrap();
    let other = Key::parse(K2).unwrap();
    mezzotint_core::stored::write_stored(&data.join("key-check"), b"stillroom-key-check-v1", Some(&other)).unwrap();
    assert_eq!(unlock(&data, PASS).err(), Some(PassError::Wrong));
}

#[test]
fn whitespace_only_refused() {
    let (_d, data) = keyed();
    let k1 = Key::parse(K1).unwrap();
    for blank in [" ".repeat(12), "\t\n ".repeat(4)] {
        assert_eq!(set(&data, &k1, &blank, FAST), Err(PassError::Short), "{blank:?}");
    }
    assert!(!file(&data).exists());
    // spaces inside or around a real passphrase are part of it
    set(&data, &k1, "  two words here ", FAST).unwrap();
    assert!(same(&unlock(&data, "  two words here ").unwrap(), &k1));
}

#[test]
fn oversized_file_is_damaged_without_reading_it_whole() {
    let (_d, data) = keyed();
    std::fs::create_dir_all(data.join("mezzotint")).unwrap();
    // a valid start and then far more than the bound: refused, and no Argon2 run
    let mut big = br#"{"v":1,"kdf":"argon2id","#.to_vec();
    big.resize(2 * 1024 * 1024, b' ');
    std::fs::write(file(&data), big).unwrap();
    let before = argon_runs();
    assert_eq!(unlock(&data, PASS).err(), Some(PassError::Damaged));
    assert_eq!(argon_runs(), before);
}

/// A rotation's `next`: beside the current wrap until the commit, then the file. The old wrap keeps opening the old
/// key meanwhile; afterwards only the new key comes out.
#[test]
fn next_wrap_through_a_rotation() {
    use mezzotint_core::convert::{Kind, Progress, begin, resume};
    use mezzotint_core::passphrase::{clear_next, commit_next, set_next, unlock_next};
    let (_d, data) = keyed();
    let (old, new) = (Key::parse(K1).unwrap(), Key::parse(K2).unwrap());
    set(&data, &old, PASS, FAST).unwrap();
    assert_eq!(set_next(&data, &new, "short", FAST), Err(PassError::Short));
    set_next(&data, &new, "the new passphrase", FAST).unwrap();
    assert!(same(&unlock(&data, PASS).unwrap(), &old), "the current wrap untouched");
    let no_env = |_: &str| None;
    begin(&data, &no_env, Kind::Rotate, Some(&old), &new).unwrap();
    assert!(same(&unlock_next(&data, "the new passphrase").unwrap(), &new));
    assert_eq!(unlock_next(&data, PASS).err(), Some(PassError::Wrong));
    resume(&data, &no_env, Some(&old), &new, &Progress::default()).unwrap();
    assert!(commit_next(&data).unwrap());
    assert!(!commit_next(&data).unwrap(), "only once");
    assert!(same(&unlock(&data, "the new passphrase").unwrap(), &new));
    assert_eq!(
        unlock(&data, PASS).err(),
        Some(PassError::Wrong),
        "the old passphrase is gone"
    );
    // a stale next from a conversion that never began goes, and a file holding only it goes whole
    set_next(&data, &old, "a stale passphrase", FAST).unwrap();
    clear_next(&data).unwrap();
    assert!(same(&unlock(&data, "the new passphrase").unwrap(), &new));
    remove(&data.join("mezzotint")).unwrap();
    set_next(&data, &old, "a stale passphrase", FAST).unwrap();
    clear_next(&data).unwrap();
    assert!(!file(&data).exists());
}
