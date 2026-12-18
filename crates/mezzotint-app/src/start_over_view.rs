//! Start over in the window (ADR 0028): the dialog from the end of Settings › About and the palette, and the steps
//! outside the data folder that only the window can take (this library's keychain entries, the presence-checked
//! item, `desktop.json` and start at login). Core's `start_over` plans and removes; nothing here removes a library
//! file.
//!
//! The dialog lists what goes and what stays from core's `plan` (read off the UI thread, again whenever a tick
//! changes it), and its button enables only once the owner types `start over` (`delete everything` with the
//! galleries ticked); an encrypted library also asks for its passphrase or key, and **Forget the key too** for the
//! key itself. It never acts alone: confirming hands the plan to `MezzotintApp::begin_start_over`, which closes the
//! library as a lock does before anything goes. The cover, the panic key and a lock close it with nothing removed.
//!
//! The same dialog is Key needed's **Delete this library…** when the key is lost (ADR 0028 amended 2026-12-22,
//! `StartOverDialog::key_lost`): no library is open, the plan is core's `plan_key_lost` (read with no key), nothing
//! is ticked or asked but `delete everything`, and confirming runs the same steps.

use crate::chrome;
use crate::startup::{self, KEYCHAIN_NEXT_URL, KEYCHAIN_URL, Typed};
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, ElementId, Entity, EventEmitter, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, WeakEntity, Window, div, rems,
};
use mezzotint_core::gallery::size_label;
use mezzotint_core::key::{Key, KeyState, key_state};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::start_over::{KEY_LOST, Options, Plan, Why};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Weak;
use zeroize::Zeroizing;

/// The phrase typed to start over, and to delete everything with the galleries ticked.
pub const PHRASE: &str = "start over";
pub const PHRASE_ALL: &str = "delete everything";
/// The answer for a passphrase or key that doesn't open the library.
pub const WRONG_SECRET: &str = "That passphrase or recovery key doesn't open this library";
/// **Forget the key too** needs the key itself: afterwards only the key opens the galleries kept.
pub const NEEDS_KEY: &str =
    "Type the recovery key itself, not the passphrase: afterwards only the recovery key opens these galleries";
/// The secret field's placeholder: either opens the library, unless **Forget the key too** wants the key itself
/// (review 2026-12-02: "Passphrase or key" under "not the passphrase" said both).
pub const SECRET_HINT: &str = "Passphrase or recovery key";
pub const KEY_HINT: &str = "Recovery key";
/// Refused while a plugin call runs (ADR 0028, step 1).
pub const PLUGIN_RUNS: &str = "A plugin is running: wait for it to finish, or stop it, first";
/// What stays outside the data folder, said in one line (decision 3.5).
pub const PROGRAM_STAYS: &str = "Mezzotint itself and its menu entry stay: mezzotint --uninstall-desktop or your package \
                                 manager removes them.";

/// What the dialog asks of the app.
pub enum StartOverEvent {
    /// Cancel, Esc or a click outside: nothing removed.
    Cancel,
    /// **Back up…**: Settings › Backup, the dialog closed.
    BackUp,
    /// Confirmed, the phrase typed and the secret checked: the app carries the plan out.
    Confirm(Box<Plan>),
}

/// Where the plan is read from.
enum Source {
    /// The open library, weakly: a plan read holds it only while it reads, so a lock lets it go at once.
    Open(Weak<OpenLibrary>),
    /// Key needed with the key lost: the folder alone, read with no key (`start_over::plan_key_lost`).
    KeyLost(crate::app::Env),
}

/// Key needed's **Delete this library…** dialog: what it does, in one paragraph.
pub const KEY_LOST_INTRO: &str = "Mezzotint deletes this library without opening it: every gallery, the Trash, the \
                                  key's places and everything Mezzotint made for it but your site definitions. Then \
                                  it opens as on a first start. Anything it doesn't recognise stays, listed below.";

