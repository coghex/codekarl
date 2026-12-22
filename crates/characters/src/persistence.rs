//! On-disk character archives, record framing and life logs.

use crate::{Character, UNKNOWN};
use ck_sim::{Canonical, CanonicalError, GameTime, Reader};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

/// An append-only destination for an archived record. Failure must leave the destination unchanged.
pub trait ArchiveSink {
    /// A revision that changes when a record is published, or None when caching cannot be validated.
    fn revision(&self) -> Option<u64> {
        None
    }

    /// Append a record or roll back a failed append.
    /// # Errors
    /// Returns an I/O error if the record could not be persisted.
    fn append(&mut self, record: &Character) -> std::io::Result<()>;
    /// Read an archived record, which a delivery needs for a father who has died (CK-364). A sink that cannot read holds none.
    /// # Errors
    /// Returns an I/O or decoding error.
    fn get(&self, _id: u64) -> std::io::Result<Option<Character>> {
        Ok(None)
    }
    /// The identifiers of the archived records whose recorded father or mother is `parent`, in identifier order (CK-365: a child born
    /// after its parent was archived is linked from the child only, so no list of the parent's children names it). A sink that cannot
    /// read holds none. There is no default: a sink that wraps an archive must forward the query, so that it cannot silently report
    /// an empty archive.
    /// # Errors
    /// Returns an I/O error.
    fn children_of(&self, parent: u64) -> std::io::Result<Vec<u64>>;
    /// Whether any archived record held `house` or was born into it (CK-369 §6: a new minor house takes a key no family, living or dead,
    /// has). A sink that cannot read holds none. A sink that wraps an archive must forward the query.
    ///
    /// # Errors
    /// Returns an I/O error if the archive cannot be read.
    fn house_in_use(&self, house: &str) -> std::io::Result<bool> {
        let _ = house;
        Ok(false)
    }
    /// Append several records **as one step** (CK-369 §8): all of them are readable afterwards, or none of them is and the archive is as it
    /// was, whatever fails. The default accepts none, one record being an ordinary [`append`](Self::append) and more refused with
    /// `Unsupported` before anything is written; a sink that wraps an archive must forward the batch.
    ///
    /// # Errors
    /// Returns an I/O error if the records could not be published together.
    fn append_all(&mut self, records: &[Character]) -> std::io::Result<()> {
        match records {
            [] => Ok(()),
            [one] => self.append(one),
            _ => Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "this archive cannot publish several records as one step",
            )),
        }
    }
}

/// Read the archive's records from `start` (the start of a record or a frame) to `size`, calling `visit` with each record and its offset, and
/// return where the last whole record or frame ends. What follows is either nothing or an unfinished write (CK-369 §8): a frame whose header
/// is whole and whose body is short, or the start of a frame marker (one to three bytes that begin it). A record with a short body, a
/// truncated length that is not the start of the marker, a corrupt frame and anything that does not decode are refused.
pub(super) fn scan_archive(
    file: &mut std::fs::File,
    start: u64,
    size: u64,
    mut visit: impl FnMut(&Character, u64) -> std::io::Result<()>,
) -> std::io::Result<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let invalid =
        |reason: &'static str| std::io::Error::new(std::io::ErrorKind::InvalidData, reason);
    let mut position = start;
    while position < size {
        let left = size - position;
        file.seek(SeekFrom::Start(position))?;
        if left < 4 {
            // A length that was cut short is an error, unless it is as far as a frame marker got.
            let mut head = [0; 4];
            let seen = usize::try_from(left).map_err(std::io::Error::other)?;
            file.read_exact(&mut head[..seen])?;
            if head[..seen] == FRAME.to_le_bytes()[..seen] {
                break;
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "truncated record",
            ));
        }
        let mut word = [0; 4];
        file.read_exact(&mut word)?;
        let first = u32::from_le_bytes(word);
        if first != FRAME {
            let bytes = read_record(file, first)?;
            let record = Character::from_bytes(&bytes).map_err(std::io::Error::other)?;
            visit(&record, position)?;
            position += 4 + u64::from(first);
            continue;
        }
        if left < FRAME_HEADER {
            break;
        }
        let mut header = [0; 12];
        file.read_exact(&mut header)?;
        let field = |at: usize| {
            u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
        };
        let (count, total, check) = (field(0), field(4), field(8));
        if check != frame_check(count, total) {
            return Err(invalid("corrupt archive frame header"));
        }
        // A whole header with a short body is a frame that was never published.
        if left - FRAME_HEADER < u64::from(total) {
            break;
        }
        let end = position + FRAME_HEADER + u64::from(total);
        let mut at = position + FRAME_HEADER;
        for _ in 0..count {
            if end - at < 4 {
                return Err(invalid("corrupt archive frame"));
            }
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut word)?;
            let length = u32::from_le_bytes(word);
            if u64::from(length) > end - at - 4 {
                return Err(invalid("corrupt archive frame"));
            }
            let bytes = read_record(file, length)?;
            let record = Character::from_bytes(&bytes).map_err(std::io::Error::other)?;
            visit(&record, at)?;
            at += 4 + u64::from(length);
        }
        if at != end {
            return Err(invalid("corrupt archive frame"));
        }
        position = end;
    }
    Ok(position)
}

