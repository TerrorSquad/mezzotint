//! The screens before a library is open (Key needed, a problem) and small shared pieces; the start screen is
//! `start_screen.rs`.

use crate::actions::Help;
use crate::app::MezzotintApp;
use crate::chrome;
use crate::look::ThemePref;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, Keystroke, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, relative,
};
use mezzotint_core::key::KeyState;
use mezzotint_core::paths::LibraryError;
use std::path::Path;

/// What went wrong, in plain words.
#[must_use]
pub fn problem_text(e: &LibraryError) -> String {
    match e {
        LibraryError::OutOfSight => crate::out_of_sight::NOT_AVAILABLE.into(),
        LibraryError::NotFound(p) => format!("Mezzotint can't find {}. {}", p.display(), crate::start_screen::MOVED),
        LibraryError::Unplugged(p) => {
            format!(
                "The pictures folder {} isn't there. Is the drive plugged in?",
                p.display()
            )
        }
        e => format!("The library didn't open: {e}"),
    }
}

fn page() -> gpui_kit::Div {
    div().flex().flex_col().gap_3().p_6().max_w(px(640.))
}

pub fn message(text: impl Into<SharedString>) -> AnyElement {
    page().child(text.into()).into_any_element()
}

/// A short grey label in the middle of its box (a tile without a picture).
#[must_use]
pub fn centred(text: &'static str) -> AnyElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .text_sm()
        .child(text)
        .into_any_element()
}

/// "Opening…" with a loader icon in the middle of its box, found by tests through its debug selector.
#[must_use]
pub fn opening() -> AnyElement {
    div()
        .debug_selector(|| "opening".into())
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .gap_2()
        .child(Icon::from(IconName::LoaderCircle))
        .child("Opening…")
        .into_any_element()
}

pub fn notice(text: SharedString, cx: &mut Context<MezzotintApp>) -> AnyElement {
    chrome::banner(
        IconName::Info,
        text,
        cx.listener(|app, _, _, cx| app.dismiss_notice(cx)),
        cx,
    )
}

/// The banner while a plugin call runs (ADR 0023): what runs, and **Stop** (`plugins.cancel`), which keeps nothing.
#[cfg(feature = "plugins")]
pub fn plugin_running(label: &str, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("plugin-running")
        .test_support()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .bg(theme.muted)
        .border_b_1()
        .border_color(theme.border)
        .child(Icon::from(IconName::Puzzle).text_color(theme.muted_foreground))
        .child(div().flex_1().child(chrome::text(format!("Running {label}…"))))
        .child(
            chrome::button("plugin-stop", crate::qa::Kind::Button)
                .label("Stop")
                .outline()
                .small()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::actions::CancelPlugin), cx)),
        )
        .into_any_element()
}
/// "N files need attention · Review" on Galleries after Verify found damage: Review shows the list in Settings.
pub fn verify_banner(n: usize, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let theme = cx.theme();
    let text = if n == 1 {
        "1 file needs attention".to_string()
    } else {
        format!("{n} files need attention")
    };
    div()
        .id("verify-banner")
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .bg(theme.muted)
        .border_b_1()
        .border_color(theme.border)
        .child(Icon::from(IconName::TriangleAlert).text_color(theme.warning))
        .child(div().flex_1().child(chrome::text(text)))
        .child(
            chrome::button("verify-review", crate::qa::Kind::Button)
                .label("Review")
                .outline()
                .small()
                .on_click(cx.listener(|app, _, _, cx| app.show(crate::showme::Place::Settings, "verify-run", cx))),
        )
        .child(
            chrome::icon_button("verify-banner-dismiss", IconName::Close, "Dismiss")
                .small()
                .on_click(cx.listener(|app, _, _, cx| {
                    app.verify_banner_off = true;
                    cx.notify();
                })),
        )
        .test_support()
        .into_any_element()
}

/// The welcome's one sentence, around quick-hide's key drawn as a keycap (M31 decision 1.3).
pub const WELCOME_LEAD: &str = "Download galleries or import your own pictures to begin, and press";
pub const WELCOME_TAIL: &str = "to cover the window at once.";
/// The sentence when quick-hide has no key bound.
pub const WELCOME_NO_KEY: &str = "Download galleries or import your own pictures to begin, and use Hide now in the sidebar to cover the window at once.";

