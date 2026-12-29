//! Character records, their canonical encoding, creation data and errors.

use crate::{
    Archive, Departure, GeneticRecord, LifeRecord, PersonalityRecord, PopLocator, Ties, events,
};
use ck_sim::{Canonical, CanonicalError, GameTime, Reader};
use std::collections::{BTreeMap, BTreeSet};

/// The placeholder for an ungenerated ancestor. It is never a live character.
pub const UNKNOWN: u64 = 0;

/// Portrait key reserved for the unknown character.
pub const UNKNOWN_PORTRAIT_KEY: &str = "unknown";

/// Years for which a character stays full after losing its last qualification.
pub const FULL_GRACE_YEARS: u16 = 5;

/// Character sex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sex {
    /// Male.
    Male,
    /// Female.
    Female,
}

/// Office that qualifies a character for full simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Office {
    /// Ruler.
    Ruler,
    /// Heir.
    Heir,
    /// High cleric.
    HighCleric,
}

macro_rules! enum_canonical {
    ($ty:ident { $($variant:ident = $tag:literal),+ $(,)? }) => {
        impl Canonical for $ty {
            fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> { { let tag: u8 = match self { $(Self::$variant => $tag,)+ }; tag.encode(out) } }
            fn decode(r: &mut Reader<'_>) -> Result<Self, CanonicalError> { match u8::decode(r)? { $($tag => Ok(Self::$variant),)+ tag => Err(CanonicalError::BadTag { ty: stringify!($ty), tag }) } }
        }
    };
}

enum_canonical!(Sex { Male = 0, Female = 1 });

enum_canonical!(Office { Ruler = 0, Heir = 1, HighCleric = 2 });

/// A live or archived character. Death dates are present only in the archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Character {
    /// Creation-order identifier.
    pub id: u64,
    /// Display name.
    pub name: String,
    /// Sex.
    pub sex: Sex,
    /// Birth date.
    pub birth: GameTime,
    /// Date of death, for archived records.
    pub death: Option<GameTime>,
    /// Stable pop location.
    pub pop: PopLocator,
    /// Father, or [`UNKNOWN`].
    pub father: u64,
    /// Mother, or [`UNKNOWN`].
    pub mother: u64,
    /// Spouse identifiers.
    pub spouses: Vec<u64>,
    /// Child identifiers.
    pub children: Vec<u64>,
    /// Current office.
    pub office: Option<Office>,
    /// Exclusive end of the grace period.
    pub full_until: Option<GameTime>,
    /// Genetics, final when the character is created. Boxed to keep the record small.
    pub genetics: Box<GeneticRecord>,
    /// Personality, stress and standing (CK-362).
    pub personality: PersonalityRecord,
    /// Attributes, deed counters, skills, use factors, focus and the holds-land flag (CK-363), the name pool and the pregnancy
    /// (CK-364). Boxed, as the genetics are, to keep the record small.
    pub life: Box<LifeRecord>,
    /// Orientation, the dates the place and pop were joined, strands and passions (CK-368). Boxed to keep the record small.
    pub ties: Box<Ties>,
}

impl Character {
    /// The population cell occupied by this character on a date.
    ///
    /// # Errors
    /// Refuses an invalid birth or current date.
    pub fn population_cell(
        &self,
        when: GameTime,
    ) -> Result<ck_economy::population::PersonCell, Error> {
        let today = when.date().map_err(|_| Error::Event)?;
        self.population_cell_on(today)
    }

    /// The population cell occupied by this character on a pre-decoded `today` date.
    ///
    /// # Errors
    /// Refuses an invalid birth date.
    pub fn population_cell_on(
        &self,
        today: ck_sim::Date,
    ) -> Result<ck_economy::population::PersonCell, Error> {
        let birth = self.birth.date().map_err(|_| Error::Event)?;
        Ok(self.population_cell_on_dates(birth, today))
    }

