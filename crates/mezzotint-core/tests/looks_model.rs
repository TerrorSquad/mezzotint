//! The look-search model: its pinned download against a local server, its state on disk, and (with
//! `MEZZOTINT_MODEL_DIR` naming a folder holding the four files) the real model's answers.
#![allow(clippy::unwrap_used)]

use mezzotint_core::download::cookies::load;
use mezzotint_core::download::net::{Net, NetConfig, NetError, Timeouts};
use mezzotint_core::download::queue::{Downloads, Env, ModelFetch};
use mezzotint_core::download::settings::read_settings;
use mezzotint_core::download::{Stop, StopWhy};
use mezzotint_core::library::OpenLibrary;
use mezzotint_core::looks::model::{DIR, FILES, Model, ModelState, model_state};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const BODY: &[u8] = b"pinned model bytes, exactly these";

fn sha(b: &[u8]) -> String {
    use sha2::Digest;
    use std::fmt::Write;
    sha2::Sha256::digest(b).iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

fn no_env(_: &str) -> Option<String> {
    None
}

/// The test server's own address gets through; a private one (10.0.0.1) proves the guard.
fn local_only(ip: IpAddr) -> bool {
    ip == IpAddr::V4(Ipv4Addr::LOCALHOST)
}

/// A tiny plain-http server (the `test-http` feature lets loopback through): a file, a wrong file, a too-big one,
/// redirects off https and onto a private address, and one that never finishes.
async fn serve() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = vec![0; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let ok = |body: Vec<u8>| {
                    let mut r = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .into_bytes();
                    r.extend(body);
                    r
                };
                let redirect = |to: &str| {
                    format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .into_bytes()
                };
                let reply = match path.as_str() {
                    "/model.bin" => ok(BODY.to_vec()),
                    "/wrong.bin" => ok(vec![b'x'; BODY.len()]),
                    "/big.bin" => ok([BODY, b"!"].concat()),
                    "/to-http" => redirect("http://example.com/model.bin"),
                    "/to-private" => redirect("https://10.0.0.1/model.bin"),
                    "/slow.bin" => {
                        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", BODY.len());
                        let _ = s.write_all(head.as_bytes()).await;
                        let _ = s.write_all(&BODY[..4]).await;
                        std::future::pending::<()>().await;
                        Vec::new()
                    }
                    _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec(),
                };
                let _ = s.write_all(&reply).await;
            });
        }
    });
    addr
}

struct Setup {
    d: tempfile::TempDir,
    net: Net,
}

fn setup() -> Setup {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = OpenLibrary::open(data, &no_env, None).unwrap();
    let settings = read_settings(lib.paths(), None).unwrap();
    let jar = Arc::new(load(&lib).unwrap());
    let net = Net::new(NetConfig {
        allow: local_only,
        timeouts: Timeouts {
            headers: Duration::from_secs(5),
            idle: Duration::from_secs(5),
        },
        settings: Arc::new(RwLock::new(settings)),
        own_pace: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        jar,
        random: || 0.5,
    })
    .unwrap();
    Setup { d, net }
}

fn nothing_left(dest: &Path) -> bool {
    !dest.exists() && !Path::new(&format!("{}.part", dest.display())).exists()
}

#[tokio::test]
async fn download_only_pinned() {
    let s = setup();
    let addr = serve().await;
    let dest = s.d.path().join("model.bin");
    let progress = AtomicU64::new(0);
    let stop = Stop::new();
    let get = |url: String, bytes: u64| {
        let (net, dest, progress, stop) = (&s.net, &dest, &progress, &stop);
        async move { net.fetch_file(&url, bytes, &sha(BODY), dest, progress, stop).await }
    };
    let n = BODY.len() as u64;
    // plain http off the loopback, and a redirect there, are refused before anything is asked
    let e = get("http://example.com/model.bin".into(), n).await.unwrap_err();
    assert!(matches!(&e, NetError::Blocked(m, _) if m.contains("https")), "{e:?}");
    let e = get(format!("http://{addr}/to-http"), n).await.unwrap_err();
    assert!(matches!(&e, NetError::Blocked(m, _) if m.contains("https")), "{e:?}");
    let e = get(format!("http://{addr}/to-private"), n).await.unwrap_err();
    assert!(
        matches!(&e, NetError::Blocked(m, _) if m.contains("private network")),
        "{e:?}"
    );
    let e = get(format!("http://{addr}/big.bin"), n).await.unwrap_err();
    assert!(matches!(&e, NetError::Network(m) if m.contains("bigger")), "{e:?}");
    assert!(nothing_left(&dest));
}

