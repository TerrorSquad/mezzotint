//! The decode caps every picture from outside is held to, in one place: the image crate's decoders
//! (`download::prepare::open`) and JPEG XL's (`jxl.rs`) both read them.

/// The most pixels one picture may have (the reference's `limitInputPixels`).
pub(crate) const MAX_PIXELS: u64 = 1_000_000_000;

/// The most one decode may allocate: a picture near `MAX_PIXELS` would otherwise take gigabytes (sharp streams, a
/// full decode here holds every pixel), and a hostile header could take the process down.
pub(crate) const MAX_ALLOC: u64 = 2 << 30;
