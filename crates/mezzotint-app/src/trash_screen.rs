//! The Trash screen: what was set aside, galleries then pictures, each with a tick box, Restore and Delete now…, and
//! Restore all and Empty the Trash…. With anything ticked the toolbar is the grids' picking bar, acting on the ticks.
//! Restores are edits the app applies (`EditRequest`), so they undo like any other. Delete now… and Empty the Trash…
//! run their registry actions; the app asks first (`delete_now_dialog`) and deletes for good, with no undo (ADR
//! 0029). The list is read off the UI thread when the screen opens and after each edit; a picture shows its thumbnail
//! only when one is already saved. Ticks are memory only, by entry, and go with the screen.

use crate::actions::{self, ClearTrashPicks, DeleteNow, DeletePicked, RestorePicked, SelectAllTrash};
use crate::chrome;
use crate::look;
use crate::schedule::Lru;
use crate::selection::{Mods, Selection};
use crate::undo::EditRequest;
use gpui_kit::ElementId;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, EventEmitter, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ObjectFit, ParentElement as _, Render, RenderImage, SharedString, Styled as _,
    StyledImage as _, TestSupportExt as _, UniformListScrollHandle, WeakEntity, Window, div, img, rems, uniform_list,
};
use mezzotint_core::edits::Edit;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::thumbs::Size;
use mezzotint_core::trash::{FLOOR_MS, KEEP_DAYS, TrashList, TrashPick};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// Decoded thumbnails kept (each up to about 1 MB): more than a tall screen of rows.
const THUMBS_KEPT: usize = 64;
pub const KEPT_FOR: &str = "Things you set aside are removed for good after 30 days.";

/// (gallery folder, picture file)
type Item = (String, String);
/// A row's id, thumbnail, title, line under it, Restore and Delete now….
type RowParts = (SharedString, AnyElement, String, String, Button, Button);

/// A Trash entry a tick is held by: a gallery's folder, or a picture (its gallery's folder and its file).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Entry {
    Gallery(String),
    Picture(String, String),
}

/// Entry `i` of `list`: its galleries, then its pictures (the rows' order, headings left out).
fn entry(list: &TrashList, i: usize) -> Entry {
    if let Some(g) = list.galleries.get(i) {
        Entry::Gallery(g.dir.clone())
    } else {
        let p = &list.pictures[i - list.galleries.len()];
        Entry::Picture(p.gallery.clone(), p.file.clone())
    }
}

/// "Removed in 12 days": when the purge takes something set aside at `at_ms` (unrecorded, or set aside under a clock
/// before 2020: it starts counting now).
#[must_use]
pub fn removed_in(at_ms: Option<u64>, now_ms: u64) -> String {
    let end = at_ms
        .filter(|&t| t > FLOOR_MS)
        .unwrap_or(now_ms)
        .saturating_add(KEEP_DAYS * DAY_MS);
    match end.saturating_sub(now_ms).div_ceil(DAY_MS) {
        0 => "Removed soon".into(),
        1 => "Removed in 1 day".into(),
        n => format!("Removed in {n} days"),
    }
}

/// One row of the list: a section heading, or the i-th gallery or picture.
#[derive(Clone, Copy)]
enum Row {
    Heading(&'static str),
    Gallery(usize),
    Picture(usize),
}

pub struct TrashView {
    lib: Arc<OpenLibrary>,
    /// None until the first read.
    pub list: Option<TrashList>,
    /// Live galleries' titles, for the picture rows (with a key the folder name is only an id).
    titles: HashMap<String, String>,
    /// Saved thumbnails read so far, the most recently shown `THUMBS_KEPT`; `None` for a picture that has none. The
    /// rest leave, so a long trash never fills the GPU atlas.
    thumbs: Lru<Item, Option<Arc<RenderImage>>>,
    /// Let go from `thumbs`, dropped from the atlas on the next frame: one may still be painted in this one.
    evicted: Vec<Arc<RenderImage>>,
    in_flight: HashSet<Item>,
    pub scroll: UniformListScrollHandle,
    /// Bumped by each read, so an older read's answer is dropped.
    generation: u64,
    now_ms: u64,
    /// The ticked entries; kept to what the list holds at each read.
    pub picked: Selection<Entry>,
    /// The screen's keyboard: Select all and Esc.
    pub focus: FocusHandle,
}

impl EventEmitter<EditRequest> for TrashView {}

impl TrashView {
    pub fn new(lib: Arc<OpenLibrary>, cx: &mut Context<Self>) -> Self {
        let mut view = TrashView {
            lib,
            list: None,
            titles: HashMap::new(),
            thumbs: Lru::new(THUMBS_KEPT),
            evicted: Vec::new(),
            in_flight: HashSet::new(),
            scroll: UniformListScrollHandle::new(),
            generation: 0,
            now_ms: crate::undo::now_ms(),
            picked: Selection::new(),
            focus: cx.focus_handle(),
        };
        view.refresh(cx);
        view
    }

