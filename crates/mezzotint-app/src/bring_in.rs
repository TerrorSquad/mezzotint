//! Drop to import, paste to bring in (M46 decision 5, ADR 0040): picture files dropped on the main area, or a picture
//! pasted on a grid, read into memory and made one edit. Pure but for `split` and `read_pictures`, which read the
//! dropped paths (off the UI thread). The bytes stay in memory: no temporary file, and no path is recorded or shown.

use mezzotint_core::edits::{Edit, PictureBytes};
use mezzotint_core::import::{MAX_PICTURE_BYTES, picture_mime};
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// The most picture files one drop reads; more is a folder's job (Import).
pub const MAX_FILES: usize = 200;
/// The most bytes one drop reads in all.
pub const MAX_TOTAL: u64 = 512 << 20;

/// The new gallery's title for a pasted picture.
pub const PASTED_TITLE: &str = "Pasted picture";
/// The title when the dropped files' folder has no name to give (the root of a disk).
pub const DROPPED_TITLE: &str = "Dropped pictures";

/// More than one drop takes: `MAX_FILES` files, or `MAX_TOTAL` bytes.
pub const TOO_MANY: &str = "Too many to drop at once: use Import for a folder.";
/// Folders dropped while an import runs: its rows stay, and the folders wait.
pub const IMPORT_RUNNING: &str = "An import is running: drop the folders again once it ends.";
/// A paste on a grid with nothing it can bring in.
pub const NOTHING_TO_PASTE: &str = "The clipboard holds no picture or address.";
/// A paste on a grid of more text than an arrival takes (`send::MAX_TEXT`).
pub const TOO_MUCH_TEXT: &str = "That's too much text to paste: at most 1 MiB.";
/// Said after a new gallery's toast while Safe mode hides it, as after any import.
pub const SAFE_MODE_HIDES: &str = "Safe mode hides it until you mark it safe.";

/// A drop over the caps: nothing was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooMany;

/// Where the pictures came from, for the toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Came {
    Dropped,
    Pasted,
}

/// The dropped paths as (folders, files). A path that is neither (gone since, a socket) is left out.
#[must_use]
pub fn split(paths: &[PathBuf]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut dirs, mut files) = (Vec::new(), Vec::new());
    for p in paths {
        match std::fs::metadata(p) {
            Ok(m) if m.is_dir() => dirs.push(p.clone()),
            Ok(m) if m.is_file() => files.push(p.clone()),
            _ => {}
        }
    }
    (dirs, files)
}

/// The pictures among `paths`, read whole into memory, and how many files were left out (not a picture Mezzotint
/// reads, bigger than `MAX_PICTURE_BYTES`, or unreadable). Refused whole, before anything is read, past `MAX_FILES`
/// files or `MAX_TOTAL` bytes.
pub fn read_pictures(paths: &[PathBuf]) -> Result<(Vec<PictureBytes>, usize), TooMany> {
    if paths.len() > MAX_FILES {
        return Err(TooMany);
    }
    // the sizes first, so a drop over the cap reads nothing
    let sizes: Vec<Option<u64>> = paths
        .iter()
        .map(|p| {
            std::fs::metadata(p)
                .ok()
                .filter(std::fs::Metadata::is_file)
                .map(|m| m.len())
        })
        .collect();
    let total: u64 = sizes.iter().flatten().filter(|&&n| n <= MAX_PICTURE_BYTES as u64).sum();
    if total > MAX_TOTAL {
        return Err(TooMany);
    }
    let (mut pictures, mut left_out) = (Vec::new(), 0);
    for (p, size) in paths.iter().zip(sizes) {
        match size
            .filter(|&n| n <= MAX_PICTURE_BYTES as u64)
            .and_then(|_| read_capped(p))
        {
            Some(bytes) if picture_mime(&bytes).is_some() => pictures.push(PictureBytes::new(bytes)),
            _ => left_out += 1,
        }
    }
    Ok((pictures, left_out))
}

/// A file's bytes, at most the cap and one more (a file that grew past it since is left out).
fn read_capped(p: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(p)
        .and_then(|f| f.take(MAX_PICTURE_BYTES as u64 + 1).read_to_end(&mut bytes))
        .ok()?;
    (bytes.len() <= MAX_PICTURE_BYTES).then_some(bytes)
}

/// A pasted picture's bytes, when they are a picture Mezzotint reads (and not over the cap).
#[must_use]
pub fn pasted_picture(bytes: &[u8]) -> Option<PictureBytes> {
    (bytes.len() <= MAX_PICTURE_BYTES && picture_mime(bytes).is_some()).then(|| PictureBytes::new(bytes.to_vec()))
}

/// The dropped files' gallery title: the name of the first one's folder, as Import names a gallery by its folder.
#[must_use]
pub fn title_for(files: &[PathBuf]) -> String {
    files
        .first()
        .and_then(|f| f.parent())
        .and_then(Path::file_name)
        .map(|n| n.to_string_lossy().trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| DROPPED_TITLE.to_string())
}

