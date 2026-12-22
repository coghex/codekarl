//! The save file: a TOML header and checksummed binary sections, and the digest of the state it holds.
//!
//! ```text
//! "CKSAVE" 0x00 0x01
//! u32 length, then the UTF-8 TOML header
//! "CLCK", u64 length, the tick, u64 FNV-1a checksum
//! "STAT", u64 length, the state, u64 checksum
//! "PEND", u64 length, the pending commands, u64 checksum
//! "JRNL", u64 length, the journal, u64 checksum
//! "END\0", u64 FNV-1a checksum of everything before it
//! ```
//!
//! Loading either gives the whole save or a [`SaveError`] naming what is wrong; nothing loads halfway.

use std::{error::Error, fmt};

use crate::{
    calendar::GameTime,
    canonical::{Canonical, CanonicalError, Reader, encode_length},
    random::{Fnv1a, fnv1a},
    simulation::CommandRecord,
};

mod header;

pub use header::{LogChoices, LogSort, MapLayers, SaveHeader, SaveMeta};
use header::{malformed, read_header, write_header};

const MAGIC: [u8; 8] = *b"CKSAVE\x00\x01";
const CLOCK: [u8; 4] = *b"CLCK";
const STATE: [u8; 4] = *b"STAT";
const PENDING: [u8; 4] = *b"PEND";
const JOURNAL: [u8; 4] = *b"JRNL";
const END: [u8; 4] = *b"END\0";
const SECTION_ORDER: [[u8; 4]; 4] = [CLOCK, STATE, PENDING, JOURNAL];

/// What a loader insists on: the build and the content hashes of what it has loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    /// The loader's build id.
    pub build: String,
    /// The loaded scenario's content hash.
    pub scenario_hash: String,
    /// The loaded map's content hash.
    pub map_hash: String,
    /// The loaded gameplay scripts' content hash.
    pub scripts_hash: String,
    /// The loaded shared simulation rules' content hash.
    pub rules_hash: String,
}

/// Which content hash disagreed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashKind {
    /// The scenario hash.
    Scenario,
    /// The map hash.
    Map,
    /// The gameplay scripts hash.
    Scripts,
    /// The shared simulation rules hash.
    Rules,
}

impl fmt::Display for HashKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Scenario => "scenario",
            Self::Map => "map",
            Self::Scripts => "scripts_hash",
            Self::Rules => "rules_hash",
        })
    }
}

/// Why a save could not be written or read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The file does not start with the save magic.
    BadMagic,
    /// The header's format is not one this build reads.
    UnknownFormat {
        /// The format the header names.
        found: i64,
    },
    /// The save was written by a different build.
    BuildMismatch {
        /// The loader's build.
        expected: String,
        /// The save's build.
        found: String,
    },
    /// A content hash differs from the loaded content.
    HashMismatch {
        /// Which hash.
        which: HashKind,
        /// The loader's hash.
        expected: String,
        /// The save's hash.
        found: String,
    },
    /// The header is not valid TOML of the expected shape, or holds an impossible value.
    MalformedHeader {
        /// What is wrong.
        reason: String,
    },
    /// The header's tick is not the clock section's tick.
    TickMismatch {
        /// The header's tick.
        header: u64,
        /// The clock section's tick.
        clock: u64,
    },
    /// A section is missing.
    MissingSection {
        /// The missing section's tag.
        tag: [u8; 4],
    },
    /// The sections are not in the required order.
    SectionOutOfOrder {
        /// The tag that belonged here.
        expected: [u8; 4],
        /// The tag found.
        found: [u8; 4],
    },
    /// A section has a tag this format does not have.
    UnknownSection {
        /// The unknown tag.
        tag: [u8; 4],
    },
    /// A section appears twice.
    DuplicateSection {
        /// The repeated tag.
        tag: [u8; 4],
    },
    /// A section's bytes do not match its checksum.
    ChecksumMismatch {
        /// The section's tag.
        tag: [u8; 4],
    },
    /// The file ends early.
    Truncated,
    /// The bytes before the end tag do not match the end checksum.
    BadEndChecksum,
    /// Bytes follow the end checksum.
    TrailingBytes {
        /// How many.
        count: usize,
    },
    /// A section's contents do not decode.
    Decode {
        /// The section's tag.
        section: [u8; 4],
        /// What was wrong.
        error: CanonicalError,
    },
    /// The journal and pending commands are not one consistent history: sequence numbers must run from 0 without a gap,
    /// times must not go backwards or past the clock, and pending commands wait at the clock's own tick.
    InconsistentCommands {
        /// The sequence number of the first entry that breaks the rule.
        sequence: u64,
    },
    /// A pending command's bytes do not decode as a command.
    Command {
        /// The command's sequence number.
        sequence: u64,
        /// What was wrong.
        error: CanonicalError,
    },
    /// The state could not be encoded.
    Encode(CanonicalError),
}