    /// Reads the trash again, off the UI thread.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let lib = self.lib.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let read = cx
                .background_spawn(async move {
                    let titles: HashMap<String, String> = lib.galleries().map_or_else(
                        |_| HashMap::new(),
                        |l| l.into_iter().map(|g| (g.name, g.title)).collect(),
                    );
                    (lib.trash(), titles)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.generation != generation {
                    return;
                }
                let (list, titles) = read;
                v.now_ms = crate::undo::now_ms();
                let list = list.unwrap_or_default();
                // what went (restored, deleted, purged) is no longer ticked
                let listed: HashSet<Entry> = (0..list.galleries.len() + list.pictures.len())
                    .map(|i| entry(&list, i))
                    .collect();
                v.picked.retain(|e| listed.contains(e));
                v.list = Some(list);
                v.titles = titles;
                cx.notify();
            });
        })
        .detach();
    }

    /// Images to drop from the atlas when the screen goes.
    pub fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        let mut all = std::mem::take(&mut self.evicted);
        all.extend(self.thumbs.drain().into_iter().flatten());
        all
    }

    /// Decoded thumbnails held now, kept and waiting to leave the atlas (for tests: bounded however long the list).
    #[must_use]
    pub fn images_held(&self) -> usize {
        self.thumbs.len() + self.evicted.len()
    }

    fn rows(&self) -> Vec<Row> {
        let Some(list) = &self.list else { return Vec::new() };
        let mut rows = Vec::new();
        if !list.galleries.is_empty() {
            rows.push(Row::Heading("Galleries"));
            rows.extend((0..list.galleries.len()).map(Row::Gallery));
        }
        if !list.pictures.is_empty() {
            rows.push(Row::Heading("Pictures"));
            rows.extend((0..list.pictures.len()).map(Row::Picture));
        }
        rows
    }

    /// How many entries are listed.
    fn entries(&self) -> usize {
        self.list.as_ref().map_or(0, |l| l.galleries.len() + l.pictures.len())
    }

    /// A click on entry `at`'s tick box: it flips, or with Shift the run from the last one clicked is ticked.
    pub fn tick(&mut self, at: usize, shift: bool, cx: &mut Context<Self>) {
        let Some(list) = &self.list else { return };
        let mods = Mods { shift, toggle: true };
        self.picked.click(at, mods, self.entries(), |i| entry(list, i));
        cx.notify();
    }

    /// Ticks everything listed, or nothing when everything was.
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let Some(list) = &self.list else { return };
        self.picked.all(self.entries(), |i| entry(list, i));
        cx.notify();
    }

    pub fn clear_picks(&mut self, cx: &mut Context<Self>) {
        self.picked.clear();
        cx.notify();
    }

    /// The ticked entries, in the list's order.
    #[must_use]
    pub fn pick(&self) -> TrashPick {
        let Some(list) = &self.list else {
            return TrashPick::default();
        };
        let has = |e: Entry| self.picked.contains(&e);
        TrashPick {
            galleries: list
                .galleries
                .iter()
                .filter(|g| has(Entry::Gallery(g.dir.clone())))
                .map(|g| g.dir.clone())
                .collect(),
            pictures: list
                .pictures
                .iter()
                .filter(|p| has(Entry::Picture(p.gallery.clone(), p.file.clone())))
                .map(|p| (p.gallery.clone(), p.file.clone()))
                .collect(),
        }
    }

    /// Restores everything listed, as one edit (so one undo).
    pub fn restore_all(&mut self, cx: &mut Context<Self>) {
        let Some(list) = &self.list else { return };
        restore(list.pick_all(), cx);
    }

    /// Restores the ticked entries, as one edit.
    pub fn restore_picked(&mut self, cx: &mut Context<Self>) {
        restore(self.pick(), cx);
    }

    /// The toolbar's Restore all and Empty the Trash…, while nothing is ticked.
    fn own_actions(any: bool, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let restore_all = crate::showme::anchor(
            "trash-restore-all",
            Button::new("trash-restore-all")
                .icon(IconName::Undo)
                .label("Restore all")
                .outline()
                .disabled(!any)
                .on_click(cx.listener(|v, _, _, cx| v.restore_all(cx))),
        )
        .into_any_element();
        let empty_id = "trash-empty".into();
        crate::qa::note(&empty_id, crate::qa::Kind::Button, Some("trash.empty"));
        let empty = Button::new(empty_id)
            .label("Empty the Trash…")
            .outline()
            .disabled(!any)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::EmptyTrash), cx))
            .into_any_element();
        [restore_all, empty]
    }

    /// The picking bar: Select all, Restore, Delete now… and Done, each its registry row.
    fn bulk_bar(cx: &mut Context<Self>) -> AnyElement {
        chrome::bulk_bar([
            chrome::action_button("trash-select-all", "trash.select_all")
                .label("Select all")
                .on_click(cx.listener(|v, _, _, cx| v.select_all(cx)))
                .into_any_element(),
            chrome::action_button("trash-restore-picked", "trash.restore_picked")
                .label("Restore")
                .on_click(cx.listener(|v, _, _, cx| v.restore_picked(cx)))
                .into_any_element(),
            chrome::action_button("trash-delete-picked", "trash.delete_picked")
                .label("Delete now…")
                .on_click(|_, window, cx| window.dispatch_action(Box::new(DeletePicked), cx))
                .into_any_element(),
            chrome::action_button("trash-clear-picks", "trash.clear_picks")
                .label("Done")
                .outline()
                .on_click(cx.listener(|v, _, _, cx| v.clear_picks(cx)))
                .into_any_element(),
        ])
    }

    /// The saved thumbnails of the rows in view, read off the UI thread; never made from a set-aside file (the
    /// library makes a missing one only from the live picture, which isn't there).
    fn want_thumbs(&mut self, items: Vec<Item>, cx: &mut Context<Self>) {
        let lib = self.lib.clone();
        for item in items {
            // a row in view keeps its thumbnail: marked just used
            if self.thumbs.get(&item).is_some() || !self.in_flight.insert(item.clone()) {
                continue;
            }
            let (lib, generation) = (lib.clone(), self.generation);
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let key = item.clone();
                let image = cx
                    .background_spawn(async move {
                        let bytes = lib.thumbnail(&key.0, &key.1, Size::Normal).ok()?;
                        let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::WebP).ok()?;
                        let mut img = img.into_rgba8();
                        crate::face_blur::apply(&lib, &key.0, &key.1, &mut img);
                        Some(crate::thumbs::render_image(img))
                    })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    v.in_flight.remove(&item);
                    if v.generation >= generation {
                        let out = v.thumbs.insert(item, image);
                        v.evicted.extend(out.into_iter().flatten());
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// A row's tick box (`trash-tick-<entry>`), named for a screen reader by what it ticks.
    fn tick_box(&self, trash: &TrashList, row: Row, title: &str, cx: &Context<Self>) -> Checkbox {
        let (at, picture) = match row {
            Row::Picture(i) => (trash.galleries.len() + i, true),
            Row::Gallery(i) => (i, false),
            Row::Heading(_) => (0, false),
        };
        let id = ElementId::from(("trash-tick", at));
        crate::qa::note(&id, crate::qa::Kind::Toggle, None);
        let name = if picture {
            format!("Select a picture from {title}")
        } else {
            format!("Select {title}")
        };
        let this = cx.entity().downgrade();
        Checkbox::new(id)
            .checked(self.picked.contains(&entry(trash, at)))
            .accessibility_label(name)
            .on_click(move |_, window, cx| {
                let shift = window.modifiers().shift;
                let _ = this.update(cx, |v, cx| v.tick(at, shift, cx));
            })
    }

    /// `first` and `last`: its place in its section, so the rows read as one boxed list.
    #[allow(clippy::too_many_lines)] // one row's layout, read left to right
    fn row(&self, row: Row, (first, last): (bool, bool), cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let Some(trash) = &self.list else {
            return div().into_any_element();
        };
        let restore = |i: usize, edit: Edit| {
            chrome::row_action(("trash-restore", i), "Restore")
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(EditRequest(edit.clone()))))
        };
        let thumb_size = rems(2.5);
        let (id, media, title, meta, button, delete): RowParts = match row {
            Row::Heading(text) => {
                return div()
                    .size_full()
                    .flex()
                    .items_end()
                    .pb_1()
                    .child(chrome::section_title(text))
                    .into_any_element();
            }
            Row::Gallery(i) => {
                let g = &trash.galleries[i];
                let count = match g.count {
                    1 => "1 picture".to_string(),
                    n => format!("{n} pictures"),
                };
                (
                    format!("trash-gallery-{i}").into(),
                    Icon::new(IconName::Images).size(rems(1.5)).into_any_element(),
                    g.title.clone(),
                    format!("{count} · {}", removed_in(Some(g.at_ms), self.now_ms)),
                    restore(i, Edit::RestoreGalleries(vec![g.dir.clone()])),
                    delete_button(i, vec![g.dir.clone()], Vec::new()),
                )
            }
            Row::Picture(i) => {
                let p = &trash.pictures[i];
                let item = (p.gallery.clone(), p.file.clone());
                let media = match self.thumbs.peek(&item) {
                    Some(Some(image)) => img(image.clone())
                        .size(thumb_size)
                        .rounded(theme.radius)
                        .object_fit(ObjectFit::Cover)
                        .into_any_element(),
                    _ => Icon::new(IconName::Image).size(rems(1.5)).into_any_element(),
                };
                let title = self
                    .titles
                    .get(&p.gallery)
                    .cloned()
                    .unwrap_or_else(|| p.gallery.clone());
                (
                    format!("trash-picture-{i}").into(),
                    media,
                    title,
                    removed_in(p.at_ms, self.now_ms),
                    restore(trash.galleries.len() + i, Edit::Restore(vec![item.clone()])),
                    delete_button(trash.galleries.len() + i, Vec::new(), vec![item]),
                )
            }
        };
        let radius = theme.radius_lg;
        chrome::list_row(id, cx)
            .size_full()
            .bg(theme.secondary)
            .border_x_1()
            .border_b_1()
            .border_color(theme.border)
            .when(first, |d| d.border_t_1().rounded_t(radius))
            .when(last, |d| d.rounded_b(radius))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_w_0()
                    .child(self.tick_box(trash, row, &title, cx))
                    .child(
                        div()
                            .size(thumb_size)
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(theme.muted_foreground)
                            .child(media),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().truncate().child(chrome::text(title)))
                            .child(chrome::meta(meta, cx)),
                    ),
            )
            .child(div().flex().flex_shrink_0().gap_2().child(delete).child(button))
            .test_support()
            .into_any_element()
    }
}

