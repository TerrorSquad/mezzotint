//! What a granted plugin reaches in an open library (ADR 0023, M24 Task 5): one `LibraryCaps` per call, holding that
//! call's handle table, the picture bytes it read, the writes it collected and the import source it was handed.
//! Each permission's side lives in its own file (`library.rs`, `pictures.rs`, `write.rs`, `import.rs`); the runtime
//! checks the grant before any of it runs, so these never see an ungranted call.

mod export;
mod import;
mod library;
mod net;
mod pictures;
mod write;

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex, PoisonError};

use stillroom_core::library::OpenLibrary;

pub use export::{ExportSink, MAX_FILE, MAX_FILES, plain_name};
pub use import::{ImportSource, MAX_ENTRIES, MAX_READ};
pub use net::NetCaps;
pub use pictures::ReadCaps;
pub use write::{Collected, MAX_ADDED};

use crate::runtime::{
    Capabilities, Entry, Error, FetchKind, Gallery, GalleryInfo, NetError, NetPage, Picture, PictureInfo,
};

/// What a handle stands for inside one call. Never shown to the plugin: it sees only the number.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Item {
    Gallery(String),
    Picture {
        gallery: String,
        file: String,
    },
    /// A gallery `write.new-gallery` asked for in this call, by its place in the collected writes.
    NewGallery(usize),
}

/// The handle table of one call: opaque numbers from a random base, so a number kept from an earlier call means
/// nothing now (and almost surely isn't one).
pub(crate) struct Handles {
    base: u64,
    items: Vec<Item>,
    known: HashMap<Item, u64>,
}

impl Handles {
    fn new() -> Handles {
        // the top half random, the bottom half counting: a call never mints 2^32 handles
        let base = RandomState::new().hash_one(0x5eed_u64) & 0xffff_ffff_0000_0000;
        Handles {
            base,
            items: Vec::new(),
            known: HashMap::new(),
        }
    }

    /// The handle of `item`, minted once per call.
    pub(crate) fn mint(&mut self, item: Item) -> u64 {
        if let Some(&h) = self.known.get(&item) {
            return h;
        }
        let h = self.base | self.items.len() as u64;
        self.items.push(item.clone());
        self.known.insert(item, h);
        h
    }

    pub(crate) fn get(&self, handle: u64) -> Result<&Item, Error> {
        if handle & 0xffff_ffff_0000_0000 != self.base {
            return Err(Error::UnknownHandle);
        }
        let i = usize::try_from(handle & 0xffff_ffff).map_err(|_| Error::UnknownHandle)?;
        self.items.get(i).ok_or(Error::UnknownHandle)
    }
}

/// The library side of one call. The host keeps a clone of `collected` to read the writes once the call ends.
pub struct LibraryCaps {
    pub(crate) lib: Arc<OpenLibrary>,
    pub(crate) handles: Handles,
    pub(crate) read: ReadCaps,
    pub(crate) read_so_far: u64,
    pub(crate) collected: Arc<Mutex<Collected>>,
    pub(crate) source: Option<Arc<ImportSource>>,
    /// An exporter's picked folder.
    pub(crate) export: Option<Arc<ExportSink>>,
    /// `write.new-gallery` only in an importer's call.
    pub(crate) may_make_galleries: bool,
    /// `net`, when the plugin was granted it and the host has an engine.
    pub(crate) net: Option<NetCaps>,
    pub(crate) now: jiff::ZonedDateTime,
}

impl LibraryCaps {
    /// A fresh call's side: an empty handle table, nothing read, nothing collected.
    #[must_use]
    pub fn new(lib: Arc<OpenLibrary>) -> LibraryCaps {
        LibraryCaps {
            lib,
            handles: Handles::new(),
            read: ReadCaps::default(),
            read_so_far: 0,
            collected: Arc::new(Mutex::new(Collected::default())),
            source: None,
            export: None,
            may_make_galleries: false,
            net: None,
            now: jiff::ZonedDateTime::now(),
        }
    }

    /// Smaller read caps (tests).
    #[must_use]
    pub fn with_read_caps(mut self, read: ReadCaps) -> LibraryCaps {
        self.read = read;
        self
    }

