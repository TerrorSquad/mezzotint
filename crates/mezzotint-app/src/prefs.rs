//! The app's own settings, `<data>/mezzotint/prefs.json` (sealed with the key in use).

use crate::actions::Overrides;
use crate::bookmarklet::DEFAULT_PATTERN;
use crate::customise::{SidebarPrefs, StartScreen, Toolbars};
use crate::gestures::GesturePrefs;
use crate::look::Look;
use crate::reading::SpreadPrefs;
use crate::slideshow::SlidePrefs;
use mezzotint_core::download::own_prefs::field_by_field;
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::paths::LibraryError;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

const FILE: &str = "prefs.json";

#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum HideKey {
    #[default]
    Backquote,
    F9,
}

/// Settings' Privacy switches beyond the cover's. `hide_from_sharing`: the window kept out of screen shares and
/// recordings (macOS only, `sharing.rs`), off by default.
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Privacy {
    pub hide_from_sharing: bool,
}

/// The idle times auto-lock offers, in minutes.
pub const IDLE_CHOICES: [u32; 5] = [5, 10, 15, 30, 60];

/// Auto-lock (an encrypted library only): after `idle_min` minutes without input, and when the computer goes to
/// sleep. `on_screen_lock` locks when the desktop's screen locks (a plain library is covered instead). All off by
/// default.
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoLock {
    pub idle_min: Option<u32>,
    pub on_sleep: bool,
    pub on_screen_lock: bool,
}

impl AutoLock {
    /// An idle time not in `IDLE_CHOICES` (a hand-edited file) as the nearest one.
    #[must_use]
    pub fn snapped(self) -> AutoLock {
        AutoLock {
            idle_min: self
                .idle_min
                .map(|m| IDLE_CHOICES.into_iter().min_by_key(|c| c.abs_diff(m)).unwrap_or(m)),
            ..self
        }
    }
}

/// Settings › Backup: the folder chosen and how the last **Back up now** went. No schedule: a backup runs when asked.
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct BackupPrefs {
    pub dir: Option<String>,
    /// When the last backup ended (finished or failed), in ms since 1970.
    pub last_ms: Option<u64>,
    pub last_ok: bool,
    /// Files copied and read back by the last backup that finished.
    pub last_checked: usize,
}

/// The Plugins screen's **Directory** tab (ADR 0025): `on` once the owner first pressed **Check the directory**; its
/// button reads **Refresh** after. It never fetches by itself, on or off: the list is asked for only on a click.
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DirectoryPrefs {
    pub on: bool,
}

/// Settings › Search by look's Blur faces style (ADR 0038): how a blurred gallery's faces are hidden, for the whole
/// library. A word this version doesn't know reads as Blur.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct FaceBlurPrefs {
    pub style: String,
}

impl Default for FaceBlurPrefs {
    fn default() -> Self {
        FaceBlurPrefs::of(mezzotint_core::looks::faces::Style::Blur)
    }
}

impl FaceBlurPrefs {
    #[must_use]
    pub fn style(&self) -> mezzotint_core::looks::faces::Style {
        mezzotint_core::looks::faces::Style::from_word(&self.style)
    }

    #[must_use]
    pub fn of(style: mezzotint_core::looks::faces::Style) -> Self {
        FaceBlurPrefs {
            style: style.word().into(),
        }
    }
}

/// Settings › About's update check (ADR 0026, decision 5): off until the owner turns on **Check for updates**.
/// `last_checked` is when the last check ran (it failed or not), in ms since 1970; `latest` the newer release it
/// found, if any; `dismissed` the version whose banner the owner dismissed.
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct UpdatePrefs {
    pub check: bool,
    pub last_checked: Option<u64>,
    pub latest: Option<LatestRelease>,
    pub dismissed: Option<String>,
}

/// A newer release a check found: its version and its release page (on `update::RELEASES_PAGE`, checked again
/// before it is opened).
#[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct LatestRelease {
    pub version: String,
    pub url: String,
}

/// The recovery key check (M46 decision 9): when the Galleries banner asks again (`due_ms`, ms since 1970) and when a
/// try passed (`done_ms`; the banner goes for good). No record on an encrypted library is due now.
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct RecoveryCheck {
    pub due_ms: Option<u64>,
    pub done_ms: Option<u64>,
}

