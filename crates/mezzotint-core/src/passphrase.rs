//! The passphrase (ADR 0016): Argon2id turns it into a key that wraps the library key's text with AES-256-GCM, in
//! `<data>/mezzotint/passphrase.json`. The library key stays the one secret; the passphrase only opens it, so
//! changing the passphrase rewrites one small file and the key still opens the library when it is forgotten.
//!
//! The file is read as untrusted: its Argon2 parameters are bounded before anything runs, so a planted file can't
//! make Mezzotint allocate or loop without limit.

use crate::key::{Key, KeyState, hex, key_state};
use crate::library::OpenLibrary;
use crate::paths::OWN_DIR;
use crate::stored::write_stored_private;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Version};
use rand::TryRng;
use rand::rngs::SysRng;
use serde::{Deserialize, Serialize};
use std::path::Path;
#[cfg(feature = "test-argon")]
use std::sync::atomic::{AtomicUsize, Ordering};
use zeroize::Zeroizing;

pub const FILE: &str = "passphrase.json";

/// Whether `passphrase` may be set or open the library (ADR 0016, amended 2026-12-22): at least 12 characters (not
/// bytes) once trimmed. Opening asks it only after Argon2 has run, so a short guess takes as long as any other.
#[must_use]
pub fn strong_enough(passphrase: &str) -> bool {
    passphrase.trim().chars().count() >= 12
}

/// Argon2id's cost: memory in KiB, passes, lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Params {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

/// RFC 9106's second recommended option: 64 MiB, 3 passes, 4 lanes.
pub const DEFAULT: Params = Params {
    m_kib: 65_536,
    t: 3,
    p: 4,
};

/// Test seam: with it set, a new wrap (`new_params`) uses 64 KiB and 1 pass, so a test that sets or rotates a
/// passphrase through the window doesn't spend seconds in Argon2. Only with the `test-hooks` feature, which only
/// dev-dependencies (and mezzotint-app's test-support) turn on (`pace_knob_test_only`); reading a file always
/// honours the parameters stored in it.
#[cfg(feature = "test-hooks")]
#[doc(hidden)]
pub static CHEAP_NEW_WRAPS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The parameters a new wrap uses: `DEFAULT` (in a shipped build, always).
#[must_use]
pub fn new_params() -> Params {
    #[cfg(feature = "test-hooks")]
    if CHEAP_NEW_WRAPS.load(std::sync::atomic::Ordering::SeqCst) {
        return Params { m_kib: 64, t: 1, p: 1 };
    }
    DEFAULT
}

/// What a file may ask for: 1 GiB, 20 passes, 16 lanes. Anything beyond is a damaged (or planted) file.
const MAX_M_KIB: u32 = 1 << 20;
const MAX_T: u32 = 20;
const MAX_P: u32 = 16;
pub(crate) const SALT_BYTES: usize = 16;
pub(crate) const NONCE_BYTES: usize = 12;
/// The key text (44 characters) and the GCM tag.
const WRAPPED_BYTES: usize = 44 + 16;
/// The file is a few hundred bytes; a bigger one isn't read at all.
const MAX_FILE_BYTES: u64 = 64 * 1024;
const AAD: &[u8] = b"mezzotint-passphrase-v1";
const KDF: &str = "argon2id";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PassError {
    #[error("that passphrase doesn't open this library")]
    Wrong,
    #[error("no passphrase is set")]
    None,
    #[error("the passphrase file is damaged")]
    Damaged,
    #[error("a passphrase is at least 12 characters")]
    Short,
    /// The file couldn't be written (a full or read-only disk); nothing changed.
    #[error("the passphrase file couldn't be written")]
    Unwritable,
}

/// The file, as written. Unknown fields are kept out of the struct but don't make it damaged, so a later
/// addition (a rotation's `next`) still reads.
#[derive(Serialize, Deserialize)]
struct Wrap {
    v: u32,
    kdf: String,
    m: u32,
    t: u32,
    p: u32,
    salt: String,
    nonce: String,
    wrapped: String,
}

#[cfg(feature = "test-argon")]
static ARGON_RUNS: AtomicUsize = AtomicUsize::new(0);

