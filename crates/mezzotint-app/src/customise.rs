//! Shape of the app to taste (ADR 0021): which action buttons sit on each toolbar and which wait in its More menu,
//! the sidebar's rows (order, hidden, collapsed, width) and the screen Mezzotint opens on. The tables are pure; the
//! saved lists live in `prefs.json` (`toolbars`, `sidebar`, `startScreen`, `lastScreen`), and ids this version
//! doesn't know are ignored when drawn and kept when saved.

use crate::actions::GALLERIES_MORE;
use crate::app::MezzotintApp;
use crate::chrome::{boxed_list, list_row, meta};
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, FontWeight, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, Window, div, rems,
};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// The three toolbars with buttons the owner chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Galleries,
    Pictures,
    Viewer,
}

impl Place {
    pub const ALL: [Place; 3] = [Place::Galleries, Place::Pictures, Place::Viewer];

    /// Its heading in Settings.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Place::Galleries => "Galleries",
            Place::Pictures => "A gallery",
            Place::Viewer => "The viewer",
        }
    }

    /// Its key in `prefs.json` and in test ids.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Place::Galleries => "galleries",
            Place::Pictures => "pictures",
            Place::Viewer => "viewer",
        }
    }
}

/// Today's buttons, in today's order. A new action joins `candidates` and More, never these.
#[must_use]
pub fn defaults(p: Place) -> &'static [&'static str] {
    match p {
        Place::Galleries => &["galleries.select"],
        Place::Pictures => &[],
        // Play lives in the slideshow button's popover with the speed and loop, so the bar stays calm; an owner can
        // still put it back on the bar
        Place::Viewer => &["viewer.star", "viewer.details", "viewer.fullscreen"],
    }
}

/// Registry ids with an icon that run on their own in that place: what may sit on its bar.
#[must_use]
pub fn candidates(p: Place) -> Vec<&'static str> {
    match p {
        Place::Galleries => vec!["galleries.select", "galleries.play_all", "galleries.show_pictures"],
        Place::Pictures => vec![
            "pictures.select",
            "pictures.starred_only",
            "gallery.edit_note",
            "gallery.export",
            "gallery.make_collages",
            "gallery.auto_cover",
            "gallery.reset_order",
            "gallery.blur_faces",
            "gallery.unblur_faces",
            "gallery.star",
            "gallery.unstar",
            "pictures.go_through",
        ],
        Place::Viewer => vec![
            "viewer.star",
            "viewer.play_pause",
            "viewer.details",
            "viewer.fullscreen",
            "viewer.toggle_loop",
            "viewer.toggle_shuffle",
            "viewer.open_source",
            "viewer.set_aside",
            "viewer.like_this",
            "viewer.tag",
            "viewer.set_cover",
            "viewer.copy",
            "viewer.rotate_cw",
            "viewer.rotate_ccw",
            "viewer.flip",
            "viewer.next_mode",
            "viewer.anim_toggle",
            "viewer.anim_prev",
            "viewer.anim_next",
        ],
    }
}

/// The most buttons a bar takes: what fits at 1024 px with Larger text beside the fixed controls (the fit tests
/// hold it).
#[must_use]
pub fn max_buttons(p: Place) -> usize {
    match p {
        Place::Galleries => 3,
        // the search, Filter, Save, Slideshow, the sort, View and More fill it at 1024 px with Larger text
        Place::Pictures => 0,
        Place::Viewer => 6,
    }
}

/// The bar: the saved list kept to candidates (unknown ids and repeats dropped) and capped at `max_buttons`, or the
/// defaults when nothing is saved.
#[must_use]
pub fn toolbar(p: Place, saved: Option<&[String]>) -> Vec<&'static str> {
    let Some(saved) = saved else {
        return defaults(p).to_vec();
    };
    let all = candidates(p);
    let mut out: Vec<&'static str> = Vec::new();
    for id in saved {
        if let Some(c) = all.iter().find(|c| **c == id)
            && !out.contains(c)
            && out.len() < max_buttons(p)
        {
            out.push(c);
        }
    }
    out
}

/// What isn't on the bar goes in its More menu, in the registry's order (Galleries keeps `GALLERIES_MORE`'s, with
/// the colour rows and Import, which have no button).
#[must_use]
pub fn more(p: Place, on_bar: &[&str]) -> Vec<&'static str> {
    let pool: Vec<&'static str> = match p {
        Place::Galleries => ["galleries.select"]
            .into_iter()
            .chain(GALLERIES_MORE.iter().copied())
            .collect(),
        _ => candidates(p),
    };
    pool.into_iter().filter(|id| !on_bar.contains(id)).collect()
}

