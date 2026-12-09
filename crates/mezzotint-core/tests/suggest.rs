//! Suggested tags (ADR 0024, decision 4): the vocabulary, the word pass and the pick, with a fake words tower.
#![allow(clippy::unwrap_used)]
use crate::common;

use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::edits::Edit;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::LooksError;
use mezzotint_core::looks::model::DIM;
use mezzotint_core::looks::suggest::{
    EmbedText, OWN_MAX, SUGGEST_BAND, SUGGEST_FLOOR, SUGGEST_MAX, Vocabulary, WordVectors, builtin_words, mean, prompt,
    suggest,
};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const NOW: u64 = 1_800_000_000_000;

/// A unit vector at `cos` to the first axis, the rest of it on axis `side` (so words on different sides don't
/// overlap one another much).
fn at(cos: f32, side: usize) -> [f32; DIM] {
    let mut v = [0f32; DIM];
    v[0] = cos;
    v[side] = (1.0 - cos * cos).sqrt();
    v
}

/// The picture: the first axis.
fn picture() -> [i8; DIM] {
    let mut v = [0i8; DIM];
    v[0] = 127;
    v
}

/// A words tower from a table of word to cosine with `picture()`; any other word is far off. Counts its calls.
struct Fake {
    table: HashMap<String, f32>,
    calls: AtomicUsize,
    asked: Mutex<Vec<String>>,
}

impl Fake {
    fn new(table: &[(&str, f32)]) -> Fake {
        Fake {
            table: table.iter().map(|(w, c)| (prompt(w), *c)).collect(),
            calls: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
        }
    }
}

impl EmbedText for Fake {
    fn embed_text(&self, text: &str) -> Result<[f32; DIM], LooksError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        self.asked.lock().unwrap().push(text.to_owned());
        Ok(at(self.table.get(text).copied().unwrap_or(0.0), 1 + n % (DIM - 1)))
    }
}

fn never() -> bool {
    false
}

fn vectors(vocab: &Vocabulary, fake: &Fake) -> WordVectors {
    WordVectors::embed(vocab, fake, &Stop::new(), &never).unwrap().unwrap()
}

fn own_only(tags: &[&str]) -> Vocabulary {
    let mut v = Vocabulary::from_tags(tags.iter().map(ToString::to_string));
    v.0.retain(|w| w.own);
    v
}

fn words(s: &[mezzotint_core::looks::suggest::Suggestion]) -> Vec<&str> {
    s.iter().map(|s| s.word.as_str()).collect()
}

fn library() -> (tempfile::TempDir, OpenLibrary) {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    common::fixture_library("plain", &data);
    let lib = OpenLibrary::open(data, &|_| None, None).unwrap();
    lib.sync().unwrap();
    (d, lib)
}

fn gallery_names(lib: &OpenLibrary) -> Vec<String> {
    lib.galleries().unwrap().into_iter().map(|g| g.name).collect()
}

#[test]
fn vocabulary_own_tags_first() {
    let (_d, lib) = library();
    let g = gallery_names(&lib);
    assert!(g.len() >= 2);
    lib.apply(
        &Edit::Tags(vec![
            (g[0].clone(), vec!["harbour".into(), "Zeppelin".into()]),
            (g[1].clone(), vec!["Zeppelin".into()]),
        ]),
        NOW,
    )
    .unwrap();
    let v = Vocabulary::build(&lib).unwrap();
    let own: Vec<&str> = v.0.iter().take_while(|w| w.own).map(|w| w.text.as_str()).collect();
    assert_eq!(
        &own[..2],
        ["zeppelin", "harbour"],
        "most used first (tags are kept lowercase)"
    );
    assert!(v.0[own.len()..].iter().all(|w| !w.own), "then the built-in words");
    // "harbour" is a built-in word too: it counts once, as the library's
    assert_eq!(v.0.iter().filter(|w| w.text.eq_ignore_ascii_case("harbour")).count(), 1);
    assert!(v.0.len() > own.len() + 300);
}

#[test]
fn vocabulary_skips_hidden_galleries() {
    let (_d, lib) = library();
    let g = gallery_names(&lib);
    lib.apply(&Edit::Tags(vec![(g[0].clone(), vec!["secretword".into()])]), NOW)
        .unwrap();
    let has = |lib: &OpenLibrary| Vocabulary::build(lib).unwrap().0.iter().any(|w| w.text == "secretword");
    assert!(has(&lib));
    lib.apply(&Edit::Hide(vec![(g[0].clone(), true)]), NOW).unwrap();
    assert!(!has(&lib), "a tag used only in a hidden gallery is never offered");
}

