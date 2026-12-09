//! The download settings in `settings.json`, read-only (the reference's `Settings`, `settingDefaults`, `setting()`
//! and `autoRetry()`). Each field is read on its own: a missing or ill-typed value is the default, and a saved
//! number is never clamped.

use crate::key::Key;
use crate::paths::{Library, LibraryError};
use crate::stored::read_stored_json;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetryMode {
    Off,
    Night,
    Always,
}

/// Retrying unfinished downloads by themselves (`autoRetry`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutoRetry {
    pub mode: RetryMode,
    pub from: u32,
    pub to: u32,
    pub every_min: u32,
    pub max_tries: u32,
}

impl Default for AutoRetry {
    fn default() -> Self {
        AutoRetry {
            mode: RetryMode::Night,
            from: 1,
            to: 6,
            every_min: 60,
            max_tries: 10,
        }
    }
}

/// What Mezzotint slowed a site down to by itself, over the pace you set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoPace {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_delay_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_delay_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_concurrency: Option<usize>,
}

impl AutoPace {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == AutoPace::default()
    }

    /// Field by field, so one bad value loses only itself.
    pub(crate) fn lenient(v: &Value) -> AutoPace {
        AutoPace {
            page_delay_ms: num(v.get("pageDelayMs")),
            image_delay_ms: num(v.get("imageDelayMs")),
            image_concurrency: num(v.get("imageConcurrency")).and_then(|n| usize::try_from(n).ok()),
        }
    }
}

/// A site's own pace (`SitePace`): yours, and the reference's slow-down in `auto`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SitePace {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_delay_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_delay_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_concurrency: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto: Option<AutoPace>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadSettings {
    pub page_delay_ms: u64,
    pub image_delay_ms: u64,
    pub galleries_at_once: usize,
    pub galleries_per_site: usize,
    pub min_free_mb: u64,
    pub convert_to_webp: bool,
    pub strip_exif: bool,
    pub auto_retry: AutoRetry,
    pub sites: BTreeMap<String, SitePace>,
    pub skip_similar: u32,
    pub confirm_pictures: u64,
    pub confirm_mb: u64,
    pub max_video_mb: u64,
    pub auto_slow_down: bool,
    /// Favourites folders' word lists (`skipWords`, `onlyWords`): a found gallery whose title has a skip word, or
    /// none of the only words, starts unticked.
    pub skip_words: Vec<String>,
    pub only_words: Vec<String>,
}

/// A non-negative number (JSON `5` or `5.5`; a hand-edited fraction is kept as far as it goes, rounded down);
/// anything else is `None`.
fn num(v: Option<&Value>) -> Option<u64> {
    let v = v?;
    v.as_u64().or_else(|| {
        let f = v.as_f64()?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (0.0..1e15).contains(&f).then_some(f as u64)
    })
}

fn small(v: Option<&Value>) -> Option<u32> {
    num(v).and_then(|n| u32::try_from(n).ok())
}

fn env_num(env: &impl Fn(&str) -> Option<String>, name: &str, default: u64) -> u64 {
    env(name).and_then(|s| s.trim().parse().ok()).unwrap_or(default)
}

/// A list of words: anything but a list is empty, and entries that aren't strings (or are blank, which would match
/// every title) are dropped.
fn words(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map_or_default(|a| {
        a.iter()
            .filter_map(Value::as_str)
            .filter(|w| !w.trim().is_empty())
            .map(str::to_string)
            .collect()
    })
}

fn site_pace(v: &Value) -> SitePace {
    SitePace {
        page_delay_ms: num(v.get("pageDelayMs")),
        image_delay_ms: num(v.get("imageDelayMs")),
        image_concurrency: num(v.get("imageConcurrency")).and_then(|n| usize::try_from(n).ok()),
        auto: v.get("auto").filter(|a| a.is_object()).map(AutoPace::lenient),
    }
}

fn auto_retry(v: Option<&Value>) -> AutoRetry {
    let d = AutoRetry::default();
    let Some(v) = v else { return d };
    AutoRetry {
        mode: match v.get("mode").and_then(Value::as_str) {
            Some("off") => RetryMode::Off,
            Some("night") => RetryMode::Night,
            Some("always") => RetryMode::Always,
            _ => d.mode,
        },
        from: small(v.get("from")).unwrap_or(d.from),
        to: small(v.get("to")).unwrap_or(d.to),
        every_min: small(v.get("everyMin")).unwrap_or(d.every_min),
        max_tries: small(v.get("maxTries")).unwrap_or(d.max_tries),
    }
}