fn tag_name(tag: [u8; 4]) -> String {
    String::from_utf8_lossy(&tag)
        .trim_end_matches('\0')
        .to_owned()
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => write!(f, "this is not a save file"),
            Self::UnknownFormat { found } => write!(f, "save format {found} is not supported"),
            Self::BuildMismatch { expected, found } => {
                write!(f, "the save is from build `{found}`, not `{expected}`")
            }
            Self::HashMismatch {
                which,
                expected,
                found,
            } => write!(
                f,
                "the save's {which} hash `{found}` is not the loaded `{expected}`"
            ),
            Self::MalformedHeader { reason } => write!(f, "the save header is malformed: {reason}"),
            Self::TickMismatch { header, clock } => {
                write!(
                    f,
                    "the header says tick {header} but the clock section says {clock}"
                )
            }
            Self::MissingSection { tag } => write!(f, "the {} section is missing", tag_name(*tag)),
            Self::SectionOutOfOrder { expected, found } => write!(
                f,
                "the {} section comes where {} belongs",
                tag_name(*found),
                tag_name(*expected)
            ),
            Self::UnknownSection { tag } => write!(f, "`{}` is not a section", tag_name(*tag)),
            Self::DuplicateSection { tag } => {
                write!(f, "the {} section appears twice", tag_name(*tag))
            }
            Self::ChecksumMismatch { tag } => {
                write!(
                    f,
                    "the {} section does not match its checksum",
                    tag_name(*tag)
                )
            }
            Self::Truncated => write!(f, "the save ends early"),
            Self::BadEndChecksum => write!(f, "the save does not match its end checksum"),
            Self::TrailingBytes { count } => write!(f, "{count} bytes follow the save"),
            Self::Decode { section, error } => {
                write!(
                    f,
                    "the {} section does not decode: {error}",
                    tag_name(*section)
                )
            }
            Self::InconsistentCommands { sequence } => {
                write!(f, "command {sequence} breaks the order of the journal")
            }
            Self::Command { sequence, error } => {
                write!(f, "pending command {sequence} does not decode: {error}")
            }
            Self::Encode(error) => write!(f, "the state cannot be encoded: {error}"),
        }
    }
}

impl Error for SaveError {}

/// A save: the header, the tick, the state, the commands waiting for the next boundary and the journal of those applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Save<S> {
    /// The header.
    pub meta: SaveMeta,
    /// The tick the save was taken at, a boundary: the hour that runs next.
    pub time: GameTime,
    /// The simulation state.
    pub state: S,
    /// The commands queued for the next boundary.
    pub pending: Vec<CommandRecord>,
    /// Every command applied so far, in order.
    pub journal: Vec<CommandRecord>,
}

/// A section as written: its tag, the `u64` length, the bytes and their `u64` FNV-1a checksum.
pub(crate) fn frame(tag: [u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 20);
    out.extend_from_slice(&tag);
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(payload);
    out.extend_from_slice(&fnv1a(payload).to_le_bytes());
    out
}

fn encode_records<'a>(
    records: impl ExactSizeIterator<Item = &'a CommandRecord>,
) -> Result<Vec<u8>, CanonicalError> {
    let mut out = Vec::new();
    encode_length(records.len(), &mut out)?;
    for record in records {
        record.encode(&mut out)?;
    }
    Ok(out)
}

