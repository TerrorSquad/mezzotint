//! Settings › Sign-ins: the sites whose cookies are in the jar (each one's name, how many cookies and when the soonest
//! expires; never a cookie's name or value), **Forget** for one site, and **Import cookies.txt…**, the one way a
//! sign-in reaches the jar. The engine (`Downloads`) holds the jar; reading and writing it runs off the UI thread.
//!
//! Forget asks first rather than offering Undo: the jar is the engine's, not a library file an `Edit` writes, and an
//! undo would have to keep the cookies' values on the session's undo stack.

use crate::app::MezzotintApp;
use crate::chrome::{self, boxed_list, list_row, meta, section_title_help};
use crate::showme::anchor;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, AppContext as _, AsyncApp, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, Styled as _, Task, TestSupportExt as _, WeakEntity, Window, div,
};
use mezzotint_core::download::cookies::{Imported, SignIn};
use mezzotint_core::download::queue::Downloads;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

/// What the page says it is for.
pub const INTRO: &str = "Some sites show their full galleries only to people signed in. Mezzotint can use your sign-in, from your \
     browser's cookies.";
/// What the list says while the jar is empty.
pub const EMPTY: &str = "No sign-ins yet. In your browser, export a site's cookies as a cookies.txt file, then \
                         import it here.";
pub const IMPORT: &str = "Import cookies.txt…";
pub const FORGET_EXPIRED: &str = "Forget all expired";

/// The expired row's question: "Forget 3 expired cookies from 2 sites?". Counts only.
#[must_use]
pub fn forget_expired_text(cookies_n: usize, sites: usize) -> String {
    format!("Forget {}?", expired_text(cookies_n, sites))
}

/// "3 expired cookies from 2 sites"
fn expired_text(cookies_n: usize, sites: usize) -> String {
    let sites = if sites == 1 {
        "1 site".to_string()
    } else {
        format!("{sites} sites")
    };
    let what = if cookies_n == 1 {
        "1 expired cookie".to_string()
    } else {
        format!("{cookies_n} expired cookies")
    };
    format!("{what} from {sites}")
}

/// The page's own state while it shows: the site Forget asks about, a failed import's words, and a read or write
/// running.
#[derive(Default)]
pub struct SignInsState {
    asking: Option<String>,
    /// **Forget all expired** asking in its row.
    asking_expired: bool,
    message: Option<SharedString>,
    busy: bool,
}

/// "3 cookies"
fn cookies(n: usize) -> String {
    if n == 1 {
        "1 cookie".into()
    } else {
        format!("{n} cookies")
    }
}

/// When the soonest cookie expires, from now: "expires in 12 days", "expired", or "no expiry date" when every cookie
/// lasts until it is forgotten.
#[must_use]
pub fn expiry_text(soonest_ms: Option<u64>, now_ms: u64) -> String {
    const HOUR: u64 = 3_600_000;
    const DAY: u64 = 24 * HOUR;
    let Some(at) = soonest_ms else {
        return "no expiry date".into();
    };
    match at.saturating_sub(now_ms) {
        0 => "expired".into(),
        d if d < HOUR => "expires within the hour".into(),
        d if d < 2 * HOUR => "expires in 1 hour".into(),
        d if d < DAY => format!("expires in {} hours", d / HOUR),
        d if d < 2 * DAY => "expires in 1 day".into(),
        d => format!("expires in {} days", d / DAY),
    }
}

/// A row's second line: "3 cookies · expires in 12 days".
#[must_use]
pub fn row_line(s: &SignIn, now_ms: u64) -> String {
    format!("{} · {}", cookies(s.cookies), expiry_text(s.soonest_ms, now_ms))
}

/// The toast after an import: counts only, never a site's cookie or the file's name.
#[must_use]
pub fn imported_text(got: &Imported) -> String {
    let sites = if got.sites == 1 {
        "1 site".to_string()
    } else {
        format!("{} sites", got.sites)
    };
    let mut out = format!("Imported {} for {sites}.", cookies(got.cookies));
    match got.ignored {
        0 => {}
        1 => out.push_str(" 1 line wasn't a cookie Mezzotint could use."),
        n => {
            let _ = write!(out, " {n} lines weren't cookies Mezzotint could use.");
        }
    }
    out
}

