//! The Find panel, beside the Downloads screen's job list: the galleries a favourites folder or organizer points at,
//! listed as the engine finds them, to tick before anything downloads. New
//! ones start ticked unless the library or the download list has them, or Settings' word lists skip them; after that
//! the owner's tick stands. Download stops the read and queues only the ticked galleries. A read the site stopped
//! with a check, or the owner stopped, carries on; a finished one can be read again or forgotten (the Downloads
//! screen keeps their Undo), and its failed photos tried again.
//!
//! The engine reads in the background; this view only takes its in-memory views (`find_view`, every 500 ms while the
//! read runs) and calls `find` and `add` on the background executor, as they touch disk.

use crate::chrome::{self, icon_button, list_row, section_title};
use crate::listing::plural;
use crate::look::{self, Metrics};
use crate::out_of_sight::{HIDDEN_GALLERY, Sight};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, EventEmitter, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, StatefulInteractiveElement as _, Styled as _, Task, TestSupportExt as _,
    UniformListScrollHandle, WeakEntity, Window, div, px, rems, uniform_list,
};
use mezzotint_core::download::favourites::read::CHECK_ADVICE;
use mezzotint_core::download::favourites::{FavouritesRead, FindHow, FoundGallery, Known};
use mezzotint_core::download::queue::{Added, Downloads};
use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

/// How often a running read's view is taken (the M5 ruling's 500 ms).
pub const POLL: std::time::Duration = std::time::Duration::from_millis(500);

const FAILED_ROW: f32 = 24.0;

/// What the panel tells the Downloads screen.
pub enum FindEvent {
    Closed,
    /// Its galleries were queued: how it went, and what the engine refused (closes the panel).
    Queued {
        notice: String,
        problems: Option<String>,
    },
    /// The read ended: the folders read before list again.
    Ended,
    /// The folder is watched now: the Watching section lists again.
    Watched,
    /// Read again (`again`) or Forget this folder: the screen forgets the folder and keeps the Undo.
    Forget {
        again: bool,
    },
}