// Grow only with bytes actually read, never directly from an on-disk length.
pub(super) fn read_record(input: &mut impl std::io::Read, length: u32) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut left = u64::from(length);
    let mut buffer = [0_u8; 16384];
    while left > 0 {
        let count =
            usize::try_from(left.min(buffer.len() as u64)).map_err(std::io::Error::other)?;
        let read = input.read(&mut buffer[..count])?;
        if read == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "truncated record",
            ));
        }
        bytes.extend_from_slice(&buffer[..read]);
        left -= read as u64;
    }
    Ok(bytes)
}

/// Disk archive with only an identifier-to-offset index and a parent-to-children index in memory.
#[derive(Debug)]
pub struct Archive {
    path: std::path::PathBuf,
    read_scope: RefCell<Option<ArchiveReadScope>>,
    revision: u64,
    index: BTreeMap<u64, u64>,
    /// The archived identifiers by recorded parent (a known father or mother), rebuilt when the archive opens.
    by_parent: BTreeMap<u64, BTreeSet<u64>>,
    /// The archived identifiers by house key (the house a record held or was born into), rebuilt when the archive opens (CK-369: a new
    /// minor house never takes a key a dead family kept).
    by_house: BTreeMap<String, BTreeSet<u64>>,
    /// The length of the published bytes: whatever follows is a write that was refused or torn, which no one reads and the next publication
    /// overwrites.
    published: u64,
}

#[derive(Debug, Default)]
struct ArchiveReadScope {
    file: Option<std::fs::File>,
    records: BTreeMap<u64, Character>,
}

/// The marker that opens a frame (several records published as one step); no record is this long. A frame is the marker, the count of
/// its records, the length of its body and a checksum of those two, then the records, each a length and its bytes as ever. A frame whose
/// header is whole and whose body is short is a torn write: it was never published.
const FRAME: u32 = 0xFFFF_FFF0;

/// The bytes of a frame's header.
const FRAME_HEADER: u64 = 16;

/// The checksum of a frame's count and body length.
fn frame_check(count: u32, total: u32) -> u32 {
    let mut bytes = Vec::with_capacity(8);
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&total.to_le_bytes());
    u32::try_from(ck_sim::fnv1a(&bytes) & u64::from(u32::MAX)).unwrap_or(0)
}

/// Record `record`, found at `offset`, in the three indexes, refusing an invalid or a repeated identifier.
fn index_record(
    index: &mut BTreeMap<u64, u64>,
    by_parent: &mut BTreeMap<u64, BTreeSet<u64>>,
    by_house: &mut BTreeMap<String, BTreeSet<u64>>,
    record: &Character,
    offset: u64,
) -> std::io::Result<()> {
    if record.id == UNKNOWN || !record.archivable() || index.insert(record.id, offset).is_some() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid or duplicate archive id",
        ));
    }
    index_parents(by_parent, record);
    index_houses(by_house, record);
    Ok(())
}

