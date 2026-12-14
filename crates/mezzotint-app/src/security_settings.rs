//! Settings › Security, only for an encrypted library: the passphrase that opens it, first (ADR 0016, amended
//! 2026-12-22). Set, change or remove it; the library is open with its key, so none of them asks for anything else.
//! **Show the recovery key…** asks for the passphrase before it shows the key. Argon2 and the file run off the UI
//! thread. The fields are made anew after every attempt, so no text or undo history keeps a passphrase.

use crate::app::Env;
use crate::app::MezzotintApp;
use crate::chrome::{boxed_list, button_row, list_row, meta};
use crate::showme::anchor;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, TestSupportExt as _, WeakEntity, Window, div,
};
use mezzotint_core::convert::Kind;
use mezzotint_core::key::{Key, find_key};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::passphrase::{self, PassError};
use mezzotint_core::verify::{Problem, Progress};
use std::path::Path;
use std::sync::{Arc, Weak};
use zeroize::Zeroizing;

pub const MISMATCH: &str = "The two passphrases don't match.";
pub const SHORT: &str = "A passphrase is at least 12 characters. Four or more words make a good one.";
pub const FAILED: &str = "The passphrase couldn't be saved.";
pub const REMOVE_WARNING: &str =
    "Without the passphrase, the recovery key is the only way in. Keep it somewhere safe before you remove it.";
/// Remove when nothing else here opens the library: no key in the environment, a `.env` or the keychain.
pub const ONLY_WAY: &str =
    "The passphrase is the only way into this library on this computer: save the key in the keychain first.";
pub const LOCKED_SINCE: &str = "The library was locked. Open Settings again.";
/// **Show the recovery key…** with a passphrase that doesn't open the library.
pub const SHOW_WRONG: &str = "That passphrase doesn't open this library.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Set,
    Change,
    Remove,
    /// **Show the recovery key…**: the passphrase asked first, then the key with Copy.
    ShowKey,
}

/// The section's own state, kept while Settings shows it (a lock or leaving Settings lets it go, fields and all).
pub struct Security {
    /// Weak: a lock lets the library (and its key) go even while this section is up, and nothing here writes after.
    lib: Weak<OpenLibrary>,
    env: Env,
    /// Whether a key from the environment, a `.env` or the keychain opens the library too; `None` until read. Remove
    /// is refused while it is `Some(false)`: the passphrase would be the only way in, and removing it locks the
    /// owner out.
    other_way: Option<bool>,
    /// The key as text, once the owner typed the passphrase to see it (drawn once, copied by Copy).
    shown_key: Option<(Zeroizing<String>, SharedString)>,
    /// Whether `passphrase.json` exists, read off the UI thread; `None` until then.
    has: Option<bool>,
    dialog: Option<Dialog>,
    first: Entity<InputState>,
    again: Entity<InputState>,
    /// The passphrase **Show the recovery key…** asks for.
    ask: Entity<InputState>,
    message: Option<SharedString>,
    busy: bool,
}

fn field(placeholder: &'static str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(placeholder))
}

