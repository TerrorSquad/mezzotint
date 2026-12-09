//! Where the data folder and the key come from. Pure: the caller reads the keychain and the remembered folder.

use mezzotint_core::key::{Key, KeyState, find_key, key_state};
use mezzotint_core::passphrase::{self, PassError};
use mezzotint_core::paths::{OWN_DIR, data_dir_from_env};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The keychain entry: this URL then `/<library id>`, username `MEZZOTINT_KEY`, the base64 key as the secret. Each
/// library has its own entries (`keychain_url`), so nothing done for one library touches another's key.
pub const KEYCHAIN_URL: &str = "stillroom://library-key";
pub const KEYCHAIN_USER: &str = "STILLROOM_KEY";
/// A conversion's new key, until its commit: then the main entry takes it and this one goes (`/<library id>` too).
pub const KEYCHAIN_NEXT_URL: &str = "stillroom://library-key-next";

/// This library's keychain entry under `base` (`KEYCHAIN_URL` or `KEYCHAIN_NEXT_URL`): `<base>/<library id>`. None
/// while the library has no id (nothing was ever saved for it) or its id file is damaged; with `make`, an id is made
/// first when there is none (before a key is saved there). Reads a small file: call it off the UI thread.
#[must_use]
pub fn keychain_url(base: &str, data_dir: &Path, make: bool) -> Option<String> {
    let id = if make {
        mezzotint_core::backup::library_id_made(data_dir).ok()
    } else {
        mezzotint_core::backup::read_library_id(data_dir).ok().flatten()
    };
    id.map(|id| format!("{base}/{id}"))
}

/// Where this library's key under `base` may be when its own entry is empty: its earlier ids' entries (a copied or
/// moved folder), then `base` itself (the one entry every library shared before entries were per library).
#[must_use]
pub fn keychain_fallbacks(base: &str, data_dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = mezzotint_core::backup::earlier_library_ids(data_dir)
        .into_iter()
        .map(|id| format!("{base}/{id}"))
        .collect();
    out.push(base.to_string());
    out
}

/// Whether `text` is a key that opens this library as the entry `base` means: `key-check` for the main entry, the
/// conversion's `key-check-next` for the next-key one.
#[must_use]
pub fn opens_as(base: &str, data_dir: &Path, text: &str) -> bool {
    Key::parse(text).is_ok_and(|k| {
        if base == KEYCHAIN_NEXT_URL {
            is_next_key(data_dir, &k)
        } else {
            key_state(data_dir, Some(&k)) == KeyState::Ok
        }
    })
}
/// The `.env` line (and environment variable) holding a conversion's new key until its commit.
pub const NEXT_KEY_VAR: &str = "MEZZOTINT_NEXT_KEY";

/// The `.env` file Mezzotint reads: the one `MEZZOTINT_ENV_FILE` names, else `.env` in the app folder.
#[must_use]
pub fn env_file_path(env: &impl Fn(&str) -> Option<String>, app_dir: Option<&Path>) -> Option<PathBuf> {
    env("MEZZOTINT_ENV_FILE")
        .filter(|f| !f.is_empty())
        .map(PathBuf::from)
        .or_else(|| app_dir.map(|d| d.join(".env")))
}

/// Whether `key` is the new key of the conversion under way at `data_dir` (`key-check-next`, or `key-check` once
/// the commit renamed it over).
#[must_use]
pub fn is_next_key(data_dir: &Path, key: &Key) -> bool {
    mezzotint_core::convert::next_key_fits(data_dir, key)
}

/// Where a conversion's new key may be found on start: `MEZZOTINT_NEXT_KEY`, then the `.env` file's
/// `MEZZOTINT_NEXT_KEY` line, then the keychain's `-next` entry; the first that is the conversion's new key.
#[must_use]
pub fn next_key(
    data_dir: &Path,
    env: &impl Fn(&str) -> Option<String>,
    app_dir: Option<&Path>,
    keychain_next: Option<Zeroizing<String>>,
) -> Option<Key> {
    keys_named(NEXT_KEY_VAR, env, app_dir, keychain_next)
        .into_iter()
        .find(|k| is_next_key(data_dir, k))
}

/// Every key the main places hold, each on its own: `MEZZOTINT_KEY`, the `.env` file's `MEZZOTINT_KEY` line, the
/// keychain's main entry. Unlike `key` (the first valid one wins), a caller looking for one particular key (a
/// conversion's new key after its commit, its old key before) tries them all: an old key left in the shell must not
/// hide the new one in the keychain.
#[must_use]
pub fn main_keys(
    env: &impl Fn(&str) -> Option<String>,
    app_dir: Option<&Path>,
    keychain: Option<Zeroizing<String>>,
) -> Vec<Key> {
    keys_named("MEZZOTINT_KEY", env, app_dir, keychain)
}