/// Record `record` under each house key it names.
fn index_houses(by_house: &mut BTreeMap<String, BTreeSet<u64>>, record: &Character) {
    for house in [&record.life.house, &record.life.house_of_birth] {
        if !house.is_empty() {
            by_house.entry(house.clone()).or_default().insert(record.id);
        }
    }
}

/// Record `record` under each of its known parents.
fn index_parents(by_parent: &mut BTreeMap<u64, BTreeSet<u64>>, record: &Character) {
    for parent in [record.father, record.mother] {
        if parent != UNKNOWN {
            by_parent.entry(parent).or_default().insert(record.id);
        }
    }
}

impl Archive {
    /// Open or create an archive, decoding every record to rebuild its index.
    /// # Errors
    /// Refuses malformed, truncated or duplicate records and I/O errors.
    pub fn open(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        let path = path.as_ref().to_owned();
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let mut index = BTreeMap::new();
        let mut by_parent: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
        let mut by_house: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
        let size = file.metadata()?.len();
        let published = scan_archive(&mut file, 0, size, |record, offset| {
            index_record(&mut index, &mut by_parent, &mut by_house, record, offset)
        })?;
        Ok(Self {
            path,
            read_scope: RefCell::new(None),
            revision: 0,
            index,
            by_parent,
            by_house,
            published,
        })
    }
    /// Start a read scope; cached records and the descriptor are discarded at its end.
    pub fn begin_scope(&self) {
        *self.read_scope.borrow_mut() = Some(ArchiveReadScope::default());
    }
    /// Discard the scoped reader and its decoded records.
    pub fn end_scope(&self) {
        *self.read_scope.borrow_mut() = None;
    }
    /// Write `bytes` at the end of the published bytes and make them published. A refused or torn write is never published, whatever else
    /// fails: the file is cut back when it can be, and when it cannot, what stays after the published bytes is not read (see [`FRAME`]) and
    /// the next publication cuts it back before it writes. What follows the published bytes is cut back only when it is known to be an
    /// incomplete write: records another handle published since this one read the file are not this handle's to remove, and a writer that
    /// finds them is refused.
    fn publish(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.path)?;
        let size = file.metadata()?.len();
        let stale = || {
            std::io::Error::other(
                "the archive was changed since this handle read it: open it again",
            )
        };
        if size < self.published {
            return Err(stale());
        }
        if size > self.published {
            // After the published bytes: either a write that was refused or torn, or what another handle has published since.
            if scan_archive(&mut file, self.published, size, |_, _| Ok(()))? != self.published {
                return Err(stale());
            }
            file.set_len(self.published)?;
        }
        file.seek(SeekFrom::Start(self.published))?;
        if let Err(error) = file.write_all(bytes).and_then(|()| file.flush()) {
            let _ = file.set_len(self.published);
            return Err(error);
        }
        self.published += bytes.len() as u64;
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }
    /// Retrieve one archived record, reading it from disk on demand.
    /// # Errors
    /// Returns an I/O or decoding error.
    pub fn get(&self, id: u64) -> std::io::Result<Option<Character>> {
        use std::io::{Read, Seek, SeekFrom};
        let Some(offset) = self.index.get(&id) else {
            return Ok(None);
        };
        let mut scope = self.read_scope.borrow_mut();
        if let Some(scope) = scope.as_mut() {
            if let Some(record) = scope.records.get(&id) {
                return Ok(Some(record.clone()));
            }
            if scope.file.is_none() {
                scope.file = Some(std::fs::File::open(&self.path)?);
            }
            let file = scope
                .file
                .as_mut()
                .ok_or_else(|| std::io::Error::other("reader unavailable"))?;
            file.seek(SeekFrom::Start(*offset))?;
            let mut len = [0; 4];
            file.read_exact(&mut len)?;
            let bytes = read_record(file, u32::from_le_bytes(len))?;
            let record = Character::from_bytes(&bytes).map_err(std::io::Error::other)?;
            scope.records.insert(id, record.clone());
            return Ok(Some(record));
        }
        let mut file = std::fs::File::open(&self.path)?;
        file.seek(SeekFrom::Start(*offset))?;
        let mut len = [0; 4];
        file.read_exact(&mut len)?;
        let bytes = read_record(&mut file, u32::from_le_bytes(len))?;
        Character::from_bytes(&bytes)
            .map(Some)
            .map_err(std::io::Error::other)
    }
    /// Whether an identifier is in this archive.
    #[must_use]
    pub fn contains(&self, id: u64) -> bool {
        self.index.contains_key(&id)
    }
}

