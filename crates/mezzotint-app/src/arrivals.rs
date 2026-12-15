//! The arrivals panel, above the Downloads box: addresses sent from outside (the "Send to Mezzotint" bookmarklet, or a
//! second launch), listed for a click to confirm: check the list, then press Download. Any
//! web page can send them, so nothing here downloads or even requests anything until the owner presses Download
//! (galleries) or Find its galleries (a list page, which isn't read until then).

use crate::chrome::{self, list_row, section_title};
use crate::find_many::{MAX_FOLDERS, find_label, over_cap};
use crate::look::{self, Metrics};
use crate::send::{Arrival, MAX_ADDRESSES, is_list_page};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, Styled as _, TestSupportExt as _, UniformListScrollHandle, WeakEntity, Window,
    div, px, rems, uniform_list,
};
use mezzotint_core::download::queue::Downloads;
use mezzotint_core::text::plural;
use std::ops::Range;
use std::sync::Arc;

/// The list shows this many rows before it scrolls.
const ROWS_SHOWN: usize = 6;

/// A row's fixed height, so the virtual list stays O(visible): the density's padding and the address line, with room
/// for the small "Find its galleries" button.
#[must_use]
pub fn row_height(m: &Metrics, rem: Pixels) -> f32 {
    (2. * f32::from(m.row_pad_y) + (f32::from(rem) * 1.5).max(28.)).ceil()
}

pub struct ArrivedRow {
    pub url: String,
    pub ticked: bool,
    pub list_page: bool,
}

pub enum ArrivalsEvent {
    /// "Find its galleries" on a list page: the Downloads screen opens its Find panel.
    Find(String),
    /// "Find galleries in 3 folders": the Downloads screen opens one Find panel on all of them.
    FindAll(Vec<String>),
    /// Ticked galleries went to the engine: the job list reads its snapshot again.
    Queued,
    /// "Watch this page" after a listing read: the Downloads screen watches it as a listing.
    Watch(String),
}

pub struct ArrivalsView {
    pub rows: Vec<ArrivedRow>,
    pub ignored: usize,
    /// What the engine refused of the last Download, one line each.
    pub problem: Option<String>,
    /// The listing page these rows were read from (Find its galleries in the box), and how many it listed.
    pub listing: Option<(String, usize)>,
    /// That listing is watched now.
    pub watched: bool,
    /// The rows were pasted (or read from a list of addresses): only recognised galleries came ticked.
    pub pasted: bool,
    downloads: Arc<Downloads>,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<ArrivalsEvent> for ArrivalsView {}

/// Where the panel's rows came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Sent from outside (a link, a second launch).
    Sent,
    /// A listing read (Find its galleries in the box): how many it listed.
    Listing(usize),
    /// Pasted into the box, or read from a list of addresses.
    Pasted,
}

/// The panel's header lines.
#[must_use]
pub fn header(rows: usize, ignored: usize, from: Origin) -> Vec<String> {
    let found = match from {
        Origin::Listing(n) => Some(n),
        _ => None,
    };
    let mut lines = vec![match (found, rows) {
        (Some(n), _) => format!("Found {} on that page", plural(n, "gallery", "galleries")),
        (None, n) if from == Origin::Pasted && n > 0 => {
            format!("Found {} in the text", plural(n, "address", "addresses"))
        }
        (None, 0) => "Nothing arrived that Mezzotint can download".into(),
        (None, 1) => "1 address arrived".into(),
        (None, n) => format!("{n} addresses arrived"),
    }];
    if rows > 0 {
        lines.push("Nothing downloads until you press Download.".into());
    }
    if ignored > 0 {
        lines.push(format!("{ignored} ignored"));
    }
    lines
}

#[must_use]
pub fn download_label(ticked: usize) -> String {
    match ticked {
        1 => "Download 1 gallery".into(),
        n => format!("Download {n} galleries"),
    }
}

impl ArrivalsView {
    #[must_use]
    pub fn new(downloads: Arc<Downloads>) -> Self {
        ArrivalsView {
            rows: Vec::new(),
            ignored: 0,
            problem: None,
            listing: None,
            watched: false,
            pasted: false,
            downloads,
            scroll: UniformListScrollHandle::new(),
        }
    }

    /// Something to show: addresses, or a note that some were dropped or refused.
    #[must_use]
    pub fn is_shown(&self) -> bool {
        !self.rows.is_empty() || self.ignored > 0 || self.problem.is_some()
    }

    /// New addresses join the list, ticked, once each (and no more than `MAX_ADDRESSES` in all); the ignored add up.
    /// Returns how many rows were added.
    pub fn add(&mut self, a: Arrival) -> usize {
        let before = self.rows.len();
        self.ignored += a.ignored;
        for url in a.addresses {
            if self.rows.iter().any(|r| r.url == url) {
                continue;
            }
            if self.rows.len() >= MAX_ADDRESSES {
                self.ignored += 1;
                continue;
            }
            let list_page = is_list_page(&url);
            self.rows.push(ArrivedRow {
                url,
                ticked: !list_page,
                list_page,
            });
        }
        self.rows.len() - before
    }