/// How many times Argon2 has run in this process: tests check a bad file is refused before it runs. Only with the
/// `test-argon` feature, which only dev-dependencies turn on.
#[cfg(feature = "test-argon")]
#[doc(hidden)]
#[must_use]
pub fn argon_runs() -> usize {
    ARGON_RUNS.load(Ordering::Relaxed)
}

/// `p` within what a file may ask for, as argon2's parameters; anything beyond is `Damaged`. The rebuild file
/// (ADR 0031) reads its header through this too.
pub(crate) fn bounded(p: Params) -> Result<argon2::Params, PassError> {
    if p.m_kib > MAX_M_KIB || p.t > MAX_T || p.p > MAX_P {
        return Err(PassError::Damaged);
    }
    // argon2 refuses the rest (t = 0, m below 8 per lane, …)
    argon2::Params::new(p.m_kib, p.t, p.p, Some(32)).map_err(|_| PassError::Damaged)
}

/// Argon2id of `passphrase` under `salt`: the 32-byte key a wrap (or a rebuild file, ADR 0031) is sealed with.
pub(crate) fn derive(passphrase: &str, salt: &[u8], params: argon2::Params) -> Result<Zeroizing<[u8; 32]>, PassError> {
    #[cfg(feature = "test-argon")]
    ARGON_RUNS.fetch_add(1, Ordering::Relaxed);
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), salt, &mut *out)
        .map_err(|_| PassError::Damaged)?;
    Ok(out)
}

fn wrapping_key(passphrase: &str, salt: &[u8], params: argon2::Params) -> Result<Aes256Gcm, PassError> {
    Ok(Aes256Gcm::new(&(*derive(passphrase, salt, params)?).into()))
}

pub(crate) fn unhex<const N: usize>(s: &str) -> Result<[u8; N], PassError> {
    let b = s.as_bytes();
    if b.len() != 2 * N {
        return Err(PassError::Damaged);
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        _ => Err(PassError::Damaged),
    };
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (nibble(b[2 * i])? << 4) | nibble(b[2 * i + 1])?;
    }
    Ok(out)
}

#[must_use]
pub fn has_passphrase(own_dir: &Path) -> bool {
    own_dir.join(FILE).exists()
}

/// Wraps `key` (which must open the library's `key-check`) under `passphrase`; replaces any earlier wrap.
pub fn set(data_dir: &Path, key: &Key, passphrase: &str, params: Params) -> Result<(), PassError> {
    if !strong_enough(passphrase) {
        return Err(PassError::Short);
    }
    // only the library's own key is ever wrapped: a typo here would lock the owner out of the passphrase
    if key_state(data_dir, Some(key)) != KeyState::Ok {
        return Err(PassError::Wrong);
    }
    let json = serde_json::to_vec(&wrap(key, passphrase, params)?).expect("plain fields serialize");
    let own = data_dir.join(OWN_DIR);
    std::fs::create_dir_all(&own).map_err(|_| PassError::Unwritable)?;
    // 0600 from the first byte, and atomic: a crash leaves the old wrap or the new one
    write_stored_private(&own.join(FILE), &json, None).map_err(|_| PassError::Unwritable)
}

/// `key`'s text wrapped under `passphrase`.
fn wrap(key: &Key, passphrase: &str, params: Params) -> Result<Wrap, PassError> {
    let argon = bounded(params)?;
    let (mut salt, mut nonce) = ([0u8; SALT_BYTES], [0u8; NONCE_BYTES]);
    SysRng.try_fill_bytes(&mut salt).expect("the OS has randomness");
    SysRng.try_fill_bytes(&mut nonce).expect("the OS has randomness");
    let text = key.to_text();
    let wrapped = wrapping_key(passphrase, &salt, argon)?
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: text.as_bytes(),
                aad: AAD,
            },
        )
        .expect("AES-GCM encrypt does not fail for 44 bytes");
    Ok(Wrap {
        v: 1,
        kdf: KDF.into(),
        m: params.m_kib,
        t: params.t,
        p: params.p,
        salt: hex(&salt),
        nonce: hex(&nonce),
        wrapped: hex(&wrapped),
    })
}

