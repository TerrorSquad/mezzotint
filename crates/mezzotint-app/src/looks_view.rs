//! Search by look in the window (ADR 0015): the indexer's handle (its thread, its progress, the loaded model), the
//! look controls beside a search box (By look, a colour, a dropped picture), and a look search run off the UI thread
//! into the ranked results screen.
//!
//! The controls are their own small view and never touch the search box's text handling: By look only listens for
//! Enter on the box it is given.

use crate::app::{MezzotintApp, Screen};
use crate::{chrome, screens};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, EventEmitter, ExternalPaths, Global,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription, Task,
    TestSupportExt as _, WeakEntity, Window, div, rems, transparent_black,
};
use image::DynamicImage;
use mezzotint_core::download::queue::ModelFetch;
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::model::{DIM, Model, ModelState, model_state};
use mezzotint_core::looks::{DROP_BYTES, Embed, LookSearch, Progress, Vectors};
use mezzotint_core::paths::LibraryError;
use std::io::Read as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::suggest_view::{LoadWords, Suggester, Words};

/// A picture to its vector: the model's picture tower, or a test's stand-in.
pub type EmbedFn = Arc<dyn Fn(&DynamicImage) -> Option<[f32; DIM]> + Send + Sync>;

/// Loads the picture tower for a round that has pictures to look at (plain words on failure, never a name).
type LoadEmbed = Arc<dyn Fn() -> Result<EmbedFn, String> + Send + Sync>;

/// The indexer reads the vectors again after each batch this long, so searches see the new pictures.
const BATCH: usize = 500;
/// Once everything is looked at, how long before the indexer checks for new pictures.
const RECHECK: Duration = Duration::from_secs(300);
/// How often the window checks the counters and a download; it redraws only when one of them moved.
const POLL: Duration = Duration::from_secs(1);
/// The words tower is let go after this long without a words search.
const TEXT_IDLE: Duration = Duration::from_secs(120);
/// Said while the first words search loads the words tower.
pub const SEARCHING: &str = "Searching\u{2026}";

/// What the indexer thread shares with the window.
#[derive(Default)]
pub struct Shared {
    /// The batch running now (its pause and stop are the whole indexer's).
    pub progress: Progress,
    /// Pictures finished in this round's earlier batches, and the round's whole list.
    pub base: AtomicUsize,
    pub all: AtomicUsize,
    pub vectors: Mutex<Option<Arc<Vectors>>>,
    /// Why the indexer can't go on now (the index failed, the folder is unplugged): plain words, never a picture's
    /// name. It tries again after `RECHECK`.
    pub problem: Mutex<Option<String>>,
    /// The picture tower while a round with pictures to look at holds it (a dropped picture's search borrows it).
    /// Let go when the round ends, so an idle indexer holds no model memory (ADR 0015).
    pub model: Mutex<Option<Arc<Model>>>,
    /// Why the picture tower wouldn't load: the indexer then goes on with colours only.
    pub model_problem: Mutex<Option<String>>,
    /// Picture towers loaded (or a test's stand-in handed out), a test hook: suggestions never add one.
    pub vision_loads: AtomicUsize,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Shared {
    #[must_use]
    pub fn done(&self) -> usize {
        self.base.load(Ordering::SeqCst) + self.progress.done.load(Ordering::SeqCst)
    }

    /// Pictures still to look at in this round.
    #[must_use]
    pub fn left(&self) -> usize {
        self.all.load(Ordering::SeqCst).saturating_sub(self.done())
    }

    #[must_use]
    pub fn vectors(&self) -> Option<Arc<Vectors>> {
        lock(&self.vectors).clone()
    }

    /// The picture tower, while the indexer holds it.
    #[must_use]
    pub fn model(&self) -> Option<Arc<Model>> {
        lock(&self.model).clone()
    }

    /// What the window shows of the indexer: when this changes, it redraws.
    fn seen(&self) -> (usize, usize, bool, bool) {
        (
            self.done(),
            self.all.load(Ordering::SeqCst),
            lock(&self.problem).is_some(),
            lock(&self.model_problem).is_some(),
        )
    }
}

/// The open library's look search: made when Search by look is on, let go (so stopped) when it is turned off or the
/// library is (lock, close, quit, another folder).
pub struct LooksHandle {
    pub shared: Arc<Shared>,
    /// The model is downloaded: the indexer loads its picture tower for each round with pictures to look at.
    pub ready: bool,
    /// Pause in Settings (a slideshow pauses it too, without this).
    pub user_paused: bool,
    /// The model download running now, and its stop.
    pub fetch: Option<(Arc<ModelFetch>, Stop)>,
    /// What went wrong with the download or the model, said in Settings.
    pub problem: Option<String>,
    /// The words tower, loaded for a words search and let go when idle.
    pub text: Option<Arc<Model>>,
    text_idle: Option<Task<()>>,
    /// Suggested tags' word vectors and dismissals, with the model present: they go with the handle.
    pub suggest: Option<Arc<Suggester>>,
    _poll: Option<Task<()>>,
}

impl Drop for LooksHandle {
    fn drop(&mut self) {
        // the thread notices between pictures and lets its library handle go; nothing waits for it here
        self.shared.progress.stop.store(true, Ordering::SeqCst);
        if let Some((_, stop)) = &self.fetch {
            stop.stop(StopWhy::Stop);
        }
    }
}

/// Settings' Search by look as the toolbars see it: whether it is on, and whether words can be searched.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LooksUi {
    pub on: bool,
    pub model: bool,
}

