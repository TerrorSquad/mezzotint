//! The palette's entries and their ranking. Pure: the overlay (gpui-kit's `Command`) feeds the typed text here.
//! Nothing about what the owner opens is kept: no recents, no counts.

use crate::actions::ActionDef;
use mezzotint_core::gallery::GallerySummary;
use mezzotint_core::smart::SmartFolder;

/// Lower case without accents, for matching typed words.
// ponytail: Latin-1 and Latin Extended-A only, no ligatures (ß, æ); a Unicode decomposition if Mezzotint is translated
#[must_use]
pub fn fold(s: &str) -> String {
    const FOLD: &[(&str, char)] = &[
        ("àáâãäåāăą", 'a'),
        ("çćĉċč", 'c'),
        ("ďđ", 'd'),
        ("èéêëēĕėęě", 'e'),
        ("ĝğġģ", 'g'),
        ("ĥħ", 'h'),
        ("ìíîïĩīĭįı", 'i'),
        ("ĵ", 'j'),
        ("ķ", 'k'),
        ("ĺļľŀł", 'l'),
        ("ñńņňŉ", 'n'),
        ("òóôõöøōŏő", 'o'),
        ("ŕŗř", 'r'),
        ("śŝşš", 's'),
        ("ţťŧ", 't'),
        ("ùúûüũūŭůűų", 'u'),
        ("ŵ", 'w'),
        ("ýÿŷ", 'y'),
        ("źżž", 'z'),
    ];
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| FOLD.iter().find(|(from, _)| from.contains(c)).map_or(c, |&(_, to)| to))
        .collect()
}

pub const LIMIT: usize = 50;

/// Actions that quit, hide, lock, set aside or forget: never the row an empty palette highlights (Cmd/Ctrl+K then
/// Return quit the app when Quit led the table). Typed for, they rank as any other.
pub const RISKY: &[&str] = &[
    "app.quit",
    "app.quick_hide",
    "app.panic",
    "app.pause_everything",
    "selection.set_aside",
    "viewer.set_aside",
    "selection.hide",
    "library.hide_again",
    "library.switch",
    "duplicates.keep_left",
    "duplicates.keep_right",
    "settings.clear_seen",
    "app.start_over",
    "downloads.clear_finished",
    "plugins.remove",
    "plugins.revoke_host",
];

/// Registry rows that make no sense typed, each with its reason: they need a payload (an id from the row they act on),
/// or are the palette itself. Every other action is listed wherever it is available (`everything_in_palette`).
pub const NOT_LISTED: &[(&str, &str)] = &[
    ("survey.remove_1", "only inside a comparison"),
    ("survey.remove_2", "only inside a comparison"),
    ("survey.remove_3", "only inside a comparison"),
    ("survey.remove_4", "only inside a comparison"),
    ("survey.remove_5", "only inside a comparison"),
    ("survey.remove_6", "only inside a comparison"),
    ("survey.done", "only inside a comparison"),
    ("survey.trash_others", "only inside a comparison"),
    ("loose.prev", "only inside the plain viewer"),
    ("loose.next", "only inside the plain viewer"),
    ("loose.first", "only inside the plain viewer"),
    ("loose.last", "only inside the plain viewer"),
    ("loose.zoom", "only inside the plain viewer"),
    ("loose.import", "only inside the plain viewer"),
    ("loose.close", "only inside the plain viewer"),
    (
        "viewer.keep",
        "only while going through one by one: its bar's Keep and Enter",
    ),
    (
        "app.open_help",
        "opens one guide page by its name, from a `?` or a Learn more",
    ),
    (
        "help.start_tour",
        "starts one tour by its id, from the Tours card or the welcome; Take a tour… lists them",
    ),
    ("app.palette", "the palette itself"),
    (
        "trash.delete_now",
        "deletes one Trash row by its entry, from that row's Delete now…",
    ),
    (
        "about.check_updates",
        "handled only once the update check is open in this build (update::ENABLED); About's Check now runs it",
    ),
    (
        "about.release_notes",
        "handled only once a check found a newer release; the banner and About show its button",
    ),
    (
        "collections.open",
        "opens one collection by its id, from its sidebar row",
    ),
    ("downloads.watch", "watches one download's gallery, from its row"),
    (
        "downloads.forget_folder",
        "forgets one folder read before, from its Read before row",
    ),
    (
        "address.open",
        "opens the one address a row shows, from that row's right-click menu",
    ),
    (
        "address.copy",
        "copies the one address a row shows, from that row's right-click menu",
    ),
    (
        "collections.rename",
        "acts on one collection by its id, from its sidebar row",
    ),
    (
        "collections.delete",
        "acts on one collection by its id, from its sidebar row",
    ),
    (
        "smart.open",
        "opens one smart folder by its id, from its sidebar row; listed in the palette by its name instead",
    ),
    (
        "smart.rename",
        "acts on one smart folder by its id, from its sidebar row",
    ),
    ("smart.edit", "acts on one smart folder by its id, from its sidebar row"),
    (
        "smart.delete",
        "acts on one smart folder by its id, from its sidebar row",
    ),
    (
        "rules.run_now",
        "acts on one rule by its id, from its row on the Rules screen",
    ),
    (
        "rules.toggle",
        "acts on one rule by its id, from its row on the Rules screen",
    ),
    (
        "rules.delete",
        "acts on one rule by its id, from its row on the Rules screen",
    ),
    ("tags.accept_suggestion", "acts on one suggested word, from its chip"),
    ("tags.dismiss_suggestion", "acts on one suggested word, from its chip"),
    (
        "plugins.remove",
        "acts on one plugin by its id, from the Plugins screen",
    ),
    (
        "plugins.toggle",
        "acts on one plugin by its id, from the Plugins screen",
    ),
    (
        "plugins.revoke_host",
        "acts on one plugin's address by its id, from the Plugins screen",
    ),
    (
        "plugins.install_from_directory",
        "installs one plugin by its id, from the directory's row",
    ),
    (
        "plugins.actions",
        "stands for each plugin's own actions, listed as \"Plugin name: label\" (`Entry::Plugin`)",
    ),
];

