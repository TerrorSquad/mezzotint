//! The sealed file format of an encrypted library (ADR 0010): `STILLRM1`, a 32-byte salt, then AES-256-GCM chunks of 64 KiB, each stored as
//! ciphertext plus a 16-byte tag. Pure: no config, no files (apart from the reader `open_range` is handed).

use std::io;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use hkdf::Hkdf;
use rand::TryRng;
use rand::rngs::SysRng;
use sha2::Sha256;

/// The first bytes of every sealed file.
pub const SEALED_MAGIC: &[u8; 8] = b"STILLRM1";
/// HKDF info for a file's key, from the content sub-key and the file's salt.
const LABEL_FILE: &[u8] = b"stillroom/file";
const SALT_BYTES: usize = 32;
pub const HEADER_BYTES: usize = 40;
pub const CHUNK: usize = 65536;
pub const TAG_BYTES: usize = 16;
const STORED: usize = CHUNK + TAG_BYTES;

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum SealedError {
    #[error("not a sealed file")]
    NotSealed,
    #[error("not a valid sealed size")]
    BadSize,
    /// Any tag failure or truncation. A wrong key looks the same, since GCM cannot tell the two apart.
    #[error("damaged file or wrong key")]
    Damaged,
}

#[must_use]
pub fn is_sealed(head: &[u8]) -> bool {
    head.starts_with(SEALED_MAGIC)
}

fn cipher(content_key: &[u8; 32], salt: &[u8]) -> Aes256Gcm {
    let mut fk = [0u8; 32];
    // 32 bytes is far below HKDF-SHA256's output limit, so expand cannot fail.
    Hkdf::<Sha256>::new(Some(salt), content_key)
        .expand(LABEL_FILE, &mut fk)
        .expect("32 bytes fit HKDF-SHA256");
    Aes256Gcm::new(&Key::<Aes256Gcm>::from(fk))
}

// Position and "is last" are authenticated (nonce and aad), so swapping, dropping or appending chunks fails.
fn nonce(index: u32) -> [u8; 12] {
    let mut n = [0u8; 12];
    n[8..].copy_from_slice(&index.to_be_bytes());
    n
}

fn seal_chunk(c: &Aes256Gcm, index: usize, plain: &[u8], last: bool) -> Vec<u8> {
    let index = u32::try_from(index).expect("under 2^32 chunks");
    c.encrypt(
        &Nonce::from(nonce(index)),
        Payload {
            msg: plain,
            aad: &[u8::from(last)],
        },
    )
    .expect("AES-GCM encrypt does not fail for 64 KiB")
}

fn open_chunk(c: &Aes256Gcm, index: usize, chunk: &[u8], last: bool) -> Result<Vec<u8>, SealedError> {
    let index = u32::try_from(index).map_err(|_| SealedError::Damaged)?;
    c.decrypt(
        &Nonce::from(nonce(index)),
        Payload {
            msg: chunk,
            aad: &[u8::from(last)],
        },
    )
    .map_err(|_| SealedError::Damaged)
}

#[must_use]
pub fn seal(plain: &[u8], content_key: &[u8; 32]) -> Vec<u8> {
    let mut salt = [0u8; SALT_BYTES];
    SysRng.try_fill_bytes(&mut salt).expect("the OS has randomness");
    let c = cipher(content_key, &salt);
    let count = plain.len().div_ceil(CHUNK).max(1);
    let mut out = Vec::with_capacity(usize::try_from(sealed_size(plain.len() as u64)).unwrap_or(0));
    out.extend_from_slice(SEALED_MAGIC);
    out.extend_from_slice(&salt);
    for i in 0..count {
        let part = &plain[(i * CHUNK).min(plain.len())..((i + 1) * CHUNK).min(plain.len())];
        out.extend(seal_chunk(&c, i, part, i == count - 1));
    }
    out
}

/// `seal`, a piece at a time (the reference's `sealTransform`): the same bytes for the same plain bytes and salt, so
/// a download is sealed as it arrives without being held whole. Chunks are written once the next byte shows they
/// aren't the last; `finish` writes the last one (a file that ends early still ends properly).
pub struct Sealer<W: io::Write> {
    out: W,
    c: Aes256Gcm,
    buf: Vec<u8>,
    index: usize,
}

impl<W: io::Write> Sealer<W> {
    pub fn new(mut out: W, content_key: &[u8; 32]) -> io::Result<Sealer<W>> {
        let mut salt = [0u8; SALT_BYTES];
        SysRng.try_fill_bytes(&mut salt).expect("the OS has randomness");
        out.write_all(SEALED_MAGIC)?;
        out.write_all(&salt)?;
        Ok(Sealer {
            out,
            c: cipher(content_key, &salt),
            buf: Vec::with_capacity(2 * CHUNK),
            index: 0,
        })
    }

    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.buf.extend_from_slice(bytes);
        while self.buf.len() > CHUNK {
            self.out
                .write_all(&seal_chunk(&self.c, self.index, &self.buf[..CHUNK], false))?;
            self.buf.drain(..CHUNK);
            self.index += 1;
        }
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.out.write_all(&seal_chunk(&self.c, self.index, &self.buf, true))?;
        Ok(self.out)
    }
}