impl Global for LooksUi {}

fn looks_ui(cx: &App) -> LooksUi {
    cx.try_global::<LooksUi>().copied().unwrap_or_default()
}

/// One round: what isn't looked at yet, in batches, with the picture tower loaded only when there is something to
/// look at. Err is why it can't go on now (said in Settings, tried again next round).
fn round(lib: &OpenLibrary, load: &mut Option<LoadEmbed>, shared: &Shared) -> Result<(), String> {
    let stopped = || shared.progress.stop.load(Ordering::SeqCst);
    // what is in the index already, for the searches until the first batch ends
    if load.is_some()
        && let Ok(v) = lib.load_vectors()
    {
        *lock(&shared.vectors) = Some(Arc::new(v));
    }
    let todo = lib.looks_todo(load.is_some()).map_err(|e| screens::problem_text(&e))?;
    *lock(&shared.problem) = None;
    shared.base.store(0, Ordering::SeqCst);
    shared.progress.done.store(0, Ordering::SeqCst);
    shared.all.store(todo.len(), Ordering::SeqCst);
    let embed = match load.as_ref().filter(|_| !todo.is_empty()).map(|l| {
        shared.vision_loads.fetch_add(1, Ordering::SeqCst);
        l()
    }) {
        Some(Ok(e)) => Some(e),
        Some(Err(p)) => {
            // colours only from now on: the pictures listed for their vector are listed again without it
            *lock(&shared.model_problem) = Some(p);
            *load = None;
            return Ok(());
        }
        None => None,
    };
    for batch in todo.chunks(BATCH) {
        if stopped() {
            break;
        }
        lib.index_looks(batch, embed.as_deref().map(|f| f as Embed<'_>), &shared.progress)
            .map_err(|e| screens::problem_text(&e))?;
        let done = shared.progress.done.swap(0, Ordering::SeqCst);
        shared.base.fetch_add(done, Ordering::SeqCst);
        if embed.is_some()
            && let Ok(v) = lib.load_vectors()
        {
            *lock(&shared.vectors) = Some(Arc::new(v));
        }
    }
    Ok(())
}

/// The indexer: rounds, each followed by a wait for new pictures. Holds the library only while a round runs, so a
/// lock lets it go at once between rounds, and the picture tower only while a round has pictures to look at.
fn spawn_indexer(lib: Weak<OpenLibrary>, load: Option<LoadEmbed>, shared: Arc<Shared>) {
    let run = move || {
        let mut load = load;
        let stopped = || shared.progress.stop.load(Ordering::SeqCst);
        while !stopped() {
            let Some(lib) = lib.upgrade() else { return };
            let all_vectors = load.is_some();
            let got = round(&lib, &mut load, &shared);
            // the round's model goes with it (a search still using it keeps it until that search ends)
            lock(&shared.model).take();
            drop(lib);
            match got {
                // the model wouldn't load: straight on with colours only
                Ok(()) if all_vectors && load.is_none() => continue,
                Ok(()) => {}
                // an unplugged folder or a failing index: said, and tried again after the wait
                Err(p) => *lock(&shared.problem) = Some(p),
            }
            let steps = RECHECK.as_millis() / 200;
            for _ in 0..steps {
                if stopped() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    };
    if std::thread::Builder::new()
        .name("mezzotint-looks".into())
        .spawn(run)
        .is_err()
    {
        eprintln!("mezzotint: the look indexer couldn't start");
    }
}

/// The real picture tower, loaded from disk (its digest checked) and shared for searches while the round holds it.
fn load_vision(own: std::path::PathBuf, shared: &Arc<Shared>) -> LoadEmbed {
    let shared = Arc::downgrade(shared);
    Arc::new(move || {
        let model = Arc::new(Model::load_vision(&own).map_err(|e| e.to_string())?);
        if let Some(s) = shared.upgrade() {
            *lock(&s.model) = Some(model.clone());
        }
        Ok(Arc::new(move |img: &DynamicImage| model.embed_image(img).ok()) as EmbedFn)
    })
}

/// What a look search asked for, as its results' header says it. Never a dropped file's name.
#[derive(Clone, PartialEq, Eq)]
pub enum Asked {
    Words(String),
    Colour([u8; 3]),
    Dropped,
    LikeThis,
}

impl Asked {
    #[must_use]
    pub fn of(q: &LookSearch) -> Asked {
        match q {
            LookSearch::Words(w) => Asked::Words(w.trim().to_string()),
            LookSearch::Colour(rgb) => Asked::Colour(*rgb),
            LookSearch::Image(_) => Asked::Dropped,
            LookSearch::LikeThis(..) => Asked::LikeThis,
        }
    }

    #[must_use]
    pub fn header(&self) -> String {
        match self {
            Asked::Words(w) => format!("Looks like \u{201c}{w}\u{201d}"),
            Asked::Colour(c) => format!("Mostly {}", hex(*c)),
            Asked::Dropped => "Like the dropped picture".into(),
            Asked::LikeThis => "More like this".into(),
        }
    }
}

/// A look search's ranked hits, what the results grid lists in order.
#[derive(Clone, PartialEq, Eq)]
pub struct LookResults {
    pub asked: Asked,
    /// (gallery folder, file), best first.
    pub hits: Vec<(String, String)>,
    /// Pictures the indexer hadn't looked at yet when it ran.
    pub still: usize,
}

/// Typed words are library data: never in a log.
impl std::fmt::Debug for LookResults {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "LookResults({} hits)", self.hits.len())
    }
}

impl LookResults {
    /// The toolbar's meta under the header.
    #[must_use]
    pub fn meta(&self, shown: usize) -> String {
        let n = crate::listing::plural(shown, "picture", "pictures");
        match self.still {
            0 => n,
            s => format!("{n} \u{b7} Still looking at {} pictures", thousands(s)),
        }
    }
}

/// "#c33300".
#[must_use]
pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// 12340 as "12,340".
#[must_use]
pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The colour the button starts at, so its swatch is never blank and Find this colour always has one to search.
pub const START_COLOUR: [u8; 3] = [0xc3, 0x33, 0x00];

fn hsla([r, g, b]: [u8; 3]) -> gpui_kit::Hsla {
    gpui_kit::Rgba {
        r: f32::from(r) / 255.,
        g: f32::from(g) / 255.,
        b: f32::from(b) / 255.,
        a: 1.,
    }
    .into()
}

/// A look search asked for from a toolbar, a menu or the viewer; the app runs it.
pub struct LookAsk(pub LookSearch);

/// By look, the colour button and the drop target, beside a search box.
pub struct LookControls {
    pub by_look: bool,
    /// The colour shown on the button, for Find this colour (`START_COLOUR` until one is picked).
    pub picked: Option<[u8; 3]>,
    colour: Entity<ColorPickerState>,
    /// The search box whose words By look sends (Galleries'); none where there is no box.
    search: Option<Entity<InputState>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<LookAsk> for LookControls {}

impl LookControls {
    pub fn new(search: Option<Entity<InputState>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let colour = cx.new(|cx| ColorPickerState::new(window, cx).default_value(hsla(START_COLOUR)));
        let mut subscriptions = vec![
            cx.subscribe(&colour, |this: &mut Self, _, e: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(c) = e;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to 0..=255 first
                let byte = |v: f32| (v * 255.).round().clamp(0., 255.) as u8;
                this.picked = c.map(|c| {
                    let rgb = c.to_rgb();
                    [byte(rgb.r), byte(rgb.g), byte(rgb.b)]
                });
                cx.notify();
            }),
            cx.observe_global::<LooksUi>(|_, cx| cx.notify()),
        ];
        if let Some(s) = &search {
            subscriptions.push(cx.subscribe(s, |this: &mut Self, input, e: &InputEvent, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) && this.by_look && looks_ui(cx).model {
                    let words = input.read(cx).value().trim().to_string();
                    if !words.is_empty() {
                        cx.emit(LookAsk(LookSearch::Words(words)));
                    }
                }
            }));
        }
        LookControls {
            by_look: false,
            picked: Some(START_COLOUR),
            colour,
            search,
            _subscriptions: subscriptions,
        }
    }

    /// Sets the button's colour, as a pick in the picker would (its swatch shows it).
    pub fn set_colour(&mut self, rgb: [u8; 3], window: &mut Window, cx: &mut Context<Self>) {
        self.colour.update(cx, |c, cx| c.set_value(hsla(rgb), window, cx));
        self.picked = Some(rgb);
        cx.notify();
    }

    /// Searches for the picked colour.
    pub fn search_colour(&mut self, cx: &mut Context<Self>) {
        if let Some(rgb) = self.picked {
            cx.emit(LookAsk(LookSearch::Colour(rgb)));
        }
    }

    /// One picture file dropped on the box: read (at most the cap and a byte, so a bigger one is refused as too
    /// big) off the UI thread, and searched with. Nothing of it is kept or written, and its path is never shown.
    pub fn dropped(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let [path] = paths.paths() else { return };
        let path = path.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let bytes = cx
                .background_spawn(async move {
                    let mut bytes = Vec::new();
                    // an unreadable file searches with nothing, which the search says it can't read
                    let _ =
                        std::fs::File::open(&path).and_then(|f| f.take(DROP_BYTES as u64 + 1).read_to_end(&mut bytes));
                    bytes
                })
                .await;
            let _ = this.update(cx, |_, cx| cx.emit(LookAsk(LookSearch::Image(bytes))));
        })
        .detach();
    }
}