/// The digest of a state: the FNV-1a hash of the framed `CLCK`, `STAT` and `PEND` sections, in order.
pub(crate) fn state_digest<'a, S: Canonical>(
    time: GameTime,
    state: &S,
    pending: impl ExactSizeIterator<Item = &'a CommandRecord>,
) -> Result<u64, CanonicalError> {
    let mut hash = Fnv1a::new();
    hash.update(&frame(CLOCK, &time.to_bytes()?));
    hash.update(&frame(STATE, &state.to_bytes()?));
    hash.update(&frame(PENDING, &encode_records(pending)?));
    Ok(hash.finish())
}

impl<S> Save<S> {
    /// Checks that the journal and the pending commands are one consistent history.
    pub(crate) fn check_commands(&self) -> Result<(), SaveError> {
        let mut previous = GameTime::from_hours(0);
        let journal = self.journal.iter().map(|record| (record, false));
        let pending = self.pending.iter().map(|record| (record, true));
        for (index, (record, is_pending)) in journal.chain(pending).enumerate() {
            let in_order = u64::try_from(index) == Ok(record.sequence)
                && record.time >= previous
                && record.time <= self.time
                && (!is_pending || record.time == self.time);
            if !in_order {
                return Err(SaveError::InconsistentCommands {
                    sequence: record.sequence,
                });
            }
            previous = record.time;
        }
        Ok(())
    }
}

impl<S: Canonical> Save<S> {
    /// The state digest of this save: see [`crate::Simulation::digest`].
    ///
    /// # Errors
    /// Returns [`CanonicalError::TooLong`] when the state is too long to encode.
    pub fn digest(&self) -> Result<u64, CanonicalError> {
        state_digest(self.time, &self.state, self.pending.iter())
    }

    /// The save file's bytes.
    ///
    /// # Errors
    /// Returns [`SaveError::MalformedHeader`] when the header holds a value a loader would refuse,
    /// [`SaveError::InconsistentCommands`] when the commands are not one history and [`SaveError::Encode`] when the state
    /// cannot be encoded.
    pub fn to_bytes(&self) -> Result<Vec<u8>, SaveError> {
        self.check_commands()?;
        let header = write_header(&self.meta, self.time.hours())?;
        let header_length = u32::try_from(header.len()).map_err(malformed)?;
        let mut out = MAGIC.to_vec();
        out.extend_from_slice(&header_length.to_le_bytes());
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(&frame(
            CLOCK,
            &self.time.to_bytes().map_err(SaveError::Encode)?,
        ));
        out.extend_from_slice(&frame(
            STATE,
            &self.state.to_bytes().map_err(SaveError::Encode)?,
        ));
        out.extend_from_slice(&frame(
            PENDING,
            &encode_records(self.pending.iter()).map_err(SaveError::Encode)?,
        ));
        out.extend_from_slice(&frame(
            JOURNAL,
            &encode_records(self.journal.iter()).map_err(SaveError::Encode)?,
        ));
        let checksum = fnv1a(&out);
        out.extend_from_slice(&END);
        out.extend_from_slice(&checksum.to_le_bytes());
        Ok(out)
    }

