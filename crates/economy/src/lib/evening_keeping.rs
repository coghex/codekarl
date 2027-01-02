//! The evening's keeping work: what noon hands supper, and the step that works it once the homes have eaten (CK-792).

use super::{
    BuildingState, Canonical, CanonicalError, DataError, Date, LevelRecord, PlaceState, Reader,
    Rules, contracts, daily_ledger, daily_recipe, daily_stage, is_craft_workshop, missing_data,
    total_stored_goods,
};
use crate::{RecipeFraction, fractions::Fraction};

#[cfg(test)]
#[path = "evening_keeping_tests.rs"]
pub(crate) mod tests;

/// The work one level's keeping recipes may still do in the evening, with that day's factors as noon left them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EveningWork {
    /// The building's place among the place's buildings.
    pub(crate) building: u32,
    /// The level's lasting number.
    pub(crate) level: u32,
    pub(crate) work: SavedAmount,
    /// The upkeep's factor in thousandths, and the tools' factor.
    pub(crate) factor_pm: u16,
    pub(crate) tools: SavedAmount,
}

/// An exact amount as a save keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SavedAmount {
    whole: u64,
    part: Option<RecipeFraction>,
}

impl SavedAmount {
    fn new(value: &Fraction) -> Option<Self> {
        let (whole, part) = daily_recipe::split_saved(value)?;
        Some(Self { whole, part })
    }

    fn value(&self) -> Option<Fraction> {
        daily_recipe::saved_quantity(self.whole, self.part.as_ref())
    }
}

/// What a carried row stands for in the place as it is now.
enum Row<'a> {
    /// Its building or level is no longer at work, or keeps nothing: no error, and nothing to do.
    Retired,
    Live {
        record: &'a LevelRecord,
        work: Fraction,
        tools: Fraction,
    },
}

/// The one boundary for carried rows, which the check of a pending supper and the step both use.
///
/// Returns nothing for a malformed list: a row that names no building or level of the place, a level named twice, or an amount or a
/// factor outside its bounds.
fn read_rows<'a>(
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
fn keeps(rules: &Rules, building: &BuildingState, record: &LevelRecord) -> Option<bool> {
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == building.kind)?;
    let method = definition
        .methods
        .get(usize::try_from(record.method).ok()?)?;
    Some(!building.abandoned && !record.paused && daily_recipe::keeping::has_keeping(rules, method))
}

/// Whether a method of a building salts meat.
fn at_salting(rules: &Rules, building: &BuildingState, method: usize) -> bool {
    let definition = rules.buildings.iter().find(|kind| kind.id == building.kind);
    let method = definition.and_then(|kind| kind.methods.get(method));
    method.is_some_and(crate::salting::salts)
}

pub(crate) fn valid_rows(rules: &Rules, place: &PlaceState, rows: &[EveningWork]) -> bool {
    read_rows(rules, place, rows).is_some()
}

/// What the levels of a building have left of the day's work for their keeping recipes, once noon's work is done.
///
/// The factors are noon's, in the order of the level records.
///
/// # Errors
/// Returns an error for levels that do not fit the rules.
pub fn work_left(
    rules: &Rules,
    building: &BuildingState,
    index: usize,
    left: &[Vec<(u32, Fraction)>],
    factors_pm: &[u16],
    tools: &[Fraction],
) -> Result<Vec<EveningWork>, DataError> {
    let mut rows = Vec::new();
    for (position, record) in building.level_records.iter().enumerate() {
        let method = usize::try_from(record.method).map_err(|_| fail())?;
        let work = left
            .get(method)
            .and_then(|levels| levels.iter().find(|(level, _)| *level == record.number));
        let Some((_, work)) = work.filter(|(_, work)| *work != Fraction::integer(0)) else {
            continue;
        };
        if !keeps(rules, building, record).ok_or_else(fail)? {
            continue;
        }
        // A craft workshop's tools have already slowed its work.
        let tools = if is_craft_workshop(&building.kind) {
            Fraction::integer(1)
        } else {
            tools.get(position).ok_or_else(fail)?.clone()
        };
        rows.push(EveningWork {
            building: u32::try_from(index).map_err(|_| fail())?,
            level: record.number,
            work: SavedAmount::new(work).ok_or_else(fail)?,
            factor_pm: *factors_pm.get(position).ok_or_else(fail)?,
            tools: SavedAmount::new(&tools).ok_or_else(fail)?,
        });
    }
    Ok(rows)
}

/// The rows that are still at work as noon closes.
pub(crate) fn at_close(
    rules: &Rules,
    place: &PlaceState,
    rows: Vec<EveningWork>,
) -> Result<Vec<EveningWork>, DataError> {
    let live = read_rows(rules, place, &rows).ok_or_else(fail)?;
    Ok(rows
        .into_iter()
        .zip(live)
        .filter(|(_, row)| matches!(row, Row::Live { .. }))
        .map(|(row, _)| row)
        .collect())
}

