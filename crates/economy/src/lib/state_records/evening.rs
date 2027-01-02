//! The keeping work that is left for the evening, as it is saved.

use crate::building_records::{BuildingState, LevelRecord, RecipeFraction};
use crate::economy_state::PlaceState;
use crate::fractions::Fraction;
use crate::rules_data::Rules;
use ck_sim::{Canonical, CanonicalError, Reader};

/// The work one level's keeping recipes may still do in the evening, with that day's factors as noon left them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EveningWork {
    /// The building's place among the place's buildings.
    pub building: u32,
    /// The level's lasting number.
    pub level: u32,
    /// The days of work that noon left.
    pub work: SavedAmount,
    /// The upkeep's factor in thousandths, and the tools' factor.
    pub factor_pm: u16,
    /// The factor of the tools.
    pub tools: SavedAmount,
}

/// An exact amount as a save keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedAmount {
    whole: u64,
    part: Option<RecipeFraction>,
}

impl SavedAmount {
    /// The amount as it is saved. None if it does not fit.
    #[must_use]
    pub fn new(value: &Fraction) -> Option<Self> {
        let (whole, part) = crate::state_records::work::split_saved(value)?;
        Some(Self { whole, part })
    }

    pub(crate) fn value(&self) -> Option<Fraction> {
        crate::state_records::work::saved_quantity(self.whole, self.part.as_ref())
    }
}

/// What a carried row stands for in the place as it is now.
pub enum Row<'a> {
    /// Its building or level is no longer at work, or keeps nothing: no error, and nothing to do.
    Retired,
    /// It is at work.
    Live {
        /// The level that keeps food.
        record: &'a LevelRecord,
        /// The work it has left.
        work: Fraction,
        /// The use of tools it has left.
        tools: Fraction,
    },
}

/// The one boundary for carried rows, which the check of a pending supper and the step both use.
///
/// Returns nothing for a malformed list: a row that names no building or level of the place, a level named twice, or an amount or a
/// factor outside its bounds.
pub fn read_rows<'a>(
    rules: &Rules,
    place: &'a PlaceState,
    rows: &[EveningWork],
) -> Option<Vec<Row<'a>>> {
    let mut seen = std::collections::BTreeSet::new();
    rows.iter()
        .map(|row| {
            let building = place.buildings.get(usize::try_from(row.building).ok()?)?;
            let record = building
                .level_records
                .iter()
                .find(|record| record.number == row.level)?;
            let (work, tools) = (row.work.value()?, row.tools.value()?);
            let whole = Fraction::integer(1);
            if !seen.insert((row.building, row.level))
                || row.factor_pm > 1000
                || tools.cmp(&whole).is_gt()
                || tools.cmp(&Fraction::ratio(1, 2)).is_lt()
            {
                return None;
            }
            Some(if keeps(rules, building, record)? {
                Row::Live {
                    record,
                    work,
                    tools,
                }
            } else {
                Row::Retired
            })
        })
        .collect()
}

/// Whether a level stands in a building at work and its method has a keeping recipe.
#[must_use]
pub fn keeps(rules: &Rules, building: &BuildingState, record: &LevelRecord) -> Option<bool> {
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == building.kind)?;
    let method = definition
        .methods
        .get(usize::try_from(record.method).ok()?)?;
    Some(!building.abandoned && !record.paused && crate::method_rules::has_keeping(rules, method))
}

/// Whether carried rows fit the place.
pub(crate) fn valid_rows(rules: &Rules, place: &PlaceState, rows: &[EveningWork]) -> bool {
    read_rows(rules, place, rows).is_some()
}

/// The goods a building holds as its own. A storehouse's are those of the common store.
#[must_use]
pub fn store(building: &BuildingState) -> &[u64] {
    let accounts = building.storehouse_accounts.as_ref();
    accounts.map_or(&building.stock, |accounts| &accounts.communal)
}

impl Canonical for SavedAmount {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.whole.encode(out)?;
        self.part.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            whole: u64::decode(input)?,
            part: Option::decode(input)?,
        })
    }
}

impl Canonical for EveningWork {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.building.encode(out)?;
        self.level.encode(out)?;
        self.work.encode(out)?;
        self.factor_pm.encode(out)?;
        self.tools.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            building: u32::decode(input)?,
            level: u32::decode(input)?,
            work: SavedAmount::decode(input)?,
            factor_pm: u16::decode(input)?,
            tools: SavedAmount::decode(input)?,
        })
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl EveningWork {
    /// Sets `building` for invalid-save tests.
    pub(crate) fn test_set_building(&mut self, building: u32) {
        self.building = building;
    }

    /// Sets `level` for invalid-save tests.
    pub(crate) fn test_set_level(&mut self, level: u32) {
        self.level = level;
    }

    /// Sets `factor_pm` for invalid-save tests.
    pub(crate) fn test_set_factor_pm(&mut self, factor_pm: u16) {
        self.factor_pm = factor_pm;
    }

    /// Sets `tools` from `value` for invalid-save tests.
    #[must_use]
    pub(crate) fn test_set_tools(&mut self, value: &Fraction) -> Option<()> {
        self.tools = SavedAmount::new(value)?;
        Some(())
    }

    /// Returns the level index of this keeping row.
    #[must_use]
    pub(crate) const fn test_level(&self) -> u32 {
        self.level
    }
}
