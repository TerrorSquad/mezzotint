//! Settings' **Reset to defaults**, at the foot of each page that holds preferences: the page's values as a new library
//! has them, put back through the same setters its rows use (so the theme applies, the speed limit reaches the engine,
//! start at login's file goes only when it is ours). A toast says so, and its **Undo** (or Ctrl+Z while it shows) puts
//! back the values it replaced. Memory only, like Keep both's toast: settings aren't library edits.
//!
//! Only the page's own preferences: never a downloaded model, an imported theme, a key override, a gallery's own view,
//! the passphrase, the jar or a site definition. Keyboard keeps its **Reset all keys**; Security, Backup and Sign-ins
//! hold data rather than preferences, and About holds none.

use crate::app::MezzotintApp;
use crate::background::DesktopPrefs;
use crate::customise::{SidebarPrefs, StartScreen, Toolbars};
use crate::gestures::GesturePrefs;
use crate::look::Look;
use crate::prefs::{DownloadPrefs, HideKey, Prefs, Privacy};
use crate::settings::Category;
use crate::slideshow::SlidePrefs;
use gpui_kit::component::Disableable as _;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div};
use mezzotint_core::looks::faces::Style;

/// The label, drawn on every page that has it.
pub const RESET: &str = "Reset to defaults";

/// Every value a page with **Reset to defaults** shows, and which of Desktop's rows this system draws.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // independent settings, each its row's own
pub struct Values {
    pub appearance: Look,
    pub viewer: SlidePrefs,
    pub gestures: GesturePrefs,
    pub blur: bool,
    pub hide_key: HideKey,
    pub privacy: Privacy,
    pub downloads: DownloadPrefs,
    pub looks: bool,
    pub face_style: Style,
    pub toolbars: Toolbars,
    pub sidebar: SidebarPrefs,
    pub start_screen: StartScreen,
    pub desktop: DesktopPrefs,
    pub start_at_login: bool,
    /// Desktop's tray rows and its Start at login row are drawn: what the page holds here, never reset themselves.
    pub tray: bool,
    pub login: bool,
}

impl Values {
    fn of(prefs: &Prefs, desktop: DesktopPrefs, start_at_login: bool, tray: bool, login: bool) -> Self {
        Values {
            appearance: prefs.appearance.clone(),
            viewer: prefs.viewer,
            gestures: prefs.gestures,
            blur: prefs.blur,
            hide_key: prefs.hide_key,
            privacy: prefs.privacy,
            downloads: prefs.downloads.clone(),
            looks: prefs.looks,
            face_style: prefs.face_blur.style(),
            toolbars: prefs.toolbars.clone(),
            sidebar: prefs.sidebar.clone(),
            start_screen: prefs.start_screen.clone(),
            desktop,
            start_at_login,
            tray,
            login,
        }
    }

    /// The window's values now.
    #[must_use]
    pub fn now(app: &MezzotintApp) -> Self {
        let login = crate::background::login_item(&|k: &str| (app.env)(k)).is_some();
        Values::of(&app.prefs, app.desktop, app.start_at_login, app.tray_shown(), login)
    }

    /// A new library's: the prefs' own `Default`s, and start at login off until asked; the rows drawn as `now`'s.
    fn fresh(now: &Values) -> Self {
        Values::of(&Prefs::default(), DesktopPrefs::default(), false, now.tray, now.login)
    }
}

/// Whether `page` has **Reset to defaults**.
#[must_use]
pub fn resets(page: Category) -> bool {
    matches!(
        page,
        Category::Appearance
            | Category::Browsing
            | Category::Viewer
            | Category::Privacy
            | Category::Downloads
            | Category::Looks
            | Category::Desktop
            | Category::Customise
    )
}

