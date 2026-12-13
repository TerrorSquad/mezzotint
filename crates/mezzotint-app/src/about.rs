//! Settings › About (ADR 0026, decision 6) and the update banner (decision 5): which Mezzotint this is, its licences,
//! **Copy details** for a bug report, and, once the update check is open in this build (`update::ENABLED`, or a
//! test's address), **Check for updates** and **Check now**. A newer release is only told about: on About, and once
//! per version in a quiet banner on Galleries. **Release notes** opens its page in the browser, one page per click;
//! nothing is ever downloaded.

use crate::app::MezzotintApp;
use crate::chrome;
use crate::prefs::{LatestRelease, UpdatePrefs};
use crate::showme::anchor;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    ParentElement as _, SharedString, Styled as _, TestSupportExt as _, UniformListScrollHandle, div, rems,
    uniform_list,
};
use mezzotint_core::packaging::Install;
use mezzotint_core::update;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Instant;

/// Mezzotint's own licence.
pub const LICENCE: &str = "GPL-3.0-or-later";
/// The licence's text, as the repository ships it.
pub const LICENCE_TEXT: &str = include_str!("../../../LICENSE");
/// Every crate the release is built with and its licence (`mise run licences`, `third_party_lists_every_crate`).
pub const THIRD_PARTY: &str = include_str!("../assets/third-party.txt");
/// The built-in themes' sources and MIT notices, shown after the crates (`builtin_theme_notices`).
pub const THEME_NOTICE: &str = include_str!("../assets/themes/NOTICE");
/// The models Blur faces (ADR 0038) and Upscale download, shown after the themes: fetched on Settings' buttons, never
/// shipped, but run here, so their names and licences are listed here rather than beside the switches.
pub const MODEL_NOTICE: &str = "Face models (downloaded by Settings \u{203a} Privacy \u{203a} Blur faces)

YOLOv11l-face, from akanametov/yolo-face, trained with Ultralytics: AGPL-3.0
MediaPipe selfie multiclass segmenter, from Google (ONNX conversion by senty-au): Apache-2.0
MediaPipe face landmarker, from Google (ONNX conversion by yakhyo): Apache-2.0

Upscale model (downloaded by Settings \u{203a} Viewer & Slideshow \u{203a} Upscale)

Real-ESRGAN General x4v3, as Qualcomm AI Hub publishes it: BSD-3-Clause
";
/// What About says in place of the update section while the check is off in this build.
pub const NOT_OPEN: &str = "Update checks arrive when Mezzotint is published.";
/// Shown when Copy details put the details on the clipboard.
pub const COPIED: &str = "Copied the details";
/// How long a check due while the window is covered, busy or already checking waits to look again.
pub const RETRY: std::time::Duration = std::time::Duration::from_secs(60);
/// The widest line the text dialog draws; a longer one is broken at a space (licence texts are plain prose).
const LINE: usize = 100;

/// The commit this build was made from (`MEZZOTINT_BUILD_COMMIT`, set by the release build), or "local build". No
/// build date: builds stay reproducible.
#[must_use]
pub fn build() -> &'static str {
    option_env!("MEZZOTINT_BUILD_COMMIT")
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .unwrap_or("local build")
}

/// The target this build is for ("x86_64-unknown-linux-gnu"), from the build script.
#[must_use]
pub fn target() -> &'static str {
    env!("MEZZOTINT_TARGET")
}

/// The packaging's name as About shows it.
#[must_use]
pub fn packaging(install: &Install) -> &'static str {
    match install {
        Install::Native => "Installed by hand",
        Install::AppImage { .. } => "AppImage",
        Install::Homebrew => "Homebrew",
        Install::Dev => "Built from source",
    }
}

/// How to install a newer release with this packaging: Mezzotint never does it.
#[must_use]
pub fn update_path(install: &Install) -> &'static str {
    match install {
        Install::AppImage { .. } => "Download the new AppImage from the release page.",
        Install::Homebrew => "Update with brew upgrade mezzotint.",
        Install::Native | Install::Dev => "Install the new release the way you installed this one.",
    }
}

/// What **Copy details** puts on the clipboard: the version, build, target and packaging. Never a path, the library
/// id or anything about the library.
#[must_use]
pub fn details(install: &Install) -> String {
    format!(
        "Mezzotint {}\nBuild: {}\nTarget: {}\nPackaging: {}\n",
        update::CURRENT,
        build(),
        target(),
        packaging(install)
    )
}

/// Whether the update check may run in this build: `update::ENABLED`, or a test's address (`update::TEST_URL`).
#[must_use]
pub fn checks_open() -> bool {
    update::endpoint().is_some()
}

