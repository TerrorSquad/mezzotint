//! The library key: found in the environment or a `.env`, the sub-keys made from
//! it, keyed names, and whether it opens the library. Never writes anything.

use std::path::{Path, PathBuf};

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::sealed::{seal, unseal};

/// What `key-check` holds, sealed: the right key opens it to exactly this.
pub const CHECK_TEXT: &[u8] = b"mezzotint-key-check-v1";
/// HKDF info for the three sub-keys made from the library key.
const LABEL_CONTENT: &[u8] = b"mezzotint/content";
const LABEL_NAMES: &[u8] = b"mezzotint/names";
const LABEL_DB: &[u8] = b"mezzotint/db";

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum KeyError {
    #[error("a key is 32 bytes, base64")]
    Invalid,
}

#[derive(ZeroizeOnDrop)]
pub struct Key {
    /// The 32 bytes the text stands for, kept so the key can be shown, wrapped under a passphrase and written.
    secret: [u8; 32],
    content: [u8; 32],
    names: [u8; 32],
    db: [u8; 32],
}

// Never prints the bytes.
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

fn derive(ikm: &[u8], info: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    // 32 bytes is far below HKDF-SHA256's limit, so expand cannot fail.
    Hkdf::<Sha256>::new(None, ikm)
        .expand(info, &mut out)
        .expect("32 bytes fit HKDF-SHA256");
    out
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

impl Key {
    /// Strictly `^[A-Za-z0-9+/]{43}=$` (after trimming): anything else is no key.
    pub fn parse(base64: &str) -> Result<Key, KeyError> {
        let t = base64.trim();
        let b = t.as_bytes();
        if b.len() != 44
            || b[43] != b'='
            || !b[..43]
                .iter()
                .all(|c| c.is_ascii_alphanumeric() || *c == b'+' || *c == b'/')
        {
            return Err(KeyError::Invalid);
        }
        // 43 base64 chars carry 258 bits; decode by hand so the 2 spare bits are dropped.
        let mut ikm = Zeroizing::new([0u8; 32]);
        let mut n = 0;
        let (mut acc, mut bits) = (0u32, 0u32);
        for c in &b[..43] {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                _ => 63,
            };
            acc = ((acc << 6) | u32::from(v)) & 0xfff;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                ikm[n] = u8::try_from((acc >> bits) & 0xff).expect("masked to a byte");
                n += 1;
            }
        }
        Ok(Key::from_secret(&ikm))
    }

    fn from_secret(secret: &[u8; 32]) -> Key {
        Key {
            secret: *secret,
            content: derive(secret, LABEL_CONTENT),
            names: derive(secret, LABEL_NAMES),
            db: derive(secret, LABEL_DB),
        }
    }

    /// A fresh random key (32 bytes from the OS generator).
    #[must_use]
    pub fn generate() -> Key {
        use rand::TryRng;
        let mut secret = Zeroizing::new([0u8; 32]);
        rand::rngs::SysRng
            .try_fill_bytes(&mut *secret)
            .expect("the OS has randomness");
        Key::from_secret(&secret)
    }

    /// The 44-character text `parse` reads back to the same key: standard base64 with its one `=`.
    #[must_use]
    pub fn to_text(&self) -> Zeroizing<String> {
        let mut out = Zeroizing::new(String::with_capacity(44));
        let mut push = |six: u32| out.push(char::from(B64[usize::try_from(six & 63).expect("six bits")]));
        for chunk in self.secret.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            // 32 bytes: ten whole groups of four, then two bytes as three characters
            for i in 0..=chunk.len() {
                push(n >> (18 - 6 * i));
            }
        }
        out.push('=');
        out
    }

    #[must_use]
    pub fn content(&self) -> &[u8; 32] {
        &self.content
    }

    /// What the index is keyed with.
    #[must_use]
    pub fn db_hex(&self) -> Zeroizing<String> {
        Zeroizing::new(hex(&self.db))
    }

    /// 12 hex of HMAC-SHA256(names, bytes).
    #[must_use]
    pub fn name_hmac(&self, bytes: &[u8]) -> String {
        let mut m = Hmac::<Sha256>::new_from_slice(&self.names).expect("HMAC takes any key length");
        m.update(bytes);
        hex(&m.finalize().into_bytes())[..12].to_string()
    }

    /// The names sub-key: the download archive's digest key in a library that has none of its own yet, which a
    /// conversion stores so the archive's digests outlive this key.
    pub(crate) fn names_key(&self) -> &[u8; 32] {
        &self.names
    }

    /// `key-check`'s content for this key, sealed: what an encrypted library (or a conversion's `key-check-next`)
    /// holds.
    #[must_use]
    pub fn sealed_check(&self) -> Vec<u8> {
        seal(CHECK_TEXT, &self.content)
    }

    /// Whether `sealed` (a `key-check` file's bytes) opens with this key to the check text.
    #[must_use]
    pub fn opens_check(&self, sealed: &[u8]) -> bool {
        unseal(sealed, &self.content).is_ok_and(|t| t == CHECK_TEXT)
    }

    /// The download archive's digest of an address: the first 16 bytes of HMAC-SHA256(names, "archive\0" + bytes).
    /// The prefix keeps it apart from `name_hmac`, so an archive entry never equals a keyed file or job name.
    #[must_use]
    pub fn archive_digest(&self, bytes: &[u8]) -> [u8; 16] {
        let mut m = Hmac::<Sha256>::new_from_slice(&self.names).expect("HMAC takes any key length");
        m.update(b"archive\0");
        m.update(bytes);
        let mut out = [0u8; 16];
        out.copy_from_slice(&m.finalize().into_bytes()[..16]);
        out
    }
}

