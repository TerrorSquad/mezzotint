//! What the open library shows the window now (ADR 0019): hidden galleries left out unless revealed, and in safe
//! mode only the galleries marked safe. The marks are a gallery's `hide` and `safe` in `labels.json` (`labels.rs`,
//! changed only through `Edit::Hide` and `Edit::Safe`); `Shown` is memory only, set by the window, and every open
//! starts at the usual view. Every listing the window reads applies it through one SQL fragment (`index::sight`);
//! the engine's lookups never do, so a download into a hidden gallery and the dedupe against it work as before.

use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shown {
    /// Hidden galleries shown too, for this session.
    pub reveal: bool,
    /// Only galleries marked safe, never a hidden one, whatever `reveal` says.
    pub safe_only: bool,
}

/// A gallery's marks in `labels.json`. `star` is no sight mark: it never hides or shows a gallery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Marks {
    pub hide: bool,
    pub safe: bool,
    pub star: bool,
}

impl OpenLibrary {
    #[must_use]
    pub fn shown(&self) -> Shown {
        *self.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The window sets it; every open starts at `Shown::default()` (hidden hidden, safe mode off).
    pub fn set_shown(&self, s: Shown) {
        *self.shown.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = s;
        self.sight_generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Moves with every `set_shown` and every read of the marks: a listing begun before and landing after is stale,
    /// and the window lists again rather than draw it.
    #[must_use]
    pub fn sight_generation(&self) -> u64 {
        self.sight_generation.load(Ordering::SeqCst)
    }

    /// The marks couldn't be read (a damaged or unopenable `labels.json`): every listing is empty but under a
    /// reveal, until they read again. The window says so.
    #[must_use]
    pub fn marks_unknown(&self) -> bool {
        self.marks_unknown.load(Ordering::SeqCst)
    }

    /// What the listings apply: the window's `Shown`, except that with the marks unknown and no reveal nothing
    /// lists. That is safe-only over a cache whose safe marks `clear_labels` took off, so the one fragment says
    /// it (no fourth SQL text).
    pub(crate) fn view(&self) -> Shown {
        let s = self.shown();
        if self.marks_unknown() && !s.reveal {
            Shown {
                reveal: false,
                safe_only: true,
            }
        } else {
            s
        }
    }

    /// What a plugin may see (ADR 0023): never a hidden gallery, whatever the window reveals; in Safe mode only the
    /// galleries marked safe; with the marks unknown only those too (fail closed).
    pub(crate) fn plugin_view(&self) -> Shown {
        Shown {
            reveal: false,
            safe_only: self.shown().safe_only || self.marks_unknown(),
        }
    }

    /// The galleries a plugin may list, newest first, those `q` matches when given: `plugin_view`, never a reveal.
    pub fn plugin_galleries(
        &self,
        q: Option<&crate::query::Query>,
        now: &jiff::ZonedDateTime,
    ) -> Result<Vec<crate::gallery::GallerySummary>, LibraryError> {
        let view = self.plugin_view();
        let index = self.index();
        let mut all = index.galleries(view)?;
        if let Some(q) = q {
            let keep = index.galleries_where(view, &crate::query_sql::galleries_sql(q, now))?;
            all.retain(|g| keep.contains(&g.name));
        }
        Ok(all)
    }

    /// A gallery's pictures for a plugin, in gallery order, hidden pictures left out; a gallery outside
    /// `plugin_view` is `OutOfSight`.
    pub fn plugin_pictures(&self, name: &str) -> Result<Vec<crate::gallery::Picture>, LibraryError> {
        if !crate::gallery::gallery_name(name) {
            return Err(LibraryError::BadName("gallery".into()));
        }
        let index = self.index();
        if !index.in_sight(self.plugin_view(), name)? {
            return Err(LibraryError::OutOfSight);
        }
        let mut pictures = index.pictures(name)?;
        pictures.retain(|p| !p.hidden);
        Ok(pictures)
    }

    /// Whether a plugin may be handed gallery `name` (a picture action on a selection made during a reveal is
    /// refused for one that isn't).
    pub fn plugin_in_sight(&self, name: &str) -> Result<bool, LibraryError> {
        self.index().in_sight(self.plugin_view(), name)
    }

    /// Folder names hidden from the window now (for labels on rows the engine owns: Downloads, Watching), among the
    /// galleries the index knows and the names `labels.json` marks. In safe mode a gallery neither knows yet (one a
    /// download is still making) isn't listed: ask `in_sight`.
    pub fn out_of_sight(&self) -> Result<HashSet<String>, LibraryError> {
        self.index().out_of_sight(self.view())
    }

    /// Whether the window may show gallery `name` now (any name: live, in the Trash or not made yet).
    pub fn in_sight(&self, name: &str) -> Result<bool, LibraryError> {
        self.index().in_sight(self.view(), name)
    }

    /// Each marked gallery's marks, by folder name (the window's eye-off mark and star, and which half of Hide or Unhide
    /// and Star or Unstar its menus show).
    pub fn gallery_marks(&self) -> Result<HashMap<String, Marks>, LibraryError> {
        Ok(self
            .gallery_entries()?
            .into_iter()
            .map(|(name, (_, _, m))| (name, m))
            .filter(|(_, m)| *m != Marks::default())
            .collect())
    }
}