/// `settings.json` as the downloads use it. Missing or bad JSON gives the defaults (the environment variables
/// `MEZZOTINT_PAGE_DELAY_MS`, `MEZZOTINT_IMAGE_DELAY_MS` and `MEZZOTINT_MIN_FREE_MB` set three of them); a sealed file that
/// won't open is an error.
pub fn read_settings(
    lib: &Library,
    key: Option<&Key>,
    env: &impl Fn(&str) -> Option<String>,
) -> Result<DownloadSettings, LibraryError> {
    let raw = read_stored_json(&lib.data_dir.join("settings.json"), key, Value::Null)?;
    let get = |name: &str| raw.get(name);
    let count = |name: &str, default: u64| num(get(name)).unwrap_or(default);
    let flag = |name: &str| get(name).and_then(Value::as_bool).unwrap_or(false);
    let sites = match get("sites") {
        Some(Value::Object(m)) => m
            .iter()
            .filter(|(_, v)| v.is_object())
            .map(|(k, v)| (k.clone(), site_pace(v)))
            .collect(),
        _ => BTreeMap::new(),
    };
    let to_usize = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    Ok(DownloadSettings {
        page_delay_ms: count("pageDelayMs", env_num(env, "MEZZOTINT_PAGE_DELAY_MS", 1000)),
        image_delay_ms: count("imageDelayMs", env_num(env, "MEZZOTINT_IMAGE_DELAY_MS", 100)),
        galleries_at_once: to_usize(count("galleriesAtOnce", 3)),
        galleries_per_site: to_usize(count("galleriesPerSite", 1)),
        min_free_mb: count("minFreeMB", env_num(env, "MEZZOTINT_MIN_FREE_MB", 1024)),
        // 'avif' is from before AVIF was dropped: the reference saves WebP for both
        convert_to_webp: matches!(get("convertTo").and_then(Value::as_str), Some("webp" | "avif")),
        strip_exif: flag("stripExif"),
        auto_retry: auto_retry(get("autoRetry")),
        sites,
        skip_similar: small(get("skipSimilar")).unwrap_or(0),
        confirm_pictures: count("confirmPictures", 500),
        confirm_mb: count("confirmMB", 1024),
        max_video_mb: count("maxVideoMB", 2048),
        auto_slow_down: flag("autoSlowDown"),
        skip_words: words(get("skipWords")),
        only_words: words(get("onlyWords")),
    })
}

#[cfg(test)]
mod tests {
    use super::{AutoPace, DownloadSettings, RetryMode, SitePace, read_settings};
    use crate::key::Key;
    use crate::paths::Library;
    use crate::stored::write_stored;
    use serde_json::json;

    const K1: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    const K2: &str = "/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+/+8=";

    fn lib(dir: &std::path::Path, key: Option<&Key>) -> Library {
        std::fs::create_dir_all(dir.join("images")).unwrap();
        Library::locate_unlocked(dir.to_path_buf(), &|_: &str| None, key).unwrap()
    }

    fn read(dir: &std::path::Path, json: Option<&str>, key: Option<&Key>, env: &[(&str, &str)]) -> DownloadSettings {
        if let Some(j) = json {
            write_stored(&dir.join("settings.json"), j.as_bytes(), key).unwrap();
        }
        let env = |n: &str| env.iter().find(|(k, _)| *k == n).map(|(_, v)| (*v).to_string());
        read_settings(&lib(dir, key), key, &env).unwrap()
    }

