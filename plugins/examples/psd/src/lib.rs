//! A first-party example plugin (M25): a decoder for Photoshop files. A PSD saved with "Maximize compatibility" (the
//! default) carries the flattened picture beside its layers; this reads that composite through the `psd` crate
//! (MIT OR Apache-2.0) and hands it back as RGBA. Layers are never composited here, and the file is stored as it
//! came. Built by `tools/plugin-examples.sh`.

/// A PSD (version 1) by its header: `8BPS`, then version 1. A PSB (version 2) is declined.
#[must_use]
pub fn is_psd(head: &[u8]) -> bool {
    head.starts_with(b"8BPS\x00\x01")
}

/// The flattened picture: width, height and RGBA rows.
///
/// # Errors
/// When the file isn't a PSD the crate reads, or holds no composite.
pub fn composite(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if !is_psd(bytes) {
        return Err("not a Photoshop file".into());
    }
    let psd = psd::Psd::from_bytes(bytes).map_err(|e| e.to_string())?;
    let (width, height) = (psd.width(), psd.height());
    let rgba = psd.rgba();
    let want = u64::from(width) * u64::from(height) * 4;
    if rgba.len() as u64 != want {
        return Err("the flattened picture is cut short".into());
    }
    Ok((width, height, rgba))
}

// The component's side: bindings and hooks, built for wasm32 only (native builds run the tests below).
#[cfg(target_arch = "wasm32")]
mod plugin {
    // wit-bindgen's generated lifting code trips it.
    #![allow(clippy::same_length_and_capacity)]

    use exports::stillroom::plugin::decoder::{self, Image};
    use exports::stillroom::plugin::exporter;
    use exports::stillroom::plugin::importer::{self, NewGallery};
    use exports::stillroom::plugin::picture_action::{self, Target};
    use stillroom::plugin::types::Gallery;

    wit_bindgen::generate!({
        path: "../../../crates/stillroom-plugins/wit",
        world: "plugin-decoder",
    });

    struct Psd;

    impl decoder::Guest for Psd {
        fn probe(format: String, head: Vec<u8>) -> bool {
            format == "psd" && super::is_psd(&head)
        }

        // The composite is what the file holds: `max-side` is left to the host's resize.
        fn decode(format: String, bytes: Vec<u8>, _max_side: Option<u32>) -> Result<Image, String> {
            if format != "psd" {
                return Err(format!("no decoder {format}"));
            }
            let (width, height, rgba) = super::composite(&bytes)?;
            Ok(Image { width, height, rgba })
        }
    }

    // The world's other hooks: this plugin offers none of them.
    impl picture_action::Guest for Psd {
        fn run(action: String, _: Target) -> Result<(), String> {
            Err(format!("no action {action}"))
        }
    }

    impl importer::Guest for Psd {
        fn run(importer: String) -> Result<Vec<NewGallery>, String> {
            Err(format!("no importer {importer}"))
        }
    }

    impl exporter::Guest for Psd {
        fn run(exporter: String, _: Vec<Gallery>) -> Result<(), String> {
            Err(format!("no exporter {exporter}"))
        }
    }

    // The world asks every plugin for every hook; this one reads no site.
    impl exports::stillroom::plugin::site::Guest for Psd {
        fn read(
            site: String,
            _: String,
            _: Vec<exports::stillroom::plugin::site::Page>,
        ) -> Result<exports::stillroom::plugin::site::SiteAnswer, String> {
            Err(format!("no site {site}"))
        }
    }

    export!(Psd);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny RGB PSD, 8 bits a channel, raw image data, no layers: `width` x `height` of one colour.
    fn tiny_psd(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"8BPS");
        b.extend_from_slice(&1u16.to_be_bytes()); // version
        b.extend_from_slice(&[0; 6]); // reserved
        b.extend_from_slice(&3u16.to_be_bytes()); // channels
        b.extend_from_slice(&height.to_be_bytes());
        b.extend_from_slice(&width.to_be_bytes());
        b.extend_from_slice(&8u16.to_be_bytes()); // depth
        b.extend_from_slice(&3u16.to_be_bytes()); // RGB
        b.extend_from_slice(&0u32.to_be_bytes()); // colour mode data
        b.extend_from_slice(&0u32.to_be_bytes()); // image resources
        b.extend_from_slice(&0u32.to_be_bytes()); // layer and mask information
        b.extend_from_slice(&0u16.to_be_bytes()); // raw image data
        for c in rgb {
            b.extend(std::iter::repeat_n(c, (width * height) as usize));
        }
        b
    }

    #[test]
    fn composite_of_a_tiny_psd() {
        let (w, h, rgba) = composite(&tiny_psd(3, 2, [10, 20, 30])).unwrap();
        assert_eq!((w, h), (3, 2));
        assert_eq!(rgba.len(), 3 * 2 * 4);
        assert_eq!(&rgba[..4], &[10, 20, 30, 255]);
    }

    #[test]
    fn not_a_psd_is_an_error() {
        assert!(composite(b"\x89PNG\r\n\x1a\n").is_err());
        assert!(!is_psd(b"8BPS\x00\x02"));
    }
}
