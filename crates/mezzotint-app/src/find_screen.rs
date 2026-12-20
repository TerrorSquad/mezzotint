//! The Find screen: every favourites folder and organizer read this session (and those read before), and the
//! galleries they point at, one row a gallery, to decide one by one what to download. Folders on the left (**All
//! folders** first; a click shows one, Ctrl-click adds one); filters, Show, Sort and this session's skip and only
//! words above the list; the ticks counted at the foot with **Download N galleries**.
//!
//! The model is `FindSession` (pure); this view holds it with the reads' polls, one 500 ms poll per running read, so
//! reads carry on while another screen shows. It lives with the Downloads screen, so a lock, a close or quit lets it
//! go with the engine. Nothing here requests by itself: opening the screen, a folder read before, a filter or a word
//! asks nothing of a site; only Find its galleries, Read again, Carry on and Download do, each a click.

use crate::actions::{self, FindDownload, FindTick, FindTickShown, FindUntickShown};
use crate::chrome;
use crate::find::{POLL, download_label, noun, queued, skip_badge, stopped_text};
use crate::find_session::{Chip, Filter, FindSession, FolderRow, MAX_SESSION, ReadState, Row, Show, Sort, label};
use crate::listing::plural;
use crate::look;
use crate::out_of_sight::{HIDDEN_GALLERY, Sight};
use crate::qa::Kind;
use crate::settings::parse_words;
use gpui_kit::assets::IconName;
use gpui_kit::component::IndexPath;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, ClickEvent, Context, Entity, EventEmitter, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, Role, ScrollStrategy, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, TestSupportExt as _, UniformListScrollHandle,
    WeakEntity, Window, div, px, rems, uniform_list,
};
use mezzotint_core::download::favourites::state::TitleWords;
use mezzotint_core::download::favourites::{FavouritesRead, FindHow, FolderSummary};
use mezzotint_core::download::queue::Downloads;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

const CARRY_ON: FindHow = FindHow {
    carry_on: true,
    retry: false,
};
/// Try failed again: the photos that failed are asked for once more.
const RETRY: FindHow = FindHow {
    carry_on: false,
    retry: true,
};

/// The Show chips, in order, with their labels.
pub const SHOWS: [(Show, &str); 4] = [
    (Show::New, "New"),
    (Show::All, "All"),
    (Show::Have, "In the library"),
    (Show::Skipped, "Skipped"),
];

/// The Sort select's labels, in `Sort`'s order.
pub const SORTS: [(Sort, &str); 3] = [
    (Sort::Folder, "Folder order"),
    (Sort::Title, "Title"),
    (Sort::Favourites, "Most favourites"),
];

/// The switch that queues new galleries as the reads find them.
pub const AS_FOUND: &str = "Download as found";

/// What the screen tells the Downloads screen and the app.
pub enum FindEvent {
    /// Galleries were queued: the job list reads the engine again.
    Queued,
    /// A read ended: the folders read before list again.
    Ended,
    /// A folder is watched now.
    Watched,
    /// **Save to Settings**: these words become Settings' lists.
    SaveWords(TitleWords),
    /// Esc on the list: back to Downloads.
    Back,
    /// The screen was asked for (Find its galleries, Check for new): the app shows it.
    Show,
    /// A Read before row's remove button forgot a folder: the app's toast says this line and offers the Undo.
    Forgotten(String),
}

/// A folder forgotten (or read afresh) whose Undo brings back what was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undo {
    pub url: String,
    pub again: bool,
    /// Forgotten from its Read before row: the toast offers the Undo (not the foot), and Undo only brings the row back.
    pub from_row: bool,
}

impl Undo {
    #[must_use]
    pub fn line(&self) -> String {
        let what = noun(&self.url);
        if self.again {
            format!("Reading the {what} afresh")
        } else if self.from_row {
            format!("Removed the {what} from Read before")
        } else {
            format!("Forgot what was read of this {what}")
        }
    }
}

/// The line past the session's cap, under the Downloads box: how many addresses wait for room.
#[must_use]
pub fn session_over_cap(left: usize) -> String {
    format!(
        "Find holds {MAX_SESSION} folders at a time: {} left. Forget a folder on the Find screen to read more.",
        plural(left, "address", "addresses")
    )
}

/// The Downloads screen's line while any read runs or any found gallery is ticked.
#[must_use]
pub fn compact_line(running: usize, folders: usize, galleries: usize, ticked: usize) -> String {
    let galleries = plural(galleries, "gallery", "galleries");
    if running > 0 {
        format!("Finding: {running} of {folders} folders, {galleries}, {ticked} ticked")
    } else {
        format!(
            "Found in {}: {galleries}, {ticked} ticked",
            plural(folders, "folder", "folders")
        )
    }
}

/// A row's chip, in words.
#[must_use]
pub fn chip_label(c: &Chip) -> String {
    match c {
        Chip::New => "New".into(),
        Chip::Have | Chip::Hidden => "In the library".into(),
        Chip::Downloading => "Downloading".into(),
        Chip::Skipped(why) => match why.strip_prefix("Has ") {
            Some(word) => format!("Skipped: {word}"),
            None => format!("Skipped: {}", skip_badge(why).to_lowercase()),
        },
    }
}

/// How a folder's read is going, in a few words.
#[must_use]
pub fn state_label(s: &ReadState) -> String {
    match s {
        ReadState::Reading { page: 0 } => "Reading…".into(),
        ReadState::Reading { page } => format!("Reading page {page}"),
        ReadState::Finished => "Read".into(),
        ReadState::Checked => "The site showed a check".into(),
        ReadState::Stopped => "Stopped".into(),
        ReadState::Failed(why) => why.clone(),
        ReadState::Saved => "Read before".into(),
    }
}