/// `el` (a search box) as the drop target for one picture file, ringed while a file is dragged over it. Unchanged
/// while Search by look is off.
pub fn drop_target(el: AnyElement, controls: &Entity<LookControls>, cx: &App) -> AnyElement {
    if !looks_ui(cx).on {
        return el;
    }
    let controls = controls.downgrade();
    div()
        .id("search-drop")
        // a flex row that gives way as the box inside does, down to the box's least width (8 rem on every toolbar)
        .flex()
        .min_w(rems(8.))
        .rounded_md()
        .border_2()
        .border_color(transparent_black())
        .drag_over::<ExternalPaths>(|s, _, _, cx| s.border_color(cx.theme().ring))
        .on_drop(move |paths: &ExternalPaths, _, cx| {
            // the box's search by picture, never also the main area's drop to import (M46 decision 5)
            cx.stop_propagation();
            let _ = controls.update(cx, |c, cx| c.dropped(paths, cx));
        })
        .test_support()
        .child(el)
        .into_any_element()
}

/// Whether a colour is picked in `controls`, or `None` while Search by look is off (More leaves its colour rows out).
#[must_use]
pub fn colour_picked(controls: Option<&Entity<LookControls>>, cx: &App) -> Option<bool> {
    let c = controls.filter(|_| looks_ui(cx).on)?;
    Some(c.read(cx).picked.is_some())
}