/// `path` with the home folder written as `~`, as About shows the data folder.
#[must_use]
pub fn home_short(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The release the banner and About offer: newer than this build, its page on Mezzotint's releases page.
#[must_use]
pub fn newer(prefs: &UpdatePrefs) -> Option<&LatestRelease> {
    let latest = prefs.latest.as_ref()?;
    let (Some(v), Some(now)) = (update::parse_tag(&latest.version), update::parse_tag(update::CURRENT)) else {
        return None;
    };
    (update::is_newer(&v, &now) && update::on_releases_page(&latest.url)).then_some(latest)
}

/// The release the Galleries banner shows: `newer`, unless the owner dismissed that version, and only while the
/// check is open in this build and turned on.
#[must_use]
pub fn banner_release(prefs: &UpdatePrefs) -> Option<&LatestRelease> {
    if !checks_open() || !prefs.check {
        return None;
    }
    newer(prefs).filter(|r| prefs.dismissed.as_deref() != Some(r.version.as_str()))
}

/// The session's state of the check: memory only.
#[derive(Default)]
pub struct UpdateState {
    pub checking: bool,
    /// The last check's failure, as About says it ("Couldn't check: …"). Never a banner.
    pub problem: Option<String>,
    /// A check ran this session and found nothing newer.
    pub up_to_date: bool,
    /// Wall time and the executor's instant at the first look: wall time after it follows the executor's clock.
    pub clock: Option<(u64, Instant)>,
}

/// The text the dialog shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Licence,
    ThirdParty,
}

impl Shown {
    fn title(self) -> &'static str {
        match self {
            Shown::Licence => "Licence",
            Shown::ThirdParty => "Third-party licences",
        }
    }

    /// The text in lines of at most `LINE` characters, made once.
    #[must_use]
    pub fn lines(self) -> &'static [SharedString] {
        static LICENCE_LINES: LazyLock<Vec<SharedString>> = LazyLock::new(|| wrap(LICENCE_TEXT));
        static THIRD_LINES: LazyLock<Vec<SharedString>> =
            LazyLock::new(|| wrap(&format!("{THIRD_PARTY}\n{THEME_NOTICE}\n{MODEL_NOTICE}")));
        match self {
            Shown::Licence => &LICENCE_LINES,
            Shown::ThirdParty => &THIRD_LINES,
        }
    }
}

/// `text`'s lines, each longer one broken at spaces (or, with none, by characters) into lines of at most `LINE`.
#[must_use]
pub fn wrap(text: &str) -> Vec<SharedString> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim_end();
        while rest.chars().count() > LINE {
            let cut = rest.char_indices().nth(LINE).map_or(rest.len(), |(i, _)| i);
            let at = rest[..cut].rfind(' ').filter(|&i| i > 0).unwrap_or(cut);
            out.push(SharedString::from(rest[..at].to_string()));
            rest = rest[at..].trim_start();
        }
        out.push(SharedString::from(rest.to_string()));
    }
    out
}

/// A label and its value, as a row of About's list.
fn fact(label: &'static str, value: impl Into<SharedString>, cx: &Context<MezzotintApp>) -> AnyElement {
    let value = value.into();
    crate::settings::row(
        label,
        div()
            .text_color(cx.theme().muted_foreground)
            .text_right()
            .child(chrome::text(value)),
        cx,
    )
}

/// A button that runs a registry action (noted with it for the reach checks).
fn action_button(id: &'static str, action: &'static str, label: &'static str) -> gpui_kit::component::button::Button {
    crate::qa::note(&id.into(), crate::qa::Kind::Button, Some(action));
    gpui_kit::component::button::Button::new(id).label(label)
}