/// The welcome's lead: the rows under it are the defaults as they stand.
pub const WELCOME_DEFAULTS: &str = "These are the defaults. Change any now, or later in Settings.";
/// What Search by look's row says: what it is, and that turning it on fetches nothing.
pub const WELCOME_LOOKS: &str = "Finds pictures by colour or likeness, on this computer. Turning it on downloads \
nothing; searching by words needs a model you fetch in Settings.";

/// The downloads' defaults in one line, from the engine's part of the prefs: the pace, the hours, a speed limit.
#[must_use]
pub fn downloads_summary(d: &crate::prefs::DownloadPrefs) -> String {
    if d.pause_all {
        return "Paused: Pause everything is on".into();
    }
    let pace = match (d.pages_per_minute, d.pictures_per_minute) {
        (None, None) => "Polite: each site's own pace".to_string(),
        (Some(n), _) => format!("Polite: at most {n} pages a minute from each site"),
        (None, Some(_)) => "Polite: slower than each site's own pace".to_string(),
    };
    let when = match d.hours {
        None => "any time of day".to_string(),
        Some([from, to]) => format!("only from {from:02}:00 to {to:02}:00"),
    };
    let limit = if d.max_kbps.is_some() {
        ", with a speed limit"
    } else {
        ""
    };
    format!("{pace}, {when}{limit}")
}

/// One of the welcome's rows: its label, a muted line under it, the control on the right.
fn welcome_row(
    id: &'static str,
    label: &'static str,
    line: impl Into<SharedString>,
    control: impl IntoElement,
    cx: &Context<MezzotintApp>,
) -> AnyElement {
    chrome::list_row(id, cx)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(chrome::text(label))
                .child(chrome::meta(line, cx)),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

/// The welcome's rows: the defaults, each with what changes it.
fn welcome_rows(app: &MezzotintApp, cx: &mut Context<MezzotintApp>) -> Vec<AnyElement> {
    let theme_now = app.prefs.appearance.theme;
    let modes = div().flex().gap_1().children(
        [
            ("welcome-theme-system", "System", ThemePref::System),
            ("welcome-theme-light", "Light", ThemePref::Light),
            ("welcome-theme-dark", "Dark", ThemePref::Dark),
        ]
        .map(|(id, label, pref)| {
            chrome::button(id, crate::qa::Kind::Toggle)
                .label(label)
                .small()
                .outline()
                .selected(theme_now == pref)
                .on_click(cx.listener(move |app, _, _, cx| {
                    let look = crate::look::Look {
                        theme: pref,
                        ..app.prefs.appearance.clone()
                    };
                    app.set_look(look, cx);
                }))
        }),
    );
    let mut rows = vec![welcome_row(
        "welcome-row-theme",
        "Light or dark",
        "System follows your computer's appearance.",
        modes,
        cx,
    )];
    if !app.encrypted() {
        rows.push(welcome_row(
            "welcome-row-encrypt",
            "Encryption",
            "This library isn't encrypted. Now, with little in it, is the quickest time to encrypt it.",
            chrome::button("welcome-encrypt", crate::qa::Kind::Button)
                .label("Encrypt this library\u{2026}")
                .small()
                .outline()
                .on_click(cx.listener(|app, _, _, cx| app.open_encrypt_dialog(cx))),
            cx,
        ));
    }
    rows.push(welcome_row(
        "welcome-row-downloads",
        "How downloads behave",
        downloads_summary(&app.prefs.downloads),
        chrome::button("welcome-downloads", crate::qa::Kind::Button)
            .label("Change\u{2026}")
            .small()
            .outline()
            .on_click(cx.listener(|app, _, _, cx| app.open_settings(crate::settings::Category::Downloads, cx))),
        cx,
    ));
    rows.push(welcome_row(
        "welcome-row-looks",
        "Search by look",
        WELCOME_LOOKS,
        chrome::switch("welcome-looks")
            .checked(app.prefs.looks)
            .accessibility_label("Search by look")
            .on_click(cx.listener(|app, on: &bool, _, cx| app.set_looks(*on, cx))),
        cx,
    ));
    rows
}

/// The first-run welcome: a card in the notice slot (never a modal, so it blocks no click), drawn only on library
/// screens, so it can't show before unlock. The defaults as they stand, each changeable here or in Settings: Light
/// or dark; Encrypt this library (a plain one), into Settings' one Encrypt flow; how downloads behave, with Change…
/// into Settings › Downloads; Search by look (off, and fetching nothing when turned on). Then quick-hide's key as
/// bound now, drawn as a keycap, and Take the tour and Start. Nothing on it requests anything.
pub fn welcome(app: &MezzotintApp, hide_keys: &[Keystroke], cx: &mut Context<MezzotintApp>) -> AnyElement {
    // the key drawn as a keycap, as the cheat-sheet draws keys: a lone backtick in a sentence reads as a stray mark
    let sentence = if hide_keys.is_empty() {
        div().text_sm().child(chrome::text(WELCOME_NO_KEY)).into_any_element()
    } else {
        div()
            .id("welcome-hide-key")
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .text_sm()
            .child(chrome::text(WELCOME_LEAD))
            .children(hide_keys.iter().enumerate().map(|(i, k)| {
                chrome::keycap_for(k, cx)
                    .id(SharedString::from(format!("welcome-key-{i}")))
                    .test_support()
            }))
            .child(chrome::text(WELCOME_TAIL))
            .test_support()
            .into_any_element()
    };
    let rows = welcome_rows(app, cx);
    let theme = cx.theme();
    let buttons = chrome::button_row(vec![
        crate::chrome::button("welcome-tour", crate::qa::Kind::Button)
            .label("Take the tour")
            .outline()
            .small()
            .on_click(cx.listener(|app, _, window, cx| {
                app.welcome_done(cx);
                app.start_tour("first-look", window, cx);
            })),
        crate::chrome::button("welcome-start", crate::qa::Kind::Button)
            .label("Start")
            .primary()
            .small()
            .on_click(cx.listener(|app, _, _, cx| app.welcome_done(cx))),
    ]);
    div()
        .id("welcome")
        .flex()
        .flex_shrink_0()
        // a short window keeps most of its height for the screen: the rows scroll instead, Start always in sight
        .max_h(relative(0.4))
        .gap_3()
        .px_4()
        .py_3()
        .bg(theme.muted)
        .border_b_1()
        .border_color(theme.border)
        .child(Icon::from(IconName::BookOpen).text_color(theme.muted_foreground))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("welcome-body")
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(chrome::text("Welcome to Mezzotint")),
                                )
                                .child(div().text_sm().child(chrome::text(WELCOME_DEFAULTS))),
                        )
                        .child(chrome::boxed_list(None, rows, cx))
                        .child(sentence),
                )
                .child(buttons),
        )
        // findable by UI tests (a no-op in the app's own build)
        .test_support()
        .into_any_element()
}