#[tokio::test]
async fn download_checks_digest() {
    let s = setup();
    let addr = serve().await;
    let dest = s.d.path().join("model.bin");
    let progress = AtomicU64::new(0);
    let n = BODY.len() as u64;
    let stop = Stop::new();
    let e = s
        .net
        .fetch_file(
            &format!("http://{addr}/wrong.bin"),
            n,
            &sha(BODY),
            &dest,
            &progress,
            &stop,
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&e, NetError::Network(m) if m == "The download didn't match; nothing was kept"),
        "{e:?}"
    );
    assert!(nothing_left(&dest));

    progress.store(0, Ordering::SeqCst);
    s.net
        .fetch_file(
            &format!("http://{addr}/model.bin"),
            n,
            &sha(BODY),
            &dest,
            &progress,
            &stop,
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), BODY);
    assert_eq!(progress.load(Ordering::SeqCst), n);
    assert!(!Path::new(&format!("{}.part", dest.display())).exists());

    // a stop part-way leaves nothing in place
    let dest2 = s.d.path().join("slow.bin");
    let stop = Stop::new();
    let progress = AtomicU64::new(0);
    let (url, digest) = (format!("http://{addr}/slow.bin"), sha(BODY));
    let fetch = s.net.fetch_file(&url, n, &digest, &dest2, &progress, &stop);
    let stopper = async {
        while progress.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.stop(StopWhy::Stop);
    };
    let (got, ()) = tokio::join!(fetch, stopper);
    assert_eq!(got, Err(NetError::Stopped));
    assert!(nothing_left(&dest2));
}

#[test]
fn model_state_table() {
    let d = tempfile::tempdir().unwrap();
    let own = d.path();
    assert_eq!(model_state(own), ModelState::Missing);
    let dir = own.join(DIR);
    std::fs::create_dir_all(&dir).unwrap();
    // sparse files of the pinned sizes: instant, and nothing is read
    for f in &FILES[..FILES.len() - 1] {
        std::fs::File::create(dir.join(f.name))
            .unwrap()
            .set_len(f.bytes)
            .unwrap();
    }
    assert_eq!(model_state(own), ModelState::Partial);
    let last = FILES.last().unwrap();
    std::fs::File::create(dir.join(last.name))
        .unwrap()
        .set_len(last.bytes - 1)
        .unwrap();
    assert_eq!(model_state(own), ModelState::Partial, "one file short");
    std::fs::File::create(dir.join(last.name))
        .unwrap()
        .set_len(last.bytes)
        .unwrap();
    assert_eq!(model_state(own), ModelState::Ready);
    // only a piece of the first file: started, so Partial
    let d2 = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d2.path().join(DIR)).unwrap();
    std::fs::write(d2.path().join(DIR).join(format!("{}.part", FILES[0].name)), b"x").unwrap();
    assert_eq!(model_state(d2.path()), ModelState::Partial);
    // Ready by size, damaged inside: load says so and removes the file, so the download is offered again; each
    // half reads only its own files
    let e = Model::load_text(own).err().unwrap();
    assert!(e.to_string().contains("damaged"), "{e}");
    assert!(
        dir.join(FILES[0].name).exists(),
        "the text half never reads the vision file"
    );
    assert!(
        FILES[1..].iter().all(|f| !dir.join(f.name).exists()),
        "its three files removed"
    );
    let e = Model::load(own).err().unwrap();
    assert!(e.to_string().contains("damaged"), "{e}");
    assert_eq!(
        model_state(own),
        ModelState::Missing,
        "every sparse file was damaged, so all are gone"
    );
}