/// Settings › Security's part of the file the window keeps: the recovery key check, left out until there is one.
#[derive(Serialize, Deserialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SecurityPrefs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_check: Option<RecoveryCheck>,
}

/// Settings › Downloads and Pause everything: the engine's part of the file, read alike by `mezzotint-cli`.
pub use mezzotint_core::download::own_prefs::DownloadPrefs;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[allow(clippy::struct_excessive_bools)] // independent switches, each its own setting
pub struct Prefs {
    pub blur: bool,
    pub hide_key: HideKey,
    #[serde(deserialize_with = "lenient")]
    pub viewer: SlidePrefs,
    /// What the Send to Mezzotint bookmarklet takes for a gallery address ("/gallery/{id}").
    pub gallery_pattern: String,
    /// Theme, accent, text size, density and thumbnail size, each read on its own.
    #[serde(deserialize_with = "lenient")]
    pub appearance: Look,
    #[serde(deserialize_with = "lenient")]
    pub auto_lock: AutoLock,
    /// The first-run welcome was dismissed.
    pub welcomed: bool,
    /// The first-time hints put away with **Got it** (`hints::HINTS` ids); **Show tips again** empties it.
    pub hints_seen: Vec<String>,
    /// The version the library last ran ("0.5.0"): a newer one shows the update card once (`screens::updated`).
    pub last_version: Option<String>,
    /// Settings' Search by look: the indexer looks at pictures only while this is on.
    pub looks: bool,
    #[serde(deserialize_with = "lenient")]
    pub backup: BackupPrefs,
    #[serde(deserialize_with = "lenient")]
    pub downloads: DownloadPrefs,
    /// Settings' Viewer section: what the wheel, a double-click and a swipe do.
    #[serde(deserialize_with = "lenient")]
    pub gestures: GesturePrefs,
    /// The viewer's View menu: how a two-page spread pairs and reads.
    #[serde(deserialize_with = "lenient")]
    pub spread: SpreadPrefs,
    /// The sidebar's Safe mode (ADR 0019): only galleries marked safe show, applied at every open.
    pub safe_mode: bool,
    #[serde(deserialize_with = "lenient")]
    pub privacy: Privacy,
    /// Changed keys, per action id (`actions::Overrides`). Read entry by entry: a value that isn't a list of names
    /// is dropped, a key or id this version doesn't know is kept to be written back.
    #[serde(deserialize_with = "keys_lenient")]
    pub keys: Overrides,
    /// The buttons on each toolbar (`customise`), each place on its own; ids this version doesn't know are kept.
    #[serde(deserialize_with = "lenient")]
    pub toolbars: Toolbars,
    /// The sidebar's width, order, hidden and folded sections, and what grew (`grown`).
    #[serde(deserialize_with = "sidebar_lenient")]
    pub sidebar: SidebarPrefs,
    /// The screen to open on (a screen that doesn't read is Galleries).
    #[serde(deserialize_with = "whole_or_default")]
    pub start_screen: StartScreen,
    /// The last top-level screen used (never a gallery), for "The last screen I used".
    pub last_screen: Option<StartScreen>,
    #[serde(deserialize_with = "lenient")]
    pub directory: DirectoryPrefs,
    #[serde(deserialize_with = "lenient")]
    pub updates: UpdatePrefs,
    #[serde(deserialize_with = "lenient")]
    pub face_blur: FaceBlurPrefs,
    /// The recovery key check's times (`security.recoveryCheck`).
    #[serde(deserialize_with = "security_lenient")]
    pub security: SecurityPrefs,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            blur: false,
            hide_key: HideKey::default(),
            viewer: SlidePrefs::default(),
            gallery_pattern: DEFAULT_PATTERN.into(),
            appearance: Look::default(),
            auto_lock: AutoLock::default(),
            welcomed: false,
            hints_seen: Vec::new(),
            last_version: None,
            looks: false,
            backup: BackupPrefs::default(),
            downloads: DownloadPrefs::default(),
            gestures: GesturePrefs::default(),
            spread: SpreadPrefs::default(),
            safe_mode: false,
            privacy: Privacy::default(),
            keys: Overrides::new(),
            toolbars: Toolbars::default(),
            sidebar: SidebarPrefs::default(),
            start_screen: StartScreen::default(),
            last_screen: None,
            directory: DirectoryPrefs::default(),
            updates: UpdatePrefs::default(),
            face_blur: FaceBlurPrefs::default(),
            security: SecurityPrefs::default(),
        }
    }
}