pub struct StartOverDialog {
    data_dir: PathBuf,
    source: Source,
    pub encrypted: bool,
    pub options: Options,
    /// The last plan read for these options; None until the first read lands.
    pub plan: Option<Result<Plan, String>>,
    /// The read under way (a newer tick's wins).
    reading: u64,
    pub phrase: Entity<InputState>,
    /// The passphrase or key (an encrypted library only), made anew after each check.
    pub secret: Option<Entity<InputState>>,
    pub message: Option<SharedString>,
    /// The secret is being checked (Argon2, off the UI thread).
    pub checking: bool,
    /// What had the keyboard before it opened.
    pub back: Option<FocusHandle>,
    _phrase_watch: Subscription,
    secret_watch: Option<Subscription>,
    /// The secret field's placeholder now (`SECRET_HINT` or `KEY_HINT`).
    pub secret_hint: &'static str,
    /// The phrase field's placeholder now: it follows **Also remove the galleries** (`phrase_wanted`).
    pub phrase_hint: &'static str,
    /// **Show the files** is open: what goes listed file by file under its groups.
    pub show_files: bool,
}

impl EventEmitter<StartOverEvent> for StartOverDialog {}

fn phrase_field(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<StartOverDialog>,
) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let watch = cx.subscribe_in(&input, window, |v, _, e: &InputEvent, window, cx| match e {
        InputEvent::PressEnter { .. } => v.confirm(window, cx),
        InputEvent::Change => cx.notify(),
        _ => {}
    });
    (input, watch)
}

fn secret_field(window: &mut Window, cx: &mut Context<StartOverDialog>) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(SECRET_HINT));
    let watch = cx.subscribe_in(&input, window, |v, _, e: &InputEvent, window, cx| match e {
        InputEvent::PressEnter { .. } => v.confirm(window, cx),
        InputEvent::Change => cx.notify(),
        _ => {}
    });
    (input, watch)
}

impl StartOverDialog {
    pub fn new(
        lib: &std::sync::Arc<OpenLibrary>,
        encrypted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let source = Source::Open(std::sync::Arc::downgrade(lib));
        Self::made(lib.paths().data_dir.clone(), source, encrypted, window, cx)
    }

    /// Key needed's **Delete this library…**: the key lost, no library open. Only the phrase is asked.
    pub fn key_lost(data_dir: PathBuf, env: crate::app::Env, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::made(data_dir, Source::KeyLost(env), false, window, cx)
    }

    /// The dialog in either mode: an encrypted open library also asks for its secret.
    fn made(data_dir: PathBuf, source: Source, encrypted: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let back = window.focused(cx);
        let lost = matches!(source, Source::KeyLost(_));
        let (phrase, phrase_watch) = phrase_field(if lost { PHRASE_ALL } else { PHRASE }, window, cx);
        let (secret, secret_watch) = if encrypted {
            let (s, w) = secret_field(window, cx);
            (Some(s), Some(w))
        } else {
            (None, None)
        };
        // the keyboard starts where the owner types first: the secret, else the phrase
        secret
            .as_ref()
            .unwrap_or(&phrase)
            .update(cx, |s, cx| s.focus(window, cx));
        let mut dialog = StartOverDialog {
            data_dir,
            source,
            encrypted,
            options: if lost { KEY_LOST } else { Options::default() },
            plan: None,
            reading: 0,
            phrase,
            secret,
            message: None,
            checking: false,
            back,
            _phrase_watch: phrase_watch,
            secret_watch,
            secret_hint: SECRET_HINT,
            phrase_hint: if lost { PHRASE_ALL } else { PHRASE },
            show_files: false,
        };
        dialog.read_plan(cx);
        dialog
    }

    /// Key needed's **Delete this library…** (the key lost), rather than Start over on an open library.
    #[must_use]
    pub fn is_key_lost(&self) -> bool {
        matches!(self.source, Source::KeyLost(_))
    }

