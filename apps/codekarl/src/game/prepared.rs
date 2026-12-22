//! Prepared-start files: a record and its state are read from the same open file.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

/// An immutable private copy of source assets for one startup. The source is read once;
/// generation and the input records both read the resulting snapshot.
pub(super) struct Snapshot {
    root: PathBuf,
}

impl Snapshot {
    pub(super) fn new(source: &Path, parent: &Path) -> io::Result<Self> {
        let root = super::character_storage::Storage::fresh_path(parent)?;
        fs::create_dir(&root)?;
        let result = copy_tree(source, &root);
        if let Err(error) = result {
            let _ = fs::remove_dir_all(&root);
            return Err(error);
        }
        Ok(Self { root })
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn copy_tree(source: &Path, destination: &Path) -> io::Result<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = destination.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir(&target)?;
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), target)?;
        } else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "asset snapshot contains a non-regular entry",
            ));
        }
    }
    Ok(())
}

const MAGIC: &[u8; 8] = b"CKPREP01";
const MAX_RECORD: usize = 64 * 1024;

/// Opens one complete part and leaves the file positioned at its state.
pub(super) fn open(path: &Path) -> io::Result<(Vec<u8>, File)> {
    let mut file = File::open(path)?;
    let mut prefix = [0; 12];
    file.read_exact(&mut prefix)?;
    if &prefix[..8] != MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid prepared part",
        ));
    }
    let length = u32::from_le_bytes(prefix[8..].try_into().expect("four bytes")) as usize;
    if length > MAX_RECORD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "prepared record too large",
        ));
    }
    let mut record = vec![0; length];
    file.read_exact(&mut record)?;
    let mut checksum = [0; 32];
    file.read_exact(&mut checksum)?;
    if Sha256::digest(&record).as_slice() != checksum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "damaged prepared record",
        ));
    }
    Ok((record, file))
}

/// Stages a part in a builder-specific file and replaces its destination only after writing it.
pub(super) fn publish(
    path: &Path,
    record: &[u8],
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    if record.len() > MAX_RECORD {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "prepared record too large",
        ));
    }
    super::saves::write_stream_atomically(path, true, |file| {
        file.write_all(MAGIC)?;
        file.write_all(
            &u32::try_from(record.len())
                .expect("bounded record")
                .to_le_bytes(),
        )?;
        file.write_all(record)?;
        file.write_all(&Sha256::digest(record))?;
        write(file)
    })
}

/// A framed, named record, so a stale part can name the input that changed.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Record(Vec<(&'static str, String)>);

