//! Encrypting a plain library, or changing an encrypted library's key, from the window (ADR 0016, amended
//! 2026-12-22). Settings › Security opens the dialog (`Dialog`) in two steps: first what happens, the passphrase typed
//! twice (an Encrypt always sets one) and where else to keep the key; then the new key shown once as the recovery
//! key, with Copy, and **I saved it** or **Skip** behind a warning. On Start the new key goes to its chosen places first (the keychain's `-next` entry, a
//! `STILLROOM_NEXT_KEY` line in the `.env` it came from, the passphrase file's `next`), each read back; then the
//! library closes as a lock closes it, `convert::begin` runs, and the Converting screen (`Conversion`) carries on
//! gallery by gallery off the UI thread. At the end (`resume` has committed: `key-check-next` is `key-check`) the new
//! key takes the old one's places, then `convert::finish_commit` removes the journal and the library opens; a crash
//! in between comes back to the Converting screen, which finds the new key and puts it in its places again.
//! A journal found on start comes back here, never to an open library.

use crate::app::{
    Env, StillroomApp, chain_url, delete_keychain_at, read_keychain, read_keychain_at, read_keychain_for,
    write_keychain_at,
};
use crate::chrome::{self, button_row, meta};
use crate::downloads::Retiring;
use crate::startup::{self, KEYCHAIN_NEXT_URL, NEXT_KEY_VAR};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, ClipboardItem, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Task, TestSupportExt as _, WeakEntity, Window, div, px,
    relative,
};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;
use stillroom_core::convert::{self, ConvertError, Done, Kind, Progress};
use stillroom_core::key::{Key, KeySource, KeyState, find_key_with_source, key_state};
use stillroom_core::library::OpenLibrary;
use stillroom_core::passphrase;
use stillroom_core::paths::OWN_DIR;
use zeroize::Zeroizing;

/// The recovery key step's warning, shown once **Skip** is pressed and before the skip goes ahead.
pub const SKIP_WARNING: &str = "If you forget the passphrase, the pictures can never be opened again.";
/// The recovery key step's line: what the key is for.
pub const RECOVERY_LINE: &str =
    "Save it in a password manager or on paper. It is the only way back in if you forget the passphrase.";
/// The passphrase fields' hint (Encrypt, Rotate, Settings' Set and Change).
pub const PASS_HINT: &str = "At least 12 characters. Four or more words make a good one.";
pub const PICK_A_PLACE: &str = "STILLROOM_KEY can't be rewritten: pick the keychain or a passphrase as well.";
pub const PICK_ONE: &str = "Pick at least one place to keep the new key.";
pub const NOT_SAVED: &str = "The new key couldn't be saved where you chose. Nothing has changed.";
pub const QUIT_LINE: &str = "It's safe to quit Stillroom: it carries on from here the next time it opens.";
pub const TYPE_NEW_KEY: &str = "Type the new key to carry on";
pub const TYPE_OLD_KEY: &str = "Type the library's current key to carry on";
pub const NOT_THE_KEY: &str = "That isn't the key this conversion needs.";
/// How long the copied key stays on the clipboard: as long as a copied picture of an encrypted library.
pub const CLIPBOARD_FOR: Duration = crate::clipboard::CLEAR_AFTER;

// ---- the .env file: only the two lines change, every other byte is kept ----

/// The line ending the file uses (CRLF when any line has one).
fn ending(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

/// The part of a line before `name` when the line sets `name` (`STILLROOM_KEY=…`, `export STILLROOM_KEY = …`),
/// as `key::env_value` reads it.
fn sets<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let body = line.strip_suffix('\n').unwrap_or(line);
    let body = body.strip_suffix('\r').unwrap_or(body);
    let mut rest = body.trim_start();
    if let Some(r) = rest.strip_prefix("export")
        && r.starts_with(char::is_whitespace)
    {
        rest = r.trim_start();
    }
    let after = rest.strip_prefix(name)?;
    after
        .trim_start()
        .starts_with('=')
        .then(|| &body[..body.len() - rest.len()])
}

/// The line's own ending ("" for a last line without one).
fn line_end(line: &str) -> &str {
    if line.ends_with("\r\n") {
        "\r\n"
    } else if line.ends_with('\n') {
        "\n"
    } else {
        ""
    }
}

/// The text with `STILLROOM_NEXT_KEY=<next>`: the existing line rewritten, or one added at the end.
#[must_use]
pub fn env_add_next(text: &str, next: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(text.len() + 70));
    let mut done = false;
    for line in text.split_inclusive('\n') {
        match sets(line, NEXT_KEY_VAR) {
            Some(prefix) if !done => {
                done = true;
                let _ = write!(out, "{prefix}{NEXT_KEY_VAR}={next}{}", line_end(line));
            }
            _ => out.push_str(line),
        }
    }
    if !done {
        let nl = ending(text);
        if !text.is_empty() && !text.ends_with('\n') {
            out.push_str(nl);
        }
        let _ = write!(out, "{NEXT_KEY_VAR}={next}{nl}");
    }
    out
}

/// The text after the commit: the first `STILLROOM_KEY` line takes `new` (added when there is none), and every
/// `STILLROOM_NEXT_KEY` line goes.
#[must_use]
pub fn env_commit(text: &str, new: &str) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(text.len()));
    let mut done = false;
    for line in text.split_inclusive('\n') {
        if sets(line, NEXT_KEY_VAR).is_some() {
            continue;
        }
        match sets(line, "STILLROOM_KEY") {
            Some(prefix) if !done => {
                done = true;
                let _ = write!(out, "{prefix}STILLROOM_KEY={new}{}", line_end(line));
            }
            _ => out.push_str(line),
        }
    }
    if !done {
        let nl = ending(text);
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(nl);
        }
        let _ = write!(out, "STILLROOM_KEY={new}{nl}");
    }
    out
}

/// The text without its `STILLROOM_NEXT_KEY` lines (a Start that didn't go ahead).
#[must_use]
pub fn env_drop_next(text: &str) -> Zeroizing<String> {
    Zeroizing::new(
        text.split_inclusive('\n')
            .filter(|l| sets(l, NEXT_KEY_VAR).is_none())
            .collect(),
    )
}

