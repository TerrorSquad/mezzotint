//! Settings › Backup (ADR 0016): a folder on another drive, **Back up now**, **Check the backup** and **Restore from
//! a backup…**. A backup copies the sealed files as they are and checks each copy; nothing runs on a schedule. Every
//! run is off the UI thread, stops between files and reports through `Progress`, read on the executor's clock.

use crate::app::MezzotintApp;
use crate::chrome::{boxed_list, button_row, list_row, meta, section_title_help};
use crate::showme::anchor;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{ActiveTheme as _, Disableable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, SharedString, Styled as _, Task, TestSupportExt as _, WeakEntity, Window,
    div,
};
use mezzotint_core::backup::{BackedUpGallery, Backup};
use mezzotint_core::key::KeyState;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use mezzotint_core::verify::Progress;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::Duration;

pub const NO_FOLDER: &str = "Choose a folder on another drive first.";

/// Repaints its view every quarter second while a run goes, so its progress line moves.
pub fn poll<V: 'static>(cx: &mut Context<V>) -> Task<()> {
    let timer = cx.background_executor().clone();
    cx.spawn(async move |this: WeakEntity<V>, cx: &mut AsyncApp| {
        loop {
            timer.timer(Duration::from_millis(250)).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        }
    })
}

/// A library error in plain words for the window (never a log).
#[must_use]
pub fn plain(e: &LibraryError) -> String {
    match e {
        LibraryError::Locked(KeyState::Wrong) => "That backup belongs to another library or another key.".into(),
        LibraryError::Locked(_) => "That backup is encrypted and this library isn't, or the other way round.".into(),
        LibraryError::NotFound(_) | LibraryError::Unplugged(_) => {
            "The backup folder isn't there. Is its drive plugged in?".into()
        }
        e => {
            let s = e.to_string();
            let mut c = s.chars();
            c.next()
                .map_or_else(String::new, |f| format!("{}{}.", f.to_uppercase(), c.as_str()))
        }
    }
}

/// "today 14:02", "yesterday 09:10", "Nov 28 14:02", in the computer's time zone.
#[must_use]
pub fn when(ms: u64, now_ms: u64, tz: &jiff::tz::TimeZone) -> String {
    let at = |ms: u64| {
        jiff::Timestamp::from_millisecond(i64::try_from(ms).unwrap_or(0))
            .unwrap_or_default()
            .to_zoned_datetime(tz.clone())
    };
    let (t, now) = (at(ms), at(now_ms));
    let day = if t.date() == now.date() {
        "today".to_string()
    } else if now.date().yesterday().is_ok_and(|y| y == t.date()) {
        "yesterday".to_string()
    } else {
        t.strftime("%b %-d").to_string()
    };
    format!("{day} {}", t.strftime("%H:%M"))
}

/// The line under **Back up now**: when the last backup ran and how it went.
#[must_use]
pub fn last_line(p: &crate::prefs::BackupPrefs, now_ms: u64, tz: &jiff::tz::TimeZone) -> String {
    let Some(ms) = p.last_ms else {
        return "No backup yet".into();
    };
    let at = when(ms, now_ms, tz);
    if !p.last_ok {
        return format!("The last backup didn't finish ({at})");
    }
    match p.last_checked {
        0 => format!("Last backup: {at}, nothing had changed"),
        1 => format!("Last backup: {at}, 1 file checked"),
        n => format!("Last backup: {at}, {n} files checked"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    Backup,
    Check,
    Restore,
}

/// A backup whose galleries are all out of sight now (hidden, or not safe in safe mode).
pub const NONE_SHOWN: &str = "None of that backup's galleries show now.";
/// The Restore list while a backup or check runs after the view narrowed: it is filtered again once that ends.
pub const WAITS_FOR_RUN: &str = "The list comes back when this finishes.";

/// Whether a backed-up gallery may be listed: a gallery out of sight in the library stays out of the Restore list
/// too (ADR 0019), and so does one the backup's own marks hide, though the library has it no more; one that can't
/// be asked about, or marks that don't read, are left out. Reads the index: off the UI thread.
fn in_view<'a>(lib: &'a OpenLibrary, b: &Backup) -> impl Fn(&str) -> bool + 'a {
    let hidden = (!lib.shown().reveal).then(|| b.hidden_galleries());
    move |name| {
        lib.in_sight(name).unwrap_or(false)
            && hidden
                .as_ref()
                .is_none_or(|h| h.as_ref().is_some_and(|h| !h.contains(name)))
    }
}