/// The saved toolbars, one list per place (none: the defaults).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Toolbars {
    pub galleries: Option<Vec<String>>,
    pub pictures: Option<Vec<String>>,
    pub viewer: Option<Vec<String>>,
}

impl Toolbars {
    #[must_use]
    pub fn saved(&self, p: Place) -> Option<&[String]> {
        match p {
            Place::Galleries => self.galleries.as_deref(),
            Place::Pictures => self.pictures.as_deref(),
            Place::Viewer => self.viewer.as_deref(),
        }
    }

    pub fn set(&mut self, p: Place, list: Option<Vec<String>>) {
        match p {
            Place::Galleries => self.galleries = list,
            Place::Pictures => self.pictures = list,
            Place::Viewer => self.viewer = list,
        }
    }

    /// The bar for `p` now.
    #[must_use]
    pub fn bar(&self, p: Place) -> Vec<&'static str> {
        toolbar(p, self.saved(p))
    }
}

impl Global for Toolbars {}

/// The toolbars in force (what the views draw): the global, or the defaults when nothing set one.
pub fn current(cx: &App) -> Toolbars {
    cx.try_global::<Toolbars>().cloned().unwrap_or_default()
}

/// The sidebar's width range in rem, and its default (today's 14.5 rem, about 203 px).
pub const SIDEBAR_REM: RangeInclusive<f32> = 11.0..=22.0;
pub const SIDEBAR_DEFAULT_REM: f32 = 14.5;
/// The room the main area keeps beside the sidebar, in rem: what the fullest toolbars take (`max_buttons`, measured at
/// 1024 px with Larger text beside the default sidebar).
pub const MAIN_MIN_REM: f32 = 45.75;

/// The sidebar's width as drawn in a window `window_rem` wide: the saved width, but never so wide the toolbars lose
/// their room (and never under the narrowest). The saved width is kept for a wider window.
#[must_use]
pub fn drawn_width(saved: f32, window_rem: f32) -> f32 {
    saved.min((window_rem - MAIN_MIN_REM).max(*SIDEBAR_REM.start()))
}

/// The rows and sections the owner may move, hide and fold, in their default order. Galleries, Help, Settings and
/// Privacy are always there, and so are the chips that say hidden galleries are shown and Safe mode is on (ADR 0019):
/// a privacy state is never out of sight.
pub const SECTIONS: &[&str] = &[
    // Home (M46): what to look at next, under Galleries
    "nav.home",
    // New pictures (M47)
    "nav.new",
    "nav.starred",
    // Library overview (2026-12-12): Statistics, out of Settings
    "nav.overview",
    "nav.downloads",
    // its own screen since the review of 2026-12-11 (L1): a section of Downloads before
    "nav.sites",
    "nav.import",
    "nav.duplicates",
    "nav.trash",
    // Automate (review 2026-12-11 N1): whole screens that had no home but Galleries' … menu
    "nav.rules",
    "nav.plugins",
    // "searches" (Saved searches) was here until they became smart folders: a saved order or hidden list naming it
    // is read as not naming it
    "collections",
    "smart",
];

/// `sidebar` in `prefs.json`.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SidebarPrefs {
    pub width_rem: f32,
    pub order: Vec<String>,
    pub hidden: Vec<String>,
    pub collapsed: Vec<String>,
    /// Folded away whole (`app.toggle_sidebar`): the main area takes the window's width, everywhere but the viewer.
    pub folded: bool,
    /// A sidebar that grows with use (M46, ADR 0040): `None` (every library made before M46) shows every row; a new
    /// empty library starts with `Some([])`, showing `ALWAYS`, and a row joins once there is something on its screen
    /// or its screen was visited. A row that grew stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grown: Option<Vec<String>>,
}

impl Default for SidebarPrefs {
    fn default() -> Self {
        SidebarPrefs {
            width_rem: SIDEBAR_DEFAULT_REM,
            order: Vec::new(),
            hidden: Vec::new(),
            collapsed: Vec::new(),
            folded: false,
            grown: None,
        }
    }
}

