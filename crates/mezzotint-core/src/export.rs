//! Exporting a gallery (ADR 0016): its pictures, plain, named by position (`0001.jpg`) so any reader keeps the
//! order, into a new folder or a ZIP / CBZ of stored entries, in a folder the owner picked. The one place plain
//! pictures leave the library on purpose: the window warns about it for an encrypted library. It never overwrites:
//! the copy is written under `<name>.part` and renamed to a free name only when complete.

use crate::library::OpenLibrary;
use crate::paths::LibraryError;
use crate::stored::{each_plain, stored_size};
use crate::verify::Progress;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Folder,
    Zip,
    /// A ZIP that comic readers open as a book.
    Cbz,
}

impl Format {
    fn ext(self) -> &'static str {
        match self {
            Format::Folder => "",
            Format::Zip => ".zip",
            Format::Cbz => ".cbz",
        }
    }
}

/// The most bytes a title takes in a file name: file systems cap a name at 255 bytes, not characters, and room is
/// left for " 12" and ".cbz.part".
const TITLE_BYTES: usize = 200;

/// A title as a file name on any system: no separators or reserved characters, no leading or trailing dots or
/// spaces, at most `TITLE_BYTES` bytes of UTF-8 (cut at a character's edge); empty becomes `fallback`.
fn file_title(title: &str, fallback: &str) -> String {
    let mut cleaned = String::new();
    for c in title.chars() {
        let c = if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
            '_'
        } else {
            c
        };
        if cleaned.len() + c.len_utf8() > TITLE_BYTES {
            break;
        }
        cleaned.push(c);
    }
    let cleaned = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned.to_string()
    }
}

/// Why a folder inside the library can't take an export.
pub const INSIDE_LIBRARY: &str = "that folder is inside the library; pick one outside it";