fn words_text(w: &[String]) -> String {
    w.join(", ")
}

pub struct FindScreen {
    pub session: FindSession,
    pub filter: Filter,
    /// The rows the filter shows, made again whenever the session or the filter changes.
    pub rows: Vec<Row>,
    /// The row the keyboard is on, and where a Shift range began.
    pub cursor: Option<usize>,
    anchor: Option<usize>,
    /// Folders whose read this session started: their new galleries are ticked as they show.
    started: HashSet<String>,
    /// One poll per running read, by folder.
    polls: HashMap<String, Task<()>>,
    /// The folders read before (the engine's files), newest first.
    pub saved: Vec<FolderSummary>,
    /// The folders watched now.
    watched: HashSet<String>,
    /// Settings' words when the screen last looked: **Save to Settings** shows while this session's differ.
    pub settings_words: TitleWords,
    pub text: Entity<InputState>,
    pub skip: Entity<InputState>,
    pub only: Entity<InputState>,
    sort: Entity<SelectState<Vec<&'static str>>>,
    pub notice: Option<String>,
    pub problem: Option<String>,
    pub undo: Option<Undo>,
    /// A Forget or Read again under way.
    forgetting: bool,
    /// Download pressed and not answered yet.
    queuing: bool,
    /// **Download as found**: what the reads tick is queued as it shows. For this session, off until the owner's click.
    pub as_found: bool,
    sight: Option<Sight>,
    downloads: Arc<Downloads>,
    pub scroll: UniformListScrollHandle,
    pub focus: FocusHandle,
    /// Rows built so far, to check only the visible ones are.
    pub rows_built: usize,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<FindEvent> for FindScreen {}

impl FindScreen {
    pub fn new(downloads: Arc<Downloads>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = downloads.settings();
        let words = TitleWords {
            skip: s.skip_words,
            only: s.only_words,
        };
        let field = |placeholder: &'static str, value: &[String], window: &mut Window, cx: &mut Context<Self>| {
            let value = words_text(value);
            cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                state.set_value(value, window, cx);
                state
            })
        };
        let text = cx.new(|cx| InputState::new(window, cx).placeholder("Filter titles"));
        let skip = field(crate::settings::WORDS_HINT, &words.skip, window, cx);
        let only = field(crate::settings::WORDS_HINT, &words.only, window, cx);
        let sort = cx.new(|cx| SelectState::new(SORTS.map(|(_, l)| l).to_vec(), Some(IndexPath::new(0)), window, cx));
        let subscriptions = vec![
            cx.subscribe(&text, |v: &mut Self, input, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    v.filter.text = input.read(cx).value().to_string();
                    v.refilter(cx);
                }
            }),
            cx.subscribe(&skip, |v: &mut Self, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    v.words_changed(cx);
                }
            }),
            cx.subscribe(&only, |v: &mut Self, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    v.words_changed(cx);
                }
            }),
            cx.subscribe(&sort, |v: &mut Self, _, e: &SelectEvent<Vec<&'static str>>, cx| {
                if let SelectEvent::Confirm(Some(label)) = e
                    && let Some((s, _)) = SORTS.iter().find(|(_, l)| l == label)
                {
                    v.filter.sort = *s;
                    v.refilter(cx);
                }
            }),
        ];
        FindScreen {
            session: FindSession::new(words.clone()),
            filter: Filter::default(),
            rows: Vec::new(),
            cursor: None,
            anchor: None,
            started: HashSet::new(),
            polls: HashMap::new(),
            saved: Vec::new(),
            watched: HashSet::new(),
            settings_words: words,
            text,
            skip,
            only,
            sort,
            notice: None,
            problem: None,
            undo: None,
            forgetting: false,
            queuing: false,
            as_found: false,
            sight: None,
            downloads,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            rows_built: 0,
            _subscriptions: subscriptions,
        }
    }

    /// The rows made again from the session and the filter; the keyboard's row stays in the list.
    pub fn refilter(&mut self, cx: &mut Context<Self>) {
        self.rows = self.session.rows(&self.filter);
        self.cursor = self.cursor.map(|c| c.min(self.rows.len().saturating_sub(1)));
        if self.rows.is_empty() {
            self.cursor = None;
            self.anchor = None;
        }
        cx.notify();
    }

    /// The two word fields read again (each change calls it; a test setting a field's text calls it too).
    pub fn words_changed(&mut self, cx: &mut Context<Self>) {
        let words = TitleWords {
            skip: parse_words(&self.skip.read(cx).value()),
            only: parse_words(&self.only.read(cx).value()),
        };
        if words != *self.session.words() {
            self.session.set_words(words);
            // a word half typed or cleared would tick, and queue, what it is meant to skip
            if std::mem::take(&mut self.as_found) {
                self.notice = Some("Download as found is off while you change the words".into());
            }
            self.refilter(cx);
        }
    }

    /// **Save to Settings** shows: this session's words differ from Settings'.
    #[must_use]
    pub fn words_differ(&self) -> bool {
        *self.session.words() != self.settings_words
    }

    /// **Save to Settings**: the app writes them to Settings' lists.
    pub fn save_words(&mut self, cx: &mut Context<Self>) {
        let words = self.session.words().clone();
        self.settings_words = words.clone();
        cx.emit(FindEvent::SaveWords(words));
        cx.notify();
    }

    /// The screen is about to show: the folders read before and the watched ones are listed again, and an empty
    /// session takes Settings' words afresh.
    pub fn opened(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = self.downloads.settings();
        self.settings_words = TitleWords {
            skip: s.skip_words,
            only: s.only_words,
        };
        if self.session.is_empty() && *self.session.words() != self.settings_words {
            let w = self.settings_words.clone();
            self.skip
                .update(cx, |i, cx| i.set_value(words_text(&w.skip), window, cx));
            self.only
                .update(cx, |i, cx| i.set_value(words_text(&w.only), window, cx));
            self.session.set_words(w);
        }
        self.refresh_saved(cx);
    }

    /// The folders read before and the watched addresses, read off the UI thread (they read files).
    pub fn refresh_saved(&mut self, cx: &mut Context<Self>) {
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (folders, watched) = cx
                .background_spawn(async move {
                    let watched: HashSet<String> = dl.watches().into_iter().map(|s| s.url).collect();
                    (dl.folders(), watched)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                match folders {
                    Ok(f) => v.saved = f,
                    Err(e) => v.problem = Some(crate::screens::problem_text(&e)),
                }
                v.watched = watched;
                cx.notify();
            });
        })
        .detach();
    }

    /// How many of `urls`, in order, the session takes: those it holds already, and new ones while there is room.
    #[must_use]
    pub fn fits(&self, urls: &[String]) -> usize {
        let mut room = self.session.room();
        let mut n = 0;
        for u in urls {
            if !self.session.has(u) {
                if room == 0 {
                    break;
                }
                room -= 1;
            }
            n += 1;
        }
        n
    }

    /// Find its galleries for `urls` (the caller kept them within `fits`): a read of each starts (or the one running
    /// is joined), and the screen shows them.
    pub fn find(&mut self, urls: Vec<String>, how: FindHow, cx: &mut Context<Self>) {
        self.notice = None;
        self.problem = None;
        self.filter.folders.clear();
        for url in urls {
            self.start(url, how, cx);
        }
        self.refilter(cx);
        cx.emit(FindEvent::Show);
    }

    /// One folder's read asked of the engine off the UI thread (`find` reads its file).
    fn start(&mut self, url: String, how: FindHow, cx: &mut Context<Self>) {
        self.polls.remove(&url);
        self.session.asked(&url);
        self.started.insert(url.clone());
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let u = url.clone();
            let found = cx.background_spawn(async move { dl.find(&u, how) }).await;
            let _ = this.update(cx, |v, cx| match found {
                Ok(r) => v.take(r, cx),
                Err(e) => {
                    v.session.fail(&url, e);
                    v.refilter(cx);
                }
            });
        })
        .detach();
    }

    /// A view of a read merged in; a running one gets its poll.
    pub fn take(&mut self, r: Arc<FavouritesRead>, cx: &mut Context<Self>) {
        let url = r.url.clone();
        let running = !r.finished;
        let was_running = self.session.read(&url).is_some_and(|old| !old.finished);
        self.session.take(r, self.started.contains(&url));
        self.share_sight();
        if running && !self.polls.contains_key(&url) {
            self.poll(url.clone(), cx);
        } else if !running {
            // the poll ends by itself; a new read of the folder replaces it (`start`)
            if was_running {
                cx.emit(FindEvent::Ended);
                self.refresh_saved(cx);
            }
        }
        self.queue_found(cx);
        self.refilter(cx);
    }

    fn poll(&mut self, url: String, cx: &mut Context<Self>) {
        let u = url.clone();
        let task = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(POLL).await;
                let more = this.update(cx, |v, cx| {
                    let Some(id) = v.session.read(&u).map(|r| r.id.clone()) else {
                        return false;
                    };
                    if let Some(r) = v.downloads.find_view(&id) {
                        let more = !r.finished;
                        v.take(r, cx);
                        more
                    } else {
                        // the engine let it go: nothing more will come
                        v.session.let_go(&u);
                        cx.emit(FindEvent::Ended);
                        v.refilter(cx);
                        false
                    }
                });
                if !matches!(more, Ok(true)) {
                    return;
                }
            }
        });
        self.polls.insert(url, task);
    }

    /// Every folder's view taken again (where galleries are changed): kept reads from the engine's memory, folders
    /// read before from their files, off the UI thread.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let dl = self.downloads.clone();
        let folders: Vec<(String, String)> = self
            .session
            .folders()
            .into_iter()
            .filter_map(|f| Some((f.url.clone(), self.session.read(&f.url)?.id.clone())))
            .collect();
        if folders.is_empty() {
            return;
        }
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let views = cx
                .background_spawn(async move {
                    folders
                        .into_iter()
                        .filter_map(|(url, id)| match dl.find_view(&id) {
                            Some(r) => Some(r),
                            None => dl.folder_view(&url).ok().flatten().map(Arc::new),
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                for r in views {
                    v.take(r, cx);
                }
            });
        })
        .detach();
    }

    /// A folder read before, opened as saved: no request, nothing ticked.
    pub fn open_saved(&mut self, url: String, cx: &mut Context<Self>) {
        if !self.session.has(&url) && self.session.room() == 0 {
            self.problem = Some(session_over_cap(1));
            cx.notify();
            return;
        }
        self.filter.folders = vec![url.clone()];
        if self.session.has(&url) {
            self.refilter(cx);
            return;
        }
        self.session.asked(&url);
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let u = url.clone();
            let got = cx.background_spawn(async move { dl.folder_view(&u) }).await;
            let _ = this.update(cx, |v, cx| match got {
                Ok(Some(r)) => v.take(Arc::new(r), cx),
                Ok(None) => {
                    v.session.forget(&url);
                    v.filter.folders.clear();
                    v.refilter(cx);
                }
                Err(e) => {
                    v.session.fail(&url, crate::screens::problem_text(&e));
                    v.refilter(cx);
                }
            });
        })
        .detach();
        self.refilter(cx);
    }

    /// The shown set of folders: one alone (a click), or one added or taken out (Ctrl-click). `None`: all.
    pub fn show_folder(&mut self, url: Option<String>, add: bool, cx: &mut Context<Self>) {
        match url {
            None => self.filter.folders.clear(),
            Some(u) if add => {
                if let Some(at) = self.filter.folders.iter().position(|f| *f == u) {
                    self.filter.folders.remove(at);
                } else {
                    self.filter.folders.push(u);
                }
            }
            Some(u) => self.filter.folders = vec![u],
        }
        self.refilter(cx);
    }

    pub fn set_show(&mut self, show: Show, cx: &mut Context<Self>) {
        self.filter.show = show;
        self.refilter(cx);
    }

    /// Stop: a folder's read stops; what was read stays.
    pub fn stop(&mut self, url: &str, cx: &mut Context<Self>) {
        if let Some(r) = self.session.read(url) {
            self.downloads.find_stop(&r.id);
        }
        cx.notify();
    }

    /// Every running read stops (Pause everything, Stop all).
    pub fn stop_all(&mut self, cx: &mut Context<Self>) {
        for (_, id) in self.session.running() {
            self.downloads.find_stop(&id);
        }
        cx.notify();
    }

    /// Carry on after a check or a stop.
    pub fn carry_on(&mut self, url: &str, cx: &mut Context<Self>) {
        self.start(url.to_string(), CARRY_ON, cx);
        self.refilter(cx);
    }

    /// **Try failed again**: the photos the read couldn't open are asked for again.
    pub fn retry(&mut self, url: String, cx: &mut Context<Self>) {
        self.start(url, RETRY, cx);
        self.refilter(cx);
    }

    /// **Watch this folder**: checked every day; galleries added after this are downloaded. Off the UI thread.
    pub fn watch(&mut self, url: String, cx: &mut Context<Self>) {
        if self.watched.contains(&url) {
            return;
        }
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let u = url.clone();
            let got = cx.background_spawn(async move { dl.watch(&u, 24, false) }).await;
            let _ = this.update(cx, |v, cx| {
                match got {
                    Ok(_) => {
                        v.watched.insert(url);
                        cx.emit(FindEvent::Watched);
                    }
                    Err(e) => v.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **Forget** (or **Read again**, `again`: forgotten, then read from the start), off the UI thread
    /// (`forget_folder` waits for the read to stop); either leaves an Undo.
    pub fn forget(&mut self, url: String, again: bool, cx: &mut Context<Self>) {
        self.forget_url(url, again, false, cx);
    }

    /// A Read before row's remove button (`downloads.forget_folder`, here or on Downloads): forgotten as Forget does
    /// it (a read of it stopped first), then the app's toast with Undo.
    pub fn forget_row(&mut self, url: String, cx: &mut Context<Self>) {
        self.forget_url(url, false, true, cx);
    }

    /// A forget is running: the buttons that start another wait.
    #[must_use]
    pub fn forgetting(&self) -> bool {
        self.forgetting
    }

    fn forget_url(&mut self, url: String, again: bool, from_row: bool, cx: &mut Context<Self>) {
        if self.forgetting {
            return;
        }
        self.forgetting = true;
        self.notice = None;
        self.undo = None;
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let u = url.clone();
            let forgot = cx.background_spawn(async move { dl.forget_folder(&u) }).await;
            let _ = this.update(cx, |v, cx| {
                v.forgetting = false;
                if forgot {
                    let undo = Undo {
                        url: url.clone(),
                        again,
                        from_row,
                    };
                    if from_row {
                        cx.emit(FindEvent::Forgotten(undo.line()));
                    }
                    v.undo = Some(undo);
                    v.polls.remove(&url);
                    v.session.forget(&url);
                    v.filter.folders.retain(|f| *f != url);
                    if again {
                        v.start(url, CARRY_ON, cx);
                    }
                } else {
                    // its read didn't stop in time, nothing was there, or it was forgotten a moment ago
                    v.notice = Some("Nothing was forgotten this time. Try again in a few seconds.".into());
                }
                v.refresh_saved(cx);
                // Downloads' Read before list too
                cx.emit(FindEvent::Ended);
                v.refilter(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Undo: what was read of the folder comes back, and it reads on from there.
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        let Some(undo) = self.undo.take() else { return };
        let dl = self.downloads.clone();
        let u = undo.url.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let back = cx.background_spawn(async move { dl.restore_folder(&u) }).await;
            let _ = this.update(cx, |v, cx| {
                if back && undo.from_row {
                    // its row comes back; nothing reads
                } else if back {
                    v.polls.remove(&undo.url);
                    v.session.forget(&undo.url);
                    v.start(undo.url, CARRY_ON, cx);
                } else {
                    // kept, so it can be pressed again once the read has stopped
                    v.notice = Some("Nothing came back this time. Try Undo again in a moment.".into());
                    v.undo = Some(undo);
                }
                v.refresh_saved(cx);
                // Downloads' Read before list too
                cx.emit(FindEvent::Ended);
                v.refilter(cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// A tick by hand on a shown row.
    pub fn tick_row(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(r) = self.rows.get(i) {
            let (url, on) = (r.url.clone(), !r.ticked);
            self.session.tick(&url, on);
            self.cursor = Some(i);
            self.refilter(cx);
        }
    }

    /// Tick (or untick) every shown row, as by hand.
    pub fn tick_shown(&mut self, on: bool, cx: &mut Context<Self>) {
        self.session.tick_shown(&self.filter, on);
        self.refilter(cx);
    }

    /// The keyboard moves to the next or previous row; with Shift a range grows from where it began.
    pub fn step(&mut self, down: bool, extend: bool, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let last = self.rows.len() - 1;
        let at = match self.cursor {
            None => 0,
            Some(c) if down => (c + 1).min(last),
            Some(c) => c.saturating_sub(1),
        };
        if extend {
            self.anchor = self.anchor.or(self.cursor).or(Some(at));
        } else {
            self.anchor = None;
        }
        self.cursor = Some(at);
        self.scroll.scroll_to_item(at, ScrollStrategy::Center);
        cx.notify();
    }

    /// Space: the keyboard's row ticked or unticked.
    pub fn tick_cursor(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.cursor {
            self.tick_row(c, cx);
        }
    }

    /// Shift+Space: every row of the Shift range ticked.
    pub fn tick_range(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.cursor else { return };
        let a = self.anchor.unwrap_or(c);
        let urls: Vec<String> = self.rows[a.min(c)..=a.max(c)].iter().map(|r| r.url.clone()).collect();
        for u in urls {
            self.session.tick(&u, true);
        }
        self.refilter(cx);
    }

    /// Download: queues the ticked galleries (shown or not), once each, off the UI thread. Running reads go on.
    pub fn download(&mut self, cx: &mut Context<Self>) {
        self.queue(self.session.ticked(), cx);
    }

    /// **Download as found** on or off: on, it queues what the reads ticked so far, then the rest as they find it.
    pub fn set_as_found(&mut self, on: bool, cx: &mut Context<Self>) {
        self.as_found = on;
        self.queue_found(cx);
        cx.notify();
    }

    fn queue_found(&mut self, cx: &mut Context<Self>) {
        if self.as_found {
            self.queue(self.session.ticked_as_found(), cx);
        }
    }

    fn queue(&mut self, urls: Vec<String>, cx: &mut Context<Self>) {
        if urls.is_empty() || self.queuing {
            return;
        }
        self.queuing = true;
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let asked = urls.clone();
            let (added, ()) = cx
                .background_spawn(async move {
                    let added = dl.add(&asked);
                    // the queued galleries are on the download list now: the reads' views say so
                    dl.refresh_known();
                    (added, ())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.queuing = false;
                let (notice, problems) = queued(added);
                v.notice = (!notice.is_empty()).then_some(notice);
                v.problem = problems;
                v.session.queued(&urls);
                v.reload(cx);
                v.refilter(cx);
                cx.emit(FindEvent::Queued);
            });
        })
        .detach();
        cx.notify();
    }

    /// What the library shows changed: rows in a gallery out of sight hide (`None`: all of them, until looked at).
    pub fn set_sight(&mut self, sight: Option<Sight>, cx: &mut Context<Self>) {
        self.sight = sight;
        self.share_sight();
        self.refilter(cx);
    }

    fn share_sight(&mut self) {
        let hidden = self.sight.as_ref().map(|s| {
            self.session
                .in_library()
                .into_iter()
                .filter(|u| Sight::hides(Some(s), u))
                .collect::<HashSet<_>>()
        });
        self.session.set_hidden(hidden);
    }

    /// Whether the Downloads screen shows its line: a read runs, or a found gallery is ticked.
    #[must_use]
    pub fn busy(&self) -> bool {
        !self.session.running().is_empty() || !self.session.ticked().is_empty()
    }

    /// The Downloads screen's line.
    #[must_use]
    pub fn line(&self) -> String {
        let all = Filter {
            show: Show::All,
            ..Filter::default()
        };
        compact_line(
            self.session.running().len(),
            self.session.folders().len(),
            self.session.rows(&all).len(),
            self.session.ticked().len(),
        )
    }
}

impl FindScreen {
    /// A folder's row: its name, its site and counts, how its read goes, Carry on when it stopped, and its menu.
    fn folder_row(&self, i: usize, f: &FolderRow, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let selected = self.filter.folders.contains(&f.url);
        let counts = format!("{} new \u{b7} {} have \u{b7} {} skipped", f.new, f.have, f.skipped);
        let failed = matches!(f.state, ReadState::Failed(_));
        let url = f.url.clone();
        let read = self.session.read(&f.url).cloned();
        let mut state = format!("{} \u{b7} {}", f.site, state_label(&f.state));
        if let Some(n) = read.as_ref().map(|r| r.failed.len()).filter(|n| *n > 0) {
            state = format!("{state} \u{b7} {} failed", plural(n, "photo", "photos"));
        }
        // the check's advice in the tooltip: the row has room for the state alone
        let why = read.as_deref().and_then(stopped_text).map(|(_, said)| said);
        let carry = matches!(f.state, ReadState::Checked | ReadState::Stopped).then(|| {
            let u = url.clone();
            chrome::button(("find-carry-on", i), Kind::Button)
                .label("Carry on")
                .outline()
                .xsmall()
                .on_click(cx.listener(move |v, _, _, cx| v.carry_on(&u, cx)))
        });
        let u = url.clone();
        // pressable rows tint on hover themselves
        let (accent, danger, faint, radius) =
            (theme.sidebar_accent, theme.danger, theme.muted_foreground, theme.radius);
        let label = SharedString::from(f.name.clone());
        let row = chrome::pressable_row(("find-folder", i), label, window, cx)
            .aria_selected(selected)
            .flex_1()
            .min_w_0()
            .justify_start()
            .items_start()
            .gap_1()
            .px_2()
            .py_1()
            .rounded(radius)
            .when(selected, |d| d.bg(accent))
            .on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
                let add = e.modifiers().secondary(cx);
                v.show_folder(Some(u.clone()), add, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(chrome::text(f.name.clone())),
                    )
                    .child(div().truncate().text_size(rems(0.8125)).text_color(faint).child(counts))
                    .child(
                        div()
                            .id(("find-folder-state", i))
                            .debug_selector(move || format!("find-folder-state-{i}"))
                            .truncate()
                            .text_size(rems(0.8125))
                            .text_color(if failed { danger } else { faint })
                            .when_some(why, |d, why| {
                                d.tooltip(move |w, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(why.clone()).build(w, cx)
                                })
                            })
                            .child(state),
                    ),
            );
        let row = crate::addresses::menu(row, Some(&url), cx);
        let menu = self.folder_menu(i, f, cx);
        // the menu and Carry on sit beside and under the row, never inside the pressable part
        div()
            .flex()
            .flex_col()
            .child(div().flex().items_start().gap_1().child(row).child(menu))
            .children(carry.map(|b| div().flex().pl_2().pb_1().child(b)))
            .into_any_element()
    }

    /// A folder's ⋯: Read again, Stop, Try failed again, Watch this folder, the address menu (Open in browser, Copy
    /// address), Forget.
    fn folder_menu(&self, i: usize, f: &FolderRow, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity().downgrade();
        let url = f.url.clone();
        let running = matches!(f.state, ReadState::Reading { .. });
        let failed = self.session.read(&f.url).is_some_and(|r| !r.failed.is_empty());
        let watched = self.watched.contains(&f.url);
        let busy = self.forgetting;
        let root = cx.try_global::<crate::addresses::Root>().map(|r| r.0.clone());
        chrome::button(("find-folder-more", i), Kind::Menu)
            .icon(IconName::Ellipsis)
            .ghost()
            .xsmall()
            .tooltip("Folder actions")
            .accessibility_label("Folder actions")
            .dropdown_menu(move |menu, _, cx| {
                let item = |label: &'static str,
                            disabled: bool,
                            act: fn(&mut FindScreen, String, &mut Context<FindScreen>)| {
                    let (v, u) = (view.clone(), url.clone());
                    PopupMenuItem::new(label).disabled(disabled).on_click(move |_, _, cx| {
                        let u = u.clone();
                        let _ = v.update(cx, |s, cx| act(s, u, cx));
                    })
                };
                let menu = menu
                    .item(item("Read again", busy, |s, u, cx| s.forget(u, true, cx)))
                    .item(item("Stop", !running, |s, u, cx| s.stop(&u, cx)))
                    .item(item("Try failed again", running || !failed, FindScreen::retry))
                    .item(item(
                        if watched { "Watching" } else { "Watch this folder" },
                        watched,
                        FindScreen::watch,
                    ))
                    .separator();
                actions::address_menu(menu, &url, root.as_ref(), cx)
                    .separator()
                    .item(item("Forget", busy, |s, u, cx| s.forget(u, false, cx)))
            })
            .into_any_element()
    }

    /// The left column: All folders, this session's folders, then the folders read before not opened yet.
    fn folders_column(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let all = self.filter.folders.is_empty();
        let rows = self.session.folders();
        let folder_rows: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(i, f)| self.folder_row(i, f, window, cx))
            .collect();
        let (accent, faint, radius) = {
            let t = cx.theme();
            (t.sidebar_accent, t.muted_foreground, t.radius)
        };
        let all_row = chrome::pressable_row("find-all-folders", "All folders", window, cx)
            .aria_selected(all)
            .justify_start()
            .px_2()
            .py_1()
            .rounded(radius)
            .when(all, |d| d.bg(accent).font_weight(FontWeight::MEDIUM))
            .on_click(cx.listener(|v, _, _, cx| v.show_folder(None, false, cx)))
            .child(format!("All folders \u{b7} {}", rows.len()));
        let unopened: Vec<FolderSummary> = self
            .saved
            .iter()
            .filter(|s| !self.session.has(&s.url))
            .cloned()
            .collect();
        let busy = self.forgetting;
        let saved: Vec<AnyElement> = unopened
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                let (url, forget, address) = (s.url.clone(), s.url.clone(), s.url.clone());
                let line = format!("{} \u{b7} {}", s.site, plural(s.galleries, "gallery", "galleries"));
                let row = chrome::pressable_row(("find-saved", i), SharedString::from(s.folder.clone()), window, cx)
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .items_start()
                    .gap_0()
                    .px_2()
                    .py_1()
                    .rounded(radius)
                    .on_click(cx.listener(move |v, _, _, cx| v.open_saved(url.clone(), cx)))
                    .child(div().w_full().truncate().child(chrome::text(s.folder.clone())))
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(rems(0.8125))
                            .text_color(faint)
                            .child(line),
                    );
                // the remove button beside the row, never inside its pressable part
                div()
                    .flex()
                    .items_start()
                    .gap_1()
                    .child(crate::addresses::menu(row, Some(&address), cx))
                    .child(
                        chrome::action_button(("find-saved-remove", i), "downloads.forget_folder")
                            .xsmall()
                            .disabled(busy)
                            .on_click(cx.listener(move |v, _, _, cx| v.forget_row(forget.clone(), cx))),
                    )
                    .into_any_element()
            })
            .collect();
        let theme = cx.theme();
        let saved_title = (!saved.is_empty()).then(|| {
            div()
                .pt_3()
                .px_2()
                .text_size(rems(0.8125))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.muted_foreground)
                .child("Read before")
        });
        div()
            .id("find-folders")
            .w(rems(17.))
            .min_w(rems(13.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_0p5()
            .p_2()
            .border_r_1()
            .border_color(theme.border)
            .child(all_row)
            .children(folder_rows)
            .children(saved_title)
            .children(saved)
            .into_any_element()
    }

    /// Above the list: the title filter, Show, Sort; then this session's words and Save to Settings.
    fn filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let shows: Vec<AnyElement> = SHOWS
            .iter()
            .map(|(s, label)| {
                let s = *s;
                chrome::button(("find-show", s as usize), Kind::Toggle)
                    .label(*label)
                    .small()
                    .outline()
                    .selected(self.filter.show == s)
                    .on_click(cx.listener(move |v, _, _, cx| v.set_show(s, cx)))
                    .into_any_element()
            })
            .collect();
        let differ = self.words_differ();
        let word_field = |id: &'static str, label: &'static str, state: &Entity<InputState>, cx: &Context<Self>| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_1()
                .min_w(rems(12.))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(rems(0.875))
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(Input::new(state).small().id(id)))
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(rems(12.))
                            .min_w(rems(8.))
                            .child(Input::new(&self.text).small().prefix(Icon::new(IconName::Search))),
                    )
                    .child(div().flex().gap_1().children(shows))
                    .child(div().w(rems(10.)).child(chrome::select(
                        "find-sort",
                        "Sort",
                        Select::new(&self.sort).small(),
                    ))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(word_field("find-skip", "Skip titles with", &self.skip, cx))
                    .child(word_field("find-only", "Only titles with", &self.only, cx))
                    .when(differ, |d| {
                        d.child(
                            chrome::button("find-save-words", Kind::Button)
                                .label("Save to Settings")
                                .outline()
                                .small()
                                .on_click(cx.listener(|v, _, _, cx| v.save_words(cx))),
                        )
                    }),
            )
            .into_any_element()
    }

    /// One gallery's row: its tick, title (or "Hidden gallery"), its folders when several show (else its address),
    /// its favourites and its chip. Anywhere on the row ticks it.
    fn row(&mut self, i: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        self.rows_built += 1;
        let Some(r) = self.rows.get(i).cloned() else {
            return div().into_any_element();
        };
        let theme = cx.theme();
        let hidden = r.chip == Chip::Hidden;
        let title = if hidden {
            HIDDEN_GALLERY.to_string()
        } else {
            label(&r).to_string()
        };
        let several = self.filter.folders.len() != 1 && self.session.folders().len() > 1;
        let second = if several {
            Some(r.folders.join(", "))
        } else {
            (!hidden && r.title.is_some()).then(|| r.url.clone())
        };
        let cursor = self.cursor == Some(i);
        let focused = cursor && self.focus.is_focused(window);
        let tick = div()
            .size(rems(1.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius)
            .border_1()
            .border_color(if r.ticked { theme.primary } else { theme.input })
            .when(r.ticked, |d| {
                d.bg(theme.primary).child(
                    Icon::new(IconName::Check)
                        .size(rems(0.75))
                        .text_color(theme.primary_foreground),
                )
            });
        let height = crate::find::row_height(&look::current(cx).metrics(), theme.font_size);
        let id = gpui_kit::ElementId::from(("find-row", i));
        crate::qa::note(&id, Kind::Row, None);
        let (hover, ring, active) = (theme.sidebar_accent, theme.ring, theme.muted);
        // a hidden gallery's row passes no address, so it offers no menu
        let address = (!hidden).then(|| r.url.clone());
        let row = div()
            .id(id)
            .role(Role::CheckBox)
            .aria_label(SharedString::from(title.clone()))
            .aria_toggled(if r.ticked {
                gpui_kit::accesskit::Toggled::True
            } else {
                gpui_kit::accesskit::Toggled::False
            })
            .w_full()
            .h(px(height))
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .when(cursor, |d| d.bg(active))
            .when(focused, |d| d.border_color(ring))
            .hover(move |s| s.bg(hover))
            .cursor_pointer()
            .on_click(cx.listener(move |v, _, window, cx| {
                window.focus(&v.focus, cx);
                v.tick_row(i, cx);
            }))
            .child(tick)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().child(chrome::text(title)))
                    .children(second.map(|s| {
                        div()
                            .truncate()
                            .text_size(rems(0.875))
                            .text_color(theme.muted_foreground)
                            .child(chrome::text(s))
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(rems(0.875))
                    .text_color(theme.muted_foreground)
                    .child(plural(r.favourites as usize, "favourite", "favourites")),
            )
            .child(
                div()
                    .debug_selector(move || format!("find-chip-{i}"))
                    .flex_none()
                    .child(Tag::secondary().small().child(chip_label(&r.chip))),
            )
            .test_support();
        crate::addresses::menu(row, address.as_deref(), cx)
    }

    /// The foot: what was said (a notice, a problem, Forget's Undo), the counts, Tick or Untick all shown, Download.
    fn foot(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let c = self.session.counts(&self.filter);
        let mut count = format!(
            "{} ticked across {}",
            plural(c.ticked, "gallery", "galleries"),
            plural(c.folders_with_ticks, "folder", "folders")
        );
        if self.filter.narrows() {
            let _ = std::fmt::Write::write_fmt(&mut count, format_args!(" \u{b7} {} shown", c.shown));
        }
        let said = self
            .problem
            .clone()
            .map(|p| (p, theme.danger, "find-problem"))
            .or_else(|| self.notice.clone().map(|n| (n, theme.muted_foreground, "find-notice")));
        // a row's Undo is the toast's
        let undo = self.undo.as_ref().filter(|u| !u.from_row).map(|u| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().debug_selector(|| "find-undo-line".into()).child(u.line()))
                .child(
                    chrome::button("find-undo", Kind::Button)
                        .label("Undo")
                        .ghost()
                        .small()
                        .on_click(cx.listener(|v, _, _, cx| v.undo(cx))),
                )
        });
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(theme.border)
            .text_size(rems(0.875))
            .children(said.map(|(s, colour, id)| div().debug_selector(move || id.into()).text_color(colour).child(s)))
            .children(undo)
            .child(
                div()
                    .debug_selector(|| "find-count".into())
                    .flex_1()
                    .min_w(rems(10.))
                    .text_color(theme.muted_foreground)
                    .child(chrome::text(count)),
            )
            .child(
                chrome::switch("find-as-found")
                    .label(AS_FOUND)
                    .accessibility_label(AS_FOUND)
                    .checked(self.as_found)
                    .on_click(cx.listener(|v, on: &bool, _, cx| v.set_as_found(*on, cx))),
            )
            .child(
                chrome::action_button("find-tick-shown", "find.tick_shown")
                    .label("Tick all shown")
                    .small()
                    .disabled(c.shown == 0)
                    .on_click(cx.listener(|v, _, _, cx| v.tick_shown(true, cx))),
            )
            .child(
                chrome::action_button("find-untick-shown", "find.untick_shown")
                    .label("Untick all shown")
                    .small()
                    .disabled(c.shown == 0)
                    .on_click(cx.listener(|v, _, _, cx| v.tick_shown(false, cx))),
            )
            .child(
                chrome::action_button("find-download", "find.download")
                    .label(download_label(c.ticked, false))
                    .primary()
                    .disabled(c.ticked == 0 || self.queuing)
                    .on_click(cx.listener(|v, _, _, cx| v.download(cx))),
            )
            .into_any_element()
    }

    /// What the list says when it shows nothing.
    fn empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let (title, body) = if self.session.is_empty() {
            (
                "No folders read yet",
                "Paste a favourites folder's or an organizer's address on Downloads and press Find its galleries, \
                 or open a folder read before from the list on the left.",
            )
        } else if !self.session.running().is_empty()
            && self
                .session
                .rows(&Filter {
                    show: Show::All,
                    ..Filter::default()
                })
                .is_empty()
        {
            ("Reading…", "Galleries show here as the folders are read.")
        } else {
            (
                "No galleries match",
                "Choose All or another folder, or clear the title filter, to see more.",
            )
        };
        let _ = cx;
        div()
            .id("find-empty")
            .test_support()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .child(chrome::empty_state(IconName::Search, title, body, None))
            .into_any_element()
    }
}

