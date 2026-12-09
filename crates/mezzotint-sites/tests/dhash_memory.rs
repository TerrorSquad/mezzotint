//! How much memory hashing a big picture takes: the decoded picture plus 8-bit grey, never a float copy of it.
//! Its own test binary, because it counts every allocation the process makes.

// The counting allocator is the one place unsafe is needed: it forwards to the system allocator.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;
static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: forwards to the system allocator, only counting the sizes.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = NOW.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
        PEAK.fetch_max(now, Ordering::SeqCst);
        // SAFETY: the caller's layout, passed on as it came.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        NOW.fetch_sub(layout.size(), Ordering::SeqCst);
        // SAFETY: allocated above with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn a_big_picture_takes_a_few_bytes_a_pixel() {
    let (w, h) = (4000u32, 3000u32);
    let pixels = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x / 97) as u8, (y / 89) as u8, ((x ^ y) / 61) as u8])
    });
    let picture = image::DynamicImage::ImageRgb8(pixels);
    for format in [image::ImageFormat::Png, image::ImageFormat::Jpeg] {
        let mut bytes = Vec::new();
        picture
            .write_to(&mut std::io::Cursor::new(&mut bytes), format)
            .expect("encoded");
        let before = NOW.load(Ordering::SeqCst);
        PEAK.store(before, Ordering::SeqCst);
        mezzotint_sites::dhash::dhash(&bytes).expect("hashed");
        let per_pixel = (PEAK.load(Ordering::SeqCst) - before) as f64 / f64::from(w * h);
        println!("{format:?}: {per_pixel:.2} bytes a pixel at the peak");
        // 3 for the decoded RGB, 1 for grey, a little for the decoder; a float copy would be 16 more
        assert!(per_pixel < 5.0, "{format:?}: {per_pixel:.2} bytes a pixel");
    }
}
