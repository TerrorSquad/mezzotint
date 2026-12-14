//! **Go through one by one** (ADR 0041, M47 D1): the viewer shows the pictures one at a time and remembers what the
//! owner decides for each, in memory only. Nothing is written until **Apply**, which makes every change as one
//! `Edit::Batch` (one undo). Pure: the viewer holds a `Pass` and draws from it.

use mezzotint_core::edits::Edit;
use mezzotint_core::labels::Rated;
use mezzotint_core::text::plural;
use std::collections::HashMap;

/// A picture: (gallery folder, file).
pub type Id = (String, String);

/// What the owner decided for one picture. A field left `None` changes nothing.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Mark {
    /// Move to the Trash: the other marks are then left out of the edit.
    pub trash: bool,
    pub star: Option<bool>,
    pub rating: Option<u8>,
    pub tags: Option<Vec<String>>,
}

/// What the pass would change, for the top bar and the card.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Summary {
    pub trash: usize,
    pub starred: usize,
    pub unstarred: usize,
    pub rated: usize,
    pub tagged: usize,
    /// Pictures with any change.
    pub changed: usize,
}

/// One pass over pictures, in the order they show.
#[derive(Clone, Debug)]
pub struct Pass {
    pub order: Vec<Id>,
    marks: HashMap<Id, Mark>,
    /// Which indexes were shown so far: End or a strip click skips ahead without showing those between.
    shown: Vec<bool>,
}

impl Pass {
    #[must_use]
    pub fn new(order: Vec<Id>) -> Self {
        let mut shown = vec![false; order.len()];
        // the first always shows
        if let Some(first) = shown.first_mut() {
            *first = true;
        }
        Pass {
            order,
            marks: HashMap::new(),
            shown,
        }
    }

    /// Index `i` was shown.
    pub fn saw(&mut self, i: usize) {
        if let Some(s) = self.shown.get_mut(i) {
            *s = true;
        }
    }

    /// How many pictures were shown.
    #[must_use]
    pub fn seen(&self) -> usize {
        self.shown.iter().filter(|s| **s).count()
    }

    /// **Keep going**: the first picture not shown yet, else the last.
    #[must_use]
    pub fn resume_at(&self) -> usize {
        self.shown
            .iter()
            .position(|s| !s)
            .unwrap_or(self.order.len().saturating_sub(1))
    }

    /// Changes the mark of `id`; a mark left empty is dropped.
    fn edit_mark(&mut self, id: &Id, f: impl FnOnce(&mut Mark)) {
        let mut m = self.marks.remove(id).unwrap_or_default();
        f(&mut m);
        if m != Mark::default() {
            self.marks.insert(id.clone(), m);
        }
    }

    /// **Move to Trash**: on, or off again.
    pub fn toggle_trash(&mut self, id: &Id) {
        self.edit_mark(id, |m| m.trash = !m.trash);
    }

    /// **Keep**: no longer for the Trash; the other marks stay.
    pub fn keep(&mut self, id: &Id) {
        self.edit_mark(id, |m| m.trash = false);
    }

    /// A star to `on`; back to what the picture had (`was`) is no change.
    pub fn set_star(&mut self, id: &Id, on: bool, was: bool) {
        self.edit_mark(id, |m| m.star = (on != was).then_some(on));
    }

    /// A rating of `n` (0 clears); back to what the picture had (`was`) is no change.
    pub fn set_rating(&mut self, id: &Id, n: u8, was: u8) {
        self.edit_mark(id, |m| m.rating = (n != was).then_some(n));
    }

    /// The tags the tag editor's Done left.
    pub fn set_tags(&mut self, id: &Id, tags: Vec<String>) {
        self.edit_mark(id, |m| m.tags = Some(tags));
    }

    #[must_use]
    pub fn mark(&self, id: &Id) -> Option<&Mark> {
        self.marks.get(id)
    }

    /// Any mark at all.
    #[must_use]
    pub fn any(&self) -> bool {
        !self.marks.is_empty()
    }

    /// The galleries the marks are in.
    #[must_use]
    pub fn marked_galleries(&self) -> std::collections::BTreeSet<String> {
        self.marks.keys().map(|(g, _)| g.clone()).collect()
    }