/// Whether this run is newer than `last`, the version the library last ran (`prefs.json` `lastVersion`): the
/// update card is due. Never on a first run (`None`, the welcome shows instead), a version that doesn't read or a
/// downgrade.
#[must_use]
pub fn updated(last: Option<&str>) -> bool {
    use mezzotint_core::update::{CURRENT, is_newer, parse_tag};
    match (last.and_then(parse_tag), parse_tag(CURRENT)) {
        (Some(last), Some(now)) => is_newer(&now, &last),
        _ => false,
    }
}

/// After an update: "Updated to <version>", with **What's new** (that version's notes on the site, in the browser)
/// and **Dismiss**; either marks this version seen.
pub fn updated_card(cx: &mut Context<MezzotintApp>) -> AnyElement {
    let theme = cx.theme();
    div()
        .id("whats-new-notice")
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
                .child(chrome::text(format!("Updated to {}", mezzotint_core::update::CURRENT))),
        )
        .child(
            chrome::button("whats-new-open", crate::qa::Kind::Button)
                .label("What's new")
                .outline()
                .small()
                .on_click(cx.listener(|app, _, _, cx| app.whats_new_done(true, cx))),
        )
        .child(
            chrome::icon_button("whats-new-dismiss", IconName::Close, "Dismiss")
                .small()
                .on_click(cx.listener(|app, _, _, cx| app.whats_new_done(false, cx))),
        )
        // findable by UI tests (a no-op in the app's own build)
        .test_support()
        .into_any_element()
}

/// A startup card's quiet links to the guide on the site (an outside page, so drawn as links); Key needed adds the
/// encryption page.
pub(crate) fn help_links(encryption: bool) -> AnyElement {
    let encryption = encryption.then(|| {
        chrome::button("help-encryption", crate::qa::Kind::Link)
            .label("What does encryption protect?")
            .link()
            .on_click(chrome::open_help("encryption"))
    });
    div()
        .flex()
        .flex_wrap()
        .gap_4()
        .children(encryption)
        .child(
            chrome::button("startup-help", crate::qa::Kind::Link)
                .label("Help")
                .link()
                .on_click(|_, window, cx| window.dispatch_action(Box::new(Help), cx)),
        )
        .into_any_element()
}