/// `set` with the open library's own key, which so never leaves it. A plain library has no key to wrap: `Wrong`.
pub fn set_for(lib: &OpenLibrary, passphrase: &str) -> Result<(), PassError> {
    let key = lib.key().ok_or(PassError::Wrong)?;
    set(&lib.paths().data_dir, key, passphrase, new_params())
}

/// Reads and checks the file without running Argon2: the parameters, salt, nonce and wrapped key.
struct Checked {
    params: argon2::Params,
    salt: [u8; SALT_BYTES],
    nonce: [u8; NONCE_BYTES],
    wrapped: [u8; WRAPPED_BYTES],
}

/// The file's bytes, read once and bounded.
fn read_raw(own_dir: &Path) -> Result<Vec<u8>, PassError> {
    let path = own_dir.join(FILE);
    let file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(PassError::None),
        Err(_) => return Err(PassError::Damaged),
    };
    // one open, then a bounded read: a file swapped for a huge one after a size check can't be read whole
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(file, MAX_FILE_BYTES + 1), &mut raw)
        .map_err(|_| PassError::Damaged)?;
    if raw.len() as u64 > MAX_FILE_BYTES {
        return Err(PassError::Damaged);
    }
    Ok(raw)
}

/// The file's bytes in `own_dir` once they read as a wrap within the bounds (no Argon2 run): what a backup's check
/// and a restore take as a good copy.
pub(crate) fn read_checked(own_dir: &Path) -> Result<Vec<u8>, PassError> {
    let raw = read_raw(own_dir)?;
    checked(&serde_json::from_slice(&raw).map_err(|_| PassError::Damaged)?)?;
    Ok(raw)
}

fn read(own_dir: &Path) -> Result<Checked, PassError> {
    let raw = read_raw(own_dir)?;
    checked(&serde_json::from_slice(&raw).map_err(|_| PassError::Damaged)?)
}

fn checked(w: &Wrap) -> Result<Checked, PassError> {
    if w.v != 1 || w.kdf != KDF {
        return Err(PassError::Damaged);
    }
    let params = bounded(Params {
        m_kib: w.m,
        t: w.t,
        p: w.p,
    })?;
    Ok(Checked {
        params,
        salt: unhex(&w.salt)?,
        nonce: unhex(&w.nonce)?,
        wrapped: unhex(&w.wrapped)?,
    })
}

/// The key the passphrase unwraps, checked against `key-check`. Argon2 runs whatever the passphrase's length, so
/// a wrong one takes as long, and says the same, as any other wrong one.
pub fn unlock(data_dir: &Path, passphrase: &str) -> Result<Key, PassError> {
    let key = unwrap(read(&data_dir.join(OWN_DIR))?, passphrase)?;
    // a wrap of some other key (the library's key changed since) doesn't open this library
    if key_state(data_dir, Some(&key)) != KeyState::Ok {
        return Err(PassError::Wrong);
    }
    Ok(key)
}

fn unwrap(c: Checked, passphrase: &str) -> Result<Key, PassError> {
    let Checked {
        params,
        salt,
        nonce,
        wrapped,
    } = c;
    let text = wrapping_key(passphrase, &salt, params)?
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &wrapped,
                aad: AAD,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| PassError::Wrong)?;
    // nothing this version writes is under a short one
    if !strong_enough(passphrase) {
        return Err(PassError::Wrong);
    }
    let text = std::str::from_utf8(&text).map_err(|_| PassError::Damaged)?;
    Key::parse(text).map_err(|_| PassError::Damaged)
}

/// The file as JSON, or an empty object when there is none.
fn read_object(own: &Path) -> Result<serde_json::Map<String, serde_json::Value>, PassError> {
    match read_raw(own) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|_| PassError::Damaged),
        Err(PassError::None) => Ok(serde_json::Map::new()),
        Err(e) => Err(e),
    }
}

fn write_object(own: &Path, o: &serde_json::Map<String, serde_json::Value>) -> Result<(), PassError> {
    let json = serde_json::to_vec(o).expect("JSON values serialize");
    std::fs::create_dir_all(own).map_err(|_| PassError::Unwritable)?;
    write_stored_private(&own.join(FILE), &json, None).map_err(|_| PassError::Unwritable)
}

