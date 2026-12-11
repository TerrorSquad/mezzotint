//! Guided tours (ADR 0028, decision 2): a few steps over Show me's anchors, each going to its place and ringing one
//! control with a card beside it. Data only, pure: `tour_view.rs` draws the scrim and the card, the app keeps the
//! tour on screen (memory only, nothing saved) and Show me's `app.show` does the going and the ringing.
//!
//! A body is Markdown, keys named through `{key:…}` (never written out, so a step follows the keys bound now). No
//! `**bold**`: a step's control is the ring itself.

use crate::showme::Place;

/// The most steps a tour shows on one system: a look around, not a course.
pub const MAX_STEPS: usize = 7;

/// A system a step is only for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// Every system with the ☰ menu (all but macOS, which has its menu bar): `app_menu::shown`.
    Linux,
}

#[derive(Debug)]
pub struct Step {
    /// Where its control is: Show me goes there.
    pub place: Place,
    /// The Show me anchor the ring goes round.
    pub anchor: &'static str,
    pub title: &'static str,
    /// Markdown, keys as `{key:<action id>}`.
    pub body: &'static str,
    /// Only on this system; `None` everywhere.
    pub only: Option<Os>,
}

#[derive(Debug)]
pub struct Tour {
    /// "first-look": `help.start_tour`'s id.
    pub id: &'static str,
    pub title: &'static str,
    /// One line under its title on the Tours card.
    pub blurb: &'static str,
    pub steps: &'static [Step],
}

const fn step(place: Place, anchor: &'static str, title: &'static str, body: &'static str) -> Step {
    Step {
        place,
        anchor,
        title,
        body,
        only: None,
    }
}