/// Rewrites the `.env` file atomically (a temp file beside it, renamed over), readable by the owner only (0600, even
/// when it was readable by others: it holds a key); the file a link points at is the one rewritten. A file that
/// isn't UTF-8 is refused rather than changed.
pub fn rewrite_env(path: &Path, f: impl FnOnce(&str) -> Zeroizing<String>) -> std::io::Result<()> {
    let real = std::fs::canonicalize(path)?;
    let raw = Zeroizing::new(std::fs::read(&real)?);
    let text = std::str::from_utf8(&raw).map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
    let new = f(text);
    let name = real
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let tmp = real.with_file_name(format!(".{name}.stillroom-tmp"));
    let _ = std::fs::remove_file(&tmp);
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let result = (|| {
        let mut file = open.open(&tmp)?;
        std::io::Write::write_all(&mut file, new.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, &real)
    })();
    if result.is_ok() {
        // the rename itself reaches the disk: the file holds the only copy of a key. It is in place already, so a
        // folder that won't sync is a warning, not a failure (a failure would undo a key that is there)
        #[cfg(unix)]
        if std::fs::File::open(real.parent().unwrap_or(Path::new(".")))
            .and_then(|d| d.sync_all())
            .is_err()
        {
            eprintln!("stillroom: the .env file's folder couldn't be synced to disk");
        }
    }
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// The `.env` file's `STILLROOM_NEXT_KEY` is `key`.
fn env_holds_next(path: &Path, key: &Key) -> bool {
    std::fs::read(path).is_ok_and(|b| {
        let t = Zeroizing::new(String::from_utf8_lossy(&b).into_owned());
        stillroom_core::key::env_value(&t, NEXT_KEY_VAR)
            .map(Zeroizing::new)
            .and_then(|v| Key::parse(&v).ok())
            .is_some_and(|k| k.content() == key.content())
    })
}

fn same(a: &Key, b: &Key) -> bool {
    a.content() == b.content()
}

// ---- where the new key goes ----

/// The places the owner picked for the new key.
#[derive(Clone)]
struct Places {
    keychain: bool,
    env_file: Option<PathBuf>,
}

/// The new key written to its chosen places and read back from each; `false` (and whatever was written undone) when
/// one didn't take it.
async fn write_places(
    data: PathBuf,
    new: &Key,
    places: Places,
    pass: Option<Zeroizing<String>>,
    cx: &mut AsyncApp,
) -> bool {
    let text = new.to_text();
    let mut ok = true;
    if places.keychain {
        // this library's own entry: another library's next key is never touched
        ok = match chain_url(KEYCHAIN_NEXT_URL, &data, true, cx).await {
            Some(url) => {
                write_keychain_at(&url, text.as_bytes(), cx).await
                    && read_keychain_at(&url, cx).await.is_some_and(|t| *t == *text)
            }
            None => false,
        };
    }
    if ok {
        let (data, env_file) = (data.clone(), places.env_file.clone());
        let t = text.clone();
        ok = cx
            .background_spawn(async move {
                let key = Key::parse(&t).expect("our own key text");
                if let Some(f) = &env_file
                    && (rewrite_env(f, |s| env_add_next(s, &t)).is_err() || !env_holds_next(f, &key))
                {
                    return false;
                }
                match pass {
                    Some(p) => passphrase::set_next(&data, &key, &p, passphrase::new_params()).is_ok(),
                    // a `next` from a Start that never began must not become the wrap at this one's commit
                    None => passphrase::clear_next(&data).is_ok(),
                }
            })
            .await;
    }
    ok
}

/// Undoes `write_places` (best effort): the `-next` entry, the `.env`'s `STILLROOM_NEXT_KEY` line and the
/// passphrase's `next` go.
async fn forget_places(data: PathBuf, env: Env, cx: &mut AsyncApp) {
    if let Some(url) = chain_url(KEYCHAIN_NEXT_URL, &data, false, cx).await {
        delete_keychain_at(&url, cx).await;
    }
    cx.background_spawn(async move {
        if let Some(f) = startup::env_file_path(&|k: &str| env(k), data.parent())
            && std::fs::read(&f).is_ok_and(|b| {
                let t = Zeroizing::new(String::from_utf8_lossy(&b).into_owned());
                stillroom_core::key::env_value(&t, NEXT_KEY_VAR)
                    .map(Zeroizing::new)
                    .is_some()
            })
        {
            let _ = rewrite_env(&f, env_drop_next);
        }
        let _ = passphrase::clear_next(&data);
    })
    .await;
}

pub const KEYCHAIN_NOT_MOVED: &str = "The new key couldn't be saved in the keychain.";
pub const ENV_NOT_MOVED: &str = "The new key couldn't be written to STILLROOM_KEY in the .env file.";
pub const PASSPHRASE_NOT_MOVED: &str = "The passphrase couldn't be moved to the new key.";
/// After a place didn't take the new key: the conversion isn't finished, so its journal stays and Stillroom keeps
/// finding the new key in its next-key places until every chosen place holds it.
pub const PLACES_LEFT: &str = "The library stays closed until it is done, and nothing is lost: Carry on tries again.";

/// After the commit: the new key takes the old one's places. The keychain's main entry when the `-next` entry holds
/// it; the `.env`'s `STILLROOM_KEY` when its `STILLROOM_NEXT_KEY` does; the passphrase's `next` becomes its wrap.
/// Each step is skipped once done, so a run after a crash finishes the rest. What failed, for the notice.
async fn commit_places(data: PathBuf, env: Env, new: &Key, cx: &mut AsyncApp) -> Vec<&'static str> {
    let mut failed = Vec::new();
    if read_keychain_for(KEYCHAIN_NEXT_URL, &data, cx)
        .await
        .and_then(|t| Key::parse(&t).ok())
        .is_some_and(|k| same(&k, new))
    {
        #[cfg(feature = "test-support")]
        let refused = hook(&KEYCHAIN_REFUSES_MAIN);
        #[cfg(not(feature = "test-support"))]
        let refused = false;
        // read back before the next-key copy goes: a keychain that says yes but kept nothing mustn't cost the copy
        let kept = !refused
            && crate::app::save_key_in_keychain(&data, new, cx).await
            && match chain_url(crate::startup::KEYCHAIN_URL, &data, false, cx).await {
                Some(url) => read_keychain_at(&url, cx).await.is_some_and(|t| *t == *new.to_text()),
                None => false,
            };
        if kept {
            #[cfg(feature = "test-support")]
            if hook(&STOP_BETWEEN_PLACES) {
                return vec![STOPPED_BETWEEN_PLACES];
            }
            if let Some(url) = chain_url(KEYCHAIN_NEXT_URL, &data, false, cx).await {
                delete_keychain_at(&url, cx).await;
            }
        } else {
            failed.push(KEYCHAIN_NOT_MOVED);
        }
    }
    let text = new.to_text();
    let rest = cx
        .background_spawn(async move {
            let mut failed = Vec::new();
            let key = Key::parse(&text).expect("our own key text");
            if let Some(f) = startup::env_file_path(&|k: &str| env(k), data.parent())
                && env_holds_next(&f, &key)
                && rewrite_env(&f, |s| env_commit(s, &text)).is_err()
            {
                failed.push(ENV_NOT_MOVED);
            }
            #[cfg(feature = "test-support")]
            let refused = hook(&PASSPHRASE_REFUSES);
            #[cfg(not(feature = "test-support"))]
            let refused = false;
            if refused || passphrase::commit_next(&data).is_err() {
                failed.push(PASSPHRASE_NOT_MOVED);
            }
            failed
        })
        .await;
    failed.extend(rest);
    failed
}

