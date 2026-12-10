//! CLIP's tokenizer: byte-level BPE over the pinned `vocab.json` and `merges.txt`, as CLIP's reference
//! `simple_tokenizer.py` without ftfy (text is whitespace-cleaned and lower-cased; typed special tokens stay plain
//! text). Pinned by the `tokenizer_table` snapshot.

use super::LooksError;
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

/// `<|startoftext|>` and `<|endoftext|>`.
pub const START: i64 = 49406;
pub const END: i64 = 49407;
/// The text tower's context: start, at most 75 word pieces, end.
pub const CONTEXT: usize = 77;
/// The merges CLIP uses: its vocabulary is 49152 = 256 bytes × 2 (with and without `</w>`) + merges + 2 specials.
const MERGES: usize = 49152 - 256 - 2;

static WORDS: LazyLock<Regex> = LazyLock::new(|| {
    #[allow(clippy::unwrap_used)] // a fixed pattern
    Regex::new(r"(?i)'s|'t|'re|'ve|'m|'ll|'d|\p{L}+|\p{N}|[^\s\p{L}\p{N}]+").unwrap()
});

const MAX_TEXT: usize = 2048;
const MAX_WORD: usize = 96;

/// The largest char boundary in `s` at or before `at`.
fn floor_char(s: &str, at: usize) -> usize {
    (0..=at.min(s.len()))
        .rev()
        .find(|&i| s.is_char_boundary(i))
        .unwrap_or(0)
}

pub struct Tokenizer {
    vocab: HashMap<String, i64>,
    ranks: HashMap<(String, String), usize>,
    /// GPT-2's byte-to-character table: every byte as a printable character.
    bytes: [char; 256],
}

fn byte_chars() -> [char; 256] {
    let printable = |b: u32| {
        (u32::from(b'!')..=u32::from(b'~')).contains(&b) || (0xA1..=0xAC).contains(&b) || (0xAE..=0xFF).contains(&b)
    };
    let mut out = ['\0'; 256];
    let mut n = 0;
    for b in 0..256u32 {
        let c = if printable(b) {
            b
        } else {
            n += 1;
            255 + n
        };
        out[b as usize] = char::from_u32(c).unwrap_or('\0');
    }
    out
}

impl Tokenizer {
    pub fn from_files(vocab_json: &[u8], merges_txt: &[u8]) -> Result<Tokenizer, LooksError> {
        let bad = |what: &str| LooksError::Model(format!("The model's {what} doesn't read"));
        let vocab: HashMap<String, i64> = serde_json::from_slice(vocab_json).map_err(|_| bad("vocab.json"))?;
        let merges = std::str::from_utf8(merges_txt).map_err(|_| bad("merges.txt"))?;
        let ranks: HashMap<(String, String), usize> = merges
            .lines()
            .skip(1) // `#version: 0.2`
            .take(MERGES)
            .enumerate()
            .filter_map(|(i, l)| l.split_once(' ').map(|(a, b)| ((a.to_string(), b.to_string()), i)))
            .collect();
        if ranks.len() != MERGES || vocab.get("<|endoftext|>") != Some(&END) {
            return Err(bad("vocabulary"));
        }
        Ok(Tokenizer {
            vocab,
            ranks,
            bytes: byte_chars(),
        })
    }

