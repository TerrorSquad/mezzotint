//! A first-party example plugin (M24): an exporter writing each chosen gallery as contact sheets, PNG pages of small
//! pictures with their numbers under the gallery's title, through `export.write` and nothing else. PNG only: no
//! small pure-Rust PDF writer was worth the size. Built by `tools/plugin-examples.sh`.

use std::io::Cursor;

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};

/// A page: A4 at 150 dpi.
pub const PAGE_WIDTH: u32 = 1240;
pub const PAGE_HEIGHT: u32 = 1754;
pub const MARGIN: u32 = 48;
pub const COLUMNS: u32 = 4;
pub const GAP: u32 = 24;
/// The built-in font is 8 x 8, drawn at twice that.
pub const SCALE: u32 = 2;
pub const GLYPH: u32 = 8 * SCALE;
/// Room above the grid for the title, and under each picture for its label.
pub const TITLE_HEIGHT: u32 = GLYPH * 2;
pub const LABEL_HEIGHT: u32 = GLYPH + 8;
/// At most this many pages per gallery, so a huge gallery can't fill the folder.
pub const MAX_PAGES: u32 = 200;

const PAPER: Rgb<u8> = Rgb([255, 255, 255]);
const INK: Rgb<u8> = Rgb([32, 32, 32]);

/// Where things go on a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub columns: u32,
    pub rows: u32,
    /// One cell: the picture's box plus its label underneath.
    pub cell_width: u32,
    pub cell_height: u32,
}

/// A cell on a page: the page number (from 0) and the picture box's top-left corner and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub page: u32,
    pub x: u32,
    pub y: u32,
    pub size: u32,
}

impl Grid {
    /// The grid for the page constants: square picture boxes, as many rows as fit.
    #[must_use]
    pub fn new(page_width: u32, page_height: u32, columns: u32) -> Grid {
        let columns = columns.max(1);
        let inner = page_width.saturating_sub(2 * MARGIN);
        let cell_width = (inner.saturating_sub(GAP * (columns - 1)) / columns).max(1);
        let cell_height = cell_width + LABEL_HEIGHT;
        let room = page_height.saturating_sub(2 * MARGIN + TITLE_HEIGHT) + GAP;
        let rows = (room / (cell_height + GAP)).max(1);
        Grid {
            columns,
            rows,
            cell_width,
            cell_height,
        }
    }

    #[must_use]
    pub fn per_page(&self) -> u32 {
        self.columns * self.rows
    }

    /// How many pages `count` pictures take (none take none).
    #[must_use]
    pub fn pages(&self, count: u32) -> u32 {
        count.div_ceil(self.per_page())
    }

    /// Where picture `index` goes.
    #[must_use]
    pub fn cell(&self, index: u32) -> Cell {
        let on_page = index % self.per_page();
        let (row, column) = (on_page / self.columns, on_page % self.columns);
        Cell {
            page: index / self.per_page(),
            x: MARGIN + column * (self.cell_width + GAP),
            y: MARGIN + TITLE_HEIGHT + row * (self.cell_height + GAP),
            size: self.cell_width,
        }
    }
}

/// A `width` x `height` picture scaled to fit a `size` square, keeping its shape (never up, never to zero).
#[must_use]
pub fn fit(width: u32, height: u32, size: u32) -> (u32, u32) {
    if width <= size && height <= size {
        return (width.max(1), height.max(1));
    }
    let scale = |a: u32, b: u32| u32::try_from(u64::from(a) * u64::from(size) / u64::from(b)).unwrap_or(size);
    if width >= height {
        (size, scale(height, width).max(1))
    } else {
        (scale(width, height).max(1), size)
    }
}

/// `text` cut to `max` characters, ending in "..." when cut; anything the font lacks becomes '?'.
#[must_use]
pub fn label(text: &str, max: usize) -> String {
    let plain: Vec<char> = text
        .chars()
        .map(|c| if c == ' ' || c.is_ascii_graphic() { c } else { '?' })
        .collect();
    if plain.len() <= max {
        return plain.into_iter().collect();
    }
    let keep = max.saturating_sub(3);
    plain[..keep].iter().collect::<String>() + &"..."[..max.min(3)]
}

/// A page's file name: `<gallery number>-<title slug>-p<page>.png`, always a plain name.
#[must_use]
pub fn page_name(gallery: usize, title: &str, page: u32) -> String {
    let mut slug: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while slug.contains("--") {
        slug = slug.replace("--", "-");
    }
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        format!("{gallery:03}-p{:03}.png", page + 1)
    } else {
        format!("{gallery:03}-{slug}-p{:03}.png", page + 1)
    }
}

