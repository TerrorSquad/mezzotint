//! Hidden galleries and safe mode in the window (ADR 0019): the reveal (at once, or after the passphrase), the
//! sidebar's **Hidden galleries shown** chip and **Safe mode** switch, and what rows the engine owns (Downloads,
//! Watching, Find's "In your library") say for a gallery out of sight. What lists is core's one filter; this is what
//! the window adds around it. A reveal is memory only (in `OpenLibrary`'s `Shown`), so a lock or another open drops
//! it, and the cover drops it too.

use crate::app::{MezzotintApp, PASSPHRASE_DAMAGED, Screen};
use crate::chrome;
use crate::startup::{self, Typed};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    MouseButton, ParentElement as _, SharedString, Styled as _, Subscription, TestSupportExt as _, WeakEntity, Window,
    div, rems,
};
use mezzotint_core::gallery::GallerySummary;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::{LibraryError, OWN_DIR};
use mezzotint_core::ports::naming::same_gallery;
use mezzotint_core::shown::{Marks, Shown};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use zeroize::Zeroizing;

/// What a row the engine owns says in place of a gallery out of sight: no title, no address, no thumbnail.
pub const HIDDEN_GALLERY: &str = "Hidden gallery";
/// A gallery's screen reached by a stale route (it is hidden now, or gone).
pub const NOT_AVAILABLE: &str = "This gallery isn't available.";
pub const WRONG_PASSPHRASE: &str = "That passphrase doesn't open this library";
/// The sidebar's chip while hidden galleries are revealed.
pub const SHOWN_LABEL: &str = "Hidden galleries shown";
/// The sidebar's row while Safe mode is on.
pub const SAFE_CHIP: &str = "Safe mode is on";
/// Safe mode on, and nothing marked safe.
pub const NO_SAFE: &str = "No galleries are marked safe";
/// The marks file didn't read: nothing lists (hiding fails closed).
pub const MARKS_UNKNOWN: &str = "The list of hidden galleries didn't open, so no gallery shows until it does. Reveal \
                                 hidden galleries shows them all.";

/// One row to look at: its key (a job's `job_key`, an address), and the gallery it names, by folder name or by an
/// address one of its sources has. `unknown_hides`: a row naming no gallery the library knows hides in safe mode (a
/// download still finding its gallery, a watched listing), since only a gallery marked safe shows there.
pub struct Ask {
    pub key: String,
    pub name: Option<String>,
    pub url: Option<String>,
    pub unknown_hides: bool,
}

/// What rows the engine owns may show: the keys looked at, and those whose gallery is out of sight. No look yet hides
/// every row; while something is out of sight (a hidden gallery, safe mode, marks unknown) a row not looked at yet
/// hides too, until the next look. With nothing out of sight every row shows, looked at or not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sight {
    strict: bool,
    seen: HashSet<String>,
    out: HashSet<String>,
}

impl Sight {
    /// Looks at `asks` now (index reads: off the UI thread).
    pub fn look(lib: &OpenLibrary, asks: Vec<Ask>) -> Result<Sight, LibraryError> {
        let shown = lib.shown();
        let narrowed = shown.safe_only || (lib.marks_unknown() && !shown.reveal);
        let strict = narrowed || !lib.out_of_sight()?.is_empty();
        let mut sight = Sight {
            strict,
            ..Sight::default()
        };
        // read once, only when an address must be matched to a gallery
        let mut every: Option<Vec<GallerySummary>> = None;
        for a in asks {
            sight.seen.insert(a.key.clone());
            if !strict {
                continue;
            }
            let name = match (a.name, a.url) {
                (Some(n), _) => Some(n),
                (None, Some(url)) => {
                    if every.is_none() {
                        every = Some(lib.every_gallery()?);
                    }
                    gallery_of(every.as_deref().unwrap_or_default(), &url)
                }
                (None, None) => None,
            };
            let hide = match name {
                Some(n) => !lib.in_sight(&n)?,
                None => narrowed && a.unknown_hides,
            };
            if hide {
                sight.out.insert(a.key);
            }
        }
        Ok(sight)
    }

    /// Whether the row `key` reads "Hidden gallery" now.
    #[must_use]
    pub fn hides(sight: Option<&Sight>, key: &str) -> bool {
        sight.is_none_or(|s| s.out.contains(key) || (s.strict && !s.seen.contains(key)))
    }

    /// Whether a new look is due for these rows: none yet, or one not looked at while something is out of sight.
    pub fn due<'a>(sight: Option<&Sight>, mut keys: impl Iterator<Item = &'a str>) -> bool {
        sight.is_none_or(|s| s.strict && keys.any(|k| !s.seen.contains(k)))
    }
}

