//! The Duplicates screen: Find duplicates runs the duplicate finder off the UI thread (stoppable), then shows one
//! near-copy pair at a time, side by side, to keep the better copy. Keep left / right ask the app for an
//! `Edit::SetAside` of the other (so it undoes and waits in the Trash); Keep both moves on; Not the same marks the
//! pair in `not-same.json`. The list lives in memory only, for as long as the library is open.

use crate::chrome;
use crate::privacy::{Reveal, pointer_watch};
use crate::undo::EditRequest;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Render, RenderImage, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Subscription, TestSupportExt as _, WeakEntity, Window, div, img, rems,
};
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::edits::Edit;
use mezzotint_core::gallery::size_label;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::duplicates::{PAIRS_KEPT, Pair, Picture};
use mezzotint_core::thumbs::Size;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const NONE_FOUND: &str = "No near copies found.";

/// A pair marked "not the same": the toast says so, and its Undo clears the mark.
pub struct NotSameMarked(pub Picture, pub Picture);

/// A problem to say in the toast (plain words, never a picture's name).
pub struct DuplicatesProblem(pub String);

/// Where the finder is.
pub enum Finding {
    NotYet,
    Running(Stop),
    Done,
}

/// One side of the pair on show: its picture (a saved or made thumbnail) and what the screen says of it.
#[derive(Default)]
pub(crate) struct Side {
    image: Option<Arc<RenderImage>>,
    /// The picture at 20 px, drawn instead while thumbnail blur hides it.
    pub(crate) blurred: Option<Arc<RenderImage>>,
    title: String,
    pub(crate) pixels: Option<(u32, u32)>,
    bytes: u64,
}

impl Side {
    fn images(self) -> impl Iterator<Item = Arc<RenderImage>> {
        self.image.into_iter().chain(self.blurred)
    }

    fn area(&self) -> u64 {
        self.pixels.map_or(0, |(w, h)| u64::from(w) * u64::from(h))
    }
}

/// "JPEG" from "a1b2c3d4e5f6.jpg".
fn kind(file: &str) -> String {
    match file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()) {
        Some(e) if e == "jpg" => "JPEG".into(),
        Some(e) if e == "jxl" => "JPEG XL".into(),
        Some(e) => e.to_ascii_uppercase(),
        None => String::new(),
    }
}

/// Which of the two is bigger: more pixels, else more bytes; None when they are the same.
#[must_use]
pub fn bigger(left: (u64, u64), right: (u64, u64)) -> Option<usize> {
    match left.cmp(&right) {
        std::cmp::Ordering::Greater => Some(0),
        std::cmp::Ordering::Less => Some(1),
        std::cmp::Ordering::Equal => None,
    }
}

pub struct DuplicatesView {
    pub(crate) lib: Arc<OpenLibrary>,
    pub focus: FocusHandle,
    pub finding: Finding,
    pub pairs: Vec<Pair>,
    /// More pairs were found than `PAIRS_KEPT`: the screen says the closest are shown.
    pub more: bool,
    /// Pairs moved past with Keep both, and pairs marked not the same, by index in `pairs`.
    kept_both: HashSet<usize>,
    not_same: HashSet<usize>,
    /// Pictures set aside from here or elsewhere: their pairs leave the list (and come back on undo).
    gone: HashSet<Picture>,
    /// The pair `sides` were read for, and the two sides once read.
    shown: Option<usize>,
    pub(crate) sides: Option<[Side; 2]>,
    /// Let go from `sides` (and the compare view), dropped from the atlas by the app on the next frame.
    pub(crate) evicted: Vec<Arc<RenderImage>>,
    /// The compare view over the pair on show, while it's open.
    pub compare: Option<crate::compare_view::Compare>,
    /// Bumped by each compare opened, so a decode for one closed meanwhile is let go.
    pub(crate) compare_generation: u64,
    problem: Option<String>,
    /// Bumped by each Find (and Stop), so an older finder's answer is dropped.
    find_generation: u64,
    /// Bumped by each pair read, so an older read is dropped. Its own counter: a read never voids a find.
    side_generation: u64,
    /// The picture a Keep asked to set aside, until that edit has finished: the pair's choices wait meanwhile, so
    /// Keep left then Keep right can't set both aside.
    pending: Option<Picture>,
    /// Thumbnail blur, as the grids have it.
    pub reveal: Reveal,
    _activation: Subscription,
}

impl EventEmitter<EditRequest> for DuplicatesView {}
impl EventEmitter<NotSameMarked> for DuplicatesView {}
impl EventEmitter<DuplicatesProblem> for DuplicatesView {}