#[test]
fn vocabulary_capped() {
    let tags = (0..OWN_MAX + 50).map(|i| format!("tag{i}"));
    let v = Vocabulary::from_tags(tags);
    assert_eq!(v.0.iter().filter(|w| w.own).count(), OWN_MAX);
    assert_eq!(
        v.0[OWN_MAX - 1].text,
        format!("tag{}", OWN_MAX - 1),
        "the most used kept"
    );
    // case-insensitive duplicates once, the first spelling kept
    let v = Vocabulary::from_tags(["Sky".to_string(), "sky".to_string(), "SKY".to_string()]);
    assert_eq!(v.0.iter().filter(|w| w.text.eq_ignore_ascii_case("sky")).count(), 1);
    assert_eq!(v.0[0].text, "Sky");
}

#[test]
fn suggest_floor_and_band() {
    let table = [
        ("best", 0.30),
        ("near", 0.27),
        ("edge", 0.30 - SUGGEST_BAND + 0.005),
        ("outside", 0.30 - SUGGEST_BAND - 0.01),
        ("low", SUGGEST_FLOOR - 0.01),
    ];
    let fake = Fake::new(&table);
    let vocab = own_only(&table.map(|(w, _)| w));
    let got = suggest(&picture(), &vectors(&vocab, &fake), &[]);
    assert_eq!(words(&got), ["best", "near", "edge"]);
    assert!(got.windows(2).all(|w| w[0].score >= w[1].score));
    assert!((got[0].score - 0.30).abs() < 0.02, "{}", got[0].score);
    // nothing over the floor: nothing at all
    let fake = Fake::new(&[("weak", 0.2), ("weaker", 0.1)]);
    let vocab = own_only(&["weak", "weaker"]);
    assert_eq!(suggest(&picture(), &vectors(&vocab, &fake), &[]), []);
}

#[test]
fn suggest_excludes_present_tags() {
    let table = [("sky", 0.30), ("sea", 0.29), ("sand", 0.28)];
    let fake = Fake::new(&table);
    let wv = vectors(&own_only(&table.map(|(w, _)| w)), &fake);
    let got = suggest(&picture(), &wv, &["SKY".to_string()]);
    assert_eq!(words(&got), ["sea", "sand"]);
}

#[test]
fn suggest_at_most_six() {
    let names: Vec<String> = (0..20).map(|i| format!("w{i:02}")).collect();
    #[allow(clippy::cast_precision_loss)]
    let table: Vec<(&str, f32)> = names
        .iter()
        .enumerate()
        .map(|(i, w)| (w.as_str(), 0.30 - i as f32 * 0.001))
        .collect();
    let fake = Fake::new(&table);
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let got = suggest(&picture(), &vectors(&own_only(&refs), &fake), &[]);
    assert_eq!(got.len(), SUGGEST_MAX);
    assert_eq!(words(&got), &refs[..SUGGEST_MAX]);
}

#[test]
fn own_tag_outranks_builtin_on_tie() {
    // "forest" is built in; "woodland" is the library's own, at the same cosine
    let fake = Fake::new(&[("forest", 0.3), ("woodland", 0.3)]);
    let mut vocab = Vocabulary::from_tags(["woodland".to_string()]);
    vocab.0.retain(|w| w.own || w.text == "forest");
    assert_eq!(vocab.0.len(), 2);
    assert!(!vocab.0[1].own);
    let got = suggest(&picture(), &vectors(&vocab, &fake), &[]);
    assert_eq!(words(&got), ["woodland", "forest"]);
    assert!(got[0].own && !got[1].own);
}

#[test]
fn embed_waits_while_busy() {
    let fake = Fake::new(&[]);
    let vocab = own_only(&["a", "b", "c"]);
    let checks = AtomicUsize::new(0);
    // busy for the first three looks: nothing is embedded until it clears
    let busy = || {
        let n = checks.fetch_add(1, Ordering::SeqCst);
        if n < 3 {
            assert_eq!(fake.calls.load(Ordering::SeqCst), 0, "embedded while busy");
            true
        } else {
            false
        }
    };
    let wv = WordVectors::embed(&vocab, &fake, &Stop::new(), &busy).unwrap().unwrap();
    assert_eq!(wv.len(), 3);
    assert!(checks.load(Ordering::SeqCst) >= 4);
    assert_eq!(fake.calls.load(Ordering::SeqCst), 3);
}

#[test]
fn embed_stops_on_stop() {
    let fake = Fake::new(&[]);
    let vocab = own_only(&["a", "b"]);
    let stop = Stop::new();
    // stopped while waiting on a busy indexer: no list handed out, nothing embedded
    let busy = || {
        stop.stop(StopWhy::Stop);
        true
    };
    assert!(WordVectors::embed(&vocab, &fake, &stop, &busy).unwrap().is_none());
    assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
    let stop = Stop::new();
    stop.stop(StopWhy::Stop);
    assert!(WordVectors::embed(&vocab, &fake, &stop, &never).unwrap().is_none());
}