/// Settings › About's sections.
pub fn page(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Vec<AnyElement> {
    let install = app.install();
    let home = (app.env)("HOME").map(std::path::PathBuf::from);
    let folder = app
        .data_folder()
        .map_or_else(|| "None open".to_string(), |p| home_short(p, home.as_deref()));
    let theme = cx.theme();
    let head = div()
        .flex()
        .items_center()
        .gap_3()
        .child(Icon::new(IconName::Images).size(rems(2.)).text_color(theme.primary))
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(rems(1.25))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Mezzotint"),
                )
                .child(chrome::meta(format!("Version {}", update::CURRENT), cx)),
        );
    let view_licence = chrome::button("about-view-licence", crate::qa::Kind::Button)
        .label("View licence")
        .outline()
        .on_click(cx.listener(|app, _, window, cx| app.show_text(Shown::Licence, window, cx)));
    let third = chrome::button("about-third-party", crate::qa::Kind::Button)
        .label("Third-party licences")
        .outline()
        .on_click(cx.listener(|app, _, window, cx| app.show_text(Shown::ThirdParty, window, cx)));
    let rows = vec![
        fact("Version", update::CURRENT, cx),
        fact("Build", build(), cx),
        fact("Target", target(), cx),
        fact("Packaging", packaging(&install), cx),
        fact("Data folder", folder, cx),
        fact("Licence", LICENCE, cx),
    ];
    let copy = action_button("about-copy-details", "about.copy_details", "Copy details")
        .icon(IconName::Copy)
        .outline()
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::CopyDetails), cx));
    let about = anchor(
        "about-section",
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(head)
            .child(chrome::section_title_help("About", "installing"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_wrap()
                    .child(copy)
                    .child(view_licence)
                    .child(third),
            )
            .child(chrome::boxed_list(None, rows, cx))
            .child(chrome::meta(
                "Copy details copies the version, build and packaging for a bug report, never a folder.",
                cx,
            )),
    )
    .into_any_element();
    vec![about, updates(app, &install, cx), tips(cx), start_over(cx)]
}

/// The Tips section: **Show tips again** brings back every screen's first-time hint (`prefs.json` `hintsSeen`).
fn tips(cx: &mut Context<MezzotintApp>) -> AnyElement {
    let button = action_button("about-show-tips", "about.show_tips", "Show tips again")
        .outline()
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::ShowTips), cx));
    anchor(
        "tips-section",
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(chrome::section_title_help("Tips", "getting-started"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(chrome::meta(
                        "Downloads, Find, the viewer, Duplicates and the Trash each show a short tip the first time \
                         they open, until you press Got it.",
                        cx,
                    )))
                    .child(div().flex_none().child(button)),
            ),
    )
    .into_any_element()
}

/// The Start over section, last (ADR 0028): one line and the button that opens its dialog.
fn start_over(cx: &mut Context<MezzotintApp>) -> AnyElement {
    let button = action_button("about-start-over", "app.start_over", "Start over…")
        .outline()
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::StartOver), cx));
    anchor(
        "start-over-section",
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(chrome::section_title_help("Start over", "start-over"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    // the line wraps and gives way: unshrunk, it pushed the button off the window's edge (review
                    // 2026-12-02, about.png)
                    .child(div().flex_1().min_w_0().child(chrome::meta(
                        "Removes what Mezzotint made for this library and opens as on a first start. Your pictures \
                         stay unless you ask for them to go too.",
                        cx,
                    )))
                    .child(div().flex_none().child(button)),
            ),
    )
    .into_any_element()
}

/// The Updates section: the switch, Check now and what the last check found; one line while the check is off in
/// this build.
fn updates(app: &MezzotintApp, install: &Install, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let body = if checks_open() {
        let u = &app.prefs.updates;
        let switch = Switch::new("check-updates-switch")
            .checked(u.check)
            .accessibility_label("Check for updates")
            .on_click(cx.listener(|app, on: &bool, _, cx| app.set_update_check(*on, cx)));
        let check_now = action_button("about-check-now", "about.check_updates", "Check now")
            .outline()
            .small()
            .loading(app.update.checking)
            .disabled(app.update.checking)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::CheckUpdates), cx));
        let status: SharedString = if app.update.checking {
            "Checking…".into()
        } else if let Some(p) = &app.update.problem {
            format!("Couldn't check: {p}").into()
        } else if newer(u).is_some() {
            "".into()
        } else if app.update.up_to_date {
            "Mezzotint is up to date.".into()
        } else {
            "Asks GitHub once a day for the latest release; nothing else is sent.".into()
        };
        let mut rows = vec![
            crate::settings::row("Check for updates", switch, cx),
            crate::settings::row(
                "Check now",
                // the status wraps and the button keeps its width: in a narrow window the line used to push
                // Check now past the row's edge
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .items_center()
                    .gap_2()
                    .when(!status.is_empty(), |d| {
                        d.child(div().min_w_0().flex_shrink(1.).child(chrome::meta(status, cx)))
                    })
                    .child(div().flex_none().child(check_now)),
                cx,
            ),
        ];
        if let Some(r) = newer(u) {
            let notes = action_button("about-release-notes", "about.release_notes", "Release notes")
                .icon(IconName::ExternalLink)
                .outline()
                .small()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::ReleaseNotes), cx));
            rows.push(
                chrome::list_row("about-available", cx)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(chrome::text(format!("Mezzotint {} is available", r.version)))
                            .child(chrome::meta(update_path(install), cx)),
                    )
                    .child(notes)
                    .into_any_element(),
            );
        }
        chrome::boxed_list(None, rows, cx).into_any_element()
    } else {
        div()
            .id("updates-not-open")
            .test_support()
            .child(chrome::meta(NOT_OPEN, cx))
            .into_any_element()
    };
    anchor(
        "updates-section",
        div()
            .flex()
            .flex_col()
            .gap_2()
            // About's `?` covers updates too: a second link to the same topic would share its id
            .child(chrome::section_title("Updates"))
            .child(body),
    )
    .into_any_element()
}

