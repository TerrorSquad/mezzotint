//! **New pictures** (M47 D2): the pictures not opened in the viewer yet whose file time is in the last 30 days, a
//! fixed search (`QUERY`) run through the one evaluator (`OpenLibrary::pictures_matching`, so what is out of sight is
//! never new). The sidebar row's count is read off the UI thread (`NewCount`), memory only, let go with the library.

use gpui_kit::{AppContext as _, AsyncApp, Context, EventEmitter, WeakEntity};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::query::{self, Query};
use mezzotint_core::query_sql::PictureScope;
use std::sync::{Arc, LazyLock};

/// What New pictures lists: not opened yet, with a file time in the last 30 days. Fixed: an existing library's years
/// of never-opened pictures don't flood it on day one, and no baseline is stored.
pub const QUERY: &str = "unseen added:30d";

static PARSED: LazyLock<Query> = LazyLock::new(|| query::parse(QUERY).expect("QUERY parses (query_parses)"));

/// `QUERY`, parsed once.
///
/// # Panics
/// Never: `query_parses` holds that the fixed text parses.
#[must_use]
pub fn query() -> Query {
    PARSED.clone()
}

/// The count read again landed: the app grows the row with a count above 0.
pub struct Counted(pub usize);

/// How many pictures New pictures lists now, for the sidebar's badge. `None` until the first count lands, and after
/// one that failed.
pub struct NewCount {
    lib: Arc<OpenLibrary>,
    pub count: Option<usize>,
    /// The newest refresh: an older count landing after it is dropped.
    generation: u64,
}

impl EventEmitter<Counted> for NewCount {}

impl NewCount {
    #[must_use]
    pub fn new(lib: Arc<OpenLibrary>) -> Self {
        NewCount {
            lib,
            count: None,
            generation: 0,
        }
    }

    /// Counts again off the UI thread (an edit, what was seen written, a download, a narrower or wider view); the
    /// newest count wins. Only those events count again: a picture whose file passes 30 days old meanwhile stays in
    /// the count until the next one.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let (lib, generation) = (self.lib.clone(), self.generation);
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let counted = cx
                .background_spawn(async move {
                    lib.pictures_matching(&PictureScope::Library, &query(), &jiff::ZonedDateTime::now())
                        .map(|v| v.len())
                })
                .await;
            let _ = this.update(cx, |c, cx| {
                if c.generation != generation {
                    return;
                }
                c.count = counted.ok();
                if let Some(n) = c.count {
                    cx.emit(Counted(n));
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{QUERY, query};
    use mezzotint_core::query::{Term, parse};

    #[test]
    fn query_parses() {
        let q = parse(QUERY).expect("New pictures' query parses");
        assert_eq!(q.to_string(), QUERY, "and reads back as written");
        let terms: Vec<&Term> = q.clauses.iter().map(|c| &c.term).collect();
        assert!(terms.contains(&&Term::Unseen) && terms.contains(&&Term::AddedWithin(30)));
        assert_eq!(query(), q);
    }
}