/// A job row's key: its id and the title it shows, so a job whose gallery became known (its title changed) is looked
/// at again.
#[must_use]
pub fn job_key(id: &str, title: &str) -> String {
    format!("{id}\n{title}")
}

/// The gallery one of whose sources is `url`.
fn gallery_of(galleries: &[GallerySummary], url: &str) -> Option<String> {
    galleries
        .iter()
        .find(|g| g.sources.iter().any(|s| same_gallery(s, url)))
        .map(|g| g.name.clone())
}

/// A gallery's title for a screen when the galleries grid doesn't list it: its folder name, unless it may be out of
/// sight (safe mode lists only safe ones; a hidden one unrevealed; marks that didn't read, or no marks at hand: the
/// grid's not listed yet, or its read failed).
#[must_use]
pub fn unlisted_title<S: std::hash::BuildHasher>(
    name: &str,
    shown: Shown,
    marks_unknown: bool,
    marks: &HashMap<String, Marks, S>,
) -> String {
    let hidden = marks.get(name).is_none_or(|m| m.hide) && !shown.reveal;
    if shown.safe_only || hidden || (marks_unknown && !shown.reveal) {
        HIDDEN_GALLERY.to_string()
    } else {
        name.to_string()
    }
}

/// The reveal's passphrase prompt (`reveal-passphrase`): the field, what it says, and whether a check runs.
pub struct RevealPrompt {
    pub input: Entity<InputState>,
    pub message: Option<SharedString>,
    pub checking: bool,
    enter_watch: Subscription,
}

fn prompt_field(window: &mut Window, cx: &mut Context<MezzotintApp>) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("Passphrase"));
    let enter = cx.subscribe_in(&input, window, |app, _, e: &InputEvent, window, cx| {
        if matches!(e, InputEvent::PressEnter { .. }) {
            app.submit_reveal(window, cx);
        }
    });
    input.update(cx, |s, cx| s.focus(window, cx));
    (input, enter)
}