#[allow(clippy::struct_excessive_bools)] // independent flags of one panel, not a state machine
pub struct FindView {
    /// The folder or organizer's address.
    pub url: String,
    /// The engine's last view of the read, `None` until `find` answers.
    pub read: Option<Arc<FavouritesRead>>,
    /// Gallery addresses ticked.
    pub ticked: HashSet<String>,
    /// Galleries shown so far: a new one is ticked once, when it first shows.
    offered: HashSet<String>,
    /// Why the read didn't start (not a list page, a sealed file that won't open), under the header.
    pub problem: Option<String>,
    /// Rows built so far, to check only visible rows are (the 50k rule).
    pub rows_built: usize,
    /// Download pressed and not answered yet, so a double click queues nothing twice.
    queuing: bool,
    /// A start (`find`) asked and not answered yet: Carry on and Try failed again wait for it.
    starting: bool,
    /// The failed photos are shown.
    pub failed_open: bool,
    /// The Downloads screen is forgetting the folder (Read again or Forget pressed): both wait for it.
    pub forgetting: bool,
    /// The ⋯ beside Read again and Watch is open, showing Forget: forgetting is rarer, and drops what was read.
    pub more_open: bool,
    /// The folder is watched (checked on a schedule for new galleries).
    pub watched: bool,
    /// Watch pressed and not answered yet.
    watching: bool,
    /// What the rows may show (the Downloads screen's look): a gallery in the library and out of sight there reads
    /// "Hidden gallery".
    pub sight: Option<Sight>,
    downloads: Arc<Downloads>,
    poll: Option<Task<()>>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<FindEvent> for FindView {}

/// What an empty Find says: the shape of the address it reads.
pub const FIND_EMPTY: &str = "This page lists no galleries. A favourites folder's address looks like \
                              https://example.org/showfavorites.php?userid=1&folderid=2, and an organizer's like \
                              https://example.org/organizer/12/its-name.";

/// How the read is going, in a line: pages read, photos seen, galleries found.
#[must_use]
pub fn status_line(r: &FavouritesRead) -> String {
    let organizer = r.what == "organizer";
    let noun = if organizer { "organizer" } else { "folder" };
    if r.pages == 0 && r.photos == 0 && !r.finished {
        return format!("Reading the {noun}…");
    }
    let pages = plural(r.pages as usize, &format!("{noun} page"), &format!("{noun} pages"));
    if r.photos == 0 {
        return format!("Reading the {noun}: {pages} so far");
    }
    let of = if r.holds == Some(mezzotint_core::ports::favourites::Holds::Galleries) {
        if organizer {
            plural(r.photos, "gallery", "galleries")
        } else {
            plural(r.photos, "favourite gallery", "favourite galleries")
        }
    } else {
        plural(r.photos, "favourite photo", "favourite photos")
    };
    let photos = format!("{} of {of}", r.done);
    if !r.finished {
        return format!("Read {photos} ({pages} this time)");
    }
    let stopped = r.cancelled || r.error.is_some();
    let read = match (stopped, r.done == r.photos, r.photos) {
        (true, ..) => format!("Stopped at {photos}"),
        (false, true, 1) => format!("Read {of}"),
        (false, true, _) => format!("Read all {of}"),
        (false, false, _) => format!("Read {photos}"),
    };
    // galleries counted already are the result: naming them twice ("3 galleries: 3 galleries") says nothing
    if r.holds == Some(mezzotint_core::ports::favourites::Holds::Galleries) {
        read
    } else {
        format!("{read}: {}", plural(r.galleries.len(), "gallery", "galleries"))
    }
}

/// A gallery row's fixed height, so the virtual list stays O(visible): the density's padding, the title (Body) and
/// its address (Meta).
#[must_use]
pub fn row_height(m: &Metrics, rem: Pixels) -> f32 {
    let r = f32::from(rem);
    (2. * f32::from(m.row_pad_y) + r * 1.5 + r * 0.875 * 1.5).ceil()
}

/// The row's badge: where the gallery already is, or why it started unticked. The engine's terse "Has “word”" (a
/// skip word in its title) says what the word is: one of your own skip words, never the gallery's name.
#[must_use]
pub fn badge(g: &FoundGallery) -> Option<Cow<'_, str>> {
    match g.known {
        Some(Known::Library) => Some("In your library".into()),
        Some(Known::List) => Some("On the download list".into()),
        None => g.skipped.as_deref().map(skip_badge),
    }
}

/// A word list's reason in plain words: "Has “party”" becomes "Title has your skip word “party”".
#[must_use]
pub fn skip_badge(why: &str) -> Cow<'_, str> {
    match why.strip_prefix("Has ") {
        Some(word) => format!("Title has your skip word {word}").into(),
        None => why.into(),
    }
}

/// What a Find's Download says once the engine answered: how many were queued (or that all were listed already),
/// and what it refused, one line each.
#[must_use]
pub fn queued(added: Vec<Added>) -> (String, Option<String>) {
    let queued = added.iter().filter(|a| a.as_ref().is_ok_and(|a| !a.existed)).count();
    let notice = if queued > 0 {
        format!("Queued {}", plural(queued, "gallery", "galleries"))
    } else {
        "Already on the download list".to_string()
    };
    // every address refused: the problems say so, and nothing is "already" listed
    let all_refused = added.iter().all(Result::is_err);
    let refused: Vec<String> = added.into_iter().filter_map(Result::err).collect();
    let problems = (!refused.is_empty()).then(|| refused.join("\n"));
    (if all_refused { String::new() } else { notice }, problems)
}

/// "Download N galleries", or "Stop reading and download N galleries" while the read runs.
#[must_use]
pub fn download_label(ticked: usize, running: bool) -> String {
    let what = plural(ticked, "gallery", "galleries");
    if running {
        format!("Stop reading and download {what}")
    } else {
        format!("Download {what}")
    }
}