#[test]
fn fetch_model_stopped_writes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir_all(data.join("images")).unwrap();
    let lib = Arc::new(OpenLibrary::open(data, &no_env, None).unwrap());
    let env: Env = Arc::new(no_env);
    let dl = Downloads::start(lib, &env).unwrap();
    let own = d.path().join("own");
    let fetch = Arc::new(ModelFetch::default());
    let stop = Stop::new();
    stop.stop(StopWhy::Stop);
    dl.fetch_model(own.join(DIR), FILES, fetch.clone(), stop);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while fetch.result.lock().unwrap().is_none() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(fetch.result.lock().unwrap().as_ref().unwrap().is_err());
    assert_eq!(
        fetch.total.load(Ordering::SeqCst),
        FILES.iter().map(|f| f.bytes).sum::<u64>()
    );
    assert_eq!(model_state(&own), ModelState::Missing);
    dl.shutdown();
}

/// `MEZZOTINT_MODEL_DIR=<folder with the four files> cargo nextest run -p mezzotint-core --run-ignored all real_model`
#[test]
#[ignore = "needs the downloaded model (MEZZOTINT_MODEL_DIR)"]
fn real_model_ranks() {
    use image::{DynamicImage, Rgb, RgbImage};
    let files = std::path::PathBuf::from(std::env::var("MEZZOTINT_MODEL_DIR").unwrap());
    let own = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(own.path().join("models")).unwrap();
    std::os::unix::fs::symlink(&files, own.path().join(DIR)).unwrap();
    let m = Model::load(own.path()).unwrap();
    let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    // each half alone gives the same vectors, and refuses the other half's work
    let (vision, text) = (
        Model::load_vision(own.path()).unwrap(),
        Model::load_text(own.path()).unwrap(),
    );
    let red = DynamicImage::ImageRgb8(RgbImage::from_pixel(64, 64, Rgb([220, 30, 30])));
    assert_eq!(vision.embed_image(&red).unwrap(), m.embed_image(&red).unwrap());
    assert_eq!(text.embed_text("a cat").unwrap(), m.embed_text("a cat").unwrap());
    assert!(vision.embed_text("a cat").is_err() && text.embed_image(&red).is_err());
    // a very long picture: its centre square, never its long side enlarged
    let long = DynamicImage::ImageRgb8(RgbImage::from_pixel(2, 20_000, Rgb([220, 30, 30])));
    assert!(dot(&vision.embed_image(&long).unwrap(), &m.embed_image(&red).unwrap()) > 0.99);
    let flat = |c: [u8; 3]| DynamicImage::ImageRgb8(RgbImage::from_pixel(320, 240, Rgb(c)));
    let colours = [[220, 30, 30], [30, 180, 40], [30, 50, 220], [240, 220, 30]];
    let vs: Vec<_> = colours.iter().map(|c| m.embed_image(&flat(*c)).unwrap()).collect();
    let t = m.embed_text("a red square").unwrap();
    let best = (0..vs.len())
        .max_by(|a, b| dot(&t, &vs[*a]).total_cmp(&dot(&t, &vs[*b])))
        .unwrap();
    assert_eq!(best, 0, "red first");
    // a simple scene (sky, ground, a sun, a house), and the same picture saved again as a JPEG at quality 75
    let scene = DynamicImage::ImageRgb8(RgbImage::from_fn(640, 480, |x, y| {
        let (fx, fy) = (f64::from(x), f64::from(y));
        if (fx - 500.0).hypot(fy - 100.0) < 50.0 {
            Rgb([250, 210, 40])
        } else if (200..360).contains(&x) && (220..360).contains(&y) {
            Rgb([170, 60, 40])
        } else if fy > 330.0 + 20.0 * (fx / 60.0).sin() {
            Rgb([40, u8::try_from(120 + y / 8).unwrap(), 50])
        } else {
            Rgb([90, 150, u8::try_from(200 + y / 10).unwrap()])
        }
    }));
    // (a smooth gradient is no test: CLIP sees almost nothing in it, and JPEG noise moves it to about 0.94)
    let mut jpg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 75)
        .encode_image(&scene)
        .unwrap();
    let again = image::load_from_memory(&jpg).unwrap();
    let half = scene.resize(320, 240, image::imageops::FilterType::Triangle);
    let original = m.embed_image(&scene).unwrap();
    for (what, copy) in [("recompressed", again), ("resized", half)] {
        let cos = dot(&original, &m.embed_image(&copy).unwrap());
        assert!(cos > 0.95, "{what}: {cos}");
    }
}

