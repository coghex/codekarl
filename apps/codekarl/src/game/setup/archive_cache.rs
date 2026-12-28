//! Cached and deferred character archive and life-log sinks.

#[cfg(test)]
use std::collections::BTreeMap;
use std::{
    io,
    path::{Path, PathBuf},
};

use ck_sim::GameTime;

/// An archive held between daily character passes, with the exact file version indexed.
#[derive(Default)]
pub(super) struct ArchiveCache {
    kept: Option<(ArchiveStamp, ck_characters::Archive)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ArchiveStamp {
    path: PathBuf,
    device: u64,
    inode: u64,
    length: u64,
    modified: std::time::SystemTime,
}

impl ArchiveStamp {
    fn read(path: &Path, metadata: &std::fs::Metadata) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            path: path.to_owned(),
            device: metadata.dev(),
            inode: metadata.ino(),
            length: metadata.len(),
            modified: metadata.modified()?,
        })
    }
}

impl ArchiveCache {
    pub(super) fn open(&mut self, directory: &Path) -> ArchivePass<'_> {
        let path = directory.join("ARCH");
        let opened = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .and_then(|file| ArchiveStamp::read(&path, &file.metadata()?));
        let (archive, stamp) = match opened {
            Err(error) => (Archived::Down(error.to_string()), None),
            Ok(stamp) => {
                let same = self.kept.as_ref().is_some_and(|(old, _)| *old == stamp);
                let archive = if same {
                    Ok(self.kept.take().expect("matching cache").1)
                } else {
                    self.kept = None;
                    ck_characters::Archive::open(&path)
                };
                match archive {
                    Ok(archive) => {
                        archive.begin_scope();
                        (Archived::Open(archive), Some(stamp))
                    }
                    Err(error) => (Archived::Down(error.to_string()), None),
                }
            }
        };
        ArchivePass {
            cache: self,
            archive,
            stamp,
            failed: false,
        }
    }
}

/// Owns one pass's scoped reader; returning it ends the scope even on early errors.
pub(super) struct ArchivePass<'a> {
    cache: &'a mut ArchiveCache,
    archive: Archived,
    stamp: Option<ArchiveStamp>,
    failed: bool,
}

impl ArchivePass<'_> {
    fn written(&mut self, result: &io::Result<()>) {
        if result.is_err() {
            self.failed = true;
        } else if let Some(stamp) = &self.stamp {
            self.stamp = std::fs::metadata(&stamp.path)
                .and_then(|metadata| ArchiveStamp::read(&stamp.path, &metadata))
                .ok();
        }
    }
}

impl Drop for ArchivePass<'_> {
    fn drop(&mut self) {
        if let Archived::Open(archive) = &self.archive {
            archive.end_scope();
        }
        if !self.failed
            && let Some(stamp) = self.stamp.take()
            && let Archived::Open(archive) =
                std::mem::replace(&mut self.archive, Archived::Down(String::new()))
        {
            self.cache.kept = Some((stamp, archive));
        }
    }
}

impl ck_characters::ArchiveSink for ArchivePass<'_> {
    fn revision(&self) -> Option<u64> {
        ck_characters::ArchiveSink::revision(&self.archive)
    }
    fn append(&mut self, record: &ck_characters::Character) -> io::Result<()> {
        let result = ck_characters::ArchiveSink::append(&mut self.archive, record);
        self.written(&result);
        result
    }
    fn append_all(&mut self, records: &[ck_characters::Character]) -> io::Result<()> {
        let result = ck_characters::ArchiveSink::append_all(&mut self.archive, records);
        if !records.is_empty() {
            self.written(&result);
        }
        result
    }
    fn get(&self, id: u64) -> io::Result<Option<ck_characters::Character>> {
        ck_characters::ArchiveSink::get(&self.archive, id)
    }
    fn children_of(&self, parent: u64) -> io::Result<Vec<u64>> {
        ck_characters::ArchiveSink::children_of(&self.archive, parent)
    }
    fn house_in_use(&self, house: &str) -> io::Result<bool> {
        ck_characters::ArchiveSink::house_in_use(&self.archive, house)
    }
}

pub(super) fn open_archive(path: &Path) -> Archived {
    match ck_characters::Archive::open(path.join("ARCH")) {
        Ok(archive) => {
            archive.begin_scope();
            Archived::Open(archive)
        }
        Err(error) => Archived::Down(error.to_string()),
    }
}

pub(super) fn open_logs(path: &Path) -> Logged {
    match ck_characters::LifeLog::open(path.join("LOGS")) {
        Ok(mut logs) => {
            logs.begin_scope();
            Logged::Open(logs)
        }
        Err(error) => Logged::Down(error.to_string()),
    }
}