impl Render for FindScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let running = self.session.running().len();
        let meta = (!self.session.is_empty()).then(|| {
            let folders = plural(self.session.folders().len(), "folder", "folders");
            SharedString::from(if running > 0 {
                format!("{folders}, {running} reading")
            } else {
                folders
            })
        });
        let stop_all = (running > 0).then(|| {
            chrome::button("find-stop-all", Kind::Button)
                .label("Stop all")
                .outline()
                .on_click(cx.listener(|v, _, _, cx| v.stop_all(cx)))
                .into_any_element()
        });
        let toolbar = chrome::toolbar("Find galleries", meta, stop_all, cx);
        let folders = self.folders_column(window, cx);
        let filters = self.filters(cx);
        let body = if self.rows.is_empty() {
            self.empty(cx)
        } else {
            let list = uniform_list(
                "find-galleries",
                self.rows.len(),
                cx.processor(|this, range: Range<usize>, window, cx| {
                    range.map(|i| this.row(i, window, cx)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .size_full();
            crate::showme::anchor(
                "find-list",
                div()
                    .id("find-list")
                    .key_context(actions::FIND_LIST)
                    .track_focus(&self.focus)
                    .tab_index(0)
                    .role(Role::List)
                    .aria_label("Galleries")
                    .flex_1()
                    .min_h_0()
                    .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                        let m = e.keystroke.modifiers;
                        if m.control || m.platform || m.alt {
                            return;
                        }
                        match e.keystroke.key.as_str() {
                            "down" => v.step(true, m.shift, cx),
                            "up" => v.step(false, m.shift, cx),
                            "space" if m.shift => v.tick_range(cx),
                            "escape" => cx.emit(FindEvent::Back),
                            _ => return,
                        }
                        cx.stop_propagation();
                    }))
                    .child(list)
                    .test_support(),
            )
            .into_any_element()
        };
        let foot = self.foot(cx);
        div()
            .id("find-screen")
            .debug_selector(|| "find-screen".into())
            .test_support()
            .on_action(cx.listener(|v, _: &FindTick, _, cx| v.tick_cursor(cx)))
            .on_action(cx.listener(|v, _: &FindTickShown, _, cx| v.tick_shown(true, cx)))
            .on_action(cx.listener(|v, _: &FindUntickShown, _, cx| v.tick_shown(false, cx)))
            .on_action(cx.listener(|v, _: &FindDownload, _, cx| v.download(cx)))
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(crate::showme::anchor("find-folders", folders))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(filters)
                            .child(body)
                            .child(foot),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Undo, chip_label, compact_line, session_over_cap, state_label};
    use crate::find_session::{Chip, ReadState};

    #[test]
    fn words_on_screen() {
        assert_eq!(
            compact_line(3, 20, 1240, 310),
            "Finding: 3 of 20 folders, 1,240 galleries, 310 ticked"
        );
        assert_eq!(compact_line(0, 1, 1, 0), "Found in 1 folder: 1 gallery, 0 ticked");
        assert_eq!(chip_label(&Chip::Skipped("Has “party”".into())), "Skipped: “party”");
        assert_eq!(
            chip_label(&Chip::Skipped("No title to check".into())),
            "Skipped: no title to check"
        );
        assert_eq!(chip_label(&Chip::Hidden), "In the library");
        assert_eq!(state_label(&ReadState::Reading { page: 3 }), "Reading page 3");
        assert_eq!(
            session_over_cap(2),
            "Find holds 60 folders at a time: 2 addresses left. Forget a folder on the Find screen to read more."
        );
        let u = Undo {
            url: "https://example.org/organizer/1/a".into(),
            again: false,
            from_row: false,
        };
        assert_eq!(u.line(), "Forgot what was read of this organizer");
        let row = Undo { from_row: true, ..u };
        assert_eq!(row.line(), "Removed the organizer from Read before");
    }
}