#[test]
fn extend_embeds_only_new() {
    let fake = Fake::new(&[]);
    let mut wv = vectors(&own_only(&["sky", "sea"]), &fake);
    fake.asked.lock().unwrap().clear();
    assert!(
        wv.extend(&own_only(&["sky", "Sea", "sand"]), &fake, &Stop::new(), &never)
            .unwrap()
    );
    assert_eq!(*fake.asked.lock().unwrap(), [prompt("sand")]);
    assert_eq!(wv.len(), 3);
}

#[test]
fn mean_is_the_shared_direction() {
    assert_eq!(mean(&[]), None);
    let mut a = [0i8; DIM];
    a[0] = 127;
    let mut b = [0i8; DIM];
    b[1] = 127;
    let m = mean(&[a, b]).unwrap();
    assert_eq!((m[0], m[1]), (90, 90), "45 degrees between them, unit length");
    assert_eq!(mean(&[a]).unwrap(), a);
}

#[test]
fn words_txt_is_lowercase_sfw_unique() {
    const DENY: &[&str] = &[
        "nude", "naked", "sex", "sexy", "porn", "nsfw", "erotic", "lingerie", "breasts", "gore", "blood", "kill",
        "gun", "drugs",
    ];
    let words: Vec<&str> = builtin_words().collect();
    assert!((300..=600).contains(&words.len()), "{}", words.len());
    let mut seen = std::collections::HashSet::new();
    for w in &words {
        assert_eq!(*w, w.to_lowercase(), "lowercase: {w}");
        assert_eq!(*w, w.trim());
        assert!(
            w.chars().all(|c| c.is_ascii_lowercase() || c == ' '),
            "plain letters: {w}"
        );
        assert!(seen.insert(*w), "once: {w}");
        assert!(!w.split(' ').any(|p| DENY.contains(&p)), "safe for work: {w}");
    }
}

/// Every file under the data folder with its bytes.
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.insert(
                    p.strip_prefix(root).unwrap().display().to_string(),
                    std::fs::read(&p).unwrap(),
                );
            }
        }
    }
    out
}

#[test]
fn suggest_never_writes() {
    let (d, lib) = library();
    let g = gallery_names(&lib);
    let file = lib.play(Some(std::slice::from_ref(&g[0]))).unwrap()[0].1.file.clone();
    // the index made and settled before the look
    let _ = Vocabulary::build(&lib).unwrap();
    assert_eq!(lib.look_vector(&g[0], &file).unwrap(), None, "not looked at yet");
    let before = tree(d.path());
    let vocab = Vocabulary::build(&lib).unwrap();
    let fake = Fake::new(&[("sky", 0.3)]);
    let wv = vectors(&vocab, &fake);
    let _ = suggest(&picture(), &wv, &[]);
    let _ = lib.look_vector(&g[0], &file).unwrap();
    assert_eq!(tree(d.path()), before, "nothing written");
}

#[test]
fn look_vector_reads_the_stored_one() {
    let (_d, lib) = library();
    let g = gallery_names(&lib);
    let file = lib.play(Some(std::slice::from_ref(&g[0]))).unwrap()[0].1.file.clone();
    let todo = lib.looks_todo(true).unwrap();
    let progress = mezzotint_core::looks::Progress::default();
    let embed = |_: &image::DynamicImage| Some(at(0.6, 1));
    lib.index_looks(&todo, Some(&embed), &progress).unwrap();
    assert!(!progress.busy.load(Ordering::SeqCst), "busy only during a round");
    let v = lib.look_vector(&g[0], &file).unwrap().unwrap();
    assert_eq!((v[0], v[1]), (76, 102));
    assert!(lib.look_vector(&g[0], "../x.jpg").is_err());
}

/// Needs the model and the demo library (`tools/demo-library.sh`): `MEZZOTINT_SUGGEST_DATA=<data folder>` with the
/// model under it and the looks indexed. Prints the top words for ten pictures, to check the constants against.
#[test]
#[ignore = "needs the CLIP model and the demo library"]
fn real_model_top_words() {
    let data = std::env::var("MEZZOTINT_SUGGEST_DATA").expect("MEZZOTINT_SUGGEST_DATA");
    let lib = OpenLibrary::open(data.into(), &|_| None, None).unwrap();
    let model = mezzotint_core::looks::model::Model::load_text(&lib.paths().own_dir).unwrap();
    let vocab = Vocabulary::build(&lib).unwrap();
    let wv = WordVectors::embed(&vocab, &model, &Stop::new(), &never)
        .unwrap()
        .unwrap();
    let vs = lib.load_vectors().unwrap();
    for (file, v) in vs.0.iter().take(10) {
        let got = suggest(v, &wv, &[]);
        let shown: Vec<String> = got.iter().map(|s| format!("{} {:.3}", s.word, s.score)).collect();
        println!("{file}: {}", shown.join(", "));
    }
}