/// The quiet banner on Galleries: "Mezzotint X is available", **Release notes** and **Dismiss**.
pub fn banner(release: &LatestRelease, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let theme = cx.theme();
    let notes = action_button("update-banner-notes", "about.release_notes", "Release notes")
        .outline()
        .small()
        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::ReleaseNotes), cx));
    div()
        .id("update-banner")
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .bg(theme.muted)
        .border_b_1()
        .border_color(theme.border)
        .child(Icon::from(IconName::Info).text_color(theme.muted_foreground))
        .child(
            div()
                .flex_1()
                .child(chrome::text(format!("Mezzotint {} is available.", release.version))),
        )
        .child(notes)
        .child(
            chrome::icon_button("update-banner-dismiss", IconName::Close, "Dismiss")
                .small()
                .on_click(cx.listener(|app, _, _, cx| app.dismiss_update(cx))),
        )
        .test_support()
        .into_any_element()
}

/// The licence or the third-party list, in a scrolling dialog over the screen; Esc, Close or a click outside closes
/// it.
pub fn dialog(
    shown: Shown,
    focus: &FocusHandle,
    scroll: &UniformListScrollHandle,
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    let theme = cx.theme().clone();
    let lines = shown.lines();
    let list = uniform_list("about-text", lines.len(), move |range, _, _: &mut App| {
        range
            .map(|i| {
                div()
                    .font_family("monospace")
                    .text_size(rems(0.8125))
                    .whitespace_nowrap()
                    .child(lines[i].clone().test_text(lines[i].clone()))
            })
            .collect::<Vec<_>>()
    })
    .track_scroll(scroll)
    .flex_1()
    .min_h_0();
    div()
        .id("about-text-backdrop")
        .absolute()
        .size_full()
        .occlude()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, _, _, cx| {
                cx.stop_propagation();
                app.close_text(cx);
            }),
        )
        .flex()
        .items_start()
        .justify_center()
        .pt(rems(4.))
        .child(
            div()
                .id("about-text-dialog")
                .track_focus(focus)
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(cx.listener(|app, e: &KeyDownEvent, _, cx| {
                    if e.keystroke.key == "escape" {
                        cx.stop_propagation();
                        app.close_text(cx);
                    }
                }))
                .w(rems(48.))
                .max_w_full()
                .h(rems(34.))
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .map(|d| crate::chrome::dialog_card(d, cx))
                .child(chrome::section_title(shown.title()))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .p_2()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.background)
                        .child(list),
                )
                .child(
                    div().flex().justify_end().child(
                        chrome::button("about-text-close", crate::qa::Kind::Button)
                            .label("Close")
                            .on_click(cx.listener(|app, _, _, cx| app.close_text(cx))),
                    ),
                )
                .test_support(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{LINE, details, home_short, wrap};
    use mezzotint_core::packaging::Install;
    use std::path::Path;

    #[test]
    fn wrap_keeps_lines_short() {
        let long = "word ".repeat(100);
        let lines = wrap(&format!("short\n{long}\n{}", "x".repeat(250)));
        assert_eq!(lines[0].as_ref(), "short");
        assert!(lines.iter().all(|l| l.chars().count() <= LINE), "{lines:?}");
        let words: usize = lines
            .iter()
            .map(|l| l.split_whitespace().filter(|w| *w == "word").count())
            .sum();
        assert_eq!(words, 100, "no word lost");
    }

    #[test]
    fn home_written_as_tilde() {
        let home = Path::new("/home/u");
        assert_eq!(home_short(Path::new("/home/u/Pictures/S"), Some(home)), "~/Pictures/S");
        assert_eq!(home_short(Path::new("/srv/lib"), Some(home)), "/srv/lib");
        assert_eq!(home_short(Path::new("/home/u"), Some(home)), "~");
        assert_eq!(home_short(Path::new("/home/u2/x"), Some(home)), "/home/u2/x");
    }

    #[test]
    fn details_name_four_things() {
        let d = details(&Install::Homebrew);
        assert_eq!(d.lines().count(), 4);
        assert!(d.contains("Packaging: Homebrew"));
    }
}