impl SidebarPrefs {
    /// The width kept inside `SIDEBAR_REM`; a number that isn't one is the default.
    #[must_use]
    pub fn clamped(mut self) -> Self {
        self.width_rem = if self.width_rem.is_finite() {
            self.width_rem.clamp(*SIDEBAR_REM.start(), *SIDEBAR_REM.end())
        } else {
            SIDEBAR_DEFAULT_REM
        };
        self
    }

    /// Whether `id` is folded.
    #[must_use]
    pub fn is_collapsed(&self, id: &str) -> bool {
        self.collapsed.iter().any(|c| c == id)
    }

    /// Whether `id` shows: not hidden by the owner, and (in a sidebar that grows) always there or grown.
    #[must_use]
    pub fn shows(&self, id: &str) -> bool {
        !self.hidden.iter().any(|h| h == id) && self.is_grown(id)
    }

    /// Whether `id` has its place in a sidebar that grows: always, when it doesn't grow (`None`), for `ALWAYS`'s rows
    /// and for those that grew.
    #[must_use]
    pub fn is_grown(&self, id: &str) -> bool {
        self.grown
            .as_ref()
            .is_none_or(|g| ALWAYS.contains(&id) || g.iter().any(|r| r == id))
    }

    /// `id` grows into the sidebar; true when that changed anything (a sidebar that doesn't grow never changes).
    pub fn grow(&mut self, id: &str) -> bool {
        match &mut self.grown {
            Some(g) if !ALWAYS.contains(&id) && !g.iter().any(|r| r == id) => {
                g.push(id.to_string());
                true
            }
            _ => false,
        }
    }
}

/// The rows a sidebar that grows always shows (decision 8 of M46): Home, Starred, Downloads, Import (the welcome and
/// the empty Galleries name it), Collections and Smart folders. Galleries and the foot aren't `SECTIONS`: always there.
pub const ALWAYS: &[&str] = &[
    "nav.home",
    "nav.starred",
    "nav.downloads",
    "nav.import",
    "collections",
    "smart",
];

/// The sidebar row a Show me anchor stands on (`nav-trash` is `nav.trash`), for a ring or a tour step that draws a row
/// not grown yet.
#[must_use]
pub fn row_of_anchor(anchor: &str) -> Option<&'static str> {
    let rest = anchor.strip_prefix("nav-")?;
    SECTIONS
        .iter()
        .copied()
        .find(|id| id.strip_prefix("nav.") == Some(rest))
}

/// `SECTIONS` in the saved order, hidden ones out; one the save doesn't name goes in after the row it follows by
/// default (`all_sections`).
#[must_use]
pub fn sections(s: &SidebarPrefs) -> Vec<&'static str> {
    all_sections(s).into_iter().filter(|id| s.shows(id)).collect()
}

/// The small label a sidebar row is grouped under: Library (Galleries, Home, New pictures, Starred, Overview), Get (Downloads, Sites, Import), Tidy
/// (Duplicates, Trash), Automate (Rules, Plugins). The lists below them have headings of their own.
#[must_use]
pub fn group_of(id: &str) -> Option<&'static str> {
    match id {
        "nav.home" | "nav.new" | "nav.starred" | "nav.overview" => Some("Library"),
        "nav.downloads" | "nav.sites" | "nav.import" => Some("Get"),
        "nav.duplicates" | "nav.trash" => Some("Tidy"),
        "nav.rules" | "nav.plugins" => Some("Automate"),
        _ => None,
    }
}

/// For the shown sections in order, the group label drawn above each (Library's goes above Galleries, always first).
/// `None` when the owner's order splits a group, puts a row below a list, or puts another group's row above Starred:
/// then no labels at all, rather than labels that name the wrong rows.
#[must_use]
pub fn group_labels(shown: &[&str]) -> Option<Vec<Option<&'static str>>> {
    let mut seen = vec!["Library"];
    let mut lists = false;
    let mut out = Vec::with_capacity(shown.len());
    for id in shown {
        let Some(group) = group_of(id) else {
            lists = true;
            out.push(None);
            continue;
        };
        if lists {
            return None;
        }
        if seen.last() == Some(&group) {
            out.push(None);
        } else if seen.contains(&group) {
            return None;
        } else {
            seen.push(group);
            out.push(Some(group));
        }
    }
    Some(out)
}

/// `SECTIONS` this build draws: Plugins only with the plugin host.
fn known_sections() -> impl Iterator<Item = &'static &'static str> {
    SECTIONS
        .iter()
        .filter(|id| cfg!(feature = "plugins") || **id != "nav.plugins")
}

