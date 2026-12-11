//! Find's pure helpers, shared by the Find screen (`find_screen.rs`) and the arrivals panel: how a read is going in
//! a line, a skip word's reason in plain words, what Download says once the engine answered, and the poll's period.

use crate::listing::plural;
use crate::look::Metrics;
use gpui_kit::Pixels;
use mezzotint_core::download::favourites::read::CHECK_ADVICE;
use mezzotint_core::download::favourites::{FavouritesRead, FoundGallery, Known};
use mezzotint_core::download::queue::Added;
use std::borrow::Cow;

/// How often a running read's view is taken (the M5 ruling's 500 ms).
pub const POLL: std::time::Duration = std::time::Duration::from_millis(500);

/// How the read is going, in a line: pages read, photos seen, galleries found.
#[must_use]
pub fn status_line(r: &FavouritesRead) -> String {
    let organizer = r.what == "organizer";
    let noun = if organizer { "organizer" } else { "folder" };
    if r.pages == 0 && r.photos == 0 && !r.finished {
        return format!("Reading the {noun}…");
    }
    let pages = plural(r.pages as usize, &format!("{noun} page"), &format!("{noun} pages"));
    if r.photos == 0 {
        return format!("Reading the {noun}: {pages} so far");
    }
    let of = if r.holds == Some(mezzotint_core::ports::favourites::Holds::Galleries) {
        if organizer {
            plural(r.photos, "gallery", "galleries")
        } else {
            plural(r.photos, "favourite gallery", "favourite galleries")
        }
    } else {
        plural(r.photos, "favourite photo", "favourite photos")
    };
    let photos = format!("{} of {of}", r.done);
    if !r.finished {
        return format!("Read {photos} ({pages} this time)");
    }
    let stopped = r.cancelled || r.error.is_some();
    let read = match (stopped, r.done == r.photos, r.photos) {
        (true, ..) => format!("Stopped at {photos}"),
        (false, true, 1) => format!("Read {of}"),
        (false, true, _) => format!("Read all {of}"),
        (false, false, _) => format!("Read {photos}"),
    };
    // galleries counted already are the result: naming them twice ("3 galleries: 3 galleries") says nothing
    if r.holds == Some(mezzotint_core::ports::favourites::Holds::Galleries) {
        read
    } else {
        format!("{read}: {}", plural(r.galleries.len(), "gallery", "galleries"))
    }
}

/// A gallery row's fixed height, so the virtual list stays O(visible): the density's padding, the title (Body) and
/// its address (Meta).
#[must_use]
pub fn row_height(m: &Metrics, rem: Pixels) -> f32 {
    let r = f32::from(rem);
    (2. * f32::from(m.row_pad_y) + r * 1.5 + r * 0.875 * 1.5).ceil()
}

/// The row's badge: where the gallery already is, or why it started unticked. The engine's terse "Has “word”" (a
/// skip word in its title) says what the word is: one of your own skip words, never the gallery's name.
#[must_use]
pub fn badge(g: &FoundGallery) -> Option<Cow<'_, str>> {
    match g.known {
        Some(Known::Library) => Some("In your library".into()),
        Some(Known::List) => Some("On the download list".into()),
        None => g.skipped.as_deref().map(skip_badge),
    }
}

/// A word list's reason in plain words: "Has “party”" becomes "Title has your skip word “party”".
#[must_use]
pub fn skip_badge(why: &str) -> Cow<'_, str> {
    match why.strip_prefix("Has ") {
        Some(word) => format!("Title has your skip word {word}").into(),
        None => why.into(),
    }
}

/// What a Find's Download says once the engine answered: how many were queued (or that all were listed already),
/// and what it refused, one line each.
#[must_use]
pub fn queued(added: Vec<Added>) -> (String, Option<String>) {
    let queued = added.iter().filter(|a| a.as_ref().is_ok_and(|a| !a.existed)).count();
    let notice = if queued > 0 {
        format!("Queued {}", plural(queued, "gallery", "galleries"))
    } else {
        "Already on the download list".to_string()
    };
    // every address refused: the problems say so, and nothing is "already" listed
    let all_refused = added.iter().all(Result::is_err);
    let refused: Vec<String> = added.into_iter().filter_map(Result::err).collect();
    let problems = (!refused.is_empty()).then(|| refused.join("\n"));
    (if all_refused { String::new() } else { notice }, problems)
}

/// "Download N galleries", or "Stop reading and download N galleries" while the read runs.
#[must_use]
pub fn download_label(ticked: usize, running: bool) -> String {
    let what = plural(ticked, "gallery", "galleries");
    if running {
        format!("Stop reading and download {what}")
    } else {
        format!("Download {what}")
    }
}