/// The picker and the import behind **Import cookies.txt…**, shared by Settings › Sign-ins and the sign-in help card:
/// a file picked, read into the jar off the UI thread. `None` when nothing was picked; an error is plain words with
/// nothing of the file in it. The file is never changed or copied.
///
/// The engine is looked up only once the picker answers, and only while the library opened at `generation` is still
/// the one open: a lock, close or switch while the picker is up imports nothing, and nothing here holds the engine (so
/// its `OpenLibrary` and key) across the picker.
pub fn pick_and_import(generation: u64, cx: &mut Context<MezzotintApp>) -> Task<Option<Result<Imported, String>>> {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Import".into()),
    });
    cx.spawn(async move |this: WeakEntity<MezzotintApp>, cx: &mut AsyncApp| {
        let path: PathBuf = picked
            .await
            .ok()
            .and_then(Result::ok)
            .flatten()
            .and_then(|mut p| p.pop())?;
        let downloads: Arc<Downloads> = this
            .update(cx, |app, _| {
                (app.generation() == generation)
                    .then(|| app.downloads.clone())
                    .flatten()
            })
            .ok()
            .flatten()?;
        let now = crate::undo::now_ms();
        Some(
            cx.background_spawn(async move { downloads.import_cookies(&path, now) })
                .await,
        )
    })
}