    /// An importer's call: the picked source, and `write.new-gallery` allowed.
    #[must_use]
    pub fn importing(mut self, source: Arc<ImportSource>) -> LibraryCaps {
        self.source = Some(source);
        self.may_make_galleries = true;
        self
    }

    /// An exporter's call: `export.write` goes into `sink`'s folder.
    #[must_use]
    pub fn exporting(mut self, sink: Arc<ExportSink>) -> LibraryCaps {
        self.export = Some(sink);
        self
    }

    /// `net` for this call.
    #[must_use]
    pub fn with_net(mut self, net: NetCaps) -> LibraryCaps {
        self.net = Some(net);
        self
    }

    /// The writes this call collects, shared with whoever reads them after it.
    #[must_use]
    pub fn collected(&self) -> Arc<Mutex<Collected>> {
        Arc::clone(&self.collected)
    }

    /// A handle for a gallery the host hands the plugin (a picture action's target).
    pub fn gallery_handle(&mut self, gallery: &str) -> Gallery {
        self.handles.mint(Item::Gallery(gallery.to_owned()))
    }

    /// A handle for a picture the host hands the plugin.
    pub fn picture_handle(&mut self, gallery: &str, file: &str) -> Picture {
        self.handles.mint(Item::Picture {
            gallery: gallery.to_owned(),
            file: file.to_owned(),
        })
    }

    fn with_collected<T>(&self, f: impl FnOnce(&mut Collected) -> T) -> T {
        f(&mut self.collected.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Capabilities for LibraryCaps {
    fn galleries(&mut self, query: String) -> Result<Vec<GalleryInfo>, Error> {
        self.list_galleries(&query)
    }
    fn describe_gallery(&mut self, handle: Gallery) -> Result<GalleryInfo, Error> {
        self.gallery_info(handle)
    }
    fn describe_picture(&mut self, handle: Picture) -> Result<PictureInfo, Error> {
        self.picture_info(handle)
    }
    fn pictures(&mut self, handle: Gallery) -> Result<Vec<PictureInfo>, Error> {
        self.list_pictures(handle)
    }
    fn read_picture(&mut self, handle: Picture) -> Result<Vec<u8>, Error> {
        self.read_bytes(handle)
    }
    fn set_tags(&mut self, handle: Gallery, tags: Vec<String>) -> Result<(), Error> {
        self.write_tags(handle, &tags)
    }
    fn set_picture_tags(&mut self, handle: Picture, tags: Vec<String>) -> Result<(), Error> {
        self.write_picture_tags(handle, &tags)
    }
    fn set_note(&mut self, handle: Gallery, note: String) -> Result<(), Error> {
        self.write_note(handle, &note)
    }
    fn set_title(&mut self, handle: Gallery, title: String) -> Result<(), Error> {
        self.write_title(handle, &title)
    }
    fn add_to_collection(&mut self, handle: Gallery, collection: String) -> Result<(), Error> {
        self.write_collection(handle, &collection)
    }
    fn rate(&mut self, handle: Picture, stars: u8) -> Result<(), Error> {
        self.write_rating(handle, stars)
    }
    fn add_picture(&mut self, handle: Gallery, bytes: Vec<u8>, _name_hint: String) -> Result<(), Error> {
        // the name is the content id, as for every picture: the hint is never used
        self.write_picture(handle, bytes)
    }
    fn new_gallery(&mut self, title: String) -> Result<Gallery, Error> {
        self.write_new_gallery(&title)
    }
    fn export_write(&mut self, name: String, bytes: Vec<u8>) -> Result<(), Error> {
        self.export.as_deref().ok_or(Error::Denied)?.write(&name, &bytes)
    }
    fn import_entries(&mut self) -> Result<Vec<Entry>, Error> {
        self.source.as_deref().ok_or(Error::Denied).map(ImportSource::entries)
    }
    fn import_read(&mut self, name: String) -> Result<Vec<u8>, Error> {
        self.source.as_deref().ok_or(Error::Denied)?.read(&name)
    }
    fn net_get(&mut self, url: String, kind: FetchKind) -> Result<NetPage, NetError> {
        self.net.as_ref().ok_or(NetError::Denied)?.get(&url, kind)
    }
}