/// "organizer" for an organizer, else "folder": the short word the panel's lines use.
#[must_use]
pub fn noun(url: &str) -> &'static str {
    if mezzotint_core::ports::list_pages::list_page_of(url).is_some_and(|k| k.what == "organizer") {
        "organizer"
    } else {
        "folder"
    }
}

/// "The site showed a check" (or "Reading stopped") and what to do, as `FavouritesPreview`'s alert says it.
#[must_use]
pub fn stopped_text(r: &FavouritesRead) -> Option<(&'static str, String)> {
    let error = r.error.clone()?;
    let title = if r.check.is_some() {
        "The site showed a check"
    } else {
        "Reading stopped"
    };
    let mut said = vec![error];
    if r.check.is_some() && !said[0].contains(CHECK_ADVICE) {
        said.push(CHECK_ADVICE.into());
    }
    said.extend(r.pace.clone());
    if !r.galleries.is_empty() {
        said.push("What was read before that is kept.".into());
    }
    Some((title, said.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::{CHECK_ADVICE, download_label, noun, plural, status_line, stopped_text};
    use mezzotint_core::download::favourites::Check;
    use mezzotint_core::download::favourites::{FavouritesRead, FoundGallery};
    use mezzotint_core::ports::favourites::Holds;

    #[test]
    fn plural_groups_thousands() {
        assert_eq!(plural(1, "gallery", "galleries"), "1 gallery");
        assert_eq!(plural(1234, "gallery", "galleries"), "1,234 galleries");
        assert_eq!(plural(0, "page", "pages"), "0 pages");
    }

    #[test]
    fn status_line_says_how_the_read_goes() {
        let r = |pages, photos, done, finished| FavouritesRead {
            what: "favourites folder",
            pages,
            photos,
            done,
            finished,
            ..FavouritesRead::default()
        };
        assert_eq!(status_line(&r(0, 0, 0, false)), "Reading the folder…");
        assert_eq!(
            status_line(&r(3, 0, 0, false)),
            "Reading the folder: 3 folder pages so far"
        );
        assert_eq!(
            status_line(&r(1, 3, 1, false)),
            "Read 1 of 3 favourite photos (1 folder page this time)"
        );
        let mut done = r(2, 12, 12, true);
        let g = FoundGallery {
            url: "u".into(),
            title: None,
            favourites: 1,
            known: None,
            skipped: None,
        };
        done.galleries = vec![g; 4];
        assert_eq!(status_line(&done), "Read all 12 favourite photos: 4 galleries");
        done.cancelled = true;
        assert_eq!(status_line(&done), "Stopped at 12 of 12 favourite photos: 4 galleries");
        let mut org = r(1, 2, 2, true);
        org.what = "organizer";
        org.holds = Some(Holds::Galleries);
        assert_eq!(status_line(&org), "Read all 2 galleries");
        org.cancelled = true;
        assert_eq!(status_line(&org), "Stopped at 2 of 2 galleries");
        org.cancelled = false;
        org.finished = false;
        org.pages = 0;
        assert_eq!(status_line(&org), "Read 2 of 2 galleries (0 organizer pages this time)");
        assert_eq!(download_label(1, false), "Download 1 gallery");
        assert_eq!(download_label(3, true), "Stop reading and download 3 galleries");
    }

    #[test]
    fn organizer_or_folder() {
        assert_eq!(noun("https://example.com/organizer/123/trip"), "organizer");
        assert_eq!(
            noun("https://example.com/showfavorites.php?userid=1&folderid=2"),
            "folder"
        );
    }

    #[test]
    fn a_check_says_how_to_get_past_it() {
        let mut r = FavouritesRead {
            error: Some("The site showed a check".into()),
            check: Some(Check {
                site: "s".into(),
                url: "u".into(),
            }),
            ..FavouritesRead::default()
        };
        let (title, said) = stopped_text(&r).unwrap();
        assert_eq!(title, "The site showed a check");
        assert!(said.ends_with(CHECK_ADVICE));
        r.error = Some(format!("x. {CHECK_ADVICE}"));
        assert_eq!(
            stopped_text(&r).unwrap().1.matches(CHECK_ADVICE).count(),
            1,
            "said once"
        );
        r.check = None;
        r.error = Some("The page didn't load".into());
        assert_eq!(
            stopped_text(&r).unwrap(),
            ("Reading stopped", "The page didn't load".into())
        );
    }
}