    /// Reads a save, insisting it belongs to the `expected` build and content.
    ///
    /// # Errors
    /// Returns the [`SaveError`] naming what is wrong; nothing is returned for a file with any fault.
    pub fn from_bytes(bytes: &[u8], expected: &Expected) -> Result<Self, SaveError> {
        if !bytes.starts_with(&MAGIC) {
            return Err(if MAGIC.starts_with(bytes) {
                SaveError::Truncated
            } else {
                SaveError::BadMagic
            });
        }
        let mut input = Reader::new(&bytes[MAGIC.len()..]);
        let header_length = input.length().map_err(|_| SaveError::Truncated)?;
        let header = input
            .take(header_length)
            .map_err(|_| SaveError::Truncated)?;
        let (mut meta, header_tick, log) = read_header(header)?;
        if meta.build != expected.build {
            return Err(SaveError::BuildMismatch {
                expected: expected.build.clone(),
                found: meta.build,
            });
        }
        for (which, wanted, found) in [
            (
                HashKind::Scenario,
                &expected.scenario_hash,
                &meta.scenario_hash,
            ),
            (HashKind::Map, &expected.map_hash, &meta.map_hash),
            (
                HashKind::Scripts,
                &expected.scripts_hash,
                &meta.scripts_hash,
            ),
            (HashKind::Rules, &expected.rules_hash, &meta.rules_hash),
        ] {
            if wanted != found {
                return Err(SaveError::HashMismatch {
                    which,
                    expected: wanted.clone(),
                    found: found.clone(),
                });
            }
        }

        let log = log.ok_or_else(|| malformed("log table is missing"))?;
        meta.log = log
            .try_into::<LogChoices>()
            .map_err(|e| malformed(format!("log: {e}")))?
            .validate()?;

        let mut sections: Vec<([u8; 4], &[u8])> = Vec::new();
        let end_start = loop {
            let before = bytes.len() - input.remaining();
            let tag = input.take_array::<4>().map_err(|_| SaveError::Truncated)?;
            if tag == END {
                break before;
            }
            let length = u64::decode(&mut input).map_err(|_| SaveError::Truncated)?;
            let length = usize::try_from(length).map_err(|_| SaveError::Truncated)?;
            let payload = input.take(length).map_err(|_| SaveError::Truncated)?;
            let checksum = u64::decode(&mut input).map_err(|_| SaveError::Truncated)?;
            if checksum != fnv1a(payload) {
                return Err(SaveError::ChecksumMismatch { tag });
            }
            sections.push((tag, payload));
        };
        let [clock, state, pending, journal] = order_sections(&sections)?;
        let end_checksum = u64::decode(&mut input).map_err(|_| SaveError::Truncated)?;
        if end_checksum != fnv1a(&bytes[..end_start]) {
            return Err(SaveError::BadEndChecksum);
        }
        input.finish().map_err(|error| match error {
            CanonicalError::TrailingBytes { count } => SaveError::TrailingBytes { count },
            _ => SaveError::Truncated,
        })?;

        let time = decode_section::<GameTime>(CLOCK, clock)?;
        if time.hours() != header_tick {
            return Err(SaveError::TickMismatch {
                header: header_tick,
                clock: time.hours(),
            });
        }
        let save = Self {
            meta,
            time,
            state: decode_section(STATE, state)?,
            pending: decode_section(PENDING, pending)?,
            journal: decode_section(JOURNAL, journal)?,
        };
        save.check_commands()?;
        Ok(save)
    }
}

fn decode_section<T: Canonical>(section: [u8; 4], bytes: &[u8]) -> Result<T, SaveError> {
    T::from_bytes(bytes).map_err(|error| SaveError::Decode { section, error })
}

/// The four sections' bytes in the required order, or the fault in the sections found.
fn order_sections<'a>(sections: &[([u8; 4], &'a [u8])]) -> Result<[&'a [u8]; 4], SaveError> {
    for (index, (tag, _)) in sections.iter().enumerate() {
        if !SECTION_ORDER.contains(tag) {
            return Err(SaveError::UnknownSection { tag: *tag });
        }
        if sections[..index].iter().any(|(earlier, _)| earlier == tag) {
            return Err(SaveError::DuplicateSection { tag: *tag });
        }
    }
    for wanted in SECTION_ORDER {
        if !sections.iter().any(|(tag, _)| *tag == wanted) {
            return Err(SaveError::MissingSection { tag: wanted });
        }
    }
    let mut ordered: [&[u8]; 4] = [&[]; 4];
    for (index, wanted) in SECTION_ORDER.into_iter().enumerate() {
        let (tag, payload) = sections[index];
        if tag != wanted {
            return Err(SaveError::SectionOutOfOrder {
                expected: wanted,
                found: tag,
            });
        }
        ordered[index] = payload;
    }
    Ok(ordered)
}