    /// The population cell occupied by this character given pre-decoded `birth` and `today` dates.
    #[must_use]
    pub(crate) fn population_cell_on_dates(
        &self,
        birth: ck_sim::Date,
        today: ck_sim::Date,
    ) -> ck_economy::population::PersonCell {
        let age = events::age_on(birth, today);
        let sex = match self.sex {
            Sex::Female => ck_economy::population::Sex::Woman,
            Sex::Male => ck_economy::population::Sex::Man,
        };
        ck_economy::population::PersonCell {
            sex,
            stage: ck_economy::population::stage_for_age(age, self.life.disability.disabled),
            childhood_mark: self.life.disability.childhood_mark,
        }
    }
    /// Whether this record is one the archive holds (CK-370 §2): exactly one of a dated death, an unknown death or an **abroad** state
    /// ([`Departure`]). A live record is none of them, and a record that is two at once is not canonical. An **abroad** record has **no pop**
    /// on the map: its place is empty (`generator::figure::no_pop`), so it names no pop of the economy.
    #[must_use]
    pub fn archivable(&self) -> bool {
        self.death.is_some() != (self.life.departure != Departure::None)
            && (self.life.departure != Departure::Abroad || self.pop.place.is_empty())
    }
    /// Whether this record is live: no death, and no archive state.
    #[must_use]
    pub fn is_live_form(&self) -> bool {
        self.death.is_none() && self.life.departure == Departure::None
    }
}

impl Canonical for Character {
    fn encode(&self, o: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.id.encode(o)?;
        self.name.encode(o)?;
        self.sex.encode(o)?;
        self.birth.encode(o)?;
        self.death.encode(o)?;
        self.pop.encode(o)?;
        self.father.encode(o)?;
        self.mother.encode(o)?;
        self.spouses.encode(o)?;
        self.children.encode(o)?;
        self.office.encode(o)?;
        self.full_until.encode(o)?;
        (*self.genetics).encode(o)?;
        self.personality.encode(o)?;
        (*self.life).encode(o)?;
        (*self.ties).encode(o)
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            id: u64::decode(r)?,
            name: String::decode(r)?,
            sex: Sex::decode(r)?,
            birth: GameTime::decode(r)?,
            death: Option::decode(r)?,
            pop: PopLocator::decode(r)?,
            father: u64::decode(r)?,
            mother: u64::decode(r)?,
            spouses: Vec::decode(r)?,
            children: Vec::decode(r)?,
            office: Option::decode(r)?,
            full_until: Option::decode(r)?,
            genetics: Box::new(GeneticRecord::decode(r)?),
            personality: PersonalityRecord::decode(r)?,
            life: Box::new(LifeRecord::decode(r)?),
            ties: Box::new(Ties::decode(r)?),
        })
    }
}

/// The data of a character about to be created.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewCharacter {
    /// Display name.
    pub name: String,
    /// Sex.
    pub sex: Sex,
    /// Birth date.
    pub birth: GameTime,
    /// Pop the character belongs to.
    pub pop: PopLocator,
    /// The house of a founder (CK-366): the key a caller gives (slice 8 gives real figures theirs), empty for a commoner. A child
    /// ignores it and takes the house of its birth from its parents.
    pub house: String,
}

impl NewCharacter {
    #[expect(
        clippy::too_many_arguments,
        reason = "the record is made of the id, both parents and the genetics, personality, life and ties made for it"
    )]
    pub(super) fn into_record(
        self,
        id: u64,
        father: u64,
        mother: u64,
        genetics: GeneticRecord,
        personality: PersonalityRecord,
        life: LifeRecord,
        ties: Ties,
    ) -> Character {
        Character {
            id,
            name: self.name,
            sex: self.sex,
            birth: self.birth,
            death: None,
            pop: self.pop,
            father,
            mother,
            spouses: Vec::new(),
            children: Vec::new(),
            office: None,
            full_until: None,
            genetics: Box::new(genetics),
            personality,
            life: Box::new(life),
            ties: Box::new(ties),
        }
    }
}

