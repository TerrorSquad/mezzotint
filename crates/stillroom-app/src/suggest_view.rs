//! Suggested tags in the window (ADR 0024, decision 4): the session's word vectors and the **Suggested** row the tag
//! editor and the viewer's details panel draw.
//!
//! Only while Search by look is on: the `Suggester` lives on the look search's handle, so turning the switch off, a
//! lock, a close and quit let the word vectors go with it. Nothing is applied by itself: the details panel's `+` is
//! one `Edit::PictureTags` through `apply_edit` (it undoes), the tag editor's adds a pending chip written on Done, and
//! a dismissal lasts only as long as the suggester. A picture's vector comes only from the `looks` table, so nothing
//! here loads the picture tower; the words tower is loaded on a background task of its own (never the indexer's
//! threads), which waits while the indexer is in a round or a slideshow plays.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, BackgroundExecutor, Context, Global, Hsla, IntoElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, rems,
};
use stillroom_core::download::{Stop, StopWhy};
use stillroom_core::library::OpenLibrary;
use stillroom_core::looks::LooksError;
use stillroom_core::looks::model::DIM;
use stillroom_core::looks::suggest::{EmbedText, Suggestion, Vocabulary, WordVectors, mean, suggest};

/// The words tower (or a test's stand-in), shared with the task embedding the words.
pub type Words = Arc<dyn EmbedText + Send + Sync>;
/// Loads the words tower when there are words to embed (plain words on failure).
pub type LoadWords = Arc<dyn Fn() -> Result<Words, String> + Send + Sync>;

/// At most this many picked pictures' vectors make a selection's mean.
pub const MEAN_MAX: usize = 500;
/// How often a waiting offer looks at the word pass again.
const POLL: Duration = Duration::from_millis(100);
/// Said where a picture's vector isn't in the index yet.
pub const NOT_LOOKED: &str = "Not looked at yet";
/// Said while the words are embedded the first time in a session.
pub const PREPARING: &str = "Preparing suggestions\u{2026}";

/// Where the session's word pass is.
enum Pass {
    Idle,
    Running,
    /// The vectors, the words they hold (lower case) and the view they were made under.
    Ready(Arc<WordVectors>, Arc<HashSet<String>>, u64),
    Failed(String),
}

/// The session's suggestions: the word vectors (memory only) and the words dismissed per picture.
pub struct Suggester {
    load: LoadWords,
    /// The indexer is in a round (`looks::Progress::busy`).
    indexing: Arc<dyn Fn() -> bool + Send + Sync>,
    /// A slideshow plays: the word pass waits, as the indexer pauses.
    pub playing: Arc<AtomicBool>,
    stop: Stop,
    pass: Mutex<Pass>,
    /// New library tags are being embedded beside the ready vectors.
    extending: AtomicBool,
    dismissed: Mutex<HashMap<(String, String), HashSet<String>>>,
    /// Bumped by `reset`: a word pass started before it lands nothing.
    epoch: AtomicU64,
    /// Words towers loaded, a test hook.
    pub word_loads: Arc<AtomicUsize>,
}

