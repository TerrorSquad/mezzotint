//! Headless core of Mezzotint: reads and writes its library folder, plain or encrypted.

pub mod backup;
pub mod carried;
pub mod cli;
pub mod collage;
pub mod collections;
pub mod convert;
pub mod decoders;
pub mod demo;
pub mod directory;
pub mod download;
pub mod eagle;
pub mod edits;
pub mod export;
pub mod focus;
pub mod fsio;
pub mod gallery;
pub mod histogram;
pub mod import;
pub mod index;
pub mod instance;
pub mod jxl;
pub mod key;
pub mod labels;
pub mod library;
mod limits;
pub mod looks;
pub mod loose;
pub mod meta_read;
pub mod native_host;
pub mod organise;
pub mod packaging;
pub mod passphrase;
pub mod paths;
pub mod places;
pub mod ports;
pub mod query;
pub mod query_sql;
pub mod rebuild;
pub mod recents;
pub mod regroup;
pub mod rules;
pub mod sealed;
pub mod seen;
pub mod send;
pub mod shown;
pub mod sidecars;
pub mod smart;
pub mod start_over;
pub mod stats;
pub mod stored;
pub mod surprise;
pub mod text;
pub mod thumbs;
pub mod trash;
pub mod update;
pub mod verify;
pub mod views;

/// `f` over `items` on up to `threads` threads, the results in the order of `items`: for work that waits mostly on
/// the disk (a gallery's files read or written), which a disk serves several of at once.
pub(crate) fn par_map<T: Sync, R: Send>(items: &[T], threads: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if threads <= 1 || items.len() <= 1 {
        return items.iter().map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<(usize, R)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads.min(items.len()))
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else { break };
                        mine.push((i, f(item)));
                    }
                    mine
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    });
    out.sort_unstable_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, r)| r).collect()
}