impl Drop for DuplicatesView {
    fn drop(&mut self) {
        // a lock or close lets the library go: the finder stops between rows and drops its handle
        if let Finding::Running(stop) = &self.finding {
            stop.stop(StopWhy::Stop);
        }
    }
}

impl DuplicatesView {
    pub fn new(lib: Arc<OpenLibrary>, blur: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        DuplicatesView {
            lib,
            focus: cx.focus_handle(),
            finding: Finding::NotYet,
            pairs: Vec::new(),
            more: false,
            kept_both: HashSet::new(),
            not_same: HashSet::new(),
            gone: HashSet::new(),
            shown: None,
            sides: None,
            evicted: Vec::new(),
            compare: None,
            compare_generation: 0,
            problem: None,
            find_generation: 0,
            side_generation: 0,
            pending: None,
            reveal: Reveal::new(blur, window.is_window_active()),
            _activation: cx.observe_window_activation(window, |v, window, cx| {
                v.reveal.set_active(window.is_window_active());
                cx.notify();
            }),
        }
    }

    /// A Keep's edit is still running: the pair's choices wait.
    #[must_use]
    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    /// Pairs still listed: neither picture set aside, not marked not the same.
    fn listed(&self) -> Vec<usize> {
        (0..self.pairs.len())
            .filter(|i| !self.not_same.contains(i))
            .filter(|&i| !self.gone.contains(&self.pairs[i].a) && !self.gone.contains(&self.pairs[i].b))
            .collect()
    }

    /// The pair on show and its place among those listed ("Pair 3 of 41"), once the finder has run.
    #[must_use]
    pub fn current(&self) -> Option<(usize, usize, usize)> {
        let listed = self.listed();
        let at = listed.iter().position(|i| !self.kept_both.contains(i))?;
        Some((listed[at], at + 1, listed.len()))
    }

    /// The pair on show.
    #[must_use]
    pub fn pair(&self) -> Option<&Pair> {
        self.current().map(|(i, _, _)| &self.pairs[i])
    }