    const FULL: &str = r#"{"pageDelayMs":2000,"imageDelayMs":250,"galleriesAtOnce":5,"galleriesPerSite":2,
        "minFreeMB":300,"convertTo":"webp","stripExif":true,
        "autoRetry":{"mode":"always","from":22,"to":3,"everyMin":15,"maxTries":4},
        "sites":{"a.com":{"pageDelayMs":3000,"imageConcurrency":2,"auto":{"imageDelayMs":900,"imageConcurrency":1}}},
        "skipSimilar":6,"confirmPictures":10,"confirmMB":20,"maxVideoMB":30,"autoSlowDown":true}"#;

    #[test]
    fn settings_read_reference_names() {
        let k = Key::parse(K1).unwrap();
        for key in [None, Some(&k)] {
            let d = tempfile::tempdir().unwrap();
            let s = read(d.path(), Some(FULL), key, &[]);
            assert_eq!((s.page_delay_ms, s.image_delay_ms), (2000, 250));
            assert_eq!((s.galleries_at_once, s.galleries_per_site, s.min_free_mb), (5, 2, 300));
            assert!(s.convert_to_webp && s.strip_exif && s.auto_slow_down);
            assert_eq!(
                (s.auto_retry.mode, s.auto_retry.from, s.auto_retry.to),
                (RetryMode::Always, 22, 3)
            );
            assert_eq!((s.auto_retry.every_min, s.auto_retry.max_tries), (15, 4));
            assert_eq!(
                (s.skip_similar, s.confirm_pictures, s.confirm_mb, s.max_video_mb),
                (6, 10, 20, 30)
            );
            assert_eq!(
                s.sites["a.com"],
                SitePace {
                    page_delay_ms: Some(3000),
                    image_delay_ms: None,
                    image_concurrency: Some(2),
                    auto: Some(AutoPace {
                        page_delay_ms: None,
                        image_delay_ms: Some(900),
                        image_concurrency: Some(1)
                    }),
                }
            );
        }
    }

    #[test]
    fn settings_defaults_and_env() {
        let d = tempfile::tempdir().unwrap();
        let s = read(d.path(), None, None, &[]);
        assert_eq!((s.page_delay_ms, s.image_delay_ms, s.min_free_mb), (1000, 100, 1024));
        assert_eq!((s.galleries_at_once, s.galleries_per_site, s.skip_similar), (3, 1, 0));
        assert_eq!((s.confirm_pictures, s.confirm_mb, s.max_video_mb), (500, 1024, 2048));
        assert!(!s.convert_to_webp && !s.strip_exif && !s.auto_slow_down && s.sites.is_empty());
        assert_eq!(s.auto_retry, super::AutoRetry::default());

        let s = read(
            d.path(),
            None,
            None,
            &[("MEZZOTINT_PAGE_DELAY_MS", "5"), ("MEZZOTINT_MIN_FREE_MB", "7")],
        );
        assert_eq!((s.page_delay_ms, s.image_delay_ms, s.min_free_mb), (5, 100, 7));

        // wrong types are the defaults, a saved value beats the environment, nothing is clamped
        let bad = r#"{"pageDelayMs":"slow","imageDelayMs":5,"galleriesAtOnce":99,"convertTo":"png","stripExif":"yes",
            "autoRetry":{"mode":7,"from":"x","everyMin":5},"sites":[1],"skipSimilar":-1}"#;
        let s = read(
            d.path(),
            Some(bad),
            None,
            &[("MEZZOTINT_PAGE_DELAY_MS", "5"), ("MEZZOTINT_IMAGE_DELAY_MS", "9")],
        );
        assert_eq!((s.page_delay_ms, s.image_delay_ms, s.galleries_at_once), (5, 5, 99));
        assert!(!s.convert_to_webp && !s.strip_exif && s.sites.is_empty() && s.skip_similar == 0);
        assert_eq!(
            (s.auto_retry.mode, s.auto_retry.from, s.auto_retry.every_min),
            (RetryMode::Night, 1, 5)
        );

        let s = read(d.path(), Some(r#"{"convertTo":"avif"}"#), None, &[]);
        assert!(s.convert_to_webp, "avif means WebP");
        let s = read(d.path(), Some(r#"{"pageDelayMs":1500.7,"minFreeMB":-3}"#), None, &[]);
        assert_eq!(
            (s.page_delay_ms, s.min_free_mb),
            (1500, 1024),
            "a fraction rounds down, a negative is the default"
        );
        let s = read(d.path(), Some("{nope"), None, &[]);
        assert_eq!(s.page_delay_ms, 1000, "bad JSON is the defaults");
    }

    #[test]
    fn settings_words_lenient() {
        let d = tempfile::tempdir().unwrap();
        let s = read(
            d.path(),
            Some(r#"{"skipWords":["a",3,null,"b c","","  "],"onlyWords":"beach"}"#),
            None,
            &[],
        );
        assert_eq!(s.skip_words, ["a", "b c"]);
        assert!(s.only_words.is_empty(), "a string in place of the list is empty");
        let s = read(d.path(), Some(r#"{"onlyWords":["x"]}"#), None, &[]);
        assert_eq!(s.skip_words.len(), 0);
        assert_eq!(s.only_words, ["x"]);
    }

    #[test]
    fn settings_sealed_wrong_key_is_error() {
        let d = tempfile::tempdir().unwrap();
        let (k1, k2) = (Key::parse(K1).unwrap(), Key::parse(K2).unwrap());
        write_stored(&d.path().join("settings.json"), FULL.as_bytes(), Some(&k1)).unwrap();
        let l = lib(d.path(), Some(&k1));
        assert!(read_settings(&l, Some(&k2), &|_: &str| None).is_err());
        assert!(read_settings(&l, None, &|_: &str| None).is_err());
        assert_eq!(serde_json::to_string(&json!(AutoPace::default())).unwrap(), "{}");
    }
}