    /// Addresses pasted into the box or read from a list (`send::parse_text`) join the list, once each: those a site
    /// definition or the page reader recognises (`recognised`, in order) come ticked, the rest wait unticked. Nothing
    /// is requested until Download.
    pub fn add_pasted(&mut self, a: Arrival, recognised: &[bool]) -> usize {
        let start = self.rows.len();
        let urls = a.addresses.clone();
        let added = self.add(a);
        self.pasted = true;
        for r in &mut self.rows[start..] {
            let at = urls.iter().position(|u| *u == r.url);
            r.ticked = !r.list_page && at.and_then(|i| recognised.get(i)).copied().unwrap_or(false);
        }
        added
    }

    /// The galleries a listing read found (Find its galleries in the box) join the list, ticked, under the header
    /// "Found N galleries on that page", with "Watch this page". Nothing is requested until Download.
    pub fn add_listing(&mut self, page: String, galleries: Vec<String>) -> usize {
        self.listing = Some((page, galleries.len()));
        self.watched = false;
        self.add(Arrival {
            addresses: galleries,
            ignored: 0,
            open: None,
        })
    }

    fn ticked(&self) -> usize {
        self.rows.iter().filter(|r| r.ticked && !r.list_page).count()
    }

    pub fn tick(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        if let Some(r) = self.rows.get_mut(i) {
            r.ticked = on;
            cx.notify();
        }
    }

    /// Dismiss: the panel is cleared and nothing is done with what was in it.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.rows.clear();
        self.ignored = 0;
        self.problem = None;
        self.listing = None;
        self.pasted = false;
        cx.notify();
    }

    /// Once the last address has been acted on, the "ignored" note goes with it.
    fn settle(&mut self) {
        if self.rows.is_empty() {
            self.ignored = 0;
            self.listing = None;
            self.pasted = false;
        }
    }

    /// "Find its galleries": the row goes, and the Downloads screen opens the Find panel on it (the read starts there).
    pub fn find(&mut self, i: usize, cx: &mut Context<Self>) {
        if i >= self.rows.len() || !self.rows[i].list_page {
            return;
        }
        let url = self.rows.remove(i).url;
        self.settle();
        cx.emit(ArrivalsEvent::Find(url));
        cx.notify();
    }

    /// The list pages waiting, in order.
    #[must_use]
    pub fn lists(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter(|r| r.list_page)
            .map(|r| r.url.clone())
            .collect()
    }

    /// "Find galleries in N folders": the list pages (at most `MAX_FOLDERS`, the rest stay with a line saying so)
    /// leave the panel, and the Downloads screen opens one Find panel on them (the reads start there).
    pub fn find_all(&mut self, cx: &mut Context<Self>) {
        let mut lists = self.lists();
        if lists.len() < 2 {
            return;
        }
        let left = lists.len().saturating_sub(MAX_FOLDERS);
        lists.truncate(MAX_FOLDERS);
        self.rows.retain(|r| !lists.contains(&r.url));
        self.settle();
        self.problem = (left > 0).then(|| over_cap(left));
        cx.emit(ArrivalsEvent::FindAll(lists));
        cx.notify();
    }

    /// "Download": the ticked galleries go to the engine off the UI thread and leave the panel; what it refuses is
    /// shown in the panel, as the box below does.
    pub fn download(&mut self, cx: &mut Context<Self>) {
        let (take, keep): (Vec<ArrivedRow>, Vec<ArrivedRow>) = std::mem::take(&mut self.rows)
            .into_iter()
            .partition(|r| r.ticked && !r.list_page);
        self.rows = keep;
        self.settle();
        self.problem = None;
        cx.notify();
        if take.is_empty() {
            return;
        }
        let urls: Vec<String> = take.into_iter().map(|r| r.url).collect();
        let dl = self.downloads.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let added = cx.background_spawn(async move { dl.add(&urls) }).await;
            let _ = this.update(cx, |v, cx| {
                let refused: Vec<String> = added.into_iter().filter_map(Result::err).collect();
                v.problem = (!refused.is_empty()).then(|| refused.join("\n"));
                cx.emit(ArrivalsEvent::Queued);
                cx.notify();
            });
        })
        .detach();
    }

    fn row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(r) = self.rows.get(i) else {
            return div().into_any_element();
        };
        // a list page has no tick (it downloads nothing itself): a list icon holds its place in the tick column, and
        // its Find its galleries goes at the row's end, so every address starts at the same place
        let control = if r.list_page {
            div()
                .debug_selector(move || format!("arrived-list-{i}"))
                .flex_none()
                .size(rems(1.))
                .flex()
                .items_center()
                .justify_center()
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(IconName::List).small())
                .into_any_element()
        } else {
            let this = cx.entity().downgrade();
            // the selector lets a test see which rows have a tick
            div()
                .debug_selector(move || format!("arrived-tick-{i}"))
                .child(
                    Checkbox::new(("arrived-tick", i))
                        .checked(r.ticked)
                        .on_click(move |on, _, cx| {
                            let _ = this.update(cx, |v, cx| v.tick(i, *on, cx));
                        }),
                )
                .into_any_element()
        };
        let find = r.list_page.then(|| {
            Button::new(("arrived-find", i))
                .label("Find its galleries")
                .outline()
                .small()
                .on_click(cx.listener(move |v, _, _, cx| v.find(i, cx)))
        });
        let height = row_height(&look::current(cx).metrics(), cx.theme().font_size);
        let row = list_row(("arrived", i), cx)
            .w_full()
            .h(px(height))
            .justify_start()
            .gap_3()
            .px_2()
            .rounded(cx.theme().radius)
            .child(control)
            .child(div().flex_1().min_w_0().truncate().child(r.url.clone()))
            .children(find)
            .test_support();
        crate::addresses::menu(row, Some(&r.url), cx)
    }
}