/// A search box with its look controls: the box as a drop target, and the controls to set beside it.
pub fn beside(
    search: AnyElement,
    controls: Option<&Entity<LookControls>>,
    cx: &App,
) -> (AnyElement, Option<AnyElement>) {
    match controls {
        Some(c) => (drop_target(search, c, cx), Some(c.clone().into_any_element())),
        None => (search, None),
    }
}

impl Render for LookControls {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = looks_ui(cx);
        if !ui.on {
            return div().into_any_element();
        }
        // icons with tooltips, so the toolbar keeps room for its own buttons at 1024 px
        let toggle = self.search.is_some().then(|| {
            chrome::icon_button(
                "search-by-look-toggle",
                IconName::ScanSearch,
                if ui.model {
                    "By look: search the typed words by what pictures show; press Enter"
                } else {
                    "By look: download the model in Settings"
                },
            )
            .selected(self.by_look && ui.model)
            .disabled(!ui.model)
            .on_click(cx.listener(|c, _, _, cx| {
                c.by_look = !c.by_look;
                cx.notify();
            }))
        });
        let picked = self.picked.is_some();
        let colour = crate::showme::anchor(
            "search-colour",
            div()
                .id("search-colour")
                .test_support()
                .child(ColorPicker::new(&self.colour).accessibility_label("Search by colour")),
        );
        div()
            .flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .children(toggle)
            .child(colour)
            // beside a gallery's box; Galleries has it in More (`looks.similar_colour`), for room at 1024 px
            .when(picked && self.search.is_none(), |d| {
                d.child(
                    chrome::icon_button(
                        "search-similar",
                        IconName::Blend,
                        "Find this colour: pictures mostly this colour or one close to it",
                    )
                    .on_click(cx.listener(|c, _, _, cx| c.search_colour(cx))),
                )
            })
            .into_any_element()
    }
}