    /// Runs the finder off the UI thread; a run already going is stopped first.
    pub fn find(&mut self, cx: &mut Context<Self>) {
        self.stop();
        let stop = Stop::new();
        self.finding = Finding::Running(stop.clone());
        self.problem = None;
        self.find_generation += 1;
        let generation = self.find_generation;
        let lib = self.lib.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move { lib.duplicate_pairs_capped(PAIRS_KEPT, &stop) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.find_generation != generation {
                    return;
                }
                v.finding = Finding::Done;
                match got {
                    Ok(Some((pairs, more))) => {
                        v.pairs = pairs;
                        v.more = more;
                        v.kept_both.clear();
                        v.not_same.clear();
                        v.gone.clear();
                        v.shown = None;
                    }
                    // stopped: what was listed before stays
                    Ok(None) => {
                        if v.pairs.is_empty() {
                            v.finding = Finding::NotYet;
                        }
                    }
                    Err(e) => v.problem = Some(crate::screens::problem_text(&e)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Stop, while the finder runs.
    pub fn stop(&mut self) {
        if let Finding::Running(stop) = &self.finding {
            stop.stop(StopWhy::Stop);
            self.find_generation += 1;
            self.finding = if self.pairs.is_empty() {
                Finding::NotYet
            } else {
                Finding::Done
            };
        }
    }

    /// Keep left (`keep` 0) or right (1): the other is set aside through the app's edit path.
    pub fn keep(&mut self, keep: usize, cx: &mut Context<Self>) {
        if self.waiting() {
            return;
        }
        let Some(p) = self.pair() else { return };
        let other = if keep == 0 { p.b.clone() } else { p.a.clone() };
        self.pending = Some(other.clone());
        cx.emit(EditRequest(Edit::SetAside(vec![other])));
        cx.notify();
    }

    /// An edit finished (or was refused): a Keep waiting on it lets the pair's choices go again.
    pub fn settled(&mut self, edit: &Edit, cx: &mut Context<Self>) {
        if let (Some(p), Edit::SetAside(items)) = (&self.pending, edit)
            && items.contains(p)
        {
            self.pending = None;
            cx.notify();
        }
    }

    pub fn keep_both(&mut self, cx: &mut Context<Self>) {
        if self.waiting() {
            return;
        }
        if let Some((i, _, _)) = self.current() {
            self.kept_both.insert(i);
            cx.notify();
        }
    }

    /// Not the same: recorded off the UI thread, then the pair leaves the list.
    pub fn not_same(&mut self, cx: &mut Context<Self>) {
        if self.waiting() {
            return;
        }
        let Some((i, _, _)) = self.current() else { return };
        let (a, b) = (self.pairs[i].a.clone(), self.pairs[i].b.clone());
        let (lib, generation) = (self.lib.clone(), self.find_generation);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let pair = [(a.clone(), b.clone())];
            let got = cx.background_spawn(async move { lib.set_not_same(&pair, true) }).await;
            let _ = this.update(cx, |v, cx| {
                match got {
                    Ok(()) => {
                        // a Find meanwhile made a new list: `i` is another pair there (the mark on disk leaves this
                        // one out of it already)
                        if v.find_generation == generation {
                            v.not_same.insert(i);
                        }
                        cx.emit(NotSameMarked(a, b));
                    }
                    Err(e) => cx.emit(DuplicatesProblem(format!(
                        "Couldn't mark them: {}",
                        crate::screens::problem_text(&e)
                    ))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The mark was cleared (the toast's Undo): the pair is listed again.
    pub fn not_same_cleared(&mut self, a: &Picture, b: &Picture, cx: &mut Context<Self>) {
        self.not_same
            .retain(|&i| !(self.pairs[i].a == *a && self.pairs[i].b == *b));
        cx.notify();
    }

    /// Pictures set aside (`gone`) or put back: their pairs leave the list or come back.
    pub fn set_gone(&mut self, items: &[Picture], gone: bool, cx: &mut Context<Self>) {
        for item in items {
            if gone {
                self.gone.insert(item.clone());
            } else {
                self.gone.remove(item);
            }
        }
        cx.notify();
    }

    /// Images to drop from the atlas: those let go, and (off the screen) the pair's own, read again on return.
    pub fn take_images(&mut self, all: bool) -> Vec<Arc<RenderImage>> {
        let mut out = std::mem::take(&mut self.evicted);
        if all {
            self.close_compare();
            out.append(&mut self.evicted);
            self.shown = None;
            out.extend(self.sides.take().into_iter().flatten().flat_map(Side::images));
        }
        out
    }

    /// Reads the pair on show (thumbnails, gallery titles, sizes) off the UI thread when it changed.
    fn read_sides(&mut self, cx: &mut Context<Self>) {
        let Some((i, _, _)) = self.current() else { return };
        if self.shown == Some(i) {
            return;
        }
        self.shown = Some(i);
        self.evicted
            .extend(self.sides.take().into_iter().flatten().flat_map(Side::images));
        self.side_generation += 1;
        let generation = self.side_generation;
        let (lib, pair) = (self.lib.clone(), self.pairs[i].clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let sides = cx
                .background_spawn(async move {
                    let titles: HashMap<String, String> = lib
                        .galleries()
                        .map_or_default(|l| l.into_iter().map(|g| (g.name, g.title)).collect());
                    [&pair.a, &pair.b].map(|(g, f)| {
                        let decoded = lib
                            .thumbnail(g, f, Size::Double)
                            .ok()
                            .and_then(|b| image::load_from_memory_with_format(&b, image::ImageFormat::WebP).ok());
                        // 20 px across, as the grids' placeholders: drawn big, it shows only a blur of colours
                        let blurred = decoded
                            .as_ref()
                            .map(|i| crate::thumbs::render_image(i.thumbnail(20, 20).into_rgba8()));
                        let image = decoded.map(|i| crate::thumbs::render_image(i.into_rgba8()));
                        let picture = lib
                            .pictures(g)
                            .ok()
                            .and_then(|ps| ps.into_iter().find(|p| p.file == *f));
                        Side {
                            image,
                            blurred,
                            title: titles.get(g).cloned().unwrap_or_else(|| g.clone()),
                            pixels: picture.as_ref().and_then(|p| p.width.zip(p.height)),
                            bytes: picture.map_or(0, |p| p.bytes),
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.side_generation == generation && v.shown == Some(i) {
                    v.sides = Some(sides);
                } else {
                    v.evicted.extend(sides.into_iter().flat_map(Side::images));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// What side `at` draws now: its picture, or its blur while thumbnail blur hides it.
    #[must_use]
    pub fn shown_image(&self, at: usize) -> Option<Arc<RenderImage>> {
        let side = &self.sides.as_ref()?[at];
        if self.reveal.shows(at) {
            side.image.clone()
        } else {
            side.blurred.clone()
        }
    }

    fn side(&self, at: usize, file: &str, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let id: SharedString = if at == 0 { "duplicate-left" } else { "duplicate-right" }.into();
        let side = self.sides.as_ref().map(|s| &s[at]);
        let big = self
            .sides
            .as_ref()
            .and_then(|s| bigger((s[0].area(), s[0].bytes), (s[1].area(), s[1].bytes)));
        let media = match self.shown_image(at) {
            Some(image) => img(image).size_full().object_fit(ObjectFit::Contain).into_any_element(),
            None => div().into_any_element(),
        };
        let mut meta = Vec::new();
        if let Some(s) = side {
            if let Some((w, h)) = s.pixels {
                meta.push(format!("{w} \u{d7} {h}"));
            }
            meta.push(size_label(s.bytes));
        }
        meta.push(kind(file));
        div()
            .id(id)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                div()
                    .id(if at == 0 {
                        "duplicate-left-picture"
                    } else {
                        "duplicate-right-picture"
                    })
                    .flex_1()
                    .min_h_0()
                    .rounded(theme.radius_lg)
                    .bg(theme.secondary)
                    .overflow_hidden()
                    .on_hover(cx.listener(move |v, over: &bool, _, cx| {
                        if v.reveal.hover(at, *over) {
                            cx.notify();
                        }
                    }))
                    .child(media),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .child(chrome::text(side.map_or_default(|s| s.title.clone()))),
                    )
                    .when(big == Some(at), |d| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .px_1()
                                .rounded(theme.radius)
                                .bg(theme.accent)
                                .text_color(theme.accent_foreground)
                                .text_size(rems(0.75))
                                .child("Bigger"),
                        )
                    }),
            )
            .child(chrome::meta(meta.join(" \u{b7} "), cx))
            .test_support()
            .into_any_element()
    }
    /// The pair's four choices: under the pair, and under the compare view (`dark`, on its stage), outlined on both,
    /// each with its key beside its name, so the keys are learnt from the buttons.
    pub(crate) fn choices(&self, dark: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let waiting = self.waiting();
        let key_muted = if dark {
            crate::look::CHROME_MUTED
        } else {
            cx.theme().muted_foreground
        };
        let choice = |id: &'static str, label: &'static str, action: &'static str, cx: &mut Context<Self>| {
            let def = crate::actions::find(action);
            let key = crate::actions::keys_for(action, window);
            let b = Button::new(id)
                .label(label)
                .disabled(waiting)
                .when_some(def, |b, d| b.tooltip_with_action(d.label, &*(d.make)(), d.context))
                .when_some(key.split_whitespace().next().map(crate::actions::key_name), |b, key| {
                    b.child(
                        div()
                            .id(SharedString::from(format!("{id}-key")))
                            .text_size(rems(0.75))
                            .text_color(key_muted)
                            .child(crate::chrome::text(key))
                            .test_support(),
                    )
                });
            if dark {
                crate::viewer::on_dark(b, cx).outline()
            } else {
                b.outline()
            }
        };
        div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap_2()
            .child(
                choice("duplicate-keep-left", "Keep left", "duplicates.keep_left", cx)
                    .on_click(cx.listener(|v, _, _, cx| v.keep(0, cx))),
            )
            .child(
                choice("duplicate-keep-right", "Keep right", "duplicates.keep_right", cx)
                    .on_click(cx.listener(|v, _, _, cx| v.keep(1, cx))),
            )
            .child(
                choice("duplicate-keep-both", "Keep both", "duplicates.keep_both", cx)
                    .on_click(cx.listener(|v, _, _, cx| v.keep_both(cx))),
            )
            .child(
                choice("duplicate-not-same", "Not the same", "duplicates.not_same", cx)
                    .when(!dark, ButtonVariants::ghost)
                    .on_click(cx.listener(|v, _, _, cx| v.not_same(cx))),
            )
            .when(!dark, |d| {
                let def = crate::actions::find("duplicates.compare");
                d.child(crate::showme::anchor(
                    "duplicate-compare",
                    Button::new("duplicate-compare")
                        .label("Compare")
                        .outline()
                        .disabled(waiting)
                        .when_some(def, |b, d| b.tooltip_with_action(d.label, &*(d.make)(), d.context))
                        .on_click(cx.listener(|v, _, _, cx| v.open_compare(cx))),
                ))
            })
            .into_any_element()
    }

    /// A pair side by side, with the choices under it.
    fn pair_body(&self, i: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.pairs[i];
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .p_3()
            .when(self.more, |d| {
                d.child(chrome::meta(
                    format!(
                        "Showing the closest {} pairs; choose, then Find duplicates again for more.",
                        crate::looks_view::thousands(PAIRS_KEPT)
                    ),
                    cx,
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(self.side(0, &p.a.1, cx))
                    .child(self.side(1, &p.b.1, cx)),
            )
            .child(self.choices(false, window, cx))
            .into_any_element()
    }
}

impl Render for DuplicatesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.read_sides(cx);
        // a Keep, Not the same or a find moved the list on: the compare view was of the pair before
        if let Some(c) = &self.compare
            && self.current().map(|(i, _, _)| i) != Some(c.pair)
        {
            self.close_compare();
        }
        let running = matches!(self.finding, Finding::Running(_));
        let current = self.current();
        let action = if running {
            Button::new("duplicates-stop")
                .label("Stop")
                .outline()
                .on_click(cx.listener(|v, _, _, cx| {
                    v.stop();
                    cx.notify();
                }))
        } else {
            Button::new("duplicates-find")
                .icon(IconName::Search)
                .label("Find duplicates")
                .outline()
                .on_click(cx.listener(|v, _, _, cx| v.find(cx)))
        };
        let meta = current.map(|(_, at, of)| {
            SharedString::from(format!(
                "Pair {} of {}",
                crate::looks_view::thousands(at),
                crate::looks_view::thousands(of)
            ))
        });
        let toolbar = chrome::toolbar(
            "Duplicates",
            meta,
            [crate::showme::anchor("duplicates-find", action).into_any_element()],
            cx,
        );
        let centred = |el: AnyElement| {
            div()
                .id("duplicates-state")
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(el)
                .into_any_element()
        };
        let body = match (&self.finding, current) {
            (Finding::Running(_), _) => centred(chrome::meta("Finding near copies\u{2026}", cx)),
            (Finding::NotYet, _) => centred(chrome::empty_state(
                IconName::Copy,
                "Near copies, side by side",
                "Find duplicates compares every picture in the library and lists the near copies (the same picture \
                 resized or saved again) side by side, to keep the better one.",
                // Find duplicates is on the toolbar above: the next step here is reading how it works
                [chrome::learn_more("duplicates")],
            )),
            (Finding::Done, None) => centred(chrome::empty_state(
                IconName::Copy,
                if self.pairs.is_empty() {
                    NONE_FOUND
                } else {
                    "All pairs looked at."
                },
                self.problem
                    .as_deref()
                    .unwrap_or("New downloads can bring near copies: find duplicates again after them."),
                [chrome::learn_more("duplicates")],
            )),
            (Finding::Done, Some(_)) if self.compare.is_some() => self.compare_body(window, cx),
            (Finding::Done, Some((i, _, _))) => self.pair_body(i, window, cx),
        };
        div()
            .id("duplicates")
            .track_focus(&self.focus)
            .key_context(if self.compare.is_some() {
                // the compare view's keys over the screen's own
                "Duplicates Compare"
            } else {
                crate::actions::DUPLICATES
            })
            .map(|d| self.compare_keys(d, cx))
            .when(current.is_some() && !running && !self.waiting(), |d| {
                d.on_action(cx.listener(|v, _: &crate::actions::KeepLeft, _, cx| v.keep(0, cx)))
                    .on_action(cx.listener(|v, _: &crate::actions::KeepRight, _, cx| v.keep(1, cx)))
                    .on_action(cx.listener(|v, _: &crate::actions::KeepBoth, _, cx| v.keep_both(cx)))
                    .on_action(cx.listener(|v, _: &crate::actions::NotSame, _, cx| v.not_same(cx)))
                    .when(self.compare.is_none(), |d| {
                        d.on_action(cx.listener(|v, _: &crate::actions::Compare, _, cx| v.open_compare(cx)))
                    })
            })
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(body)
            .child(pointer_watch(cx.entity().downgrade(), |v: &mut DuplicatesView| {
                &mut v.reveal
            }))
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    use super::{bigger, kind};

    #[test]
    fn bigger_and_kind() {
        assert_eq!(bigger((100, 5), (50, 9)), Some(0), "more pixels wins over bytes");
        assert_eq!(bigger((100, 5), (100, 9)), Some(1), "same pixels: more bytes");
        assert_eq!(bigger((100, 5), (100, 5)), None);
        assert_eq!(kind("a1b2c3d4e5f6.jpg"), "JPEG");
        assert_eq!(kind("a1b2c3d4e5f6.jxl"), "JPEG XL");
        assert_eq!(kind("a1b2c3d4e5f6.webp"), "WEBP");
    }
}