    /// Drops the marks on pictures `listed` says are gone (one that left the library meanwhile): **Apply** changes
    /// the rest rather than failing whole.
    pub fn retain_listed(&mut self, listed: impl Fn(&Id) -> bool) {
        self.marks.retain(|id, _| listed(id));
    }

    /// The marks in the pass's order.
    fn marked(&self) -> impl Iterator<Item = (&Id, &Mark)> {
        self.order.iter().filter_map(|id| self.marks.get(id).map(|m| (id, m)))
    }

    #[must_use]
    pub fn summary(&self) -> Summary {
        let mut s = Summary::default();
        for (_, m) in self.marked() {
            s.changed += 1;
            if m.trash {
                s.trash += 1;
                continue;
            }
            match m.star {
                Some(true) => s.starred += 1,
                Some(false) => s.unstarred += 1,
                None => {}
            }
            s.rated += usize::from(m.rating.is_some());
            s.tagged += usize::from(m.tags.is_some());
        }
        s
    }

    /// Every change as one batch: stars, ratings, tags, then the Trash (a picture for the Trash carries nothing
    /// else). `None` when nothing changes.
    #[must_use]
    pub fn edit(&self) -> Option<Edit> {
        let (mut stars, mut ratings, mut tags, mut trash) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for ((g, f), m) in self.marked() {
            if m.trash {
                trash.push((g.clone(), f.clone()));
                continue;
            }
            if let Some(on) = m.star {
                stars.push((g.clone(), f.clone(), on));
            }
            if let Some(n) = m.rating {
                ratings.push((Rated::Picture(f.clone()), n));
            }
            if let Some(t) = &m.tags {
                tags.push((g.clone(), f.clone(), t.clone()));
            }
        }
        let mut parts = Vec::new();
        if !stars.is_empty() {
            parts.push(Edit::Stars(stars));
        }
        if !ratings.is_empty() {
            parts.push(Edit::Ratings(ratings));
        }
        if !tags.is_empty() {
            parts.push(Edit::PictureTags(tags));
        }
        if !trash.is_empty() {
            parts.push(Edit::SetAside(trash));
        }
        (!parts.is_empty()).then_some(Edit::Batch(parts))
    }

    /// The toast's and the undo entry's words.
    #[must_use]
    pub fn label(&self) -> String {
        format!(
            "Changed {} you went through",
            plural(self.summary().changed, "picture", "pictures")
        )
    }
}

impl Summary {
    /// What would change, a line each, the non-zero ones only: the card's lines, and the top bar's counts.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        [
            (self.trash, "to move to the Trash"),
            (self.starred, "to star"),
            (self.unstarred, "to unstar"),
            (self.rated, "to rate"),
            (self.tagged, "to tag"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect()
    }
}

/// The card's title.
#[must_use]
pub fn card_title(seen: usize, n: usize) -> String {
    format!("You went through {seen} of {}", plural(n, "picture", "pictures"))
}

#[cfg(test)]
mod tests {
    use super::{Id, Pass, Summary};
    use mezzotint_core::edits::Edit;
    use mezzotint_core::labels::Rated;

    fn id(f: &str) -> Id {
        ("g".into(), f.into())
    }

    fn pass(n: usize) -> Pass {
        Pass::new((0..n).map(|i| id(&format!("{i}.png"))).collect())
    }

    #[test]
    fn edit_order_and_parts() {
        let mut p = pass(4);
        assert_eq!(p.edit(), None, "nothing changed");
        p.set_rating(&id("2.png"), 4, 0);
        p.toggle_trash(&id("3.png"));
        p.set_tags(&id("1.png"), vec!["sky".into()]);
        p.set_star(&id("0.png"), true, false);
        assert_eq!(
            p.edit(),
            Some(Edit::Batch(vec![
                Edit::Stars(vec![("g".into(), "0.png".into(), true)]),
                Edit::Ratings(vec![(Rated::Picture("2.png".into()), 4)]),
                Edit::PictureTags(vec![("g".into(), "1.png".into(), vec!["sky".into()])]),
                Edit::SetAside(vec![("g".into(), "3.png".into())]),
            ]))
        );
        // a picture for the Trash carries nothing else
        let mut p = pass(2);
        p.set_star(&id("0.png"), true, false);
        p.set_rating(&id("0.png"), 3, 0);
        p.toggle_trash(&id("0.png"));
        assert_eq!(
            p.edit(),
            Some(Edit::Batch(vec![Edit::SetAside(vec![("g".into(), "0.png".into())])]))
        );
        // Keep takes the Trash mark off and the others come back
        p.keep(&id("0.png"));
        assert_eq!(
            p.edit(),
            Some(Edit::Batch(vec![
                Edit::Stars(vec![("g".into(), "0.png".into(), true)]),
                Edit::Ratings(vec![(Rated::Picture("0.png".into()), 3)]),
            ]))
        );
    }

