//! `pictures.read`: a picture's plain bytes (the host unseals them), only through a handle this call was given or
//! listed, capped per picture and per call.

use super::LibraryCaps;
use crate::runtime::{Error, Picture};

/// The read caps of one call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadCaps {
    pub per_picture: u64,
    pub per_call: u64,
}

impl Default for ReadCaps {
    /// 128 MiB a picture, 2 GiB a call (ADR 0023).
    fn default() -> ReadCaps {
        ReadCaps {
            per_picture: 128 << 20,
            per_call: 2 << 30,
        }
    }
}

/// A sealed file is a little bigger than its plain bytes: the stored size may pass the cap by this much before the
/// plain size decides.
const SEAL_SLACK: u64 = 1 << 20;

impl LibraryCaps {
    pub(super) fn read_bytes(&mut self, handle: Picture) -> Result<Vec<u8>, Error> {
        let (gallery, row) = self.picture_of(handle)?;
        let left = self.read.per_call.saturating_sub(self.read_so_far);
        let cap = self.read.per_picture.min(left);
        // too big by its stored size: refused before a byte is read
        if row.bytes > cap.saturating_add(SEAL_SLACK) {
            return Err(Error::TooLarge);
        }
        let bytes = self
            .lib
            .picture_bytes(&gallery, &row.file)
            .map_err(|_| Error::UnknownHandle)?;
        let n = bytes.len() as u64;
        if n > cap {
            return Err(Error::TooLarge);
        }
        self.read_so_far += n;
        Ok(bytes)
    }
}