    /// The phrase the button waits for.
    #[must_use]
    pub fn phrase_wanted(&self) -> &'static str {
        if self.options.galleries { PHRASE_ALL } else { PHRASE }
    }

    /// **Forget the key too** applies: an encrypted library whose galleries stay.
    #[must_use]
    pub fn offers_forget_key(&self) -> bool {
        self.encrypted && !self.options.galleries
    }

    /// The secret must be the key itself, not the passphrase.
    #[must_use]
    pub fn needs_key_text(&self) -> bool {
        self.offers_forget_key() && self.options.forget_key
    }

    /// The plan read for the options shown, when it can be carried out (no refusal, no link).
    #[must_use]
    pub fn ready_plan(&self) -> Option<&Plan> {
        match &self.plan {
            Some(Ok(p)) if p.refused.is_empty() && p.options() == self.effective() => Some(p),
            _ => None,
        }
    }

    /// Whether the button may be pressed: a plan to carry out, the phrase typed, and (encrypted) something in the
    /// secret field.
    #[must_use]
    pub fn ready(&self, cx: &gpui_kit::App) -> bool {
        let typed = self.phrase.read(cx).value().trim().to_lowercase();
        let secret = self.secret.as_ref().is_none_or(|s| !s.read(cx).value().is_empty());
        self.ready_plan().is_some() && typed == self.phrase_wanted() && secret && !self.checking
    }

    /// The options as core reads them: forgetting the key means nothing for a plain library.
    fn effective(&self) -> Options {
        if self.is_key_lost() {
            return KEY_LOST;
        }
        Options {
            forget_key: self.offers_forget_key() && self.options.forget_key,
            ..self.options
        }
    }

    /// Reads the plan for the options shown, off the UI thread; an older read landing later is dropped.
    fn read_plan(&mut self, cx: &mut Context<Self>) {
        self.reading += 1;
        let ticket = self.reading;
        let options = self.effective();
        let lib = match &self.source {
            Source::Open(lib) => lib.clone(),
            Source::KeyLost(env) => {
                let (dir, env) = (self.data_dir.clone(), env.clone());
                return Self::read_with(ticket, cx, move || {
                    mezzotint_core::start_over::plan_key_lost(&dir, &|k: &str| env(k))
                        .map_err(|e| sentence(&e.to_string()))
                });
            }
        };
        Self::read_with(ticket, cx, move || {
            let lib = lib.upgrade().ok_or_else(|| "The library closed".to_string())?;
            let paths = lib.paths().clone();
            let key = mezzotint_core::passphrase::key_text(&lib).and_then(|t| Key::parse(&t).ok());
            drop(lib);
            mezzotint_core::start_over::plan_while_open(&paths, key.as_ref(), options)
                .map_err(|e| sentence(&e.to_string()))
        });
    }

    /// Runs a plan read off the UI thread; the answer lands only while `ticket` is still the newest read.
    fn read_with(ticket: u64, cx: &mut Context<Self>, read: impl FnOnce() -> Result<Plan, String> + Send + 'static) {
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { read() }).await;
            let _ = this.update(cx, |v, cx| {
                if v.reading == ticket {
                    v.plan = Some(got);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A tick changed: the lists are read again for it.
    pub fn set_options(&mut self, options: Options, cx: &mut Context<Self>) {
        if options == self.options {
            return;
        }
        // the phrase changes with the galleries: what was typed for the other one doesn't carry over
        if options.galleries != self.options.galleries {
            self.message = None;
        }
        self.options = options;
        // a secret still being checked was for the plan before this tick: its answer confirms nothing
        self.checking = false;
        self.read_plan(cx);
        cx.notify();
    }

    /// The button, or Enter in a field: once ready, the secret (if any) is checked off the UI thread, its field made
    /// anew, and the plan handed to the app.
    pub fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ready(cx) {
            return;
        }
        let Some(plan) = self.ready_plan().cloned() else { return };
        let Some(secret) = &self.secret else {
            cx.emit(StartOverEvent::Confirm(Box::new(plan)));
            return;
        };
        let typed = Zeroizing::new(secret.read(cx).value().to_string());
        let (input, watch) = secret_field(window, cx);
        input.update(cx, |s, cx| s.focus(window, cx));
        let ticket = input.entity_id();
        self.secret = Some(input);
        self.secret_watch = Some(watch);
        self.secret_hint = SECRET_HINT;
        self.checking = true;
        self.message = None;
        let (dir, needs_key) = (self.data_dir.clone(), self.needs_key_text());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let answer = cx
                .background_spawn(async move { check_secret(&dir, &typed, needs_key) })
                .await;
            let _ = this.update(cx, |v, cx| {
                // a tick or another try since: this answer is the gone field's
                if v.secret.as_ref().map(gpui_kit::Entity::entity_id) != Some(ticket) || !v.checking {
                    return;
                }
                v.checking = false;
                match answer {
                    Ok(()) => cx.emit(StartOverEvent::Confirm(Box::new(plan))),
                    Err(m) => v.message = Some(m.into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The app refused (a plugin call runs): said in the dialog, nothing removed.
    pub fn refuse(&mut self, why: &'static str, cx: &mut Context<Self>) {
        self.message = Some(why.into());
        cx.notify();
    }
}

/// Whether `typed` opens the library at `data_dir`: as Key needed takes it (a key or the passphrase), or, with
/// `needs_key`, only as the key itself.
fn check_secret(data_dir: &Path, typed: &str, needs_key: bool) -> Result<(), &'static str> {
    let fits = |k: &Key| key_state(data_dir, Some(k)) == KeyState::Ok;
    if needs_key {
        return match Key::parse(typed.trim()) {
            Ok(k) if fits(&k) => Ok(()),
            _ => Err(NEEDS_KEY),
        };
    }
    match startup::typed_key(data_dir, typed) {
        Typed::Key(k) if fits(&k) => Ok(()),
        _ => Err(WRONG_SECRET),
    }
}

/// A core error's words, starting with a capital.
fn sentence(text: &str) -> String {
    let mut c = text.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// Why a kept entry stays, in the dialog's words.
#[must_use]
pub fn why_words(why: Why) -> &'static str {
    match why {
        Why::Galleries => "Your galleries",
        Why::Key => "Keeps the key working",
        Why::SiteDefinitions => "Your site definitions",
        Why::NotOurs => "Not Mezzotint's",
    }
}

/// The groups what goes is listed in, in this order (review 2026-12-11, C6): the files behind **Show the files**.
pub const GROUPS: [&str; 4] = [
    "The index, settings and caches",
    "Thumbnails",
    "Galleries",
    "Other files",
];

/// The group (an index into `GROUPS`) of a path that goes, by its first part inside the data folder: Mezzotint's own
/// folder, the thumbnails, the galleries and what belongs to them; anything else (a custom folder outside) is other.
#[must_use]
pub fn group_of(path: &Path, data_dir: &Path) -> usize {
    let first = path
        .strip_prefix(data_dir)
        .ok()
        .and_then(|p| p.components().next())
        .and_then(|c| c.as_os_str().to_str());
    match first {
        Some("mezzotint") => 0,
        Some("thumbs") => 1,
        Some("images" | "collections.json" | "key-check") => 2,
        _ => 3,
    }
}

/// Each group that has something in it: its name, the files it holds and their bytes.
#[must_use]
pub fn groups(remove: &[mezzotint_core::start_over::Entry], data_dir: &Path) -> Vec<(&'static str, u64, u64)> {
    let mut sums = [(0u64, 0u64, false); GROUPS.len()];
    for e in remove {
        let g = &mut sums[group_of(&e.path, data_dir)];
        *g = (g.0 + e.files, g.1 + e.bytes, true);
    }
    GROUPS
        .iter()
        .zip(sums)
        .filter(|(_, (.., any))| *any)
        .map(|(name, (files, bytes, _))| (*name, files, bytes))
        .collect()
}

/// A path as the dialog names it: inside the data folder by its place there, else in full.
fn named(path: &Path, data_dir: &Path) -> String {
    path.strip_prefix(data_dir)
        .map_or_else(|_| path.display().to_string(), |p| p.display().to_string())
}

impl StartOverDialog {
    fn rows(&self, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>, Vec<AnyElement>, Option<String>) {
        let Some(Ok(plan)) = &self.plan else {
            return (Vec::new(), Vec::new(), Vec::new(), None);
        };
        // read-only rows: no hover, nothing to click
        let row = |id: ElementId, name: String, right: String, cx: &mut Context<Self>| {
            div()
                .id(id)
                .test_support()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .px_3()
                .py_1()
                .child(div().min_w_0().truncate().child(chrome::text(name)))
                .child(chrome::meta(right, cx))
                .into_any_element()
        };
        // groups with their sizes; the files themselves only behind Show the files
        let mut goes: Vec<AnyElement> = groups(&plan.remove, &self.data_dir)
            .into_iter()
            .enumerate()
            .map(|(i, (name, files, bytes))| {
                let size = format!(
                    "{}, {}",
                    mezzotint_core::text::plural(usize::try_from(files).unwrap_or(usize::MAX), "file", "files"),
                    size_label(bytes)
                );
                row(("start-over-group", i).into(), name.to_string(), size, cx)
            })
            .collect();
        if self.show_files {
            goes.extend(plan.remove.iter().enumerate().map(|(i, e)| {
                row(
                    ("start-over-goes", i).into(),
                    named(&e.path, &self.data_dir),
                    size_label(e.bytes),
                    cx,
                )
            }));
        }
        let stays = plan
            .keep
            .iter()
            .enumerate()
            .map(|(i, k)| {
                row(
                    ("start-over-stays", i).into(),
                    named(&k.entry.path, &self.data_dir),
                    // `key-check` stays with the galleries but is what checks the key: say so
                    if k.entry.path.file_name().is_some_and(|n| n == "key-check") {
                        why_words(Why::Key)
                    } else {
                        why_words(k.why)
                    }
                    .to_string(),
                    cx,
                )
            })
            .collect();
        let refused = plan
            .refused
            .iter()
            .map(|p| chrome::text(named(p, &self.data_dir)).into_any_element())
            .collect();
        let total = format!(
            "{}, {}",
            mezzotint_core::text::plural(plan.remove.len(), "item goes", "items go"),
            size_label(plan.bytes)
        );
        (goes, stays, refused, Some(total))
    }

    fn tick(
        id: &'static str,
        label: &'static str,
        on: bool,
        set: fn(&mut Options, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        crate::qa::note(&id.into(), crate::qa::Kind::Toggle, None);
        Checkbox::new(id)
            .checked(on)
            .label(label)
            .on_click(cx.listener(move |v, on: &bool, _, cx| {
                let mut o = v.options;
                set(&mut o, *on);
                v.set_options(o, cx);
            }))
            .into_any_element()
    }
}

impl Render for StartOverDialog {
    #[allow(clippy::too_many_lines)] // the dialog top to bottom: lists, ticks, the warning, the fields, the buttons
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(secret) = &self.secret {
            let hint = if self.needs_key_text() { KEY_HINT } else { SECRET_HINT };
            if self.secret_hint != hint {
                secret.update(cx, |s, cx| s.set_placeholder(hint, window, cx));
                self.secret_hint = hint;
            }
        }
        let wanted = self.phrase_wanted();
        if self.phrase_hint != wanted {
            self.phrase.update(cx, |s, cx| s.set_placeholder(wanted, window, cx));
            self.phrase_hint = wanted;
        }
        let theme = cx.theme().clone();
        let (goes, stays, refused, total) = self.rows(cx);
        let problem = match &self.plan {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        };
        let reading = self.plan.is_none();
        let all = self.options.galleries;
        let ready = self.ready(cx);
        // every row drawn at its height, never a short box of its own inside the dialog's scroll (review 2026-12-11
        // L2: five of seven rows hid there); the dialog scrolls as a whole
        let list = |id: &'static str, rows: Vec<AnyElement>, cx: &mut Context<Self>| {
            div()
                .id(id)
                .test_support()
                .flex_shrink_0()
                .child(chrome::dialog_list(None, rows, cx))
        };
        let key_lost = self.is_key_lost();
        // the key lost: nothing to tick, everything goes
        let mut ticks = if key_lost {
            Vec::new()
        } else {
            vec![
                Self::tick(
                    "start-over-sites",
                    "Also remove my site definitions",
                    self.options.site_definitions,
                    |o, on| o.site_definitions = on,
                    cx,
                ),
                Self::tick(
                    "start-over-galleries",
                    "Delete every picture in this library",
                    all,
                    |o, on| o.galleries = on,
                    cx,
                ),
            ]
        };
        if self.offers_forget_key() {
            ticks.push(Self::tick(
                "start-over-forget-key",
                "Forget the key too",
                self.options.forget_key,
                |o, on| o.forget_key = on,
                cx,
            ));
        }
        let secret = self.secret.clone().map(|s| {
            let label = if self.needs_key_text() {
                "Type the recovery key (not the passphrase): afterwards only the recovery key opens these galleries."
            } else {
                "Type the library's passphrase or recovery key."
            };
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(chrome::text(label))
                .child(div().id("start-over-secret").child(Input::new(&s)).test_support())
                .into_any_element()
        });
        let message = self.message.clone().map(|m| {
            div()
                .id("start-over-message")
                .test_support()
                .text_color(theme.danger)
                .child(chrome::text(m))
        });
        // no library open to back up when the key is lost
        let back_up = (!key_lost).then(|| {
            chrome::button("start-over-backup", crate::qa::Kind::Button)
                .label("Back up…")
                .outline()
                .small()
                .on_click(cx.listener(|_, _, _, cx| cx.emit(StartOverEvent::BackUp)))
        });
        let (title, intro, button) = if key_lost {
            ("Delete this library", KEY_LOST_INTRO, "Delete this library")
        } else {
            (
                "Start over",
                "Mezzotint forgets this library and itself, then opens as on a first start. Your pictures stay \
                 unless you tick Delete every picture in this library.",
                if all { "Delete everything" } else { "Start over" },
            )
        };
        let cancel = chrome::button("start-over-cancel", crate::qa::Kind::Button)
            .label("Cancel")
            .outline()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(StartOverEvent::Cancel)));
        let confirm = chrome::button("start-over-confirm", crate::qa::Kind::Button)
            .label(button)
            .danger()
            .loading(self.checking)
            .disabled(!ready)
            .on_click(cx.listener(|v, _, window, cx| v.confirm(window, cx)));
        div()
            .id("start-over-backdrop")
            .test_support()
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(StartOverEvent::Cancel);
                }),
            )
            // a centred modal over a scrim, never a popover pinned to the top: it decides about the whole library
            // (review 2026-12-11 L3)
            .bg(crate::tour_view::scrim_colour(theme.overlay))
            .flex()
            .items_center()
            .justify_center()
            .p(rems(2.))
            .child(
                div()
                    .id("start-over-dialog")
                    .test_support()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .capture_key_down(cx.listener(|_, e: &KeyDownEvent, _, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            cx.emit(StartOverEvent::Cancel);
                        }
                    }))
                    .w(rems(34.))
                    .max_w_full()
                    .max_h_full()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .map(|d| crate::chrome::dialog_card(d, cx))
                    .child(crate::chrome::section_title(title))
                    // only the middle scrolls: the title and the buttons stay in view however long the lists get
                    .child(
                        div()
                            .id("start-over-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(chrome::text(intro))
                            .when(reading, |d| d.child(chrome::meta("Reading what Mezzotint made…", cx)))
                            .when_some(problem, |d, p| {
                                d.child(div().text_color(theme.danger).child(chrome::text(p)))
                            })
                            .when_some(total, |d, t| {
                                let open = self.show_files;
                                // the disclosure above the list, so opening it never moves it
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(chrome::section_title(t))
                                        .child(
                                            chrome::button("start-over-show-files", crate::qa::Kind::Toggle)
                                                .label(if open { "Hide the files" } else { "Show the files" })
                                                .small()
                                                .ghost()
                                                .selected(open)
                                                .on_click(cx.listener(|v, _, window, cx| {
                                                    v.show_files = !v.show_files;
                                                    // the keyboard stays where the owner types, so Esc still closes
                                                    v.secret
                                                        .as_ref()
                                                        .unwrap_or(&v.phrase)
                                                        .update(cx, |s, cx| s.focus(window, cx));
                                                    cx.notify();
                                                })),
                                        ),
                                )
                                .child(list("start-over-goes", goes, cx))
                            })
                            .when(!stays.is_empty(), |d| {
                                d.child(chrome::section_title("What stays"))
                                    .child(list("start-over-stays", stays, cx))
                            })
                            .when(!refused.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("start-over-links")
                                        .test_support()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .text_color(theme.danger)
                                        .child(chrome::text(
                                            "Mezzotint won't remove through a link: remove these yourself.",
                                        ))
                                        .children(refused),
                                )
                            })
                            .child(chrome::meta(PROGRAM_STAYS, cx))
                            .when(!ticks.is_empty(), |d| {
                                d.child(div().flex().flex_col().gap_2().children(ticks))
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_wrap()
                                    .child(chrome::text(if key_lost {
                                        "This can't be undone."
                                    } else {
                                        "This can't be undone. Back up first?"
                                    }))
                                    .children(back_up),
                            )
                            .children(secret)
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    // the phrase in bold, so it reads as the thing to type, not part of the sentence
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap_1()
                                            .child(chrome::text("Type"))
                                            .child(div().font_weight(FontWeight::SEMIBOLD).child(chrome::text(wanted)))
                                            .child(chrome::text("to confirm.")),
                                    )
                                    .child(
                                        div()
                                            .id("start-over-phrase")
                                            .child(Input::new(&self.phrase))
                                            .test_support(),
                                    ),
                            )
                            .children(message),
                    )
                    .child(div().flex().justify_end().gap_2().child(cancel).child(confirm)),
            )
    }
}

