//! The Find panel for several folders at once (organizers, tag lists: whatever `list_page_of` reads): a row per
//! folder with how its read goes, then one list of every folder's galleries, under a heading per folder, ticked
//! across all of them, and one Download. A gallery two folders list shows once, under the first.
//!
//! Each folder is a `FindView` used as a model (its start, poll, stop and Carry on), never drawn itself: the engine
//! reads them as it reads one, side by side on different sites and taking turns on one site's page lane. Nothing is
//! read by itself: the panel opens only on the owner's press, and nothing downloads until its Download.

use crate::chrome::{self, icon_button, section_title};
use crate::find::{FindEvent, FindView, download_label, gallery_row, queued, row_height, status_line, stopped_text};
use crate::listing::plural;
use crate::look;
use crate::out_of_sight::Sight;
use crate::qa::Kind;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, UniformListScrollHandle, WeakEntity, Window, div, px, rems, uniform_list,
};
use mezzotint_core::download::favourites::{FavouritesRead, FindHow, Known};
use mezzotint_core::download::queue::Downloads;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

/// The most folders one Find reads; the rest wait where they were (the box, the arrivals panel).
pub const MAX_FOLDERS: usize = 20;

/// "folders", or "organizers" when every address is one: the panel's plural noun.
#[must_use]
pub fn nouns(urls: &[String]) -> &'static str {
    if urls.iter().all(|u| crate::find::noun(u) == "organizer") {
        "organizers"
    } else {
        "folders"
    }
}

/// What the box's button (or the arrivals panel's) says for `n` list addresses: "Find galleries in 3 folders".
#[must_use]
pub fn find_label(urls: &[String]) -> String {
    format!("Find galleries in {} {}", urls.len().min(MAX_FOLDERS), nouns(urls))
}

/// The line under the box when more list addresses came than one Find reads.
#[must_use]
pub fn over_cap(left: usize) -> String {
    format!(
        "Find reads {MAX_FOLDERS} folders at a time: {} left for the next one.",
        plural(left, "address", "addresses")
    )
}

/// One line of the combined list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A folder's heading, by its place in `folders`.
    Folder(usize),
    /// A gallery: its folder, and its place in that folder's read.
    Gallery(usize, usize),
}

pub struct FindsView {
    /// A read per folder, in the order the addresses came.
    pub folders: Vec<Entity<FindView>>,
    /// Gallery addresses ticked, across every folder.
    pub ticked: HashSet<String>,
    /// Galleries shown so far: a new one is ticked once, when it first shows in any folder.
    offered: HashSet<String>,
    /// The combined list, rebuilt as each folder's view comes in.
    pub entries: Vec<Entry>,
    /// Rows built so far, to check only visible rows are.
    pub rows_built: usize,
    /// Download pressed and not answered yet.
    queuing: bool,
    /// What the rows may show (the Downloads screen's look).
    pub sight: Option<Sight>,
    downloads: Arc<Downloads>,
    scroll: UniformListScrollHandle,
    _watch: Vec<Subscription>,
}

impl EventEmitter<FindEvent> for FindsView {}

impl FindsView {
    /// Starts a read of each address (at most `MAX_FOLDERS`; a read of one already running is joined).
    pub fn open(downloads: Arc<Downloads>, urls: Vec<String>, cx: &mut Context<Self>) -> FindsView {
        let mut folders = Vec::new();
        let mut watch = Vec::new();
        for url in urls.into_iter().take(MAX_FOLDERS) {
            let dl = downloads.clone();
            let f = cx.new(|cx| FindView::open(dl, url, FindHow::default(), cx));
            watch.push(cx.observe(&f, |v: &mut Self, _, cx| v.absorb(cx)));
            watch.push(cx.subscribe(&f, |_, _, e: &FindEvent, cx| {
                if matches!(e, FindEvent::Ended) {
                    cx.emit(FindEvent::Ended);
                }
            }));
            folders.push(f);
        }
        FindsView {
            folders,
            ticked: HashSet::new(),
            offered: HashSet::new(),
            entries: Vec::new(),
            rows_built: 0,
            queuing: false,
            sight: None,
            downloads,
            scroll: UniformListScrollHandle::new(),
            _watch: watch,
        }
    }

    /// The folders' last views, in order (`None` until a folder's `find` answers).
    fn reads(&self, cx: &gpui_kit::App) -> Vec<Option<Arc<FavouritesRead>>> {
        self.folders.iter().map(|f| f.read(cx).read.clone()).collect()
    }

