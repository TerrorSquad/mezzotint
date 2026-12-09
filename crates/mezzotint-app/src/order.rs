//! A gallery's picture orders. Pure, so it's tested without a window.

use mezzotint_core::gallery::Picture;
use std::borrow::Borrow;
use std::cmp::Reverse;

/// Its word in `views.json` (a gallery's own sort) is the lowercase name: `gallery`, `newest`, `bytes`, `pixels`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PictureSort {
    #[default]
    Gallery,
    Newest,
    Bytes,
    Pixels,
}

impl PictureSort {
    pub const ALL: [PictureSort; 4] = [Self::Gallery, Self::Newest, Self::Bytes, Self::Pixels];

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Gallery => "Gallery order",
            Self::Newest => "Newest first",
            Self::Bytes => "Largest file first",
            Self::Pixels => "Highest resolution first",
        }
    }

    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.label() == label)
    }
}

/// Indexes into `list`: the starred ones only when `starred_only`, then largest (or newest) first. The sort is
/// stable, so equals keep gallery order, and a missing size counts as 0. Takes
/// pictures or references to them, so a grid holding `(gallery, Picture)` pairs needn't clone them.
#[must_use]
pub fn sort_pictures<P: Borrow<Picture>>(list: &[P], sort: PictureSort, starred_only: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..list.len())
        .filter(|&i| !starred_only || list[i].borrow().starred)
        .collect();
    let key = |i: usize| -> i128 {
        let p = list[i].borrow();
        match sort {
            PictureSort::Gallery => 0,
            PictureSort::Newest => i128::from(p.mtime_ms),
            PictureSort::Bytes => i128::from(p.bytes),
            PictureSort::Pixels => i128::from(p.width.unwrap_or(0)) * i128::from(p.height.unwrap_or(0)),
        }
    };
    if sort != PictureSort::Gallery {
        order.sort_by_key(|&i| Reverse(key(i)));
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(file: &str, bytes: u64, size: Option<(u32, u32)>, mtime_ms: i64, starred: bool) -> Picture {
        Picture {
            file: file.into(),
            width: size.map(|s| s.0),
            height: size.map(|s| s.1),
            bytes,
            starred,
            hidden: false,
            mtime_ms,
            src: None,
            page: None,
        }
    }

    #[test]
    fn picture_sorts() {
        let list = [
            pic("a", 100, Some((10, 10)), 5, false),
            pic("b", 300, None, 9, true),
            pic("c", 100, Some((20, 5)), 9, true),
            pic("d", 300, Some((1, 1)), 1, false),
            pic("e", 0, Some((0, 7)), 5, true),
        ];
        let files = |order: Vec<usize>| -> Vec<&str> { order.into_iter().map(|i| list[i].file.as_str()).collect() };
        assert_eq!(
            files(sort_pictures(&list, PictureSort::Gallery, false)),
            ["a", "b", "c", "d", "e"]
        );
        // ties keep gallery order
        assert_eq!(
            files(sort_pictures(&list, PictureSort::Newest, false)),
            ["b", "c", "a", "e", "d"]
        );
        assert_eq!(
            files(sort_pictures(&list, PictureSort::Bytes, false)),
            ["b", "d", "a", "c", "e"]
        );
        // b has no size: 0, as e's 0×7, both after d's 1×1
        assert_eq!(
            files(sort_pictures(&list, PictureSort::Pixels, false)),
            ["a", "c", "d", "b", "e"]
        );
        assert_eq!(files(sort_pictures(&list, PictureSort::Gallery, true)), ["b", "c", "e"]);
        assert_eq!(files(sort_pictures(&list, PictureSort::Bytes, true)), ["b", "c", "e"]);
        let refs: Vec<&Picture> = list.iter().collect();
        assert_eq!(
            files(sort_pictures(&refs, PictureSort::Pixels, false)),
            ["a", "c", "d", "b", "e"]
        );
    }

    #[test]
    fn sort_labels_round_trip() {
        for s in PictureSort::ALL {
            assert_eq!(PictureSort::from_label(s.label()), Some(s));
        }
    }
}