impl Prefs {
    /// The defaults when the file is missing or isn't valid; any other failure too, but with a warning, since prefs
    /// are never worth refusing to open the library over.
    pub fn load(lib: &OpenLibrary) -> Prefs {
        Self::load_noting(lib).0
    }

    /// `load`, and whether `prefs.json` was there at all (one that won't read counts as there): a library opened with
    /// none and no galleries is a new one, whose sidebar grows with use (M46).
    pub fn load_noting(lib: &OpenLibrary) -> (Prefs, bool) {
        // a link or anything else in its place is there too: only a name that's free is a new library's
        let existed = std::fs::symlink_metadata(lib.paths().own_dir.join(FILE)).is_ok();
        let raw = lib.read_own_json(FILE, Value::Null).unwrap_or_else(|e| {
            // the error's kind only: its text could carry a path
            eprintln!("mezzotint: prefs.json didn't open ({}), using the defaults", kind(&e));
            Value::Null
        });
        let mut prefs: Prefs = field_by_field(raw);
        prefs.viewer = prefs.viewer.snapped();
        prefs.auto_lock = prefs.auto_lock.snapped();
        prefs.gallery_pattern = crate::bookmarklet::capped(&prefs.gallery_pattern);
        prefs.sidebar = prefs.sidebar.clamped();
        (prefs, existed)
    }

    pub fn save(&self, lib: &OpenLibrary) -> Result<(), LibraryError> {
        // only our own keys: the download engine keeps its slow-downs (`sites`) in the same file
        let fields = serde_json::to_value(self).map_err(std::io::Error::other)?;
        lib.update_own_json(FILE, |v| {
            if let (Value::Object(out), Value::Object(mut fields)) = (v, fields) {
                // `keys` entries this version can't read (a newer one's shapes) are kept as they were
                if let (Some(Value::Object(old)), Some(Value::Object(new))) = (out.get("keys"), fields.get_mut("keys"))
                {
                    for (id, value) in old {
                        let list = matches!(value, Value::Array(a) if a.iter().all(Value::is_string));
                        if !list && !new.contains_key(id) {
                            new.insert(id.clone(), value.clone());
                        }
                    }
                }
                // a newer version's fields inside these objects are kept too
                for section in ["sidebar", "toolbars", "security"] {
                    if let (Some(Value::Object(old)), Some(Value::Object(new))) =
                        (out.get(section), fields.get_mut(section))
                    {
                        for (k, value) in old {
                            new.entry(k.clone()).or_insert_with(|| value.clone());
                        }
                    }
                }
                out.extend(fields);
            }
        })
    }
}

/// `field_by_field` for a nested settings object.
fn lenient<'de, D: Deserializer<'de>, T: Serialize + DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(field_by_field(Value::deserialize(d)?))
}

/// `lenient` for the sidebar, with `grown` read on its own: the default leaves it out (`None` isn't written), so
/// `field_by_field` would take it for a name it doesn't know and drop it. One that isn't a list of names is `None`.
fn sidebar_lenient<'de, D: Deserializer<'de>>(d: D) -> Result<SidebarPrefs, D::Error> {
    let mut raw = Value::deserialize(d)?;
    let grown = raw
        .as_object_mut()
        .and_then(|o| o.remove("grown"))
        .and_then(|g| serde_json::from_value::<Option<Vec<String>>>(g).ok())
        .flatten();
    let mut sidebar: SidebarPrefs = field_by_field(raw);
    sidebar.grown = grown;
    Ok(sidebar)
}

/// `lenient` for Settings › Security's part, with `recoveryCheck` read on its own: the default leaves it out (`None`
/// isn't written), so `field_by_field` would drop it. One that isn't an object is `None`; inside it, field by field.
fn security_lenient<'de, D: Deserializer<'de>>(d: D) -> Result<SecurityPrefs, D::Error> {
    let raw = Value::deserialize(d)?;
    let recovery_check = match raw.get("recoveryCheck") {
        Some(v @ Value::Object(_)) => Some(field_by_field::<RecoveryCheck>(v.clone())),
        _ => None,
    };
    Ok(SecurityPrefs { recovery_check })
}