/// A conversion's new key wrapped under `passphrase` as the file's `next`, beside the current wrap (which keeps
/// opening the library with the old key until the commit). Read back before it returns.
pub fn set_next(data_dir: &Path, new: &Key, passphrase: &str, params: Params) -> Result<(), PassError> {
    if !strong_enough(passphrase) {
        return Err(PassError::Short);
    }
    let own = data_dir.join(OWN_DIR);
    let mut o = read_object(&own)?;
    let next = serde_json::to_value(wrap(new, passphrase, params)?).expect("plain fields serialize");
    o.insert("next".into(), next.clone());
    write_object(&own, &o)?;
    if read_object(&own)?.get("next") != Some(&next) {
        return Err(PassError::Unwritable);
    }
    Ok(())
}

/// The new key the passphrase unwraps from `next`, checked against `key-check-next` (or, in the commit's window,
/// `key-check`).
pub fn unlock_next(data_dir: &Path, passphrase: &str) -> Result<Key, PassError> {
    let next = read_object(&data_dir.join(OWN_DIR))?
        .remove("next")
        .ok_or(PassError::None)?;
    let w: Wrap = serde_json::from_value(next).map_err(|_| PassError::Damaged)?;
    let key = unwrap(checked(&w)?, passphrase)?;
    if !crate::convert::next_key_fits(data_dir, &key) {
        return Err(PassError::Wrong);
    }
    Ok(key)
}

/// After the commit: `next` becomes the file (the passphrase now opens the new key). Whether there was one.
pub fn commit_next(data_dir: &Path) -> Result<bool, PassError> {
    let own = data_dir.join(OWN_DIR);
    let Some(serde_json::Value::Object(next)) = read_object(&own)?.remove("next") else {
        return Ok(false);
    };
    write_object(&own, &next)?;
    Ok(true)
}

/// A `next` left from a conversion that never began goes; a file that held only it goes too.
pub fn clear_next(data_dir: &Path) -> Result<(), PassError> {
    let own = data_dir.join(OWN_DIR);
    let mut o = read_object(&own)?;
    if o.remove("next").is_none() {
        return Ok(());
    }
    if o.is_empty() {
        return remove(&own).map_err(|_| PassError::Unwritable);
    }
    write_object(&own, &o)
}

/// The open library's key as text, for the owner to save somewhere else before the passphrase is removed (Settings ›
/// Security). `None` for a plain library.
#[must_use]
pub fn key_text(lib: &OpenLibrary) -> Option<Zeroizing<String>> {
    lib.key().map(Key::to_text)
}

/// Whether `key` opens the library at `data_dir`: another way in than the passphrase, found by the caller (the
/// environment, a `.env`, the keychain).
#[must_use]
pub fn opens(data_dir: &Path, key: Option<&Key>) -> bool {
    key.is_some() && key_state(data_dir, key) == KeyState::Ok
}

pub fn remove(own_dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(own_dir.join(FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::{Params, PassError, checked, unhex, unwrap, wrap};
    use crate::key::Key;

    /// A wrap under a passphrase shorter than `strong_enough` allows (no setter makes one) doesn't open.
    #[test]
    fn short_wrap_refused() {
        let key = Key::parse("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap();
        let fast = Params { m_kib: 64, t: 1, p: 1 };
        let short = wrap(&key, "ten chars!", fast).unwrap();
        assert_eq!(
            unwrap(checked(&short).unwrap(), "ten chars!").err(),
            Some(PassError::Wrong)
        );
        let long = wrap(&key, "twelve chars", fast).unwrap();
        assert!(unwrap(checked(&long).unwrap(), "twelve chars").is_ok());
    }

    #[test]
    fn unhex_strict() {
        assert_eq!(unhex::<2>("0aff"), Ok([0x0a, 0xff]));
        assert_eq!(
            unhex::<2>("0AFF"),
            Err(PassError::Damaged),
            "lower case only, as written"
        );
        assert_eq!(unhex::<2>("0af"), Err(PassError::Damaged));
        assert_eq!(unhex::<2>("0afff0"), Err(PassError::Damaged));
        assert_eq!(unhex::<2>("zz00"), Err(PassError::Damaged));
    }
}
