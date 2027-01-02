//! Saved records of people on the move, and of food credit on its way.

use crate::state_records::spoilage::moved_remainder;
use ck_sim::{Canonical, CanonicalError, Reader};

/// The part of a claim saved with a level or a destination in a pending move: of ore, or of the forest or bog a level
/// cuts beyond its place's land.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedOreClaim {
    /// Locally owned ore, or own cells in thousandths, assigned to the level.
    pub local_pm: u64,
    /// Outside cell indices in ascending order.
    pub cells: Vec<u32>,
}

impl Canonical for SavedOreClaim {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.local_pm.encode(out)?;
        self.cells.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            local_pm: u64::decode(input)?,
            cells: Vec::decode(input)?,
        })
    }
}

/// A contiguous run of units with the step's whole-kcal credit divided by largest remainder.
#[derive(Clone, Debug)]
pub struct CreditLot {
    /// How many units.
    pub units: u64,
    /// The kcal of each of them.
    pub per_unit: u64,
    /// How many of them have one kcal more.
    pub extra: u64,
    /// Spoilage remainder carried by this lot, in millionths of a whole unit.
    pub spoilage_age: u128,
    /// An owner's wage from its building's saved make, still being routed.
    /// Holds the good's price that day (CK-655).
    pub owner_move: Option<u64>,
    /// A daily output lot becomes make only if its source building retains it.
    pub own_make: bool,
}

impl CreditLot {
    /// Divides the kcal among the units. None if there is kcal and no unit.
    #[must_use]
    pub fn new(units: u64, kcal: u64) -> Option<Self> {
        if units == 0 {
            return (kcal == 0).then_some(Self {
                units: 0,
                per_unit: 0,
                extra: 0,
                spoilage_age: 0,
                owner_move: None,
                own_make: false,
            });
        }
        Some(Self {
            units,
            per_unit: kcal / units,
            extra: kcal % units,
            spoilage_age: 0,
            owner_move: None,
            own_make: false,
        })
    }

    pub(crate) fn take(&mut self, units: u64) -> Option<Self> {
        if units > self.units {
            return None;
        }
        let extra = units.min(self.extra);
        let age = moved_remainder(self.units, self.spoilage_age, units)?;
        self.spoilage_age = self.spoilage_age.checked_sub(age)?;
        self.units -= units;
        self.extra -= extra;
        Some(Self {
            units,
            per_unit: self.per_unit,
            extra,
            spoilage_age: age,
            owner_move: self.owner_move,
            own_make: self.own_make,
        })
    }

    pub(crate) fn kcal(&self) -> Option<u64> {
        self.units
            .checked_mul(self.per_unit)?
            .checked_add(self.extra)
    }
}

/// What one payday-style split of a building's output left to settle: the wages' worth, and for each good the amounts that did
/// not fit where they were sent (a store the receiver had no room in, or the building's overhead), by building and good.
pub type PendingOverflow = Vec<(usize, usize, Vec<(Option<usize>, CreditLot)>)>;

/// A source record as identified when the building decided to move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedSource {
    /// Stable record number at the decision.
    pub number: u32,
    /// Source method index at the decision.
    pub method: u32,
    /// Source ground at the decision.
    pub ground: Option<String>,
}

/// The new levels of one method in a move, beside those of its target (CK-776).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedLevels {
    /// The method index.
    pub method: u32,
    /// Ground for each new level.
    pub grounds: Vec<Option<String>>,
    /// Ore claims planned for each new level, empty for other methods.
    pub ore_claims: Vec<SavedOreClaim>,
}

/// A move saved between its decision day and the next first of the month.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedMove {
    /// Ore claims planned for each destination, empty for other methods.
    pub ore_claims: Vec<SavedOreClaim>,
    /// The building's record version at the decision.
    pub records_version: u64,
    /// The source records selected for replacement.
    pub sources: Vec<PlannedSource>,
    /// The destination method index.
    pub target: u32,
    /// Destination ground for each new level.
    pub grounds: Vec<Option<String>>,
    /// The new levels of other work that feed the destination's, placed with them or not at all (CK-776).
    pub feeders: Vec<PlannedLevels>,
    /// A downsize instead of a move (CK-541 §3.5): the record numbers it removes, in the order the look saved. The unused
    /// units go first and are not listed. A downsize has no sources, target or grounds.
    pub downsize: Option<Vec<u32>>,
}

impl Canonical for PlannedSource {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.number.encode(out)?;
        self.method.encode(out)?;
        self.ground.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            number: u32::decode(input)?,
            method: u32::decode(input)?,
            ground: Option::<String>::decode(input)?,
        })
    }
}

impl Canonical for PlannedLevels {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.method.encode(out)?;
        self.grounds.encode(out)?;
        self.ore_claims.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            method: u32::decode(input)?,
            grounds: Vec::<Option<String>>::decode(input)?,
            ore_claims: Vec::decode(input)?,
        })
    }
}

impl Canonical for PlannedMove {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.records_version.encode(out)?;
        self.sources.encode(out)?;
        self.target.encode(out)?;
        self.grounds.encode(out)?;
        self.ore_claims.encode(out)?;
        self.feeders.encode(out)?;
        self.downsize.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            records_version: u64::decode(input)?,
            sources: Vec::<PlannedSource>::decode(input)?,
            target: u32::decode(input)?,
            grounds: Vec::<Option<String>>::decode(input)?,
            ore_claims: Vec::decode(input)?,
            feeders: Vec::<PlannedLevels>::decode(input)?,
            downsize: Option::<Vec<u32>>::decode(input)?,
        })
    }
}
