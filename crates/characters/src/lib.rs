//! Backend-neutral live characters and their derived tiers.
#![deny(unsafe_code)]

mod archive_source;
pub mod body;
pub mod connections;
pub mod cycle;
pub mod epithets;
pub mod events;
pub mod figures;
mod fixtures;
pub mod generator;
pub mod genetics;
pub mod life;
mod log_source;
pub mod marriage;
pub mod mortality;
pub(crate) mod names;
mod persistence;
pub mod personality;
mod populations;
mod record;
pub mod skills;
pub mod start;
mod store;
pub mod ties;

pub use archive_source::{ArchiveSource, ArchiveView};
pub use connections::{PopTargets, opinion, top_up_chance_ppb};
pub use events::{EventError, LogSink, World};
pub use genetics::{Context, GeneticRecord, Mendel};
pub use life::{Departure, LifeRecord};
pub use log_source::{LogSource, LogView};
pub use persistence::{Archive, ArchiveSink, LifeLog, LogLine};
use persistence::{read_record, scan_archive};
pub use personality::{
    EventKind, LevelTrait, PersonalityRecord, Standing, StressKind, personality_opinion, threshold,
};
pub use populations::{Ledger, PopLocator, Populations, pop_genetics};
pub(crate) use record::StartMode;
#[cfg(feature = "test-fixtures")]
pub(crate) use record::Visits;
pub use record::{
    Character, Error, FULL_GRACE_YEARS, Lineage, NewCharacter, Office, Sex, Tier, UNKNOWN,
    UNKNOWN_PORTRAIT_KEY,
};
pub use store::{CharacterStore, character_stream};
use store::{child_record, culture_means};
pub use ties::{Orientation, Passion, PassionTarget, Strand, Ties};