/// The keys under `var` in the environment and the `.env` file, then `keychain`'s, in that order (those that parse).
fn keys_named(
    var: &str,
    env: &impl Fn(&str) -> Option<String>,
    app_dir: Option<&Path>,
    keychain: Option<Zeroizing<String>>,
) -> Vec<Key> {
    let from_file = env_file_path(env, app_dir)
        .and_then(|f| std::fs::read(f).ok())
        .map(|b| Zeroizing::new(String::from_utf8_lossy(&b).into_owned()))
        .and_then(|t| mezzotint_core::key::env_value(&t, var).map(Zeroizing::new));
    [env(var).map(Zeroizing::new), from_file, keychain]
        .into_iter()
        .flatten()
        .filter_map(|t| Key::parse(&t).ok())
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum DataDir {
    Found(PathBuf),
    Ask { suggestion: PathBuf },
}

/// `MEZZOTINT_DATA_DIR` / `DATA_DIR`, else the folder used last, else ask, suggesting a folder in the OS pictures
/// folder.
pub fn data_dir(env: &impl Fn(&str) -> Option<String>, remembered: Option<PathBuf>) -> DataDir {
    match data_dir_from_env(env).or(remembered) {
        Some(dir) => DataDir::Found(dir),
        None => DataDir::Ask {
            suggestion: PathBuf::from(env("HOME").unwrap_or_default()).join("Pictures/Mezzotint"),
        },
    }
}

/// `MEZZOTINT_KEY`, `MEZZOTINT_ENV_FILE` or a `.env` (the first valid key wins), else the keychain. Env always comes first, so a key in the keychain never overrides one the user set in the shell.
pub fn key(
    env: &impl Fn(&str) -> Option<String>,
    app_dir: Option<&Path>,
    keychain: Option<Zeroizing<String>>,
) -> Option<Key> {
    find_key(env, app_dir).or_else(|| Key::parse(&keychain?).ok())
}

/// The keychain is worth asking only for an encrypted library: a plain one has no `key-check`, needs no key, and
/// asking would wake the OS keychain (maybe a password prompt) on every start for nothing.
#[must_use]
pub fn wants_keychain(data_dir: &Path) -> bool {
    data_dir.join("key-check").exists()
}

/// "Save in keychain" saves only a key that opens this library's `key-check`: a wrong key is never stored.
#[must_use]
pub fn may_save_in_keychain(data_dir: &Path, key: &Key) -> bool {
    key_state(data_dir, Some(key)) == KeyState::Ok
}

/// What the Key needed field's text turned out to be.
#[derive(Debug)]
pub enum Typed {
    Key(Key),
    /// Not a key, and the library has no passphrase to try it as.
    NotAKey,
    /// Neither a key that opens the library nor its passphrase: one answer for both, so it says nothing of which.
    Wrong,
    /// The passphrase file won't read: only the key itself opens the library now.
    Damaged,
}

/// The Key needed field takes a key or a passphrase: text that parses as a key and opens `key-check` is the key;
/// otherwise, when the library has a passphrase, the text is tried as one (Argon2: run it off the UI thread). Without
/// a passphrase a parsed key goes on to the open, which says whether it fits, as before.
#[must_use]
pub fn typed_key(data_dir: &Path, typed: &str) -> Typed {
    let parsed = Key::parse(typed).ok();
    if !passphrase::has_passphrase(&data_dir.join(OWN_DIR)) {
        return parsed.map_or(Typed::NotAKey, Typed::Key);
    }
    let well_formed = parsed.is_some();
    if let Some(k) = parsed.filter(|k| key_state(data_dir, Some(k)) == KeyState::Ok) {
        return Typed::Key(k);
    }
    match passphrase::unlock(data_dir, typed) {
        Ok(k) => Typed::Key(k),
        // a well-formed key that doesn't fit is a wrong key, whatever the passphrase file's state
        Err(PassError::Damaged) if !well_formed => Typed::Damaged,
        Err(_) => Typed::Wrong,
    }
}

#[cfg(test)]
mod tests {
    use super::{DataDir, Typed, data_dir, key, may_save_in_keychain, typed_key, wants_keychain};
    use mezzotint_core::key::Key;
    use mezzotint_core::stored::write_stored;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use zeroize::Zeroizing;

    const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";
    const K3: &str = "ICEiIyQlJicoKSorLC0uLzAxMjM0NTY3ODk6Ozw9Pj8=";

    fn env(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let map: HashMap<String, String> = vars.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect();
        move |k| map.get(k).cloned()
    }

    /// Which of K1/K2/K3 a key is, by what it names a fixed input.
    fn which(k: Option<Key>) -> Option<&'static str> {
        let k = k?;
        [K1, K2, K3]
            .into_iter()
            .find(|c| Key::parse(c).unwrap().name_hmac(b"x") == k.name_hmac(b"x"))
    }

    fn chain(k: &str) -> Zeroizing<String> {
        Zeroizing::new(k.to_string())
    }

    #[test]
    fn data_dir_precedence() {
        let remembered = Some(PathBuf::from("/remembered"));
        let e = env(&[("DATA_DIR", "/env"), ("HOME", "/home/u")]);
        assert_eq!(data_dir(&e, remembered.clone()), DataDir::Found("/env".into()));
        let e = env(&[("HOME", "/home/u")]);
        assert_eq!(data_dir(&e, remembered), DataDir::Found("/remembered".into()));
        assert_eq!(
            data_dir(&e, None),
            DataDir::Ask {
                suggestion: "/home/u/Pictures/Mezzotint".into(),
            }
        );
    }

    #[test]
    fn key_precedence() {
        let d = tempfile::tempdir().unwrap();
        let app = d.path();
        std::fs::write(app.join(".env"), format!("MEZZOTINT_KEY={K3}\n")).unwrap();
        let named = d.path().join("named.env");
        std::fs::write(&named, format!("MEZZOTINT_KEY={K2}\n")).unwrap();
        let named = named.to_str().unwrap();

        let e = env(&[("MEZZOTINT_KEY", K1), ("MEZZOTINT_ENV_FILE", named)]);
        assert_eq!(
            which(key(&e, Some(app), Some(chain(K3)))),
            Some(K1),
            "MEZZOTINT_KEY first"
        );
        let e = env(&[("MEZZOTINT_ENV_FILE", named)]);
        assert_eq!(
            which(key(&e, Some(app), Some(chain(K3)))),
            Some(K2),
            "then MEZZOTINT_ENV_FILE"
        );
        assert_eq!(
            which(key(&env(&[]), Some(app), Some(chain(K1)))),
            Some(K3),
            "then <app folder>/.env"
        );
        assert_eq!(
            which(key(&env(&[]), None, Some(chain(K1)))),
            Some(K1),
            "then the keychain"
        );
        assert_eq!(
            which(key(&env(&[]), None, Some(chain("not a key")))),
            None,
            "a bad keychain value is no key"
        );
        assert_eq!(which(key(&env(&[]), None, None)), None);
        // an invalid value is skipped and the search goes on, so a stale MEZZOTINT_KEY doesn't hide the rest
        let e = env(&[("MEZZOTINT_KEY", "stale")]);
        assert_eq!(
            which(key(&e, Some(app), Some(chain(K1)))),
            Some(K3),
            "an invalid env value is skipped"
        );
        assert_eq!(which(key(&e, None, Some(chain(K1)))), Some(K1));
    }

    #[test]
    fn keychain_only_for_an_encrypted_library() {
        let d = tempfile::tempdir().unwrap();
        assert!(!wants_keychain(d.path()), "a plain library never asks the keychain");
        write_stored(
            &d.path().join("key-check"),
            b"stillroom-key-check-v1",
            Some(&Key::parse(K1).unwrap()),
        )
        .unwrap();
        assert!(wants_keychain(d.path()));
    }

    #[test]
    fn typed_key_or_passphrase() {
        use mezzotint_core::passphrase::{Params, set};
        let d = tempfile::tempdir().unwrap();
        let right = Key::parse(K1).unwrap();
        write_stored(&d.path().join("key-check"), b"stillroom-key-check-v1", Some(&right)).unwrap();
        let is = |t: &Typed, k: &str| matches!(t, Typed::Key(got) if got.name_hmac(b"x") == Key::parse(k).unwrap().name_hmac(b"x"));
        // no passphrase: a key goes on to the open (which checks it), anything else isn't a key
        assert!(is(&typed_key(d.path(), K2), K2));
        assert!(matches!(typed_key(d.path(), "a long passphrase"), Typed::NotAKey));
        set(d.path(), &right, "a long passphrase", Params { m_kib: 64, t: 1, p: 1 }).unwrap();
        assert!(is(&typed_key(d.path(), K1), K1), "the key still opens it");
        assert!(is(&typed_key(d.path(), &format!(" {K1}\n")), K1));
        assert!(
            is(&typed_key(d.path(), "a long passphrase"), K1),
            "the passphrase gives the key"
        );
        assert!(matches!(typed_key(d.path(), "a wrong passphrase"), Typed::Wrong));
        assert!(
            matches!(typed_key(d.path(), K2), Typed::Wrong),
            "a wrong key says the same"
        );
        assert!(matches!(typed_key(d.path(), "short"), Typed::Wrong));
        std::fs::write(d.path().join("stillroom/passphrase.json"), "{}").unwrap();
        assert!(matches!(typed_key(d.path(), "a long passphrase"), Typed::Damaged));
        assert!(
            matches!(typed_key(d.path(), K2), Typed::Wrong),
            "a wrong well-formed key gets the wrong-key answer, not the damaged file's"
        );
        assert!(is(&typed_key(d.path(), K1), K1), "a damaged file never stops the key");
    }

    /// A conversion's new key from `MEZZOTINT_NEXT_KEY`, the `.env`'s line or the keychain's `-next` entry; only one
    /// that opens `key-check-next` counts.
    #[test]
    fn next_key_sources() {
        use super::next_key;
        let d = tempfile::tempdir().unwrap();
        write_stored(
            &d.path().join("key-check-next"),
            b"stillroom-key-check-v1",
            Some(&Key::parse(K2).unwrap()),
        )
        .unwrap();
        let file = d.path().join("k.env");
        let named = file.to_str().unwrap().to_string();
        assert_eq!(
            which(next_key(d.path(), &env(&[("MEZZOTINT_NEXT_KEY", K2)]), None, None)),
            Some(K2)
        );
        std::fs::write(&file, format!("MEZZOTINT_KEY={K1}\nMEZZOTINT_NEXT_KEY={K2}\n")).unwrap();
        assert_eq!(
            which(next_key(d.path(), &env(&[("MEZZOTINT_ENV_FILE", &named)]), None, None)),
            Some(K2)
        );
        assert_eq!(which(next_key(d.path(), &env(&[]), None, Some(chain(K2)))), Some(K2));
        assert_eq!(
            which(next_key(
                d.path(),
                &env(&[("MEZZOTINT_NEXT_KEY", K3)]),
                None,
                Some(chain(K1))
            )),
            None,
            "keys that don't open key-check-next are no new key"
        );
    }

    #[test]
    fn wrong_key_not_saved_to_keychain() {
        let d = tempfile::tempdir().unwrap();
        let right = Key::parse(K1).unwrap();
        assert!(
            !may_save_in_keychain(d.path(), &right),
            "a plain library has nothing to check a key against"
        );
        write_stored(&d.path().join("key-check"), b"stillroom-key-check-v1", Some(&right)).unwrap();
        assert!(may_save_in_keychain(d.path(), &right));
        assert!(!may_save_in_keychain(d.path(), &Key::parse(K2).unwrap()));
    }

    /// A library whose `library-id.json` was written before ADR 0019 (the unsalted folder digest) finds the same
    /// keychain entries after the digest was salted: its id never changes, and no other library's entry is named.
    #[test]
    fn keychain_entry_survives_digest_upgrade() {
        use super::{KEYCHAIN_NEXT_URL, KEYCHAIN_URL, keychain_fallbacks, keychain_url};
        use sha2::Digest;
        let d = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(d.path()).unwrap();
        let folder = sha2::Sha256::digest(real.to_string_lossy().as_bytes())[..16]
            .iter()
            .fold(String::new(), |mut s, b| {
                use std::fmt::Write;
                let _ = write!(s, "{b:02x}");
                s
            });
        let id = "00112233445566778899aabbccddeeff";
        std::fs::create_dir(d.path().join("stillroom")).unwrap();
        std::fs::write(
            d.path().join("stillroom/library-id.json"),
            format!("{{\"id\":\"{id}\",\"folder\":\"{folder}\",\"was\":[]}}"),
        )
        .unwrap();
        let want = format!("{KEYCHAIN_URL}/{id}");
        assert_eq!(keychain_url(KEYCHAIN_URL, d.path(), false), Some(want.clone()));
        assert_eq!(keychain_url(KEYCHAIN_URL, d.path(), true), Some(want));
        assert_eq!(
            keychain_url(KEYCHAIN_NEXT_URL, d.path(), false),
            Some(format!("{KEYCHAIN_NEXT_URL}/{id}"))
        );
        assert_eq!(keychain_fallbacks(KEYCHAIN_URL, d.path()), [KEYCHAIN_URL]);
        let now = std::fs::read_to_string(d.path().join("stillroom/library-id.json")).unwrap();
        assert!(!now.contains(&folder), "upgraded in place: {now}");
    }
}