impl Record {
    pub(super) fn new(fields: Vec<(&'static str, String)>) -> Self {
        Self(fields)
    }

    pub(super) fn bytes(&self) -> Vec<u8> {
        let mut text = String::new();
        for (name, value) in &self.0 {
            text.push_str(name);
            text.push('=');
            text.push_str(value);
            text.push('\n');
        }
        text.into_bytes()
    }

    fn mismatch(&self, other: &[u8]) -> String {
        let Ok(text) = std::str::from_utf8(other) else {
            return "damaged record".into();
        };
        let lines = text.lines().collect::<Vec<_>>();
        for (index, (name, value)) in self.0.iter().enumerate() {
            if lines.get(index).copied() != Some(format!("{name}={value}").as_str()) {
                return format!("{name} changed");
            }
        }
        "record changed".into()
    }
}

pub(super) fn people_record(
    identity: &super::saves::Identity,
    asset_root: &Path,
    seed: u64,
    start: ck_sim::Date,
    economy: &ck_economy::EconomyState,
    starts: Option<&[ck_economy::StartLocation]>,
) -> Result<Record, String> {
    let mut fields = vec![
        ("build", identity.build.clone()),
        ("scenario", identity.scenario_hash.clone()),
        (
            "character rules",
            super::hashes::character_rules_hash(asset_root)?,
        ),
        ("start seed", format!("{seed:016x}")),
        (
            "start",
            format!(
                "{}-{}-{}-{}",
                start.year, start.month, start.day, start.hour
            ),
        ),
        (
            "starting economy",
            digest(&ck_sim::Canonical::to_bytes(economy).map_err(|e| e.to_string())?),
        ),
    ];
    if let Some(starts) = starts {
        fields.extend([
            (
                "opening rules",
                super::hashes::opening_rules_hash(asset_root)?,
            ),
            (
                "opening stocks version",
                ck_economy::opening_replay::OPENING_STOCKS_RULE_VERSION.to_string(),
            ),
            ("land", super::hashes::opening_land_hash(starts)),
        ]);
    }
    Ok(Record::new(fields))
}

pub(super) fn opening_record(
    identity: &super::saves::Identity,
    seed: u64,
    rules: Option<&ck_economy::Rules>,
    state: &super::GameState,
    storage: &Path,
    handoff: Option<&ck_economy::opening_replay::StageAHandoff>,
    degree_hours: &std::collections::BTreeMap<String, u64>,
) -> Result<Record, String> {
    let mut fields = vec![
        ("build", identity.build.clone()),
        ("scenario", identity.scenario_hash.clone()),
        ("map", identity.map_hash.clone()),
        ("scripts", identity.scripts_hash.clone()),
        ("rules", identity.rules_hash.clone()),
        (
            "trade looks",
            rules
                .is_some_and(|rules| rules.expedition.looks)
                .to_string(),
        ),
        ("start seed", format!("{seed:016x}")),
        (
            "people",
            people_digest(state, storage, handoff).map_err(|e| e.to_string())?,
        ),
    ];
    if rules.is_some() {
        fields.push((
            "first day degree hours",
            digest(format!("{degree_hours:?}").as_bytes()),
        ));
    }
    Ok(Record::new(fields))
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Digest the canonical world and the exact external sections used to build the opening.
pub(super) fn people_digest(
    state: &super::GameState,
    storage: &Path,
    handoff: Option<&ck_economy::opening_replay::StageAHandoff>,
) -> io::Result<String> {
    use ck_sim::Canonical;
    let mut hash = Sha256::new();
    let state = state.to_bytes().map_err(io::Error::other)?;
    hash.update((state.len() as u64).to_le_bytes());
    hash.update(state);
    if let Some(handoff) = handoff {
        let bytes = handoff.to_bytes().map_err(io::Error::other)?;
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    for name in ["ARCH", "LOGS"] {
        let mut file = File::open(storage.join(name))?;
        hash.update(file.metadata()?.len().to_le_bytes());
        io::copy(&mut file, &mut hash)?;
    }
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn part_identity(
    identity: &super::saves::Identity,
    record: &Record,
) -> super::saves::Identity {
    let mut identity = identity.clone();
    identity.scenario_hash = digest(&record.bytes());
    identity.map_hash = "0".into();
    identity.scripts_hash = "0".into();
    identity.rules_hash = "0".into();
    identity
}

/// Load the record and save from the same descriptor, extracting private character storage.
pub(super) fn load_part(
    path: &Path,
    record: &Record,
    identity: &super::saves::Identity,
    time: ck_sim::GameTime,
    seed: u64,
    parent: &Path,
    handoff_rules: Option<&ck_economy::Rules>,
) -> Result<
    (
        super::GameState,
        super::character_storage::Storage,
        Option<ck_economy::opening_replay::StageAHandoff>,
    ),
    String,
> {
    use ck_sim::Canonical;
    let (found, mut file) =
        open(path).map_err(|error| format!("unavailable or damaged: {error}"))?;
    if found != record.bytes() {
        return Err(record.mismatch(&found));
    }
    let staging =
        super::character_storage::Storage::fresh_path(parent).map_err(|error| error.to_string())?;
    let (save, _) = ck_sim::Save::<super::GameState>::read_with_sections(
        &mut file,
        &part_identity(identity, record).expected(),
        &staging,
        &[*b"ARCH", *b"LOGS"],
    )
    .map_err(|error| format!("damaged part: {error}"))?;
    let storage = super::character_storage::Storage::at(staging, None, None, None);
    let handoff = if let Some(rules) = handoff_rules {
        let mut checksum = [0; 32];
        file.read_exact(&mut checksum)
            .map_err(|error| format!("missing handoff: {error}"))?;
        // Its canonical size is fixed by the state, except for the place identifiers.
        let expected = ck_economy::opening_replay::StageAHandoff {
            rule_version: ck_economy::opening_replay::OPENING_STOCKS_RULE_VERSION,
            places: save
                .state
                .economy
                .places
                .iter()
                .map(|place| ck_economy::opening_replay::StageAPlace {
                    place_id: place.id.clone(),
                    gross_produced: vec![0; rules.goods.len()],
                    export_surplus: vec![0; rules.goods.len()],
                })
                .collect(),
        }
        .to_bytes()
        .map_err(|error| error.to_string())?;
        let mut bytes = vec![0; expected.len()];
        file.read_exact(&mut bytes)
            .map_err(|error| format!("damaged handoff: {error}"))?;
        if Sha256::digest(&bytes).as_slice() != checksum {
            return Err("damaged handoff checksum".into());
        }
        let handoff = ck_economy::opening_replay::StageAHandoff::from_bytes(&bytes)
            .map_err(|error| format!("damaged handoff: {error}"))?;
        handoff
            .validate_for_state(rules, &save.state.economy)
            .map_err(|error| error.to_string())?;
        Some(handoff)
    } else {
        None
    };
    let mut extra = [0; 1];
    if file.read(&mut extra).map_err(|error| error.to_string())? != 0
        || save.time != time
        || save.meta.seed != seed
        || !save.pending.is_empty()
        || !save.journal.is_empty()
    {
        return Err("damaged part: unexpected state or trailing bytes".into());
    }
    super::character_storage::Storage::validate(&storage.path, &save.state)
        .map_err(|error| format!("damaged part: {error}"))?;
    Ok((save.state, storage, handoff))
}

#[expect(
    clippy::too_many_arguments,
    reason = "The prepared part binds canonical state, character sections and replay handoff in one file."
)]
pub(super) fn save_part(
    path: &Path,
    record: &Record,
    identity: &super::saves::Identity,
    time: ck_sim::GameTime,
    seed: u64,
    state: &super::GameState,
    storage: &Path,
    handoff: Option<&ck_economy::opening_replay::StageAHandoff>,
) -> io::Result<()> {
    use ck_sim::Canonical;
    let save = ck_sim::Save {
        meta: part_identity(identity, record).meta(seed),
        time,
        state: state.clone(),
        pending: Vec::new(),
        journal: Vec::new(),
    };
    publish(path, &record.bytes(), |output| {
        let mut archive = File::open(storage.join("ARCH"))?;
        let mut logs = File::open(storage.join("LOGS"))?;
        let archive_len = archive.metadata()?.len();
        let logs_len = logs.metadata()?.len();
        save.write_with_sections(
            output,
            &mut [
                (*b"ARCH", archive_len, &mut archive),
                (*b"LOGS", logs_len, &mut logs),
            ],
        )?;
        if let Some(handoff) = handoff {
            let bytes = handoff.to_bytes().map_err(io::Error::other)?;
            output.write_all(&Sha256::digest(&bytes))?;
            output.write_all(&bytes)?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn snapshot_keeps_the_bytes_read_even_when_the_source_changes() {
        let dir = std::env::temp_dir().join(format!(
            "ck-snapshot-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let source = dir.join("source");
        fs::create_dir_all(source.join("nested")).unwrap();
        fs::write(source.join("nested/rules"), b"before").unwrap();
        let snapshot = Snapshot::new(&source, &dir).unwrap();
        fs::write(source.join("nested/rules"), b"after").unwrap();
        assert_eq!(
            fs::read(snapshot.root().join("nested/rules")).unwrap(),
            b"before"
        );
        let path = snapshot.root().to_owned();
        drop(snapshot);
        assert!(!path.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_open_reader_survives_replacement_and_a_damaged_record_is_refused() {
        let dir = std::env::temp_dir().join(format!(
            "ck-prepared-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let path = dir.join("people");
        publish(&path, b"first", |file| file.write_all(b"old state")).unwrap();
        let (record, mut reader) = open(&path).unwrap();
        publish(&path, b"second", |file| file.write_all(b"new state")).unwrap();
        let mut old = Vec::new();
        reader.read_to_end(&mut old).unwrap();
        assert_eq!(record, b"first");
        assert_eq!(old, b"old state");
        let (record, mut reader) = open(&path).unwrap();
        let mut new = Vec::new();
        reader.read_to_end(&mut new).unwrap();
        assert_eq!(record, b"second");
        assert_eq!(new, b"new state");
        let mut bytes = fs::read(&path).unwrap();
        bytes[12] ^= 1;
        fs::write(&path, bytes).unwrap();
        assert!(open(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn concurrent_builders_publish_whole_files_in_either_order() {
        for reverse in [false, true] {
            let dir = std::env::temp_dir().join(format!(
                "ck-prepared-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let path = dir.join("opening");
            let (ready_tx, ready_rx) = std::sync::mpsc::channel();
            let mut gates = Vec::new();
            let mut builders = Vec::new();
            for value in [b'a', b'b'] {
                let path = path.clone();
                let ready = ready_tx.clone();
                let (go, wait) = std::sync::mpsc::channel();
                gates.push(go);
                builders.push(std::thread::spawn(move || {
                    publish(&path, &[value], |file| {
                        file.write_all(&[value; 1024])?;
                        ready.send(value).unwrap();
                        wait.recv().unwrap();
                        Ok(())
                    })
                    .unwrap();
                }));
            }
            ready_rx.recv().unwrap();
            ready_rx.recv().unwrap();
            let first = usize::from(reverse);
            gates[first].send(()).unwrap();
            builders.remove(first).join().unwrap();
            gates[1 - first].send(()).unwrap();
            builders.remove(0).join().unwrap();
            let (record, mut file) = open(&path).unwrap();
            let mut contents = Vec::new();
            file.read_to_end(&mut contents).unwrap();
            assert_eq!(record, vec![if reverse { b'a' } else { b'b' }]);
            assert_eq!(contents, vec![record[0]; 1024]);
            fs::remove_dir_all(dir).unwrap();
        }
    }
}
