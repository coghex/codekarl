#![deny(clippy::float_arithmetic)]
//! Transaction journal, staged archive and log, and commit result.

use crate::{
    ArchiveSink, Character, CharacterStore, Populations, UNKNOWN,
    events::{EventError, LogSink},
};
use ck_economy::MoveUndo;
use ck_sim::GameTime;
use std::collections::{BTreeMap, BTreeSet};

/// The journal of one transaction: what it needs to put the store back as it was.
#[derive(Debug)]
pub(crate) struct Txn {
    next_id: u64,
    root: u64,
    /// The live characters this transaction made, in order.
    pub(crate) created: Vec<u64>,
    /// The archived characters this transaction made, in order.
    pub(crate) archived: Vec<u64>,
    saved: BTreeMap<u64, Character>,
    /// The minor houses this transaction named, which a rollback forgets (CK-375).
    pub(super) named_houses: Vec<String>,
    moves: Vec<MoveUndo>,
    /// The natural deaths a generation rolled for a relative it kept **live** (`defer_death`), by identifier: the date and the cause. The
    /// caller runs the relative's timeline (a wife's deliveries) and archives it at the earliest end it finds.
    pub(crate) relative_deaths: BTreeMap<u64, (GameTime, String)>,
}

impl Txn {
    pub(super) fn begin(store: &CharacterStore) -> Self {
        Self {
            next_id: store.next_id,
            root: store.root,
            created: Vec::new(),
            archived: Vec::new(),
            saved: BTreeMap::new(),
            named_houses: Vec::new(),
            moves: Vec::new(),
            relative_deaths: BTreeMap::new(),
        }
    }

    /// Keep the original of a live character the transaction is about to change.
    pub(crate) fn touch(&mut self, store: &CharacterStore, id: u64) {
        if !self.created.contains(&id)
            && let Some(original) = store.live.get(&id)
        {
            self.saved.entry(id).or_insert_with(|| original.clone());
        }
    }

    /// Keep the undo of a head move.
    pub(crate) fn moved(&mut self, undo: MoveUndo) {
        self.moves.push(undo);
    }

    pub(super) fn rollback<P: Populations>(self, store: &mut CharacterStore, populations: &P) {
        for id in self.created.iter().rev() {
            store.take(*id);
            store.start.pending.remove(id);
        }
        for (_, original) in self.saved {
            store.put(original);
        }
        store.next_id = self.next_id;
        store.root = self.root;
        for key in &self.named_houses {
            store.house_names.remove(key);
        }
        for undo in self.moves.iter().rev() {
            populations.restore_move(undo);
        }
    }
}

/// An archive read through the transaction: the records it has made but not yet appended are visible, and nothing is written until the
/// commit.
pub(crate) struct Stage<'a, A> {
    pub(super) inner: &'a A,
    pub(super) buffer: Vec<Character>,
}

impl<A: ArchiveSink> ArchiveSink for Stage<'_, A> {
    fn append(&mut self, record: &Character) -> std::io::Result<()> {
        if record.id == UNKNOWN
            || !record.archivable()
            || self.buffer.iter().any(|held| held.id == record.id)
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid or duplicate archive id",
            ));
        }
        self.buffer.push(record.clone());
        Ok(())
    }

    fn get(&self, id: u64) -> std::io::Result<Option<Character>> {
        if let Some(held) = self.buffer.iter().find(|held| held.id == id) {
            return Ok(Some(held.clone()));
        }
        self.inner.get(id)
    }

    fn house_in_use(&self, house: &str) -> std::io::Result<bool> {
        if self
            .buffer
            .iter()
            .any(|held| held.life.house == house || held.life.house_of_birth == house)
        {
            return Ok(true);
        }
        self.inner.house_in_use(house)
    }

    fn children_of(&self, parent: u64) -> std::io::Result<Vec<u64>> {
        let mut found: BTreeSet<u64> = self.inner.children_of(parent)?.into_iter().collect();
        found.extend(
            self.buffer
                .iter()
                .filter(|held| held.father == parent || held.mother == parent)
                .map(|held| held.id),
        );
        Ok(found.into_iter().collect())
    }
}

/// The life-log lines of a transaction, held back until its commit.
#[derive(Debug, Default)]
pub(crate) struct StagedLog {
    pub(super) lines: Vec<(u64, GameTime, String)>,
}

impl LogSink for StagedLog {
    fn append(&mut self, id: u64, date: GameTime, text: &str) -> std::io::Result<()> {
        self.lines.push((id, date, text.to_owned()));
        Ok(())
    }
}

/// What a committed transaction returns besides its own value.
pub(crate) struct Committed<R> {
    pub(crate) value: R,
    pub(crate) archived: Vec<u64>,
    pub(crate) created: Vec<u64>,
    pub(crate) output: Option<EventError>,
}