impl ArchiveSink for Archive {
    fn revision(&self) -> Option<u64> {
        Some(self.revision)
    }
    fn append(&mut self, record: &Character) -> std::io::Result<()> {
        if record.id == UNKNOWN || !record.archivable() || self.index.contains_key(&record.id) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid or duplicate archive id",
            ));
        }
        let bytes = record.to_bytes().map_err(std::io::Error::other)?;
        let len = u32::try_from(bytes.len()).map_err(std::io::Error::other)?;
        let mut out = Vec::with_capacity(bytes.len() + 4);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&bytes);
        let offset = self.published;
        self.publish(&out)?;
        index_parents(&mut self.by_parent, record);
        index_houses(&mut self.by_house, record);
        self.index.insert(record.id, offset);
        Ok(())
    }
    fn append_all(&mut self, records: &[Character]) -> std::io::Result<()> {
        // Nothing to publish is no write: a read-only archive is as good as any.
        if records.is_empty() {
            return Ok(());
        }
        let invalid =
            |reason: &'static str| std::io::Error::new(std::io::ErrorKind::InvalidInput, reason);
        // Everything is checked and encoded before the file is touched, then published as one frame, a step that is whole or not there.
        let mut seen = BTreeSet::new();
        let mut body: Vec<u8> = Vec::new();
        let mut at: Vec<u64> = Vec::with_capacity(records.len());
        for record in records {
            if record.id == UNKNOWN
                || !record.archivable()
                || self.index.contains_key(&record.id)
                || !seen.insert(record.id)
            {
                return Err(invalid("invalid or duplicate archive id"));
            }
            let bytes = record.to_bytes().map_err(std::io::Error::other)?;
            let len = u32::try_from(bytes.len()).map_err(std::io::Error::other)?;
            at.push(FRAME_HEADER + body.len() as u64);
            body.extend_from_slice(&len.to_le_bytes());
            body.extend_from_slice(&bytes);
        }
        let count = u32::try_from(records.len()).map_err(std::io::Error::other)?;
        let total = u32::try_from(body.len()).map_err(std::io::Error::other)?;
        let mut out = Vec::with_capacity(body.len() + 16);
        out.extend_from_slice(&FRAME.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&total.to_le_bytes());
        out.extend_from_slice(&frame_check(count, total).to_le_bytes());
        out.extend_from_slice(&body);
        let offset = self.published;
        self.publish(&out)?;
        for (record, start) in records.iter().zip(at) {
            self.index.insert(record.id, offset + start);
            index_parents(&mut self.by_parent, record);
            index_houses(&mut self.by_house, record);
        }
        Ok(())
    }
    fn get(&self, id: u64) -> std::io::Result<Option<Character>> {
        Self::get(self, id)
    }
    fn children_of(&self, parent: u64) -> std::io::Result<Vec<u64>> {
        Ok(self
            .by_parent
            .get(&parent)
            .map(|ids| ids.iter().copied().collect())
            .unwrap_or_default())
    }
    fn house_in_use(&self, house: &str) -> std::io::Result<bool> {
        Ok(self.by_house.contains_key(house))
    }
}

/// One dated output line in a character's life log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    /// Character whose life this line records.
    pub id: u64,
    /// Date of the event.
    pub date: GameTime,
    /// Text of the event.
    pub text: String,
}