/// On every open, when no conversion is under way: whatever a Start left without beginning (a crash between
/// writing the new key's places and the journal) goes: an orphaned `key-check-next`, the passphrase's `next`, and this
/// library's keychain next-key entry. With no journal no next key is needed: a conversion keeps its journal until
/// every place holds the new key. The `.env`'s `STILLROOM_NEXT_KEY` line goes only when that file's `STILLROOM_KEY`
/// opens this library (the file may serve another library too) and the line's key opens nothing here. The keychain
/// is asked only for an encrypted library (asking may wake an OS prompt).
pub(crate) async fn tidy_next_places(data: PathBuf, env: Env, cx: &mut AsyncApp) {
    // a Start writing its places right now (the library was locked and opened again meanwhile) owns them
    if STARTS.load(Ordering::SeqCst) > 0 {
        return;
    }
    let d = data.clone();
    if cx
        .background_spawn(async move { convert::in_progress(&d).is_some() })
        .await
    {
        return;
    }
    // only a key that doesn't open this library's `key-check-next` (nor, without one, its `key-check`) goes: never
    // a key unchecked, which could be another library's
    if startup::wants_keychain(&data)
        && let Some(url) = chain_url(KEYCHAIN_NEXT_URL, &data, false, cx).await
        && let Some(t) = read_keychain_at(&url, cx).await
    {
        let d = data.clone();
        if !cx
            .background_spawn(async move { startup::opens_as(KEYCHAIN_NEXT_URL, &d, &t) })
            .await
        {
            delete_keychain_at(&url, cx).await;
        }
    }
    let d = data.clone();
    cx.background_spawn(async move {
        let _ = convert::forget_orphan_next(&d);
        let _ = passphrase::clear_next(&d);
    })
    .await;
    cx.background_spawn(async move {
        let Some(f) = startup::env_file_path(&|k: &str| env(k), data.parent()) else {
            return;
        };
        let Ok(b) = std::fs::read(&f) else { return };
        let t = Zeroizing::new(String::from_utf8_lossy(&b).into_owned());
        let value = |var: &str| {
            stillroom_core::key::env_value(&t, var)
                .map(Zeroizing::new)
                .and_then(|v| Key::parse(&v).ok())
        };
        let ours = value("STILLROOM_KEY").is_some_and(|k| key_state(&data, Some(&k)) == KeyState::Ok);
        let stale = value(NEXT_KEY_VAR).is_some_and(|k| !startup::is_next_key(&data, &k));
        if ours && stale {
            let _ = rewrite_env(&f, env_drop_next);
        }
    })
    .await;
}

fn clone_key(k: &Key) -> Key {
    Key::parse(&k.to_text()).expect("a key's own text")
}

/// Starts writing the new key's places now: while one is, the start-up tidy leaves every next place alone.
static STARTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Counts a Start in flight while held.
struct Starting;
impl Starting {
    fn new() -> Self {
        STARTS.fetch_add(1, Ordering::SeqCst);
        Starting
    }
}
impl Drop for Starting {
    fn drop(&mut self) {
        STARTS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The key last copied with **Copy**, so a quit can take it off the clipboard.
struct CopiedKey(Zeroizing<String>);
impl gpui_kit::Global for CopiedKey {}

/// Puts a key on the clipboard (the dialog's and Security's recovery key): it leaves after `CLIPBOARD_FOR`, at a lock
/// and at quit (`clear_copied_key`), each time only while the clipboard still holds it.
pub fn copy_key(text: Zeroizing<String>, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    cx.set_global(CopiedKey(text.clone()));
    let timer = cx.background_executor().timer(CLIPBOARD_FOR);
    cx.spawn(async move |cx: &mut AsyncApp| {
        timer.await;
        // only our key: something the owner copied since stays
        cx.update(|cx| {
            if cx.read_from_clipboard().and_then(|c| c.text()).as_deref() == Some(text.as_str()) {
                cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            }
        });
    })
    .detach();
}

/// On a lock and on quit: the copied key leaves the clipboard (only ours: something copied since stays).
pub fn clear_copied_key(cx: &mut App) {
    let Some(CopiedKey(text)) = cx.try_global::<CopiedKey>() else {
        return;
    };
    if cx.read_from_clipboard().and_then(|c| c.text()).as_deref() == Some(text.as_str()) {
        cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
    }
    cx.remove_global::<CopiedKey>();
}

/// What a refusal says, with the names `Unknown` keeps out of its own message.
#[must_use]
pub fn refusal(e: &ConvertError) -> String {
    match e {
        ConvertError::Unknown(names) => format!(
            "The galleries folder holds things Stillroom didn't make. Move them out first: {}",
            names.join(", ")
        ),
        ConvertError::UnknownThumbs(names) => format!(
            "The thumbnails folder holds things Stillroom didn't make. Move them out first: {}",
            names.join(", ")
        ),
        e => format!("It can't start: {e}."),
    }
}

/// Bytes as "1.2 GB".
#[must_use]
pub fn size_text(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)] // a size to read
    let gb = bytes as f64 / 1e9;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", gb * 1000.0)
    }
}

// ---- the dialog, in Settings › Security ----

/// Where the dialog is: the passphrase and places, then the recovery key, then (Skip pressed) its warning.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Form,
    Recovery,
    SkipWarned,
}

/// The dialog's state, kept while Settings shows it.
#[allow(clippy::struct_excessive_bools)] // three ticks and a busy flag, each its own
pub struct Dialog {
    app: WeakEntity<StillroomApp>,
    lib: Weak<OpenLibrary>,
    env: Env,
    data: PathBuf,
    pub kind: Option<Kind>,
    pub step: Step,
    /// The passphrase typed twice on the first step, held for Start (the fields are made anew at once).
    pass: Option<Zeroizing<String>>,
    /// The new key, shown once on the recovery key step; made anew each time the dialog opens.
    key_text: Option<Zeroizing<String>>,
    /// The same text as drawn: made once per dialog (not every frame) and dropped when it closes.
    key_shown: Option<SharedString>,
    /// Where the current key came from (Rotate), read off the UI thread.
    source: Option<KeySource>,
    has_passphrase: bool,
    /// What `convert::check` said: the free space needed, or why it can't start.
    need: Option<Result<u64, String>>,
    keychain: bool,
    env_file: bool,
    passphrase: bool,
    pub first: Entity<InputState>,
    pub again: Entity<InputState>,
    message: Option<SharedString>,
    busy: bool,
}

fn masked(placeholder: &'static str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(placeholder))
}

/// Tests: the dialog last made, so a test can see its fields are made anew.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub struct LastDialog(pub WeakEntity<Dialog>);
#[cfg(feature = "test-support")]
impl gpui_kit::Global for LastDialog {}

/// Tests: stop each run after this many steps (as `Progress::stop_at`), so a test can look between Start and the
/// first gallery; 0 never.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static STOP_AT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Tests: `convert::begin` reports a failure after it wrote the journal (as a failure to drop the index once did).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static FAIL_AFTER_BEGIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests: the run stops between the commit and the new key's places (as a crash there would).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static STOP_BEFORE_PLACES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests: the keychain refuses the new key in its main entry (a place that won't take it).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static KEYCHAIN_REFUSES_MAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests: the passphrase file won't take the new key's wrap at the end (`commit_next` failing: a full disk).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static PASSPHRASE_REFUSES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests: a Start waits after writing the new key's places, before it begins (so a test can lock and open again).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static PAUSE_AFTER_PLACES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests: the keychain says it took a key in a main entry but keeps nothing (a keychain that misbehaves).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static KEYCHAIN_FORGETS_MAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests: the run stops right after the keychain's main entry took the new key, before the next places move (as a
/// crash between two place moves would).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static STOP_BETWEEN_PLACES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "test-support")]
const STOPPED_BETWEEN_PLACES: &str = "(a test stop between two places)";

#[cfg(feature = "test-support")]
fn hook(flag: &std::sync::atomic::AtomicBool) -> bool {
    flag.load(Ordering::SeqCst)
}

impl Dialog {
    /// Tests: shows `text` as the new key instead of the random one, so a screenshot of the dialog is the same on
    /// every run.
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn show_key_for_test(&mut self, text: &str) {
        self.key_text = Some(Zeroizing::new(text.to_string()));
        self.key_shown = Some(SharedString::from(text.to_string()));
    }