/// `T` from the whole value, or its default: for a tagged enum, whose variants' fields `field_by_field` would drop.
fn whole_or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

fn keys_lenient<'de, D: Deserializer<'de>>(d: D) -> Result<Overrides, D::Error> {
    let Value::Object(map) = Value::deserialize(d)? else {
        return Ok(Overrides::new());
    };
    let keys: Overrides = map
        .into_iter()
        .filter_map(|(id, keys)| {
            let Value::Array(keys) = keys else { return None };
            keys.into_iter()
                .map(|k| k.as_str().map(String::from))
                .collect::<Option<Vec<_>>>()
                .map(|keys| (id, keys))
        })
        .collect();
    Ok(keys)
}

fn kind(e: &LibraryError) -> &'static str {
    match e {
        LibraryError::Stored(_) => "unreadable or sealed with another key",
        LibraryError::Io(_) => "file error",
        _ => "error",
    }
}

#[cfg(test)]
mod tests {
    use super::{AutoLock, HideKey, Prefs};
    use crate::look::{Accent, Density, Look, TextSize, ThemePref, ThumbSize};
    use crate::slideshow::{Bars, Order, SlidePrefs, Transition};
    use mezzotint_core::key::Key;
    use mezzotint_core::library::OpenLibrary;
    use mezzotint_core::stored::write_stored;

    const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn open(dir: &std::path::Path, key: Option<&str>) -> OpenLibrary {
        let key = key.map(|k| Key::parse(k).unwrap());
        if let Some(k) = &key {
            write_stored(&dir.join("key-check"), mezzotint_core::key::CHECK_TEXT, Some(k)).unwrap();
        }
        std::fs::create_dir_all(dir.join("images")).unwrap();
        OpenLibrary::open(dir.to_path_buf(), &|_: &str| None, key).unwrap()
    }

    #[test]
    fn prefs_round_trip_plain_and_sealed() {
        for key in [None, Some(K1)] {
            let d = tempfile::tempdir().unwrap();
            let lib = open(d.path(), key);
            assert_eq!(Prefs::load(&lib), Prefs::default(), "missing gives the defaults");
            let prefs = Prefs {
                blur: true,
                hide_key: HideKey::F9,
                ..Prefs::default()
            };
            prefs.save(&lib).unwrap();
            assert_eq!(Prefs::load(&lib), prefs);
            let raw = std::fs::read(d.path().join("mezzotint/prefs.json")).unwrap();
            assert_eq!(mezzotint_core::sealed::is_sealed(&raw), key.is_some(), "{key:?}");
        }
    }

    #[test]
    fn prefs_bad_json_is_the_default() {
        let d = tempfile::tempdir().unwrap();
        let lib = open(d.path(), None);
        std::fs::write(d.path().join("mezzotint/prefs.json"), "{nope").unwrap();
        assert_eq!(Prefs::load(&lib), Prefs::default());
    }

    #[test]
    fn prefs_long_pattern_capped() {
        let d = tempfile::tempdir().unwrap();
        let lib = open(d.path(), None);
        let long = format!("/g/{{id}}{}", "x".repeat(2000));
        let raw = serde_json::json!({ "galleryPattern": long }).to_string();
        std::fs::write(d.path().join("mezzotint/prefs.json"), raw).unwrap();
        let p = Prefs::load(&lib);
        assert_eq!(p.gallery_pattern.chars().count(), crate::bookmarklet::MAX_PATTERN);
        assert!(long.starts_with(&p.gallery_pattern));
    }

