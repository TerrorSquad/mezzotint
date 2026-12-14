//! The session's undo and redo stacks: two `Vec`s of edits, in memory only, dropped on lock, close and quit. An entry
//! holds the edit that running it applies (core's `apply` returns the next one from what actually happened).

use mezzotint_core::edits::{Applied, Edit};
use std::collections::HashSet;
use std::fmt::Write as _;

pub const UNDO_DEPTH: usize = 100;

/// A view's edit for the app to apply (a bulk action): one path, `MezzotintApp::apply_edit`.
pub struct EditRequest(pub Edit);

/// `EditRequest` with the toast's and the undo entry's words given (`MezzotintApp::apply_edit_as`): a Duplicates
/// keep that brings the other picture's marks along says what came over.
pub struct EditRequestAs(pub String, pub Edit);

/// A view applied an edit itself (a star, through its own writer): the app records `undo`. No toast: a star shows
/// on its tile, and a toast row coming and going would move the grid under the pointer at every click.
pub struct Edited {
    pub label: String,
    pub undo: Edit,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Unique in the session: the toast's Undo acts only while its entry is still on top.
    pub id: u64,
    pub label: String,
    /// What running this entry applies.
    pub edit: Edit,
}

#[derive(Debug, Default)]
#[allow(clippy::struct_field_names)] // the two stacks are undo and redo
pub struct Undo {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    /// An edit is running: a press of undo or redo does nothing meanwhile.
    pub busy: bool,
    next_id: u64,
}

impl Undo {
    fn entry(&mut self, label: String, edit: Edit) -> Entry {
        self.next_id += 1;
        Entry {
            id: self.next_id,
            label,
            edit,
        }
    }

    fn push_undo(&mut self, label: String, edit: Edit) {
        let entry = self.entry(label, edit);
        self.undo.push(entry);
        if self.undo.len() > UNDO_DEPTH {
            self.undo.remove(0);
        }
    }

    /// A new action: clears redo, drops the oldest past 100.
    pub fn record(&mut self, label: String, undo: Edit) {
        self.redo.clear();
        self.push_undo(label, undo);
    }

    pub fn take_undo(&mut self) -> Option<Entry> {
        self.undo.pop()
    }

    pub fn take_redo(&mut self) -> Option<Entry> {
        self.redo.pop()
    }

    /// After an undo ran: its inverse goes onto redo.
    pub fn undone(&mut self, label: String, redo: Edit) {
        let entry = self.entry(label, redo);
        self.redo.push(entry);
    }

    /// After a redo ran: onto undo, the rest of redo kept.
    pub fn redone(&mut self, label: String, undo: Edit) {
        self.push_undo(label, undo);
    }

    /// The id of the entry undo would take now.
    #[must_use]
    pub fn top(&self) -> Option<u64> {
        self.undo.last().map(|e| e.id)
    }

    /// How many steps undo and redo hold now (the usage diary's depth).
    #[must_use]
    pub fn depths(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// The words of every step undo and redo hold now, oldest first (the model test's view of the stacks).
    #[must_use]
    pub fn labels(&self) -> (Vec<String>, Vec<String>) {
        let words = |v: &[Entry]| v.iter().map(|e| e.label.clone()).collect();
        (words(&self.undo), words(&self.redo))
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Both stacks go (a lock, another library); an edit still running belongs to the library let go.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.busy = false;
    }
}

/// The plain edits inside `edit` (a batch's parts, nested or not).
#[must_use]
pub fn leaves(edit: &Edit) -> Vec<&Edit> {
    match edit {
        Edit::Batch(parts) => parts.iter().flat_map(leaves).collect(),
        e => vec![e],
    }
}

/// Wall time for an edit's records, read once where the edit is made.
#[must_use]
pub fn now_ms() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_millisecond()).unwrap_or(0)
}