/// A backup opened for **Restore**: its galleries, each ticked or not.
struct Pick {
    backup: Arc<Backup>,
    list: Vec<BackedUpGallery>,
    ticked: Vec<bool>,
}

/// The section's state, kept while Settings shows it; a lock or leaving Settings lets it go and stops its run.
pub struct BackupSection {
    app: WeakEntity<MezzotintApp>,
    lib: Weak<OpenLibrary>,
    run: Option<(Run, Arc<Progress>)>,
    message: Option<SharedString>,
    pick: Option<Pick>,
    /// The Restore list taken off screen when the view narrowed during a backup or check, filtered again once it ends.
    waiting: Option<Pick>,
    poll: Option<Task<()>>,
    /// The app's `narrowings` this section last saw: when the view narrows, the Restore list is filtered again (a
    /// run carries on).
    narrowings: u64,
}

impl Drop for BackupSection {
    fn drop(&mut self) {
        if let Some((_, p)) = &self.run {
            p.stop.store(true, Ordering::SeqCst);
        }
    }
}

/// Tests: the folder the next picker answers with, for the offscreen smoke, whose platform has no picker to answer.
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub static PICK_FOLDER: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

pub(crate) fn folder_prompt(
    cx: &mut App,
    prompt: &'static str,
) -> impl std::future::Future<Output = Option<PathBuf>> + use<> {
    #[cfg(feature = "test-support")]
    let hooked = PICK_FOLDER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    #[cfg(not(feature = "test-support"))]
    let hooked: Option<PathBuf> = None;
    let picked = hooked.is_none().then(|| {
        cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        })
    });
    async move {
        match picked {
            Some(p) => p.await.ok()?.ok()??.pop(),
            None => hooked,
        }
    }
}

impl BackupSection {
    fn dir(&self, cx: &App) -> Option<PathBuf> {
        let app = self.app.upgrade()?;
        app.read(cx).prefs.backup.dir.as_ref().map(PathBuf::from)
    }

