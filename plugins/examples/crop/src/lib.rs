//! A first-party example plugin (M24): two picture actions, "Crop to square" (the largest centred square) and "Trim
//! borders" (cut away an even-coloured edge). Each adds the result to the picture's own gallery through
//! `add-picture`, so it is one undoable edit and the original stays. Built by `tools/plugin-examples.sh`.

use std::io::Cursor;

use image::{DynamicImage, ImageFormat};

/// A rectangle inside a picture, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// The largest square centred in a `width` x `height` picture (an odd leftover pixel goes to the right or bottom).
#[must_use]
pub fn centre_square(width: u32, height: u32) -> Rect {
    let side = width.min(height);
    Rect {
        x: (width - side) / 2,
        y: (height - side) / 2,
        width: side,
        height: side,
    }
}

/// How far a channel may stray from the border colour and still count as border (JPEG noise).
pub const TOLERANCE: u8 = 16;

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= TOLERANCE)
}

/// What is left after cutting away rows and columns that are all the top-left pixel's colour, from each edge.
/// `None` when there is nothing to trim, or when the whole picture is that colour.
#[must_use]
pub fn trim_rect(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Option<Rect> {
    if width == 0 || height == 0 {
        return None;
    }
    let border = pixel(0, 0);
    let row_plain = |y: u32| (0..width).all(|x| near(pixel(x, y), border));
    let col_plain = |x: u32, top: u32, bottom: u32| (top..bottom).all(|y| near(pixel(x, y), border));
    let top = (0..height).find(|&y| !row_plain(y))?;
    let bottom = (top..height).rev().find(|&y| !row_plain(y))? + 1;
    let left = (0..width).find(|&x| !col_plain(x, top, bottom))?;
    let right = (left..width).rev().find(|&x| !col_plain(x, top, bottom))? + 1;
    let rect = Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    };
    (rect.width != width || rect.height != height).then_some(rect)
}

/// The new picture's name hint and format: a JPEG stays a JPEG, anything else becomes a PNG.
#[must_use]
pub fn output_for(kind: &str, stem: &str) -> (String, ImageFormat) {
    if kind.eq_ignore_ascii_case("jpeg") || kind.eq_ignore_ascii_case("jpg") {
        (format!("{stem}.jpg"), ImageFormat::Jpeg)
    } else {
        (format!("{stem}.png"), ImageFormat::Png)
    }
}

/// The picture in `format`.
///
/// # Errors
/// When the encoder fails.
pub fn encode(picture: &DynamicImage, format: ImageFormat) -> Result<Vec<u8>, String> {
    let picture = if format == ImageFormat::Jpeg {
        // JPEG has no alpha: write the colour channels only.
        DynamicImage::ImageRgb8(picture.to_rgb8())
    } else {
        picture.clone()
    };
    let mut out = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut out), format)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

// The component's side: bindings and hooks, built for wasm32 only (native builds run the tests above).
#[cfg(target_arch = "wasm32")]
mod plugin {
    // wit-bindgen's generated lifting code trips it.
    #![allow(clippy::same_length_and_capacity)]

    use exports::stillroom::plugin::exporter;
    use exports::stillroom::plugin::importer::{self, NewGallery};
    use exports::stillroom::plugin::picture_action::{self, Target};
    use image::{DynamicImage, GenericImageView};
    use stillroom::plugin::types::{Error, Gallery};
    use stillroom::plugin::{library, pictures, write};

    use super::{Rect, centre_square, encode, output_for, trim_rect};

    wit_bindgen::generate!({
        path: "../../../crates/stillroom-plugins/wit",
        world: "plugin",
    });

    fn why(e: Error) -> String {
        format!("{e:?}")
    }

    /// Crops each picture to the rectangle `pick` chooses and adds it to its gallery. A picture `pick` leaves alone
    /// (already square, no border) adds nothing.
    fn crop_each(pictures: &[u64], stem: &str, pick: impl Fn(&DynamicImage) -> Option<Rect>) -> Result<(), String> {
        for &p in pictures {
            let info = library::describe_picture(p).map_err(why)?;
            let bytes = pictures::read(p).map_err(why)?;
            let picture = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
            drop(bytes);
            let Some(r) = pick(&picture) else { continue };
            let cropped = picture.crop_imm(r.x, r.y, r.width, r.height);
            let (name, format) = output_for(&info.kind, stem);
            write::add_picture(info.gallery, &encode(&cropped, format)?, &name).map_err(why)?;
        }
        Ok(())
    }

    struct Crop;

