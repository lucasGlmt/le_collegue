use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};
use typst::diag::{FileError, FileResult, PackageError};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};

use crate::Files;

static LIBRARY: LazyLock<LazyHash<Library>> = LazyLock::new(|| LazyHash::new(Library::default()));

static FONTS: LazyLock<Vec<Font>> = LazyLock::new(|| {
    typst_assets::fonts()
        .flat_map(|font| Font::iter(Bytes::new(font)))
        .collect()
});

/// What a document is made of.
pub(crate) struct Sources {
    files: Arc<dyn Files>,
    main: FileId,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    /// What was read: it must not change meanwhile.
    read: Mutex<HashMap<FileId, FileResult<Bytes>>>,
    now: Timestamp,
}

impl Sources {
    pub(crate) fn new(files: Arc<dyn Files>, path: &str) -> Result<Self, String> {
        let path = VirtualPath::new(path).map_err(|error| error.to_string())?;
        let added = files.fonts();
        let added = added
            .into_iter()
            .flat_map(|font| Font::iter(Bytes::new(font)));
        let fonts: Vec<_> = FONTS.iter().cloned().chain(added).collect();
        Ok(Self {
            files,
            main: RootedPath::new(VirtualRoot::Project, path).intern(),
            book: LazyHash::new(FontBook::from_fonts(&fonts)),
            fonts,
            read: Mutex::default(),
            now: Timestamp::now(),
        })
    }

    fn read(&self, id: FileId) -> FileResult<Bytes> {
        if matches!(id.root(), VirtualRoot::Package(_)) {
            let reason = "packages can't be used here: write what you need in your own files";
            return Err(FileError::Package(PackageError::Other(Some(reason.into()))));
        }
        let path = id.vpath().get_without_slash();
        let content = self.files.read(path);
        content
            .map(Bytes::new)
            .map_err(|reason| FileError::Other(Some(format!("{path}: {reason}").into())))
    }
}

impl World for Sources {
    fn library(&self) -> &LazyHash<Library> {
        &LIBRARY
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        let content = self.file(id)?;
        let text = std::str::from_utf8(&content).map_err(|_| FileError::InvalidUtf8)?;
        // Some editors start files with this mark.
        let text = text.trim_start_matches('\u{feff}');
        Ok(Source::new(id, text.into()))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        read.entry(id).or_insert_with(|| self.read(id)).clone()
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.get(index).cloned()
    }

    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        let zone = match offset {
            Some(offset) => TimeZone::fixed(Offset::from_seconds(offset.seconds() as i32).ok()?),
            None => TimeZone::system(),
        };
        let now = self.now.to_zoned_datetime(zone);
        Datetime::from_ymd(
            now.year().into(),
            now.month().try_into().ok()?,
            now.day().try_into().ok()?,
        )
    }
}
