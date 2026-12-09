//! Suggested tags (ADR 0024, decision 4): CLIP zero-shot from a picture's stored vector against words, the library's
//! own tags first, then a built-in list (`words.txt`).
//!
//! Nothing here writes: the vocabulary is read through `all_tags` (what the window may show), the word vectors live
//! in memory only (tag text is library content; a cache file would be one more thing to seal) and a suggestion is
//! only offered. Accepting one is an ordinary tag edit made by the window.

use std::collections::HashSet;
use std::time::Duration;

use super::model::{DIM, Model};
use super::{LooksError, dot, quantize};
use crate::download::Stop;
use crate::library::OpenLibrary;
use crate::paths::LibraryError;

/// The lowest cosine a word may have and still be offered: CLIP's right labels sit around 0.25-0.32, wrong ones
/// around 0.15-0.22.
pub const SUGGEST_FLOOR: f32 = 0.22;
/// A word is offered only within this much of the best word's cosine: a fixed cut alone is noisy.
pub const SUGGEST_BAND: f32 = 0.04;
/// The most words offered at once.
pub const SUGGEST_MAX: usize = 6;
/// The most of the library's own tags in the vocabulary, most used first.
pub const OWN_MAX: usize = 2_000;
/// Words embedded per turn of the busy check.
const BATCH: usize = 32;
/// How often a waiting word pass looks at `busy` and `stop` again.
const WAIT: Duration = Duration::from_millis(50);

/// The built-in list: plain, safe-for-work nouns and adjectives, one a line.
const WORDS: &str = include_str!("words.txt");

/// The built-in words, in their file's order.
pub fn builtin_words() -> impl Iterator<Item = &'static str> {
    WORDS.lines().map(str::trim).filter(|w| !w.is_empty())
}

/// One word that may be suggested, and whether it is one of the library's own tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub own: bool,
}

/// The words suggestions are picked from: the library's own tags (most used first, at most `OWN_MAX`), then the
/// built-in words it doesn't use yet. Each word once, compared without case; the library's spelling wins.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vocabulary(pub Vec<Word>);

impl Vocabulary {
    /// From the tags the window may show (hidden galleries' tags never come in: `all_tags` is filtered).
    pub fn build(lib: &OpenLibrary) -> Result<Vocabulary, LibraryError> {
        let own = lib.all_tags()?;
        Ok(Vocabulary::from_tags(own.into_iter().map(|(t, _)| t)))
    }

    /// From tags already sorted most used first.
    pub fn from_tags(tags: impl IntoIterator<Item = String>) -> Vocabulary {
        let mut seen = HashSet::new();
        let mut words = Vec::new();
        for t in tags {
            if words.len() == OWN_MAX {
                break;
            }
            if seen.insert(t.to_lowercase()) {
                words.push(Word { text: t, own: true });
            }
        }
        for w in builtin_words() {
            if seen.insert(w.to_lowercase()) {
                words.push(Word {
                    text: w.to_owned(),
                    own: false,
                });
            }
        }
        Vocabulary(words)
    }
}

/// What turns a word into a unit vector: the model's words tower, or a fake in tests.
pub trait EmbedText {
    fn embed_text(&self, text: &str) -> Result<[f32; DIM], LooksError>;
}

impl EmbedText for Model {
    fn embed_text(&self, text: &str) -> Result<[f32; DIM], LooksError> {
        Model::embed_text(self, text)
    }
}

/// The prompt a word is embedded in.
#[must_use]
pub fn prompt(word: &str) -> String {
    format!("a photo of {word}")
}

/// Every vocabulary word's vector (unit × 127), in memory only.
#[derive(Debug, Clone, Default)]
pub struct WordVectors(Vec<(Word, [i8; DIM])>);

impl WordVectors {
    /// Embeds every word, `BATCH` at a time, waiting before each batch while `busy()` (the indexer is in a round, or
    /// a slideshow plays). `Ok(None)` when `stop` is set: a half-done list is never handed out.
    pub fn embed(
        vocab: &Vocabulary,
        model: &dyn EmbedText,
        stop: &Stop,
        busy: &dyn Fn() -> bool,
    ) -> Result<Option<WordVectors>, LooksError> {
        let mut out = WordVectors::default();
        Ok(out.extend(vocab, model, stop, busy)?.then_some(out))
    }

    /// Embeds only the words not held yet (tags new since the first pass), as `embed` does. `Ok(false)` when
    /// stopped; the words embedded until then are kept.
    pub fn extend(
        &mut self,
        vocab: &Vocabulary,
        model: &dyn EmbedText,
        stop: &Stop,
        busy: &dyn Fn() -> bool,
    ) -> Result<bool, LooksError> {
        let held: HashSet<String> = self.0.iter().map(|(w, _)| w.text.to_lowercase()).collect();
        let new: Vec<&Word> = vocab
            .0
            .iter()
            .filter(|w| !held.contains(&w.text.to_lowercase()))
            .collect();
        for batch in new.chunks(BATCH) {
            loop {
                if stop.is_stopped() {
                    return Ok(false);
                }
                if !busy() {
                    break;
                }
                std::thread::sleep(WAIT);
            }
            for w in batch {
                let v = model.embed_text(&prompt(&w.text))?;
                self.0.push(((*w).clone(), quantize(&v)));
            }
        }
        Ok(!stop.is_stopped())
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// One word offered for a picture, with its cosine.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub word: String,
    pub score: f32,
    pub own: bool,
}

/// The cosine of two unit × 127 vectors.
#[allow(clippy::cast_precision_loss)]
fn cosine(a: &[i8; DIM], b: &[i8; DIM]) -> f32 {
    dot(a, b) as f32 / (127.0 * 127.0)
}

/// The words for a picture's vector (or a selection's `mean`): ranked by cosine, the library's own word first on a
/// tie; only those at or over `SUGGEST_FLOOR` and within `SUGGEST_BAND` of the best; at most `SUGGEST_MAX`; none the
/// picture already has (`exclude`, compared without case).
#[must_use]
pub fn suggest(picture: &[i8; DIM], words: &WordVectors, exclude: &[String]) -> Vec<Suggestion> {
    let exclude: HashSet<String> = exclude.iter().map(|t| t.to_lowercase()).collect();
    let mut scored: Vec<Suggestion> = words
        .0
        .iter()
        .filter(|(w, _)| !exclude.contains(&w.text.to_lowercase()))
        .map(|(w, v)| Suggestion {
            word: w.text.clone(),
            score: cosine(picture, v),
            own: w.own,
        })
        .filter(|s| s.score >= SUGGEST_FLOOR)
        .collect();
    scored.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.own.cmp(&a.own)));
    let Some(best) = scored.first().map(|s| s.score) else {
        return scored;
    };
    scored.retain(|s| best - s.score <= SUGGEST_BAND);
    scored.truncate(SUGGEST_MAX);
    scored
}

/// The mean direction of several pictures' vectors, as a unit × 127 vector: what a selection shares. `None` for none.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn mean(vectors: &[[i8; DIM]]) -> Option<[i8; DIM]> {
    if vectors.is_empty() {
        return None;
    }
    let mut sum = [0f32; DIM];
    for v in vectors {
        for (s, x) in sum.iter_mut().zip(v) {
            *s += f32::from(*x);
        }
    }
    let norm = sum.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm == 0.0 {
        return Some([0; DIM]);
    }
    Some(quantize(&sum.map(|x| x / norm)))
}