/// What the first start says a library is, in one line (M31 decision 1.1).
pub const LIBRARY_IS: &str = "A library is a folder where Mezzotint keeps your galleries and pictures. Start a new one in \
                              the folder below, or open one you already have.";

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::fn_params_excessive_bools
)] // the screen's state, as `MezzotintApp` holds it
pub fn key_needed(
    data_dir: &Path,
    state: KeyState,
    // why it locked, when this is the screen after a lock
    after_lock: Option<crate::lock::LockCause>,
    input: &Entity<InputState>,
    // what the field asks for (`MezzotintApp::key_label`), and whether the library has a passphrase to switch from
    label: &'static str,
    has_passphrase: bool,
    said: Option<SharedString>,
    busy: bool,
    // **Where Mezzotint looked** is open
    places_shown: bool,
    // **Lost the key?** is open, and whether this library's keychain entry exists
    lost: Option<bool>,
    // **Remember on this computer** is ticked
    remember: bool,
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    if let Some(cause) = after_lock {
        return locked(
            input,
            label,
            has_passphrase,
            said,
            busy,
            cause,
            lost.is_some(),
            remember,
            cx,
        );
    }
    let lead = if label == crate::app::PASSPHRASE_PLACEHOLDER {
        KEY_LEAD
    } else {
        RECOVERY_LEAD
    };
    // the field first, with what to type in it; where Mezzotint looked for a key is behind a disclosure (M32 review
    // finding 7: the lookup order used to come before the field)
    let mut children = vec![
        div()
            .id("key-lead")
            .child(chrome::text(lead))
            .test_support()
            .into_any_element(),
        key_field(input, label),
    ];
    children.extend(switch_link(label, has_passphrase, cx));
    children.extend(said.clone().map(|s| {
        div()
            .id("key-message")
            .text_color(cx.theme().danger)
            .child(s)
            .into_any_element()
    }));
    children.push(remember_box(remember, cx));
    children.push(chrome::button_row(vec![
        // the way out when this isn't the library wanted, or its key is gone: another folder, as Switch library…
        chrome::button("key-open-other", crate::qa::Kind::Button)
            .label("Open another folder\u{2026}")
            .ghost()
            .on_click(cx.listener(|app, _, _, cx| app.choose_folder(cx))),
        chrome::button("try-again", crate::qa::Kind::Button)
            // what it does, typed key or not: a first visit has tried nothing yet (review 2026-12-02)
            .label("Open")
            .primary()
            .loading(busy)
            .on_click(cx.listener(|app, _, window, cx| app.try_again(window, cx))),
    ]));
    children.push(disclosure(
        "key-places",
        "Where Mezzotint looked",
        places_shown,
        |app, cx| {
            app.key_places_shown = !app.key_places_shown;
            cx.notify();
        },
        cx,
    ));
    if places_shown {
        let why =
            if [crate::app::WRONG_KEY, crate::app::WRONG_KEY_OR_PASSPHRASE].contains(&said.as_deref().unwrap_or("")) {
                None
            } else if state == KeyState::Wrong {
                Some("The key Mezzotint found there doesn't open this library.")
            } else {
                Some("Mezzotint found no key for this library there.")
            };
        let env_file = data_dir.parent().unwrap_or(data_dir).join(".env");
        children.push(
            div()
                .id("key-places-list")
                .flex()
                .flex_col()
                .gap_2()
                .child(chrome::meta(
                    "It looks in MEZZOTINT_KEY, then the file MEZZOTINT_ENV_FILE names, then this file, then the \
                     system keychain:",
                    cx,
                ))
                .child(chrome::path_box(env_file.display().to_string(), cx))
                .children(why.map(|w| chrome::meta(w, cx)))
                .test_support()
                .into_any_element(),
        );
    }
    children.push(disclosure(
        "key-lost",
        "Lost the key?",
        lost.is_some(),
        MezzotintApp::toggle_key_lost,
        cx,
    ));
    if let Some(in_keychain) = lost {
        children.push(
            div()
                .id("key-lost-text")
                .flex()
                .flex_col()
                .gap_2()
                .child(chrome::text(LOST_KEY))
                .child(chrome::text(LOST_KEY_WHERE))
                .children(in_keychain.then(|| chrome::meta(IN_KEYCHAIN, cx)))
                // its own width on the card's spine, in danger's colour (review 2026-12-11 L5)
                .child(
                    div().flex().child(
                        chrome::button("key-lost-delete", crate::qa::Kind::Button)
                            .label("Delete this library\u{2026}")
                            .danger()
                            .small()
                            .on_click(cx.listener(|app, _, window, cx| app.open_key_lost(window, cx))),
                    ),
                )
                .test_support()
                .into_any_element(),
        );
    }
    children.push(help_links(true));
    chrome::centred_card(IconName::KeyRound, "Key needed", children, cx)
}