impl Security {
    /// Made each time the Security page opens (leaving Settings or the page lets it go), so `has` is read again: a
    /// restore on the Backup page may have brought `passphrase.json` back meanwhile.
    fn new(lib: &Arc<OpenLibrary>, env: Env, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let own = lib.paths().own_dir.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let has = cx
                .background_spawn(async move { passphrase::has_passphrase(&own) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.has = Some(has);
                cx.notify();
            });
        })
        .detach();
        let mut s = Security {
            lib: Arc::downgrade(lib),
            env,
            other_way: None,
            shown_key: None,
            has: None,
            dialog: None,
            first: field("New passphrase", window, cx),
            again: field("Type it again", window, cx),
            ask: field("Passphrase", window, cx),
            message: None,
            busy: false,
        };
        s.check_other_way(cx);
        s
    }

    /// Looks again (off the UI thread) for a key other than the passphrase that opens the library: the environment
    /// or a `.env` first, then the keychain.
    fn check_other_way(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.upgrade() else { return };
        let data = lib.paths().data_dir.clone();
        drop(lib);
        let env = self.env.clone();
        self.other_way = None;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let dir = data.clone();
            let mut found = cx
                .background_spawn(async move { other_key_opens(&dir, &|k: &str| env(k), None) })
                .await;
            if !found && let Some(chain) = crate::app::read_keychain(&data, cx).await {
                found = cx
                    .background_spawn(async move { other_key_opens(&data, &|_: &str| None, Some(&chain)) })
                    .await;
            }
            let _ = this.update(cx, |s, cx| {
                s.other_way = Some(found);
                cx.notify();
            });
        })
        .detach();
    }

    /// Saves the open library's key in the keychain: then the passphrase is no longer the only way in.
    fn save_key(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.lib.upgrade().and_then(|l| passphrase::key_text(&l)) else {
            self.message = Some(LOCKED_SINCE.into());
            return cx.notify();
        };
        let Ok(key) = Key::parse(&text) else { return };
        let Some(data) = self.lib.upgrade().map(|l| l.paths().data_dir.clone()) else {
            return;
        };
        self.busy = true;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let saved = crate::app::save_key_in_keychain(&data, &key, cx).await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                if saved {
                    s.other_way = Some(true);
                } else {
                    s.message = Some("The keychain didn't take the key.".into());
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// **Show**: the typed passphrase unwraps the key off the UI thread; shown only when it is the open library's.
    fn show_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let typed = Zeroizing::new(self.ask.read(cx).value().to_string());
        self.clear(window, cx);
        let Some(lib) = self.lib.upgrade() else {
            self.message = Some(LOCKED_SINCE.into());
            return cx.notify();
        };
        let (data, ours) = (lib.paths().data_dir.clone(), passphrase::key_text(&lib));
        drop(lib);
        self.busy = true;
        self.message = None;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let key = cx
                .background_spawn(async move {
                    passphrase::unlock(&data, &typed)
                        .ok()
                        .map(|k| k.to_text())
                        .filter(|t| ours.as_ref().is_some_and(|o| **o == **t))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                match key {
                    Some(text) => {
                        let drawn = SharedString::from(text.as_str().to_string());
                        s.shown_key = Some((text, drawn));
                    }
                    None => s.message = Some(SHOW_WRONG.into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn copy_key(&mut self, cx: &mut Context<Self>) {
        if let Some((text, _)) = &self.shown_key {
            crate::converting::copy_key(text.clone(), cx);
        }
    }

    /// The fields made anew: whatever was typed is let go.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.first = field("New passphrase", window, cx);
        self.again = field("Type it again", window, cx);
        self.ask = field("Passphrase", window, cx);
    }

    fn open(&mut self, dialog: Option<Dialog>, window: &mut Window, cx: &mut Context<Self>) {
        self.dialog = dialog;
        self.message = None;
        self.shown_key = None;
        self.clear(window, cx);
        if dialog == Some(Dialog::Remove) {
            // the owner may have put the key in a `.env` meanwhile
            self.check_other_way(cx);
        }
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let first = Zeroizing::new(self.first.read(cx).value().to_string());
        let again = Zeroizing::new(self.again.read(cx).value().to_string());
        self.clear(window, cx);
        // byte for byte, not trimmed: a passphrase's spaces are part of it
        if *first != *again {
            self.message = Some(MISMATCH.into());
        } else if !passphrase::strong_enough(&first) {
            self.message = Some(SHORT.into());
        } else {
            // taken now, on the UI thread: after a lock there is no library to write a passphrase for
            let Some(lib) = self.lib.upgrade() else {
                self.message = Some(LOCKED_SINCE.into());
                return cx.notify();
            };
            self.busy = true;
            self.message = None;
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let done = cx
                    .background_spawn(async move { passphrase::set_for(&lib, &first) })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    s.busy = false;
                    match done {
                        Ok(()) => {
                            s.has = Some(true);
                            s.dialog = None;
                        }
                        Err(PassError::Short) => s.message = Some(SHORT.into()),
                        Err(_) => s.message = Some(FAILED.into()),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        // never the only way in: refused until a key elsewhere opens the library too
        if self.busy || self.other_way != Some(true) {
            return;
        }
        let Some(own) = self.lib.upgrade().map(|l| l.paths().own_dir.clone()) else {
            self.message = Some(LOCKED_SINCE.into());
            return cx.notify();
        };
        self.busy = true;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx.background_spawn(async move { passphrase::remove(&own) }).await;
            let _ = this.update(cx, |s, cx| {
                s.busy = false;
                if done.is_ok() {
                    s.has = Some(false);
                    s.dialog = None;
                } else {
                    s.message = Some("The passphrase couldn't be removed.".into());
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

/// A click that updates the section's state.
fn on(
    state: &Entity<Security>,
    f: impl Fn(&mut Security, &mut Window, &mut Context<Security>) + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, window, cx| state.update(cx, |s, cx| f(s, window, cx))
}

/// The row that encrypts a plain library, or changes an encrypted one's key, with its dialog under it (ADR 0016).
/// `show`: an encrypted library's **Show the recovery key…** and, while open, its panel (with a passphrase only).
fn convert_rows(
    app: &MezzotintApp,
    lib: &Arc<OpenLibrary>,
    show: (Option<Button>, Option<AnyElement>),
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> Vec<AnyElement> {
    let state = convert_state(app, lib, window, cx);
    if app.open_encrypt.take() && !app.encrypted() {
        state.update(cx, |d, cx| d.open(Some(Kind::Encrypt), window, cx));
    }
    let (kind, label, status) = if app.encrypted() {
        (Kind::Rotate, "Recovery key", "For the day you forget the passphrase")
    } else {
        (Kind::Encrypt, "Encryption", "This library isn't encrypted")
    };
    let row = list_row(SharedString::from(format!("row-{label}")), cx)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(label.test_text(label))
                .child(meta(status, cx)),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .gap_2()
                .children(show.0)
                .child(crate::converting::open_button(&state, kind)),
        )
        .into_any_element();
    let mut rows = vec![row];
    rows.extend(show.1);
    if app.encrypted() {
        rows.push(recovery_try_row(cx));
    }
    rows.extend(crate::converting::panel(&state, cx));
    rows
}

/// What the recovery key check's row says.
pub const RECOVERY_TRY_STATUS: &str = "Make sure the copy you saved opens this library";

/// An encrypted library's **Try the recovery key…**, under **Show the recovery key…** (M46 decision 9): at any time,
/// whether or not Galleries is asking.
fn recovery_try_row(cx: &mut Context<MezzotintApp>) -> AnyElement {
    list_row("row-recovery-try", cx)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child("Check the recovery key".test_text("Check the recovery key"))
                .child(meta(RECOVERY_TRY_STATUS, cx)),
        )
        .child(
            div().flex_none().child(
                crate::chrome::row_action("recovery-try", crate::recovery_check::TRY_LABEL)
                    .on_click(cx.listener(|app, _, window, cx| app.open_recovery_check(window, cx))),
            ),
        )
        .into_any_element()
}

/// Encrypt's and Rotate's dialog state, kept with the window while Settings shows.
fn convert_state(
    app: &MezzotintApp,
    lib: &Arc<OpenLibrary>,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> Entity<crate::converting::Dialog> {
    let (env, weak) = (app.env.clone(), cx.weak_entity());
    window.use_keyed_state("convert-dialog-state", cx, |window, cx| {
        crate::converting::Dialog::new(weak, lib, env, window, cx)
    })
}

/// What a plain library's Passphrase row says: a passphrase comes with encrypting (M34: Encrypt always sets one).
pub const PASSPHRASE_PLAIN: &str = "Encrypt this library below to set one";

/// A plain library's Passphrase row (first five minutes, finding 3: a newcomer looking for a passphrase found none):
/// it says where one comes from. No button of its own since M34: Encrypt always asks for a passphrase, so a second
/// button would only repeat the Encryption row's **Encrypt this library…**.
fn plain_passphrase_row(cx: &mut Context<MezzotintApp>) -> AnyElement {
    list_row("row-Passphrase", cx)
        .child(
            div()
                .flex()
                .flex_col()
                .child("Passphrase".test_text("Passphrase"))
                .child(meta(PASSPHRASE_PLAIN, cx)),
        )
        .into_any_element()
}

/// The Security section: the passphrase and a new key for an encrypted library; for a plain one, Encrypt, with a
/// Passphrase row saying it comes with encrypting.
pub fn section(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let lib = app.library.clone()?;
    let (row, dialog, show) = if app.encrypted() {
        passphrase_rows(app, &lib, window, cx)
    } else {
        (plain_passphrase_row(cx), None, (None, None))
    };
    // the whole row, whether it offers Set, Change or Encrypt: Show me and Search settings point at it either way
    let mut rows = vec![anchor("passphrase-set", row).into_any_element()];
    rows.extend(dialog);
    rows.extend(convert_rows(app, &lib, show, window, cx));
    rows.extend(verify_rows(app.verify.clone(), &lib, app.narrowings, cx));
    // the Security page's What does encryption protect? already links the encryption topic: one link per topic
    let title = crate::chrome::section_title("Security");
    Some(
        anchor(
            "security",
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(title)
                .child(boxed_list(None, rows, cx)),
        )
        .into_any_element(),
    )
}

/// The passphrase row and its dialog, while open (an encrypted library only); and for the Recovery key row, its
/// **Show the recovery key…** (with a passphrase) and that panel, while open.
fn passphrase_rows(
    app: &MezzotintApp,
    lib: &Arc<OpenLibrary>,
    window: &mut Window,
    cx: &mut Context<MezzotintApp>,
) -> (AnyElement, Option<AnyElement>, (Option<Button>, Option<AnyElement>)) {
    let lib = lib.clone();
    let env = app.env.clone();
    let state = window.use_keyed_state("security-state", cx, |window, cx| Security::new(&lib, env, window, cx));
    let s = state.read(cx);
    let (has, dialog, busy) = (s.has, s.dialog, s.busy);
    let (other_way, shown_key) = (s.other_way, s.shown_key.as_ref().map(|(_, k)| k.clone()));
    let (first, again, ask, message) = (s.first.clone(), s.again.clone(), s.ask.clone(), s.message.clone());

    let buttons: Vec<Button> = match has {
        None => vec![],
        Some(false) => vec![
            crate::chrome::row_action("passphrase-set", "Set a passphrase…")
                .on_click(on(&state, |s, w, cx| s.open(Some(Dialog::Set), w, cx))),
        ],
        Some(true) => vec![
            crate::chrome::row_action("passphrase-change", "Change passphrase…")
                .on_click(on(&state, |s, w, cx| s.open(Some(Dialog::Change), w, cx))),
            crate::chrome::row_action("passphrase-remove", "Remove…")
                .on_click(on(&state, |s, w, cx| s.open(Some(Dialog::Remove), w, cx))),
        ],
    };
    let status = match has {
        Some(true) => "Opens the library, here and from a backup",
        _ => "Unlock with a passphrase you can remember",
    };
    let row = list_row("row-Passphrase", cx)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child("Passphrase".test_text("Passphrase"))
                .child(meta(status, cx)),
        )
        .child(div().flex_none().flex().gap_2().children(buttons))
        .into_any_element();
    let show = (has == Some(true)).then(|| {
        crate::chrome::row_action("recovery-show", "Show the recovery key…")
            .on_click(on(&state, |s, w, cx| s.open(Some(Dialog::ShowKey), w, cx)))
    });
    let fields = Fields {
        first: &first,
        again: &again,
        ask: &ask,
        message,
        busy,
        other_way,
        shown_key,
    };
    let panel = dialog.map(|d| (d, panel(d, &state, fields, cx)));
    let (dialog, show_panel) = match panel {
        Some((Dialog::ShowKey, p)) => (None, Some(p)),
        p => (p.map(|(_, p)| p), None),
    };
    (row, dialog, (show, show_panel))
}

/// Whether a key other than the passphrase opens the library: the environment or a `.env` (`find_key`), or the
/// keychain's text.
fn other_key_opens(data_dir: &Path, env: &impl Fn(&str) -> Option<String>, keychain: Option<&str>) -> bool {
    let app_dir = data_dir.parent();
    let key = find_key(env, app_dir).or_else(|| Key::parse(keychain?).ok());
    passphrase::opens(data_dir, key.as_ref())
}

/// What the dialog shows, read from the section's state.
struct Fields<'a> {
    first: &'a Entity<InputState>,
    again: &'a Entity<InputState>,
    ask: &'a Entity<InputState>,
    message: Option<SharedString>,
    busy: bool,
    other_way: Option<bool>,
    shown_key: Option<SharedString>,
}

/// The small dialog under the row: two fields for Set and Change, one question for Remove, the passphrase and then
/// the key for Show the recovery key.
#[allow(clippy::too_many_lines)] // one element per line of each dialog, top to bottom
fn panel(dialog: Dialog, state: &Entity<Security>, f: Fields<'_>, cx: &App) -> AnyElement {
    let Fields {
        first,
        again,
        ask,
        message,
        busy,
        other_way,
        shown_key,
    } = f;
    let cancel = Button::new("passphrase-cancel")
        .label("Cancel")
        .ghost()
        .on_click(on(state, |s, w, cx| s.open(None, w, cx)));
    let body: Vec<AnyElement> = if dialog == Dialog::ShowKey {
        match shown_key {
            None => vec![
                meta("Type the passphrase to see the recovery key.", cx),
                Input::new(ask)
                    .id("recovery-pass")
                    .aria_label("Passphrase")
                    .mask_toggle()
                    .into_any_element(),
                button_row(vec![
                    cancel,
                    crate::chrome::button("recovery-show-confirm", crate::qa::Kind::Button)
                        .label("Show")
                        .primary()
                        .loading(busy)
                        .on_click(on(state, Security::show_key)),
                ]),
            ],
            Some(k) => vec![
                div().child("Recovery key".test_text("Recovery key")).into_any_element(),
                meta(crate::converting::RECOVERY_LINE, cx),
                // Copy beside the key it copies
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("recovery-key-text")
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .child(crate::chrome::path_box(k, cx)),
                    )
                    .child(
                        crate::chrome::button("recovery-copy", crate::qa::Kind::Button)
                            .label("Copy")
                            .ghost()
                            .on_click(on(state, |s, _, cx| s.copy_key(cx))),
                    )
                    .into_any_element(),
                button_row(vec![
                    Button::new("passphrase-cancel")
                        .label("Close")
                        .ghost()
                        .on_click(on(state, |s, w, cx| s.open(None, w, cx))),
                ]),
            ],
        }
    } else if dialog == Dialog::Remove {
        let only_way = other_way == Some(false);
        let mut body = vec![meta(if only_way { ONLY_WAY } else { REMOVE_WARNING }, cx)];
        let mut buttons = vec![cancel];
        if only_way {
            buttons.push(
                Button::new("passphrase-save-keychain")
                    .label("Save in keychain")
                    .outline()
                    .loading(busy)
                    .on_click(on(state, |s, _, cx| s.save_key(cx))),
            );
        }
        buttons.push(
            Button::new("passphrase-remove-confirm")
                .label("Remove passphrase")
                .danger()
                .loading(busy)
                .disabled(other_way != Some(true))
                .on_click(on(state, |s, _, cx| s.remove(cx))),
        );
        body.push(button_row(buttons));
        body
    } else {
        let title = if dialog == Dialog::Set {
            "Set a passphrase"
        } else {
            "Change passphrase"
        };
        vec![
            div().child(title.test_text(title)).into_any_element(),
            meta(crate::converting::PASS_HINT, cx),
            meta("It opens the library; the recovery key still opens it too.", cx),
            Input::new(first)
                .id("passphrase-new")
                .aria_label("New passphrase")
                .mask_toggle()
                .into_any_element(),
            Input::new(again)
                .id("passphrase-again")
                .aria_label("Type it again")
                .mask_toggle()
                .into_any_element(),
            button_row(vec![
                cancel,
                Button::new("passphrase-save")
                    .label("Save")
                    .primary()
                    .loading(busy)
                    .on_click(on(state, Security::save)),
            ]),
        ]
    };
    div()
        .id("passphrase-dialog")
        .test_support()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .children(body)
        .children(message.map(|m| {
            div()
                .id("passphrase-message")
                .test_support()
                .text_color(cx.theme().danger)
                .child(crate::chrome::text(m))
                .into_any_element()
        }))
        .into_any_element()
}

pub const NO_DAMAGE: &str = "Everything checked: no damage.";

/// One damaged file **Verify the library** found, with its gallery's title.
pub struct Found {
    /// The gallery folder, when the file is in a live gallery (not the Trash or Mezzotint's own files).
    pub gallery: Option<String>,
    /// Where it is, as Verify said (a gallery or `.trash/<entry>`): to ask again whether it is in sight.
    folder: Option<String>,
    pub title: String,
    pub file: String,
    /// Its place in its gallery's order, from 1, when it is a picture there: what the row names it by (review
    /// 2026-12-11 C5: a content id means nothing to anyone).
    pub position: Option<usize>,
    pub problem: Problem,
}

/// What Verify's summary says it found: the rows' own word when they share one problem, "pictures" when every one is
/// a picture (review 2026-12-11 C5: never "damaged" over rows that say "isn't encrypted").
#[must_use]
pub fn found_words(found: &[Found]) -> String {
    let n = found.len();
    let pictures = found
        .iter()
        .all(|f| f.gallery.is_some() && mezzotint_core::gallery::picture_name(&f.file));
    let what = if pictures {
        mezzotint_core::text::plural(n, "picture", "pictures")
    } else {
        mezzotint_core::text::plural(n, "file", "files")
    };
    let one = n == 1;
    let verb = match found.first().map(|f| f.problem) {
        Some(p) if found.iter().all(|f| f.problem == p) => match p {
            Problem::WontOpen | Problem::BadJson => {
                if one {
                    "doesn't open"
                } else {
                    "don't open"
                }
            }
            Problem::WrongName => {
                if one {
                    "doesn't match its name"
                } else {
                    "don't match their names"
                }
            }
            Problem::Unreadable => {
                if one {
                    "is unreadable"
                } else {
                    "are unreadable"
                }
            }
            Problem::NotSealed => {
                if one {
                    "isn't encrypted"
                } else {
                    "aren't encrypted"
                }
            }
            Problem::Unknown => {
                if one {
                    "wasn't made by Mezzotint"
                } else {
                    "weren't made by Mezzotint"
                }
            }
        },
        _ => "have problems",
    };
    format!("{what} {verb}")
}

/// What a damaged file's row says about it.
#[must_use]
pub fn problem_words(p: Problem) -> &'static str {
    match p {
        Problem::WontOpen | Problem::BadJson => "doesn't open",
        Problem::WrongName => "doesn't match its name",
        Problem::Unreadable => "unreadable",
        Problem::NotSealed => "isn't encrypted",
        Problem::Unknown => "wasn't made by Mezzotint",
    }
}

/// **Verify the library**: its run, then what it found. Kept while Settings shows it; leaving stops the run.
pub struct Verify {
    app: WeakEntity<MezzotintApp>,
    lib: Weak<OpenLibrary>,
    progress: Option<Arc<Progress>>,
    /// None until a run finishes.
    pub found: Option<Vec<Found>>,
    message: Option<SharedString>,
    poll: Option<gpui_kit::Task<()>>,
    /// The app's `narrowings` this section last saw: when the view narrows, the list is labelled again (a run
    /// carries on).
    narrowings: u64,
}

/// Whether Verify's gallery `g` (live, or `.trash/<entry>`) is out of sight: an entry that can't be asked about is.
fn out_of_sight(lib: &OpenLibrary, g: &str) -> bool {
    let name = g
        .strip_prefix(".trash/")
        .and_then(|d| mezzotint_core::trash::parse_trash_dir(d).map(|(_, n)| n))
        .unwrap_or(g);
    !lib.in_sight(name).unwrap_or(false)
}

impl Drop for Verify {
    fn drop(&mut self) {
        if let Some(p) = &self.progress {
            p.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

impl Verify {
    /// Held by the app while the library is open (not by Settings), so what a run found outlives the screen: the
    /// Galleries banner counts it and its Review comes back here.
    #[must_use]
    pub fn new(app: WeakEntity<MezzotintApp>, lib: Weak<OpenLibrary>, narrowings: u64) -> Self {
        Verify {
            app,
            lib,
            progress: None,
            found: None,
            message: None,
            poll: None,
            narrowings,
        }
    }

    /// Whether this is the check of `lib` (another library opened since makes a new one).
    #[must_use]
    pub fn of(&self, lib: &Arc<OpenLibrary>) -> bool {
        std::ptr::eq(self.lib.as_ptr(), Arc::as_ptr(lib))
    }

    /// How many damaged files the last finished run found and are still listed (none while one runs).
    #[must_use]
    pub fn needs_attention(&self) -> usize {
        self.found.as_ref().map_or(0, Vec::len)
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        if self.progress.is_some() {
            return;
        }
        // a new run's findings show on Galleries again, even after the last banner was dismissed
        if let Some(app) = self.app.upgrade() {
            app.update(cx, |app, _| app.verify_banner_off = false);
        }
        let Some(lib) = self.lib.upgrade() else { return };
        let progress = Arc::new(Progress::default());
        let asked_at = self.narrowings;
        self.progress = Some(progress.clone());
        self.found = None;
        self.message = None;
        self.poll = Some(crate::backup_settings::poll(cx));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let p = progress.clone();
            let got = cx
                .background_spawn(async move {
                    let damaged = lib.verify(&p)?;
                    let titles: std::collections::HashMap<String, String> = lib
                        .galleries()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|g| (g.name, g.title))
                        .collect();
                    Ok::<_, mezzotint_core::paths::LibraryError>(damaged.map(|list| {
                        // each gallery's order read once, for the rows' "picture 3"
                        let mut orders: std::collections::HashMap<String, Vec<String>> =
                            std::collections::HashMap::new();
                        list.into_iter()
                            .map(|d| {
                                let live = d.gallery.clone().filter(|g| titles.contains_key(g));
                                // a gallery out of sight (live or in the Trash): no title, no folder name, nothing
                                // to open; the damage is still listed
                                let out = |g: &str| out_of_sight(&lib, g);
                                let title = match (&live, &d.gallery) {
                                    (Some(g), _) => titles[g].clone(),
                                    (None, Some(g)) if out(g) => crate::out_of_sight::HIDDEN_GALLERY.into(),
                                    (None, Some(g)) => format!("{g} (in the Trash)"),
                                    (None, None) => "Mezzotint's own files".into(),
                                };
                                let position = live.as_ref().and_then(|g| {
                                    let order = orders.entry(g.clone()).or_insert_with(|| {
                                        lib.pictures(g)
                                            .unwrap_or_default()
                                            .into_iter()
                                            .map(|p| p.file)
                                            .collect()
                                    });
                                    order.iter().position(|f| *f == d.file).map(|i| i + 1)
                                });
                                Found {
                                    gallery: live,
                                    folder: d.gallery,
                                    title,
                                    file: d.file,
                                    position,
                                    problem: d.problem,
                                }
                            })
                            .collect()
                    }))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.progress = None;
                v.poll = None;
                match got {
                    Ok(Some(found)) => {
                        v.found = Some(found);
                        // labelled under a wider view than shows now: again before it is drawn
                        if v.narrowings != asked_at {
                            v.narrowed(v.narrowings, cx);
                        }
                    }
                    Ok(None) => v.message = Some("Stopped.".into()),
                    Err(e) => v.message = Some(crate::backup_settings::plain(&e).into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The view narrowed (`narrowings` now): the list goes at once and comes back with every gallery now out of sight
    /// unnamed (as a run labels one); a running check carries on.
    fn narrowed(&mut self, narrowings: u64, cx: &mut Context<Self>) {
        self.narrowings = narrowings;
        let Some(found) = self.found.take() else { return };
        let Some(lib) = self.lib.upgrade() else { return };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let found = cx
                .background_spawn(async move {
                    found
                        .into_iter()
                        .map(|mut f| {
                            if f.folder.as_deref().is_some_and(|g| out_of_sight(&lib, g)) {
                                f.gallery = None;
                                f.title = crate::out_of_sight::HIDDEN_GALLERY.into();
                            }
                            f
                        })
                        .collect()
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                // narrowed again, or a new run meanwhile: this one is stale
                if v.narrowings == narrowings && v.progress.is_none() && v.found.is_none() {
                    v.found = Some(found);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &self.progress {
            p.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        cx.notify();
    }

    /// **Set aside**: the picture to the Trash through the app's one edit path, so it undoes.
    fn set_aside(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(found) = &mut self.found else { return };
        if i >= found.len() {
            return;
        }
        let Some(gallery) = found[i].gallery.clone() else {
            return;
        };
        let f = found.remove(i);
        if let Some(app) = self.app.upgrade() {
            app.update(cx, |app, cx| {
                app.apply_edit(mezzotint_core::edits::Edit::SetAside(vec![(gallery, f.file)]), cx);
            });
        }
        cx.notify();
    }

    fn open_gallery(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(gallery) = self
            .found
            .as_ref()
            .and_then(|f| f.get(i))
            .and_then(|f| f.gallery.clone())
        else {
            return;
        };
        if let Some(app) = self.app.upgrade() {
            app.update(cx, |app, cx| app.go(crate::app::Screen::Gallery(gallery), cx));
        }
    }
}

/// **Verify the library**, with its results under it: the app's `Verify` (made here the first time).
fn verify_rows(
    held: Option<Entity<Verify>>,
    lib: &Arc<OpenLibrary>,
    narrowings: u64,
    cx: &mut Context<MezzotintApp>,
) -> Vec<AnyElement> {
    let (weak_app, weak_lib) = (cx.weak_entity(), Arc::downgrade(lib));
    let state = held.unwrap_or_else(|| cx.new(|_| Verify::new(weak_app, weak_lib, narrowings)));
    if state.read(cx).narrowings != narrowings {
        state.update(cx, |v, cx| v.narrowed(narrowings, cx));
    }
    let v = state.read(cx);
    let running = v.progress.as_ref().map(|p| {
        (
            p.done.load(std::sync::atomic::Ordering::SeqCst),
            p.total.load(std::sync::atomic::Ordering::SeqCst),
        )
    });
    let status: SharedString = match (running, &v.found, &v.message) {
        (Some((done, total)), ..) => format!("Checking: {done} of {total} files").into(),
        (None, _, Some(m)) => m.clone(),
        (None, Some(f), None) if f.is_empty() => NO_DAMAGE.into(),
        (None, Some(f), None) => found_words(f).into(),
        _ => "Opens every file and checks it is what its name says".into(),
    };
    let button = if running.is_some() {
        crate::chrome::row_action("verify-stop", "Stop").on_click(verify_on(&state, Verify::stop))
    } else {
        crate::chrome::row_action("verify-run", "Verify the library").on_click(verify_on(&state, Verify::run))
    };
    let row = list_row("row-verify", cx)
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child("Verify the library".test_text("Verify the library"))
                .child(div().id("verify-status").test_support().child(meta(status, cx))),
        )
        .child(anchor("verify-run", button))
        .into_any_element();
    let mut rows = vec![row];
    for (i, f) in v.found.iter().flatten().enumerate() {
        let mut buttons = Vec::new();
        if f.gallery.is_some() {
            if mezzotint_core::gallery::picture_name(&f.file) {
                buttons.push(
                    crate::chrome::row_action(("verify-set-aside", i), "Move to Trash")
                        .on_click(verify_on(&state, move |v, cx| v.set_aside(i, cx))),
                );
            }
            buttons.push(
                crate::chrome::row_action(("verify-open", i), "Open gallery")
                    .on_click(verify_on(&state, move |v, cx| v.open_gallery(i, cx))),
            );
        }
        rows.push(
            list_row(SharedString::from(format!("verify-row-{i}")), cx)
                .test_support()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(div().truncate().child(crate::chrome::text(f.title.clone())))
                        // "picture 3", its place in the gallery, where it has one; the file's name only otherwise
                        .child(meta(
                            format!(
                                "{}: {}",
                                f.position.map_or_else(|| f.file.clone(), |n| format!("picture {n}")),
                                problem_words(f.problem)
                            ),
                            cx,
                        )),
                )
                .child(div().flex().gap_2().children(buttons))
                .into_any_element(),
        );
    }
    rows
}

fn verify_on(
    state: &Entity<Verify>,
    f: impl Fn(&mut Verify, &mut Context<Verify>) + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, _, cx| state.update(cx, |v, cx| f(v, cx))
}

#[cfg(test)]
mod tests {
    use super::{Found, Problem, found_words};

    fn found(gallery: Option<&str>, file: &str, problem: Problem) -> Found {
        Found {
            gallery: gallery.map(str::to_string),
            folder: gallery.map(str::to_string),
            title: String::new(),
            file: file.into(),
            position: None,
            problem,
        }
    }

    /// The summary says what the rows say (review 2026-12-11 C5), "pictures" only when every row is one.
    #[test]
    fn found_words_table() {
        let pic = |p| found(Some("beta"), "1f7eb8ee4f43.png", p);
        assert_eq!(found_words(&[pic(Problem::NotSealed)]), "1 picture isn't encrypted");
        assert_eq!(
            found_words(&[pic(Problem::NotSealed), pic(Problem::NotSealed)]),
            "2 pictures aren't encrypted"
        );
        assert_eq!(found_words(&[pic(Problem::WontOpen)]), "1 picture doesn't open");
        assert_eq!(
            found_words(&[pic(Problem::WontOpen), found(None, "index.db", Problem::WontOpen)]),
            "2 files don't open"
        );
        assert_eq!(
            found_words(&[pic(Problem::NotSealed), pic(Problem::WrongName)]),
            "2 pictures have problems"
        );
    }
}