pub static TOURS: &[Tour] = &[
    Tour {
        id: "first-look",
        title: "First look",
        blurb: "Where things are: the sidebar, downloading, importing, hiding and finding help.",
        steps: &[
            step(
                Place::Galleries,
                "nav-galleries",
                "The sidebar",
                "The sidebar takes you around. Galleries shows every gallery in the library, and the rows under it go \
to your starred pictures, downloads, the Trash and the rest.",
            ),
            step(
                Place::Downloads,
                "downloads-box",
                "Download galleries",
                "Paste gallery addresses here and press Download. What arrives shows in Galleries.",
            ),
            step(
                Place::Galleries,
                "nav-import",
                "Import your pictures",
                "Import brings in a folder of pictures you already have: the folder becomes a gallery.",
            ),
            step(
                Place::Galleries,
                "hide-now",
                "Hide now",
                "Hide now covers the window at once. The quick-hide key does the same from anywhere, and brings the \
window back.",
            ),
            step(
                Place::Galleries,
                "nav-help",
                "Help",
                "Help opens the guide on Mezzotint's website, in your browser: a page for every screen. {key:app.help} \
opens it too, and {key:app.keys} lists the keys.",
            ),
            step(
                Place::Galleries,
                "palette-hint",
                "Find anything",
                "Find anything, or {key:app.palette}, finds an action, a gallery or a setting as you type its name.",
            ),
            Step {
                place: Place::Galleries,
                anchor: "app-menu",
                title: "The menu",
                body: "Every command is in this menu too, menu by menu, with its keys beside it. {key:app.menu} \
opens it.",
                only: Some(Os::Linux),
            },
        ],
    },
    Tour {
        id: "download",
        title: "Downloading",
        blurb: "Paste addresses, follow what downloads and keep watching a gallery for new pictures.",
        steps: &[
            step(
                Place::Downloads,
                "downloads-box",
                "Paste addresses",
                "Paste one gallery address or many, one to a line, and press Download. Each site is asked politely, \
at its own pace.",
            ),
            step(
                Place::Downloads,
                "box-options",
                "Options",
                "Options holds the rarer choices: fetching again the pictures you removed before, and opening a list \
of addresses from a file.",
            ),
            step(
                Place::Downloads,
                "downloads-recent",
                "Recent",
                "Every download has a row here while it runs and after: how far it got, and why a picture didn't \
arrive.",
            ),
            step(
                Place::Downloads,
                "watching",
                "Watch",
                "Watch, on a finished download's row, looks at its gallery for new pictures now and then. What you \
watch is listed here.",
            ),
            step(
                Place::Downloads,
                "pause-everything",
                "Pause everything",
                "Pause everything holds every download and every check at once, until you turn it off.",
            ),
            step(
                Place::Sites,
                "nav-sites",
                "Sites",
                "Sites, in the sidebar, shows how Mezzotint reads each site you download from, and how each is doing.",
            ),
        ],
    },
    Tour {
        id: "privacy",
        title: "Privacy",
        blurb: "Covering the window, the panic key, blurring, Safe mode, encryption and locking.",
        steps: &[
            step(
                Place::Galleries,
                "hide-now",
                "Hide now",
                "Hide now covers the window at once, and the quick-hide key does the same from anywhere. The same key \
brings the window back.",
            ),
            step(
                Place::Galleries,
                "privacy",
                "The panic key",
                "The panic key, {key:app.panic}, covers the window, pauses downloads, locks an encrypted library and \
minimises the window, in one press. Privacy holds the switches that follow.",
            ),
            step(
                Place::Settings,
                "blur",
                "Blur thumbnails",
                "Blur thumbnails keeps every thumbnail blurred until you point at it.",
            ),
            step(
                Place::Galleries,
                "safe-mode",
                "Safe mode and hidden galleries",
                "Safe mode shows only the galleries you marked safe. A gallery you hide stays out of sight everywhere \
until you reveal hidden galleries here.",
            ),
            step(
                Place::Settings,
                "passphrase-set",
                "Encryption",
                "An encrypted library keeps every picture and file sealed, and opens with a passphrase; its recovery \
key opens it if you forget. A plain library can be encrypted from here.",
            ),
            step(
                Place::Settings,
                "locking",
                "Locking",
                "An encrypted library can lock itself after some idle minutes, or when the computer sleeps.",
            ),
        ],
    },
    Tour {
        id: "organise",
        title: "Organising",
        blurb: "Picking many at once, tags, ratings, collections, smart folders and taking a change back.",
        steps: &[
            step(
                Place::Galleries,
                "select",
                "Select",
                "Select lets you pick galleries by clicking their cards, then act on all of them at once.",
            ),
            step(
                Place::Gallery,
                "gallery-tags",
                "Tags",
                "A gallery's tags show at its top, and a click on one searches for it. Picked galleries take tags \
all at once.",
            ),
            step(
                Place::Galleries,
                "select",
                "Ratings",
                "Picked galleries take a rating: {key:selection.rate_1} to {key:selection.rate_5}, and \
{key:selection.rate_0} clears it. In the viewer the same keys rate the picture shown.",
            ),
            step(
                Place::Galleries,
                "collection-new",
                "Collections",
                "The + beside Collections makes a collection: galleries you keep together by hand.",
            ),
            step(
                Place::Galleries,
                "smart-new",
                "Smart folders",
                "The + beside Smart folders makes a folder that keeps every gallery matching its conditions, as they \
change.",
            ),
            step(
                Place::Galleries,
                "nav-trash",
                "Undo",
                "{key:edit.undo} takes back the last change and {key:edit.redo} brings it back. What you move to the \
Trash waits there for 30 days.",
            ),
        ],
    },
];

/// The tour called `id`.
#[must_use]
pub fn tour(id: &str) -> Option<&'static Tour> {
    TOURS.iter().find(|t| t.id == id)
}

impl Tour {
    /// The steps this system shows: `menu` is whether it draws the ☰ menu (`app_menu::shown`).
    #[must_use]
    pub fn steps_for(&self, menu: bool) -> Vec<&'static Step> {
        self.steps
            .iter()
            .filter(|s| match s.only {
                None => true,
                Some(Os::Linux) => menu,
            })
            .collect()
    }
}

/// "2 of 6": where the card is in its tour.
#[must_use]
pub fn progress(at: usize, of: usize) -> String {
    format!("{} of {of}", at + 1)
}

#[cfg(test)]
mod tests {
    use super::{TOURS, progress, tour};

    #[test]
    fn bodies_bold_nothing() {
        assert_eq!(progress(1, 6), "2 of 6");
        assert!(tour("nowhere").is_none());
        for t in TOURS {
            for s in t.steps {
                assert!(!s.body.contains("**"), "{}: {}", t.id, s.title);
            }
        }
    }
}