/// Restores `pick` as one edit (so one undo): its galleries, then its pictures.
fn restore(pick: TrashPick, cx: &mut Context<TrashView>) {
    let galleries = Edit::RestoreGalleries(pick.galleries);
    let pictures = Edit::Restore(pick.pictures);
    let mut parts: Vec<Edit> = [galleries, pictures].into_iter().filter(|e| !e.is_empty()).collect();
    let edit = match parts.len() {
        0 => return,
        1 => parts.remove(0),
        _ => Edit::Batch(parts),
    };
    cx.emit(EditRequest(edit));
}

/// The toast after Delete now: what went, and what couldn't (an entry holding a link, a failing disk).
#[must_use]
pub fn deleted_text(done: &Result<mezzotint_core::trash::PurgeReport, String>) -> String {
    let report = match done {
        Ok(r) => r,
        Err(e) => return format!("Couldn't delete: {e}"),
    };
    let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let gone = match (report.galleries, report.pictures) {
        (0, 0) => "Nothing deleted".to_string(),
        (g, 0) => format!("Deleted {} for good", count(g, "gallery", "galleries")),
        (0, p) => format!("Deleted {} for good", count(p, "picture", "pictures")),
        (g, p) => format!(
            "Deleted {} and {} for good",
            count(g, "gallery", "galleries"),
            count(p, "picture", "pictures")
        ),
    };
    match report.skipped {
        0 => gone,
        n => format!("{gone}; {n} couldn't be deleted"),
    }
}