/// 12 hex naming some bytes: the keyed hash with a key, else sha1.
#[must_use]
pub fn content_id(bytes: &[u8], key: Option<&Key>) -> String {
    match key {
        Some(k) => k.name_hmac(bytes),
        None => hex(&Sha1::digest(bytes))[..12].to_string(),
    }
}

/// `content_id` fed piece by piece for a video never held whole.
pub enum ContentHasher {
    Plain(Sha1),
    Keyed(Hmac<Sha256>),
}

impl ContentHasher {
    #[must_use]
    pub fn new(key: Option<&Key>) -> ContentHasher {
        match key {
            Some(k) => {
                ContentHasher::Keyed(Hmac::<Sha256>::new_from_slice(&k.names).expect("HMAC takes any key length"))
            }
            None => ContentHasher::Plain(Sha1::new()),
        }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        match self {
            ContentHasher::Plain(h) => Digest::update(h, bytes),
            ContentHasher::Keyed(h) => Mac::update(h, bytes),
        }
    }

    /// 12 hex, as `content_id` of everything fed in.
    #[must_use]
    pub fn finish(self) -> String {
        let full = match self {
            ContentHasher::Plain(h) => hex(&h.finalize()),
            ContentHasher::Keyed(h) => hex(&h.finalize().into_bytes()),
        };
        full[..12].to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyState {
    Off,
    Ok,
    Missing,
    Wrong,
}

/// Whether `key` opens the library at `data_dir`. Reads `key-check`, writes nothing.
#[must_use]
pub fn key_state(data_dir: &Path, key: Option<&Key>) -> KeyState {
    let sealed = match std::fs::read(data_dir.join("key-check")) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return KeyState::Off,
        // Any other failure must not look like "no encryption", or a fresh key-check could replace the real one.
        Err(_) => return KeyState::Wrong,
    };
    let Some(key) = key else { return KeyState::Missing };
    if key.opens_check(&sealed) {
        KeyState::Ok
    } else {
        KeyState::Wrong
    }
}

/// The value of `name` (`MEZZOTINT_KEY`, or a conversion's `MEZZOTINT_NEXT_KEY`) in a .env text: the first such
/// line decides, even when its value is empty.
#[must_use]
pub fn env_value(text: &str, name: &str) -> Option<String> {
    // a leading byte order mark is skipped; Rust's whitespace doesn't include it
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut rest = line.trim_start();
        if let Some(r) = rest.strip_prefix("export")
            && r.starts_with(char::is_whitespace)
        {
            rest = r.trim_start();
        }
        let Some(rest) = rest.strip_prefix(name) else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let v = rest.trim();
        let quoted = v.chars().next().filter(|c| *c == '"' || *c == '\'').and_then(|q| {
            let inner = &v[1..];
            inner.find(q).map(|end| inner[..end].to_string())
        });
        let v = quoted.unwrap_or_else(|| {
            // ` # comment` ends the value, but only after whitespace.
            let cut = v
                .char_indices()
                .find(|&(i, c)| c == '#' && v[..i].ends_with(char::is_whitespace));
            cut.map_or(v, |(i, _)| v[..i].trim_end()).to_string()
        });
        return (!v.is_empty()).then_some(v);
    }
    None
}