/// Every section in the saved order, hidden ones included (Settings lists them all).
#[must_use]
pub fn all_sections(s: &SidebarPrefs) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for id in &s.order {
        if let Some(known) = known_sections().find(|k| **k == id)
            && !out.contains(known)
        {
            out.push(known);
        }
    }
    // one the save doesn't name (a row added since, as Import was) goes in after the row it follows by default, so
    // a saved order keeps its groups; one with no such row goes first
    for (i, known) in SECTIONS.iter().enumerate() {
        if out.contains(known) || !known_sections().any(|k| k == known) {
            continue;
        }
        let at = SECTIONS[..i]
            .iter()
            .rev()
            .find_map(|before| out.iter().position(|o| o == before))
            .map_or(0, |p| p + 1);
        out.insert(at, known);
    }
    out
}

/// Where Mezzotint opens: top-level screens only, so a gallery's folder name is never saved.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StartScreen {
    #[default]
    Galleries,
    /// Home (M46): opens Galleries instead while the library has no galleries.
    Home,
    Starred,
    Downloads,
    Collection {
        id: String,
    },
    Smart {
        id: String,
    },
    Last,
}

/// Where to open: a collection or smart folder that's gone, or Last with nothing saved, is Galleries.
#[must_use]
pub fn start(s: &StartScreen, last: Option<&StartScreen>, exists: impl Fn(&StartScreen) -> bool) -> StartScreen {
    let target = match s {
        StartScreen::Last => match last {
            Some(StartScreen::Last) | None => return StartScreen::Galleries,
            Some(l) => l,
        },
        s => s,
    };
    match target {
        StartScreen::Collection { .. } | StartScreen::Smart { .. } if !exists(target) => StartScreen::Galleries,
        t => t.clone(),
    }
}

/// A sidebar section's heading: a chevron that folds it (`section-<id>-toggle`), its title, and `extra` (a plus) on the
/// right.
pub fn heading(
    id: &'static str,
    title: &'static str,
    collapsed: bool,
    extra: Option<AnyElement>,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let label = format!("{} {title}", if collapsed { "Expand" } else { "Collapse" });
    // a group label like the sidebar's others (`chrome::sidebar_group`), on the same leading edge: what it does sits
    // at the trailing end, the add button then the fold
    div()
        .flex()
        .items_center()
        .gap_0p5()
        .pl_2()
        .pr_1()
        .text_size(rems(0.75))
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().muted_foreground)
        .child(div().flex_1().min_w_0().truncate().child(crate::chrome::text(title)))
        .children(extra)
        .child(
            crate::chrome::button(
                SharedString::from(format!("section-{id}-toggle")),
                crate::qa::Kind::Toggle,
            )
            .icon(if collapsed {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            })
            .ghost()
            .xsmall()
            .tooltip(label.clone())
            .accessibility_label(label)
            .on_click(on_toggle),
        )
}

/// The bar button for registry action `id` (`bar-<id>`): its icon, name and tooltip from the table, a click running
/// the action as its key does. `toggled` makes it an on/off button.
#[must_use]
pub fn bar_button(id: &'static str, toggled: Option<bool>) -> Button {
    let element = SharedString::from(format!("bar-{id}"));
    let button = match toggled {
        Some(on) => crate::chrome::action_toggle(element, id, on),
        None => crate::chrome::action_button(element, id),
    };
    let Some(def) = crate::actions::find(id) else {
        return button;
    };
    button
        .flex_shrink_0()
        .on_click(move |_, window, cx| window.dispatch_action((def.make)(), cx))
}

// ---- Settings: Toolbars, Sidebar and Start screen ----