    /// **Choose…**: the folder picker; the folder is kept in `prefs.json`.
    fn choose(&mut self, cx: &mut Context<Self>) {
        self.message = None;
        let picked = folder_prompt(cx, "Back up to this folder");
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Some(dir) = picked.await else { return };
            let _ = this.update(cx, |s, cx| {
                s.message = None;
                if let Some(app) = s.app.upgrade() {
                    app.update(cx, |app, cx| {
                        app.prefs.backup.dir = Some(dir.to_string_lossy().into_owned());
                        app.save_prefs(cx);
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Starts a run off the UI thread; `done` takes its result back on the UI thread.
    fn start<T: Send + 'static>(
        &mut self,
        run: Run,
        work: impl FnOnce(Arc<OpenLibrary>, &Progress) -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, bool, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.run.is_some() {
            return;
        }
        let Some(lib) = self.lib.upgrade() else { return };
        let progress = Arc::new(Progress::default());
        self.run = Some((run, progress.clone()));
        self.message = None;
        self.poll = Some(poll(cx));
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let p = progress.clone();
            let got = cx.background_spawn(async move { work(lib, &p) }).await;
            let _ = this.update(cx, |s, cx| {
                s.run = None;
                s.poll = None;
                done(s, got, progress.stop.load(Ordering::SeqCst), cx);
                if let Some(pick) = s.waiting.take() {
                    s.pick = Some(pick);
                    s.narrowed(s.narrowings, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn back_up(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.dir(cx) else {
            self.message = Some(NO_FOLDER.into());
            return cx.notify();
        };
        self.start(
            Run::Backup,
            move |lib, p| lib.backup(&dir, p),
            |s, got, _, cx| {
                let (ok, checked) = match got {
                    Ok(Some(r)) => (true, r.checked),
                    Ok(None) => {
                        s.message = Some("Stopped. What was copied is kept; the next backup goes on from it.".into());
                        (false, 0)
                    }
                    Err(e) => {
                        s.message = Some(plain(&e).into());
                        (false, 0)
                    }
                };
                if let Some(app) = s.app.upgrade() {
                    app.update(cx, |app, cx| {
                        let b = &mut app.prefs.backup;
                        b.last_ms = Some(crate::undo::now_ms());
                        b.last_ok = ok;
                        if ok {
                            b.last_checked = checked;
                        }
                        app.save_prefs(cx);
                        cx.notify();
                    });
                }
            },
            cx,
        );
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = self.dir(cx) else {
            self.message = Some(NO_FOLDER.into());
            return cx.notify();
        };
        self.start(
            Run::Check,
            move |lib, p| {
                lib.open_backup(&dir)
                    .and_then(|b| b.check(p).map(|r| (r, p.total.load(Ordering::SeqCst))))
            },
            |s, got, _, _| {
                s.message = Some(
                    match got {
                        Ok((Some(bad), total)) if bad.is_empty() => {
                            format!("The backup is fine: {total} files checked.")
                        }
                        Ok((Some(bad), _)) if bad.len() == 1 => {
                            "1 file in the backup is damaged. Back up now copies it again.".into()
                        }
                        Ok((Some(bad), _)) => {
                            format!(
                                "{} files in the backup are damaged. Back up now copies them again.",
                                bad.len()
                            )
                        }
                        Ok((None, _)) => "Stopped.".into(),
                        Err(e) => plain(&e),
                    }
                    .into(),
                );
            },
            cx,
        );
    }

    /// **Restore from a backup…**: a folder, then the list of its galleries.
    fn choose_restore(&mut self, cx: &mut Context<Self>) {
        let picked = folder_prompt(cx, "Restore from this backup");
        let lib = self.lib.clone();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Some(dir) = picked.await else { return };
            let Some(lib) = lib.upgrade() else { return };
            let Ok(asked_at) = this.read_with(cx, |s, _| s.narrowings) else {
                return;
            };
            let opened = cx
                .background_spawn(async move {
                    lib.open_backup(&dir).map(|b| {
                        let mut list = b.galleries();
                        let all = list.len();
                        let keep = in_view(&lib, &b);
                        list.retain(|g| keep(&g.name));
                        // by title: with a key the folder names are random ids
                        list.sort_by_cached_key(|g| g.title.to_lowercase());
                        (Arc::new(b), list, all)
                    })
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                match opened {
                    Ok((_, list, 0)) if list.is_empty() => {
                        s.message = Some("That backup holds no galleries.".into());
                    }
                    Ok((_, list, _)) if list.is_empty() => {
                        s.message = Some(NONE_SHOWN.into());
                    }
                    Ok((backup, list, _)) => {
                        s.message = None;
                        s.pick = Some(Pick {
                            backup,
                            ticked: vec![false; list.len()],
                            list,
                        });
                        // read under a wider view than shows now: filtered again before it is drawn
                        if s.narrowings != asked_at {
                            s.narrowed(s.narrowings, cx);
                        }
                    }
                    Err(e) => s.message = Some(plain(&e).into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The view narrowed (`narrowings` now): the Restore list goes at once and comes back filtered again, ticks kept;
    /// a running backup, restore or check carries on (a restore already has its names), and a backup's or check's
    /// list comes back once it ends.
    fn narrowed(&mut self, narrowings: u64, cx: &mut Context<Self>) {
        self.narrowings = narrowings;
        let Some(pick) = self.pick.take().or_else(|| self.waiting.take()) else {
            return;
        };
        match &self.run {
            Some((Run::Restore, _)) => return,
            Some(_) => {
                self.waiting = Some(pick);
                return cx.notify();
            }
            None => {}
        }
        let Some(lib) = self.lib.upgrade() else { return };
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Pick { backup, list, ticked } = pick;
            let b = backup.clone();
            let kept = cx
                .background_spawn(async move {
                    let keep = in_view(&lib, &b);
                    let mut both: Vec<_> = list.into_iter().zip(ticked).collect();
                    both.retain(|(g, _)| keep(&g.name));
                    both
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                // narrowed again, a run started or another backup chosen meanwhile: this one is stale
                if s.narrowings != narrowings || s.run.is_some() || s.pick.is_some() {
                    return;
                }
                if kept.is_empty() {
                    s.message = Some(NONE_SHOWN.into());
                } else {
                    let (list, ticked) = kept.into_iter().unzip();
                    s.pick = Some(Pick { backup, list, ticked });
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn restore(&mut self, cx: &mut Context<Self>) {
        let Some(pick) = &self.pick else { return };
        let names: Vec<String> = pick
            .list
            .iter()
            .zip(&pick.ticked)
            .filter(|(_, t)| **t)
            .map(|(g, _)| g.name.clone())
            .collect();
        if names.is_empty() {
            return;
        }
        let backup = pick.backup.clone();
        self.start(
            Run::Restore,
            move |lib, p| lib.restore_backup(&backup, &names, p),
            |s, got, stopped, cx| match got {
                Ok(done) => {
                    s.pick = None;
                    let failed = done.error.as_ref().map(plain);
                    let done = done.galleries;
                    let n = done.len();
                    let what = if n == 1 {
                        "1 gallery".into()
                    } else {
                        format!("{n} galleries")
                    };
                    let text = match failed {
                        // the galleries already back stay (Undo sets them aside); the rest didn't come
                        Some(why) => format!("Restored {what}, then it stopped: {why}"),
                        None if stopped => format!("Stopped: restored {what}."),
                        None => format!("Restored {what}."),
                    };
                    let made = done.into_iter().map(|(_, new)| new).collect();
                    if let Some(app) = s.app.upgrade() {
                        app.update(cx, |app, cx| app.galleries_added("Restore", made, text, cx));
                    }
                }
                Err(e) => s.message = Some(plain(&e).into()),
            },
            cx,
        );
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some((_, p)) = &self.run {
            p.stop.store(true, Ordering::SeqCst);
        }
        cx.notify();
    }
}

fn on(
    state: &Entity<BackupSection>,
    f: impl Fn(&mut BackupSection, &mut Context<BackupSection>) + 'static,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    let state = state.clone();
    move |_, _, cx| state.update(cx, |s, cx| f(s, cx))
}

fn row(
    id: &'static str,
    label: &'static str,
    status: impl Into<SharedString>,
    cx: &App,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    list_row(id, cx).child(
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(label.test_text(label))
            .child(meta(status, cx)),
    )
}

/// The section's state, made or kept for this frame. Settings' other pages call it too, so a backup or check started
/// on Backup carries on while another page shows; leaving Settings still lets it go.
pub fn keep(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<Entity<BackupSection>> {
    let lib = app.library.as_ref()?;
    let (weak_app, weak_lib) = (cx.weak_entity(), Arc::downgrade(lib));
    Some(
        window.use_keyed_state(gpui_kit::ElementId::Name("backup-state".into()), cx, |_, _| {
            BackupSection {
                app: weak_app,
                lib: weak_lib,
                run: None,
                message: None,
                pick: None,
                waiting: None,
                poll: None,
                narrowings: app.narrowings,
            }
        }),
    )
}

/// The Backup section; none without an open library.
#[allow(clippy::too_many_lines)] // one row after another, top to bottom
pub fn section(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let state = keep(app, window, cx)?;
    if state.read(cx).narrowings != app.narrowings {
        let n = app.narrowings;
        state.update(cx, |s, cx| s.narrowed(n, cx));
    }
    let s = state.read(cx);
    let running = s
        .run
        .as_ref()
        .map(|(r, p)| (*r, p.done.load(Ordering::SeqCst), p.total.load(Ordering::SeqCst)));
    let prefs = &app.prefs.backup;
    let dir = prefs.dir.clone();
    let busy = running.is_some();

    let folder = row(
        "row-backup-folder",
        "Backup folder",
        dir.clone()
            .unwrap_or_else(|| "None yet: pick a folder on another drive".into()),
        cx,
    )
    .child(
        Button::new("backup-choose")
            .label("Choose…")
            .outline()
            .disabled(busy)
            .on_click(on(&state, BackupSection::choose)),
    )
    .into_any_element();

    let tz = jiff::tz::TimeZone::system();
    let status: SharedString = match running {
        Some((Run::Backup, done, total)) => format!("Backing up: {done} of {total} files").into(),
        _ => last_line(prefs, crate::undo::now_ms(), &tz).into(),
    };
    let run_button = if running.is_some_and(|(r, ..)| r == Run::Backup) {
        Button::new("backup-stop")
            .label("Stop")
            .outline()
            .on_click(on(&state, BackupSection::stop))
    } else {
        Button::new("backup-run")
            .label("Back up now")
            .primary()
            .disabled(busy || dir.is_none())
            .on_click(on(&state, BackupSection::back_up))
    };
    let now = row("row-backup-now", "Back up now", status, cx)
        .child(
            div()
                .id("backup-last")
                .test_support()
                .child(anchor("backup-run", run_button)),
        )
        .into_any_element();

    let check_status: SharedString = match running {
        Some((Run::Check, done, total)) => format!("Checking: {done} of {total} files").into(),
        _ => "Reads every file in the backup and compares it with what was copied".into(),
    };
    let check_button = if running.is_some_and(|(r, ..)| r == Run::Check) {
        Button::new("backup-check-stop")
            .label("Stop")
            .outline()
            .on_click(on(&state, BackupSection::stop))
    } else {
        Button::new("backup-check")
            .label("Check the backup")
            .outline()
            .disabled(busy || dir.is_none())
            .on_click(on(&state, BackupSection::check))
    };
    let check = row("row-backup-check", "Check the backup", check_status, cx)
        .child(check_button)
        .into_any_element();

    let restore_status: SharedString = match running {
        Some((Run::Restore, done, total)) => format!("Restoring: {done} of {total} files").into(),
        _ => "Brings galleries back as new ones, beside what the library holds".into(),
    };
    let restore = row("row-backup-restore", "Restore from a backup…", restore_status, cx)
        .child(
            Button::new("backup-restore")
                .label("Restore from a backup…")
                .outline()
                .disabled(busy)
                .on_click(on(&state, BackupSection::choose_restore)),
        )
        .into_any_element();

    let mut rows = vec![folder, now, check, restore];
    if s.waiting.is_some() {
        rows.push(
            div()
                .id("restore-waits")
                .p_2()
                .child(crate::chrome::text(WAITS_FOR_RUN))
                .into_any_element(),
        );
    }
    if let Some(pick) = &s.pick {
        rows.push(restore_panel(
            &state,
            pick,
            running.is_some_and(|(r, ..)| r == Run::Restore),
            cx,
        ));
    }
    let message = s.message.clone();
    Some(
        anchor(
            "backup",
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_title_help("Backup", "backup"))
                .child(boxed_list(None, rows, cx))
                .children(message.map(|m| {
                    div()
                        .id("backup-message")
                        .test_support()
                        .child(crate::chrome::text(m))
                        .into_any_element()
                })),
        )
        .into_any_element(),
    )
}

/// The backup's galleries, each with a tick, and **Restore**.
fn restore_panel(state: &Entity<BackupSection>, pick: &Pick, restoring: bool, cx: &App) -> AnyElement {
    let rows = pick.list.iter().enumerate().map(|(i, g)| {
        let st = state.clone();
        let pictures = if g.count == 1 {
            "1 picture".into()
        } else {
            format!("{} pictures", g.count)
        };
        div()
            .id(("restore-gallery", i))
            .flex()
            .items_center()
            .gap_2()
            .child(
                Checkbox::new(("restore-row", i))
                    .checked(pick.ticked[i])
                    .disabled(restoring)
                    .on_click(move |on: &bool, _, cx| {
                        let on = *on;
                        st.update(cx, |s, cx| {
                            if let Some(p) = &mut s.pick {
                                p.ticked[i] = on;
                            }
                            cx.notify();
                        });
                    }),
            )
            .child(div().min_w_0().truncate().child(crate::chrome::text(g.title.clone())))
            .child(div().flex_1())
            .child(meta(pictures, cx))
            .into_any_element()
    });
    let any = pick.ticked.iter().any(|t| *t);
    let buttons = if restoring {
        vec![
            Button::new("backup-restore-stop")
                .label("Stop")
                .outline()
                .on_click(on(state, BackupSection::stop)),
        ]
    } else {
        vec![
            Button::new("backup-restore-cancel")
                .label("Cancel")
                .ghost()
                .on_click(on(state, |s, cx| {
                    s.pick = None;
                    cx.notify();
                })),
            Button::new("backup-restore-start")
                .label("Restore")
                .primary()
                .disabled(!any)
                .on_click(on(state, BackupSection::restore)),
        ]
    };
    div()
        .id("backup-restore-panel")
        .test_support()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(meta(
            "Tick the galleries to bring back. Each comes back as a new gallery; nothing is replaced.",
            cx,
        ))
        .children(rows)
        .child(button_row(buttons))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{last_line, when};
    use crate::prefs::BackupPrefs;
    use jiff::tz::TimeZone;

    const NOW: u64 = 1_796_000_000_000; // 2026-11-30 00:53:20 UTC

    #[test]
    fn last_line_words() {
        let tz = TimeZone::UTC;
        assert_eq!(when(NOW - 60_000, NOW, &tz), "today 00:52");
        assert_eq!(when(NOW - 86_400_000, NOW, &tz), "yesterday 00:53");
        assert_eq!(when(NOW - 3 * 86_400_000, NOW, &tz), "Nov 27 00:53");
        let mut p = BackupPrefs::default();
        assert_eq!(last_line(&p, NOW, &tz), "No backup yet");
        p.last_ms = Some(NOW);
        assert_eq!(last_line(&p, NOW, &tz), "The last backup didn't finish (today 00:53)");
        p.last_ok = true;
        p.last_checked = 412;
        assert_eq!(last_line(&p, NOW, &tz), "Last backup: today 00:53, 412 files checked");
    }
}