/// Whether the palette leaves `id` out (`NOT_LISTED`).
#[must_use]
pub fn not_listed(id: &str) -> bool {
    NOT_LISTED.iter().any(|(n, _)| *n == id)
}

pub enum Entry {
    Action(&'static ActionDef),
    Gallery {
        name: String,
        title: String,
    },
    /// A smart folder: Enter opens it (`smart.open`).
    Smart {
        id: String,
        name: String,
    },
    /// A plugin's action (ADR 0023): Enter runs it on what is picked, or the picture the viewer shows.
    Plugin {
        plugin: String,
        action: String,
        /// "Plugin name: label".
        text: String,
    },
}

impl Entry {
    /// The words shown and matched.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Entry::Action(d) => d.label.to_string(),
            Entry::Gallery { title, .. } => title.clone(),
            Entry::Smart { name, .. } => name.clone(),
            Entry::Plugin { text, .. } => text.clone(),
        }
    }

    /// How well `query` finds it.
    fn score(&self, query: &str) -> Option<u32> {
        score(query, &self.text())
    }
}

/// The palette's entries: `available` actions, and the open library's
/// galleries and smart folders. `library` is `None` until a library is open, so nothing of it is listed before then.
#[must_use]
pub fn entries(available: &[&'static ActionDef], library: Option<(&[GallerySummary], &[SmartFolder])>) -> Vec<Entry> {
    let (galleries, smart) = library.unzip();
    let actions = available.iter().filter(|d| !not_listed(d.id)).map(|d| Entry::Action(d));
    let galleries = galleries.into_iter().flatten().map(|g| Entry::Gallery {
        name: g.name.clone(),
        title: g.title.clone(),
    });
    let smart = smart.into_iter().flatten().map(|s| Entry::Smart {
        id: s.id.clone(),
        name: s.name.clone(),
    });
    actions.chain(galleries).chain(smart).collect()
}

/// None when `query` isn't a subsequence of `text` (case and accents folded by `fold`; spaces in
/// the query are skipped); higher is better: a match at the start, at word starts, and in runs scores more.
#[must_use]
pub fn score(query: &str, text: &str) -> Option<u32> {
    const START: u32 = 8;
    const WORD: u32 = 4;
    const RUN: u32 = 3;
    let q: Vec<char> = fold(query).chars().filter(|c| !c.is_whitespace()).collect();
    let t: Vec<char> = fold(text).chars().collect();
    if q.is_empty() {
        return Some(0);
    }
    let bonus = |j: usize| {
        1 + match j {
            0 => START,
            _ if !t[j - 1].is_alphanumeric() => WORD,
            _ => 0,
        }
    };
    // best[j]: the best score for the query so far with its last char at t[j]
    let mut best: Vec<Option<u32>> = vec![None; t.len()];
    for (i, &qc) in q.iter().enumerate() {
        let mut next = vec![None; t.len()];
        // the best of `best[..j]`
        let mut before: Option<u32> = None;
        for j in 0..t.len() {
            if t[j] == qc {
                let from = if i == 0 {
                    Some(0)
                } else {
                    let run = j.checked_sub(1).and_then(|k| best[k]).map(|s| s.saturating_add(RUN));
                    before.max(run)
                };
                next[j] = from.map(|s| s.saturating_add(bonus(j)));
            }
            before = before.max(best[j]);
        }
        best = next;
    }
    best.into_iter().flatten().max()
}

/// Indexes into `entries`, best first (ties in list order), at most `limit`. Empty query: actions in table order
/// with the `RISKY` ones last among them; no galleries or smart folders.
#[must_use]
pub fn rank(query: &str, entries: &[Entry], limit: usize) -> Vec<usize> {
    if query.trim().is_empty() {
        let kind = |e: &Entry| match e {
            Entry::Action(d) if RISKY.contains(&d.id) => Some(1),
            Entry::Action(_) | Entry::Plugin { .. } => Some(0),
            Entry::Gallery { .. } | Entry::Smart { .. } => None,
        };
        let mut shown: Vec<(u8, usize)> = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| kind(e).map(|k| (k, i)))
            .collect();
        shown.sort_by_key(|&(k, _)| k);
        return shown.into_iter().map(|(_, i)| i).take(limit).collect();
    }
    let mut hits: Vec<(u32, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.score(query).map(|s| (s, i)))
        .collect();
    hits.sort_by_key(|&(s, _)| std::cmp::Reverse(s));
    hits.into_iter().map(|(_, i)| i).take(limit).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Entry, LIMIT, entries, rank, score};
    use crate::actions::{ACTIONS, ActionDef};
    use mezzotint_core::gallery::GallerySummary;
    use proptest::prelude::*;

    fn all_actions() -> Vec<&'static ActionDef> {
        ACTIONS.iter().collect()
    }

    fn gallery(name: &str, title: &str) -> GallerySummary {
        GallerySummary {
            name: name.into(),
            title: title.into(),
            count: 1,
            bytes: 0,
            cover: None,
            updated_at: None,
            tags: Vec::new(),
            note: None,
            sources: Vec::new(),
        }
    }

    #[test]
    fn score_table() {
        let gal = |t: &str| score("gal", t).unwrap();
        assert!(gal("Galleries") > gal("Play all galleries"));
        assert!(score("sa", "Set aside").is_some());
        assert!(score("sa", "Set aside").unwrap() > score("sa", "Pause slideshow").unwrap_or(0));
        assert!(score("cafe", "Café photos").is_some(), "accents fold");
        assert!(score("CAFÉ", "cafe").is_some());
        assert!(score("set aside", "Set aside").is_some(), "spaces skipped");
        assert_eq!(score("zzqx", "Galleries"), None);
        assert_eq!(score("galleriess", "Galleries"), None);
        assert_eq!(score("", "anything"), Some(0));
    }

    proptest! {
        #[test]
        fn score_never_panics(q in "\\PC{0,40}", t in "\\PC{0,200}") {
            let _ = score(&q, &t);
        }
    }

    #[test]
    fn rank_empty_lists_static() {
        let mut list = vec![Entry::Gallery {
            name: "g".into(),
            title: "Galleries of old".into(),
        }];
        list.extend(entries(&all_actions(), None));
        let ranked = rank("", &list, usize::MAX);
        assert!(!ranked.contains(&0), "no galleries");
        let kinds: Vec<u8> = ranked
            .iter()
            .map(|&i| match list[i] {
                Entry::Action(_) | Entry::Plugin { .. } => 0,
                Entry::Gallery { .. } | Entry::Smart { .. } => 1,
            })
            .collect();
        assert!(kinds.iter().all(|k| *k == 0), "actions only");
        let Entry::Action(first) = list[ranked[0]] else {
            panic!()
        };
        assert!(!super::RISKY.contains(&first.id), "a harmless first row: {}", first.id);
        let last_safe = ranked
            .iter()
            .rposition(|&i| matches!(list[i], Entry::Action(d) if !super::RISKY.contains(&d.id)))
            .unwrap();
        let first_risky = ranked
            .iter()
            .position(|&i| matches!(list[i], Entry::Action(d) if super::RISKY.contains(&d.id)))
            .unwrap();
        for id in super::RISKY {
            assert!(ACTIONS.iter().any(|d| d.id == *id), "{id} is a registry id");
        }
        assert!(
            first_risky > last_safe,
            "quit, panic and the like come after every other action"
        );
        assert_eq!(rank("", &list, 3).len(), 3);
        assert!(rank("gal", &list, LIMIT).contains(&0), "galleries once typed for");
    }

    #[test]
    fn palette_static_before_unlock() {
        let none = entries(&all_actions(), None);
        assert!(!none.iter().any(|e| matches!(e, Entry::Gallery { .. })));
        assert!(
            !none
                .iter()
                .any(|e| matches!(e, Entry::Action(d) if d.id == "app.palette"))
        );
        let open = entries(&all_actions(), Some((&[gallery("a1", "Alps")], &[])));
        assert_eq!(open.len(), none.len() + 1);
        assert!(matches!(open.last(), Some(Entry::Gallery { name, title }) if name == "a1" && title == "Alps"));
    }

    /// An action that needs an id (a collection's, a smart folder's) run from the palette would carry an empty one.
    #[test]
    fn palette_leaves_out_id_actions() {
        let list = entries(&all_actions(), None);
        for id in [
            "collections.open",
            "collections.rename",
            "collections.delete",
            "smart.open",
            "smart.rename",
            "smart.edit",
            "smart.delete",
        ] {
            assert!(
                !list.iter().any(|e| matches!(e, Entry::Action(d) if d.id == id)),
                "{id} listed"
            );
        }
        assert!(
            list.iter()
                .any(|e| matches!(e, Entry::Action(d) if d.id == "collections.new"))
        );
    }
}