    impl picture_action::Guest for Crop {
        fn run(action: String, target: Target) -> Result<(), String> {
            let Target::Pictures(pictures) = target else {
                return Err("this action works on pictures".into());
            };
            match action.as_str() {
                "crop-square" => crop_each(&pictures, "square", |p| {
                    let r = centre_square(p.width(), p.height());
                    (r.width != p.width() || r.height != p.height()).then_some(r)
                }),
                "trim-borders" => crop_each(&pictures, "trimmed", |p| {
                    trim_rect(p.width(), p.height(), |x, y| p.get_pixel(x, y).0)
                }),
                _ => Err(format!("no action {action}")),
            }
        }
    }

    // The world asks every plugin for all three hooks; this one offers only actions.
    impl importer::Guest for Crop {
        fn run(importer: String) -> Result<Vec<NewGallery>, String> {
            Err(format!("no importer {importer}"))
        }
    }

    impl exporter::Guest for Crop {
        fn run(exporter: String, _: Vec<Gallery>) -> Result<(), String> {
            Err(format!("no exporter {exporter}"))
        }
    }

    // The world asks every plugin for every hook; this one reads no site.
    impl exports::stillroom::plugin::site::Guest for Crop {
        fn read(
            site: String,
            _: String,
            _: Vec<exports::stillroom::plugin::site::Page>,
        ) -> Result<exports::stillroom::plugin::site::SiteAnswer, String> {
            Err(format!("no site {site}"))
        }
    }

    export!(Crop);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centre_square_of_landscape_portrait_and_square() {
        assert_eq!(
            centre_square(400, 300),
            Rect {
                x: 50,
                y: 0,
                width: 300,
                height: 300
            }
        );
        assert_eq!(
            centre_square(300, 401),
            Rect {
                x: 0,
                y: 50,
                width: 300,
                height: 300
            }
        );
        assert_eq!(
            centre_square(7, 7),
            Rect {
                x: 0,
                y: 0,
                width: 7,
                height: 7
            }
        );
        assert_eq!(
            centre_square(1, 0),
            Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0
            }
        );
    }

    /// A white picture with a black block at `inner`.
    fn framed(inner: Rect) -> impl Fn(u32, u32) -> [u8; 4] {
        move |x, y| {
            let inside = x >= inner.x && x < inner.x + inner.width && y >= inner.y && y < inner.y + inner.height;
            if inside { [0, 0, 0, 255] } else { [255, 255, 255, 255] }
        }
    }

    #[test]
    fn trim_finds_the_content() {
        let inner = Rect {
            x: 3,
            y: 5,
            width: 10,
            height: 4,
        };
        assert_eq!(trim_rect(20, 12, framed(inner)), Some(inner));
    }

    #[test]
    fn trim_tolerates_noise_in_the_border() {
        let inner = Rect {
            x: 2,
            y: 2,
            width: 2,
            height: 2,
        };
        let noisy = |x: u32, y: u32| {
            if (2..4).contains(&x) && (2..4).contains(&y) {
                [0, 0, 0, 255]
            } else {
                let n = u8::try_from((x + y) % 10).unwrap_or(0);
                [250 - n, 255, 245 + n, 255]
            }
        };
        assert_eq!(trim_rect(6, 6, noisy), Some(inner));
    }

    #[test]
    fn nothing_to_trim_or_all_border_is_none() {
        let full = Rect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        };
        assert_eq!(trim_rect(8, 8, framed(full)), None, "the content touches every edge");
        assert_eq!(trim_rect(8, 8, |_, _| [9, 9, 9, 255]), None, "one colour");
        assert_eq!(trim_rect(0, 8, |_, _| [0; 4]), None, "empty");
    }

    #[test]
    fn jpeg_stays_jpeg_and_the_rest_become_png() {
        assert_eq!(output_for("jpeg", "square"), ("square.jpg".into(), ImageFormat::Jpeg));
        assert_eq!(output_for("webp", "trimmed"), ("trimmed.png".into(), ImageFormat::Png));
        assert_eq!(output_for("png", "square"), ("square.png".into(), ImageFormat::Png));
    }

    #[test]
    fn crop_and_encode_round_trip() {
        let picture = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(30, 20, image::Rgba([1, 2, 3, 128])));
        let r = centre_square(picture.width(), picture.height());
        let cropped = picture.crop_imm(r.x, r.y, r.width, r.height);
        for format in [ImageFormat::Png, ImageFormat::Jpeg] {
            let back = image::load_from_memory(&encode(&cropped, format).expect("encode")).expect("decode");
            assert_eq!((back.width(), back.height()), (20, 20));
        }
    }
}