/// The confirmation's title for `pick`: "Delete 1 gallery and 3 pictures for good?".
#[must_use]
pub fn delete_now_title(pick: &TrashPick) -> String {
    let count = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let what = match (pick.galleries.len(), pick.pictures.len()) {
        (g, 0) => count(g, "gallery", "galleries"),
        (0, p) => count(p, "picture", "pictures"),
        (g, p) => format!(
            "{} and {}",
            count(g, "gallery", "galleries"),
            count(p, "picture", "pictures")
        ),
    };
    format!("Delete {what} for good?")
}

/// Delete now… and Empty the Trash… asking first (ADR 0029): Cancel (Esc, a click outside) or Delete. The keyboard
/// starts on the dialog, not on Delete, so Enter alone never deletes.
pub fn delete_now_dialog<V: 'static>(
    pick: &TrashPick,
    focus: &FocusHandle,
    answer: impl Fn(&mut V, bool, &mut Context<V>) + Clone + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let (out, key, no, yes) = (answer.clone(), answer.clone(), answer.clone(), answer);
    let body = if pick.galleries.len() + pick.pictures.len() == 1 {
        "It goes from the disk now instead of after 30 days. This can't be undone."
    } else {
        "They go from the disk now instead of after 30 days. This can't be undone."
    };
    div()
        .id("delete-now-backdrop")
        .absolute()
        .size_full()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |v, _, _, cx| {
                cx.stop_propagation();
                out(v, false, cx);
            }),
        )
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .child(
            div()
                .id("delete-now-dialog")
                .track_focus(focus)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(cx.listener(move |v, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        key(v, false, cx);
                    }
                }))
                .w(rems(26.))
                .max_w_full()
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .text_color(theme.popover_foreground)
                .shadow_lg()
                .child(chrome::section_title(delete_now_title(pick)))
                .child(chrome::text(body))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            chrome::button("delete-now-cancel", crate::qa::Kind::Button)
                                .label("Cancel")
                                .outline()
                                .on_click(cx.listener(move |v, _, _, cx| no(v, false, cx))),
                        )
                        .child(
                            chrome::button("delete-now-confirm", crate::qa::Kind::Button)
                                .label("Delete")
                                .danger()
                                .on_click(cx.listener(move |v, _, _, cx| yes(v, true, cx))),
                        ),
                )
                .test_support(),
        )
        .into_any_element()
}