impl MezzotintApp {
    /// **Import cookies.txt…**: a file picker, then the file read into the jar off the UI thread and a toast with the
    /// counts; a failure is said on the page in plain words. The file is never changed or copied.
    pub fn import_cookies(&mut self, state: &Entity<SignInsState>, cx: &mut Context<Self>) {
        if self.downloads.is_none() || state.read(cx).busy {
            return;
        }
        state.update(cx, |s, cx| {
            s.busy = true;
            s.message = None;
            cx.notify();
        });
        let (state, generation) = (state.clone(), self.generation());
        let task = pick_and_import(generation, cx);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let got = task.await;
            let _ = this.update(cx, |app, cx| {
                state.update(cx, |s, cx| {
                    s.busy = false;
                    if let Some(Err(e)) = &got {
                        s.message = Some(e.clone().into());
                    }
                    cx.notify();
                });
                if app.generation() == generation
                    && let Some(Ok(got)) = &got
                {
                    app.show_toast(imported_text(got), false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The confirmed **Forget all expired**: every expired cookie out of the jar (a site left with none goes too),
    /// written off the UI thread. No undo, like Forget.
    fn forget_expired(&mut self, state: &Entity<SignInsState>, cx: &mut Context<Self>) {
        let Some(dl) = self.downloads.clone() else { return };
        let state = state.clone();
        state.update(cx, |s, _| {
            s.asking_expired = false;
            s.busy = true;
        });
        let now = crate::undo::now_ms();
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx
                .background_spawn(async move { dl.forget_expired_sign_ins(now) })
                .await;
            let _ = this.update(cx, |_, cx| {
                state.update(cx, |s, cx| {
                    s.busy = false;
                    s.message = done.err().map(Into::into);
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// The confirmed **Forget**: every cookie of `site` out of the jar, written off the UI thread.
    fn forget_sign_in(&mut self, site: String, state: &Entity<SignInsState>, cx: &mut Context<Self>) {
        let Some(dl) = self.downloads.clone() else { return };
        let state = state.clone();
        state.update(cx, |s, _| {
            s.asking = None;
            s.busy = true;
        });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let done = cx.background_spawn(async move { dl.forget_sign_in(&site) }).await;
            let _ = this.update(cx, |_, cx| {
                state.update(cx, |s, cx| {
                    s.busy = false;
                    s.message = done.err().map(Into::into);
                    cx.notify();
                });
                cx.notify();
            });
        })
        .detach();
    }
}

/// One site's row: its name and counts, and Forget, which asks in the row first.
fn site_row(
    s: &SignIn,
    asking: bool,
    busy: bool,
    state: &Entity<SignInsState>,
    now_ms: u64,
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    let id = SharedString::from(format!("sign-in-{}", s.site));
    let line = if asking {
        "Mezzotint forgets this site's cookies. Your browser keeps its own.".to_string()
    } else {
        row_line(s, now_ms)
    };
    let title = if asking {
        format!("Forget the sign-in for {}?", s.site)
    } else {
        s.site.clone()
    };
    let text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(div().truncate().child(title.clone().test_text(title)))
        .child(meta(line, cx));
    let actions = if asking {
        let site = s.site.clone();
        let (yes, no) = (state.clone(), state.clone());
        div()
            .flex()
            .gap_2()
            .child(
                chrome::button(
                    SharedString::from(format!("sign-in-cancel-{}", s.site)),
                    crate::qa::Kind::Button,
                )
                .label("Cancel")
                .outline()
                .small()
                .on_click(move |_, _, cx| {
                    no.update(cx, |s, cx| {
                        s.asking = None;
                        cx.notify();
                    });
                }),
            )
            .child(
                chrome::button(
                    SharedString::from(format!("sign-in-confirm-{}", s.site)),
                    crate::qa::Kind::Button,
                )
                .label("Forget")
                .danger()
                .small()
                .on_click(cx.listener(move |app, _, _, cx| app.forget_sign_in(site.clone(), &yes, cx))),
            )
    } else {
        let (site, ask) = (s.site.clone(), state.clone());
        div().child(
            chrome::button(
                SharedString::from(format!("sign-in-forget-{}", s.site)),
                crate::qa::Kind::Button,
            )
            .label("Forget")
            .outline()
            .small()
            .disabled(busy)
            .on_click(move |_, _, cx| {
                ask.update(cx, |s, cx| {
                    s.asking = Some(site.clone());
                    s.asking_expired = false;
                    s.message = None;
                    cx.notify();
                });
            }),
        )
    };
    list_row(id, cx).child(text).child(actions).into_any_element()
}

/// The row under the sites: how many cookies have expired, and **Forget all expired**, which asks in the row first
/// and is disabled while none has.
fn expired_row(
    (n, sites): (usize, usize),
    asking: bool,
    busy: bool,
    state: &Entity<SignInsState>,
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    let (title, line) = if asking {
        (
            forget_expired_text(n, sites),
            "There is no undo. Your browser keeps its own cookies.".to_string(),
        )
    } else if n == 0 {
        ("Expired cookies".to_string(), "No cookie has expired".to_string())
    } else {
        ("Expired cookies".to_string(), expired_text(n, sites))
    };
    let text = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(div().truncate().child(title.clone().test_text(title)))
        .child(meta(line, cx));
    let actions = if asking {
        let (yes, no) = (state.clone(), state.clone());
        div()
            .flex()
            .gap_2()
            .child(
                chrome::button("sign-ins-expired-cancel", crate::qa::Kind::Button)
                    .label("Cancel")
                    .outline()
                    .small()
                    .on_click(move |_, _, cx| {
                        no.update(cx, |s, cx| {
                            s.asking_expired = false;
                            cx.notify();
                        });
                    }),
            )
            .child(
                chrome::button("sign-ins-expired-confirm", crate::qa::Kind::Button)
                    .label("Forget")
                    .danger()
                    .small()
                    .on_click(cx.listener(move |app, _, _, cx| app.forget_expired(&yes, cx))),
            )
    } else {
        let ask = state.clone();
        div().child(
            chrome::button("sign-ins-forget-expired", crate::qa::Kind::Button)
                .label(FORGET_EXPIRED)
                .outline()
                .small()
                .disabled(busy || n == 0)
                .on_click(move |_, _, cx| {
                    ask.update(cx, |s, cx| {
                        s.asking_expired = true;
                        s.asking = None;
                        s.message = None;
                        cx.notify();
                    });
                }),
        )
    };
    list_row("row-sign-ins-expired", cx)
        .child(text)
        .child(actions)
        .into_any_element()
}

/// The Sign-ins page; none without the engine (the page isn't listed then).
pub fn section(app: &MezzotintApp, window: &mut Window, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let dl = app.downloads.clone()?;
    let state = window.use_keyed_state("sign-ins-state", cx, |_, _| SignInsState::default());
    let (asking, asking_expired, busy, message) = {
        let s = state.read(cx);
        (s.asking.clone(), s.asking_expired, s.busy, s.message.clone())
    };
    // the jar in memory: a few sites, no disk read
    let signed = dl.sign_ins();
    let now = crate::undo::now_ms();
    let mut rows: Vec<AnyElement> = if signed.is_empty() {
        vec![
            div()
                .id("sign-ins-empty")
                .test_support()
                .px_4()
                .py_3()
                .child(meta(EMPTY, cx))
                .into_any_element(),
        ]
    } else {
        let mut rows: Vec<AnyElement> = signed
            .iter()
            .map(|s| site_row(s, asking.as_deref() == Some(s.site.as_str()), busy, &state, now, cx))
            .collect();
        let expired = dl.expired_sign_ins(now);
        // a question about nothing closes itself (the cookies went some other way)
        rows.push(expired_row(expired, asking_expired && expired.0 > 0, busy, &state, cx));
        rows
    };
    let import_state = state.clone();
    rows.push(
        list_row("row-sign-ins-import", cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child("From your browser".test_text("From your browser"))
                    .child(meta("A cookies.txt file, exported with a browser extension", cx)),
            )
            .child(anchor(
                "sign-ins-import",
                chrome::button("sign-ins-import-button", crate::qa::Kind::Button)
                    .label(IMPORT)
                    .outline()
                    .loading(busy)
                    .disabled(busy)
                    .on_click(cx.listener(move |app, _, _, cx| app.import_cookies(&import_state, cx))),
            ))
            .into_any_element(),
    );
    Some(
        anchor(
            "sign-ins",
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_title_help("Sign-ins", "sign-ins"))
                .child(meta(INTRO, cx))
                .child(boxed_list(None, rows, cx))
                .children(message.map(|m| {
                    div()
                        .id("sign-ins-message")
                        .test_support()
                        .text_color(cx.theme().danger)
                        .child(chrome::text(m))
                })),
        )
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{expiry_text, forget_expired_text, imported_text};
    use mezzotint_core::download::cookies::Imported;

    #[test]
    fn expiry_words() {
        let now = 1_800_000_000_000;
        let day = 86_400_000;
        assert_eq!(expiry_text(None, now), "no expiry date");
        assert_eq!(expiry_text(Some(now - 1), now), "expired");
        assert_eq!(expiry_text(Some(now), now), "expired");
        assert_eq!(expiry_text(Some(now + 60_000), now), "expires within the hour");
        assert_eq!(expiry_text(Some(now + 3 * 3_600_000), now), "expires in 3 hours");
        assert_eq!(expiry_text(Some(now + day + 5), now), "expires in 1 day");
        assert_eq!(expiry_text(Some(now + 12 * day + 5), now), "expires in 12 days");
    }

    #[test]
    fn forget_expired_question_counts_only() {
        assert_eq!(forget_expired_text(3, 2), "Forget 3 expired cookies from 2 sites?");
        assert_eq!(forget_expired_text(1, 1), "Forget 1 expired cookie from 1 site?");
    }

    #[test]
    fn import_toast_counts_only() {
        let got = Imported {
            sites: 2,
            cookies: 14,
            ignored: 3,
        };
        assert_eq!(
            imported_text(&got),
            "Imported 14 cookies for 2 sites. 3 lines weren't cookies Mezzotint could use."
        );
        let one = Imported {
            sites: 1,
            cookies: 1,
            ignored: 0,
        };
        assert_eq!(imported_text(&one), "Imported 1 cookie for 1 site.");
    }
}