// The five-place test can resolve excluded living relatives as read-only references. They are not archive entries or live people.
#[cfg(test)]
thread_local! {
    pub(super) static TEST_ARCHIVE_REFERENCES: std::cell::RefCell<BTreeMap<u64, ck_characters::Character>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

/// The archive of the character storage, or the reason it cannot be opened (every append then fails).
pub(super) enum Archived {
    Open(ck_characters::Archive),
    Down(String),
}
impl ck_characters::ArchiveSink for Archived {
    fn revision(&self) -> Option<u64> {
        match self {
            Self::Open(archive) => ck_characters::ArchiveSink::revision(archive),
            Self::Down(_) => None,
        }
    }
    fn append(&mut self, record: &ck_characters::Character) -> io::Result<()> {
        match self {
            Self::Open(archive) => archive.append(record),
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
    fn get(&self, id: u64) -> io::Result<Option<ck_characters::Character>> {
        match self {
            Self::Open(archive) => {
                let found = archive.get(id)?;
                #[cfg(test)]
                let found = found.or_else(|| {
                    TEST_ARCHIVE_REFERENCES.with(|refs| refs.borrow().get(&id).cloned())
                });
                Ok(found)
            }
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
    fn children_of(&self, parent: u64) -> io::Result<Vec<u64>> {
        match self {
            Self::Open(archive) => ck_characters::ArchiveSink::children_of(archive, parent),
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
    fn house_in_use(&self, house: &str) -> io::Result<bool> {
        match self {
            Self::Open(archive) => ck_characters::ArchiveSink::house_in_use(archive, house),
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
    fn append_all(&mut self, records: &[ck_characters::Character]) -> io::Result<()> {
        // Nothing to publish needs no archive.
        if records.is_empty() {
            return Ok(());
        }
        match self {
            Self::Open(archive) => ck_characters::ArchiveSink::append_all(archive, records),
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
}
/// The life logs of the character storage, or the reason they cannot be opened (every line then fails).
pub(super) enum Logged {
    Open(ck_characters::LifeLog),
    Down(String),
}
impl Logged {
    pub(super) fn finish_scope(&mut self) -> Result<(), ck_characters::EventError> {
        match self {
            Self::Open(logs) => logs.finish_scope().map_err(ck_characters::EventError::Log),
            Self::Down(_) => Ok(()),
        }
    }
}
impl ck_characters::LogSink for Logged {
    fn append(&mut self, id: u64, date: GameTime, text: &str) -> io::Result<()> {
        match self {
            Self::Open(logs) => logs.append(id, date, text),
            Self::Down(reason) => Err(io::Error::other(reason.clone())),
        }
    }
}

/// Open hourly storage only when an event actually reads or writes it.
pub(super) struct DeferredArchive {
    path: PathBuf,
    opened: std::cell::OnceCell<Archived>,
}
impl DeferredArchive {
    pub(super) fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            opened: std::cell::OnceCell::new(),
        }
    }
    fn archive(&self) -> &Archived {
        self.opened.get_or_init(|| open_archive(&self.path))
    }
    fn archive_mut(&mut self) -> &mut Archived {
        self.opened.get_or_init(|| open_archive(&self.path));
        self.opened.get_mut().expect("archive initialized")
    }
}
impl ck_characters::ArchiveSink for DeferredArchive {
    fn revision(&self) -> Option<u64> {
        ck_characters::ArchiveSink::revision(self.archive())
    }
    fn append(&mut self, record: &ck_characters::Character) -> io::Result<()> {
        ck_characters::ArchiveSink::append(self.archive_mut(), record)
    }
    fn get(&self, id: u64) -> io::Result<Option<ck_characters::Character>> {
        ck_characters::ArchiveSink::get(self.archive(), id)
    }
    fn children_of(&self, parent: u64) -> io::Result<Vec<u64>> {
        ck_characters::ArchiveSink::children_of(self.archive(), parent)
    }
    fn house_in_use(&self, house: &str) -> io::Result<bool> {
        ck_characters::ArchiveSink::house_in_use(self.archive(), house)
    }
    fn append_all(&mut self, records: &[ck_characters::Character]) -> io::Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        ck_characters::ArchiveSink::append_all(self.archive_mut(), records)
    }
}
pub(super) struct DeferredLog {
    path: PathBuf,
    opened: Option<Logged>,
}
impl DeferredLog {
    pub(super) fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            opened: None,
        }
    }
    pub(super) fn finish_scope(&mut self) -> Result<(), ck_characters::EventError> {
        self.opened.as_mut().map_or(Ok(()), Logged::finish_scope)
    }
}
impl ck_characters::LogSink for DeferredLog {
    fn append(&mut self, id: u64, date: GameTime, text: &str) -> io::Result<()> {
        let log = self.opened.get_or_insert_with(|| open_logs(&self.path));
        ck_characters::LogSink::append(log, id, date, text)
    }
}