impl Canonical for LogLine {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.id.encode(out)?;
        self.date.encode(out)?;
        self.text.encode(out)
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            id: u64::decode(r)?,
            date: GameTime::decode(r)?,
            text: String::decode(r)?,
        })
    }
}

/// Append-only on-disk life logs. No log contents are retained in memory.
#[derive(Debug)]
pub struct LifeLog {
    path: std::path::PathBuf,
    scoped: bool,
    writer: Option<std::fs::File>,
}

impl LifeLog {
    /// Open or create the log file.
    /// # Errors
    /// Returns an I/O error if it cannot be opened.
    pub fn open(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        let path = path.as_ref().to_owned();
        std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&path)?;
        Ok(Self {
            path,
            scoped: false,
            writer: None,
        })
    }
    /// Reuse a writer until the scope is finished.
    pub fn begin_scope(&mut self) {
        self.writer = None;
        self.scoped = true;
    }
    /// Verify that scoped output still belongs to the current path and release the writer.
    /// # Errors
    /// Returns an I/O error when the path no longer identifies the written file.
    pub fn finish_scope(&mut self) -> std::io::Result<()> {
        self.scoped = false;
        if let Some(file) = self.writer.take() {
            use std::os::unix::fs::MetadataExt;
            let written = file.metadata()?;
            let current = std::fs::metadata(&self.path)?;
            if written.dev() != current.dev() || written.ino() != current.ino() {
                return Err(std::io::Error::other("life log path changed during scope"));
            }
        }
        Ok(())
    }
    /// Append a line; the caller must first verify the id is live or archived.
    /// # Errors
    /// Returns an error if encoding or writing fails.
    pub fn append(&mut self, id: u64, date: GameTime, text: &str) -> std::io::Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        let bytes = LogLine {
            id,
            date,
            text: text.to_owned(),
        }
        .to_bytes()
        .map_err(std::io::Error::other)?;
        let len = u32::try_from(bytes.len()).map_err(std::io::Error::other)?;
        let mut temporary;
        let file = if self.scoped {
            if self.writer.is_none() {
                self.writer = Some(std::fs::OpenOptions::new().write(true).open(&self.path)?);
            }
            self.writer
                .as_mut()
                .ok_or_else(|| std::io::Error::other("writer unavailable"))?
        } else {
            temporary = std::fs::OpenOptions::new().write(true).open(&self.path)?;
            &mut temporary
        };
        let offset = file.seek(SeekFrom::End(0))?;
        if let Err(error) = (|| {
            file.write_all(&len.to_le_bytes())?;
            file.write_all(&bytes)?;
            file.flush()
        })() {
            file.set_len(offset)?;
            return Err(error);
        }
        Ok(())
    }
    /// Read one character's lines in date order, preserving append order for equal dates.
    /// # Errors
    /// Refuses truncated or invalid records and I/O errors.
    pub fn read(&self, id: u64) -> std::io::Result<Vec<LogLine>> {
        let mut lines = Vec::new();
        self.visit(|line| {
            if line.id == id {
                lines.push(line);
            }
            Ok(())
        })?;
        lines.sort_by_key(|line| line.date);
        Ok(lines)
    }
    /// Visit each line in file order, without loading the whole log.
    /// # Errors
    /// Refuses malformed records, I/O errors or an error returned by the visitor.
    pub fn visit(
        &self,
        mut visit: impl FnMut(LogLine) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        use std::io::{Read, Seek};
        let mut f = std::fs::File::open(&self.path)?;
        let size = f.metadata()?.len();
        while f.stream_position()? < size {
            let mut len = [0; 4];
            f.read_exact(&mut len)?;
            let bytes = read_record(&mut f, u32::from_le_bytes(len))?;
            visit(LogLine::from_bytes(&bytes).map_err(std::io::Error::other)?)?;
        }
        Ok(())
    }
}

impl Archive {
    /// The archived identifiers, in identifier order.
    pub fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.index.keys().copied()
    }
}