/// Draws `text` at (`x`, `y`) in the built-in font, clipped to the page.
pub fn draw_text(page: &mut RgbImage, x: u32, y: u32, text: &str) {
    use font8x8::UnicodeFonts as _;
    for (i, c) in (0u32..).zip(text.chars()) {
        let glyph = font8x8::BASIC_FONTS.get(c).unwrap_or([0; 8]);
        for (row, bits) in (0u32..).zip(glyph) {
            for column in 0..8u32 {
                if bits & (1 << column) == 0 {
                    continue;
                }
                for (dx, dy) in (0..SCALE).flat_map(|dx| (0..SCALE).map(move |dy| (dx, dy))) {
                    let px = x + (i * 8 + column) * SCALE + dx;
                    let py = y + row * SCALE + dy;
                    if px < page.width() && py < page.height() {
                        page.put_pixel(px, py, INK);
                    }
                }
            }
        }
    }
}

/// A blank page with the title on it.
#[must_use]
pub fn blank_page(title: &str, page: u32, pages: u32) -> RgbImage {
    let mut sheet = RgbImage::from_pixel(PAGE_WIDTH, PAGE_HEIGHT, PAPER);
    let heading = format!("{title} ({}/{pages})", page + 1);
    let max = ((PAGE_WIDTH - 2 * MARGIN) / GLYPH) as usize;
    draw_text(&mut sheet, MARGIN, MARGIN, &label(&heading, max));
    sheet
}

/// Puts one picture, scaled down, centred in its cell with its label underneath.
pub fn place(sheet: &mut RgbImage, grid: &Grid, index: u32, picture: &DynamicImage, text: &str) {
    let cell = grid.cell(index);
    let (w, h) = fit(picture.width(), picture.height(), cell.size);
    let small = picture.resize_exact(w, h, FilterType::Triangle).to_rgb8();
    let x = cell.x + (cell.size - w) / 2;
    let y = cell.y + (cell.size - h) / 2;
    image::imageops::replace(sheet, &small, i64::from(x), i64::from(y));
    let text = label(text, (cell.size / GLYPH) as usize);
    let width = u32::try_from(text.len()).unwrap_or(0) * GLYPH;
    draw_text(
        sheet,
        cell.x + cell.size.saturating_sub(width) / 2,
        cell.y + cell.size + 6,
        &text,
    );
}