/// The parents of a child about to be created, and the archive that resolves an archived one.
#[derive(Clone, Copy, Debug)]
pub struct Lineage<'a> {
    /// Father: a live or archived man, or [`UNKNOWN`].
    pub father: u64,
    /// Mother: a live or archived woman, or [`UNKNOWN`].
    pub mother: u64,
    /// The archive that holds the dead.
    pub archive: &'a Archive,
}

/// The derived simulation tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// Detailed simulation.
    Full,
    /// Coarse simulation.
    Coarse,
}

/// An invalid store operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The character is missing or the placeholder.
    MissingCharacter,
    /// The target pop has no spare head.
    PopFull,
    /// The target place or pop slot does not exist.
    MissingPop,
    /// An identifier or grace date cannot be represented.
    Overflow,
    /// A relationship is invalid.
    InvalidRelationship,
    /// A father who is not a man or a mother who is not a woman.
    WrongSex,
    /// The genetic data does not allow the character to be made (an unseeded pop, or arithmetic that does not fit).
    Genetics,
    /// A parent's archived record could not be read.
    Archive,
    /// The pop's culture cannot be resolved, or the personality data has no mean for it (CK-362).
    Culture,
    /// Personality arithmetic whose result does not fit.
    Arithmetic,
    /// A standing change whose result does not fit signed 64 bits.
    StandingRange,
    /// `indulge` was given a name that is not one of the seven vice/virtue pairs.
    NotAVicePair,
    /// A negative stress amount.
    Amount,
    /// A trait level above 6.
    Level,
    /// A pop whose type, culture subgroup or luxuries the event engine cannot resolve (CK-363).
    Pop,
    /// An event whose arithmetic does not fit, or a counter that would overflow (CK-363).
    Event,
    /// Life-cycle arithmetic that does not fit, a pregnancy that cannot be delivered, or a pop whose religion or necessities the
    /// passes cannot resolve (CK-364).
    Lifecycle,
    /// The generator's data did not load, or a request that cannot be generated (a birth after today, a window that is empty) (CK-369).
    Generator,
    /// A role outside the role vocabulary (CK-369 §2).
    Role,
    /// A slot kind that is not one of the data's, or a slot that cannot be filled as asked (CK-369 §4).
    Slot,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

/// Settings that hold only while the 768 start runs (CK-370 §3): never saved, never part of a comparison of two states that differ in nothing else
/// (both are off in a saved or loaded store).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct StartMode {
    /// Generated pasts and the simulated lives of living figures stop at this day (the end of 752): the burn-in runs every later year
    /// once, for everyone. `None` in play, where a past runs to the day it is made.
    pub(crate) past_until: Option<GameTime>,
    /// Generated living relatives of a character in a clergy pop live outside it (§3 step 2), or abroad.
    pub(crate) relatives_beside_clergy: bool,
    /// The traits a real figure is never given (CK-370 §1), by identifier: a trait change that would cross the list is not made, so no effect
    /// of it follows and no line records it.
    pub(crate) excluded: BTreeMap<u64, Vec<(String, u8)>>,
    /// The living figures whose **generated** spouse a slot names (a `spouse_of_ruler` of theirs: CK-370 §5): that spouse is alive at the start
    /// and rolls neither the death curve nor a childbirth risk.
    pub(crate) slot_protected: BTreeSet<u64>,
    /// A generated spouse whose fate the household's timeline has not yet decided (CK-370 §5): live in the store so that lineage and marriage
    /// can refer to it, but **not counted** against its pop's heads, so that one who dies before the opening never charges (or raises) a head.
    /// The household charges the head once she is known to survive.
    pub(crate) pending: BTreeSet<u64>,
}

/// A test-only counter that never takes part in a comparison of two stores.
#[cfg(feature = "test-fixtures")]
#[derive(Clone, Debug, Default)]
pub(crate) struct Visits(pub(crate) std::cell::Cell<u64>);

#[cfg(feature = "test-fixtures")]
impl PartialEq for Visits {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[cfg(feature = "test-fixtures")]
impl Eq for Visits {}