impl MezzotintApp {
    /// `library.reveal_hidden`: with a passphrase set, its prompt; else the hidden galleries show at once.
    pub fn reveal_hidden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.library.as_ref() else { return };
        if lib.shown().reveal || self.reveal_prompt.is_some() {
            return;
        }
        if !self.encrypted() {
            return self.set_reveal(true, cx);
        }
        let own = lib.paths().data_dir.join(OWN_DIR);
        // weakly: a lock meanwhile lets the library go at once
        let lib = Arc::downgrade(lib);
        let window_handle = window.window_handle();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let has = cx
                .background_spawn(async move { mezzotint_core::passphrase::has_passphrase(&own) })
                .await;
            let _ = window_handle.update(cx, |_, window, cx| {
                let _ = this.update(cx, |app, cx| {
                    // a lock or another library since: this was about the one let go
                    if !app.same_library(&lib) || app.hidden {
                        return;
                    }
                    if has {
                        let (input, enter) = prompt_field(window, cx);
                        app.reveal_prompt = Some(RevealPrompt {
                            input,
                            message: None,
                            checking: false,
                            enter_watch: enter,
                        });
                        cx.notify();
                    } else {
                        app.set_reveal(true, cx);
                    }
                });
            });
        })
        .detach();
    }

    /// The prompt's **Show** (or Enter): the text is checked off the UI thread (Argon2), the field made anew at once.
    /// It takes the key too, as Key needed does, so a damaged passphrase file never keeps the owner out.
    pub fn submit_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self.library.as_ref().map(Arc::downgrade) else {
            return;
        };
        let Some(prompt) = &mut self.reveal_prompt else { return };
        if prompt.checking {
            return;
        }
        let typed = Zeroizing::new(prompt.input.read(cx).value().to_string());
        let (input, enter) = prompt_field(window, cx);
        let Some(prompt) = &mut self.reveal_prompt else { return };
        // the field made for this submit is its ticket: the answer counts only while the prompt still holds it
        let ticket = input.entity_id();
        prompt.input = input;
        prompt.enter_watch = enter;
        prompt.checking = true;
        prompt.message = None;
        let Some(dir) = self.library.as_ref().map(|l| l.paths().data_dir.clone()) else {
            return;
        };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let found = cx
                .background_spawn(async move { startup::typed_key(&dir, &typed) })
                .await;
            let _ = this.update(cx, |app, cx| {
                // the cover, Cancel, a lock or another open since: the answer is the gone prompt's, never a reveal
                let ours = app
                    .reveal_prompt
                    .as_ref()
                    .is_some_and(|p| p.checking && p.input.entity_id() == ticket);
                if !ours || app.hidden || !app.same_library(&lib) {
                    return;
                }
                let message = match found {
                    // the key it unwraps goes at once: a reveal needs only the yes
                    Typed::Key(_) => None,
                    Typed::Damaged => Some(PASSPHRASE_DAMAGED),
                    Typed::NotAKey | Typed::Wrong => Some(WRONG_PASSPHRASE),
                };
                match message {
                    None => {
                        app.reveal_prompt = None;
                        app.set_reveal(true, cx);
                    }
                    Some(m) => {
                        if let Some(p) = &mut app.reveal_prompt {
                            p.checking = false;
                            p.message = Some(m.into());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Whether `lib` is the library open now (a weak handle, so a check never keeps a locked library alive).
    fn same_library(&self, lib: &std::sync::Weak<OpenLibrary>) -> bool {
        lib.upgrade()
            .is_some_and(|l| self.library.as_ref().is_some_and(|now| Arc::ptr_eq(now, &l)))
    }

    pub fn close_reveal_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reveal_prompt.take().is_some() {
            self.root_focus().focus(window, cx);
            cx.notify();
        }
    }

    /// Hidden galleries shown (`true`) or hidden again; every screen lists again. Safe mode still wins.
    pub fn set_reveal(&mut self, reveal: bool, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        let was = lib.shown();
        if was.reveal == reveal {
            return;
        }
        lib.set_shown(Shown { reveal, ..was });
        // in safe mode hidden galleries showed neither way: nothing left the view
        self.sight_changed(!reveal && !was.safe_only, cx);
    }

    /// The Privacy popover's **Safe mode**: saved in `prefs.json` and applied at once (and at every open).
    pub fn toggle_safe_mode(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.library.clone() else { return };
        let on = !self.prefs.safe_mode;
        self.prefs.safe_mode = on;
        self.save_prefs(cx);
        lib.set_shown(Shown {
            safe_only: on,
            ..lib.shown()
        });
        self.sight_changed(on, cx);
    }
}

/// The reveal's passphrase dialog, over the screen.
pub fn prompt(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let p = app.reveal_prompt.as_ref()?;
    let theme = cx.theme().clone();
    let message = p.message.clone().map(|m| {
        div()
            .id("reveal-message")
            .test_support()
            .text_color(theme.danger)
            .child(chrome::text(m))
    });
    Some(
        div()
            .id("reveal-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, window, cx| {
                    cx.stop_propagation();
                    app.close_reveal_prompt(window, cx);
                }),
            )
            .flex()
            .items_start()
            .justify_center()
            .pt(rems(6.))
            .child(
                div()
                    .id("reveal-passphrase")
                    .test_support()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .capture_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            app.close_reveal_prompt(window, cx);
                        }
                    }))
                    .w(rems(26.))
                    .max_w_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .rounded(theme.radius_lg)
                    .bg(theme.popover)
                    .text_color(theme.popover_foreground)
                    .shadow_lg()
                    .child(chrome::section_title("Reveal hidden galleries"))
                    .child(chrome::text(
                        "Type the library's passphrase to show its hidden galleries.",
                    ))
                    .child(Input::new(&p.input))
                    .children(message)
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("reveal-cancel")
                                    .label("Cancel")
                                    .outline()
                                    .on_click(cx.listener(|app, _, window, cx| app.close_reveal_prompt(window, cx))),
                            )
                            .child(
                                Button::new("reveal-show")
                                    .label("Show")
                                    .primary()
                                    .loading(p.checking)
                                    .on_click(cx.listener(|app, _, window, cx| app.submit_reveal(window, cx))),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

/// The sidebar's part above its foot, each a full-width row: **Safe mode is on** while Safe mode is, so the state is
/// always in sight (its switch is in the Privacy popover), and **Hidden galleries shown** with **Hide again** while
/// revealed. Only with a library open (the sidebar is), never under the cover.
pub fn section(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let lib = app.library.as_ref()?;
    let shown = lib.shown();
    let theme = cx.theme();
    let accent = theme.sidebar_accent;
    let safe = shown.safe_only.then(|| {
        div()
            .id("safe-mode-on")
            .test_support()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(chrome::NAV_RADIUS)
            .bg(accent)
            .child(Icon::new(IconName::ShieldCheck).small())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(rems(0.8125))
                    .child(chrome::text(SAFE_CHIP)),
            )
    });
    let chip = (shown.reveal && !shown.safe_only).then(|| {
        // the label on its own line, whole (the sidebar is too narrow for it and the button side by side), and
        // Hide again under it
        div()
            .id("hidden-shown")
            .test_support()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .px_2()
            .py_1()
            .rounded(chrome::NAV_RADIUS)
            .bg(accent)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(IconName::Eye).small())
                    .child(div().text_size(rems(0.8125)).child(chrome::text(SHOWN_LABEL))),
            )
            .child(
                chrome::action_button("hide-again", "library.hide_again")
                    .label("Hide again")
                    .xsmall()
                    .ghost()
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::HideAgain), cx)),
            )
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .children(safe)
            .children(chip)
            .into_any_element(),
    )
}