impl FindView {
    /// Starts reading `url` (or joins the read of it already running) off the UI thread.
    pub fn open(downloads: Arc<Downloads>, url: String, how: FindHow, cx: &mut Context<Self>) -> FindView {
        let mut v = FindView {
            url,
            read: None,
            ticked: HashSet::new(),
            offered: HashSet::new(),
            problem: None,
            rows_built: 0,
            queuing: false,
            starting: false,
            failed_open: false,
            forgetting: false,
            more_open: false,
            watched: false,
            watching: false,
            sight: None,
            downloads,
            poll: None,
            scroll: UniformListScrollHandle::new(),
        };
        v.start(how, cx);
        v
    }

    /// `start`: asks the engine for a read of the folder (`find` reads its file, so off the UI thread). The ticks
    /// stay: a gallery already shown keeps the owner's choice.
    pub fn start(&mut self, how: FindHow, cx: &mut Context<Self>) {
        if self.starting {
            return;
        }
        self.starting = true;
        self.problem = None;
        let (dl, u) = (self.downloads.clone(), self.url.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (found, watched) = cx
                .background_spawn(async move { (dl.find(&u, how), dl.watches().iter().any(|s| s.url == u)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.starting = false;
                v.watched = watched;
                match found {
                    Ok(r) => v.take(r, cx),
                    Err(e) => v.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The engine's view of the shown read taken again now (after `refresh_known`, the poll having stopped).
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.read.as_ref().map(|r| r.id.clone()) else {
            return;
        };
        match self.downloads.find_view(&id) {
            Some(r) => self.take(r, cx),
            None => self.let_go(cx),
        }
    }

    /// The engine let the read go: nothing more will come, so it shows as stopped (Carry on goes on from the file).
    pub fn let_go(&mut self, cx: &mut Context<Self>) {
        self.poll = None;
        let Some(r) = &self.read else { return };
        if r.finished {
            return;
        }
        let mut stopped = (**r).clone();
        stopped.finished = true;
        stopped.cancelled = true;
        self.read = Some(Arc::new(stopped));
        cx.emit(FindEvent::Ended);
        cx.notify();
    }

    /// A start (`find`) is asked and not answered yet.
    #[must_use]
    pub fn starting(&self) -> bool {
        self.starting
    }

    /// Whether the read is still going.
    #[must_use]
    pub fn running(&self) -> bool {
        self.read.as_ref().is_some_and(|r| !r.finished)
    }

    /// `take`: a view newer than the shown one replaces it, and its galleries seen for the first time are ticked
    /// unless already had or skipped. Views can arrive out of order (`find`'s answer after a poll), so an older one
    /// is dropped.
    pub fn take(&mut self, r: Arc<FavouritesRead>, cx: &mut Context<Self>) {
        if self.read.as_ref().is_some_and(|old| r.seq < old.seq) {
            return;
        }
        let was_running = self.read.as_ref().is_none_or(|old| !old.finished);
        for g in &r.galleries {
            if self.offered.insert(g.url.clone()) && g.known.is_none() && g.skipped.is_none() {
                self.ticked.insert(g.url.clone());
            }
        }
        let running = !r.finished;
        self.read = Some(r);
        if !running {
            self.poll = None;
            if was_running {
                cx.emit(FindEvent::Ended);
            }
        } else if self.poll.is_none() {
            self.poll = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                loop {
                    cx.background_executor().timer(POLL).await;
                    let more = this.update(cx, |v, cx| {
                        let id = v.read.as_ref().map_or_default(|r| r.id.clone());
                        let Some(r) = v.downloads.find_view(&id) else {
                            v.let_go(cx);
                            return false;
                        };
                        v.take(r, cx);
                        cx.notify();
                        v.running()
                    });
                    if !matches!(more, Ok(true)) {
                        return;
                    }
                }
            }));
        }
        cx.notify();
    }

    pub fn tick(&mut self, url: &str, on: bool, cx: &mut Context<Self>) {
        if on {
            self.ticked.insert(url.to_string());
        } else {
            self.ticked.remove(url);
        }
        cx.notify();
    }

    /// Select all (`true`) or Select none.
    pub fn all(&mut self, on: bool, cx: &mut Context<Self>) {
        self.ticked.clear();
        if on && let Some(r) = &self.read {
            self.ticked.extend(r.galleries.iter().map(|g| g.url.clone()));
        }
        cx.notify();
    }

    /// Stop: what was read stays; the next poll shows it stopped.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = &self.read {
            self.downloads.find_stop(&r.id);
        }
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(FindEvent::Closed);
    }