    #[test]
    fn prefs_read_their_names() {
        let p: Prefs = serde_json::from_str(r#"{"blur":true,"hideKey":"F9"}"#).unwrap();
        assert_eq!(
            p,
            Prefs {
                blur: true,
                hide_key: HideKey::F9,
                ..Prefs::default()
            }
        );
        assert_eq!(
            serde_json::to_string(&Prefs::default()).unwrap(),
            r#"{"blur":false,"hideKey":"Backquote","viewer":{"interval":3000,"transition":"fade","loop":true,"order":"gallery","wrap":false,"bars":"fade","opensAt":"fit","keepZoom":false,"moveOn":false},"galleryPattern":"/gallery/{id}","appearance":{"theme":"system","accent":"blue","textSize":"default","density":"comfortable","thumbSize":"medium","font":null,"accentCustom":null,"themeId":null,"layout":"square","zoom":1.0,"gridAnimations":"hover","rotateCovers":false,"flat":false},"autoLock":{"idleMin":null,"onSleep":false,"onScreenLock":false},"welcomed":false,"hintsSeen":[],"lastVersion":null,"looks":false,"backup":{"dir":null,"lastMs":null,"lastOk":false,"lastChecked":0},"downloads":{"maxKbps":null,"hours":null,"pauseAll":false,"pagesPerMinute":null,"picturesPerMinute":null,"smallest":{"longSide":null,"width":null,"height":null},"galleriesAtOnce":null,"galleriesPerSite":null,"slowDown":false,"webp":false,"stripExif":false,"skipSimilar":null,"maxVideoMb":null,"minFreeGb":null,"askPictures":null,"askMb":null,"retryMode":null,"retryHours":null,"retryEveryMin":null,"retryTries":null,"skipWords":[],"onlyWords":[]},"gestures":{"wheel":"zoom","doubleClick":"actualSize","swipe":true},"spread":{"coverAlone":true,"rightToLeft":false},"safeMode":false,"privacy":{"hideFromSharing":false},"keys":{},"toolbars":{"galleries":null,"pictures":null,"viewer":null},"sidebar":{"widthRem":14.5,"order":[],"hidden":[],"collapsed":[],"folded":false},"startScreen":{"kind":"galleries"},"lastScreen":null,"directory":{"on":false},"updates":{"check":false,"lastChecked":null,"latest":null,"dismissed":null},"faceBlur":{"style":"blur"},"security":{}}"#
        );
    }

    /// One field of the wrong type (or an unknown name) loses only that field.
    #[test]
    fn prefs_fields_fall_back_one_by_one() {
        let d = tempfile::tempdir().unwrap();
        let lib = open(d.path(), None);
        std::fs::write(
            d.path().join("mezzotint/prefs.json"),
            r#"{"blur":true,"hideKey":"F9","viewer":{"order":5,"transition":[],"interval":2000,"loop":"no"},"extra":1}"#,
        )
        .unwrap();
        let p = Prefs::load(&lib);
        assert_eq!((p.blur, p.hide_key), (true, HideKey::F9), "the good fields are kept");
        assert_eq!(
            p.viewer,
            SlidePrefs {
                interval: 2000,
                ..SlidePrefs::default()
            }
        );
        std::fs::write(
            d.path().join("mezzotint/prefs.json"),
            r#"{"blur":"yes","hideKey":"F9","viewer":7}"#,
        )
        .unwrap();
        let p = Prefs::load(&lib);
        assert_eq!(
            (p.blur, p.hide_key, p.viewer),
            (false, HideKey::F9, SlidePrefs::default())
        );
        std::fs::write(d.path().join("mezzotint/prefs.json"), "[1]").unwrap();
        assert_eq!(Prefs::load(&lib), Prefs::default());
    }

    /// A newer version's fields inside `sidebar` and `toolbars` survive a save by this one.
    #[test]
    fn nested_unknown_keys_kept() {
        let d = tempfile::tempdir().unwrap();
        let lib = open(d.path(), None);
        std::fs::write(
            d.path().join("mezzotint/prefs.json"),
            r#"{"sidebar":{"widthRem":12,"future":1},"toolbars":{"galleries":[],"tray":["x"]}}"#,
        )
        .unwrap();
        let mut p = Prefs::load(&lib);
        p.sidebar.width_rem = 13.;
        p.save(&lib).unwrap();
        let v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(d.path().join("mezzotint/prefs.json")).unwrap()).unwrap();
        assert_eq!(v["sidebar"]["future"], 1);
        assert_eq!(v["sidebar"]["widthRem"], 13.0);
        assert_eq!(v["toolbars"]["tray"], serde_json::json!(["x"]));
    }