/// "Star 3 pictures", "Moved 1 gallery to the Trash", "Restore 12 pictures": the toast's words.
#[must_use]
pub fn describe(edit: &Edit) -> String {
    // one edit, many pictures: the toast counts the collages made
    if let Edit::Collage { pictures, .. } = edit {
        let n = pictures.len();
        return format!("Made {n} {}", if n == 1 { "collage" } else { "collages" });
    }
    let (verb, noun) = match edit {
        Edit::Stars(v) if v.iter().all(|(_, _, on)| *on) => ("Star", "picture"),
        Edit::Stars(v) if v.iter().all(|(_, _, on)| !*on) => ("Unstar", "picture"),
        Edit::Stars(_) => ("Star or unstar", "picture"),
        // past tense and where they went, as the toast says it: "Moved 3 pictures to the Trash"
        Edit::SetAside(_) => ("Moved", "picture"),
        Edit::Unlink { .. } => ("Set aside", "picture"),
        Edit::Restore(_) | Edit::Link { .. } => ("Restore", "picture"),
        Edit::TrashGalleries(_) => ("Moved", "gallery"),
        Edit::RestoreGalleries(_) => ("Restore", "gallery"),
        Edit::Tags(_) => ("Tag", "gallery"),
        Edit::PictureTags(_) => ("Tag", "picture"),
        Edit::Note(..) => ("Change the note of", "gallery"),
        Edit::Cover(..) => ("Change the cover of", "gallery"),
        Edit::Order(..) => ("Reorder", "gallery"),
        Edit::Title(..) => ("Rename", "gallery"),
        Edit::Merge { .. } => ("Merge", "gallery"),
        Edit::Split { .. } => ("Split", "gallery"),
        Edit::Collections(_) => ("Change", "collection"),
        Edit::Traces { .. } => ("Change", "gallery"),
        // past tense, as the tag editor's "Tagged": the toast says what was done
        Edit::Ratings(v) => {
            let galleries = v
                .iter()
                .all(|(r, _)| matches!(r, mezzotint_core::labels::Rated::Gallery(_)));
            let verb = if v.iter().all(|(_, n)| *n == 0) {
                "Cleared the rating of"
            } else {
                "Rated"
            };
            (verb, if galleries { "gallery" } else { "picture" })
        }
        Edit::ColourLabels(v) if v.iter().all(|(_, c)| c.is_none()) => ("Took the colour label off", "gallery"),
        Edit::ColourLabels(_) => ("Labelled", "gallery"),
        Edit::TagGroups(_) => ("Change", "tag group"),
        Edit::SmartFolders(_) => ("Change", "smart folder"),
        Edit::Rules(_) => ("Change", "rule"),
        Edit::Hide(v) if v.iter().all(|(_, on)| !*on) => ("Unhid", "gallery"),
        Edit::Hide(_) => ("Hid", "gallery"),
        Edit::Safe(v) if v.iter().all(|(_, on)| !*on) => ("Unmarked as safe", "gallery"),
        Edit::Safe(_) => ("Marked as safe", "gallery"),
        Edit::GalleryStars(v) if v.iter().all(|(_, on)| !*on) => ("Unstarred", "gallery"),
        Edit::GalleryStars(_) => ("Starred", "gallery"),
        Edit::AddPictures { .. } => ("Added", "picture"),
        Edit::Imported { .. } => ("Imported", "gallery"),
        Edit::Collage { .. } => ("Made", "collage"),
        // Restore all and its undo: the parts share a verb
        Edit::Batch(parts) => match parts.first() {
            Some(Edit::Restore(_) | Edit::RestoreGalleries(_)) => ("Restore", "item"),
            Some(Edit::SetAside(_) | Edit::TrashGalleries(_)) => ("Moved", "item"),
            _ => ("Change", "item"),
        },
    };
    let n = edit.len();
    let noun = match (n, noun) {
        (1, _) => noun.to_string(),
        (_, "gallery") => "galleries".to_string(),
        _ => format!("{noun}s"),
    };
    // a move to the Trash says where to: the Trash screen is where it comes back from
    let to = if verb == "Moved" { " to the Trash" } else { "" };
    format!("{verb} {n} {noun}{to}")
}