    /// Ids for `text`: start, the word pieces, end; cut to 77 with the end kept last. Only the first 2 KB are read,
    /// and each word's first 96 bytes: 75 pieces never need more, and a long pasted word can't keep BPE busy.
    #[must_use]
    pub fn encode(&self, text: &str) -> Vec<i64> {
        let mut clean = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        clean.truncate(floor_char(&clean, MAX_TEXT));
        let mut ids = vec![START];
        'words: for m in WORDS.find_iter(&clean) {
            let word = m.as_str();
            let word: String = word[..floor_char(word, MAX_WORD)]
                .bytes()
                .map(|b| self.bytes[b as usize])
                .collect();
            for piece in self.bpe(&word) {
                // a piece outside the vocabulary can't happen with CLIP's files (every byte is in it); skipped if so
                if let Some(&id) = self.vocab.get(&piece) {
                    if ids.len() == CONTEXT - 1 {
                        break 'words;
                    }
                    ids.push(id);
                }
            }
        }
        ids.push(END);
        ids
    }

    /// One word's pieces: its characters, the last with `</w>`, merged lowest rank first until none applies.
    fn bpe(&self, word: &str) -> Vec<String> {
        let mut parts: Vec<String> = word.chars().map(String::from).collect();
        if let Some(last) = parts.last_mut() {
            last.push_str("</w>");
        }
        // quadratic in the word's length, which `encode` caps at MAX_WORD bytes
        loop {
            let best = parts
                .windows(2)
                .enumerate()
                .filter_map(|(i, w)| self.ranks.get(&(w[0].clone(), w[1].clone())).map(|r| (*r, i)))
                .min();
            let Some((_, i)) = best else { break };
            let (a, b) = (parts[i].clone(), parts[i + 1].clone());
            // every pair (a, b) merges at once, left to right, as `simple_tokenizer.py` does
            let mut merged = Vec::with_capacity(parts.len());
            let mut j = 0;
            while j < parts.len() {
                if j + 1 < parts.len() && parts[j] == a && parts[j + 1] == b {
                    merged.push(format!("{a}{b}"));
                    j += 2;
                } else {
                    merged.push(parts[j].clone());
                    j += 1;
                }
            }
            parts = merged;
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// CLIP's own files, pinned in `model::FILES`, kept as test fixtures (MIT, ADR 0015).
    static TOK: LazyLock<Tokenizer> = LazyLock::new(|| {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/looks/clip");
        let read = |f: &str| std::fs::read(format!("{dir}/{f}")).unwrap_or_default();
        #[allow(clippy::unwrap_used)]
        Tokenizer::from_files(&read("vocab.json"), &read("merges.txt")).unwrap()
    });

    #[test]
    fn tokenizer_table() {
        let long = "word ".repeat(300);
        let table: Vec<(&str, Vec<i64>)> = [
            "a photo of a cat",
            "Red CAR at night!",
            "naïve café",
            "",
            long.as_str(),
            "a dog 🐶 on the beach 🏖️",
        ]
        .into_iter()
        .map(|t| (if t.len() > 100 { "300 words" } else { t }, TOK.encode(t)))
        .collect();
        // the known CLIP ids, as recorded at the runtime gate
        assert_eq!(table[0].1, [START, 320, 1125, 539, 320, 2368, END]);
        assert_eq!(table[4].1.len(), CONTEXT);
        assert_eq!(table[4].1.last(), Some(&END));
        insta::assert_debug_snapshot!(table);
    }

    #[test]
    fn long_pasted_word_is_quick() {
        let word = "漢字".repeat(5000);
        let started = std::time::Instant::now();
        let ids = TOK.encode(&word);
        // capped at 2 KB it takes milliseconds; uncapped, BPE over 30 KB takes far longer than this loose bound,
        // which leaves room for a machine under heavy load
        assert!(started.elapsed().as_millis() < 2000, "{:?}", started.elapsed());
        assert!(ids.len() > 2 && ids.len() <= CONTEXT);
        // the same cap whatever follows the first 2 KB
        assert_eq!(TOK.encode(&format!("{word} a photo of a cat")), ids);
    }

    #[test]
    fn bad_files_are_an_error() {
        assert!(Tokenizer::from_files(b"{}", b"#version: 0.2\n").is_err());
        assert!(Tokenizer::from_files(b"not json", b"").is_err());
    }

    proptest! {
        #[test]
        fn tokenizer_never_panics(s in ".{0,700}") {
            prop_assume!(s.len() <= 2048);
            let ids = TOK.encode(&s);
            prop_assert!(ids.len() >= 2 && ids.len() <= CONTEXT);
            prop_assert_eq!(ids[0], START);
            prop_assert_eq!(ids.last(), Some(&END));
        }
    }
}
