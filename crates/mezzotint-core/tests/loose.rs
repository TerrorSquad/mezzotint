//! A picture opened from outside the library (`loose.rs`, ADR 0042): its folder listed for the plain viewer, and its
//! bytes read without following a link, waiting on a pipe or reading past the cap.
#![allow(clippy::unwrap_used)]

use mezzotint_core::import::{MAX_PICTURE_BYTES, TEST_MAX_FILES};
use mezzotint_core::loose::{folder, read_picture};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

fn touch(dir: &Path, names: &[&str]) {
    for n in names {
        std::fs::write(dir.join(n), b"x").unwrap();
    }
}

fn names(listed: &[PathBuf]) -> Vec<String> {
    listed
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn folder_lists_viewable_in_natural_order() {
    let d = tempfile::tempdir().unwrap();
    touch(
        d.path(),
        &["p10.jpg", "p2.PNG", "p1.webp", "cover.gif", "scan.jxl", "a.jpeg"],
    );
    let (listed, at) = folder(&d.path().join("p2.PNG")).unwrap();
    assert_eq!(
        names(&listed),
        ["a.jpeg", "cover.gif", "p1.webp", "p2.PNG", "p10.jpg", "scan.jxl"]
    );
    assert_eq!(at, 3);
    assert!(listed.iter().all(|p| p.parent() == Some(d.path())), "full paths");
    // over the cap, the pictures round the one opened
    TEST_MAX_FILES.store(2, Ordering::SeqCst);
    let (listed, at) = folder(&d.path().join("p10.jpg")).unwrap();
    TEST_MAX_FILES.store(0, Ordering::SeqCst);
    assert_eq!(names(&listed), ["p2.PNG", "p10.jpg"]);
    assert_eq!(at, 1);
}

#[test]
fn folder_skips_hidden_links_and_videos() {
    let d = tempfile::tempdir().unwrap();
    touch(d.path(), &["a.png", ".hidden.png", "clip.mp4", "notes.txt", "noext"]);
    std::fs::create_dir(d.path().join("sub.png")).unwrap();
    std::os::unix::fs::symlink(d.path().join("a.png"), d.path().join("link.png")).unwrap();
    let (listed, at) = folder(&d.path().join("a.png")).unwrap();
    assert_eq!((names(&listed), at), (vec!["a.png".to_string()], 0));
    // a link, or a file that isn't listed, opens nothing
    assert!(folder(&d.path().join("link.png")).is_err());
    assert!(folder(&d.path().join("clip.mp4")).is_err());
    assert!(folder(&d.path().join("gone.png")).is_err());
}

#[test]
fn read_picture_refuses_fifo_and_link() {
    let d = tempfile::tempdir().unwrap();
    let real = d.path().join("a.png");
    std::fs::write(&real, b"picture").unwrap();
    assert_eq!(read_picture(&real).unwrap(), b"picture");
    let link = d.path().join("link.png");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(read_picture(&link).is_err(), "a link isn't followed");
    assert!(read_picture(d.path()).is_err(), "a folder isn't a picture");
    let fifo = d.path().join("pipe.png");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(read_picture(&fifo).is_err()));
    assert!(
        rx.recv_timeout(Duration::from_secs(5)).expect("never waits on a pipe"),
        "a pipe is refused"
    );
}

#[test]
fn read_picture_caps_size() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("big.png");
    let f = std::fs::File::create(&path).unwrap();
    // sparse: no 128 MiB written
    f.set_len(MAX_PICTURE_BYTES as u64).unwrap();
    assert_eq!(
        read_picture(&path).unwrap().len(),
        MAX_PICTURE_BYTES,
        "the cap itself reads"
    );
    f.set_len(MAX_PICTURE_BYTES as u64 + 1).unwrap();
    let e = read_picture(&path).unwrap_err();
    assert!(!e.to_string().contains("big.png"), "{e}");
}
