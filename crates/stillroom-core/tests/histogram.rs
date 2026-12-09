//! The details panel's histogram and aspect ratio (ADR 0024).

use image::{Rgba, RgbaImage};
use stillroom_core::histogram::{BINS, aspect, bins, luma, sqrt_heights};
use stillroom_core::query::{Shape, shape_of};

#[test]
fn bins_count_every_opaque_pixel() {
    let mut img = RgbaImage::from_pixel(10, 10, Rgba([255, 0, 0, 255]));
    img.put_pixel(0, 0, Rgba([0, 128, 255, 200]));
    let b = bins(&img);
    for channel in [&b.r, &b.g, &b.b, &b.luma] {
        assert_eq!(channel.iter().sum::<u32>(), 100);
    }
    assert_eq!(b.r[BINS - 1], 99);
    assert_eq!(b.r[0], 1);
    assert_eq!(b.g[128 >> 2], 1);
    assert_eq!(b.b[BINS - 1], 1);
}

#[test]
fn luma_rec709() {
    assert_eq!(luma(0, 0, 0), 0);
    assert_eq!(luma(255, 255, 255), 255);
    assert_eq!(luma(255, 0, 0), 54); // 0.2126 * 255 = 54.2
    assert_eq!(luma(0, 255, 0), 182); // 0.7152 * 255 = 182.4
    assert_eq!(luma(0, 0, 255), 18); // 0.0722 * 255 = 18.4
    let b = bins(&RgbaImage::from_pixel(1, 1, Rgba([0, 255, 0, 255])));
    assert_eq!(b.luma[182 >> 2], 1);
}

#[test]
fn clipping_shares() {
    let mut img = RgbaImage::from_pixel(10, 10, Rgba([100, 100, 100, 255]));
    for x in 0..3 {
        img.put_pixel(x, 0, Rgba([0, 0, 0, 255]));
    }
    for x in 0..2 {
        img.put_pixel(x, 1, Rgba([255, 255, 255, 255]));
    }
    let b = bins(&img);
    assert!((b.clipped_dark - 0.03).abs() < 1e-6, "{}", b.clipped_dark);
    assert!((b.clipped_light - 0.02).abs() < 1e-6, "{}", b.clipped_light);
    let none = bins(&RgbaImage::from_pixel(2, 2, Rgba([0, 0, 0, 0])));
    assert!(none.clipped_dark.abs() < f32::EPSILON && none.clipped_light.abs() < f32::EPSILON);
}

#[test]
fn transparent_skipped() {
    let mut img = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0]));
    img.put_pixel(1, 1, Rgba([10, 20, 30, 1]));
    let b = bins(&img);
    assert_eq!(b.luma.iter().sum::<u32>(), 1);
    assert_eq!(b.r[10 >> 2], 1);
}

#[test]
fn heights_on_a_square_root_scale() {
    let mut counts = [0; BINS];
    counts[0] = 400;
    counts[1] = 100;
    let h = sqrt_heights(&counts, 80.0);
    assert!((h[0] - 80.0).abs() < 1e-4);
    assert!((h[1] - 40.0).abs() < 1e-4);
    assert!(h[2].abs() < f32::EPSILON);
    assert!(sqrt_heights(&[0; BINS], 80.0).iter().all(|h| h.abs() < f32::EPSILON));
}

#[test]
fn aspect_names_within_one_percent() {
    for (w, h, name) in [
        (6000, 4000, Some("3:2")),
        (1920, 1080, Some("16:9")),
        (1366, 768, Some("16:9")),
        (1000, 1371, None),
        (1080, 1920, Some("9:16")),
        (1000, 1000, Some("1:1")),
        (2520, 1080, Some("21:9")),
        (1280, 1024, Some("5:4")),
    ] {
        assert_eq!(aspect(w, h).name, name, "{w}x{h}");
    }
    let a = aspect(6000, 4000);
    assert_eq!(a.reduced, (3, 2));
    assert!((a.ratio - 1.5).abs() < 1e-6);
    assert_eq!(a.label(), "3:2");
    assert_eq!(aspect(1000, 1371).label(), "0.73:1");
    assert_eq!(aspect(1370, 1000).label(), "1.37:1");
}

#[test]
fn aspect_zero_safe() {
    for (w, h) in [(0, 0), (0, 10), (10, 0)] {
        let a = aspect(w, h);
        assert_eq!(a.name, None);
        assert_eq!(a.shape, None);
        assert!(a.ratio.abs() < f32::EPSILON);
    }
    let a = aspect(u32::MAX, 1);
    assert_eq!(a.reduced, (u32::MAX, 1));
    assert_eq!(a.shape, Some(Shape::Panorama));
}

#[test]
fn shape_shared_with_filter() {
    for (w, h) in [
        (1000, 1000),
        (1101, 1000),
        (800, 1000),
        (2000, 1000),
        (1100, 1000),
        (6000, 4000),
        (1, 3),
    ] {
        assert_eq!(aspect(w, h).shape, shape_of(w, h), "{w}x{h}");
    }
    assert_eq!(aspect(1920, 1080).shape, Some(Shape::Landscape));
}