// ---- the steps outside the data folder ----

/// This library's keychain entries, by the id the plan read before anything went: `mezzotint://library-key/<id>`
/// and `…-next/<id>`. Never another library's (ADR 0016).
#[must_use]
pub fn keychain_urls(library_id: Option<&str>) -> Vec<String> {
    library_id.map_or_else(Vec::new, |id| {
        vec![format!("{KEYCHAIN_URL}/{id}"), format!("{KEYCHAIN_NEXT_URL}/{id}")]
    })
}

/// Removes this library's keychain entries and, where there is one, the presence-checked item (best effort, each
/// idempotent).
pub async fn forget_keychain(library_id: Option<String>, cx: &mut AsyncApp) {
    for url in keychain_urls(library_id.as_deref()) {
        crate::app::delete_keychain_at(&url, cx).await;
    }
    // only where Mezzotint saves one (`save_key_in_keychain`'s own gate)
    if crate::unlock::available() && cx.background_spawn(async { crate::unlock::forget() }).await.is_err() {
        eprintln!("mezzotint: the keychain didn't remove the item for unlocking after a lock");
    }
}

/// The per-user files Start over removes before the data folder: `desktop.json` and the start-at-login file when it
/// carries our mark (`background::forget`). The remembered folder is `paths::forget_data_dir`, last.
pub fn forget_desktop(env: &impl Fn(&str) -> Option<String>) -> io::Result<()> {
    crate::background::forget(env)
}