/// Copies `page`'s own values from `from` into `to`, and nothing else: the one place that says what each page holds.
pub fn copy(page: Category, from: &Values, to: &mut Values) {
    match page {
        Category::Appearance => {
            let (f, t) = (&from.appearance, &mut to.appearance);
            t.theme_id.clone_from(&f.theme_id);
            t.theme = f.theme;
            t.accent = f.accent;
            t.accent_custom.clone_from(&f.accent_custom);
            t.text_size = f.text_size;
            t.font.clone_from(&f.font);
            t.zoom = f.zoom;
            t.flat = f.flat;
        }
        Category::Browsing => {
            let (f, t) = (&from.appearance, &mut to.appearance);
            t.density = f.density;
            t.thumb_size = f.thumb_size;
            t.layout = f.layout;
            t.grid_animations = f.grid_animations;
            t.rotate_covers = f.rotate_covers;
        }
        Category::Viewer => {
            to.viewer = from.viewer;
            to.gestures = from.gestures;
        }
        Category::Privacy => {
            to.blur = from.blur;
            // Blur faces' Style sits on this page
            to.face_style = from.face_style;
            to.hide_key = from.hide_key;
            // the row is drawn only where the system lets an app ask (macOS)
            if crate::sharing::AVAILABLE {
                to.privacy = from.privacy;
            }
        }
        Category::Downloads => {
            // Pause everything is the sidebar's switch (and the panic key's hold), not a row on this page
            to.downloads = DownloadPrefs {
                pause_all: to.downloads.pause_all,
                ..from.downloads.clone()
            };
        }
        Category::Looks => {
            to.looks = from.looks;
        }
        Category::Desktop => {
            if to.tray {
                to.desktop = from.desktop;
            }
            if to.login {
                to.start_at_login = from.start_at_login;
            }
        }
        Category::Customise => {
            to.toolbars = from.toolbars.clone();
            // folding away is the sidebar's own switch, and what grew stays grown (as the Sidebar section's Reset
            // keeps both)
            to.sidebar = SidebarPrefs {
                folded: to.sidebar.folded,
                grown: to.sidebar.grown.clone(),
                ..from.sidebar.clone()
            };
            to.start_screen = from.start_screen.clone();
        }
        Category::Security | Category::Backup | Category::SignIns | Category::Keyboard | Category::About => {}
    }
}

/// `now` with `page`'s values a new library's.
#[must_use]
pub fn defaults(page: Category, now: &Values) -> Values {
    let mut d = now.clone();
    copy(page, &Values::fresh(now), &mut d);
    d
}

/// Every value on `page` is already its default (the button is greyed).
#[must_use]
pub fn at_defaults(page: Category, now: &Values) -> bool {
    defaults(page, now) == *now
}

/// What a reset's toast puts back: the page and the values before it.
#[derive(Debug, Clone)]
pub struct Replaced {
    pub page: Category,
    pub before: Values,
}

impl MezzotintApp {
    /// Sets `v` through each row's own setter, where it differs; Settings' controls are made again from the result.
    fn put_settings(&mut self, v: Values, cx: &mut Context<Self>) {
        let now = Values::now(self);
        if v.appearance != now.appearance {
            self.set_look(v.appearance, cx);
        }
        self.set_slide_prefs(v.viewer, cx);
        self.set_gestures(v.gestures, cx);
        self.set_blur(v.blur, cx);
        if v.hide_key != now.hide_key {
            self.set_hide_key(v.hide_key, cx);
        }
        self.set_hide_sharing(v.privacy.hide_from_sharing, cx);
        self.set_download_prefs(v.downloads, cx);
        if v.looks != now.looks {
            self.set_looks(v.looks, cx);
        }
        self.set_face_style(v.face_style, cx);
        self.set_toolbars(v.toolbars, cx);
        self.set_sidebar(v.sidebar, cx);
        self.set_start_screen(v.start_screen, cx);
        self.set_desktop(v.desktop, cx);
        self.set_start_at_login(v.start_at_login, cx);
        // the slider, the selects and the fields hold their own copies
        self.settings_stale = true;
        cx.notify();
    }

    /// **Reset to defaults** on `page`: its values a new library's, and a toast with Undo.
    pub fn reset_settings_page(&mut self, page: Category, cx: &mut Context<Self>) {
        let before = Values::now(self);
        if self.library.is_none() || !resets(page) || at_defaults(page, &before) {
            return;
        }
        self.put_settings(defaults(page, &before), cx);
        self.show_toast(format!("{} is back to its defaults", page.label()), false, cx);
        if let Some(t) = &mut self.toast {
            t.reset = Some(Box::new(Replaced { page, before }));
        }
    }