    /// Download: stops the read (the rest of the folder isn't read for nothing while the downloads wait for the
    /// same site), then queues the ticked galleries in list order, off the UI thread.
    pub fn download(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.read.clone() else { return };
        let urls: Vec<String> = r
            .galleries
            .iter()
            .filter(|g| self.ticked.contains(&g.url))
            .map(|g| g.url.clone())
            .collect();
        if urls.is_empty() || self.queuing {
            return;
        }
        self.queuing = true;
        if !r.finished {
            self.downloads.find_stop(&r.id);
        }
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let added = cx.background_spawn(async move { dl.add(&urls) }).await;
            let (notice, problems) = queued(added);
            let _ = this.update(cx, |_, cx| cx.emit(FindEvent::Queued { notice, problems }));
        })
        .detach();
        cx.notify();
    }

    /// "Watch this folder": the folder is checked every day, and galleries added to it after this are downloaded (what
    /// it lists now is the baseline, never queued). Off the UI thread (it writes `subscriptions.json`).
    pub fn watch(&mut self, cx: &mut Context<Self>) {
        if self.watching || self.watched {
            return;
        }
        self.watching = true;
        let (dl, u) = (self.downloads.clone(), self.url.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { dl.watch(&u, 24, false) }).await;
            let _ = this.update(cx, |v, cx| {
                v.watching = false;
                match got {
                    Ok(_) => {
                        v.watched = true;
                        cx.emit(FindEvent::Watched);
                    }
                    Err(e) => v.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn row(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        self.rows_built += 1;
        let Some(g) = self.read.as_ref().and_then(|r| r.galleries.get(i)).cloned() else {
            return div().into_any_element();
        };
        let ticked = self.ticked.contains(&g.url);
        let hidden = g.known == Some(Known::Library) && Sight::hides(self.sight.as_ref(), &g.url);
        gallery_row(i, &g, ticked, hidden, Self::tick, cx)
    }
}

/// One gallery's row in a Find list, by its index there: its tick (the whole row ticks), title, why it started
/// unticked or its address, where it already is, and how many favourites name it. `hidden`: a gallery in the
/// library and out of sight there shows no title and no address (ADR 0019).
pub fn gallery_row<V: 'static>(
    i: usize,
    g: &FoundGallery,
    ticked: bool,
    hidden: bool,
    tick: fn(&mut V, &str, bool, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let theme = cx.theme();
    let url = g.url.clone();
    let row_url = g.url.clone();
    let this = cx.entity().downgrade();
    let label = if hidden {
        HIDDEN_GALLERY.to_string()
    } else {
        g.title.clone().unwrap_or_else(|| g.url.clone())
    };
    // named by its gallery, as the row reads
    let check = Checkbox::new(("find-tick", i))
        .checked(ticked)
        .accessibility_label(label.clone())
        .on_click(move |on, _, cx| {
            // the row toggles too: stop here so one click on the box is one toggle
            cx.stop_propagation();
            let _ = this.update(cx, |v, cx| tick(v, &url, *on, cx));
        });
    let mut text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(div().truncate().child(chrome::text(label)));
    // why it started unticked (a skip word in its title) is a muted second line, read before the address, never
    // a badge squeezed between the title and the count (M32 review finding 11)
    let skip = g
        .known
        .is_none()
        .then(|| g.skipped.as_deref().map(skip_badge))
        .flatten();
    let address = (g.title.is_some() && !hidden).then(|| g.url.clone());
    let second = match (skip, address) {
        (Some(why), Some(url)) => Some(format!("{why} \u{b7} {url}")),
        (Some(why), None) => Some(why.into_owned()),
        (None, url) => url,
    };
    if let Some(line) = second {
        text = text.child(
            div()
                .debug_selector(move || format!("find-note-{i}"))
                .text_size(rems(0.875))
                .truncate()
                .text_color(theme.muted_foreground)
                .child(chrome::text(line)),
        );
    }
    // already had is a quiet tag; a skip word's reason is the second line above
    let tag = g.known.is_some().then(|| badge(g)).flatten().map(|b| {
        div()
            .debug_selector(move || format!("find-badge-{i}"))
            .flex_none()
            .child(Tag::secondary().small().child(b.into_owned()))
    });
    let count = plural(g.favourites as usize, "favourite", "favourites");
    let height = row_height(&look::current(cx).metrics(), theme.font_size);
    let row = list_row(("find-row", i), cx)
        .w_full()
        .h(px(height))
        // anywhere on the row ticks it, not only the small box
        .cursor_pointer()
        .on_click(cx.listener(move |v, _, _, cx| tick(v, &row_url, !ticked, cx)))
        .justify_start()
        .gap_3()
        .px_3()
        .child(check)
        .child(text)
        .children(tag)
        .child(
            div()
                .flex_none()
                .text_size(rems(0.875))
                .text_color(theme.muted_foreground)
                .child(count),
        )
        .test_support();
    // a gallery out of sight: no address to open or copy
    crate::addresses::menu(row, (!hidden).then_some(g.url.as_str()), cx)
}

impl FindView {
    /// "Galleries in this …", its address under it, and Close.
    fn header(&self, what: &str, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .items_start()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(section_title(format!("Galleries in this {what}")))
                    .child(crate::addresses::menu(
                        div()
                            .id("find-address")
                            .truncate()
                            .child(chrome::meta(self.url.clone(), cx))
                            .test_support(),
                        Some(&self.url),
                        cx,
                    )),
            )
            .child(icon_button("find-close", IconName::Close, "Close").on_click(cx.listener(|v, _, _, cx| v.close(cx))))
            .into_any_element()
    }
}

/// "organizer" for an organizer, else "folder": the short word the panel's lines use.
#[must_use]
pub fn noun(url: &str) -> &'static str {
    if mezzotint_core::ports::list_pages::list_page_of(url).is_some_and(|k| k.what == "organizer") {
        "organizer"
    } else {
        "folder"
    }
}

/// "Read again"'s tooltip: what reading again covers, in full.
#[must_use]
pub fn read_again_tip(r: &FavouritesRead) -> String {
    format!("Read again (all {})", read_again_count(r))
}

/// "Forget"'s tooltip: what is forgotten.
#[must_use]
pub fn forget_tip(url: &str) -> String {
    format!("Forget this {}", noun(url))
}

/// What "Read again" counts: galleries for an organizer or a folder of galleries, photos otherwise.
fn read_again_count(r: &FavouritesRead) -> String {
    if r.what == "organizer" || r.holds == Some(mezzotint_core::ports::favourites::Holds::Galleries) {
        plural(r.photos, "gallery", "galleries")
    } else {
        plural(r.photos, "photo", "photos")
    }
}

/// "The site showed a check" (or "Reading stopped") and what to do, as `FavouritesPreview`'s alert says it.
#[must_use]
pub fn stopped_text(r: &FavouritesRead) -> Option<(&'static str, String)> {
    let error = r.error.clone()?;
    let title = if r.check.is_some() {
        "The site showed a check"
    } else {
        "Reading stopped"
    };
    let mut said = vec![error];
    if r.check.is_some() && !said[0].contains(CHECK_ADVICE) {
        said.push(CHECK_ADVICE.into());
    }
    said.extend(r.pace.clone());
    if !r.galleries.is_empty() {
        said.push("What was read before that is kept.".into());
    }
    Some((title, said.join(" ")))
}

impl FindView {
    fn carry_on(&self, cx: &mut Context<Self>) -> Button {
        Button::new("find-carry-on")
            .label("Carry on")
            .outline()
            .small()
            .disabled(self.starting)
            .on_click(cx.listener(|v, _, _, cx| {
                v.start(
                    FindHow {
                        carry_on: true,
                        retry: false,
                    },
                    cx,
                );
            }))
    }

    /// The check or stop, Carry on, Read again, Watch and the ⋯ with Forget, the capped line and the failed photos:
    /// what follows the status line once the read has something to say.
    fn after_status(&self, r: &FavouritesRead, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = cx.theme();
        let (danger, warning) = (theme.danger, look::warning_text(cx));
        let mut out = Vec::new();
        if let Some((title, said)) = stopped_text(r) {
            out.push(
                div()
                    .debug_selector(|| "find-check".into())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_size(rems(0.875))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(danger).child(title))
                    .child(said)
                    .child(div().child(self.carry_on(cx)))
                    .into_any_element(),
            );
        }
        if let Some(n) = r.capped {
            out.push(
                div()
                    .text_size(rems(0.875))
                    .text_color(warning)
                    .child(format!(
                        "Only the first {n} {} pages were read: the {} seems not to end.",
                        noun(&self.url),
                        noun(&self.url)
                    ))
                    .into_any_element(),
            );
        }
        if r.finished {
            let mut row = div().flex().flex_wrap().gap_2();
            if r.cancelled && r.error.is_none() {
                row = row.child(self.carry_on(cx));
            }
            row = row
                .child(
                    // short labels keep the row on one line in the narrow panel; the counts are in the tooltips
                    Button::new("find-read-again")
                        .icon(IconName::RefreshCw)
                        .label("Read again")
                        .tooltip(read_again_tip(r))
                        .outline()
                        .small()
                        .disabled(self.starting || self.forgetting)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(FindEvent::Forget { again: true }))),
                )
                .child(
                    Button::new("find-watch")
                        .icon(IconName::Bell)
                        .label(if self.watched { "Watching" } else { "Watch this folder" })
                        .tooltip("Checks it every day and downloads galleries added after you start watching")
                        .outline()
                        .small()
                        .disabled(self.watched || self.watching)
                        .on_click(cx.listener(|v, _, _, cx| v.watch(cx))),
                )
                .child(
                    Button::new("find-more")
                        .icon(IconName::Ellipsis)
                        .tooltip("More")
                        .accessibility_label("More")
                        .ghost()
                        .small()
                        .selected(self.more_open)
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.more_open = !v.more_open;
                            cx.notify();
                        })),
                );
            if self.more_open {
                row = row.child(
                    Button::new("find-forget")
                        .icon(IconName::Delete)
                        .label("Forget")
                        .tooltip(forget_tip(&self.url))
                        .ghost()
                        .small()
                        .disabled(self.starting || self.forgetting)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(FindEvent::Forget { again: false }))),
                );
            }
            out.push(row.into_any_element());
        }
        out.extend(self.failed_photos(r, cx));
        out
    }

    /// "N photos failed", collapsed; open, its fixed-height rows and Try failed again.
    fn failed_photos(&self, r: &FavouritesRead, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if r.failed.is_empty() {
            return out;
        }
        let muted = cx.theme().muted_foreground;
        let n = r.failed.len();
        out.push(
            Button::new("find-failed")
                .label(format!("{} failed", plural(n, "photo", "photos")))
                .ghost()
                .small()
                .on_click(cx.listener(|v, _, _, cx| {
                    v.failed_open = !v.failed_open;
                    cx.notify();
                }))
                .into_any_element(),
        );
        if self.failed_open {
            #[allow(clippy::cast_precision_loss)] // at most five rows
            let height = FAILED_ROW * n.min(5) as f32;
            let list = uniform_list(
                "find-failed-list",
                n,
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    // only the rows on screen are copied, however many failed
                    range
                        .filter_map(|i| Some((i, this.read.as_ref()?.failed.get(i)?.clone())))
                        .map(|(i, f)| {
                            let address = f.url.clone();
                            let row = div()
                                .id(("find-failed-row", i))
                                .h(px(FAILED_ROW))
                                .flex()
                                .gap_2()
                                .items_center()
                                .text_xs()
                                .child(div().flex_1().min_w_0().truncate().child(f.url))
                                .child(div().max_w(px(180.)).truncate().text_color(muted).child(f.reason))
                                .test_support();
                            crate::addresses::menu(row, Some(&address), cx)
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .h(px(height));
            out.push(list.into_any_element());
            out.push(
                div()
                    .child(
                        Button::new("find-retry")
                            .label("Try failed again")
                            .outline()
                            .small()
                            .disabled(self.running() || self.starting)
                            .on_click(cx.listener(|v, _, _, cx| {
                                v.start(
                                    FindHow {
                                        carry_on: false,
                                        retry: true,
                                    },
                                    cx,
                                );
                            })),
                    )
                    .into_any_element(),
            );
        }
        out
    }
}

impl FindView {
    /// "3 of 3 ticked", Select all, None, and Stop while the read runs.
    fn controls(&self, galleries: usize, running: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let theme = cx.theme();
        let mut controls = div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .text_size(rems(0.875))
                    .text_color(theme.muted_foreground)
                    .child(format!("{} of {galleries} ticked", self.ticked.len())),
            )
            .child(
                Button::new("find-all")
                    .label("Select all")
                    .ghost()
                    .compact()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| v.all(true, cx))),
            )
            .child(
                Button::new("find-none")
                    .label("None")
                    .ghost()
                    .compact()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| v.all(false, cx))),
            );
        if running {
            controls = controls.child(
                Button::new("find-stop")
                    .label("Stop")
                    .outline()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| v.stop(cx))),
            );
        }
        controls
    }

    /// The sticky footer: Download.
    fn footer(&self, running: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let theme = cx.theme();
        div()
            .flex()
            .flex_none()
            .justify_end()
            .p_3()
            .border_t_1()
            .border_color(theme.border)
            .child(
                Button::new("find-download")
                    .icon(IconName::Download)
                    .label(download_label(self.ticked.len(), running))
                    .primary()
                    .disabled(self.ticked.is_empty() || self.queuing)
                    .on_click(cx.listener(|v, _, _, cx| v.download(cx))),
            )
    }
}