impl Render for ArrivalsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.is_shown() {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let from = match (&self.listing, self.pasted) {
            (Some((_, n)), _) => Origin::Listing(*n),
            (None, true) => Origin::Pasted,
            (None, false) => Origin::Sent,
        };
        let mut lines = header(self.rows.len(), self.ignored, from).into_iter();
        let title = lines.next().unwrap_or_default();
        let problem = self.problem.clone().map(|p| {
            div()
                .debug_selector(|| "arrived-problem".into())
                .text_size(rems(0.875))
                .text_color(theme.danger)
                .child(p)
        });
        let row = row_height(&look::current(cx).metrics(), theme.font_size);
        #[allow(clippy::cast_precision_loss)] // a handful of rows
        let height = row * self.rows.len().min(ROWS_SHOWN) as f32;
        let list = uniform_list(
            "arrived-list",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| range.map(|i| this.row(i, cx)).collect::<Vec<_>>()),
        )
        .track_scroll(&self.scroll)
        .h(px(height));
        let ticked = self.ticked();
        let lists = self.lists();
        // two list pages or more: one Find reads them all
        let find_all = (lists.len() > 1).then(|| {
            Button::new("arrived-find-all")
                .icon(IconName::Search)
                .label(find_label(&lists))
                .outline()
                .on_click(cx.listener(|v, _, _, cx| v.find_all(cx)))
        });
        let theme = cx.theme();
        let hints: Vec<AnyElement> = lines.map(|l| chrome::meta(l, cx)).collect();
        div()
            .id("arrivals")
            .flex_none()
            .p_4()
            .flex()
            .flex_col()
            .gap_2()
            .rounded(theme.radius_lg)
            .border_l(px(3.))
            .border_color(theme.ring)
            .bg(theme.primary.opacity(0.08))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(Icon::new(IconName::Inbox).size(rems(1.25)).text_color(theme.primary))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(section_title(title).debug_selector(|| "arrived-header".into()))
                            .children(hints),
                    )
                    .children(self.listing.clone().map(|(url, _)| {
                        Button::new("arrived-watch")
                            .icon(IconName::Eye)
                            .label(if self.watched { "Watching" } else { "Watch this page" })
                            .outline()
                            .small()
                            .disabled(self.watched)
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ArrivalsEvent::Watch(url.clone()))))
                    })),
            )
            .children(problem)
            .child(list)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("arrived-dismiss")
                            .label("Dismiss")
                            .ghost()
                            .on_click(cx.listener(|v, _, _, cx| v.dismiss(cx))),
                    )
                    .children(find_all)
                    .child(
                        Button::new("arrived-download")
                            .icon(IconName::Download)
                            .label(download_label(ticked))
                            .primary()
                            .disabled(ticked == 0)
                            .on_click(cx.listener(|v, _, _, cx| v.download(cx))),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Origin, download_label, header};

    #[test]
    fn header_lines() {
        assert_eq!(
            header(1, 0, Origin::Sent),
            ["1 address arrived", "Nothing downloads until you press Download."]
        );
        assert_eq!(
            header(3, 2, Origin::Sent),
            [
                "3 addresses arrived",
                "Nothing downloads until you press Download.",
                "2 ignored"
            ]
        );
        assert_eq!(
            header(0, 1, Origin::Sent),
            ["Nothing arrived that Mezzotint can download", "1 ignored"]
        );
        assert_eq!(
            header(5, 0, Origin::Listing(5)),
            [
                "Found 5 galleries on that page",
                "Nothing downloads until you press Download."
            ]
        );
        assert_eq!(
            header(2, 0, Origin::Pasted),
            [
                "Found 2 addresses in the text",
                "Nothing downloads until you press Download."
            ]
        );
        assert_eq!(download_label(1), "Download 1 gallery");
        assert_eq!(download_label(0), "Download 0 galleries");
    }
}
