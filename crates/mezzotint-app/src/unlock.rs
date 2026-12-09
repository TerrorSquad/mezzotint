//! The keychain item that opens the library again after an auto-lock: one the OS reads only once the person at the
//! desk has proved themselves (Touch ID or the login password), on macOS. The plain keychain entry read at start
//! is never used after a lock, since the OS hands it to whoever asks while the session is logged in.
//!
//! Linux has no such item: the Secret Service checks nobody at read time, so after a lock it would open for anyone
//! at the desk. There, unlocking after a lock takes the typed key (ADR 0008).
//!
//! `save` and `read` block (the OS may show its prompt): the app calls them on `background_spawn`.

use std::fmt;
#[cfg(not(target_os = "macos"))]
use zeroize::Zeroizing;

pub const PRESENCE_SERVICE: &str = "mezzotint-unlock";
pub const PRESENCE_ACCOUNT: &str = "MEZZOTINT_KEY";

/// Why the item couldn't be saved or read. Never carries the secret, only the OS's status code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockError {
    /// No presence-checked keychain on this system.
    Unavailable,
    /// The keychain refused, with the OS's status code.
    Keychain(i32),
}

impl fmt::Display for UnlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnlockError::Unavailable => f.write_str("there is no keychain that checks who is asking on this system"),
            UnlockError::Keychain(code) => write!(f, "the keychain refused (status {code})"),
        }
    }
}

impl std::error::Error for UnlockError {}

/// Whether unlocking after a lock can offer the keychain. False on Linux (see above). On macOS also false until
/// the route has been tried on a Mac from the signed bundle (ADR 0008): `save` / `read` are there for that check.
#[must_use]
pub fn available() -> bool {
    false
}

#[cfg(target_os = "macos")]
pub use mac::{forget, read, save};

#[cfg(not(target_os = "macos"))]
pub fn save(_key_b64: &Zeroizing<String>) -> Result<(), UnlockError> {
    Err(UnlockError::Unavailable)
}

#[cfg(not(target_os = "macos"))]
pub fn read() -> Result<Option<Zeroizing<String>>, UnlockError> {
    Err(UnlockError::Unavailable)
}

/// Start over (ADR 0028): the item goes, when there is one. Nothing to remove here.
#[cfg(not(target_os = "macos"))]
pub fn forget() -> Result<(), UnlockError> {
    Ok(())
}

/// Route 1 of ADR 0008: a generic password with `USER_PRESENCE` access control, through security-framework's safe
/// API.
#[cfg(target_os = "macos")]
mod mac {
    use super::{PRESENCE_ACCOUNT, PRESENCE_SERVICE, UnlockError};
    use security_framework::access_control::SecAccessControl;
    use security_framework::passwords::{
        AccessControlOptions, PasswordOptions, delete_generic_password_options, generic_password,
        set_generic_password_options,
    };
    use zeroize::Zeroizing;

    /// `errSecUserCanceled`: the person dismissed the OS prompt.
    const USER_CANCELED: i32 = -128;
    /// `errSecAuthFailed`: the prompt was answered wrong too often.
    const AUTH_FAILED: i32 = -25293;
    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    fn options() -> PasswordOptions {
        PasswordOptions::new_generic_password(PRESENCE_SERVICE, PRESENCE_ACCOUNT)
    }

    pub fn save(key_b64: &Zeroizing<String>) -> Result<(), UnlockError> {
        // an item's access control can't be changed in place: the old one goes first
        match delete_generic_password_options(options()) {
            Err(e) if e.code() != NOT_FOUND => return Err(UnlockError::Keychain(e.code())),
            _ => {}
        }
        let access = SecAccessControl::create_with_flags(AccessControlOptions::USER_PRESENCE.bits())
            .map_err(|e| UnlockError::Keychain(e.code()))?;
        let mut o = options();
        o.set_access_control(access);
        set_generic_password_options(key_b64.as_bytes(), o).map_err(|e| UnlockError::Keychain(e.code()))
    }

    /// Start over (ADR 0028): the item goes; none there is fine. Removing asks the person nothing.
    pub fn forget() -> Result<(), UnlockError> {
        match delete_generic_password_options(options()) {
            Err(e) if e.code() != NOT_FOUND => Err(UnlockError::Keychain(e.code())),
            _ => Ok(()),
        }
    }

    /// `Ok(None)` when the person cancelled the prompt, or nothing is saved.
    pub fn read() -> Result<Option<Zeroizing<String>>, UnlockError> {
        match generic_password(options()) {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                let text = std::str::from_utf8(&bytes).map_err(|_| UnlockError::Keychain(0))?;
                Ok(Some(Zeroizing::new(text.to_owned())))
            }
            Err(e) if [USER_CANCELED, AUTH_FAILED, NOT_FOUND].contains(&e.code()) => Ok(None),
            Err(e) => Err(UnlockError::Keychain(e.code())),
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn unlock_unavailable_on_linux() {
        use super::{UnlockError, available, read, save};
        assert!(!available());
        assert_eq!(read(), Err(UnlockError::Unavailable));
        let key = zeroize::Zeroizing::new("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=".to_string());
        assert_eq!(save(&key), Err(UnlockError::Unavailable));
    }

    /// By hand on a Mac (ADR 0008): approve the first prompt, cancel the second.
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "shows the OS prompt: run by hand on a Mac"]
    fn unlock_round_trip() {
        use super::{read, save};
        let key = zeroize::Zeroizing::new("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=".to_string());
        save(&key).unwrap();
        assert_eq!(
            read().unwrap().as_deref().map(String::as_str),
            Some(key.as_str()),
            "approve the prompt"
        );
        assert_eq!(read().unwrap(), None, "cancel the prompt");
    }
}