/// **Lost the key?**: what losing it means, then where it might still be (ADR 0028 amended 2026-12-22).
pub const LOST_KEY: &str = "Without its passphrase or recovery key nothing in this library can be read again, by \
                            you, Mezzotint or anyone else: the encryption has no way back in.";
pub const LOST_KEY_WHERE: &str = "Before you give up, look where the recovery key might still be: the keychain on \
                                  another computer you used Mezzotint on, a .env file in a backup, a password \
                                  manager, or wherever you saved it when you encrypted the library.";
/// Locked's **Lost the key?** ends here: deleting is offered only at a start nothing opened, never after a lock (ADR
/// 0028 amended 2026-12-22), so a library locked a moment ago never looks lost.
pub const LOST_KEY_LOCKED: &str = "If it's gone for good, quit Mezzotint and start it again: when nothing opens the \
                                   library at the start, Key needed offers Delete this library\u{2026}.";
/// Said under **Lost the key?** when this library's own keychain entry exists: the key is there but wrong.
pub const IN_KEYCHAIN: &str = "Your keychain has an entry for this library; it didn't open it.";

/// **Remember on this computer**: Open or Unlock saves the key in the keychain first (review 2026-12-11 K4: a box
/// over the one primary button, as Encrypt has it, not a second button beside it).
fn remember_box(remember: bool, cx: &mut Context<MezzotintApp>) -> AnyElement {
    crate::qa::note(&"remember-key".into(), crate::qa::Kind::Toggle, None);
    gpui_kit::component::checkbox::Checkbox::new("remember-key")
        .checked(remember)
        .label("Remember on this computer")
        .on_click(cx.listener(|app, _: &bool, _, cx| app.toggle_remember_key(cx)))
        .into_any_element()
}

/// A ghost toggle with a chevron that shows or hides what is under it (Key needed's two, Locked's one), on the card's
/// leading edge (review 2026-12-11 L5).
fn disclosure(
    id: &'static str,
    label: &'static str,
    open: bool,
    toggle: fn(&mut MezzotintApp, &mut Context<MezzotintApp>),
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    div()
        .flex()
        .child(
            chrome::button(id, crate::qa::Kind::Toggle)
                .label(label)
                .icon(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .ghost()
                .small()
                .on_click(cx.listener(move |app, _, _, cx| toggle(app, cx))),
        )
        .into_any_element()
}

/// Key needed's first line, over the field, for a library with a passphrase (ADR 0016, amended 2026-12-22).
pub const KEY_LEAD: &str = "This library is encrypted. Type its passphrase.";
/// The same line after **Use the recovery key**, or for a library without a passphrase.
pub const RECOVERY_LEAD: &str = "This library is encrypted. Type its recovery key.";

/// The one field for a key or a passphrase, masked, named for what it asks for (it takes either).
fn key_field(input: &Entity<InputState>, label: &'static str) -> AnyElement {
    crate::qa::note(&"key-field".into(), crate::qa::Kind::Field, None);
    Input::new(input)
        .id("key-field")
        .aria_label(label)
        .mask_toggle()
        .into_any_element()
}

/// **Use the recovery key** under the field (and back, **Use the passphrase**): only where there is a passphrase.
fn switch_link(label: &'static str, has_passphrase: bool, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    let text = if label == crate::app::PASSPHRASE_PLACEHOLDER {
        "Use the recovery key"
    } else {
        "Use the passphrase"
    };
    // in a row, so the link is as wide as its words, not the card
    has_passphrase.then(|| {
        div()
            .flex()
            .child(
                chrome::button("key-use-recovery", crate::qa::Kind::Link)
                    .label(text)
                    .link()
                    .on_click(cx.listener(|app, _, window, cx| app.toggle_recovery(window, cx))),
            )
            .into_any_element()
    })
}