/// Whether a mark change under `shown` takes something out of view: a hide (`hide_on`) where hidden galleries don't
/// show (not revealed, or safe mode, which shows no hidden gallery), a safe mark taken off (`safe_off`) in safe mode.
/// A hide while revealed, or a safe mark taken off outside safe mode, leaves the view as it was.
#[must_use]
pub fn narrows(shown: Shown, hide_on: bool, safe_off: bool) -> bool {
    (hide_on && (!shown.reveal || shown.safe_only)) || (safe_off && shown.safe_only)
}

/// The screens that show one gallery's pictures by name, or pictures the view may no longer list: left when the
/// view narrows.
#[must_use]
pub fn leaves_on_narrowing(screen: &Screen) -> bool {
    matches!(
        screen,
        Screen::Gallery(_) | Screen::Looks(_) | Screen::Play(_) | Screen::Search(_)
    )
}

#[cfg(test)]
mod tests {
    use super::{HIDDEN_GALLERY, Sight, job_key, unlisted_title};
    use mezzotint_core::shown::{Marks, Shown};
    use std::collections::{HashMap, HashSet};

    fn sight(strict: bool, seen: &[&str], out: &[&str]) -> Sight {
        let set = |v: &[&str]| v.iter().map(ToString::to_string).collect::<HashSet<_>>();
        Sight {
            strict,
            seen: set(seen),
            out: set(out),
        }
    }

    #[test]
    fn rows_fail_closed() {
        assert!(Sight::hides(None, "a"), "no look yet: hidden");
        let loose = sight(false, &["a"], &[]);
        assert!(!Sight::hides(Some(&loose), "a"));
        assert!(
            !Sight::hides(Some(&loose), "new"),
            "nothing out of sight: a new row shows"
        );
        assert!(!Sight::due(Some(&loose), ["new"].into_iter()));
        let strict = sight(true, &["a", "b"], &["b"]);
        assert!(!Sight::hides(Some(&strict), "a"));
        assert!(Sight::hides(Some(&strict), "b"));
        assert!(Sight::hides(Some(&strict), "new"), "strict: a row not looked at hides");
        assert!(Sight::due(Some(&strict), ["a", "new"].into_iter()));
        assert!(!Sight::due(Some(&strict), ["a", "b"].into_iter()));
        assert!(Sight::due(None, std::iter::empty()));
        assert_ne!(job_key("1", "x"), job_key("1", "y"));
    }

    #[test]
    fn unlisted_titles() {
        let marks = HashMap::from([(
            "h".to_string(),
            Marks {
                hide: true,
                safe: false,
                star: false,
            },
        )]);
        let usual = Shown::default();
        let reveal = Shown {
            reveal: true,
            safe_only: false,
        };
        let safe = Shown {
            reveal: false,
            safe_only: true,
        };
        let g = Marks {
            hide: false,
            safe: false,
            star: false,
        };
        let marks = marks
            .into_iter()
            .chain([("g".to_string(), g)])
            .collect::<HashMap<_, _>>();
        assert_eq!(unlisted_title("g", usual, false, &marks), "g");
        assert_eq!(
            unlisted_title("g", usual, false, &HashMap::new()),
            HIDDEN_GALLERY,
            "no marks at hand: never the folder name"
        );
        assert_eq!(
            unlisted_title("g", reveal, false, &HashMap::new()),
            "g",
            "revealed, every name shows"
        );
        assert_eq!(unlisted_title("h", usual, false, &marks), HIDDEN_GALLERY);
        assert_eq!(unlisted_title("h", reveal, false, &marks), "h");
        assert_eq!(unlisted_title("g", safe, false, &marks), HIDDEN_GALLERY);
        assert_eq!(unlisted_title("g", usual, true, &marks), HIDDEN_GALLERY);
    }
}
