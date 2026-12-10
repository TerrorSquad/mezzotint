//! The download engine's settings: fixed values, `DownloadSettings::default()`. What Settings › Downloads offers
//! (the speed limit, the hours, requests a minute, the smallest picture) is Mezzotint's own `prefs.json`
//! (`own_prefs.rs`). Tests may lay other values over the defaults (`read_settings`, `test-pace` only).

use crate::key::Key;
use crate::paths::{Library, LibraryError};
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

/// A site's pace: a site definition's hints, and Mezzotint's own slow-down in `auto`.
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
    /// Favourites folders' word lists: a found gallery whose title has a skip word, or none of the only words,
    /// starts unticked.
    pub skip_words: Vec<String>,
    pub only_words: Vec<String>,
}

impl Default for DownloadSettings {
    fn default() -> Self {
        DownloadSettings {
            page_delay_ms: 1000,
            image_delay_ms: 100,
            galleries_at_once: 3,
            galleries_per_site: 1,
            min_free_mb: 1024,
            convert_to_webp: false,
            strip_exif: false,
            auto_retry: AutoRetry::default(),
            sites: BTreeMap::new(),
            skip_similar: 0,
            confirm_pictures: 500,
            confirm_mb: 1024,
            max_video_mb: 2048,
            auto_slow_down: false,
            skip_words: Vec::new(),
            only_words: Vec::new(),
        }
    }
}

/// A non-negative number (JSON `5` or `5.5`, rounded down); anything else is `None`.
fn num(v: Option<&Value>) -> Option<u64> {
    let v = v?;
    v.as_u64().or_else(|| {
        let f = v.as_f64()?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        (0.0..1e15).contains(&f).then_some(f as u64)
    })
}

/// The engine's settings: the defaults. A test build (`test-pace`, which only dev-dependencies turn on) lays the
/// data folder's `TEST_FILE` over them, so a test can run the engine without its gaps or with a threshold lowered;
/// a shipped build reads no file here.
#[allow(clippy::unnecessary_wraps, unused_variables)] // a shipped build reads nothing, so it never fails
pub fn read_settings(lib: &Library, key: Option<&Key>) -> Result<DownloadSettings, LibraryError> {
    #[cfg(feature = "test-pace")]
    return knob::read(lib, key);
    #[cfg(not(feature = "test-pace"))]
    Ok(DownloadSettings::default())
}

/// The test file's name, in the data folder.
#[cfg(feature = "test-pace")]
pub const TEST_FILE: &str = "test-downloads.json";

/// The tests' overlay: each field read on its own, a missing or ill-typed value the default.
#[cfg(feature = "test-pace")]
mod knob {
    use super::{
        AutoPace, AutoRetry, DownloadSettings, Key, Library, LibraryError, RetryMode, SitePace, TEST_FILE, num,
    };
    use crate::stored::read_stored_json;
    use serde_json::Value;

    fn small(v: Option<&Value>) -> Option<u32> {
        num(v).and_then(|n| u32::try_from(n).ok())
    }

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

    pub(super) fn read(lib: &Library, key: Option<&Key>) -> Result<DownloadSettings, LibraryError> {
        let raw = read_stored_json(&lib.data_dir.join(TEST_FILE), key, Value::Null)?;
        let d = DownloadSettings::default();
        let get = |name: &str| raw.get(name);
        let count = |name: &str, default: u64| num(get(name)).unwrap_or(default);
        let flag = |name: &str| get(name).and_then(Value::as_bool).unwrap_or(false);
        let to_usize = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
        Ok(DownloadSettings {
            page_delay_ms: count("pageDelayMs", d.page_delay_ms),
            image_delay_ms: count("imageDelayMs", d.image_delay_ms),
            galleries_at_once: to_usize(count("galleriesAtOnce", d.galleries_at_once as u64)),
            galleries_per_site: to_usize(count("galleriesPerSite", d.galleries_per_site as u64)),
            min_free_mb: count("minFreeMB", d.min_free_mb),
            convert_to_webp: get("convertTo").and_then(Value::as_str) == Some("webp"),
            strip_exif: flag("stripExif"),
            auto_retry: auto_retry(get("autoRetry")),
            sites: match get("sites") {
                Some(Value::Object(m)) => m
                    .iter()
                    .filter(|(_, v)| v.is_object())
                    .map(|(k, v)| (k.clone(), site_pace(v)))
                    .collect(),
                _ => d.sites,
            },
            skip_similar: small(get("skipSimilar")).unwrap_or(d.skip_similar),
            confirm_pictures: count("confirmPictures", d.confirm_pictures),
            confirm_mb: count("confirmMB", d.confirm_mb),
            max_video_mb: count("maxVideoMB", d.max_video_mb),
            auto_slow_down: flag("autoSlowDown"),
            skip_words: words(get("skipWords")),
            only_words: words(get("onlyWords")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{AutoPace, DownloadSettings, RetryMode, SitePace, TEST_FILE, read_settings};
    use crate::paths::Library;
    use crate::stored::write_stored;

    fn read(dir: &std::path::Path, json: Option<&str>) -> DownloadSettings {
        std::fs::create_dir_all(dir.join("images")).unwrap();
        if let Some(j) = json {
            write_stored(&dir.join(TEST_FILE), j.as_bytes(), None).unwrap();
        }
        read_settings(
            &Library::locate_unlocked(dir.to_path_buf(), &|_: &str| None).unwrap(),
            None,
        )
        .unwrap()
    }

    #[test]
    fn settings_defaults() {
        let d = tempfile::tempdir().unwrap();
        let s = read(d.path(), None);
        assert_eq!(s, DownloadSettings::default());
        assert_eq!((s.page_delay_ms, s.image_delay_ms, s.min_free_mb), (1000, 100, 1024));
        assert_eq!((s.galleries_at_once, s.galleries_per_site, s.skip_similar), (3, 1, 0));
        assert_eq!((s.confirm_pictures, s.confirm_mb, s.max_video_mb), (500, 1024, 2048));
        assert!(!s.convert_to_webp && !s.strip_exif && !s.auto_slow_down && s.sites.is_empty());
        assert_eq!(s.auto_retry, super::AutoRetry::default());
    }

    #[test]
    fn test_file_lays_over_defaults() {
        let d = tempfile::tempdir().unwrap();
        let s = read(
            d.path(),
            Some(
                r#"{"pageDelayMs":0,"convertTo":"webp","autoRetry":{"mode":"always","from":22},
                "sites":{"a.com":{"pageDelayMs":3000,"auto":{"imageConcurrency":1}}},"skipWords":["a",3,""]}"#,
            ),
        );
        assert_eq!((s.page_delay_ms, s.image_delay_ms), (0, 100));
        assert!(s.convert_to_webp);
        assert_eq!(
            (s.auto_retry.mode, s.auto_retry.from, s.auto_retry.to),
            (RetryMode::Always, 22, 6)
        );
        assert_eq!(
            s.sites["a.com"],
            SitePace {
                page_delay_ms: Some(3000),
                auto: Some(AutoPace {
                    image_concurrency: Some(1),
                    ..AutoPace::default()
                }),
                ..SitePace::default()
            }
        );
        assert_eq!(s.skip_words, ["a"]);
    }
}