impl Render for TrashView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows();
        let any = !rows.is_empty();
        let picked = self.picked.len();
        let toolbar = if picked > 0 {
            chrome::picking_toolbar(picked, [Self::bulk_bar(cx)], cx)
        } else {
            chrome::toolbar("Trash", None, Self::own_actions(any, cx), cx)
        };
        let pad = look::current(cx).metrics().row_pad_y;
        let body = match &self.list {
            None => crate::screens::message("Loading the Trash…"),
            Some(_) if !any => div()
                .id("empty-trash")
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(chrome::empty_state(
                    IconName::Trash,
                    "Nothing set aside.",
                    "Galleries and pictures you set aside, from a grid, the viewer or Duplicates, wait here. Restore \
                     them within 30 days: after that they're deleted for good.",
                    Some(chrome::help_link("trash", "trash-and-undo")),
                ))
                .test_support()
                .into_any_element(),
            Some(_) => {
                let rows = Arc::new(rows);
                let count = rows.len();
                // a row's height: the thumbnail and its padding
                let height = rems(2.5).to_pixels(window.rem_size()) + pad * 2.;
                uniform_list(
                    "trash-list",
                    count,
                    cx.processor(move |v, range: Range<usize>, window, cx| {
                        for image in v.evicted.drain(..) {
                            // the atlas only forgets the image; there is nothing to recover from
                            let _ = window.drop_image(image);
                        }
                        let wanted: Vec<Item> = rows[range.clone()]
                            .iter()
                            .filter_map(|r| match r {
                                Row::Picture(i) => v
                                    .list
                                    .as_ref()
                                    .map(|l| (l.pictures[*i].gallery.clone(), l.pictures[*i].file.clone())),
                                _ => None,
                            })
                            .collect();
                        v.want_thumbs(wanted, cx);
                        range
                            .map(|i| {
                                div()
                                    .h(height)
                                    .px_4()
                                    .child(v.row(rows[i], edges(&rows, i), cx))
                                    .into_any_element()
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .py_2()
                .into_any_element()
            }
        };
        div()
            .id("trash-screen")
            .key_context(actions::TRASH)
            .track_focus(&self.focus)
            .when(any, |d| {
                d.on_action(cx.listener(|v, _: &SelectAllTrash, _, cx| v.select_all(cx)))
            })
            // only with something ticked, so Esc goes on to its usual use otherwise and the palette offers these
            // only then
            .when(picked > 0, |d| {
                d.on_action(cx.listener(|v, _: &ClearTrashPicks, _, cx| v.clear_picks(cx)))
                    .on_action(cx.listener(|v, _: &RestorePicked, _, cx| v.restore_picked(cx)))
                    .on_action(cx.listener(|v, _: &DeletePicked, window, cx| {
                        // the app's Delete now… path: it asks first, and deletes with no undo (ADR 0029)
                        window.dispatch_action(Box::new(DeleteNow { pick: v.pick() }), cx);
                    }))
            })
            .size_full()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(div().px_4().pt_3().child(chrome::meta(KEPT_FOR, cx)))
            .child(body)
    }
}

/// A row's **Delete now…** (`trash.delete_now`, button `i`) for its entry: the app asks before anything goes.
fn delete_button(i: usize, galleries: Vec<String>, pictures: Vec<Item>) -> Button {
    let id = ("trash-delete", i).into();
    crate::qa::note(&id, crate::qa::Kind::Button, Some("trash.delete_now"));
    let pick = TrashPick { galleries, pictures };
    // noted above with its registry row, so the row-action treatment by hand (`chrome::row_action` notes no action)
    Button::new(id)
        .label("Delete now…")
        .small()
        .outline()
        .on_click(move |_, window, cx| {
            window.dispatch_action(Box::new(crate::actions::DeleteNow { pick: pick.clone() }), cx);
        })
}

/// Whether row `i` opens and closes its section.
fn edges(rows: &[Row], i: usize) -> (bool, bool) {
    let heading = |j: Option<&Row>| j.is_none_or(|r| matches!(r, Row::Heading(_)));
    (
        heading(i.checked_sub(1).and_then(|j| rows.get(j))),
        heading(rows.get(i + 1)),
    )
}

#[cfg(test)]
mod tests {
    use super::{DAY_MS, FLOOR_MS, TrashPick, delete_now_title, deleted_text, removed_in};
    use mezzotint_core::trash::PurgeReport;

    #[test]
    fn deleted_text_table() {
        let r = |galleries, pictures, skipped| {
            Ok(PurgeReport {
                galleries,
                pictures,
                skipped,
                recorded: 0,
            })
        };
        assert_eq!(deleted_text(&r(1, 0, 0)), "Deleted 1 gallery for good");
        assert_eq!(deleted_text(&r(0, 2, 0)), "Deleted 2 pictures for good");
        assert_eq!(deleted_text(&r(2, 1, 0)), "Deleted 2 galleries and 1 picture for good");
        assert_eq!(
            deleted_text(&r(0, 1, 1)),
            "Deleted 1 picture for good; 1 couldn't be deleted"
        );
        assert_eq!(deleted_text(&r(0, 0, 0)), "Nothing deleted");
        assert_eq!(
            deleted_text(&Err("the disk is full".into())),
            "Couldn't delete: the disk is full"
        );
    }

    #[test]
    fn delete_now_title_table() {
        let pick = |g: usize, p: usize| TrashPick {
            galleries: vec![String::new(); g],
            pictures: vec![(String::new(), String::new()); p],
        };
        assert_eq!(delete_now_title(&pick(1, 0)), "Delete 1 gallery for good?");
        assert_eq!(delete_now_title(&pick(0, 1)), "Delete 1 picture for good?");
        assert_eq!(delete_now_title(&pick(0, 3)), "Delete 3 pictures for good?");
        assert_eq!(
            delete_now_title(&pick(2, 1)),
            "Delete 2 galleries and 1 picture for good?"
        );
    }

    #[test]
    fn removed_in_table() {
        let now = 1_800_000_000_000;
        assert_eq!(removed_in(Some(now), now), "Removed in 30 days");
        assert_eq!(removed_in(None, now), "Removed in 30 days", "unrecorded starts now");
        assert_eq!(
            removed_in(Some(FLOOR_MS), now),
            "Removed in 30 days",
            "a wrong clock starts now"
        );
        assert_eq!(removed_in(Some(now - DAY_MS), now), "Removed in 29 days");
        assert_eq!(removed_in(Some(now - 29 * DAY_MS - 1), now), "Removed in 1 day");
        assert_eq!(removed_in(Some(now - 31 * DAY_MS), now), "Removed soon");
    }
}
