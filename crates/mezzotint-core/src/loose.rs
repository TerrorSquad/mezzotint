//! A picture opened from outside the library ("Open with", ADR 0042): its folder's pictures and their bytes, for the
//! plain viewer. Nothing here writes anything or follows a link; a folder is read only when the owner opened a
//! picture in it.

use crate::import::{MAX_PICTURE_BYTES, max_files};
use crate::send::VIEWABLE;
use std::cmp::Ordering;
use std::io;
use std::path::{Path, PathBuf};

/// The pictures of `of`'s folder that the plain viewer steps through, and where `of` is among them: regular files with
/// a `VIEWABLE` extension, no hidden files and no links, in natural order ("2" before "10"), at most `max_files()`
/// (a window round `of` when there are more). `of` itself must be one of them.
pub fn folder(of: &Path) -> io::Result<(Vec<PathBuf>, usize)> {
    let name = of.file_name().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let dir = of.parent().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        // the entry's own type: a link is a link, never what it points at
        if !entry.file_type()?.is_file() {
            continue;
        }
        let n = entry.file_name();
        if viewable(Path::new(&n)) {
            names.push(n);
        }
    }
    names.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()).then_with(|| a.cmp(b)));
    let at = names
        .iter()
        .position(|n| n == name)
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    // over the cap, the pictures round `of` stay
    let cap = max_files();
    let start = at.saturating_sub(cap / 2).min(names.len().saturating_sub(cap));
    let shown = names.iter().skip(start).take(cap).map(|n| dir.join(n)).collect();
    Ok((shown, at - start))
}

/// Not hidden, with an extension the viewer reads.
fn viewable(name: &Path) -> bool {
    let visible = !name.as_os_str().to_string_lossy().starts_with('.');
    let ext = name.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    visible && ext.is_some_and(|e| VIEWABLE.contains(&e.as_str()))
}

/// A picture's bytes: opened without following a link and without waiting (a FIFO put in its place can't hang the
/// viewer), regular files only, at most `MAX_PICTURE_BYTES` (a bigger one is refused, never half read). The error
/// never names the file.
pub fn read_picture(path: &Path) -> io::Result<Vec<u8>> {
    crate::carried::read_capped(path, MAX_PICTURE_BYTES)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("bigger than {} MB", MAX_PICTURE_BYTES >> 20),
        )
    })
}

/// File names as people sort them: runs of digits by their number, the rest by letter, case aside.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut run = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        run.push(c);
                    }
                    run
                };
                let (x, y) = (take(&mut a), take(&mut b));
                // by value without parsing (no overflow): leading zeros aside, the longer run is the bigger number
                let (tx, ty) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                let by_value = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
                if by_value != Ordering::Equal {
                    return by_value;
                }
            }
            (Some(x), Some(y)) => {
                let by_letter = x.to_lowercase().cmp(y.to_lowercase());
                if by_letter != Ordering::Equal {
                    return by_letter;
                }
                a.next();
                b.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::natural_cmp;
    use std::cmp::Ordering;

    #[test]
    fn natural_order() {
        let mut names = ["img10.png", "IMG2.png", "img1.png", "a.png", "img02.png", "b10", "b9z"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            ["a.png", "b9z", "b10", "img1.png", "IMG2.png", "img02.png", "img10.png"]
        );
        assert_eq!(natural_cmp("x", "x"), Ordering::Equal);
        assert_eq!(
            natural_cmp("x99999999999999999999999", "x100000000000000000000000"),
            Ordering::Less
        );
    }
}
