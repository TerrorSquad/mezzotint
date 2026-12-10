//! The start screen (M42, ADR 0037): shown when Mezzotint can't simply open a library: the first start, a library
//! that isn't where it was left, and Switch library…. The app's icon and a title over one panel: what is missing
//! (with **Find it…** and **Try again**), the three ways in, and the recent libraries once there are two.

use crate::app::MezzotintApp;
use crate::chrome;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, FontWeight, Image, ImageFormat, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    img, rems,
};
use mezzotint_core::paths::Missing;
use mezzotint_core::recents::Recent;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

/// The screen's state; every part of it goes with the screen (a **Show path** is memory only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartState {
    /// The library asked for that isn't there, and why.
    pub missing: Option<(PathBuf, Missing)>,
    /// Where **Start a new library** makes one.
    pub suggestion: PathBuf,
    /// No library was ever chosen: the title welcomes rather than asks.
    pub first_run: bool,
    /// What the last pick turned out to be ("This is another library.").
    pub said: Option<SharedString>,
    /// Another library picked through **Find it…**, waiting for **Open anyway**.
    pub other: Option<PathBuf>,
    /// The recent libraries, newest first, each with whether its folder is gone.
    pub recents: Vec<(Recent, bool)>,
    /// Encrypted rows whose path the owner asked to see.
    pub shown: Vec<PathBuf>,
    /// The library open now (Switch library…): its row says so in place of its remove button.
    pub open_now: Option<PathBuf>,
    /// A library already sits in the suggested folder (as Start over leaves it): offered to open, not made.
    pub existing: bool,
    /// The disk was looked at for this screen (`MezzotintApp::check_start`).
    pub checked: bool,
}

pub const MOVED: &str = "It may have been moved, renamed or deleted, or its drive isn't plugged in.";
pub const OTHER_LIBRARY: &str = "This is another library.";
pub const NOT_A_LIBRARY: &str = "This folder isn't a Mezzotint library.";
pub const ENCRYPTED: &str = "Encrypted library";
/// What stands for an encrypted library's path until **Show path**.
const HIDDEN_PATH: &str = "your encrypted library";

/// Whether `dir` holds a Mezzotint library: its galleries folder, its own folder or its `key-check`. Reads three
/// names; never looks further.
#[must_use]
pub fn is_library(dir: &Path) -> bool {
    dir.join("images").is_dir() || dir.join(mezzotint_core::paths::OWN_DIR).is_dir() || dir.join("key-check").is_file()
}

/// The missing library's words: moved (and the reasons), or its drive unplugged.
#[must_use]
pub fn missing_words(path: &str, why: Missing) -> (String, Option<&'static str>) {
    match why {
        Missing::Moved => (format!("Mezzotint can't find {path}."), Some(MOVED)),
        Missing::Unplugged => (
            format!("The library is on a drive that isn't plugged in: {path}."),
            None,
        ),
    }
}

static ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        crate::install::ICON_PNGS[5].1.to_vec(),
    ))
});

impl StartState {
    fn encrypted(&self, path: &Path) -> bool {
        self.recents.iter().any(|(r, _)| r.path == path && r.encrypted)
    }

    /// `path` as drawn: an encrypted library's only after **Show path**.
    fn path_text(&self, path: &Path) -> Option<String> {
        (!self.encrypted(path) || self.shown.iter().any(|p| p == path)).then(|| path.display().to_string())
    }
}

/// The recent rows' focus, in order, for the arrow keys (none while the list isn't drawn). Called while drawing.
pub fn row_focus(state: &StartState, window: &mut Window, cx: &mut App) -> Vec<FocusHandle> {
    if state.recents.len() < 2 {
        return Vec::new();
    }
    (0..state.recents.len())
        .map(|n| chrome::keyed_focus(SharedString::from(format!("recent-{n}")), window, cx))
        .collect()
}

/// Up or Down: the keyboard moves to the next recent row (the first, when none has it).
pub fn step(rows: &[FocusHandle], down: bool, window: &mut Window, cx: &mut App) {
    if rows.is_empty() {
        return;
    }
    let at = rows.iter().position(|f| f.is_focused(window));
    let next = match (at, down) {
        (None, _) => 0,
        (Some(i), true) => (i + 1).min(rows.len() - 1),
        (Some(i), false) => i.saturating_sub(1),
    };
    rows[next].focus(window, cx);
}