impl Drop for Suggester {
    fn drop(&mut self) {
        // a word pass running notices before its next batch and hands back nothing
        self.stop.stop(StopWhy::Stop);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The words tower, loaded on its first word (and so not at all when every word is held already).
struct Lazy {
    load: LoadWords,
    loads: Arc<AtomicUsize>,
    model: OnceLock<Result<Words, String>>,
}

impl EmbedText for Lazy {
    fn embed_text(&self, text: &str) -> Result<[f32; DIM], LooksError> {
        let model = self.model.get_or_init(|| {
            self.loads.fetch_add(1, Ordering::SeqCst);
            (self.load)()
        });
        match model {
            Ok(m) => m.embed_text(text),
            Err(e) => Err(LooksError::Model(e.clone())),
        }
    }
}

/// What the row shows for a target.
#[derive(Debug, Clone, PartialEq)]
pub enum Offer {
    /// The words are being embedded (the first time this session).
    Preparing,
    /// No picked picture has a vector yet.
    NotLooked,
    Ready(Vec<Suggestion>),
    /// The words tower wouldn't load (plain words).
    Unavailable(String),
}

impl Suggester {
    #[must_use]
    pub fn new(load: LoadWords, indexing: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        Self {
            load,
            indexing,
            playing: Arc::default(),
            stop: Stop::new(),
            pass: Mutex::new(Pass::Idle),
            extending: AtomicBool::new(false),
            dismissed: Mutex::default(),
            epoch: AtomicU64::new(0),
            word_loads: Arc::default(),
        }
    }

    /// The words held now, a test hook: none until the first pass ends.
    #[must_use]
    pub fn words(&self) -> usize {
        match &*lock(&self.pass) {
            Pass::Ready(w, ..) => w.len(),
            _ => 0,
        }
    }

    /// Hides `word` for these pictures until the suggester goes (the session).
    pub fn dismiss(&self, pictures: &[(String, String)], word: &str) {
        let mut d = lock(&self.dismissed);
        for p in pictures {
            d.entry(p.clone()).or_default().insert(word.to_lowercase());
        }
    }

    /// The words dismissed for any of these pictures.
    fn dismissed_for(&self, pictures: &[(String, String)]) -> Vec<String> {
        let d = lock(&self.dismissed);
        pictures.iter().filter_map(|p| d.get(p)).flatten().cloned().collect()
    }

    /// Forgets the word vectors (the view narrowed: a tag only hidden galleries use may be among them).
    pub fn reset(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        *lock(&self.pass) = Pass::Idle;
    }

    fn busy(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let (indexing, playing) = (self.indexing.clone(), self.playing.clone());
        Arc::new(move || indexing() || playing.load(Ordering::SeqCst))
    }

    /// Starts the word pass on a background task of its own when none has run, and embeds tags new since when one
    /// has. Answers the vectors ready now.
    fn words_for(self: &Arc<Self>, lib: &Arc<OpenLibrary>, exec: &BackgroundExecutor) -> Option<Arc<WordVectors>> {
        let sight = lib.sight_generation();
        let mut pass = lock(&self.pass);
        if matches!(&*pass, Pass::Ready(.., s) if *s != sight) {
            *pass = Pass::Idle;
        }
        match &*pass {
            Pass::Ready(words, held, _) => {
                let words = words.clone();
                let held = held.clone();
                drop(pass);
                self.extend(lib, &words, &held, sight, exec);
                Some(words)
            }
            Pass::Running | Pass::Failed(_) => None,
            Pass::Idle => {
                *pass = Pass::Running;
                drop(pass);
                self.spawn_pass(lib, None, sight, exec);
                None
            }
        }
    }

    /// Embeds the tags the library uses that the vectors don't hold yet, once at a time.
    fn extend(
        self: &Arc<Self>,
        lib: &Arc<OpenLibrary>,
        words: &WordVectors,
        held: &HashSet<String>,
        sight: u64,
        exec: &BackgroundExecutor,
    ) {
        let Ok(vocab) = Vocabulary::build(lib) else { return };
        let new = vocab.0.iter().any(|w| w.own && !held.contains(&w.text.to_lowercase()));
        if new && !self.extending.swap(true, Ordering::SeqCst) {
            self.spawn_pass(lib, Some(words.clone()), sight, exec);
        }
    }

    /// The word pass: the vocabulary read, then embedded off the UI thread and off the indexer's threads. The library
    /// is let go before the first word; a suggester gone meanwhile (the switch off, a lock) stops it.
    fn spawn_pass(
        self: &Arc<Self>,
        lib: &Arc<OpenLibrary>,
        from: Option<WordVectors>,
        sight: u64,
        exec: &BackgroundExecutor,
    ) {
        let me = Arc::downgrade(self);
        let lib = Arc::downgrade(lib);
        let (stop, busy, epoch) = (self.stop.clone(), self.busy(), self.epoch.load(Ordering::SeqCst));
        let lazy = Lazy {
            load: self.load.clone(),
            loads: self.word_loads.clone(),
            model: OnceLock::new(),
        };
        exec.spawn(async move {
            let extending = from.is_some();
            let vocab = lib.upgrade().map(|l| Vocabulary::build(&l));
            let got = match vocab {
                Some(Ok(vocab)) => {
                    let mut words = from.unwrap_or_default();
                    match words.extend(&vocab, &lazy, &stop, &*busy) {
                        Ok(true) => {
                            let held = vocab.0.iter().map(|w| w.text.to_lowercase()).collect();
                            Some(Ok((words, held)))
                        }
                        Ok(false) => None,
                        Err(e) => Some(Err(e.to_string())),
                    }
                }
                Some(Err(_)) => Some(Err("The library's tags couldn't be read".to_string())),
                None => None,
            };
            let Some(me) = me.upgrade() else { return };
            if extending {
                me.extending.store(false, Ordering::SeqCst);
            }
            if me.epoch.load(Ordering::SeqCst) != epoch {
                return;
            }
            let mut pass = lock(&me.pass);
            match got {
                Some(Ok((words, held))) => *pass = Pass::Ready(Arc::new(words), Arc::new(held), sight),
                // a failed extension keeps the words held; a failed first pass says why
                Some(Err(e)) if !extending => *pass = Pass::Failed(e),
                None if !extending => *pass = Pass::Idle,
                _ => {}
            }
        })
        .detach();
    }
}

/// The suggester of the open library while Search by look is on, as the views find it. Weak: the look search's
/// handle owns it, so it goes when the handle does.
#[derive(Default)]
pub struct Current(pub Weak<Suggester>);

impl Global for Current {}

/// The session's suggester, when suggestions can be offered now.
#[must_use]
pub fn current(cx: &App) -> Option<Weak<Suggester>> {
    cx.try_global::<Current>()
        .filter(|c| c.0.strong_count() > 0)
        .map(|c| c.0.clone())
}

/// Sets (or clears) the suggester the views find.
pub fn publish(s: Option<&Arc<Suggester>>, cx: &mut App) {
    cx.set_global(Current(s.map_or_else(Weak::new, Arc::downgrade)));
}

/// What to offer for `pictures` (one, or a selection's mean of at most `MEAN_MAX`), leaving out `exclude` (the tags
/// they already have) and the words dismissed for them. Runs off the UI thread; waits for the session's word pass.
/// `None` when the suggester went meanwhile.
pub async fn offer(
    s: Weak<Suggester>,
    lib: Arc<OpenLibrary>,
    pictures: Vec<(String, String)>,
    exclude: Vec<String>,
    exec: BackgroundExecutor,
) -> Option<Offer> {
    let vectors: Vec<[i8; DIM]> = pictures
        .iter()
        .take(MEAN_MAX)
        .filter_map(|(g, f)| lib.look_vector(g, f).ok().flatten())
        .collect();
    let Some(picture) = mean(&vectors) else {
        return Some(Offer::NotLooked);
    };
    let picture = if vectors.len() == 1 { vectors[0] } else { picture };
    let words = loop {
        let me = s.upgrade()?;
        if let Some(w) = me.words_for(&lib, &exec) {
            break w;
        }
        if let Pass::Failed(e) = &*lock(&me.pass) {
            return Some(Offer::Unavailable(e.clone()));
        }
        drop(me);
        exec.timer(POLL).await;
    };
    let me = s.upgrade()?;
    let mut exclude = exclude;
    exclude.extend(me.dismissed_for(&pictures));
    Some(Offer::Ready(suggest(&picture, &words, &exclude)))
}

/// A view that offers suggestions: what its `+` and `×` do with a word.
pub trait Offers: 'static + Sized {
    fn accept(&mut self, word: &str, window: &mut Window, cx: &mut Context<Self>);
    fn dismiss(&mut self, word: &str, cx: &mut Context<Self>);
}

/// The **Suggested** row's body: a chip per word (`+` adds it, `×` dismisses it), or what is happening instead.
/// `prefix` keys its elements (`{prefix}-{word}`, `{prefix}-dismiss-{word}`); `muted` colours its plain text.
pub fn row<V: Offers>(prefix: &'static str, offer: Option<&Offer>, muted: Hsla, cx: &mut Context<V>) -> AnyElement {
    let note = |s: &str| {
        let s = SharedString::from(s.to_string());
        div()
            .text_size(rems(0.75))
            .text_color(muted)
            .child(s.clone().test_text(s))
            .into_any_element()
    };
    let words = match offer {
        None | Some(Offer::Preparing) => return note(PREPARING),
        Some(Offer::NotLooked) => return note(NOT_LOOKED),
        Some(Offer::Unavailable(why)) => return note(why),
        Some(Offer::Ready(words)) if words.is_empty() => return note("Nothing to suggest"),
        Some(Offer::Ready(words)) => words,
    };
    let chips = words.iter().map(|s| {
        let (add, gone) = (s.word.clone(), s.word.clone());
        let accept = crate::actions::find("tags.accept_suggestion");
        div()
            .flex()
            .items_center()
            .gap_0p5()
            .child(
                crate::tag_editor::chip(
                    SharedString::from(format!("{prefix}-{}", s.word)),
                    format!("+ {}", s.word),
                    cx,
                )
                .cursor_pointer()
                .when_some(accept, |d, a| {
                    let label = a.label;
                    d.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx))
                })
                .on_click(cx.listener(move |v, _, window, cx| v.accept(&add, window, cx)))
                .test_support(),
            )
            .child(
                crate::chrome::action_button(
                    SharedString::from(format!("{prefix}-dismiss-{}", s.word)),
                    "tags.dismiss_suggestion",
                )
                .xsmall()
                .on_click(cx.listener(move |v, _, _, cx| v.dismiss(&gone, cx))),
            )
    });
    div().flex().flex_wrap().gap_1().children(chips).into_any_element()
}