fn taken(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn real(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn stopped() -> LibraryError {
    std::io::Error::new(std::io::ErrorKind::Interrupted, "the export was stopped").into()
}

impl OpenLibrary {
    /// Whether `path` (a folder, or a file to be made: its parent counts) is inside the library's data or galleries
    /// folder: plain copies and exports never go there.
    #[must_use]
    pub fn holds(&self, path: &Path) -> bool {
        let at = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        let d = real(at);
        // a file that is there is itself one of the library's if it is inside
        let d = match path.file_name() {
            Some(name) if !path.is_dir() => d.join(name),
            _ => d,
        };
        [&self.paths().data_dir, &self.paths().images_dir]
            .into_iter()
            .any(|p| d.starts_with(real(p)))
    }

    /// The gallery's pictures in gallery order (hidden ones left out), plain, named `0001.<ext>`…, into a new folder
    /// or `<title>.zip` / `.cbz` (stored entries, ZIP64 when needed) under `dest`: a free name, written to `.part`
    /// and renamed; never overwrites. Returns the path made. A stop (an `Interrupted` error) leaves nothing behind.
    /// A `dest` inside the library (or holding it) is refused: plain copies never land in it. With `sidecars` a
    /// folder export also holds a `<picture>.xmp` for each picture that carries tags, a rating, a star or a source,
    /// and a `gallery.xmp`, in plain XMP (ZIP and CBZ have none). Hide and safe marks are never written.
    pub fn export(
        &self,
        gallery: &str,
        dest: &Path,
        format: Format,
        sidecars: bool,
        progress: &Progress,
    ) -> Result<PathBuf, LibraryError> {
        if !dest.is_dir() {
            return Err(LibraryError::NotFound(dest.to_path_buf()));
        }
        // inside the library is refused (plain copies would land among sealed files); a folder holding the
        // library (the home folder, a drive) is fine: the copy goes beside it, not into it
        if self.holds(dest) {
            return Err(std::io::Error::other(INSIDE_LIBRARY).into());
        }
        self.sync_gallery(gallery)?;
        let pictures = self.pictures(gallery)?;
        let title = self
            .galleries()?
            .into_iter()
            .find(|g| g.name == gallery)
            .map_or_else(|| gallery.to_string(), |g| g.title);
        let base = file_title(&title, gallery);
        let (to, part) = (1..=u32::MAX)
            .map(|n| {
                let name = if n == 1 { base.clone() } else { format!("{base} {n}") };
                let to = dest.join(format!("{name}{}", format.ext()));
                let part = dest.join(format!("{name}{}.part", format.ext()));
                (to, part)
            })
            .find(|(to, part)| !taken(to) && !taken(part))
            .expect("some name is free");
        progress
            .total
            .store(pictures.len(), std::sync::atomic::Ordering::SeqCst);
        let width = pictures.len().to_string().len().max(4);
        let names: Vec<(String, PathBuf)> = pictures
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let ext = p.file.rsplit('.').next().unwrap_or("img");
                Ok((format!("{:0width$}.{ext}", i + 1), self.picture_path(gallery, &p.file)?))
            })
            .collect::<Result<_, LibraryError>>()?;
        let xmp = if sidecars && format == Format::Folder {
            self.sidecar_files(gallery, &pictures, &names)?
        } else {
            Vec::new()
        };
        // made new here, so everything removed below is this call's own
        let written = match format {
            Format::Folder => {
                crate::fsio::create_dir(&part)?;
                self.write_folder(&part, &names, &xmp, progress)
            }
            Format::Zip | Format::Cbz => {
                // through `fsio`, so a test can make the drive fail mid-export (M32 Task 12)
                let f = crate::fsio::open(&part, std::fs::OpenOptions::new().write(true).create_new(true))?;
                self.write_zip(f, &names, progress)
            }
        };
        if let Err(e) = written.and_then(|()| Ok(crate::trash::rename_new(&part, &to)?)) {
            let _ = if format == Format::Folder {
                std::fs::remove_dir_all(&part)
            } else {
                std::fs::remove_file(&part)
            };
            return Err(e);
        }
        Ok(to)
    }

    /// The XMP files of a folder export, as (file name, text): one per exported picture that carries something, then
    /// the gallery's. Pictures left out of the export (set aside, hidden) have none.
    fn sidecar_files(
        &self,
        gallery: &str,
        pictures: &[crate::gallery::Picture],
        names: &[(String, PathBuf)],
    ) -> Result<Vec<(String, String)>, LibraryError> {
        use crate::sidecars::{GalleryCarried, PictureCarried, write_gallery_xmp, write_picture_xmp};
        let tags = self.picture_tags(gallery)?;
        let ratings = self.picture_ratings()?;
        let mut out = Vec::new();
        for (p, (name, _)) in pictures.iter().zip(names) {
            let carried = PictureCarried {
                tags: tags.get(&p.file).cloned().unwrap_or_default(),
                rating: ratings.get(&p.file).copied().unwrap_or(0),
                starred: p.starred,
                // the page only: a picture's own file address would come back from an import as its page, and
                // Open the source page would open the bare picture
                source: p.page.clone(),
            };
            if let Some(text) = write_picture_xmp(&carried) {
                out.push((format!("{name}.xmp"), text));
            }
        }
        if let Some(g) = self.galleries()?.into_iter().find(|g| g.name == gallery) {
            let rating = self.gallery_labels()?.get(gallery).map_or(0, |l| l.0);
            // the title the owner gave it, not the folder name a gallery is shown under when it has none
            let meta =
                crate::organise::read_object(&self.paths().images_dir.join(gallery).join("gallery.json"), self.key())?;
            let carried = GalleryCarried {
                title: meta
                    .get("title")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(String::from),
                tags: g.tags,
                note: g.note.filter(|n| !n.is_empty()),
                rating,
                source: g.sources.into_iter().next(),
            };
            if !carried.is_empty() {
                out.push(("gallery.xmp".to_string(), write_gallery_xmp(&carried)));
            }
        }
        Ok(out)
    }

    fn write_folder(
        &self,
        part: &Path,
        names: &[(String, PathBuf)],
        xmp: &[(String, String)],
        progress: &Progress,
    ) -> Result<(), LibraryError> {
        for (name, src) in names {
            if progress.stopped() {
                return Err(stopped());
            }
            let file = crate::fsio::open(
                &part.join(name),
                std::fs::OpenOptions::new().write(true).create_new(true),
            )?;
            let mut out = BufWriter::new(file);
            each_plain(src, self.key(), |b| out.write_all(b))?;
            out.into_inner()
                .map_err(std::io::IntoInnerError::into_error)?
                .sync_all()?;
            progress.step();
        }
        for (name, text) in xmp {
            if progress.stopped() {
                return Err(stopped());
            }
            let mut file = crate::fsio::open(
                &part.join(name),
                std::fs::OpenOptions::new().write(true).create_new(true),
            )?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        Ok(())
    }

    fn write_zip(
        &self,
        file: crate::fsio::Out,
        names: &[(String, PathBuf)],
        progress: &Progress,
    ) -> Result<(), LibraryError> {
        let zip_err = |e: zip::result::ZipError| LibraryError::from(std::io::Error::other(e));
        let mut zip = zip::ZipWriter::new(BufWriter::new(file));
        for (name, src) in names {
            if progress.stopped() {
                return Err(stopped());
            }
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .large_file(stored_size(src)? >= u64::from(u32::MAX));
            zip.start_file(name.as_str(), options).map_err(zip_err)?;
            each_plain(src, self.key(), |b| zip.write_all(b))?;
            progress.step();
        }
        let out = zip.finish().map_err(zip_err)?;
        out.into_inner()
            .map_err(std::io::IntoInnerError::into_error)?
            .sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::file_title;

    #[test]
    fn file_title_table() {
        for (title, out) in [
            ("Summer 2024", "Summer 2024"),
            ("a/b\\c:d", "a_b_c_d"),
            ("  .hidden. ", "hidden"),
            ("...", "g"),
            ("", "g"),
            ("line\nbreak", "line_break"),
        ] {
            assert_eq!(file_title(title, "g"), out, "{title:?}");
        }
        assert_eq!(file_title(&"x".repeat(300), "g").len(), 200);
        // cut by bytes, at a character's edge: 3-byte CJK, 4-byte emoji
        let cjk = file_title(&"写真".repeat(100), "g");
        assert!(cjk.len() <= 200 && cjk.len() > 196, "{}", cjk.len());
        assert!(cjk.chars().all(|c| c == '写' || c == '真'));
        let emoji = file_title(&"🌸".repeat(100), "g");
        assert_eq!(emoji.len(), 200);
        assert_eq!(emoji.chars().count(), 50);
        let mixed = file_title(&format!("{}🌸", "x".repeat(198)), "g");
        assert_eq!(mixed, "x".repeat(198), "an emoji that doesn't fit whole is left out");
    }
}
