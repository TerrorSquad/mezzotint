//! First-time hints: one quiet line at the top of a screen the first time it opens (Downloads, Find, the viewer,
//! Duplicates and the Trash), with **Show me** (Show me's ring on the control it names) and **Got it**, which puts it
//! away for good (`prefs.json` `hintsSeen`; Settings › About's **Show tips again** empties it). The table is pure;
//! the bar is drawn in the notice slot by `MezzotintApp::column`, never under the cover, locked, converting or in a
//! tour (`MezzotintApp::hint_shown`).

use crate::app::{MezzotintApp, Screen};
use crate::chrome;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, TestSupportExt as _,
    Window, div,
};

/// One screen's hint: its id in `hintsSeen`, the control Show me rings, and its words (`{key:…}` filled with the keys
/// bound now, never a written key).
#[derive(Debug, PartialEq, Eq)]
pub struct Hint {
    pub id: &'static str,
    pub anchor: &'static str,
    pub text: &'static str,
}

pub static HINTS: &[Hint] = &[
    Hint {
        id: "downloads",
        anchor: "downloads-box",
        text: "Paste gallery addresses here and press Download. Each site is asked at its own pace, and what arrives \
shows in Galleries.",
    },
    Hint {
        id: "find",
        anchor: "find-folders",
        text: "Find lists the galleries a favourites folder or an organizer points at. Nothing downloads until you \
tick some and press Download.",
    },
    Hint {
        id: "viewer",
        anchor: "viewer-actions",
        text: "{key:viewer.prev} and {key:viewer.next} step through the pictures, {key:viewer.play_pause} plays them \
and {key:viewer.star} stars one. The bar at the top holds the rest.",
    },
    Hint {
        id: "duplicates",
        anchor: "duplicates-find",
        text: "Duplicates shows near copies a pair at a time. The one you don't keep goes to the Trash, never \
straight off the disk.",
    },
    Hint {
        id: "trash",
        anchor: "trash-restore-all",
        text: "What you move to the Trash waits here for 30 days. Restore puts it back where it was.",
    },
];

/// The hint for what the window shows (`viewer`: the viewer is up over a picture list), seen or not.
#[must_use]
pub fn for_screen(screen: &Screen, viewer: bool) -> Option<&'static Hint> {
    let id = match screen {
        Screen::Gallery(_)
        | Screen::Starred
        | Screen::NewPictures
        | Screen::Play(_)
        | Screen::Search(_)
        | Screen::Looks(_)
            if viewer =>
        {
            "viewer"
        }
        Screen::Downloads => "downloads",
        Screen::Find => "find",
        Screen::Duplicates => "duplicates",
        Screen::Trash => "trash",
        _ => return None,
    };
    HINTS.iter().find(|h| h.id == id)
}

/// The hint's bar: its words, **Show me** and **Got it**.
pub fn bar(hint: &'static Hint, window: &Window, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let theme = cx.theme();
    let text = crate::actions::fill_keys(hint.text, |id| crate::actions::keys_for(id, window));
    div()
        .id("hint")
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
                .min_w_0()
                .text_sm()
                .child(TextView::markdown("hint-text", text).style(TextViewStyle::default())),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    chrome::button("hint-show-me", crate::qa::Kind::Button)
                        .label("Show me")
                        .outline()
                        .small()
                        .on_click(cx.listener(move |app, _, _, cx| app.ring_control(hint.anchor, cx))),
                )
                .child(
                    chrome::button("hint-got-it", crate::qa::Kind::Button)
                        .label("Got it")
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |app, _, _, cx| app.hint_seen(hint.id, cx))),
                ),
        )
        .test_support()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{HINTS, for_screen};
    use crate::app::Screen;

    #[test]
    fn one_hint_per_screen() {
        assert_eq!(for_screen(&Screen::Downloads, false).map(|h| h.id), Some("downloads"));
        assert_eq!(for_screen(&Screen::Find, false).map(|h| h.id), Some("find"));
        assert_eq!(for_screen(&Screen::Duplicates, false).map(|h| h.id), Some("duplicates"));
        assert_eq!(for_screen(&Screen::Trash, false).map(|h| h.id), Some("trash"));
        assert_eq!(for_screen(&Screen::Starred, true).map(|h| h.id), Some("viewer"));
        // the grid under it has none, nor do the screens without one
        assert_eq!(for_screen(&Screen::Starred, false), None);
        assert_eq!(for_screen(&Screen::Galleries, false), None);
        assert_eq!(for_screen(&Screen::Settings, false), None);
        let mut ids: Vec<_> = HINTS.iter().map(|h| h.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), HINTS.len());
    }

    /// Text never writes a key out: every key is a `{key:…}` naming a registry action.
    #[test]
    fn hints_name_actions() {
        for h in HINTS {
            let mut rest = h.text;
            while let Some(at) = rest.find("{key:") {
                let end = rest[at..].find('}').unwrap();
                let id = &rest[at + 5..at + end];
                assert!(crate::actions::find(id).is_some(), "{}: {id}", h.id);
                rest = &rest[at + end..];
            }
        }
    }
}