/// The one edit: into `on` (the gallery on screen), else a new gallery titled `title`.
#[must_use]
pub fn edit_for(on: Option<&str>, title: &str, pictures: Vec<PictureBytes>) -> Edit {
    match on {
        Some(gallery) => Edit::AddPictures {
            gallery: gallery.to_string(),
            pictures,
            after: None,
        },
        None => Edit::Imported {
            title: title.to_string(),
            tags: Vec::new(),
            pictures,
        },
    }
}

/// "3 files left out: they aren't pictures Mezzotint reads."
#[must_use]
pub fn left_out_text(n: usize) -> String {
    if n == 1 {
        "1 file left out: it isn't a picture Mezzotint reads.".to_string()
    } else {
        format!("{n} files left out: they aren't pictures Mezzotint reads.")
    }
}

/// The undo entry's words for `n` pictures brought in, imperative and with no period, as every edit's label is read
/// in "Undone: …", "Redone: …" and "Couldn't …": "Add 3 pictures to this gallery".
#[must_use]
pub fn done_label(came: Came, into_gallery: bool, n: usize) -> String {
    match (into_gallery, came) {
        (true, _) if n == 1 => "Add 1 picture to this gallery".to_string(),
        (true, _) => format!("Add {n} pictures to this gallery"),
        (false, Came::Dropped) if n == 1 => "Add a gallery from the dropped picture".to_string(),
        (false, Came::Dropped) => "Add a gallery from the dropped pictures".to_string(),
        (false, Came::Pasted) => "Add a gallery from the pasted picture".to_string(),
    }
}

/// The toast for `n` pictures brought in, a sentence saying what was done: into the gallery on screen, or as a new
/// gallery, with the files left out and, for a new gallery in Safe mode, that it is hidden.
#[must_use]
pub fn done_text(came: Came, into_gallery: bool, n: usize, left_out: usize, safe_mode: bool) -> String {
    let label = done_label(came, into_gallery, n);
    // "Add …" said as done: "Added …."
    let mut text = format!("Added{}.", label.strip_prefix("Add").unwrap_or(&label));
    if left_out > 0 {
        text.push(' ');
        text.push_str(&left_out_text(left_out));
    }
    if safe_mode && !into_gallery {
        text.push(' ');
        text.push_str(SAFE_MODE_HIDES);
    }
    text
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{Came, MAX_FILES, TooMany, done_label, done_text, edit_for, read_pictures, split, title_for};
    use mezzotint_core::edits::Edit;
    use std::path::PathBuf;

    fn png() -> Vec<u8> {
        let img = image::RgbImage::from_pixel(4, 4, image::Rgb([10, 20, 30]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn reads_pictures_and_counts_the_rest() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            d.path().join("a.png"),
            d.path().join("notes.txt"),
            d.path().join("gone.png"),
        );
        std::fs::write(&a, png()).unwrap();
        std::fs::write(&b, "hello").unwrap();
        let (pictures, left_out) = read_pictures(&[a, b, c]).unwrap();
        assert_eq!((pictures.len(), left_out), (1, 2));
    }

    #[test]
    fn too_many_files_read_nothing() {
        let paths: Vec<PathBuf> = (0..=MAX_FILES)
            .map(|i| PathBuf::from(format!("/nowhere/{i}.png")))
            .collect();
        assert_eq!(read_pictures(&paths).err(), Some(TooMany));
    }

    #[test]
    fn split_and_title() {
        let d = tempfile::tempdir().unwrap();
        let trip = d.path().join("Trip");
        std::fs::create_dir(&trip).unwrap();
        let f = trip.join("a.png");
        std::fs::write(&f, png()).unwrap();
        let (dirs, files) = split(&[trip.clone(), f.clone(), d.path().join("gone")]);
        assert_eq!((dirs, files.clone()), (vec![trip], vec![f]));
        assert_eq!(title_for(&files), "Trip");
        assert_eq!(title_for(&[PathBuf::from("/a.png")]), super::DROPPED_TITLE);
    }

    #[test]
    fn edit_and_words() {
        assert!(matches!(edit_for(Some("g1"), "x", vec![]), Edit::AddPictures { gallery, .. } if gallery == "g1"));
        assert!(matches!(edit_for(None, "Trip", vec![]), Edit::Imported { title, .. } if title == "Trip"));
        assert_eq!(
            done_text(Came::Dropped, false, 3, 2, false),
            "Added a gallery from the dropped pictures. 2 files left out: they aren't pictures Mezzotint reads."
        );
        assert_eq!(
            done_text(Came::Dropped, true, 3, 0, true),
            "Added 3 pictures to this gallery."
        );
        assert_eq!(
            done_text(Came::Pasted, false, 1, 0, true),
            "Added a gallery from the pasted picture. Safe mode hides it until you mark it safe."
        );
        // the undo entry's words read in "Undone: …" and "Couldn't …": imperative, no period
        assert_eq!(done_label(Came::Dropped, true, 3), "Add 3 pictures to this gallery");
        assert_eq!(done_label(Came::Dropped, true, 1), "Add 1 picture to this gallery");
        assert_eq!(
            done_label(Came::Dropped, false, 2),
            "Add a gallery from the dropped pictures"
        );
        assert_eq!(
            done_label(Came::Pasted, false, 1),
            "Add a gallery from the pasted picture"
        );
    }
}