pub fn unseal(sealed: &[u8], content_key: &[u8; 32]) -> Result<Vec<u8>, SealedError> {
    if !is_sealed(sealed) {
        return Err(SealedError::NotSealed);
    }
    // plain_size also rejects a lone tag after full chunks (a forged tail) and a short last chunk.
    let plain = plain_size(sealed.len() as u64).map_err(|_| SealedError::Damaged)?;
    let body = &sealed[HEADER_BYTES..];
    let c = cipher(content_key, &sealed[SEALED_MAGIC.len()..HEADER_BYTES]);
    let count = body.len().div_ceil(STORED);
    let mut out = Vec::with_capacity(usize::try_from(plain).unwrap_or(0));
    for (i, chunk) in body.chunks(STORED).enumerate() {
        out.extend(open_chunk(&c, i, chunk, i == count - 1)?);
    }
    Ok(out)
}

/// Plain length of a sealed file of `sealed_len` bytes. Rejects lengths no sealer produces.
pub fn plain_size(sealed_len: u64) -> Result<u64, SealedError> {
    let body = sealed_len
        .checked_sub(HEADER_BYTES as u64)
        .ok_or(SealedError::BadSize)?;
    let (stored, tag) = (STORED as u64, TAG_BYTES as u64);
    let tail = body % stored;
    if body < tag || (body > stored && (1..=tag).contains(&tail)) {
        return Err(SealedError::BadSize);
    }
    Ok(body - tag * body.div_ceil(stored))
}

#[must_use]
pub fn sealed_size(plain_len: u64) -> u64 {
    HEADER_BYTES as u64 + plain_len + TAG_BYTES as u64 * plain_len.div_ceil(CHUNK as u64).max(1)
}

/// Plain bytes `start..=end` (inclusive, like an HTTP range, clamped to the file's end) of a sealed file of `total`
/// bytes, opening only the chunks that cover them. `read_at(offset, buf)` must fill `buf` exactly.
pub fn open_range(
    mut read_at: impl FnMut(u64, &mut [u8]) -> io::Result<()>,
    total: u64,
    key: &[u8; 32],
    start: u64,
    end: u64,
) -> Result<Vec<u8>, SealedError> {
    let plain = plain_size(total)?;
    if start >= plain || start > end {
        return Ok(Vec::new());
    }
    let end = end.min(plain - 1);
    let mut salt = [0u8; SALT_BYTES];
    let mut head = [0u8; HEADER_BYTES];
    read_at(0, &mut head).map_err(|_| SealedError::Damaged)?;
    if !is_sealed(&head) {
        return Err(SealedError::NotSealed);
    }
    salt.copy_from_slice(&head[SEALED_MAGIC.len()..]);
    let c = cipher(key, &salt);
    let count = (total - HEADER_BYTES as u64).div_ceil(STORED as u64);
    let (first, last_wanted) = (start / CHUNK as u64, end / CHUNK as u64);
    let mut out = Vec::new();
    for i in first..=last_wanted {
        let offset = HEADER_BYTES as u64 + i * STORED as u64;
        let len = usize::try_from((total - offset).min(STORED as u64)).map_err(|_| SealedError::Damaged)?;
        let mut buf = vec![0u8; len];
        read_at(offset, &mut buf).map_err(|_| SealedError::Damaged)?;
        let plain_chunk = open_chunk(
            &c,
            usize::try_from(i).map_err(|_| SealedError::Damaged)?,
            &buf,
            i == count - 1,
        )?;
        let base = i * CHUNK as u64;
        let from = usize::try_from(start.saturating_sub(base)).unwrap_or(0);
        let to = usize::try_from((end + 1 - base).min(plain_chunk.len() as u64)).unwrap_or(0);
        out.extend_from_slice(&plain_chunk[from..to]);
    }
    Ok(out)
}

#[cfg(test)]
mod sealer_tests {
    use super::{CHUNK, Sealer, sealed_size, unseal};

    #[test]
    fn sealer_matches_seal() {
        let key = [7u8; 32];
        for len in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK] {
            let plain: Vec<u8> = (0..len).map(|i| u8::try_from(i % 251).unwrap()).collect();
            let mut s = Sealer::new(Vec::new(), &key).unwrap();
            for piece in plain.chunks(1000) {
                s.write(piece).unwrap();
            }
            let out = s.finish().unwrap();
            assert_eq!(out.len() as u64, sealed_size(len as u64), "{len}");
            assert_eq!(unseal(&out, &key).unwrap(), plain, "{len}");
        }
    }
}