/// `saved` for `p` after `change` moved things in its bar: the bar's ids first, then the ids this version doesn't know
/// (kept as they were, so a newer version's buttons survive a save).
fn rebuilt(p: Place, saved: Option<&[String]>, change: impl FnOnce(&mut Vec<&'static str>)) -> Vec<String> {
    let mut bar = toolbar(p, saved);
    change(&mut bar);
    let all = candidates(p);
    let unknown = saved
        .into_iter()
        .flatten()
        .filter(|id| !all.contains(&id.as_str()))
        .cloned();
    bar.into_iter().map(String::from).chain(unknown).collect()
}

/// The toolbars with `p`'s bar changed by `change`.
fn with_bar(app: &MezzotintApp, p: Place, change: impl FnOnce(&mut Vec<&'static str>)) -> Toolbars {
    let mut t = app.prefs.toolbars.clone();
    let list = rebuilt(p, t.saved(p), change);
    t.set(p, Some(list));
    t
}

fn label_of(id: &str) -> &'static str {
    crate::actions::find(id).map_or("", |d| d.label)
}

fn small(id: SharedString, label: &'static str) -> Button {
    Button::new(id).label(label).ghost().xsmall()
}

/// `bar` with the button at `from` taken out and put back at `to` (the place it is dropped on), the rest in order.
#[must_use]
pub fn moved(mut bar: Vec<&'static str>, from: usize, to: usize) -> Vec<&'static str> {
    if from < bar.len() {
        let id = bar.remove(from);
        bar.insert(to.min(bar.len()), id);
    }
    bar
}

/// A toolbar button picked up by its handle in Settings › Customise: which bar, and where it was.
#[derive(Debug, Clone, Copy)]
pub struct DraggedButton {
    pub place: Place,
    pub from: usize,
    pub label: &'static str,
}

impl Render for DraggedButton {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_3()
            .py_1()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .shadow_md()
            .child(self.label)
    }
}

/// One change to a bar, made from its ⋯ menu.
type BarChange = Box<dyn FnOnce(&mut Vec<&'static str>)>;

/// A button on a bar: a handle to drag it to a new place, its name, and a ⋯ menu that does the same from the keyboard
/// (Move up, Move down, Move to More). One compact row, where three text buttons each made the list hard to read.
fn bar_row(p: Place, i: usize, id: &'static str, len: usize, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let k = p.key();
    let label = label_of(id);
    let theme = cx.theme();
    let (muted, ring) = (theme.muted_foreground, theme.ring);
    let handle = div()
        .id(SharedString::from(format!("tb-{k}-grip-{id}")))
        .test_support()
        .cursor_grab()
        .text_color(muted)
        .child(Icon::new(IconName::GripVertical).small())
        .on_drag(
            DraggedButton {
                place: p,
                from: i,
                label,
            },
            |d: &DraggedButton, _, _, cx| cx.new(|_| *d),
        );
    let app = cx.entity().downgrade();
    let change = move |cx: &mut App, change: BarChange| {
        let _ = app.update(cx, |app, cx| {
            let t = with_bar(app, p, change);
            app.set_toolbars(t, cx);
        });
    };
    let (up, down, to_more) = (change.clone(), change.clone(), change);
    let menu = Button::new(SharedString::from(format!("tb-{k}-menu-{id}")))
        .icon(IconName::Ellipsis)
        .accessibility_label(SharedString::from(format!("Move {label}")))
        .ghost()
        .xsmall()
        .dropdown_menu(move |menu, _, _| {
            let (up, down, to_more) = (up.clone(), down.clone(), to_more.clone());
            menu.item(
                PopupMenuItem::new("Move up")
                    .disabled(i == 0)
                    .on_click(move |_, _, cx| up(cx, Box::new(move |b| b.swap(i, i - 1)))),
            )
            .item(
                PopupMenuItem::new("Move down")
                    .disabled(i + 1 == len)
                    .on_click(move |_, _, cx| down(cx, Box::new(move |b| b.swap(i, i + 1)))),
            )
            .item(PopupMenuItem::new("Move to More").on_click(move |_, _, cx| {
                to_more(
                    cx,
                    Box::new(move |b| {
                        b.remove(i);
                    }),
                );
            }))
        });
    list_row(SharedString::from(format!("tb-{k}-bar-{id}")), cx)
        .test_support()
        // dropped on a row of the same bar, the button takes that row's place
        .drag_over::<DraggedButton>(move |s, d, _, _| if d.place == p { s.border_color(ring) } else { s })
        .on_drop(cx.listener(move |app, d: &DraggedButton, _, cx| {
            if d.place == p && d.from != i {
                let from = d.from;
                let t = with_bar(app, p, |b| *b = moved(std::mem::take(b), from, i));
                app.set_toolbars(t, cx);
            }
        }))
        .child(div().flex().items_center().gap_2().child(handle).child(label))
        .child(menu)
        .into_any_element()
}

fn toolbars_section(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let mut rows: Vec<AnyElement> = Vec::new();
    // a bar with no room for the owner's buttons (a gallery's) has nothing to choose
    for p in Place::ALL.into_iter().filter(|p| max_buttons(*p) > 0) {
        let k = p.key();
        let bar = app.prefs.toolbars.bar(p);
        let rest = more(p, &bar);
        let room = bar.len() < max_buttons(p);
        rows.push(
            list_row(SharedString::from(format!("tb-{k}-title")), cx)
                .child(div().font_weight(FontWeight::SEMIBOLD).child(p.title()))
                .child(
                    small(format!("tb-{k}-reset").into(), "Reset")
                        .disabled(app.prefs.toolbars.saved(p).is_none())
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let mut t = app.prefs.toolbars.clone();
                            t.set(p, None);
                            app.set_toolbars(t, cx);
                        })),
                )
                .into_any_element(),
        );
        rows.push(div().px_4().py_1().child(meta("On the toolbar", cx)).into_any_element());
        for (i, id) in bar.iter().copied().enumerate() {
            rows.push(bar_row(p, i, id, bar.len(), cx));
        }
        // the More menu's rows (about fifteen for Galleries) are behind a disclosure, so the page fits a screen; it
        // stays open while the owner moves rows, for the session (first five minutes, finding 12)
        let open = app.more_open.contains(&p);
        rows.push(
            div()
                .px_2()
                .py_1()
                .child(
                    crate::chrome::button(SharedString::from(format!("tb-{k}-more")), crate::qa::Kind::Toggle)
                        .label(SharedString::from(format!("{} in the More menu", rest.len())))
                        .icon(if open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .ghost()
                        .xsmall()
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(i) = app.more_open.iter().position(|o| *o == p) {
                                app.more_open.remove(i);
                            } else {
                                app.more_open.push(p);
                            }
                            cx.notify();
                        })),
                )
                .into_any_element(),
        );
        for id in rest.into_iter().filter(|_| open) {
            let button = candidates(p).contains(&id).then(|| {
                small(format!("tb-{k}-bar-{id}-add").into(), "Move to toolbar")
                    .disabled(!room)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let t = with_bar(app, p, |b| b.push(id));
                        app.set_toolbars(t, cx);
                    }))
            });
            rows.push(
                list_row(SharedString::from(format!("tb-{k}-rest-{id}")), cx)
                    .test_support()
                    .child(label_of(id))
                    .children(button)
                    .into_any_element(),
            );
        }
    }
    crate::showme::anchor(
        "toolbars-section",
        div()
            .id("toolbars-settings")
            .test_support()
            .child(boxed_list(Some("Toolbars"), rows, cx)),
    )
    .into_any_element()
}