    /// The toast's Undo (or Ctrl+Z while it shows): the page's values as they were before the reset.
    pub(crate) fn undo_reset(&mut self, r: &Replaced, cx: &mut Context<Self>) {
        self.toast = None;
        if self.library.is_some() {
            let mut v = Values::now(self);
            copy(r.page, &r.before, &mut v);
            self.put_settings(v, cx);
        }
        cx.notify();
    }
}

/// The button at the foot of `page`, where it has one; greyed while the page is at its defaults.
pub fn button(app: &MezzotintApp, page: Category, cx: &mut Context<MezzotintApp>) -> Option<AnyElement> {
    resets(page).then(|| {
        div()
            .flex()
            .child(
                crate::chrome::button("settings-reset", crate::qa::Kind::Button)
                    .label(RESET)
                    .outline()
                    .disabled(at_defaults(page, &Values::now(app)))
                    .on_click(cx.listener(move |app, _, _, cx| app.reset_settings_page(page, cx))),
            )
            .into_any_element()
    })
}

#[cfg(test)]
mod tests {
    use super::{Category, Values, at_defaults, copy, defaults, resets};
    use crate::background::DesktopPrefs;
    use crate::prefs::Prefs;

    fn fresh() -> Values {
        Values::of(&Prefs::default(), DesktopPrefs::default(), false, true, true)
    }

    #[test]
    fn a_new_library_is_at_every_pages_defaults() {
        for page in Category::ALL {
            assert!(at_defaults(page, &fresh()), "{page:?}");
        }
    }

    #[test]
    fn a_page_resets_only_its_own_values() {
        let mut v = fresh();
        v.appearance.accent = crate::look::Accent::Teal;
        v.appearance.density = crate::look::Density::Compact;
        v.downloads.max_kbps = Some(64);
        v.downloads.pause_all = true;
        v.sidebar.folded = true;
        v.sidebar.width_rem = 18.;
        assert!(!at_defaults(Category::Appearance, &v) && !at_defaults(Category::Browsing, &v));
        let d = defaults(Category::Appearance, &v);
        assert_eq!(d.appearance.accent, crate::look::Accent::default());
        assert_eq!(d.appearance.density, crate::look::Density::Compact, "Browsing's");
        let mut moving = fresh();
        moving.appearance.rotate_covers = true;
        moving.appearance.grid_animations = crate::moving::GridPlay::Always;
        assert!(!at_defaults(Category::Browsing, &moving) && at_defaults(Category::Appearance, &moving));
        let d = defaults(Category::Browsing, &moving);
        assert_eq!(
            (d.appearance.rotate_covers, d.appearance.grid_animations),
            (false, crate::moving::GridPlay::Hover),
            "Browsing's Reset puts both back"
        );
        let d = defaults(Category::Downloads, &v);
        assert_eq!(
            (d.downloads.max_kbps, d.downloads.pause_all),
            (None, true),
            "Pause everything stays"
        );
        let d = defaults(Category::Customise, &v);
        assert_eq!(
            (d.sidebar.width_rem, d.sidebar.folded),
            (crate::customise::SIDEBAR_DEFAULT_REM, true),
            "folding stays"
        );
        // what grew in a sidebar that grows stays grown (M46): a reset isn't a way to every row
        let mut growing = fresh();
        growing.sidebar.grown = Some(vec!["nav.trash".into()]);
        growing.sidebar.hidden = vec!["nav.starred".into()];
        let d = defaults(Category::Customise, &growing);
        assert_eq!(d.sidebar.grown, growing.sidebar.grown, "grown stays");
        assert!(d.sidebar.hidden.is_empty(), "hidden rows come back");
        // pages without the button change nothing
        for page in Category::ALL.into_iter().filter(|p| !resets(*p)) {
            let mut to = v.clone();
            copy(page, &fresh(), &mut to);
            assert_eq!(to, v, "{page:?}");
        }
    }

    #[test]
    fn desktop_resets_only_the_rows_drawn() {
        let mut v = fresh();
        v.desktop.keep_running = false;
        v.start_at_login = true;
        v.tray = false;
        let d = defaults(Category::Desktop, &v);
        assert!(!d.start_at_login && !d.desktop.keep_running, "no tray row: kept");
        v.login = false;
        assert!(at_defaults(Category::Desktop, &v), "nothing drawn differs");
    }
}
