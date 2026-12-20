//! The rebuild file in the window (ADR 0031): Settings › Backup › **Rebuild file** (its folder, its passphrase,
//! **Write now** and when the last was written) and the **Open rebuild file…** dialog (a file, its passphrase, what
//! it holds, then **Download**). Core's `rebuild` seals, writes and applies; every read and write runs off the UI
//! thread. The passphrase fields are made anew after every attempt, so no text or undo history keeps one, and the
//! passphrase itself is never kept: only the key derived from it, in core's own file.

use crate::app::MezzotintApp;
use crate::chrome::{self, boxed_list, button_row, list_row, meta, section_title_help};
use crate::showme::anchor;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, PathPromptOptions, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, WeakEntity, Window, div, rems,
};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::rebuild::{self, Contents, RebuildError, Settings, Summary};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;
use zeroize::Zeroizing;

/// The first scheduled write after an open, then one a day (ADR 0031); a write due under the cover or while the
/// library syncs waits a minute and looks again.
pub const FIRST_AFTER: Duration = Duration::from_secs(60);
pub const EVERY: Duration = Duration::from_hours(24);
pub const RETRY: Duration = Duration::from_secs(60);

pub const MISMATCH: &str = "The two passphrases don't match.";
pub const SHORT: &str = "A rebuild passphrase is at least 12 characters. Four or more words make a good one.";
pub const WRONG: &str = "That passphrase doesn't open this file, or it isn't a rebuild file.";
pub const NO_ENGINE: &str = "Downloading hasn't started yet. Try again in a moment.";

/// The window's side of the scheduled writes, held by the app: whether one runs, what the last failure said (the
/// quiet line on Settings › Backup), and a count of writes so the section reads its line again.
#[derive(Default)]
pub struct Writes {
    pub writing: bool,
    pub problem: Option<SharedString>,
    pub done: u64,
}

/// A core error in plain words for the window: a capital first, a full stop last.
#[must_use]
pub fn plain(e: &RebuildError) -> String {
    match e {
        RebuildError::Wrong => WRONG.into(),
        RebuildError::Newer => "This rebuild file was made by a newer Mezzotint: update Mezzotint to read it.".into(),
        RebuildError::Short => SHORT.into(),
        e => sentence(&e.to_string()),
    }
}

fn sentence(s: &str) -> String {
    let mut c = s.chars();
    let mut out: String = c
        .next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect());
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

/// 38412 as "38,412".
fn grouped(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{} {many}", grouped(n))
    }
}

/// What the dialog says a file holds: "412 galleries from 9 sites, about 38,000 pictures, and 3 unfinished downloads.
/// 12 more have no address and can't be fetched." A big picture count is rounded to the thousand, as a site may no
/// longer have them all.
#[must_use]
pub fn summary_text(s: &Summary) -> String {
    let pictures = if s.pictures >= 1000 {
        format!("about {} pictures", grouped((s.pictures + 500) / 1000 * 1000))
    } else {
        count(s.pictures, "picture", "pictures")
    };
    let downloads = (s.downloads > 0).then(|| count(s.downloads, "unfinished download", "unfinished downloads"));
    let mut out = match (s.with_source, downloads) {
        (0, None) => "Nothing in this file can be downloaded.".to_string(),
        (0, Some(d)) => format!("{d}."),
        (_, d) => format!(
            "{} from {}, {pictures}{}.",
            count(s.with_source, "gallery", "galleries"),
            count(s.sites, "site", "sites"),
            d.map_or_else(String::new, |d| format!(", and {d}"))
        ),
    };
    match s.without_source {
        0 => {}
        1 if s.with_source == 0 => out.push_str(" 1 gallery has no address and can't be fetched."),
        1 => out.push_str(" 1 more has no address and can't be fetched."),
        n if s.with_source == 0 => {
            let _ = write!(out, " {} galleries have no address and can't be fetched.", grouped(n));
        }
        n => {
            let _ = write!(out, " {} more have no address and can't be fetched.", grouped(n));
        }
    }
    out
}