pub fn problem(text: &str, cx: &mut Context<MezzotintApp>) -> AnyElement {
    let children = [
        div().id("problem").child(text.to_string()).into_any_element(),
        chrome::button_row(vec![
            chrome::button("choose-other", crate::qa::Kind::Button)
                .label("Choose another folder…")
                .primary()
                .on_click(cx.listener(|app, _, _, cx| app.choose_folder(cx))),
        ]),
    ];
    chrome::centred_card(IconName::CircleAlert, "The library didn't open", children, cx)
}

/// What the locked screen says about a refusal: the field takes a key or a passphrase, so it never says which the
/// text was taken for.
#[must_use]
pub fn locked_says(said: SharedString) -> SharedString {
    if [crate::app::WRONG_KEY, crate::app::NOT_A_KEY].contains(&said.as_ref()) {
        crate::app::WRONG_KEY_OR_PASSPHRASE.into()
    } else {
        said
    }
}

/// The Locked screen's line under the passphrase field, over **Use the recovery key**.
pub const FORGOT_PASSPHRASE: &str = "Forgot your passphrase? Use the recovery key instead.";

/// Key needed after an auto-lock: the key field and Unlock, and nothing of the library (no names, no counts). Only a
/// typed key, or the keychain item the OS checks the person for first, opens it again. **Lost the key?** says where
/// it may be and how a start offers the delete, never the delete itself (review 2026-12-11 M1).
#[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)] // the card's state, as `MezzotintApp` holds it
fn locked(
    input: &Entity<InputState>,
    label: &'static str,
    has_passphrase: bool,
    said: Option<SharedString>,
    busy: bool,
    cause: crate::lock::LockCause,
    lost: bool,
    remember: bool,
    cx: &mut Context<MezzotintApp>,
) -> AnyElement {
    let said = said.map(locked_says);
    let mut children = vec![
        div()
            .id("locked-why")
            .child(chrome::text(crate::lock::locked_words(cause)))
            .into_any_element(),
        key_field(input, label),
    ];
    // the one question a locked screen raises, answered here: the guide can't open while locked (ADR 0036), and
    // the way out is the link just below
    if has_passphrase && label == crate::app::PASSPHRASE_PLACEHOLDER {
        children.push(
            div()
                .id("forgot-passphrase")
                .test_support()
                .child(chrome::meta(FORGOT_PASSPHRASE, cx))
                .into_any_element(),
        );
    }
    children.extend(switch_link(label, has_passphrase, cx));
    children.extend(said.map(|s| {
        div()
            .id("key-message")
            .text_color(cx.theme().danger)
            .child(s)
            .into_any_element()
    }));
    let mut buttons = Vec::new();
    if crate::unlock::available() {
        buttons.push(
            chrome::button("unlock-presence", crate::qa::Kind::Button)
                .label("Unlock with Touch ID or password")
                .outline()
                .on_click(cx.listener(|app, _, _, cx| app.unlock_presence(cx))),
        );
    }
    buttons.push(
        chrome::button("unlock-typed", crate::qa::Kind::Button)
            .label("Unlock")
            .primary()
            .loading(busy)
            .on_click(cx.listener(|app, _, window, cx| app.unlock(window, cx))),
    );
    children.push(remember_box(remember, cx));
    children.push(chrome::button_row(buttons));
    children.push(disclosure(
        "key-lost",
        "Lost the key?",
        lost,
        MezzotintApp::toggle_key_lost,
        cx,
    ));
    if lost {
        children.push(
            div()
                .id("key-lost-text")
                .flex()
                .flex_col()
                .gap_2()
                .child(chrome::text(LOST_KEY))
                .child(chrome::text(LOST_KEY_WHERE))
                .child(chrome::meta(LOST_KEY_LOCKED, cx))
                .test_support()
                .into_any_element(),
        );
    }
    chrome::centred_card(IconName::Lock, "Locked", children, cx)
}

#[cfg(test)]
mod tests {
    use super::updated;

    #[test]
    fn updated_table() {
        assert!(!updated(None), "a first run");
        assert!(!updated(Some(mezzotint_core::update::CURRENT)), "seen it");
        assert!(updated(Some("0.0.1")), "an older version");
        assert!(!updated(Some("999.0.0")), "a downgrade");
        for bad in ["", "yesterday", "2026-11-30", "1.2"] {
            assert!(!updated(Some(bad)), "{bad}");
        }
    }
}