    /// Tests: the recovery key step, as after **Continue** with a passphrase typed (a screenshot of it).
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn recovery_step_for_test(&mut self) {
        self.pass = Some(Zeroizing::new("a passphrase for the screenshot".into()));
        self.step = Step::Recovery;
    }

    pub fn new(
        app: WeakEntity<StillroomApp>,
        lib: &Arc<OpenLibrary>,
        env: Env,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(feature = "test-support")]
        {
            let me = cx.weak_entity();
            cx.set_global(LastDialog(me));
        }
        Dialog {
            app,
            lib: Arc::downgrade(lib),
            env,
            data: lib.paths().data_dir.clone(),
            kind: None,
            step: Step::Form,
            pass: None,
            key_text: None,
            key_shown: None,
            source: None,
            has_passphrase: false,
            need: None,
            keychain: true,
            env_file: false,
            passphrase: false,
            first: masked("New passphrase", window, cx),
            again: masked("Type it again", window, cx),
            message: None,
            busy: false,
        }
    }

    /// Both fields made anew: whatever was typed is let go.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.first = masked("New passphrase", window, cx);
        self.again = masked("Type it again", window, cx);
    }

    /// Opens the dialog for `kind` with a fresh key, or (`None`) closes it and lets the key go.
    pub fn open(&mut self, kind: Option<Kind>, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = kind;
        self.step = Step::Form;
        self.pass = None;
        self.message = None;
        self.need = None;
        self.source = None;
        self.clear(window, cx);
        self.key_text = kind.map(|_| Key::generate().to_text());
        self.key_shown = self.key_text.as_ref().map(|t| SharedString::from(t.to_string()));
        self.keychain = true;
        self.env_file = false;
        // an Encrypt always sets a passphrase (ADR 0016, amended 2026-12-22); a rotation asks once the look lands
        self.passphrase = kind == Some(Kind::Encrypt);
        if let Some(kind) = kind {
            self.look(kind, cx);
        }
        cx.notify();
    }

    /// Off the UI thread: where the current key came from, whether a passphrase is set, and what `check` says.
    fn look(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let old = self.old_key();
        let (data, env) = (self.data.clone(), self.env.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let d = data.clone();
            let o = old.as_ref().map(clone_key);
            let (source, has, need) = cx
                .background_spawn(async move {
                    let source = o.as_ref().and_then(|old| {
                        find_key_with_source(&|k: &str| env(k), d.parent())
                            .filter(|(k, _)| same(k, old))
                            .map(|(_, s)| s)
                    });
                    let has = passphrase::has_passphrase(&d.join(OWN_DIR));
                    let need = convert::check(&d, &|k: &str| env(k), kind, o.as_ref()).map_err(|e| refusal(&e));
                    (source, has, need)
                })
                .await;
            // not from the environment or a `.env`: the keychain's own entry, when it holds the key in use (it is
            // then replaced there, never left holding the retired key)
            let source = match (source, &old) {
                (None, Some(old)) => read_keychain(&data, cx)
                    .await
                    .and_then(|t| Key::parse(&t).ok())
                    .filter(|k| same(k, old))
                    .map(|_| KeySource::Keychain),
                (s, _) => s,
            };
            let _ = this.update(cx, |d, cx| {
                if d.kind != Some(kind) {
                    return;
                }
                d.env_file = matches!(source, Some(KeySource::EnvFile(_)));
                // a rotation must leave the passphrase opening the new key, never only the old one
                d.passphrase |= has;
                d.has_passphrase = has;
                d.source = source;
                d.need = Some(need);
                cx.notify();
            });
        })
        .detach();
    }

    /// The open library's key, as a key of its own (it outlives the library, which closes before the conversion).
    fn old_key(&self) -> Option<Key> {
        self.lib
            .upgrade()
            .and_then(|l| passphrase::key_text(&l))
            .and_then(|t| Key::parse(&t).ok())
    }

    /// The key must stay reachable: a key in the shell's environment can't be rewritten, and a key in the keychain
    /// is replaced there.
    fn keychain_forced(&self) -> bool {
        self.source == Some(KeySource::Keychain)
    }

    /// Why Start can't go on when no place to keep the new key is ticked.
    fn no_place(&self) -> Option<&'static str> {
        let keychain = self.keychain || self.keychain_forced();
        let env_file = matches!(self.source, Some(KeySource::EnvFile(_))) && self.env_file;
        let why = if self.source == Some(KeySource::Env) {
            PICK_A_PLACE
        } else {
            PICK_ONE
        };
        (!keychain && !env_file && !self.passphrase && !self.pass_forced()).then_some(why)
    }

    /// Tests: the key text as drawn (the one copy made for this dialog), while it is open.
    #[doc(hidden)]
    #[must_use]
    pub fn key_shown(&self) -> Option<SharedString> {
        self.key_shown.clone()
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.key_text.clone() {
            copy_key(text, cx);
        }
    }

    /// The passphrase must be set with this key: always for an Encrypt, and for a rotation of a library that has one
    /// (it can't be left opening only the old key).
    fn pass_forced(&self) -> bool {
        self.kind == Some(Kind::Encrypt) || (self.has_passphrase && self.kind == Some(Kind::Rotate))
    }

    /// **Continue** on the first step: the passphrase typed twice and strong enough, a place for the key, room on the
    /// drive; then the recovery key step. Nothing is written yet.
    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.kind.is_none() || self.busy {
            return;
        }
        let first = Zeroizing::new(self.first.read(cx).value().to_string());
        let again = Zeroizing::new(self.again.read(cx).value().to_string());
        self.clear(window, cx);
        self.message = None;
        let say = |d: &mut Self, m: &str, cx: &mut Context<Self>| {
            d.message = Some(SharedString::from(m.to_string()));
            cx.notify();
        };
        let pass = if self.passphrase || self.pass_forced() {
            // byte for byte, not trimmed: a passphrase's spaces are part of it
            if *first != *again {
                return say(self, crate::security_settings::MISMATCH, cx);
            }
            if !passphrase::strong_enough(&first) {
                return say(self, crate::security_settings::SHORT, cx);
            }
            Some(first)
        } else {
            None
        };
        if let Some(why) = self.no_place() {
            return say(self, why, cx);
        }
        if let Some(Err(why)) = &self.need {
            let why = why.clone();
            return say(self, &why, cx);
        }
        self.pass = pass;
        self.step = Step::Recovery;
        cx.notify();
    }

    /// **Back** from the recovery key step: the passphrase is let go and typed again.
    fn back(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.pass = None;
        self.step = Step::Form;
        self.message = None;
        cx.notify();
    }

    /// **Skip**: the warning first; pressed again (**Start without it**), the conversion starts.
    fn skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.step {
            Step::Recovery => {
                self.step = Step::SkipWarned;
                cx.notify();
            }
            Step::SkipWarned => self.start(window, cx),
            Step::Form => {}
        }
    }

    #[allow(clippy::too_many_lines)] // the checks, then each step of a Start in order
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(kind), Some(text)) = (self.kind, self.key_text.clone()) else {
            return;
        };
        if self.busy || self.step == Step::Form {
            return;
        }
        self.message = None;
        let say = |d: &mut Self, m: &str, cx: &mut Context<Self>| {
            d.message = Some(SharedString::from(m.to_string()));
            cx.notify();
        };
        // the first step checked these; asked again in case a look landed since
        if let Some(why) = self.no_place() {
            return say(self, why, cx);
        }
        if self.pass_forced() && self.pass.is_none() {
            self.back(cx);
            return say(self, crate::security_settings::SHORT, cx);
        }
        let pass = self.pass.clone();
        let old = match kind {
            Kind::Encrypt => None,
            Kind::Rotate => match self.old_key() {
                Some(k) => Some(k),
                None => return say(self, crate::security_settings::LOCKED_SINCE, cx),
            },
        };
        let places = Places {
            keychain: self.keychain || self.keychain_forced(),
            env_file: match (&self.source, self.env_file) {
                (Some(KeySource::EnvFile(f)), true) => Some(f.clone()),
                _ => None,
            },
        };
        let (data, env, app, lib) = (self.data.clone(), self.env.clone(), self.app.clone(), self.lib.clone());
        self.busy = true;
        cx.spawn_in(window, async move |this: WeakEntity<Self>, cx| {
            let _starting = Starting::new();
            // asked again just before anything is written: refusals come before the key goes anywhere
            let (d, e, o) = (
                data.clone(),
                env.clone(),
                old.as_ref().map(|k| Key::parse(&k.to_text()).expect("ours")),
            );
            let checked = cx
                .background_spawn(async move { convert::check(&d, &|k: &str| e(k), kind, o.as_ref()) })
                .await;
            if let Err(e) = checked {
                let _ = this.update(cx, |d, cx| {
                    d.busy = false;
                    d.message = Some(refusal(&e).into());
                    cx.notify();
                });
                return;
            }
            let new = Key::parse(&text).expect("our own key text");
            if !write_places(data.clone(), &new, places, pass, cx).await {
                forget_places(data.clone(), env.clone(), cx).await;
                let _ = this.update(cx, |d, cx| {
                    d.busy = false;
                    d.message = Some(NOT_SAVED.into());
                    cx.notify();
                });
                return;
            }
            #[cfg(feature = "test-support")]
            while hook(&PAUSE_AFTER_PLACES) {
                cx.background_executor().timer(Duration::from_millis(10)).await;
            }
            let begun = app.update_in(cx, |app, window, cx| {
                // locked meanwhile, or locked and opened again: the library open now isn't the one this Start was for
                if !app
                    .library
                    .as_ref()
                    .is_some_and(|l| Weak::ptr_eq(&Arc::downgrade(l), &lib))
                {
                    return false;
                }
                app.begin_conversion(kind, old, new, window, cx);
                true
            });
            if !matches!(begun, Ok(true)) {
                forget_places(data, env, cx).await;
                let _ = this.update(cx, |d, cx| {
                    d.busy = false;
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }
}

/// A click that updates the dialog.
fn on(
    state: &Entity<Dialog>,
    f: impl Fn(&mut Dialog, &mut Window, &mut Context<Dialog>) + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, window, cx| state.update(cx, |s, cx| f(s, window, cx))
}

fn tick(
    state: &Entity<Dialog>,
    f: impl Fn(&mut Dialog, bool) + 'static,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |on, _, cx| {
        state.update(cx, |s, cx| {
            f(s, *on);
            cx.notify();
        });
    }
}

/// The button that opens the dialog: **Encrypt this library…** (plain) or **Rotate the key…** (encrypted).
#[must_use]
pub fn open_button(state: &Entity<Dialog>, kind: Kind) -> Button {
    let (id, label) = match kind {
        Kind::Encrypt => ("convert-encrypt", "Encrypt this library…"),
        Kind::Rotate => ("convert-rotate", "Rotate the key…"),
    };
    Button::new(id)
        .label(label)
        .outline()
        .on_click(on(state, move |d, w, cx| d.open(Some(kind), w, cx)))
}

/// The dialog under its row, while open: the first step (passphrase and places) or the recovery key.
#[must_use]
pub fn panel(state: &Entity<Dialog>, cx: &App) -> Option<AnyElement> {
    let d = state.read(cx);
    let kind = d.kind?;
    let mut body = match d.step {
        Step::Form => form(state, d, kind, cx),
        Step::Recovery | Step::SkipWarned => recovery(state, d, cx)?,
    };
    body.extend(d.message.clone().map(|m| {
        div()
            .id("convert-message")
            .test_support()
            .text_color(cx.theme().danger)
            .child(chrome::text(m))
            .into_any_element()
    }));
    Some(
        div()
            .id("convert-dialog")
            .test_support()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .children(body)
            .into_any_element(),
    )
}

/// The first step: what happens, the passphrase, where else to keep the key, then **Continue**.
#[allow(clippy::too_many_lines)] // one element per line of the dialog, top to bottom
fn form(state: &Entity<Dialog>, d: &Dialog, kind: Kind, cx: &App) -> Vec<AnyElement> {
    let (title, what) = match kind {
        Kind::Encrypt => (
            "Encrypt this library",
            "Every picture and file is sealed, one gallery at a time, and the library opens with a passphrase. A big \
             library can take an hour or more, and it stays closed until it is done. You can quit meanwhile: it \
             carries on next time.",
        ),
        Kind::Rotate => (
            "Change the key",
            "Every picture and file is sealed again with a new key, one gallery at a time. A big library can take an \
             hour or more, and it stays closed until it is done. The old key stops working at the end.",
        ),
    };
    let space = match &d.need {
        None => "Checking the free space it needs…".to_string(),
        Some(Ok(need)) => format!(
            "It needs about {} free on the drive with the pictures.",
            size_text(*need)
        ),
        Some(Err(why)) => why.clone(),
    };
    let mut body: Vec<AnyElement> = vec![
        div().child(chrome::text(title)).into_any_element(),
        meta(what, cx),
        div()
            .id("convert-space")
            .test_support()
            .child(meta(space, cx))
            .into_any_element(),
    ];
    let forced = d.pass_forced();
    if kind == Kind::Encrypt {
        body.push(div().child(chrome::text("Passphrase")).into_any_element());
        body.push(meta(PASS_HINT, cx));
    } else {
        body.push(
            Checkbox::new("convert-passphrase")
                .checked(d.passphrase || forced)
                .disabled(forced)
                .label("Also set a passphrase")
                .on_click(tick(state, |d, on| d.passphrase = on))
                .into_any_element(),
        );
        if forced {
            body.push(meta(
                "The passphrase is set again for the new key: type it (or a new one) here.",
                cx,
            ));
        }
    }
    if d.passphrase || forced {
        body.push(
            Input::new(&d.first)
                .id("convert-pass-new")
                .aria_label("New passphrase")
                .mask_toggle()
                .into_any_element(),
        );
        body.push(
            Input::new(&d.again)
                .id("convert-pass-again")
                .aria_label("Type it again")
                .mask_toggle()
                .into_any_element(),
        );
    }
    if kind == Kind::Rotate {
        body.push(
            div()
                .child(chrome::text("Where else to keep the new key"))
                .into_any_element(),
        );
    }
    body.push(
        Checkbox::new("convert-keychain")
            .checked(d.keychain || d.keychain_forced())
            .disabled(d.keychain_forced())
            .label("Save in keychain")
            .on_click(tick(state, |d, on| d.keychain = on))
            .into_any_element(),
    );
    if kind == Kind::Encrypt {
        body.push(meta("With it, the library opens on this computer without typing.", cx));
    }
    if matches!(d.source, Some(KeySource::EnvFile(_))) {
        body.push(
            Checkbox::new("convert-env")
                .checked(d.env_file)
                .label("The .env file it came from")
                .on_click(tick(state, |d, on| d.env_file = on))
                .into_any_element(),
        );
    }
    if d.source == Some(KeySource::Env) {
        body.push(meta(
            "STILLROOM_KEY is set in the environment: update it by hand after the conversion. Pick the keychain or a \
             passphrase as well.",
            cx,
        ));
    }
    body.push(button_row(vec![
        Button::new("convert-cancel")
            .label("Cancel")
            .ghost()
            .on_click(on(state, |d, w, cx| d.open(None, w, cx))),
        Button::new("convert-next")
            .label("Continue")
            .primary()
            .disabled(!matches!(d.need, Some(Ok(_))))
            .on_click(on(state, Dialog::next)),
    ]));
    body
}

/// The second step: the new key, shown once as the recovery key, with **Copy**; **I saved it** starts, **Skip**
/// warns first. With no passphrase (a rotation without one) the key is the only way in, so there is no Skip.
fn recovery(state: &Entity<Dialog>, d: &Dialog, cx: &App) -> Option<Vec<AnyElement>> {
    let shown = d.key_shown.clone()?;
    let mut body: Vec<AnyElement> = vec![
        div().child(chrome::text("Recovery key")).into_any_element(),
        meta(RECOVERY_LINE, cx),
        // Copy beside the key it copies
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .id("convert-key-text")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .child(chrome::path_box(shown, cx)),
            )
            .child(
                Button::new("convert-copy")
                    .label("Copy")
                    .ghost()
                    .on_click(on(state, |d, _, cx| d.copy(cx))),
            )
            .into_any_element(),
    ];
    let warned = d.step == Step::SkipWarned;
    if warned {
        body.push(
            div()
                .id("convert-skip-warning")
                .test_support()
                .text_color(cx.theme().danger)
                .child(chrome::text(SKIP_WARNING))
                .into_any_element(),
        );
    }
    let mut buttons = vec![
        Button::new("convert-back")
            .label("Back")
            .ghost()
            .disabled(d.busy)
            .on_click(on(state, |d, _, cx| d.back(cx))),
    ];
    if d.pass.is_some() {
        let (id, label) = if warned {
            ("convert-skip-start", "Start without it")
        } else {
            ("convert-skip", "Skip")
        };
        buttons.push(
            Button::new(id)
                .label(label)
                .outline()
                .loading(d.busy && warned)
                .on_click(on(state, Dialog::skip)),
        );
    }
    buttons.push(
        Button::new("convert-start")
            .label("I saved it")
            .primary()
            .loading(d.busy && !warned)
            .on_click(on(state, Dialog::start)),
    );
    body.push(button_row(buttons));
    Some(body)
}

// ---- the Converting screen ----

/// How the screen starts.
#[allow(clippy::large_enum_variant)] // made once per conversion
pub enum Start {
    /// From the dialog: the library was just closed; the engine is shutting down in `retiring`.
    Begin {
        kind: Kind,
        old: Option<Key>,
        new: Key,
        weak: Weak<OpenLibrary>,
        lock: Option<std::fs::File>,
        retiring: Arc<Retiring>,
    },
    /// A journal found on open: find the keys, then carry on.
    Resume,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Need {
    Old,
    New,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Phase {
    Starting,
    NeedKey(Need),
    Running,
    Stopped,
    Finishing,
    Failed(SharedString),
}

pub struct Conversion {
    app: WeakEntity<StillroomApp>,
    data: PathBuf,
    env: Env,
    pub kind: Option<Kind>,
    old: Option<Arc<Key>>,
    new: Option<Arc<Key>>,
    pub progress: Arc<Progress>,
    pub phase: Phase,
    pub field: Entity<InputState>,
    pub message: Option<SharedString>,
    /// The library's lock against a second Stillroom, held for the whole run.
    lock: Option<std::fs::File>,
    /// The old key is still needed (a rotation before its commit).
    wants_old: bool,
    poll: Option<Task<()>>,
}

fn key_input(need: Need, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let placeholder = match need {
        Need::New => TYPE_NEW_KEY,
        Need::Old => TYPE_OLD_KEY,
    };
    cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(placeholder))
}

impl Conversion {
    pub fn new(
        app: WeakEntity<StillroomApp>,
        data: PathBuf,
        env: Env,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut c = Conversion {
            app,
            data,
            env,
            kind: None,
            old: None,
            new: None,
            progress: Arc::default(),
            phase: Phase::Starting,
            field: key_input(Need::New, window, cx),
            message: None,
            lock: None,
            wants_old: false,
            poll: None,
        };
        match start {
            Start::Begin {
                kind,
                old,
                new,
                weak,
                lock,
                retiring,
            } => {
                c.kind = Some(kind);
                c.lock = lock;
                c.begin(old, new, weak, retiring, cx);
            }
            Start::Resume => c.find_keys(cx),
        }
        c
    }

    /// The engine shut down and every handle let go, then `convert::begin`; on a refusal the library opens again with
    /// the old key and the new key's places are cleaned.
    fn begin(
        &mut self,
        old: Option<Key>,
        new: Key,
        weak: Weak<OpenLibrary>,
        retiring: Arc<Retiring>,
        cx: &mut Context<Self>,
    ) {
        let (data, env, kind) = (self.data.clone(), self.env.clone(), self.kind.expect("set"));
        let (old, new) = (old.map(Arc::new), Arc::new(new));
        self.old.clone_from(&old);
        self.new = Some(new.clone());
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let (d, o, n) = (data.clone(), old.clone(), new.clone());
            let begun = cx
                .background_spawn(async move {
                    drop(retiring.settle());
                    // a grid's thumbnail load may hold the library a moment longer: nothing begins until it lets go
                    for _ in 0..250 {
                        if weak.strong_count() == 0 {
                            break;
                        }
                        executor.timer(Duration::from_millis(20)).await;
                    }
                    if weak.strong_count() != 0 {
                        return Err("the library was still in use; try again".to_string());
                    }
                    let begun = convert::begin(&d, &|k: &str| env(k), kind, o.as_deref(), &n).map_err(|e| refusal(&e));
                    #[cfg(feature = "test-support")]
                    if begun.is_ok() && hook(&FAIL_AFTER_BEGIN) {
                        return Err("a test failure after the journal".to_string());
                    }
                    begun
                })
                .await;
            // a failure after the journal was written is no refusal: the conversion has begun, and its new key's
            // places are the only way into what it seals; it carries on
            let d = data.clone();
            let begun_anyway = begun.is_err()
                && cx
                    .background_spawn(async move { convert::in_progress(&d).is_some() })
                    .await;
            match begun {
                Ok(()) => drop(this.update(cx, Conversion::run)),
                Err(_) if begun_anyway => drop(this.update(cx, Conversion::run)),
                Err(why) => {
                    let env = this.update(cx, |c, _| c.env.clone());
                    if let Ok(env) = env {
                        forget_places(data.clone(), env, cx).await;
                    }
                    let app = this.update(cx, |c, _| c.app.clone()).ok();
                    let key = old.map(|k| Key::parse(&k.to_text()).expect("ours"));
                    if let Some(app) = app {
                        let notice = format!("The conversion didn't start: {why}");
                        let _ = app.update(cx, |app, cx| app.conversion_ended(key, Some(notice.into()), cx));
                    }
                }
            }
        })
        .detach();
    }

    /// On start with a journal: the instance lock, then the keys from where they may be; a field asks for one that
    /// is nowhere.
    fn find_keys(&mut self, cx: &mut Context<Self>) {
        let (data, env) = (self.data.clone(), self.env.clone());
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let d = data.clone();
            let locked = cx
                .background_spawn(
                    async move { crate::instance::lock_library(&d).map(|l| (l, convert::in_progress(&d))) },
                )
                .await;
            let Ok((lock, kind)) = locked else {
                // Carry on looks again (kind stays unknown until the lock is ours)
                let _ = this.update(cx, |c, cx| c.fail(crate::instance::LIBRARY_BUSY.into(), cx));
                return;
            };
            let Some(kind) = kind else {
                // the journal went meanwhile (another window finished it): nothing to carry on, just open
                drop(lock);
                let app = this.update(cx, |c, _| c.app.clone()).ok();
                if let Some(app) = app {
                    let _ = app.update(cx, |app, cx| app.conversion_ended(None, None, cx));
                }
                return;
            };
            let next_chain = read_keychain_for(KEYCHAIN_NEXT_URL, &data, cx).await;
            let (d, e) = (data.clone(), env.clone());
            let find = move |chain: Option<Zeroizing<String>>, next_chain: Option<Zeroizing<String>>| {
                let app_dir = d.parent();
                // each main place on its own: after the commit the new key may already be in one of them (a crash
                // while moving it there), and an old key in another must not hide it
                let main = startup::main_keys(&|k: &str| e(k), app_dir, chain);
                let new = startup::next_key(&d, &|k: &str| e(k), app_dir, next_chain)
                    .or_else(|| main.iter().find(|k| convert::next_key_fits(&d, k)).map(clone_key));
                // committed once the new key opens `key-check` itself, whatever else is on disk
                let committed = new.as_ref().is_some_and(|k| key_state(&d, Some(k)) == KeyState::Ok);
                let wants_old = kind == Kind::Rotate && !committed;
                let old = wants_old
                    .then(|| main.into_iter().find(|k| key_state(&d, Some(k)) == KeyState::Ok))
                    .flatten();
                (old, new, wants_old)
            };
            let find2 = find.clone();
            let (old, new, wants_old) = cx.background_spawn(async move { find(None, next_chain) }).await;
            // the keychain's main entry only when the environment and the `.env` didn't hold what is missing
            let (old, new, wants_old) = if new.is_none() || (wants_old && old.is_none()) {
                let chain = read_keychain(&data, cx).await;
                let next_chain = read_keychain_for(KEYCHAIN_NEXT_URL, &data, cx).await;
                cx.background_spawn(async move { find2(chain, next_chain) }).await
            } else {
                (old, new, wants_old)
            };
            let _ = this.update(cx, |c, cx| {
                c.lock = lock;
                c.kind = Some(kind);
                c.old = old.map(Arc::new);
                c.new = new.map(Arc::new);
                c.wants_old = wants_old;
                c.carry_on(cx);
            });
        })
        .detach();
    }
    pub(crate) fn release_lock(&mut self) {
        self.lock = None;
    }

    fn fail(&mut self, why: SharedString, cx: &mut Context<Self>) {
        self.phase = Phase::Failed(why);
        self.poll = None;
        cx.notify();
    }

    /// **Carry on**: the lock and the keys first when they were never found (another window had the library).
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        if self.kind.is_none() {
            self.phase = Phase::Starting;
            self.find_keys(cx);
            cx.notify();
        } else {
            self.carry_on(cx);
        }
    }

    /// Asks for whichever key is still missing, else runs. The new key first: only once it is known can Stillroom
    /// tell whether the commit happened, and so whether the old key is still needed at all (after the commit it
    /// opens nothing, and asking for it would leave the owner stuck).
    fn carry_on(&mut self, cx: &mut Context<Self>) {
        self.phase = if self.new.is_none() {
            Phase::NeedKey(Need::New)
        } else if self.wants_old && self.old.is_none() {
            Phase::NeedKey(Need::Old)
        } else {
            return self.run(cx);
        };
        cx.notify();
    }

    /// `resume` off the UI thread; the bar follows the progress on the executor's clock.
    fn run(&mut self, cx: &mut Context<Self>) {
        let Some(new) = self.new.clone() else { return };
        let (data, env, old) = (self.data.clone(), self.env.clone(), self.old.clone());
        self.progress = Arc::default();
        #[cfg(feature = "test-support")]
        self.progress
            .stop_at
            .store(STOP_AT.load(Ordering::SeqCst), Ordering::SeqCst);
        let progress = self.progress.clone();
        self.phase = Phase::Running;
        self.message = None;
        let timer = cx.background_executor().clone();
        self.poll = Some(cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            loop {
                timer.timer(Duration::from_millis(250)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        }));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let n = new.clone();
            let done = cx
                .background_spawn(
                    async move { convert::resume(&data, &|k: &str| env(k), old.as_deref(), &n, &progress) },
                )
                .await;
            let _ = this.update(cx, |c, cx| {
                c.poll = None;
                match done {
                    Ok(Done::Finished) => c.finish(cx),
                    Ok(Done::Stopped) => {
                        c.phase = Phase::Stopped;
                        cx.notify();
                    }
                    Err(e) => c.fail(
                        format!("It stopped: {e}. Your pictures are safe; try again.").into(),
                        cx,
                    ),
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The commit is done: the new key takes the old one's places, then the library opens with it.
    fn finish(&mut self, cx: &mut Context<Self>) {
        let Some(new) = self.new.clone() else { return };
        self.phase = Phase::Finishing;
        let (data, env, app) = (self.data.clone(), self.env.clone(), self.app.clone());
        let carried = self.progress.unreadable().len();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            #[cfg(feature = "test-support")]
            if hook(&STOP_BEFORE_PLACES) {
                return;
            }
            let failed = commit_places(data.clone(), env, &new, cx).await;
            if !failed.is_empty() {
                // the journal stays: every place must hold the new key before the old one is let go
                let why = format!("{} {PLACES_LEFT}", failed.join(" "));
                let _ = this.update(cx, |c, cx| c.fail(why.into(), cx));
                return;
            }
            let mut lines = Vec::new();
            if carried > 0 {
                lines.push(format!(
                    "{carried} files couldn't be read before the conversion either; they were kept as they were."
                ));
            }
            let n = new.clone();
            let ended = cx
                .background_spawn(async move { convert::finish_commit(&data, &n) })
                .await;
            if let Err(e) = ended {
                let _ = this.update(cx, |c, cx| {
                    c.fail(
                        format!("It couldn't finish: {e}. Your pictures are safe; try again.").into(),
                        cx,
                    );
                });
                return;
            }
            let notice = (!lines.is_empty()).then(|| SharedString::from(lines.join(" ")));
            let key = Key::parse(&new.to_text()).expect("ours");
            let _ = app.update(cx, |app, cx| app.conversion_ended(Some(key), notice, cx));
        })
        .detach();
        cx.notify();
    }

    /// **Stop**: the current file finishes, the journal keeps the place.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.progress.stop.store(true, Ordering::SeqCst);
        cx.notify();
    }

    /// The typed key (or passphrase) for the missing one, checked off the UI thread; the field is made anew.
    pub fn submit_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Phase::NeedKey(need) = self.phase else { return };
        let typed = Zeroizing::new(self.field.read(cx).value().to_string());
        self.field = key_input(need, window, cx);
        self.message = None;
        let (data, rotate) = (self.data.clone(), self.kind == Some(Kind::Rotate));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            // (the key asked for, whether the old key is still needed, the old key the same typing opened)
            let found = cx
                .background_spawn(async move {
                    let old_of = |typed: &str| match startup::typed_key(&data, typed) {
                        startup::Typed::Key(k) if key_state(&data, Some(&k)) == KeyState::Ok => Some(k),
                        _ => None,
                    };
                    match need {
                        Need::New => {
                            let new = Key::parse(&typed)
                                .ok()
                                .filter(|k| startup::is_next_key(&data, k))
                                .or_else(|| passphrase::unlock_next(&data, &typed).ok())
                                // after the commit the passphrase may already wrap the new key
                                .or_else(|| {
                                    passphrase::unlock(&data, &typed)
                                        .ok()
                                        .filter(|k| startup::is_next_key(&data, k))
                                })?;
                            // committed once the new key opens `key-check` itself: the old key is needed only before
                            let wants_old = rotate && key_state(&data, Some(&new)) != KeyState::Ok;
                            // a passphrase wraps both keys mid-rotation: one typing gives the old one too
                            let old = wants_old.then(|| old_of(&typed)).flatten();
                            Some((new, Some(wants_old), old))
                        }
                        Need::Old => old_of(&typed).map(|k| (k, None, None)),
                    }
                })
                .await;
            let _ = this.update(cx, |c, cx| {
                match (found, need) {
                    (Some((k, wants_old, old)), Need::New) => {
                        c.new = Some(Arc::new(k));
                        c.wants_old = wants_old.unwrap_or(c.wants_old);
                        if c.old.is_none() {
                            c.old = old.map(Arc::new);
                        }
                    }
                    (Some((k, ..)), Need::Old) => c.old = Some(Arc::new(k)),
                    (None, _) => {
                        c.message = Some(NOT_THE_KEY.into());
                        return cx.notify();
                    }
                }
                c.carry_on(cx);
            });
        })
        .detach();
        cx.notify();
    }
}