/// A sidebar row's name in Settings.
fn section_label(id: &str) -> &'static str {
    match id {
        "nav.home" => "Home",
        "nav.new" => "New pictures",
        "nav.starred" => "Starred",
        "nav.overview" => "Overview",
        "nav.downloads" => "Downloads",
        "nav.sites" => "Sites",
        "nav.import" => "Import",
        "nav.trash" => "Trash",
        "nav.duplicates" => "Duplicates",
        "nav.rules" => "Rules",
        "nav.plugins" => "Plugins",
        "collections" => "Collections",
        _ => "Smart folders",
    }
}

fn sidebar_section(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let side = &app.prefs.sidebar;
    let order = all_sections(side);
    let n = order.len();
    let mut rows: Vec<AnyElement> = vec![
        list_row("sb-fixed", cx)
            .child(meta("Galleries, Safe mode, Help and Settings always show.", cx))
            .child(
                // Reset puts the rows and the width back; folding away is the sidebar's own switch, kept
                small("sb-reset".into(), "Reset")
                    .disabled(
                        *side
                            == SidebarPrefs {
                                folded: side.folded,
                                grown: side.grown.clone(),
                                ..SidebarPrefs::default()
                            },
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        // and what grew stays grown: Reset isn't a way to every row at once
                        let folded = app.prefs.sidebar.folded;
                        let grown = app.prefs.sidebar.grown.clone();
                        app.set_sidebar(
                            SidebarPrefs {
                                folded,
                                grown,
                                ..SidebarPrefs::default()
                            },
                            cx,
                        );
                    })),
            )
            .into_any_element(),
    ];
    for (i, id) in order.iter().copied().enumerate() {
        let moved = move |app: &MezzotintApp, to: usize| {
            let mut order = all_sections(&app.prefs.sidebar)
                .iter()
                .map(|s| (*s).to_string())
                .collect::<Vec<_>>();
            order.swap(i, to);
            SidebarPrefs {
                order,
                ..app.prefs.sidebar.clone()
            }
        };
        rows.push(
            list_row(SharedString::from(format!("sb-row-{id}")), cx)
                .child(section_label(id))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            small(format!("sb-up-{id}").into(), "Move up")
                                .disabled(i == 0)
                                .on_click(cx.listener(move |app, _, _, cx| app.set_sidebar(moved(app, i - 1), cx))),
                        )
                        .child(
                            small(format!("sb-down-{id}").into(), "Move down")
                                .disabled(i + 1 == n)
                                .on_click(cx.listener(move |app, _, _, cx| app.set_sidebar(moved(app, i + 1), cx))),
                        )
                        .child(
                            // shown and grown; turning it on pins a row not grown yet
                            Switch::new(SharedString::from(format!("sb-show-{id}")))
                                .checked(side.shows(id))
                                .accessibility_label(format!("Show {}", section_label(id)))
                                .on_click(cx.listener(move |app, on: &bool, _, cx| {
                                    let mut s = app.prefs.sidebar.clone();
                                    s.hidden.retain(|h| h != id);
                                    if *on {
                                        s.grow(id);
                                    } else {
                                        s.hidden.push(id.to_string());
                                    }
                                    app.set_sidebar(s, cx);
                                })),
                        ),
                )
                .into_any_element(),
        );
    }
    crate::showme::anchor(
        "sidebar-section",
        div()
            .id("sidebar-settings")
            .test_support()
            .child(boxed_list(Some("Sidebar"), rows, cx)),
    )
    .into_any_element()
}