    #[test]
    fn star_back_to_was_clears() {
        let mut p = pass(1);
        p.set_star(&id("0.png"), false, true);
        assert_eq!(p.mark(&id("0.png")).and_then(|m| m.star), Some(false));
        p.set_star(&id("0.png"), true, true);
        assert_eq!(p.mark(&id("0.png")), None, "an empty mark goes");
        p.set_rating(&id("0.png"), 2, 2);
        assert_eq!(p.mark(&id("0.png")), None);
        p.toggle_trash(&id("0.png"));
        p.toggle_trash(&id("0.png"));
        assert!(!p.any());
    }

    #[test]
    fn summary_counts() {
        let mut p = pass(6);
        p.set_star(&id("0.png"), true, false);
        p.set_star(&id("1.png"), false, true);
        p.set_rating(&id("1.png"), 5, 0);
        p.set_tags(&id("2.png"), vec![]);
        p.toggle_trash(&id("3.png"));
        p.set_star(&id("3.png"), true, false);
        assert_eq!(
            p.summary(),
            Summary {
                trash: 1,
                starred: 1,
                unstarred: 1,
                rated: 1,
                tagged: 1,
                changed: 4,
            }
        );
        assert_eq!(
            p.summary().lines(),
            [
                "1 to move to the Trash",
                "1 to star",
                "1 to unstar",
                "1 to rate",
                "1 to tag"
            ]
        );
        assert_eq!(Summary::default().lines(), Vec::<String>::new());
        assert_eq!(super::card_title(1, 1), "You went through 1 of 1 picture");
        for i in 0..6 {
            p.saw(i);
        }
        p.saw(9);
        assert_eq!((p.seen(), p.resume_at()), (6, 5), "all shown: the last");
    }

    #[test]
    fn seen_counts_only_what_showed() {
        let mut p = pass(10);
        assert_eq!((p.seen(), p.resume_at()), (1, 1), "the first shows at the start");
        p.saw(1);
        p.saw(2);
        // End, then a strip click back: the pictures skipped weren't seen
        p.saw(9);
        p.saw(5);
        assert_eq!(p.seen(), 5);
        assert_eq!(p.resume_at(), 3, "Keep going: the first one skipped");
        assert_eq!(
            super::card_title(p.seen(), p.order.len()),
            "You went through 5 of 10 pictures"
        );
        assert_eq!(Pass::new(Vec::new()).seen(), 0);
    }

    #[test]
    fn retain_listed_drops_the_gone() {
        let mut p = pass(3);
        p.set_star(&id("0.png"), true, false);
        p.toggle_trash(&id("1.png"));
        p.set_rating(&id("2.png"), 3, 0);
        assert_eq!(p.marked_galleries().into_iter().collect::<Vec<_>>(), ["g"]);
        p.retain_listed(|i| i.1 != "1.png");
        assert_eq!(p.summary().changed, 2);
        assert_eq!(p.summary().trash, 0);
        assert_eq!(p.label(), "Changed 2 pictures you went through");
        p.retain_listed(|_| false);
        assert_eq!(p.edit(), None, "nothing left: nothing to apply");
    }

    #[test]
    fn label_plural() {
        let mut p = pass(1200);
        p.toggle_trash(&id("0.png"));
        assert_eq!(p.label(), "Changed 1 picture you went through");
        for i in 1..1200 {
            p.toggle_trash(&id(&format!("{i}.png")));
        }
        assert_eq!(p.label(), "Changed 1,200 pictures you went through");
    }
}