/// The text tower's time for one search (release): the words-search budget is 150 ms with the ranking, which
/// `bench_looks_50k` measures; this is the embed alone.
/// `MEZZOTINT_MODEL_DIR=<folder> cargo nextest run --release -p mezzotint-core --run-ignored only bench_text_embed --no-capture`
#[test]
#[ignore = "needs the downloaded model (MEZZOTINT_MODEL_DIR); run in release"]
fn bench_text_embed() {
    let files = std::path::PathBuf::from(std::env::var("MEZZOTINT_MODEL_DIR").unwrap());
    let own = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(own.path().join("models")).unwrap();
    std::os::unix::fs::symlink(&files, own.path().join(DIR)).unwrap();
    let text = Model::load_text(own.path()).unwrap();
    text.embed_text("warm up").unwrap();
    let mut times: Vec<Duration> = [
        "red car at night",
        "a dog on the beach",
        "snow",
        "two people",
        "a blue door",
    ]
    .iter()
    .cycle()
    .take(15)
    .map(|w| {
        let t = std::time::Instant::now();
        text.embed_text(w).unwrap();
        t.elapsed()
    })
    .collect();
    times.sort();
    let median = times[times.len() / 2];
    eprintln!("text tower: median {median:?}, worst {:?}", times[times.len() - 1]);
    assert!(median < Duration::from_millis(150), "{median:?}");
}

/// The picture tower's time for one picture (release), and the face finder's when `MEZZOTINT_FACE_MODELS` names its
/// folder: what tract's thread pool (`model::use_threads`) buys. Returns at once without the model.
/// `MEZZOTINT_MODEL_DIR=<folder> cargo nextest run --release -p mezzotint-core --test it --run-ignored only bench_image_embed --no-capture`
#[test]
#[ignore = "needs the downloaded model (MEZZOTINT_MODEL_DIR); run in release"]
fn bench_image_embed() {
    let Ok(files) = std::env::var("MEZZOTINT_MODEL_DIR") else {
        return;
    };
    let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../mezzotint-sites/tests/dhash-cases/site-0-1000.jpeg");
    let img = image::open(picture).unwrap();
    let own = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(own.path().join("models")).unwrap();
    std::os::unix::fs::symlink(files, own.path().join(DIR)).unwrap();
    let median = |mut f: Box<dyn FnMut()>| {
        f();
        let mut times: Vec<Duration> = (0..9)
            .map(|_| {
                let t = std::time::Instant::now();
                f();
                t.elapsed()
            })
            .collect();
        times.sort();
        times[times.len() / 2]
    };
    let vision = Model::load_vision(own.path()).unwrap();
    eprintln!(
        "picture tower: median {:?}",
        median(Box::new(|| {
            vision.embed_image(&img).unwrap();
        }))
    );
    if let Ok(models) = std::env::var("MEZZOTINT_FACE_MODELS") {
        use mezzotint_core::looks::faces;
        let dir = own.path().join(faces::DIR);
        std::fs::create_dir_all(&dir).unwrap();
        for f in faces::FILES {
            std::fs::copy(Path::new(&models).join(f.name), dir.join(f.name)).unwrap();
        }
        let finder = faces::Finder::load(own.path()).unwrap();
        let rgba = img.to_rgba8();
        eprintln!(
            "face finder: median {:?}",
            median(Box::new(|| drop(finder.find(&rgba).unwrap())))
        );
    }
}