/// What the line under **Write now** says.
#[must_use]
pub fn last_line(s: &Settings, now_ms: u64, tz: &jiff::tz::TimeZone) -> String {
    match (s.last_ms, s.last_size) {
        (Some(ms), Some(size)) => format!(
            "Last written {}, {}",
            crate::backup_settings::when(ms, now_ms, tz),
            mezzotint_core::gallery::size_label(size)
        ),
        _ if !s.ready() => "Choose a folder and set a passphrase, and Mezzotint writes one each day".into(),
        _ => "Not written yet".into(),
    }
}

fn field(placeholder: &'static str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(placeholder))
}

/// The toast after Download: how many galleries were made and are downloading, and where it stopped, if it did.
#[must_use]
pub fn done_text(a: &rebuild::Applied, unqueued: usize) -> String {
    let made = count(a.made.len(), "gallery", "galleries");
    let mut out = match &a.failed {
        None if a.made.is_empty() => String::new(),
        None => format!("Rebuilding {made}: their pictures download now."),
        Some(why) if a.made.is_empty() => format!("Nothing was made: {why}"),
        Some(why) => format!("Made {made}, then it stopped: {why} Their pictures download now."),
    };
    match unqueued {
        0 => {}
        1 => out.push_str(" 1 didn't start: Repair it from its gallery."),
        n => {
            let _ = write!(out, " {n} didn't start: Repair them from their galleries.");
        }
    }
    match a.downloads {
        0 => {}
        1 => out.push_str(" 1 unfinished download starts again."),
        n => {
            let _ = write!(out, " {} unfinished downloads start again.", grouped(n));
        }
    }
    out.trim_start().to_string()
}

// ---- Settings › Backup › Rebuild file ----

/// The section's own state, kept while Settings shows it (a lock or leaving Settings lets it go, fields and all).
pub struct RebuildSection {
    /// Weak: a lock lets the library (and its key) go even while this section is up.
    lib: Weak<OpenLibrary>,
    /// What core's `rebuild.json` says; `None` until read.
    settings: Option<Settings>,
    /// The app's `Writes::done` this section last read for.
    seen: u64,
    /// The passphrase panel is open.
    asking: bool,
    first: Entity<InputState>,
    again: Entity<InputState>,
    message: Option<SharedString>,
    busy: bool,
}

impl RebuildSection {
    fn new(lib: &Arc<OpenLibrary>, seen: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut s = RebuildSection {
            lib: Arc::downgrade(lib),
            settings: None,
            seen,
            asking: false,
            first: field("New rebuild passphrase", window, cx),
            again: field("Type it again", window, cx),
            message: None,
            busy: false,
        };
        s.read(cx);
        s
    }