/// Where a key came from: a rotation writes the new key back there (the `.env` file by its path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeySource {
    Env,
    EnvFile(PathBuf),
    Keychain,
    Typed,
    Passphrase,
}

/// `MEZZOTINT_KEY`, else the file `MEZZOTINT_ENV_FILE` names, else `.env` in `app_dir`. The first
/// valid key wins: an invalid value (a stale `MEZZOTINT_KEY` in the shell) is skipped, not taken as "no key".
pub fn find_key(env: &impl Fn(&str) -> Option<String>, app_dir: Option<&Path>) -> Option<Key> {
    find_key_with_source(env, app_dir).map(|(k, _)| k)
}

/// `find_key` that also says where the key came from (the env file's path), for the rotation's write-back.
pub fn find_key_with_source(env: &impl Fn(&str) -> Option<String>, app_dir: Option<&Path>) -> Option<(Key, KeySource)> {
    let parse = |v: String| Key::parse(&Zeroizing::new(v)).ok();
    if let Some(k) = env("MEZZOTINT_KEY").and_then(parse) {
        return Some((k, KeySource::Env));
    }
    let file = env("MEZZOTINT_ENV_FILE")
        .filter(|f| !f.is_empty())
        .map(PathBuf::from)
        .or_else(|| app_dir.map(|d| d.join(".env")))?;
    // read lossily: a stray bad byte elsewhere doesn't hide the key
    let text = Zeroizing::new(String::from_utf8_lossy(&std::fs::read(&file).ok()?).into_owned());
    let key = env_value(&text, "MEZZOTINT_KEY").and_then(parse)?;
    Some((key, KeySource::EnvFile(file)))
}

#[cfg(test)]
mod tests {
    use super::{Key, KeySource, find_key_with_source};
    use proptest::prelude::*;

    #[test]
    fn source_named() {
        const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(".env"), format!("MEZZOTINT_KEY={K1}\n")).unwrap();
        let shell = |k: &str| (k == "MEZZOTINT_KEY").then(|| K1.to_string());
        assert_eq!(find_key_with_source(&shell, Some(d.path())).unwrap().1, KeySource::Env);
        let none = |_: &str| None;
        assert_eq!(
            find_key_with_source(&none, Some(d.path())).unwrap().1,
            KeySource::EnvFile(d.path().join(".env"))
        );
        assert!(find_key_with_source(&none, None).is_none());
    }

    proptest! {
        #[test]
        fn key_text_roundtrip(bytes in proptest::array::uniform32(any::<u8>())) {
            let k = Key::from_secret(&bytes);
            let text = k.to_text();
            prop_assert_eq!(text.len(), 44);
            let back = Key::parse(&text).unwrap();
            prop_assert_eq!(back.content(), k.content());
            prop_assert_eq!(back.db_hex(), k.db_hex());
            prop_assert_eq!(back.name_hmac(b"x"), k.name_hmac(b"x"));
        }
    }

    #[test]
    fn known_text_and_generate() {
        const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
        assert_eq!(&*Key::parse(K1).unwrap().to_text(), K1);
        let (a, b) = (Key::generate(), Key::generate());
        assert_ne!(a.to_text(), b.to_text(), "two fresh keys differ");
        assert_eq!(Key::parse(&a.to_text()).unwrap().content(), a.content());
    }

    #[test]
    fn key_never_printed() {
        let k = Key::generate();
        let text = k.to_text();
        let shown = format!("{k:?} {k:#?}");
        // no run of 6 characters of the text appears in the debug output
        for i in 0..text.len() - 6 {
            assert!(!shown.contains(&text[i..i + 6]), "{shown}");
        }
        assert_eq!(format!("{k:?}"), "Key(..)");
        let sources = [
            KeySource::Env,
            KeySource::EnvFile("/x/.env".into()),
            KeySource::Keychain,
            KeySource::Typed,
            KeySource::Passphrase,
        ];
        for s in sources {
            assert!(!format!("{s:?}").contains(&text[..6]));
        }
    }
}