/// A page as PNG bytes.
///
/// # Errors
/// When the encoder fails.
pub fn png(sheet: &RgbImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    sheet
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

// The component's side: bindings and the hook, built for wasm32 only (native builds run the tests below).
#[cfg(target_arch = "wasm32")]
mod plugin {
    // wit-bindgen's generated lifting code trips it.
    #![allow(clippy::same_length_and_capacity)]

    use exports::stillroom::plugin::exporter;
    use exports::stillroom::plugin::importer::{self, NewGallery};
    use exports::stillroom::plugin::picture_action::{self, Target};
    use stillroom::plugin::types::{Error, Gallery};
    use stillroom::plugin::{export, library, pictures};

    use super::{COLUMNS, Grid, MAX_PAGES, PAGE_HEIGHT, PAGE_WIDTH, blank_page, page_name, place, png};

    wit_bindgen::generate!({
        path: "../../../crates/stillroom-plugins/wit",
        world: "plugin",
    });

    fn why(e: Error) -> String {
        format!("{e:?}")
    }

    struct ContactSheet;

    impl exporter::Guest for ContactSheet {
        fn run(exporter: String, galleries: Vec<Gallery>) -> Result<(), String> {
            if exporter != "contact-sheet-png" {
                return Err(format!("no exporter {exporter}"));
            }
            let grid = Grid::new(PAGE_WIDTH, PAGE_HEIGHT, COLUMNS);
            for (g, &gallery) in galleries.iter().enumerate() {
                let info = library::describe_gallery(gallery).map_err(why)?;
                let list = library::pictures(gallery).map_err(why)?;
                let count = u32::try_from(list.len())
                    .unwrap_or(u32::MAX)
                    .min(MAX_PAGES * grid.per_page());
                let pages = grid.pages(count);
                let mut sheet = None;
                for (i, picture) in (0..count).zip(list) {
                    let page = grid.cell(i).page;
                    let current = sheet.get_or_insert_with(|| blank_page(&info.title, page, pages));
                    // A picture that won't decode leaves its cell empty but keeps its number.
                    if let Ok(decoded) = image::load_from_memory(&pictures::read(picture.handle).map_err(why)?) {
                        place(current, &grid, i, &decoded, &(i + 1).to_string());
                    }
                    if (i + 1) % grid.per_page() == 0 || i + 1 == count {
                        let done = sheet.take().expect("a page in progress");
                        export::write(&page_name(g + 1, &info.title, page), &png(&done)?).map_err(why)?;
                    }
                }
            }
            Ok(())
        }
    }

    // The world asks every plugin for all three hooks; this one offers only an exporter.
    impl picture_action::Guest for ContactSheet {
        fn run(action: String, _: Target) -> Result<(), String> {
            Err(format!("no action {action}"))
        }
    }

    impl importer::Guest for ContactSheet {
        fn run(importer: String) -> Result<Vec<NewGallery>, String> {
            Err(format!("no importer {importer}"))
        }
    }

    // The world asks every plugin for every hook; this one reads no site.
    impl exports::stillroom::plugin::site::Guest for ContactSheet {
        fn read(
            site: String,
            _: String,
            _: Vec<exports::stillroom::plugin::site::Page>,
        ) -> Result<exports::stillroom::plugin::site::SiteAnswer, String> {
            Err(format!("no site {site}"))
        }
    }

    export!(ContactSheet);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_grid_fits_inside_the_margins() {
        let grid = Grid::new(PAGE_WIDTH, PAGE_HEIGHT, COLUMNS);
        assert_eq!(grid.columns, 4);
        assert!(grid.rows >= 4, "{grid:?}");
        let last = grid.cell(grid.per_page() - 1);
        assert_eq!(last.page, 0);
        assert!(last.x + last.size <= PAGE_WIDTH - MARGIN);
        assert!(last.y + grid.cell_height <= PAGE_HEIGHT - MARGIN);
        let next = grid.cell(grid.per_page());
        assert_eq!((next.page, next.x, next.y), (1, MARGIN, MARGIN + TITLE_HEIGHT));
    }

    #[test]
    fn cells_run_left_to_right_then_down() {
        let grid = Grid::new(PAGE_WIDTH, PAGE_HEIGHT, 3);
        let (a, b, d) = (grid.cell(0), grid.cell(1), grid.cell(3));
        assert_eq!(a.y, b.y);
        assert_eq!(b.x, a.x + grid.cell_width + GAP);
        assert_eq!((d.x, d.y), (a.x, a.y + grid.cell_height + GAP));
    }

    #[test]
    fn pages_round_up() {
        let grid = Grid::new(PAGE_WIDTH, PAGE_HEIGHT, COLUMNS);
        let n = grid.per_page();
        assert_eq!(grid.pages(0), 0);
        assert_eq!(grid.pages(1), 1);
        assert_eq!(grid.pages(n), 1);
        assert_eq!(grid.pages(n + 1), 2);
    }

    #[test]
    fn a_tiny_page_still_has_one_cell() {
        let grid = Grid::new(10, 10, 0);
        assert_eq!((grid.columns, grid.rows), (1, 1));
    }

    #[test]
    fn fit_keeps_the_shape_and_never_enlarges() {
        assert_eq!(fit(4000, 3000, 200), (200, 150));
        assert_eq!(fit(1000, 4000, 200), (50, 200));
        assert_eq!(fit(100, 50, 200), (100, 50));
        assert_eq!(fit(10_000, 1, 200), (200, 1));
        assert_eq!(fit(0, 0, 200), (1, 1));
    }

    #[test]
    fn labels_are_cut_and_plain() {
        assert_eq!(label("12", 5), "12");
        assert_eq!(label("A long title here", 10), "A long ...");
        assert_eq!(label("Café", 10), "Caf?");
        assert_eq!(label("abcdef", 2), "..");
    }

    #[test]
    fn page_names_are_plain_files() {
        assert_eq!(
            page_name(1, "Summer: 2024 / Beach", 0),
            "001-summer-2024-beach-p001.png"
        );
        assert_eq!(page_name(12, "..", 2), "012-p003.png");
        assert_eq!(page_name(3, "Été", 0), "003-t-p001.png");
        let long = page_name(1, &"x".repeat(200), 0);
        assert!(long.len() < 60 && !long.contains('/') && !long.starts_with('.'));
    }

    #[test]
    fn a_page_draws_and_encodes() {
        let grid = Grid::new(PAGE_WIDTH, PAGE_HEIGHT, COLUMNS);
        let mut sheet = blank_page("Title", 0, 1);
        let picture = DynamicImage::ImageRgb8(RgbImage::from_pixel(600, 300, Rgb([200, 0, 0])));
        place(&mut sheet, &grid, 0, &picture, "1");
        let cell = grid.cell(0);
        assert_eq!(
            *sheet.get_pixel(cell.x + cell.size / 2, cell.y + cell.size / 2),
            Rgb([200, 0, 0])
        );
        assert_eq!(
            *sheet.get_pixel(cell.x + cell.size / 2, cell.y + 2),
            PAPER,
            "letterboxed"
        );
        let ink = (MARGIN..MARGIN + GLYPH).any(|y| (MARGIN..MARGIN + 5 * GLYPH).any(|x| *sheet.get_pixel(x, y) == INK));
        assert!(ink, "the title is drawn");
        let back = image::load_from_memory(&png(&sheet).expect("png")).expect("decode");
        assert_eq!((back.width(), back.height()), (PAGE_WIDTH, PAGE_HEIGHT));
    }
}