    /// The combined list made again from every folder's view: a gallery listed by an earlier folder isn't listed
    /// again, and one seen for the first time is ticked unless already had or skipped (the owner's tick stands).
    pub fn absorb(&mut self, cx: &mut Context<Self>) {
        let reads = self.reads(cx);
        let mut seen: HashSet<&str> = HashSet::new();
        self.entries.clear();
        for (i, r) in reads.iter().enumerate() {
            self.entries.push(Entry::Folder(i));
            for (j, g) in r.iter().flat_map(|r| r.galleries.iter()).enumerate() {
                if !seen.insert(&g.url) {
                    continue;
                }
                if self.offered.insert(g.url.clone()) && g.known.is_none() && g.skipped.is_none() {
                    self.ticked.insert(g.url.clone());
                }
                self.entries.push(Entry::Gallery(i, j));
            }
        }
        cx.notify();
    }

    /// The galleries listed, in list order, each once.
    #[must_use]
    pub fn gallery_urls(&self, cx: &gpui_kit::App) -> Vec<String> {
        let reads = self.reads(cx);
        self.entries
            .iter()
            .filter_map(|e| match *e {
                Entry::Gallery(i, j) => Some(reads[i].as_ref()?.galleries.get(j)?.url.clone()),
                Entry::Folder(_) => None,
            })
            .collect()
    }

    /// Whether any folder is still being read.
    #[must_use]
    pub fn running(&self, cx: &gpui_kit::App) -> bool {
        self.folders.iter().any(|f| f.read(cx).running())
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
        if on {
            self.ticked.extend(self.gallery_urls(cx));
        }
        cx.notify();
    }

    /// Stop: every folder's read stops; what was read stays.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        for f in self.folders.clone() {
            f.update(cx, FindView::stop);
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(FindEvent::Closed);
    }

    /// Download: stops every read, then queues the ticked galleries once each, in list order, off the UI thread.
    pub fn download(&mut self, cx: &mut Context<Self>) {
        let urls: Vec<String> = self
            .gallery_urls(cx)
            .into_iter()
            .filter(|u| self.ticked.contains(u))
            .collect();
        if urls.is_empty() || self.queuing {
            return;
        }
        self.queuing = true;
        if self.running(cx) {
            self.stop(cx);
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

    /// The one thing a folder's row offers now: Stop while it reads, Carry on once stopped, Try failed again when
    /// photos failed.
    fn folder_action(
        &self,
        i: usize,
        read: Option<&FavouritesRead>,
        running: bool,
        starting: bool,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::component::button::Button> {
        let folder = self.folders[i].clone();
        if running {
            return Some(
                chrome::button(("finds-stop", i), Kind::Button)
                    .label("Stop")
                    .outline()
                    .small()
                    .on_click(cx.listener(move |_, _, _, cx| folder.update(cx, FindView::stop))),
            );
        }
        let r = read.filter(|r| r.finished)?;
        let (id, label, how) = if r.cancelled || r.error.is_some() {
            (
                "finds-carry-on",
                "Carry on",
                FindHow {
                    carry_on: true,
                    retry: false,
                },
            )
        } else if !r.failed.is_empty() {
            (
                "finds-retry",
                "Try failed again",
                FindHow {
                    carry_on: false,
                    retry: true,
                },
            )
        } else {
            return None;
        };
        Some(
            chrome::button((id, i), Kind::Button)
                .label(label)
                .outline()
                .small()
                .disabled(starting)
                .on_click(cx.listener(move |_, _, _, cx| folder.update(cx, |f, cx| f.start(how, cx)))),
        )
    }

    /// A folder's row: its address, how its read goes (or why it stopped), and the one thing to do now: Stop while
    /// it reads, Carry on once stopped, Try failed again when photos failed.
    fn folder_row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let f = self.folders[i].read(cx);
        let (url, read, problem, starting, running) = (
            f.url.clone(),
            f.read.clone(),
            f.problem.clone(),
            f.starting(),
            f.running(),
        );
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let status = match (&read, &problem) {
            (Some(r), _) => {
                let mut s = status_line(r);
                if !r.failed.is_empty() {
                    s = format!("{s} \u{b7} {} failed", plural(r.failed.len(), "photo", "photos"));
                }
                Some(s)
            }
            (None, None) => Some(format!("Reading the {}…", crate::find::noun(&url))),
            (None, Some(_)) => None,
        };
        let stopped = read.as_deref().and_then(stopped_text);
        let action = self.folder_action(i, read.as_deref(), running, starting, cx);
        let address = url.clone();
        let row = div()
            .id(("finds-folder", i))
            .test_support()
            .flex()
            .items_start()
            .gap_2()
            .py_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .text_size(rems(0.875))
                    .child(div().truncate().child(chrome::text(url)))
                    .children(status.map(|s| {
                        div()
                            .debug_selector(move || format!("finds-status-{i}"))
                            .text_color(muted)
                            .child(s)
                    }))
                    .children(problem.map(|p| div().text_color(danger).child(p)))
                    .children(stopped.map(|(title, said)| {
                        div()
                            .debug_selector(move || format!("finds-check-{i}"))
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(danger).child(title))
                            .child(said)
                    })),
            )
            .children(action.map(|b| div().flex_none().child(b)));
        crate::addresses::menu(row, Some(&address), cx)
    }

    /// A line of the combined list: a folder's heading, or a gallery's row.
    fn row(&mut self, n: usize, cx: &mut Context<Self>) -> AnyElement {
        self.rows_built += 1;
        let height = row_height(&look::current(cx).metrics(), cx.theme().font_size);
        match self.entries.get(n).copied() {
            Some(Entry::Folder(i)) => {
                let f = self.folders[i].read(cx);
                let listed = self
                    .entries
                    .iter()
                    .filter(|e| matches!(e, Entry::Gallery(at, _) if *at == i))
                    .count();
                // the count first: a long address is cut, never the count
                let line = format!("{} \u{b7} {}", plural(listed, "gallery", "galleries"), f.url);
                let theme = cx.theme();
                div()
                    .debug_selector(move || format!("finds-heading-{i}"))
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .h(px(height))
                    .px_3()
                    .flex()
                    .items_end()
                    .pb_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .text_size(rems(0.875))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    // a long address is cut, never widening the list past the panel
                    .child(div().flex_1().min_w_0().truncate().child(chrome::text(line)))
                    .into_any_element()
            }
            Some(Entry::Gallery(i, j)) => {
                let Some(g) = self.folders[i]
                    .read(cx)
                    .read
                    .as_ref()
                    .and_then(|r| r.galleries.get(j))
                    .cloned()
                else {
                    return div().into_any_element();
                };
                let ticked = self.ticked.contains(&g.url);
                let hidden = g.known == Some(Known::Library) && Sight::hides(self.sight.as_ref(), &g.url);
                gallery_row(n, &g, ticked, hidden, Self::tick, cx)
            }
            None => div().into_any_element(),
        }
    }
}