#[cfg(test)]
mod tests {
    use super::{GROUPS, group_of, groups, keychain_urls, sentence};
    use mezzotint_core::start_over::Entry;
    use std::path::{Path, PathBuf};

    #[test]
    fn what_goes_is_grouped() {
        let data = Path::new("/lib");
        let e = |p: &str, files, bytes| Entry {
            path: PathBuf::from(p),
            bytes,
            files,
        };
        assert_eq!(group_of(Path::new("/lib/mezzotint/index.db-wal"), data), 0);
        assert_eq!(group_of(Path::new("/lib/thumbs"), data), 1);
        assert_eq!(group_of(Path::new("/lib/images/86fdf4d984"), data), 2);
        assert_eq!(group_of(Path::new("/lib/key-check"), data), 2);
        assert_eq!(group_of(Path::new("/elsewhere/thumbs"), data), 3);
        let list = [
            e("/lib/mezzotint/index.db", 1, 100),
            e("/lib/mezzotint/prefs.json", 1, 45),
            e("/lib/images/a", 3, 1000),
        ];
        assert_eq!(
            groups(&list, data),
            [(GROUPS[0], 2, 145), (GROUPS[2], 3, 1000)],
            "empty groups left out"
        );
    }

    #[test]
    fn keychain_only_this_id() {
        assert_eq!(keychain_urls(None), Vec::<String>::new());
        assert_eq!(
            keychain_urls(Some("abc")),
            ["mezzotint://library-key/abc", "mezzotint://library-key-next/abc"]
        );
    }

    #[test]
    fn errors_start_with_a_capital() {
        assert_eq!(sentence("the library is busy"), "The library is busy");
        assert_eq!(sentence(""), "");
    }
}