pub(crate) fn digest_section(
    base: u64,
    tag: [u8; 4],
    length: u64,
    reader: &mut impl std::io::Read,
) -> std::io::Result<u64> {
    let mut hash = Fnv1a::from_value(base);
    hash.update(&tag);
    hash.update(&length.to_le_bytes());
    let mut section = Fnv1a::new();
    let mut left = length;
    let mut buffer = [0_u8; 16384];
    while left > 0 {
        let count =
            usize::try_from(left.min(buffer.len() as u64)).map_err(std::io::Error::other)?;
        reader.read_exact(&mut buffer[..count])?;
        hash.update(&buffer[..count]);
        section.update(&buffer[..count]);
        left -= count as u64;
    }
    hash.update(&section.finish().to_le_bytes());
    Ok(hash.finish())
}

impl<S: Canonical> Save<S> {
    /// Digest the simulation and one length-known canonical external section.
    /// # Errors
    /// Returns an error on encoding failure or a short external reader.
    pub fn digest_with_section(
        &self,
        tag: [u8; 4],
        length: u64,
        reader: &mut impl std::io::Read,
    ) -> std::io::Result<u64> {
        digest_section(
            self.digest().map_err(std::io::Error::other)?,
            tag,
            length,
            reader,
        )
    }

    /// Stream length-known named sections after the normal state sections.
    /// # Errors
    /// Returns an I/O error, including a short section or failure to encode the save.
    pub fn write_with_sections(
        &self,
        output: &mut impl std::io::Write,
        sections: &mut [([u8; 4], u64, &mut dyn std::io::Read)],
    ) -> std::io::Result<()> {
        use std::io::{Error, ErrorKind};
        let core = self.to_bytes().map_err(Error::other)?;
        let core = &core[..core.len() - 12];
        let mut total = Fnv1a::new();
        total.update(core);
        output.write_all(core)?;
        let mut seen = std::collections::BTreeSet::new();
        for (tag, length, reader) in sections {
            if *tag == END || SECTION_ORDER.contains(tag) || !seen.insert(*tag) {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    "duplicate or reserved section",
                ));
            }
            let header = [tag.as_slice(), &length.to_le_bytes()].concat();
            output.write_all(&header)?;
            total.update(&header);
            let mut hash = Fnv1a::new();
            let mut left = *length;
            let mut buffer = [0_u8; 16384];
            while left > 0 {
                let count = usize::try_from(left.min(buffer.len() as u64)).map_err(Error::other)?;
                reader.read_exact(&mut buffer[..count])?;
                output.write_all(&buffer[..count])?;
                hash.update(&buffer[..count]);
                total.update(&buffer[..count]);
                left -= count as u64;
            }
            let checksum = hash.finish().to_le_bytes();
            output.write_all(&checksum)?;
            total.update(&checksum);
        }
        output.write_all(&END)?;
        output.write_all(&total.finish().to_le_bytes())
    }

    /// Read external sections into a newly created staging directory, removing it on any failure.
    /// Leaves the input positioned just after the verified END frame for a trailer reader.
    /// # Errors
    /// Returns an I/O error naming a corrupt or truncated section, or an invalid save.
    #[expect(
        clippy::too_many_lines,
        reason = "The staged read must validate every frame before publishing any section."
    )]
    pub fn read_with_sections(
        input: &mut impl std::io::Read,
        expected: &Expected,
        staging: &std::path::Path,
        tags: &[[u8; 4]],
    ) -> std::io::Result<(Self, Vec<std::path::PathBuf>)> {
        use std::io::{Error, ErrorKind, Write};
        std::fs::create_dir(staging)?;
        let result = (|| {
            let mut total = Fnv1a::new();
            let mut core = Vec::new();
            let mut prefix = [0_u8; 12];
            let mut magic = [0_u8; 8];
            let mut have = 0;
            while have < magic.len() {
                let n = input.read(&mut magic[have..])?;
                if n == 0 {
                    return Err(Error::other(if MAGIC.starts_with(&magic[..have]) {
                        "the save ends early"
                    } else {
                        "this is not a save file"
                    }));
                }
                have += n;
                if !MAGIC.starts_with(&magic[..have]) {
                    return Err(Error::other("this is not a save file"));
                }
            }
            prefix[..8].copy_from_slice(&magic);
            input.read_exact(&mut prefix[8..])?;
            total.update(&prefix);
            core.extend_from_slice(&prefix);
            let header_len =
                u32::from_le_bytes(prefix[8..12].try_into().map_err(Error::other)?) as usize;
            if header_len > 65536 {
                return Err(Error::new(ErrorKind::InvalidData, "header too large"));
            }
            let mut header = Vec::new();
            let mut remaining = header_len;
            let mut chunk = [0_u8; 4096];
            while remaining > 0 {
                let count = remaining.min(chunk.len());
                let read = input.read(&mut chunk[..count])?;
                if read == 0 {
                    return Err(Error::new(ErrorKind::UnexpectedEof, "truncated header"));
                }
                header.extend_from_slice(&chunk[..read]);
                remaining -= read;
            }
            read_header(&header).map_err(Error::other)?;
            total.update(&header);
            core.extend_from_slice(&header);
            for tag in SECTION_ORDER {
                let mut frame_header = [0_u8; 12];
                input.read_exact(&mut frame_header)?;
                if frame_header[..4] != tag {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        "core section out of order",
                    ));
                }
                let mut left =
                    u64::from_le_bytes(frame_header[4..].try_into().map_err(Error::other)?);
                total.update(&frame_header);
                core.extend_from_slice(&frame_header);
                let mut buffer = [0_u8; 16384];
                while left > 0 {
                    let count =
                        usize::try_from(left.min(buffer.len() as u64)).map_err(Error::other)?;
                    let read = input.read(&mut buffer[..count])?;
                    if read == 0 {
                        return Err(Error::new(
                            ErrorKind::UnexpectedEof,
                            format!("{} section: truncated", tag_name(tag)),
                        ));
                    }
                    total.update(&buffer[..read]);
                    core.extend_from_slice(&buffer[..read]);
                    left -= read as u64;
                }
                let mut checksum = [0_u8; 8];
                input
                    .read_exact(&mut checksum)
                    .map_err(|e| Error::new(e.kind(), format!("{} section: {e}", tag_name(tag))))?;
                total.update(&checksum);
                core.extend_from_slice(&checksum);
            }
            let mut files = Vec::new();
            for tag in tags {
                let name = String::from_utf8_lossy(tag).into_owned();
                let section_error = |error: &str| {
                    Error::new(ErrorKind::InvalidData, format!("{name} section: {error}"))
                };
                if !tag.iter().all(u8::is_ascii_alphanumeric) {
                    return Err(section_error("invalid tag"));
                }
                let mut header = [0_u8; 12];
                input
                    .read_exact(&mut header)
                    .map_err(|e| section_error(&e.to_string()))?;
                if header[..4] != *tag {
                    return Err(section_error("missing or out of order"));
                }
                total.update(&header);
                let mut left = u64::from_le_bytes(header[4..].try_into().map_err(Error::other)?);
                let path = staging.join(&name);
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)?;
                let mut hash = Fnv1a::new();
                let mut buffer = [0_u8; 16384];
                while left > 0 {
                    let count =
                        usize::try_from(left.min(buffer.len() as u64)).map_err(Error::other)?;
                    input
                        .read_exact(&mut buffer[..count])
                        .map_err(|e| section_error(&e.to_string()))?;
                    file.write_all(&buffer[..count])?;
                    hash.update(&buffer[..count]);
                    total.update(&buffer[..count]);
                    left -= count as u64;
                }
                let mut checksum = [0; 8];
                input
                    .read_exact(&mut checksum)
                    .map_err(|e| section_error(&e.to_string()))?;
                total.update(&checksum);
                if u64::from_le_bytes(checksum) != hash.finish() {
                    return Err(section_error("checksum mismatch"));
                }
                files.push(path);
            }
            let mut end = [0; 12];
            input.read_exact(&mut end)?;
            if end[..4] != END
                || u64::from_le_bytes(end[4..].try_into().map_err(Error::other)?) != total.finish()
            {
                return Err(Error::new(ErrorKind::InvalidData, "end checksum mismatch"));
            }
            let checksum = fnv1a(&core);
            core.extend_from_slice(&END);
            core.extend_from_slice(&checksum.to_le_bytes());
            let save = Self::from_bytes(&core, expected).map_err(Error::other)?;
            Ok((save, files))
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(staging);
        }
        result
    }
}