impl FindsView {
    /// "3 of 5 ticked", Select all, None, and Stop all while any folder reads.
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
                chrome::button("find-all", Kind::Button)
                    .label("Select all")
                    .ghost()
                    .compact()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| v.all(true, cx))),
            )
            .child(
                chrome::button("find-none", Kind::Button)
                    .label("None")
                    .ghost()
                    .compact()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| v.all(false, cx))),
            );
        if running {
            controls = controls.child(
                chrome::button("find-stop", Kind::Button)
                    .label("Stop all")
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
                chrome::button("find-download", Kind::Button)
                    .icon(IconName::Download)
                    .label(download_label(self.ticked.len(), running))
                    .primary()
                    .disabled(self.ticked.is_empty() || self.queuing)
                    .on_click(cx.listener(|v, _, _, cx| v.download(cx))),
            )
    }
}

impl Render for FindsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let urls: Vec<String> = self.folders.iter().map(|f| f.read(cx).url.clone()).collect();
        let running = self.running(cx);
        let galleries = self.entries.iter().filter(|e| matches!(e, Entry::Gallery(..))).count();
        let folders: Vec<AnyElement> = (0..self.folders.len()).map(|i| self.folder_row(i, cx)).collect();
        let header = div()
            .flex()
            .items_start()
            .gap_2()
            .child(div().flex_1().min_w_0().child(section_title(format!(
                "Galleries in {} {}",
                urls.len(),
                nouns(&urls)
            ))))
            .child(
                icon_button("find-close", IconName::Close, "Close").on_click(cx.listener(|v, _, _, cx| v.close(cx))),
            );
        let controls = self.controls(galleries, running, cx);
        let list = uniform_list(
            "find-galleries",
            self.entries.len(),
            cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.row(i, cx)).collect::<Vec<_>>()),
        )
        .track_scroll(&self.scroll)
        .flex_1();
        let footer = self.footer(running, cx);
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
                    // twenty folders' rows scroll on their own, leaving room for the galleries
                    .child(
                        div()
                            .id("finds-folders")
                            .max_h(rems(14.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(folders),
                    )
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
                    .child(list),
            )
            // the footer stays put under the list, however long it gets
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_FOLDERS, find_label, nouns, over_cap};

    #[test]
    fn labels_count_the_folders() {
        let f =
            |n: usize, path: &str| -> Vec<String> { (0..n).map(|i| format!("https://example.org{path}{i}")).collect() };
        let folders = f(3, "/showfavorites.php?userid=1&folderid=");
        assert_eq!(find_label(&folders), "Find galleries in 3 folders");
        assert_eq!(nouns(&f(2, "/organizer/1/a")), "organizers");
        assert_eq!(
            find_label(&f(25, "/organizer/1/a")),
            format!("Find galleries in {MAX_FOLDERS} organizers")
        );
        assert_eq!(
            over_cap(3),
            "Find reads 20 folders at a time: 3 addresses left for the next one."
        );
    }
}