/// "Gallery 12 of 300": the gallery being converted (the last one once all are done).
#[must_use]
pub fn gallery_line(done: usize, total: usize) -> String {
    format!("Gallery {} of {total}", (done + 1).min(total.max(1)))
}

impl Render for Conversion {
    #[allow(clippy::too_many_lines)] // one element per line of the card, top to bottom
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match self.kind {
            Some(Kind::Encrypt) => "Encrypting the library",
            _ => "Changing the key",
        };
        let p = &self.progress;
        let (done, total) = (p.done.load(Ordering::SeqCst), p.total.load(Ordering::SeqCst));
        #[allow(clippy::cast_precision_loss)] // a fraction to draw
        let fraction = if total == 0 {
            0.0
        } else {
            (done as f32 / total as f32).min(1.0)
        };
        let theme = cx.theme();
        let mut children: Vec<AnyElement> = Vec::new();
        match &self.phase {
            Phase::NeedKey(need) => {
                let label = match need {
                    Need::New => TYPE_NEW_KEY,
                    Need::Old => TYPE_OLD_KEY,
                };
                children.push(div().child(chrome::text(label)).into_any_element());
                children.push(
                    Input::new(&self.field)
                        .id("convert-key-field")
                        .aria_label(label)
                        .mask_toggle()
                        .into_any_element(),
                );
                children.push(meta("A passphrase you set for it works too.", cx));
                children.push(button_row(vec![
                    Button::new("convert-key-submit")
                        .label("Carry on")
                        .primary()
                        .on_click(cx.listener(|c, _, window, cx| c.submit_key(window, cx))),
                ]));
            }
            phase => {
                let line = gallery_line(
                    p.galleries_done.load(Ordering::SeqCst),
                    p.galleries.load(Ordering::SeqCst),
                );
                children.push(
                    div()
                        .id("convert-progress")
                        .test_support()
                        .h(px(6.))
                        .w_full()
                        .rounded_full()
                        .bg(theme.muted)
                        .child(
                            div()
                                .h_full()
                                .w(relative(fraction))
                                .rounded_full()
                                .bg(theme.progress_bar),
                        )
                        .into_any_element(),
                );
                if p.galleries.load(Ordering::SeqCst) > 0 {
                    children.push(meta(line, cx));
                }
                let button = match phase {
                    Phase::Running => Some(
                        Button::new("convert-stop")
                            .label("Stop")
                            .outline()
                            .loading(p.stop.load(Ordering::SeqCst))
                            .on_click(cx.listener(|c, _, _, cx| c.stop(cx))),
                    ),
                    Phase::Stopped | Phase::Failed(_) => Some(
                        Button::new("convert-resume")
                            .label("Carry on")
                            .primary()
                            .on_click(cx.listener(|c, _, _, cx| c.retry(cx))),
                    ),
                    _ => None,
                };
                if let Phase::Failed(why) = phase {
                    children.push(
                        div()
                            .id("convert-failed")
                            .test_support()
                            .text_color(theme.danger)
                            .child(chrome::text(why.clone()))
                            .into_any_element(),
                    );
                }
                children.extend(button.map(|b| button_row(vec![b])));
            }
        }
        children.extend(self.message.clone().map(|m| {
            div()
                .id("convert-message")
                .test_support()
                .text_color(theme.danger)
                .child(chrome::text(m))
                .into_any_element()
        }));
        children.push(meta(QUIT_LINE, cx));
        div()
            .id("converting")
            .test_support()
            .size_full()
            .child(chrome::centred_card(IconName::KeyRound, title, children, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{env_add_next, env_commit, env_drop_next, gallery_line};

    #[test]
    fn env_lines() {
        let text = "# mine\r\nOTHER=1\r\nexport STILLROOM_KEY=old # note\r\nLAST=2";
        let added = env_add_next(text, "NEW");
        assert_eq!(
            &*added,
            "# mine\r\nOTHER=1\r\nexport STILLROOM_KEY=old # note\r\nLAST=2\r\nSTILLROOM_NEXT_KEY=NEW\r\n"
        );
        assert_eq!(&*env_add_next(&added, "NEWER"), &*added.replace("=NEW\r", "=NEWER\r"));
        assert_eq!(
            &*env_commit(&added, "NEW"),
            "# mine\r\nOTHER=1\r\nexport STILLROOM_KEY=NEW\r\nLAST=2\r\n"
        );
        assert_eq!(
            &*env_drop_next(&added),
            "# mine\r\nOTHER=1\r\nexport STILLROOM_KEY=old # note\r\nLAST=2\r\n"
        );
        assert_eq!(&*env_add_next("", "N"), "STILLROOM_NEXT_KEY=N\n");
        assert_eq!(&*env_commit("A=1\n", "N"), "A=1\nSTILLROOM_KEY=N\n");
        // a longer name is another variable
        assert_eq!(
            &*env_commit("STILLROOM_KEYS=x\n", "N"),
            "STILLROOM_KEYS=x\nSTILLROOM_KEY=N\n"
        );
    }

    #[test]
    fn gallery_lines() {
        assert_eq!(gallery_line(0, 300), "Gallery 1 of 300");
        assert_eq!(gallery_line(11, 300), "Gallery 12 of 300");
        assert_eq!(gallery_line(300, 300), "Gallery 300 of 300");
        assert_eq!(gallery_line(0, 0), "Gallery 1 of 0");
    }
}