fn start_section(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let now = &app.prefs.start_screen;
    let mut choices: Vec<(SharedString, String, StartScreen)> = vec![
        ("start-galleries".into(), "Galleries".into(), StartScreen::Galleries),
        ("start-home".into(), "Home".into(), StartScreen::Home),
        ("start-starred".into(), "Starred".into(), StartScreen::Starred),
        ("start-downloads".into(), "Downloads".into(), StartScreen::Downloads),
    ];
    for c in app.collections.iter().flatten() {
        choices.push((
            format!("start-collection-{}", c.id).into(),
            format!("Collection: {}", c.name),
            StartScreen::Collection { id: c.id.clone() },
        ));
    }
    for f in app.smart_folders.iter().flatten() {
        choices.push((
            format!("start-smart-{}", f.id).into(),
            format!("Smart folder: {}", f.name),
            StartScreen::Smart { id: f.id.clone() },
        ));
    }
    choices.push(("start-last".into(), "The last screen I used".into(), StartScreen::Last));
    let rows = choices.into_iter().map(|(id, label, choice)| {
        let chosen = *now == choice;
        list_row(id.clone(), cx)
            .child(label)
            .child(
                Button::new(SharedString::from(format!("{id}-pick")))
                    .label(if chosen { "Chosen" } else { "Choose" })
                    .ghost()
                    .xsmall()
                    .selected(chosen)
                    .on_click(cx.listener(move |app, _, _, cx| app.set_start_screen(choice.clone(), cx))),
            )
            .into_any_element()
    });
    crate::showme::anchor(
        "start-screen",
        div()
            .id("start-settings")
            .test_support()
            .child(boxed_list(Some("Start screen"), rows, cx)),
    )
    .into_any_element()
}

/// Settings' Toolbars, Sidebar and Start screen sections.
pub fn settings(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Vec<AnyElement> {
    vec![
        toolbars_section(app, cx),
        sidebar_section(app, cx),
        start_section(app, cx),
    ]
}

#[cfg(test)]
mod tests {
    use super::moved;

    #[test]
    fn a_dragged_button_takes_the_place_it_is_dropped_on() {
        let bar = vec!["a", "b", "c", "d"];
        assert_eq!(moved(bar.clone(), 0, 2), ["b", "c", "a", "d"], "down");
        assert_eq!(moved(bar.clone(), 3, 1), ["a", "d", "b", "c"], "up");
        assert_eq!(moved(bar.clone(), 1, 1), bar, "where it was");
        assert_eq!(moved(bar.clone(), 9, 0), bar, "a place no longer there changes nothing");
        assert_eq!(moved(bar.clone(), 0, 9), ["b", "c", "d", "a"], "past the end: last");
    }
}
