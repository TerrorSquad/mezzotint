//! The fake site on its own, for the window smoke tests: prints its address, then the path of every request it gets,
//! one a line, and serves until killed.
//!   cargo run -p mezzotint-fake-site --example serve [-- --family piwigo]
//! `--family <name>` answers as that software does for guests (`start_as`): wordpress, lychee, piwigo or listing.
//! `FAKE_SITE_HOST=localhost` serves on that name; `FAKE_SITE_ORGANIZER="A|B|C"` makes an organizer's first page list
//! galleries with those titles (tools/shots.sh's Find screenshot).
use std::time::Duration;

use mezzotint_fake_site::Family;

fn family(name: &str) -> Option<Family> {
    Some(match name {
        "wordpress" => Family::WordPress,
        "lychee" => Family::Lychee,
        "piwigo" => Family::Piwigo,
        "listing" => Family::Listing,
        _ => return None,
    })
}

#[tokio::main]
async fn main() {
    let host = std::env::var("FAKE_SITE_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let site = match args.as_slice() {
        [] => mezzotint_fake_site::start(&host).await,
        [flag, name] if flag == "--family" => {
            let Some(f) = family(name) else {
                eprintln!("serve: no family named '{name}'");
                std::process::exit(2);
            };
            mezzotint_fake_site::start_as(&host, f).await
        }
        _ => {
            eprintln!("usage: serve [--family <name>]");
            std::process::exit(2);
        }
    };
    if let Ok(titles) = std::env::var("FAKE_SITE_ORGANIZER") {
        let titles: Vec<String> = titles.split('|').map(str::to_string).collect();
        site.set(|k| {
            k.organizer_galleries = u32::try_from(titles.len()).unwrap_or(u32::MAX);
            k.organizer_titles = titles;
        });
    }
    println!("{}", site.base);
    // the hit log: a smoke test reads it to check what the app asked for, and when
    let mut seen = 0;
    loop {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let hits = site.hits();
        for hit in &hits[seen..] {
            println!("{}", hit.path_and_query);
        }
        seen = hits.len();
    }
}