impl MezzotintApp {
    fn own_dir(&self) -> Option<std::path::PathBuf> {
        Some(self.library.as_ref()?.paths().own_dir.clone())
    }

    /// The toolbars' view of Search by look, set whenever it changes.
    fn publish_looks(&self, cx: &mut App) {
        crate::suggest_view::publish(self.looks.as_ref().and_then(|h| h.suggest.as_ref()), cx);
        let ui = LooksUi {
            on: self.looks.is_some(),
            model: self.looks.as_ref().is_some_and(|h| h.ready),
        };
        if looks_ui(cx) != ui {
            cx.set_global(ui);
        }
    }

    /// Starts (or starts again) the look search of the open library when Search by look is on: the indexer, with the
    /// picture tower when the model is downloaded (the indexer loads it per round), colours only otherwise. A Pause
    /// holds across a restart (the model download finishing).
    pub fn start_looks(&mut self, cx: &mut Context<Self>) {
        let user_paused = self.looks.take().is_some_and(|h| h.user_paused);
        let lib = match &self.library {
            Some(lib) if self.prefs.looks && !self.busy => Arc::downgrade(lib),
            _ => {
                self.publish_looks(cx);
                return;
            }
        };
        let shared = Arc::new(Shared::default());
        let own = self.own_dir();
        let load = match (self.looks_embed.clone(), &own) {
            (Some(embed), _) => Some(Arc::new(move || Ok(embed.clone())) as LoadEmbed),
            (None, Some(own)) if model_state(own) == ModelState::Ready => Some(load_vision(own.clone(), &shared)),
            _ => None,
        };
        let suggest = load.is_some().then(|| {
            let words: LoadWords = match (self.looks_words.clone(), own.clone()) {
                (Some(w), _) => Arc::new(move || Ok(w.clone())),
                (None, Some(own)) => Arc::new(move || {
                    Model::load_text(&own)
                        .map(|m| Arc::new(m) as Words)
                        .map_err(|e| e.to_string())
                }),
                (None, None) => Arc::new(|| Err("No library".to_string())),
            };
            let indexing = Arc::downgrade(&shared);
            Arc::new(Suggester::new(
                words,
                Arc::new(move || {
                    indexing
                        .upgrade()
                        .is_some_and(|s| s.progress.busy.load(Ordering::SeqCst))
                }),
            ))
        });
        let handle = LooksHandle {
            suggest,
            shared: shared.clone(),
            ready: load.is_some(),
            user_paused,
            fetch: None,
            problem: None,
            text: None,
            text_idle: None,
            _poll: Some(Self::poll_looks(&shared, cx)),
        };
        spawn_indexer(lib, load, shared);
        self.looks = Some(handle);
        self.sync_looks_pause(cx);
        self.publish_looks(cx);
        cx.notify();
    }

    /// Lets the look search go (the switch off, or the library let go), and stops a look search running.
    pub fn stop_looks(&mut self, cx: &mut App) {
        self.looks = None;
        self.stop_look_search();
        self.publish_looks(cx);
    }