/// An edit's label as "Couldn't …" reads it: lower-case, no closing period, and a label told as done ("Moved 3
/// pictures to the Trash", "Renamed the gallery") said as the thing to do ("move 3 pictures to the Trash").
#[must_use]
pub fn as_failed(label: &str) -> String {
    const PAST: &[(&str, &str)] = &[
        ("Added", "add"),
        ("Changed", "change"),
        ("Cleared", "clear"),
        ("Deleted", "delete"),
        ("Hid", "hide"),
        ("Imported", "import"),
        ("Kept", "keep"),
        ("Labelled", "label"),
        ("Made", "make"),
        ("Marked", "mark"),
        ("Merged", "merge"),
        ("Moved", "move"),
        ("Rated", "rate"),
        ("Removed", "remove"),
        ("Renamed", "rename"),
        ("Restored", "restore"),
        ("Saved", "save"),
        ("Starred", "star"),
        ("Tagged", "tag"),
        ("Took", "take"),
        ("Turned", "turn"),
        ("Unhid", "unhide"),
        ("Unmarked", "unmark"),
        ("Unstarred", "unstar"),
        ("Untagged", "untag"),
    ];
    let label = label.trim_end_matches('.');
    // the rules' batch is labelled "Rules: a, b" (core `rules::plan`), a name and no verb: give it one
    if let Some(names) = label.strip_prefix("Rules: ") {
        return format!("run the rules {names}");
    }
    let (first, rest) = label.split_once(' ').unwrap_or((label, ""));
    let verb = PAST.iter().find(|(past, _)| *past == first).map_or_else(
        || {
            let mut c = first.chars();
            c.next()
                .map_or_else(String::new, |f| f.to_lowercase().chain(c).collect())
        },
        |(_, now)| (*now).to_string(),
    );
    if rest.is_empty() {
        verb
    } else {
        format!("{verb} {rest}")
    }
}

/// Which way an edit runs: a new action, or an entry of the undo or redo stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    New,
    Undo,
    Redo,
}

/// `edit` without the galleries a download is writing to (`busy`) in its set-asides, and how many it dropped: an
/// undo, a redo or Restore all's undo never moves a folder a download would then make again (ADR 0013).
#[must_use]
pub fn without_busy<S: std::hash::BuildHasher>(edit: &Edit, busy: &HashSet<String, S>) -> (Edit, usize) {
    match edit {
        Edit::TrashGalleries(names) => {
            let keep: Vec<String> = names.iter().filter(|n| !busy.contains(*n)).cloned().collect();
            let dropped = names.len() - keep.len();
            (Edit::TrashGalleries(keep), dropped)
        }
        // the engine rewrites gallery.json while it downloads: a title written meanwhile could undo its records
        Edit::Title(g, _) | Edit::AddPictures { gallery: g, .. } if busy.contains(g) => (Edit::Batch(Vec::new()), 1),
        // a merge's parts only undo exactly together: its pictures without their marks (or the other way) would not
        e if regroups_busy(e, busy) => (Edit::Batch(Vec::new()), 1),
        Edit::Batch(parts) => {
            let (parts, dropped) =
                parts
                    .iter()
                    .map(|p| without_busy(p, busy))
                    .fold((Vec::new(), 0), |(mut parts, n), (p, d)| {
                        parts.push(p);
                        (parts, n + d)
                    });
            (Edit::Batch(parts), dropped)
        }
        e => (e.clone(), 0),
    }
}

/// Whether `edit` holds a merge part (`Traces`, `Link`, `Unlink`) for a gallery in `busy`, or is a merge's (or
/// split's) redo or undo that trashes a gallery in `busy`: without that part it would leave both galleries holding the
/// pictures.
fn regroups_busy<S: std::hash::BuildHasher>(edit: &Edit, busy: &HashSet<String, S>) -> bool {
    let parts = leaves(edit);
    let regroup = |e: &&Edit| matches!(e, Edit::Traces { .. } | Edit::Link { .. } | Edit::Unlink { .. });
    parts.iter().any(|e| match e {
        Edit::Traces { gallery, .. } | Edit::Link { gallery, .. } | Edit::Unlink { gallery, .. } => {
            busy.contains(gallery)
        }
        Edit::TrashGalleries(names) => parts.iter().any(regroup) && names.iter().any(|n| busy.contains(n)),
        _ => false,
    })
}