/// Works the keeping recipes of one place on what its buildings hold free now, with the work carried from noon.
///
/// It asks nothing of the meal and changes nothing but `place`, so a caller that puts the place back takes this work back too. Its
/// segment opens with `opening` and closes with what the place holds afterwards. `on_plates` is what of the homes' open salted meat is on
/// their plates already, in calories: all the salters share what the place wants beside it and all else that is there (CK-835).
///
/// # Errors
/// Returns an error for malformed rows, an invalid recipe or stock, or goods that do not reconcile.
#[expect(
    clippy::too_many_arguments,
    reason = "The evening's work rests on the place, its contracts, its prices, the hour and what the meal has taken."
)]
pub(crate) fn work_place(
    rules: &Rules,
    place: &mut PlaceState,
    book: &contracts::ContractBook,
    prices: &[u64],
    date: Date,
    rows: &[EveningWork],
    opening: Vec<u64>,
    on_plates: u128,
) -> Result<Kept, DataError> {
    let mut received = vec![vec![0; rules.goods.len()]; place.buildings.len()];
    if rows.is_empty() {
        let phase = daily_ledger::Phase::Keeping;
        return daily_ledger::unchanged(phase, opening.clone(), opening)
            .map(|segment| Kept { segment, received })
            .ok_or_else(fail);
    }
    let mut segment = daily_ledger::unchanged(
        daily_ledger::Phase::Keeping,
        opening,
        total_stored_goods(rules, place)?,
    )
    .ok_or_else(fail)?;
    let mut buildings = std::collections::BTreeMap::new();
    let mut salts = false;
    for (row, carried) in rows
        .iter()
        .zip(read_rows(rules, place, rows).ok_or_else(fail)?)
    {
        let Row::Live {
            record,
            work,
            tools,
        } = carried
        else {
            continue;
        };
        let index = usize::try_from(row.building).map_err(|_| fail())?;
        let method = usize::try_from(record.method).map_err(|_| fail())?;
        salts |= at_salting(rules, &place.buildings[index], method);
        buildings
            .entry(index)
            .or_insert_with(std::collections::BTreeMap::new)
            .insert(record.number, (method, work, row.factor_pm, tools));
    }
    if buildings.is_empty() {
        return Ok(Kept { segment, received });
    }
    let holds = contracts::PlaceEstateLocks::before_parts(place, book).ok_or_else(fail)?;
    let mut salting = if salts {
        crate::salting::room(rules, place, place.salted_meat_orders, &holds, on_plates)?
    } else {
        None
    };
    for (index, levels) in buildings {
        let building = &place.buildings[index];
        let definition = rules
            .buildings
            .iter()
            .find(|kind| kind.id == building.kind)
            .ok_or_else(fail)?;
        let mut work = vec![Vec::new(); definition.methods.len()];
        let (mut factors, mut tools) = (Vec::new(), Vec::new());
        for record in &building.level_records {
            let level = levels.get(&record.number);
            if let Some((method, left, _, _)) = level {
                work[*method].push((record.number, left.clone()));
            }
            factors.push(level.map_or(1000, |level| level.2));
            tools.push(level.map_or_else(|| Fraction::integer(1), |level| level.3.clone()));
        }
        let estate = (0..rules.goods.len())
            .map(|good| holds.building_good_split(index, u32::try_from(good).ok()?))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(fail)?;
        let before: Vec<_> = place
            .buildings
            .iter()
            .map(|building| store(building).to_vec())
            .collect();
        let made = daily_stage::work_evening(
            rules,
            place,
            index,
            prices,
            date,
            &estate,
            &mut work,
            &factors,
            &tools,
            salting.as_mut(),
        )?;
        for (at, (building, mut before)) in place.buildings.iter().zip(before).enumerate() {
            if at == index {
                for (units, opened) in before.iter_mut().zip(&made.recipe_inputs_opened) {
                    *units = units.saturating_sub(*opened);
                }
            }
            for ((received, now), before) in
                received[at].iter_mut().zip(store(building)).zip(before)
            {
                *received += now.saturating_sub(before);
            }
        }
        segment = daily_ledger::production_segment(daily_ledger::Phase::Keeping, &made)
            .and_then(|made| segment.joined(&made))
            .ok_or_else(fail)?;
    }
    Ok(Kept { segment, received })
}

/// What an evening's keeping work did at one place.
pub(crate) struct Kept {
    pub(crate) segment: daily_ledger::Segment,
    /// The units that each building's store took in, by good. A storehouse's are those of the common store.
    pub(crate) received: Vec<Vec<u64>>,
}

/// The goods a building holds as its own. A storehouse's are those of the common store.
pub(crate) fn store(building: &BuildingState) -> &[u64] {
    let accounts = building.storehouse_accounts.as_ref();
    accounts.map_or(&building.stock, |accounts| &accounts.communal)
}

fn fail() -> DataError {
    missing_data("supper.keeping".into(), "invalid evening keeping work")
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