    /// Stops the look search running now; its answer is dropped.
    pub fn stop_look_search(&mut self) {
        if let Some((stop, _)) = self.looking.take() {
            stop.stop(StopWhy::Stop);
        }
    }

    /// "Searching…" with Stop, in the notice slot, while a look search that can take a while runs.
    pub(crate) fn searching_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.looking.as_ref().is_some_and(|(_, slow)| *slow) {
            return None;
        }
        let theme = cx.theme();
        Some(
            div()
                .id("look-searching")
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .bg(theme.muted)
                .border_b_1()
                .border_color(theme.border)
                .child(div().flex_1().child(chrome::text(SEARCHING)))
                .child(
                    Button::new("look-search-stop")
                        .label("Stop")
                        .outline()
                        .small()
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.stop_look_search();
                            cx.notify();
                        })),
                )
                .test_support()
                .into_any_element(),
        )
    }

    /// Settings' switch.
    pub fn set_looks(&mut self, on: bool, cx: &mut Context<Self>) {
        self.prefs.looks = on;
        self.save_prefs(cx);
        if on {
            self.start_looks(cx);
        } else {
            self.stop_looks(cx);
            // a look search's ranked results are stale once looks are off: no step back to them
            self.drop_look_visits();
            cx.notify();
        }
    }

    /// Pause / Resume in Settings.
    pub fn toggle_looks_pause(&mut self, cx: &mut Context<Self>) {
        if let Some(h) = &mut self.looks {
            h.user_paused = !h.user_paused;
        }
        self.sync_looks_pause(cx);
        cx.notify();
    }

    /// Paused by the person, or while a slideshow plays.
    pub fn sync_looks_pause(&self, cx: &App) {
        if let Some(h) = &self.looks {
            let playing = self.viewer.as_ref().is_some_and(|v| v.read(cx).playing);
            if let Some(s) = &h.suggest {
                s.playing.store(playing, Ordering::SeqCst);
            }
            h.shared
                .progress
                .paused
                .store(h.user_paused || playing, Ordering::SeqCst);
        }
    }

    /// The model download, only from Settings' button.
    pub fn download_model(&mut self, cx: &mut Context<Self>) {
        let (Some(own), Some(dl)) = (self.own_dir(), self.downloads.clone()) else {
            return;
        };
        let Some(h) = &mut self.looks else { return };
        if h.fetch.is_some() {
            return;
        }
        let (fetch, stop) = (Arc::new(ModelFetch::default()), Stop::new());
        dl.fetch_model(
            own.join(mezzotint_core::looks::model::DIR),
            mezzotint_core::looks::model::files(),
            fetch.clone(),
            stop.clone(),
        );
        h.problem = None;
        h.fetch = Some((fetch, stop));
        cx.notify();
    }

    /// Stop, while the model downloads: the file being fetched is removed (its `.part`); files already finished stay,
    /// and the next download fetches only what is missing.
    pub fn stop_model_download(&mut self, cx: &mut Context<Self>) {
        if let Some(h) = &mut self.looks
            && let Some((_, stop)) = h.fetch.take()
        {
            stop.stop(StopWhy::Stop);
        }
        cx.notify();
    }

    /// Redraws the counters when they moved (never while idle), keeps the pause in step, and picks up a finished
    /// download (the indexer then starts again with the model). Ends with the handle.
    fn poll_looks(shared: &Arc<Shared>, cx: &mut Context<Self>) -> Task<()> {
        let shared = Arc::downgrade(shared);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut seen = None;
            loop {
                cx.background_executor().timer(POLL).await;
                let alive = this.update(cx, |app, cx| {
                    let Some(h) = app.looks.as_mut() else { return false };
                    if !shared.upgrade().is_some_and(|s| Arc::ptr_eq(&s, &h.shared)) {
                        return false;
                    }
                    let finished = h.fetch.as_ref().and_then(|(f, _)| lock(&f.result).clone());
                    match finished {
                        Some(Ok(())) => {
                            app.start_looks(cx);
                            return false;
                        }
                        Some(Err(e)) => {
                            h.fetch = None;
                            h.problem = Some(e);
                        }
                        None => {}
                    }
                    let fetched = h.fetch.as_ref().map(|(f, _)| f.done.load(Ordering::SeqCst));
                    let now = (h.shared.seen(), fetched);
                    app.sync_looks_pause(cx);
                    if seen.replace(now) != Some(now) {
                        cx.notify();
                    }
                    true
                });
                if !matches!(alive, Ok(true)) {
                    return;
                }
            }
        })
    }

    /// Runs a look search off the UI thread and shows its ranked hits; a problem shows as a notice.
    pub fn look_search(&mut self, q: LookSearch, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        let asked = Asked::of(&q);
        let words = matches!(q, LookSearch::Words(_));
        let (vision, ready, vectors, text, still) = self.looks.as_ref().map_or((None, false, None, None, 0), |h| {
            (
                h.shared.model(),
                h.ready,
                h.shared.vectors(),
                h.text.clone(),
                h.shared.left(),
            )
        });
        let own = lib.paths().own_dir.clone();
        let weak = Arc::downgrade(&lib);
        // hits found under one view are never shown under another (a reveal dropped, safe mode on)
        let sight = lib.sight_generation();
        // what can take a while says so, with Stop, meanwhile (and leaves an Undo toast alone): the first words
        // search loads the words tower, a dropped picture the picture tower, and More like this without the
        // picture's vector reads every picture's dHash, which an unhashed library has to make first
        let slow = match &q {
            LookSearch::Colour(..) => false,
            LookSearch::Words(_) => text.is_none(),
            LookSearch::Image(_) => true,
            LookSearch::LikeThis(_, f) => !vectors.as_ref().is_some_and(|v| v.0.iter().any(|(file, _)| file == f)),
        };
        self.stop_look_search();
        let stop = Stop::new();
        self.looking = Some((stop.clone(), slow));
        cx.notify();
        let mine = stop.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move {
                    let text = match text {
                        None if words => Some(Arc::new(
                            Model::load_text(&own).map_err(|e| LibraryError::Looks(e.to_string()))?,
                        )),
                        t => t,
                    };
                    // a dropped picture borrows the indexer's picture tower, else loads one for this search alone
                    // (let go after it); without the model it is searched by its dHash
                    let vision = match vision {
                        None if ready && matches!(q, LookSearch::Image(_)) => {
                            Model::load_vision(&own).ok().map(Arc::new)
                        }
                        v => v,
                    };
                    let tower = if words { text.as_deref() } else { vision.as_deref() };
                    let hits = lib.search_looks(&q, tower, vectors.as_deref(), &stop)?;
                    Ok::<_, LibraryError>((hits, text))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                // stopped, another search since, or the library let go meanwhile: nothing to show
                if !app.looking.as_ref().is_some_and(|(s, _)| s.same(&mine)) {
                    return;
                }
                app.looking = None;
                cx.notify();
                if app.library.as_ref().is_none_or(|l| Arc::as_ptr(l) != weak.as_ptr())
                    || app.library.as_ref().is_some_and(|l| l.sight_generation() != sight)
                    || app.hidden
                {
                    return;
                }
                match got {
                    Ok((hits, text)) => {
                        if words {
                            app.keep_text(text, cx);
                        }
                        let hits = hits.into_iter().map(|h| (h.gallery, h.file)).collect();
                        app.go(Screen::Looks(Arc::new(LookResults { asked, hits, still })), cx);
                    }
                    Err(e) => app.show_toast(screens::problem_text(&e), false, cx),
                }
            });
        })
        .detach();
    }

    /// Keeps the words tower for the next words search, and lets it go after `TEXT_IDLE` without one.
    fn keep_text(&mut self, text: Option<Arc<Model>>, cx: &mut Context<Self>) {
        let timer = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            cx.background_executor().timer(TEXT_IDLE).await;
            let _ = this.update(cx, |app, _| {
                if let Some(h) = &mut app.looks {
                    h.text = None;
                }
            });
        });
        if let Some(h) = &mut self.looks {
            h.text = text;
            h.text_idle = Some(timer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, hex, thousands};

    #[test]
    fn numbers_and_headers() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(12_340), "12,340");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(hex([0xc3, 0x33, 0]), "#c33300");
        assert_eq!(Asked::Colour([0xc3, 0x33, 0]).header(), "Mostly #c33300");
        assert_eq!(Asked::Dropped.header(), "Like the dropped picture");
    }
}