/// What the toast says an edit did: its label, or why nothing changed; then what was left out and why. `busy`:
/// galleries left alone because a download is writing to them. (Why a batch stopped is added by the caller.)
#[must_use]
pub fn outcome(step: Step, label: &str, edit: &Edit, a: &Applied, busy: usize) -> String {
    let stars = leaves(edit).iter().all(|e| matches!(e, Edit::Stars(_)));
    let restores = leaves(edit)
        .iter()
        .all(|e| matches!(e, Edit::Restore(_) | Edit::RestoreGalleries(_)));
    let gone = a.skipped.saturating_sub(a.already);
    if a.done == 0 {
        let head = match step {
            Step::New => "Nothing changed",
            Step::Undo => "Nothing to undo",
            Step::Redo => "Nothing to redo",
        };
        let why = if busy > 0 {
            "a download is writing to that gallery"
        } else if a.already > 0 {
            "a picture of that name is back in its place, so it stays in the Trash"
        } else if stars {
            "it was already so"
        } else if restores {
            "it is no longer in the Trash"
        } else {
            "it is no longer there"
        };
        return format!("{head}: {why}");
    }
    let mut text = match step {
        Step::New => label.to_string(),
        Step::Undo => format!("Undone: {label}"),
        Step::Redo => format!("Redone: {label}"),
    };
    let mut notes = Vec::new();
    if gone > 0 {
        notes.push(format!(
            "{gone} {}",
            if stars { "already so" } else { "no longer there" }
        ));
    }
    if a.already > 0 {
        notes.push(format!("{} still in the Trash", a.already));
    }
    if busy > 0 {
        notes.push(format!("{busy} left alone: a download is writing to it"));
    }
    if !notes.is_empty() {
        let _ = write!(text, " ({})", notes.join("; "));
    }
    text
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Edit, Step, UNDO_DEPTH, Undo, as_failed, describe, outcome, without_busy};
    use mezzotint_core::edits::Applied;
    use std::collections::HashSet;

    /// "Couldn't …" reads every label as the thing to do, with no stray period.
    #[test]
    fn failed_words_read_as_to_do() {
        for (label, want) in [
            ("Add 3 pictures to this gallery", "add 3 pictures to this gallery"),
            (
                "Added a gallery from the dropped picture.",
                "add a gallery from the dropped picture",
            ),
            ("Moved 2 pictures to the Trash", "move 2 pictures to the Trash"),
            ("Renamed the gallery", "rename the gallery"),
            (
                "Took the colour label off 1 gallery",
                "take the colour label off 1 gallery",
            ),
            ("Unhid 1 gallery", "unhide 1 gallery"),
            ("Star 3 pictures", "star 3 pictures"),
            ("Set aside 1 picture", "set aside 1 picture"),
            ("Imported", "import"),
            ("Changed the cover", "change the cover"),
            ("Deleted 2 pictures", "delete 2 pictures"),
            ("Untagged 1 gallery", "untag 1 gallery"),
            ("Rules: Sort cats, Tag dogs", "run the rules Sort cats, Tag dogs"),
        ] {
            assert_eq!(as_failed(label), want, "{label}");
        }
        // every label `describe` makes reads right too
        for e in [
            Edit::SetAside(vec![("g".into(), "a.png".into())]),
            Edit::Hide(vec![("g".into(), true)]),
            Edit::GalleryStars(vec![("g".into(), false)]),
        ] {
            let words = as_failed(&describe(&e));
            assert!(!words.contains("ed ") || words.starts_with("set aside"), "{words}");
        }
    }

    fn applied(done: usize, skipped: usize, already: usize) -> Applied {
        Applied {
            undo: Edit::Batch(Vec::new()),
            done,
            skipped,
            already,
            stopped: None,
        }
    }

    #[test]
    fn outcome_table() {
        let pic = Edit::Restore(vec![("g".into(), "aaaaaaaaaaaa.jpg".into())]);
        let aside = Edit::SetAside(vec![("g".into(), "aaaaaaaaaaaa.jpg".into())]);
        let stars = Edit::Stars(vec![("g".into(), "aaaaaaaaaaaa.jpg".into(), true)]);
        let trash = Edit::TrashGalleries(vec!["g".into()]);
        let cases: &[(Step, &Edit, Applied, usize, &str)] = &[
            (Step::New, &pic, applied(1, 0, 0), 0, "L"),
            (
                Step::New,
                &pic,
                applied(0, 1, 0),
                0,
                "Nothing changed: it is no longer in the Trash",
            ),
            (
                Step::New,
                &pic,
                applied(0, 1, 1),
                0,
                "Nothing changed: a picture of that name is back in its place, so it stays in the Trash",
            ),
            (
                Step::New,
                &aside,
                applied(0, 1, 0),
                0,
                "Nothing changed: it is no longer there",
            ),
            (
                Step::New,
                &stars,
                applied(0, 1, 0),
                0,
                "Nothing changed: it was already so",
            ),
            (
                Step::Undo,
                &trash,
                applied(0, 0, 0),
                1,
                "Nothing to undo: a download is writing to that gallery",
            ),
            (Step::Redo, &aside, applied(2, 1, 0), 0, "Redone: L (1 no longer there)"),
            (
                Step::New,
                &pic,
                applied(2, 2, 1),
                0,
                "L (1 no longer there; 1 still in the Trash)",
            ),
            (
                Step::Undo,
                &trash,
                applied(1, 0, 0),
                2,
                "Undone: L (2 left alone: a download is writing to it)",
            ),
        ];
        for (step, edit, a, busy, want) in cases {
            assert_eq!(outcome(*step, "L", edit, a, *busy), *want);
        }
    }

    #[test]
    fn without_busy_table() {
        let busy: HashSet<String> = ["b".to_string()].into();
        let edit = Edit::Batch(vec![
            Edit::SetAside(vec![("b".into(), "aaaaaaaaaaaa.jpg".into())]),
            Edit::TrashGalleries(vec!["a".into(), "b".into()]),
        ]);
        let (kept, dropped) = without_busy(&edit, &busy);
        assert_eq!(dropped, 1);
        assert_eq!(
            kept,
            Edit::Batch(vec![
                Edit::SetAside(vec![("b".into(), "aaaaaaaaaaaa.jpg".into())]),
                Edit::TrashGalleries(vec!["a".into()]),
            ])
        );
        let restore = Edit::RestoreGalleries(vec!["1800000000000-b".into()]);
        assert_eq!(without_busy(&restore, &busy), (restore.clone(), 0));
        // a merge's undo goes whole or not at all: never its pictures without their marks
        let files = vec!["aaaaaaaaaaaa.jpg".to_string()];
        let merge_undo = Edit::Batch(vec![
            Edit::RestoreGalleries(vec!["1800000000000-a".into()]),
            Edit::Unlink {
                gallery: "b".into(),
                twin: "a".into(),
                files: files.clone(),
            },
        ]);
        assert_eq!(without_busy(&merge_undo, &busy), (Edit::Batch(Vec::new()), 1));
        let merge_redo = Edit::Batch(vec![Edit::Batch(vec![Edit::Link {
            gallery: "b".into(),
            twin: "a".into(),
            files,
        }])]);
        assert_eq!(without_busy(&merge_redo, &busy), (Edit::Batch(Vec::new()), 1));
        // a redo trashing its `from` while a download writes to it goes whole too, never only its links
        let redo_into_free = Edit::Batch(vec![
            Edit::Batch(vec![Edit::Link {
                gallery: "c".into(),
                twin: "b".into(),
                files: vec!["aaaaaaaaaaaa.jpg".into()],
            }]),
            Edit::TrashGalleries(vec!["b".into()]),
        ]);
        assert_eq!(without_busy(&redo_into_free, &busy), (Edit::Batch(Vec::new()), 1));
    }

    fn aside(n: usize) -> Edit {
        Edit::SetAside(vec![("g".into(), format!("{n:012x}.jpg"))])
    }

    #[test]
    fn undo_stack_table() {
        let mut u = Undo::default();
        u.record("a".into(), aside(1));
        u.record("b".into(), aside(2));
        let e = u.take_undo().unwrap();
        assert_eq!((e.label.as_str(), e.edit), ("b", aside(2)));
        u.undone("b".into(), aside(20));
        let e = u.take_redo().unwrap();
        assert_eq!(e.edit, aside(20), "redo runs what the undo returned");
        u.redone("b".into(), aside(200));
        assert_eq!(u.take_undo().unwrap().edit, aside(200), "undo then redo then undo");
        u.undone("b".into(), aside(2000));
        u.record("c".into(), aside(3));
        assert!(u.take_redo().is_none(), "a new record after an undo clears redo");

        // redone keeps the rest of redo
        let mut u = Undo::default();
        u.undone("x".into(), aside(1));
        u.undone("y".into(), aside(2));
        let y = u.take_redo().unwrap();
        u.redone(y.label, aside(3));
        assert_eq!(u.take_redo().unwrap().label, "x");

        let mut u = Undo::default();
        for i in 0..UNDO_DEPTH + 5 {
            u.record(i.to_string(), aside(i));
        }
        let mut labels = Vec::new();
        while let Some(e) = u.take_undo() {
            labels.push(e.label);
        }
        assert_eq!(labels.len(), UNDO_DEPTH, "depth caps at 100");
        assert_eq!(labels.last().unwrap(), "5", "the oldest dropped");
        u.record("z".into(), aside(0));
        u.undone("z".into(), aside(0));
        u.clear();
        assert!(u.take_undo().is_none() && u.take_redo().is_none());

        // each entry has its own id: a later record is a new top
        let mut u = Undo::default();
        u.record("a".into(), aside(1));
        let a = u.top().unwrap();
        u.record("b".into(), aside(2));
        assert_ne!(u.top(), Some(a));
        u.take_undo();
        assert_eq!(u.top(), Some(a));
    }

    #[test]
    fn describe_plugin_edits() {
        use mezzotint_core::edits::PictureBytes;
        let add = Edit::AddPictures {
            gallery: "g".into(),
            pictures: vec![PictureBytes::new(vec![1]), PictureBytes::new(vec![2])],
            after: None,
        };
        assert_eq!(describe(&add), "Added 2 pictures");
        let made = Edit::Imported {
            title: "T".into(),
            tags: Vec::new(),
            pictures: vec![PictureBytes::new(vec![1])],
        };
        assert_eq!(describe(&made), "Imported 1 gallery");
        // a download writing to the gallery: its new pictures wait
        let busy: HashSet<String> = ["g".to_string()].into();
        assert_eq!(without_busy(&add, &busy), (Edit::Batch(Vec::new()), 1));
    }

    #[test]
    fn describe_table() {
        let p = |n: usize| {
            (0..n)
                .map(|i| ("g".to_string(), format!("{i:012x}.jpg")))
                .collect::<Vec<_>>()
        };
        let s = |n: usize, on: bool| p(n).into_iter().map(|(g, f)| (g, f, on)).collect::<Vec<_>>();
        let g = |n: usize| (0..n).map(|i| format!("g{i}")).collect::<Vec<_>>();
        let mut mixed = s(1, true);
        mixed.extend(s(1, false));
        let edits = [
            Edit::Stars(s(1, true)),
            Edit::Stars(s(3, true)),
            Edit::Stars(s(1, false)),
            Edit::Stars(s(2, false)),
            Edit::Stars(mixed),
            Edit::SetAside(p(1)),
            Edit::SetAside(p(4)),
            Edit::Restore(p(1)),
            Edit::Restore(p(12)),
            Edit::TrashGalleries(g(1)),
            Edit::TrashGalleries(g(2)),
            Edit::RestoreGalleries(g(1)),
            Edit::RestoreGalleries(g(5)),
            Edit::Batch(vec![Edit::Restore(p(2)), Edit::RestoreGalleries(g(1))]),
            Edit::Batch(vec![Edit::TrashGalleries(g(1)), Edit::SetAside(p(2))]),
        ];
        let lines: Vec<String> = edits.iter().map(describe).collect();
        insta::with_settings!({ snapshot_path => "../tests/snapshots" }, {
            insta::assert_snapshot!(lines.join("\n"));
        });
    }
}