#[allow(clippy::too_many_lines)] // the screen top to bottom: missing, the three ways in, the recent libraries
pub fn render(state: &StartState, window: &mut Window, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let theme = cx.theme();
    let (border, danger, warning) = (theme.border, theme.danger, theme.warning);
    let (surface, radius) = (theme.secondary, theme.radius_lg);
    let mut sections: Vec<AnyElement> = Vec::new();

    if let Some((path, why)) = &state.missing {
        let text = state.path_text(path);
        let (line, reasons) = missing_words(text.as_deref().unwrap_or(HIDDEN_PATH), *why);
        let mut buttons = Vec::new();
        if text.is_none() {
            let p = path.clone();
            buttons.push(
                chrome::button("start-show-path", crate::qa::Kind::Button)
                    .label("Show path")
                    .ghost()
                    .on_click(cx.listener(move |app, _, _, cx| app.show_recent_path(&p, cx))),
            );
        }
        buttons.push(
            chrome::button("start-retry", crate::qa::Kind::Button)
                .label("Try again")
                .outline()
                .on_click(cx.listener(|app, _, _, cx| app.retry_missing(cx))),
        );
        buttons.push(
            chrome::button("start-find", crate::qa::Kind::Button)
                .label("Find it\u{2026}")
                .icon(IconName::Search)
                .primary()
                .on_click(cx.listener(|app, _, _, cx| app.find_it(cx))),
        );
        sections.push(
            div()
                .id("start-missing")
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(Icon::new(IconName::CircleAlert).text_color(warning).mt(rems(0.125)))
                        .child(div().flex_1().min_w_0().child(chrome::text(line))),
                )
                .children(reasons.map(|r| div().pl(rems(1.5)).child(chrome::meta(r, cx))))
                .child(chrome::button_row(buttons))
                .into_any_element(),
        );
    } else if state.first_run {
        sections.push(div().child(chrome::text(crate::screens::LIBRARY_IS)).into_any_element());
    }
    if let Some(said) = &state.said {
        let mut row = div()
            .id("start-said")
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().text_color(danger).child(chrome::text(said.clone())));
        if let Some(other) = state.other.clone() {
            row = row.child(
                chrome::button("start-open-anyway", crate::qa::Kind::Button)
                    .label("Open anyway")
                    .outline()
                    .small()
                    .on_click(cx.listener(move |app, _, _, cx| app.open_other(other.clone(), cx))),
            );
        }
        sections.push(row.into_any_element());
    }

    // the three ways in, side by side, then where a new library goes
    let existing = state.existing;
    let suggested = state.suggestion.clone();
    let rebuild_into = state.suggestion.clone();
    let new = if existing {
        chrome::button("start-this", crate::qa::Kind::Button)
            .label("Open this library")
            .icon(IconName::FolderOpen)
            .on_click(cx.listener(move |app, _, _, cx| app.open_recent(suggested.clone(), cx)))
    } else {
        chrome::button("start-new", crate::qa::Kind::Button)
            .label("Start a new library")
            .icon(IconName::Plus)
            .on_click(cx.listener(move |app, _, _, cx| app.start_new_library(suggested.clone(), cx)))
    };
    let choices = vec![
        chrome::button("start-open", crate::qa::Kind::Button)
            .label("Open a library\u{2026}")
            .icon(IconName::FolderOpen)
            .on_click(cx.listener(|app, _, _, cx| app.choose_folder(cx))),
        new,
        chrome::button("start-rebuild", crate::qa::Kind::Button)
            .label("Rebuild from a file\u{2026}")
            .icon(IconName::RotateCcw)
            .on_click(cx.listener(move |app, _, _, cx| {
                // the same new library (or the one already there), then Open rebuild file…'s dialog once it is open
                app.rebuild_after_open = true;
                if existing {
                    app.open(rebuild_into.clone(), cx);
                } else {
                    app.start_new_library(rebuild_into.clone(), cx);
                }
            })),
    ];
    sections.push(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().flex_wrap().gap_2().children(
                    choices
                        .into_iter()
                        .map(|b| div().flex_1().min_w(rems(9.)).child(b.outline().w_full())),
                ),
            )
            .child(chrome::meta(
                if existing {
                    format!("A library is already in {}", state.suggestion.display())
                } else {
                    format!("A new library starts in {}", state.suggestion.display())
                },
                cx,
            ))
            .into_any_element(),
    );

    // recent libraries, from two: one is the library this screen is about
    if state.recents.len() >= 2 {
        let rows = state
            .recents
            .iter()
            .enumerate()
            .map(|(n, (r, gone))| recent_row(state, n, r, *gone, window, cx));
        sections.push(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(chrome::section_title("Recent libraries"))
                .children(rows)
                .into_any_element(),
        );
    }

    let title = if state.first_run && state.missing.is_none() && !existing {
        "Your library"
    } else {
        "Open your library"
    };
    let panel = div()
        .id("start-panel")
        .w_full()
        .flex()
        .flex_col()
        .rounded(radius)
        .border_1()
        .border_color(border)
        .bg(surface)
        .children(sections.into_iter().enumerate().map(|(i, s)| {
            div()
                .p_4()
                .when(i > 0, |d| d.border_t_1().border_color(border))
                .child(s)
        }));
    div()
        .id("startup")
        .size_full()
        .overflow_y_scroll()
        .child(
            div().min_h_full().flex().items_center().justify_center().p_6().child(
                div()
                    .id("startup-card")
                    .w(rems(38.))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .child(img(ICON.clone()).size(rems(4.)))
                    .child(
                        div()
                            .text_size(rems(1.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(SharedString::from(title).test_text(title)),
                    )
                    .child(panel)
                    .child(crate::screens::help_links(false))
                    .test_support(),
            ),
        )
        .into_any_element()
}

/// One recent library: open on a click or Enter; its folder's name and path (an encrypted one's only after **Show
/// path**), and **Remove from this list**.
fn recent_row(
    state: &StartState,
    n: usize,
    r: &Recent,
    gone: bool,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    let path = state.path_text(&r.path);
    let name = match &path {
        Some(_) => r
            .path
            .file_name()
            .map_or_else(|| r.path.display().to_string(), |n| n.to_string_lossy().into_owned()),
        None => ENCRYPTED.to_string(),
    };
    let icon = if r.encrypted { IconName::Lock } else { IconName::Folder };
    let open = r.path.clone();
    let mut detail = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(chrome::text(name.clone()));
    if let Some(p) = &path {
        detail = detail.child(chrome::meta(p.clone(), cx));
    }
    let row = chrome::pressable_row(SharedString::from(format!("recent-{n}")), name, window, cx)
        .flex_1()
        .min_w_0()
        .justify_start()
        .rounded(cx.theme().radius)
        .child(Icon::new(icon).text_color(cx.theme().muted_foreground))
        .child(detail)
        .children(gone.then(|| chrome::meta("Missing", cx)))
        .on_click(cx.listener(move |app, _, _, cx| app.open_recent(open.clone(), cx)));
    let mut trailing = Vec::new();
    if path.is_none() {
        let p = r.path.clone();
        trailing.push(
            chrome::button(SharedString::from(format!("recent-show-{n}")), crate::qa::Kind::Button)
                .label("Show path")
                .ghost()
                .small()
                .on_click(cx.listener(move |app, _, _, cx| app.show_recent_path(&p, cx)))
                .into_any_element(),
        );
    }
    if state.open_now.as_ref() == Some(&r.path) {
        trailing.push(div().px_2().child(chrome::meta("Open now", cx)).into_any_element());
        return div()
            .flex()
            .items_center()
            .gap_1()
            .child(row)
            .children(trailing)
            .into_any_element();
    }
    let p = r.path.clone();
    trailing.push(
        chrome::icon_button(
            SharedString::from(format!("recent-remove-{n}")),
            IconName::Close,
            "Remove from this list",
        )
        .on_click(cx.listener(move |app, _, _, cx| app.forget_recent(&p, cx)))
        .into_any_element(),
    );
    div()
        .flex()
        .items_center()
        .gap_1()
        .child(row)
        .children(trailing)
        .into_any_element()
}