    /// Reads `rebuild.json` again, off the UI thread.
    fn read(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.upgrade() else { return };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx.background_spawn(async move { rebuild::settings(&lib) }).await;
            let _ = this.update(cx, |s, cx| {
                match got {
                    Ok(settings) => s.settings = Some(settings),
                    Err(e) => s.message = Some(plain(&e).into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// **Choose…**: the folder picker, then the folder kept (refused inside the library, in plain words).
    fn choose(&mut self, cx: &mut Context<Self>) {
        self.message = None;
        let picked = crate::backup_settings::folder_prompt(cx, "Write rebuild files here");
        let lib = self.lib.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Some(dir) = picked.await else { return };
            let Some(lib) = lib.upgrade() else { return };
            let done = cx.background_spawn(async move { rebuild::set_dir(&lib, &dir) }).await;
            let _ = this.update(cx, |s, cx| {
                if let Err(e) = done {
                    s.message = Some(plain(&e).into());
                }
                s.read(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// **Turn off**: the folder and the passphrase's key forgotten, so none is written any more; the files stay.
    fn turn_off(&mut self, cx: &mut Context<Self>) {
        let Some(lib) = self.lib.upgrade() else { return };
        self.message = None;
        self.asking = false;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx.background_spawn(async move { rebuild::turn_off(&lib) }).await;
            let _ = this.update(cx, |s, cx| {
                if let Err(e) = done {
                    s.message = Some(plain(&e).into());
                }
                s.read(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.first = field("New rebuild passphrase", window, cx);
        self.again = field("Type it again", window, cx);
    }

    fn open(&mut self, asking: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = asking;
        self.message = None;
        self.clear(window, cx);
        cx.notify();
    }

    /// **Save**: typed twice and long enough, then Argon2 off the UI thread; the fields are made anew first.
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
        } else if !mezzotint_core::passphrase::strong_enough(&first) {
            self.message = Some(SHORT.into());
        } else if let Some(lib) = self.lib.upgrade() {
            self.busy = true;
            self.message = None;
            cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                let done = cx
                    .background_spawn(async move { rebuild::set_passphrase(&lib, &first) })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    s.busy = false;
                    match done {
                        Ok(()) => s.asking = false,
                        Err(e) => s.message = Some(plain(&e).into()),
                    }
                    s.read(cx);
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }
}

fn on(
    state: &Entity<RebuildSection>,
    f: impl Fn(&mut RebuildSection, &mut Window, &mut Context<RebuildSection>) + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, window, cx| state.update(cx, |s, cx| f(s, window, cx))
}

fn row(
    id: &'static str,
    label: &'static str,
    status: impl Into<SharedString>,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    list_row(id, cx).child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(label.test_text(label))
            .child(meta(status, cx)),
    )
}

/// The Rebuild file section; none without an open library.
#[allow(clippy::too_many_lines)] // one row after another, top to bottom
pub fn section(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let lib = app.library.clone()?;
    let seen = app.rebuild_writes.done;
    let state = window.use_keyed_state("rebuild-state", cx, |window, cx| {
        RebuildSection::new(&lib, seen, window, cx)
    });
    if state.read(cx).seen != seen {
        state.update(cx, |s, cx| {
            s.seen = seen;
            s.read(cx);
        });
    }
    let s = state.read(cx);
    let settings = s.settings.clone().unwrap_or_default();
    let (asking, busy, message) = (s.asking, s.busy, s.message.clone());
    let (first, again) = (s.first.clone(), s.again.clone());

    let folder = row(
        "row-rebuild-folder",
        "Rebuild file folder",
        settings.dir.as_ref().map_or_else(
            || "None yet: pick a folder your sync program uploads, such as Dropbox or Syncthing".to_string(),
            |d| d.display().to_string(),
        ),
        cx,
    )
    .child(
        chrome::button("rebuild-choose", crate::qa::Kind::Button)
            .label("Choose…")
            .outline()
            .on_click(on(&state, |s, _, cx| s.choose(cx))),
    )
    .into_any_element();

    let pass_label = if settings.has_passphrase { "Change…" } else { "Set…" };
    let pass = row(
        "row-rebuild-passphrase",
        "Rebuild passphrase",
        if settings.has_passphrase {
            "Seals every rebuild file. It isn't the recovery key, and Mezzotint doesn't keep it"
        } else {
            "Not set yet: every rebuild file is sealed with it"
        },
        cx,
    )
    .child(
        chrome::button("rebuild-passphrase", crate::qa::Kind::Button)
            .label(pass_label)
            .outline()
            .disabled(asking)
            .on_click(on(&state, |s, w, cx| s.open(true, w, cx))),
    )
    .into_any_element();

    let writing = app.rebuild_writes.writing;
    let tz = jiff::tz::TimeZone::system();
    let status = if writing {
        "Writing…".to_string()
    } else {
        last_line(&settings, crate::undo::now_ms(), &tz)
    };
    let on_now = settings.dir.is_some() || settings.has_passphrase;
    let write = row("row-rebuild-write", "Write now", status, cx)
        .gap_2()
        .children(on_now.then(|| {
            chrome::button("rebuild-turn-off", crate::qa::Kind::Button)
                .label("Turn off")
                .outline()
                // a write under way would put the settings back as it ends
                .disabled(writing || busy)
                .on_click(on(&state, |s, _, cx| s.turn_off(cx)))
        }))
        .child(anchor(
            "rebuild-write",
            chrome::button("rebuild-write-now", crate::qa::Kind::Button)
                .label("Write now")
                .outline()
                .loading(writing)
                .disabled(!settings.ready() || writing)
                .on_click(cx.listener(|app, _, _, cx| app.write_rebuild(true, cx))),
        ))
        .into_any_element();

    let mut rows = vec![folder, pass];
    if asking {
        rows.push(passphrase_panel(&state, &first, &again, busy, cx));
    }
    rows.push(write);
    let problem = app.rebuild_writes.problem.clone();
    Some(
        anchor(
            "rebuild",
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_title_help("Rebuild file", "backup"))
                .child(meta(
                    "A small sealed list of every gallery's addresses, from which a library can be downloaded again.",
                    cx,
                ))
                .child(boxed_list(None, rows, cx))
                .children(message.map(|m| {
                    div()
                        .id("rebuild-message")
                        .test_support()
                        .text_color(cx.theme().danger)
                        .child(chrome::text(m))
                        .into_any_element()
                }))
                .children(problem.map(|p| {
                    div()
                        .id("rebuild-problem")
                        .test_support()
                        .child(meta(format!("The last rebuild file wasn't written: {p}"), cx))
                        .into_any_element()
                })),
        )
        .into_any_element(),
    )
}

fn passphrase_panel(
    state: &Entity<RebuildSection>,
    first: &Entity<InputState>,
    again: &Entity<InputState>,
    busy: bool,
    cx: &App,
) -> AnyElement {
    div()
        .id("rebuild-passphrase-panel")
        .test_support()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(meta(
            "It seals the rebuild files and opens them on another computer. It isn't the recovery key: lose it and the \
             rebuild files can't be read, though the library is unaffected.",
            cx,
        ))
        .child(
            Input::new(first)
                .id("rebuild-pass-new")
                .aria_label("New rebuild passphrase")
                .mask_toggle(),
        )
        .child(
            Input::new(again)
                .id("rebuild-pass-again")
                .aria_label("Type it again")
                .mask_toggle(),
        )
        .child(button_row(vec![
            chrome::button("rebuild-pass-cancel", crate::qa::Kind::Button)
                .label("Cancel")
                .ghost()
                .on_click(on(state, |s, w, cx| s.open(false, w, cx))),
            chrome::button("rebuild-pass-save", crate::qa::Kind::Button)
                .label("Save")
                .primary()
                .loading(busy)
                .on_click(on(state, RebuildSection::save)),
        ]))
        .into_any_element()
}

// ---- Open rebuild file… ----

/// What the dialog asks of the app.
pub enum RebuildEvent {
    /// Cancel, Esc or a click outside: nothing done.
    Cancel,
    /// **Download**: the file's contents, read with its passphrase.
    Download(Arc<Contents>),
}

/// The **Open rebuild file…** dialog: a file, its passphrase, what it holds, then **Download**. Reading makes no
/// request and writes nothing; only Download does, through the app.
pub struct RebuildDialog {
    pub path: Option<PathBuf>,
    pub pass: Entity<InputState>,
    pass_watch: Subscription,
    pub reading: bool,
    /// The file read: what it holds and its summary.
    pub read: Option<(Arc<Contents>, Summary)>,
    /// The galleries with no address are listed.
    pub listed: bool,
    pub message: Option<SharedString>,
    /// Download was pressed: the app is making the galleries.
    pub downloading: bool,
    /// What had the keyboard before it opened.
    pub back: Option<FocusHandle>,
}

impl EventEmitter<RebuildEvent> for RebuildDialog {}

fn pass_field(window: &mut Window, cx: &mut Context<RebuildDialog>) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .masked(true)
            .placeholder("Rebuild passphrase")
    });
    let watch = cx.subscribe_in(&input, window, |v, _, e: &InputEvent, window, cx| match e {
        InputEvent::PressEnter { .. } => v.open_file(window, cx),
        InputEvent::Change => cx.notify(),
        _ => {}
    });
    (input, watch)
}

impl RebuildDialog {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let back = window.focused(cx);
        let (pass, watch) = pass_field(window, cx);
        RebuildDialog {
            path: None,
            pass,
            pass_watch: watch,
            reading: false,
            read: None,
            listed: false,
            message: None,
            downloading: false,
            back,
        }
    }

    /// **Choose…**: the file picker; a new file forgets what the last one held.
    pub fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this: WeakEntity<Self>, cx| {
            let Some(path) = picked
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|mut p| p.pop())
            else {
                return;
            };
            let _ = this.update_in(cx, |v, window, cx| {
                v.path = Some(path);
                v.read = None;
                v.listed = false;
                v.message = None;
                v.pass.update(cx, |s, cx| s.focus(window, cx));
                cx.notify();
            });
        })
        .detach();
    }

    /// **Open**, or Enter in the field: the file read with the typed passphrase, off the UI thread; the field is
    /// made anew first, so the passphrase lives only for the read.
    pub fn open_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading || self.downloading {
            return;
        }
        let Some(path) = self.path.clone() else { return };
        let typed = Zeroizing::new(self.pass.read(cx).value().to_string());
        if typed.is_empty() {
            return;
        }
        let (pass, watch) = pass_field(window, cx);
        pass.update(cx, |s, cx| s.focus(window, cx));
        self.pass = pass;
        self.pass_watch = watch;
        self.reading = true;
        self.message = None;
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = cx
                .background_spawn(async move { rebuild::read_file(&path, &typed) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.reading = false;
                match got {
                    Ok(c) => {
                        let summary = c.summary();
                        v.read = Some((Arc::new(c), summary));
                    }
                    Err(e) => v.message = Some(plain(&e).into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn download(&mut self, cx: &mut Context<Self>) {
        let Some((c, s)) = &self.read else { return };
        if self.downloading || (s.with_source == 0 && s.downloads == 0) {
            return;
        }
        self.downloading = true;
        cx.emit(RebuildEvent::Download(c.clone()));
        cx.notify();
    }

    /// The app refused or failed: said in the dialog, which stays.
    pub fn refuse(&mut self, why: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.downloading = false;
        self.message = Some(why.into());
        cx.notify();
    }
}

impl Render for RebuildDialog {
    #[allow(clippy::too_many_lines)] // the dialog top to bottom
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let file = list_row("row-rebuild-file", cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child("Rebuild file".test_text("Rebuild file"))
                    .child(meta(
                        self.path.as_ref().map_or_else(
                            || "None chosen: a file named mezzotint-rebuild-….mzrebuild".to_string(),
                            |p| p.display().to_string(),
                        ),
                        cx,
                    )),
            )
            .child(
                chrome::button("rebuild-file-choose", crate::qa::Kind::Button)
                    .label("Choose…")
                    .outline()
                    .disabled(self.downloading)
                    .on_click(cx.listener(|v, _, window, cx| v.choose(window, cx))),
            )
            .into_any_element();
        let typed = !self.pass.read(cx).value().is_empty();
        let passphrase = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(chrome::text("Its rebuild passphrase (not the recovery key)"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.pass)
                                .id("rebuild-file-pass")
                                .aria_label("Rebuild passphrase")
                                .mask_toggle(),
                        ),
                    )
                    .child(
                        chrome::button("rebuild-file-open", crate::qa::Kind::Button)
                            .label("Open")
                            .when_else(
                                self.read.is_none(),
                                ButtonVariants::primary,
                                gpui_kit::component::button::Button::outline,
                            )
                            .loading(self.reading)
                            .disabled(self.path.is_none() || !typed || self.downloading)
                            .on_click(cx.listener(|v, _, window, cx| v.open_file(window, cx))),
                    ),
            );
        let summary = self.read.as_ref().map(|(_, s)| {
            let missing = (!s.no_source.is_empty()).then(|| {
                let toggle = chrome::button("rebuild-list-missing", crate::qa::Kind::Toggle)
                    .label(if self.listed { "Hide them" } else { "Show them" })
                    .ghost()
                    .small()
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.listed = !v.listed;
                        cx.notify();
                    }));
                let list = self.listed.then(|| {
                    div()
                        .id("rebuild-missing")
                        .test_support()
                        .max_h(rems(9.))
                        .overflow_y_scroll()
                        .child(chrome::dialog_list(
                            None,
                            s.no_source.iter().map(|t| {
                                div()
                                    .px_3()
                                    .py_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(chrome::text(t.clone()))
                                    .into_any_element()
                            }),
                            cx,
                        ))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().child(toggle))
                    .children(list)
            });
            div()
                .id("rebuild-summary")
                .test_support()
                .flex()
                .flex_col()
                .gap_2()
                .child(chrome::text(summary_text(s)))
                .children(missing)
                .child(meta(
                    "Download makes each gallery and fetches its pictures again, at each site's usual pace, and starts \
                     the unfinished downloads again. Undo sets the galleries aside.",
                    cx,
                ))
        });
        let ready = self
            .read
            .as_ref()
            .is_some_and(|(_, s)| s.with_source > 0 || s.downloads > 0);
        let cancel = chrome::button("rebuild-cancel", crate::qa::Kind::Button)
            .label("Cancel")
            .outline()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(RebuildEvent::Cancel)));
        let download = chrome::button("rebuild-download", crate::qa::Kind::Button)
            .label("Download")
            .primary()
            .loading(self.downloading)
            .disabled(!ready)
            .on_click(cx.listener(|v, _, _, cx| v.download(cx)));
        let message = self.message.clone().map(|m| {
            div()
                .id("rebuild-dialog-message")
                .test_support()
                .text_color(theme.danger)
                .child(chrome::text(m))
        });
        div()
            .id("rebuild-backdrop")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(RebuildEvent::Cancel);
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
                    .id("rebuild-dialog")
                    .test_support()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .capture_key_down(cx.listener(|_, e: &KeyDownEvent, _, cx| {
                        if e.keystroke.key == "escape" {
                            cx.stop_propagation();
                            cx.emit(RebuildEvent::Cancel);
                        }
                    }))
                    .w(rems(34.))
                    .max_w_full()
                    .max_h_full()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .map(|d| crate::chrome::dialog_card(d, cx))
                    .child(chrome::section_title("Rebuild from a file"))
                    .child(chrome::text(
                        "Mezzotint reads a rebuild file and shows what it holds. Nothing downloads until you press \
                         Download.",
                    ))
                    .child(chrome::dialog_list(None, [file], cx))
                    .child(passphrase)
                    .children(summary)
                    .children(message)
                    .child(div().flex().justify_end().gap_2().child(cancel).child(download)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{done_text, last_line, summary_text};
    use mezzotint_core::rebuild::{Applied, Settings, Summary};

    #[test]
    fn done_words_count_downloads() {
        let mut a = Applied {
            made: vec!["x".into(), "y".into()],
            downloads: 3,
            ..Applied::default()
        };
        assert_eq!(
            done_text(&a, 0),
            "Rebuilding 2 galleries: their pictures download now. 3 unfinished downloads start again."
        );
        a.made.clear();
        a.downloads = 1;
        assert_eq!(done_text(&a, 0), "1 unfinished download starts again.");
    }

    #[test]
    fn summary_words() {
        let mut s = Summary {
            galleries: 424,
            with_source: 412,
            without_source: 12,
            pictures: 38_412,
            sites: 9,
            ..Summary::default()
        };
        assert_eq!(
            summary_text(&s),
            "412 galleries from 9 sites, about 38,000 pictures. 12 more have no address and can't be fetched."
        );
        s.with_source = 1;
        s.sites = 1;
        s.pictures = 3;
        s.without_source = 0;
        assert_eq!(summary_text(&s), "1 gallery from 1 site, 3 pictures.");
        s.downloads = 12;
        assert_eq!(
            summary_text(&s),
            "1 gallery from 1 site, 3 pictures, and 12 unfinished downloads."
        );
        s.with_source = 0;
        assert_eq!(summary_text(&s), "12 unfinished downloads.");
        s.with_source = 1;
        s.downloads = 0;
        s.with_source = 0;
        s.without_source = 2;
        assert_eq!(
            summary_text(&s),
            "Nothing in this file can be downloaded. 2 galleries have no address and can't be fetched."
        );
    }

    #[test]
    fn last_written() {
        let tz = jiff::tz::TimeZone::UTC;
        let now = 1_796_000_000_000;
        let mut s = Settings::default();
        assert!(last_line(&s, now, &tz).starts_with("Choose a folder"));
        s.dir = Some("/x".into());
        s.has_passphrase = true;
        assert_eq!(last_line(&s, now, &tz), "Not written yet");
        s.last_ms = Some(now - 60_000);
        s.last_size = Some(2048);
        assert_eq!(last_line(&s, now, &tz), "Last written today 00:52, 2.0 KB");
    }
}