/// The `.part` name is the destination's own bytes plus `.part`, not its lossy display form.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn part_name_keeps_odd_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let s = setup();
    let addr = serve().await;
    let dest = s.d.path().join(std::ffi::OsStr::from_bytes(b"m\xff.bin"));
    let (progress, stop) = (AtomicU64::new(0), Stop::new());
    let (url, digest) = (format!("http://{addr}/slow.bin"), sha(BODY));
    let fetch = s
        .net
        .fetch_file(&url, BODY.len() as u64, &digest, &dest, &progress, &stop);
    let watch = async {
        // mid-transfer, the piece sits beside the destination under its exact name
        let want = std::ffi::OsStr::from_bytes(b"m\xff.bin.part").to_owned();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let names: Vec<_> = std::fs::read_dir(s.d.path())
                .unwrap()
                .flatten()
                .map(|e| e.file_name())
                .collect();
            if names.contains(&want) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{names:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        stop.stop(StopWhy::Stop);
    };
    let (got, ()) = tokio::join!(fetch, watch);
    assert_eq!(got, Err(NetError::Stopped));
    assert!(
        std::fs::read_dir(s.d.path())
            .unwrap()
            .flatten()
            .all(|e| e.file_name() != dest.file_name().unwrap())
    );
}

/// The real upscale model, when `MEZZOTINT_UPSCALE_MODEL` names its zip (tests fetch nothing; without it this checks
/// nothing): it loads in tract from the zip, its digest holds, and a small picture comes out four times as big and
/// not all one colour.
#[test]
fn real_upscale_model_runs() {
    use mezzotint_core::looks::upscale::{DIR, FILES, Upscaler};
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    let Ok(file) = std::env::var("MEZZOTINT_UPSCALE_MODEL") else {
        return;
    };
    let own = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(own.path().join(DIR)).unwrap();
    std::fs::copy(file, own.path().join(DIR).join(FILES[0].name)).unwrap();
    let up = Upscaler::load(own.path()).unwrap();
    let img = image::RgbaImage::from_fn(60, 40, |x, y| {
        let on = (x / 6 + y / 6) % 2 == 0;
        image::Rgba(if on { [230, 40, 30, 255] } else { [20, 30, 200, 255] })
    });
    let t = std::time::Instant::now();
    let out = up
        .upscale(&img, 4, &AtomicBool::new(false), &AtomicUsize::new(0))
        .unwrap()
        .unwrap();
    eprintln!("one tile: {:?}", t.elapsed());
    assert_eq!(out.dimensions(), (240, 160));
    let first = *out.get_pixel(0, 0);
    assert!(out.pixels().any(|p| *p != first), "not all one colour");
}

/// Only the named files and their pieces go, and the folder only when that empties it.
#[test]
fn remove_files_takes_only_the_models() {
    use mezzotint_core::looks::model::remove_files;
    let d = tempfile::tempdir().unwrap();
    let dir = d.path().join("m");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join(FILES[0].name), b"x").unwrap();
    std::fs::write(dir.join(format!("{}.part", FILES[1].name)), b"x").unwrap();
    std::fs::write(dir.join("mine.txt"), b"x").unwrap();
    remove_files(&dir, FILES).unwrap();
    let left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(left, ["mine.txt"]);
    std::fs::remove_file(dir.join("mine.txt")).unwrap();
    remove_files(&dir, FILES).unwrap();
    assert!(!dir.exists());
    remove_files(&dir, FILES).unwrap();
}