    #[test]
    fn customise_prefs_read_leniently() {
        use crate::customise::{StartScreen, Toolbars};
        let p: Prefs = serde_json::from_str(
            r#"{"startScreen":{"kind":"collection","id":"abc"},"lastScreen":{"kind":"smart","id":"x"},
                "sidebar":{"widthRem":"wide","hidden":["nav.trash"]},"toolbars":{"viewer":["viewer.star","future.id"]}}"#,
        )
        .unwrap();
        assert_eq!(p.start_screen, StartScreen::Collection { id: "abc".into() });
        assert_eq!(p.last_screen, Some(StartScreen::Smart { id: "x".into() }));
        assert_eq!(p.sidebar.hidden, ["nav.trash"], "a bad width costs only itself");
        assert!((p.sidebar.width_rem - 14.5).abs() < f32::EPSILON);
        assert_eq!(
            p.toolbars,
            Toolbars {
                viewer: Some(vec!["viewer.star".into(), "future.id".into()]),
                ..Toolbars::default()
            }
        );
        let odd: Prefs =
            serde_json::from_str(r#"{"startScreen":{"kind":"nowhere"},"lastScreen":7}"#).unwrap_or_default();
        assert_eq!(odd.start_screen, StartScreen::Galleries);
    }

    #[test]
    fn slide_prefs_read_their_names() {
        let p: Prefs = serde_json::from_str(
            r#"{"viewer":{"interval":1200,"transition":"kenburns","loop":false,"order":"shuffle"}}"#,
        )
        .unwrap();
        assert_eq!(
            p.viewer.snapped(),
            SlidePrefs {
                interval: 2000,
                transition: Transition::KenBurns,
                loop_on: false,
                order: Order::Shuffle,
                wrap: false,
                bars: Bars::Fade,
                ..SlidePrefs::default()
            }
        );
        let none: Prefs = serde_json::from_str(r#"{"blur":true}"#).unwrap();
        assert_eq!(none.viewer, SlidePrefs::default());
        let odd: Prefs = serde_json::from_str(r#"{"viewer":{"order":"zigzag","transition":"none"}}"#).unwrap();
        assert_eq!(
            (odd.viewer.order, odd.viewer.transition),
            (Order::Gallery, Transition::None)
        );
        // Prefs::load snaps
        let d = tempfile::tempdir().unwrap();
        let lib = open(d.path(), None);
        std::fs::write(d.path().join("mezzotint/prefs.json"), r#"{"viewer":{"interval":1200}}"#).unwrap();
        assert_eq!(Prefs::load(&lib).viewer.interval, 2000);
    }

    #[test]
    fn appearance_round_trip_plain_and_sealed() {
        for key in [None, Some(K1)] {
            let d = tempfile::tempdir().unwrap();
            let lib = open(d.path(), key);
            let prefs = Prefs {
                appearance: Look {
                    theme: ThemePref::Dark,
                    accent: Accent::Teal,
                    text_size: TextSize::Large,
                    density: Density::Compact,
                    thumb_size: ThumbSize::Large,
                    font: Some("DejaVu Sans".into()),
                    accent_custom: Some("#c0ffee".into()),
                    theme_id: Some("0a1b2c3d".into()),
                    layout: crate::grid_layout::Layout::Justified,
                    zoom: crate::look::Zoom::percent(120),
                    grid_animations: crate::moving::GridPlay::Always,
                    rotate_covers: true,
                    flat: true,
                },
                ..Prefs::default()
            };
            prefs.save(&lib).unwrap();
            assert_eq!(Prefs::load(&lib), prefs, "{key:?}");
            if key.is_none() {
                let raw: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(d.path().join("mezzotint/prefs.json")).unwrap()).unwrap();
                assert_eq!(
                    raw["appearance"],
                    serde_json::json!({"theme":"dark","accent":"teal","textSize":"large","density":"compact","thumbSize":"large","font":"DejaVu Sans","accentCustom":"#c0ffee","themeId":"0a1b2c3d","layout":"justified","zoom":1.2,"gridAnimations":"always","rotateCovers":true,"flat":true})
                );
            }
        }
    }

    /// The zoom reads leniently: missing, not a number or out of range is 100 %, and the rest of the look stays.
    #[test]
    fn zoom_reads_leniently() {
        let d = tempfile::tempdir().unwrap();
        let lib = open(d.path(), None);
        for (raw, want) in [
            ("1.5", 150),
            ("0.5", 50),
            ("2", 200),
            ("1.23", 120),
            ("2.5", 100),
            ("0.1", 100),
            ("-1", 100),
            ("\"big\"", 100),
            ("null", 100),
        ] {
            let text = format!(r#"{{"appearance":{{"theme":"dark","zoom":{raw}}}}}"#);
            std::fs::write(d.path().join("mezzotint/prefs.json"), text).unwrap();
            let p = Prefs::load(&lib);
            assert_eq!(p.appearance.zoom.get(), want, "{raw}");
            assert_eq!(p.appearance.theme, ThemePref::Dark, "{raw} cost the rest");
        }
        std::fs::write(d.path().join("mezzotint/prefs.json"), r#"{"appearance":{}}"#).unwrap();
        assert_eq!(Prefs::load(&lib).appearance.zoom.get(), 100);
    }

    /// A bad or unknown appearance value costs only itself, never the other settings.
    #[test]
    fn appearance_field_by_field() {
        let d = tempfile::tempdir().unwrap();
        let lib = open(d.path(), None);
        std::fs::write(
            d.path().join("mezzotint/prefs.json"),
            r#"{"blur":true,"appearance":{"theme":"dark","accent":7,"density":"roomy","font":12,"accentCustom":5,"other":["x"],"themeId":"abc"}}"#,
        )
        .unwrap();
        let p = Prefs::load(&lib);
        assert!(p.blur, "the other prefs are still read");
        assert_eq!(
            p.appearance,
            Look {
                theme: ThemePref::Dark,
                theme_id: Some("abc".into()),
                ..Look::default()
            }
        );
        assert_eq!(
            (p.appearance.accent, p.appearance.density),
            (Accent::Blue, Density::Comfortable)
        );
        std::fs::write(
            d.path().join("mezzotint/prefs.json"),
            r#"{"blur":true,"appearance":"dark"}"#,
        )
        .unwrap();
        let p = Prefs::load(&lib);
        assert_eq!((p.blur, p.appearance), (true, Look::default()));
    }

    /// Saving keeps what the download engine keeps in the same file.
    #[test]
    fn appearance_keeps_sites() {
        let d = tempfile::tempdir().unwrap();
        let lib = open(d.path(), None);
        std::fs::write(
            d.path().join("mezzotint/prefs.json"),
            r#"{"sites":{"example.com":{"slowUntil":5}}}"#,
        )
        .unwrap();
        let mut prefs = Prefs::load(&lib);
        prefs.appearance.accent = Accent::Purple;
        prefs.save(&lib).unwrap();
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(d.path().join("mezzotint/prefs.json")).unwrap()).unwrap();
        assert_eq!(raw["sites"], serde_json::json!({"example.com":{"slowUntil":5}}));
        assert_eq!(raw["appearance"]["accent"], "purple");
        assert_eq!(Prefs::load(&lib).appearance.accent, Accent::Purple);
    }

    /// Missing, out of the list or garbage: read leniently, and saving keeps the keys others put in the file.
    #[test]
    fn auto_lock_prefs_lenient() {
        let d = tempfile::tempdir().unwrap();
        let lib = open(d.path(), None);
        let file = d.path().join("mezzotint/prefs.json");
        assert_eq!(Prefs::load(&lib).auto_lock, AutoLock::default(), "missing: both off");
        std::fs::write(&file, r#"{"autoLock":{"idleMin":7}}"#).unwrap();
        assert_eq!(
            Prefs::load(&lib).auto_lock,
            AutoLock {
                idle_min: Some(5),
                on_sleep: false,
                on_screen_lock: false
            },
            "the nearest choice"
        );
        std::fs::write(&file, r#"{"autoLock":{"idleMin":1000,"onSleep":true}}"#).unwrap();
        assert_eq!(
            Prefs::load(&lib).auto_lock,
            AutoLock {
                idle_min: Some(60),
                on_sleep: true,
                on_screen_lock: false
            }
        );
        std::fs::write(&file, r#"{"autoLock":{"onScreenLock":true}}"#).unwrap();
        assert!(Prefs::load(&lib).auto_lock.on_screen_lock, "lock with the screen");
        std::fs::write(&file, r#"{"blur":true,"autoLock":{"idleMin":"soon","onSleep":true}}"#).unwrap();
        let p = Prefs::load(&lib);
        assert!(p.blur);
        assert_eq!(
            p.auto_lock,
            AutoLock {
                idle_min: None,
                on_sleep: true,
                on_screen_lock: false
            },
            "a bad field costs only itself"
        );
        std::fs::write(
            &file,
            r#"{"autoLock":"yes","sites":{"example.com":{"slowUntil":5}},"appearance":{"theme":"dark"},"galleryPattern":"/g/{id}"}"#,
        )
        .unwrap();
        let mut p = Prefs::load(&lib);
        assert_eq!(p.auto_lock, AutoLock::default(), "garbage: the default");
        p.auto_lock.idle_min = Some(15);
        p.save(&lib).unwrap();
        let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(raw["sites"], serde_json::json!({"example.com":{"slowUntil":5}}));
        assert_eq!(raw["appearance"]["theme"], "dark");
        assert_eq!(raw["galleryPattern"], "/g/{id}");
        assert_eq!(
            raw["autoLock"],
            serde_json::json!({"idleMin":15,"onSleep":false,"onScreenLock":false})
        );
        assert_eq!(Prefs::load(&lib).auto_lock.idle_min, Some(15));
    }

    /// `welcomed` and `lastVersion`: missing gives the defaults, a wrong type keeps the default and the rest still
    /// read, and both round-trip, plain and sealed.
    #[test]
    fn prefs_new_fields_lenient() {
        for key in [None, Some(K1)] {
            let d = tempfile::tempdir().unwrap();
            let lib = open(d.path(), key);
            let k = key.map(|k| Key::parse(k).unwrap());
            let file = d.path().join("mezzotint/prefs.json");
            let put = |raw: &str| write_stored(&file, raw.as_bytes(), k.as_ref()).unwrap();
            put(r#"{"blur":true}"#);
            let p = Prefs::load(&lib);
            assert_eq!((p.blur, p.welcomed, p.last_version), (true, false, None), "{key:?}");
            put(r#"{"blur":true,"welcomed":"yes","lastVersion":500}"#);
            let p = Prefs::load(&lib);
            assert_eq!((p.blur, p.welcomed, p.last_version), (true, false, None), "{key:?}");
            put(r#"{"welcomed":true,"lastVersion":"0.4.0","hideKey":7}"#);
            let p = Prefs::load(&lib);
            assert_eq!(
                (p.welcomed, p.last_version.as_deref(), p.hide_key),
                (true, Some("0.4.0"), HideKey::Backquote),
                "{key:?}"
            );
            p.save(&lib).unwrap();
            assert_eq!(Prefs::load(&lib), p);
            let raw = std::fs::read(&file).unwrap();
            assert_eq!(mezzotint_core::sealed::is_sealed(&raw), key.is_some(), "{key:?}");
        }
    }

    /// `security.recoveryCheck` (M46): missing or not an object is none, a bad field keeps its default, it
    /// round-trips, and a newer version's keys beside it are kept on save.
    #[test]
    fn prefs_recovery_check_lenient() {
        use super::RecoveryCheck;
        let d = tempfile::tempdir().unwrap();
        let lib = open(d.path(), Some(K1));
        let k = Key::parse(K1).unwrap();
        let file = d.path().join("mezzotint/prefs.json");
        let put = |raw: &str| write_stored(&file, raw.as_bytes(), Some(&k)).unwrap();
        put(r#"{"blur":true}"#);
        assert_eq!(Prefs::load(&lib).security.recovery_check, None);
        put(r#"{"security":{"recoveryCheck":5}}"#);
        assert_eq!(Prefs::load(&lib).security.recovery_check, None);
        put(r#"{"security":{"recoveryCheck":{"dueMs":"soon","doneMs":7}}}"#);
        assert_eq!(
            Prefs::load(&lib).security.recovery_check,
            Some(RecoveryCheck {
                due_ms: None,
                done_ms: Some(7)
            })
        );
        put(r#"{"security":{"recoveryCheck":{"dueMs":9},"later":true}}"#);
        let p = Prefs::load(&lib);
        assert_eq!(
            p.security.recovery_check,
            Some(RecoveryCheck {
                due_ms: Some(9),
                done_ms: None
            })
        );
        p.save(&lib).unwrap();
        assert_eq!(Prefs::load(&lib), p);
        let raw: serde_json::Value =
            serde_json::from_slice(&mezzotint_core::stored::read_stored(&file, Some(&k)).unwrap()).unwrap();
        assert_eq!(raw["security"]["later"], true, "a newer version's key is kept");
        assert_eq!(raw["security"]["recoveryCheck"]["dueMs"], 9);
    }
}