impl Render for FindView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let what = mezzotint_core::ports::list_pages::list_page_of(&self.url).map_or("favourites folder", |k| k.what);
        let header = self.header(what, cx);
        let theme = cx.theme();
        let organizer = what == "organizer";
        let running = self.running();
        // a start that failed with nothing read says only why
        let status = match (self.read.as_deref(), &self.problem) {
            (Some(r), _) => Some(status_line(r)),
            (None, None) => Some(format!(
                "Reading the {}…",
                if organizer { "organizer" } else { "folder" }
            )),
            (None, Some(_)) => None,
        };
        let problem = self.problem.clone().map(|p| {
            div()
                .debug_selector(|| "find-problem".into())
                .text_size(rems(0.875))
                .text_color(theme.danger)
                .child(p)
        });
        let after = self.read.clone().map_or_default(|r| self.after_status(&r, cx));
        let galleries = self.read.as_ref().map_or(0, |r| r.galleries.len());
        let controls = self.controls(galleries, running, cx);
        // read to the end and nothing found: most likely not a favourites address at all, so say what one looks like
        let nothing = self
            .read
            .as_ref()
            // not a check (that says how to get past it) nor a stop: the page listed nothing at all
            .is_some_and(|r| {
                r.finished && !r.cancelled && r.check.is_none() && r.photos == 0 && r.galleries.is_empty()
            })
            && !running;
        let empty = nothing.then(|| {
            div().id("find-empty").test_support().p_4().child(chrome::empty_state(
                IconName::Search,
                "No galleries found",
                FIND_EMPTY,
                None,
            ))
        });
        let list = uniform_list(
            "find-galleries",
            galleries,
            cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.row(i, cx)).collect::<Vec<_>>()),
        )
        .track_scroll(&self.scroll)
        .flex_1();
        let theme = cx.theme();
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.secondary)
            .border_l_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_4()
                    .child(header)
                    .children(problem)
                    .children(status.map(|s| {
                        div()
                            .debug_selector(|| "find-status".into())
                            .text_size(rems(0.875))
                            .child(s)
                    }))
                    .children(after)
                    .child(controls),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .border_t_1()
                    .border_color(theme.border)
                    .children(empty)
                    .child(list),
            )
            // the footer stays put under the list, however long it gets
            .child(self.footer(running, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{CHECK_ADVICE, download_label, noun, plural, status_line, stopped_text};
    use mezzotint_core::download::favourites::Check;
    use mezzotint_core::download::favourites::{FavouritesRead, FoundGallery};
    use mezzotint_core::ports::favourites::Holds;

    #[test]
    fn read_again_counts_galleries_for_an_organizer() {
        use super::read_again_count;
        let r = |what: &'static str, n: usize| FavouritesRead {
            what,
            photos: n,
            ..FavouritesRead::default()
        };
        assert_eq!(read_again_count(&r("organizer", 3)), "3 galleries");
        assert_eq!(read_again_count(&r("favourites folder", 1)), "1 photo");
    }

    #[test]
    fn plural_groups_thousands() {
        assert_eq!(plural(1, "gallery", "galleries"), "1 gallery");
        assert_eq!(plural(1234, "gallery", "galleries"), "1,234 galleries");
        assert_eq!(plural(0, "page", "pages"), "0 pages");
    }

    #[test]
    fn status_line_says_how_the_read_goes() {
        let r = |pages, photos, done, finished| FavouritesRead {
            what: "favourites folder",
            pages,
            photos,
            done,
            finished,
            ..FavouritesRead::default()
        };
        assert_eq!(status_line(&r(0, 0, 0, false)), "Reading the folder…");
        assert_eq!(
            status_line(&r(3, 0, 0, false)),
            "Reading the folder: 3 folder pages so far"
        );
        assert_eq!(
            status_line(&r(1, 3, 1, false)),
            "Read 1 of 3 favourite photos (1 folder page this time)"
        );
        let mut done = r(2, 12, 12, true);
        let g = FoundGallery {
            url: "u".into(),
            title: None,
            favourites: 1,
            known: None,
            skipped: None,
        };
        done.galleries = vec![g; 4];
        assert_eq!(status_line(&done), "Read all 12 favourite photos: 4 galleries");
        done.cancelled = true;
        assert_eq!(status_line(&done), "Stopped at 12 of 12 favourite photos: 4 galleries");
        let mut org = r(1, 2, 2, true);
        org.what = "organizer";
        org.holds = Some(Holds::Galleries);
        assert_eq!(status_line(&org), "Read all 2 galleries");
        org.cancelled = true;
        assert_eq!(status_line(&org), "Stopped at 2 of 2 galleries");
        org.cancelled = false;
        org.finished = false;
        org.pages = 0;
        assert_eq!(status_line(&org), "Read 2 of 2 galleries (0 organizer pages this time)");
        assert_eq!(download_label(1, false), "Download 1 gallery");
        assert_eq!(download_label(3, true), "Stop reading and download 3 galleries");
    }

    #[test]
    fn organizer_or_folder() {
        assert_eq!(noun("https://example.com/organizer/123/trip"), "organizer");
        assert_eq!(
            noun("https://example.com/showfavorites.php?userid=1&folderid=2"),
            "folder"
        );
    }

    #[test]
    fn a_check_says_how_to_get_past_it() {
        let mut r = FavouritesRead {
            error: Some("The site showed a check".into()),
            check: Some(Check {
                site: "s".into(),
                url: "u".into(),
            }),
            ..FavouritesRead::default()
        };
        let (title, said) = stopped_text(&r).unwrap();
        assert_eq!(title, "The site showed a check");
        assert!(said.ends_with(CHECK_ADVICE));
        r.error = Some(format!("x. {CHECK_ADVICE}"));
        assert_eq!(
            stopped_text(&r).unwrap().1.matches(CHECK_ADVICE).count(),
            1,
            "said once"
        );
        r.check = None;
        r.error = Some("The page didn't load".into());
        assert_eq!(
            stopped_text(&r).unwrap(),
            ("Reading stopped", "The page didn't load".into())
        );
    }
}
