//! Fuel for a method that burns only what the homes leave (CK-809).
//!
//! Before a day's work, or on entry to a look ahead, the building is asked once whether every owner's home has a month of heat, and
//! what home fuel it holds that no other purpose of its own claims. The method burns no more than that, whatever comes in later.

use std::collections::BTreeMap;

use num_bigint::BigInt;

use super::{fuel_holding, fuel_year_target, is_home_fuel};
use crate::{
    BuildingState, DataError, Method, PlaceState, Rules, contracts::PlaceEstateLocks, missing_data,
    supply,
};

/// A building's hold of one home fuel, in thousandths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Spare {
    /// What the building's other purposes still claim.
    pub claimed: u64,
    /// What is left for the method.
    pub left: u64,
    /// The account of a look ahead.
    pub look: Reckoning,
}

/// What a look ahead has charged for one home fuel (CK-809 rule 6), in thousandths. Other work pays a whole unit when it opens one;
/// a method on spare fuel pays for what it burns, also of what lay open before, and nothing for the rest of a unit it opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reckoning {
    /// The opened stock that other work has already paid for.
    paid: u64,
    /// The opened stock that the method opened, not paid for yet.
    unpaid: u64,
    /// What is to be paid by use.
    charged: u64,
    /// What the method opened, in whole units, which is not to be paid as opened.
    opened: u64,
    /// What the method burnt.
    burnt: u64,
}

/// What one piece of work takes of a fuel in a look ahead.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Taken {
    /// The opened stock before it, in thousandths.
    pub opened: u64,
    /// What it takes, in thousandths.
    pub milli: u64,
    /// The whole units it opens.
    pub units: u64,
    /// How much of `milli` the building made in the same month, which its output leaves out already.
    pub internal: u64,
}

impl Reckoning {
    /// Reckon one take, by the method itself (`own`) or by other work. Returns what it pays by use.
    fn take(&mut self, taken: Taken, own: bool) -> Option<u64> {
        // Upkeep may have used opened stock in between.
        self.paid = self.paid.min(taken.opened);
        self.unpaid = self.unpaid.min(taken.opened - self.paid);
        let from_opened = taken.milli.min(taken.opened);
        let from_stock = taken.milli - from_opened;
        let rest = taken.units.checked_mul(1000)?.checked_sub(from_stock)?;
        // What lay open at the start goes first, then what the method opened, last what is paid for.
        let first = from_opened.min(taken.opened - self.paid - self.unpaid);
        let second = (from_opened - first).min(self.unpaid);
        self.unpaid -= second;
        self.paid -= from_opened - first - second;
        let pays = if own {
            self.unpaid = self.unpaid.checked_add(rest)?;
            self.opened = self.opened.checked_add(taken.units)?;
            self.burnt = self.burnt.checked_add(taken.milli)?;
            (first + second + from_stock).saturating_sub(taken.internal)
        } else {
            self.paid = self.paid.checked_add(rest)?;
            second
        };
        self.charged = self.charged.checked_add(pays)?;
        Some(pays)
    }
}

/// What the homes' answer of the morning leaves for the looks of the same day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum LookFuel {
    /// Nobody has asked, as in a look outside a day's sequence.
    #[default]
    NotAsked,
    /// A home lacked a month of heat this morning.
    Refused,
    /// What the method may still burn.
    Spare(SpareFuel),
}

/// The spare home fuels of a building, by good.
pub(crate) type SpareFuel = BTreeMap<u32, Spare>;

/// Whether `input` is the fuel of a method that burns only what the homes leave.
pub(crate) fn only_spare_fuel(method: &Method, input: &supply::Input) -> bool {
    method.fuel_after_homes && matches!(input, supply::Input::Class { id, .. } if id == "fuel")
}

/// Whether `building` is of a kind that has such a method.
fn could_work_on_spare(rules: &Rules, building: &BuildingState) -> bool {
    let mut kinds = rules.buildings.iter();
    let definition = kinds.find(|kind| kind.id == building.kind);
    definition.is_some_and(|kind| kind.methods.iter().any(|method| method.fuel_after_homes))
}

/// Whether a level of such a method stands at `building` and works.
pub(crate) fn works_on_spare(rules: &Rules, building: &BuildingState) -> bool {
    let definition = rules.buildings.iter().find(|kind| kind.id == building.kind);
    definition.is_some_and(|definition| {
        building.level_records.iter().any(|record| {
            let method = definition.methods.get(record.method as usize);
            !record.paused && method.is_some_and(|method| method.fuel_after_homes)
        })
    })
}

/// Whether every owner's home holds a month of its year's heat, by the evening draw's own line, before anything is drawn.
/// A home's own tallow counts, what it has set aside for comfort does not. A building without owners passes.
///
/// # Errors
/// Returns an error for invalid shares, stock, locks or year records.
pub(crate) fn homes_have_a_month(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    locks: &PlaceEstateLocks,
) -> Result<bool, DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid home heat");
    let (shares, _) = crate::resolved_owner_shares_readonly(place, index)?;
    for (owner, _) in shares.iter().enumerate().filter(|(_, share)| **share > 0) {
        let pop = place.pops.get(owner).ok_or_else(overflow)?;
        let free = pop
            .stock
            .iter()
            .enumerate()
            .map(|(good, &units)| locks.personal_available(owner, good, units))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(overflow)?;
        let heat = fuel_holding(rules, &free, pop.consumption.hearth_milli)?
            .saturating_sub(u128::from(pop.consumption.comfort_milli));
        let year = fuel_year_target(rules, place, pop)?;
        let month = crate::mul_div_floor(year, u128::from(rules.fuel_near_pm), 1000)
            .ok_or_else(overflow)?;
        if heat < month {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The home fuels that `building` holds free, less what its own purposes claim of whole and opened stock.
///
/// `building` is the building as its estate locks leave it.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or stock.
pub(crate) fn spare_fuel(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<SpareFuel, DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid building fuel");
    let claims = supply::claimed_stock(rules, building, year, prices)?;
    let mut spare = SpareFuel::new();
    for (good, item) in rules.goods.iter().enumerate() {
        if !is_home_fuel(item) {
            continue;
        }
        let opened = building.recipe_state.pantry_milli.get(&item.id).copied();
        let reserved = crate::building_condition::reserved_building_pantry(building, good);
        let opened = opened
            .unwrap_or(0)
            .checked_sub(reserved.ok_or_else(overflow)?);
        let held = building.stock[good].checked_mul(1000);
        let held = held
            .and_then(|whole| whole.checked_add(opened?))
            .ok_or_else(overflow)?;
        // A claim is rounded up, so that the method never takes a part of a thousandth that another purpose has.
        let claimed = (&claims[good] * BigInt::from(1000)).ceil();
        let claimed = u64::try_from(claimed.to_integer())
            .map_err(|_| overflow())?
            .min(held);
        let left = held - claimed;
        if held > 0 {
            let good = u32::try_from(good).map_err(|_| overflow())?;
            let look = Reckoning::default();
            spare.insert(
                good,
                Spare {
                    claimed,
                    left,
                    look,
                },
            );
        }
    }
    Ok(spare)
}

/// What a method on spare fuel may take of each good that is `available`, in thousandths: of a home fuel what is left for it, of any
/// other fuel nothing, and of everything else all.
pub(crate) fn within_spare(rules: &Rules, spare: &SpareFuel, available: &[u64]) -> Vec<u64> {
    let goods = available.iter().zip(&rules.goods).enumerate();
    goods
        .map(|(good, (&free, item))| {
            if item.category_supplied("fuel", 1) == 0 {
                return free;
            }
            let held = u32::try_from(good).ok().and_then(|good| spare.get(&good));
            held.map_or(0, |held| held.left.min(free.saturating_sub(held.claimed)))
        })
        .collect()
}

/// Take `milli` of a good out of the account: the method's own use from what is left for it, any other use from its claim first.
pub(crate) fn spend(spare: &mut SpareFuel, good: usize, milli: u64, own: bool) {
    let held = u32::try_from(good)
        .ok()
        .and_then(|good| spare.get_mut(&good));
    if let Some(held) = held {
        let from_claim = if own { 0 } else { milli.min(held.claimed) };
        held.claimed -= from_claim;
        held.left = held.left.saturating_sub(milli - from_claim);
    }
}

/// The answer for a building of `place`: none if a home lacks a month of heat, otherwise the fuel the method may burn.
///
/// # Errors
/// Returns an error for invalid shares, stock, locks, rules or prices.
pub(crate) fn answer(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    locks: &PlaceEstateLocks,
    year: u16,
    prices: &[u64],
) -> Result<Option<SpareFuel>, DataError> {
    if !homes_have_a_month(rules, place, index, locks)? {
        return Ok(None);
    }
    let view = if locks.is_empty() {
        None
    } else {
        let view = locks.supply_view(place, rules);
        Some(view.ok_or_else(|| missing_data("fuel.after_homes".into(), "invalid estate view"))?)
    };
    let building = &view.as_ref().unwrap_or(place).buildings[index];
    spare_fuel(rules, building, year, prices).map(Some)
}

/// The buildings whose homes are asked today: every one where such a method works, and of those `looked` at every one where it could.
pub(crate) fn to_ask(rules: &Rules, place: &PlaceState, looked: &[bool]) -> Vec<bool> {
    let buildings = place.buildings.iter().zip(looked);
    buildings
        .map(|(building, &looked)| {
            works_on_spare(rules, building)
                || (looked && !building.abandoned && could_work_on_spare(rules, building))
        })
        .collect()
}

/// Ask the homes of the buildings in `asked` in the morning, before any work, for the work of the day and for its looks.
///
/// # Errors
/// Returns an error for invalid shares, stock, locks, rules or prices.
pub(crate) fn ask_in_the_morning(
    rules: &Rules,
    place: &mut PlaceState,
    asked: &[bool],
    locks: &PlaceEstateLocks,
    year: u16,
    prices: &[u64],
) -> Result<(), DataError> {
    for (index, _) in asked.iter().enumerate().filter(|(_, asked)| **asked) {
        let answer = answer(rules, place, index, locks, year, prices)?;
        place.buildings[index].recipe_state.look_fuel =
            answer.map_or(LookFuel::Refused, LookFuel::Spare);
    }
    Ok(())
}

/// Whether any building of `place` had fuel to spare this morning.
pub(crate) fn any_spare(place: &PlaceState) -> bool {
    let mut buildings = place.buildings.iter();
    buildings.any(|building| matches!(building.recipe_state.look_fuel, LookFuel::Spare(_)))
}

/// Before the looks of the day: of the fuel spare in the morning, only what is still held and free counts. What came during the day
/// does not.
///
/// # Errors
/// Returns an error for invalid stock, locks, rules or prices.
pub(crate) fn keep_for_the_looks(
    rules: &Rules,
    place: &mut PlaceState,
    locks: &PlaceEstateLocks,
    year: u16,
    prices: &[u64],
) -> Result<(), DataError> {
    for index in 0..place.buildings.len() {
        let LookFuel::Spare(morning) = &place.buildings[index].recipe_state.look_fuel else {
            continue;
        };
        let view = if locks.is_empty() {
            None
        } else {
            let view = locks.supply_view(place, rules);
            Some(
                view.ok_or_else(|| missing_data("fuel.after_homes".into(), "invalid estate view"))?,
            )
        };
        let building = &view.as_ref().unwrap_or(place).buildings[index];
        let mut now = spare_fuel(rules, building, year, prices)?;
        for (good, held) in &mut now {
            held.left = held.left.min(morning.get(good).map_or(0, |held| held.left));
        }
        place.buildings[index].recipe_state.look_fuel = LookFuel::Spare(now);
    }
    Ok(())
}

/// The day is over: its answer holds no longer.
pub(crate) fn forget(place: &mut PlaceState) {
    for building in &mut place.buildings {
        building.recipe_state.look_fuel = LookFuel::NotAsked;
    }
}

/// What a look ahead pays for `good` by use, as far as [`reckon`] has recorded it: the thousandths to pay, and the whole units among
/// those opened that are not to be paid as such.
pub(crate) fn paid_by_use(spare: Option<&SpareFuel>, good: usize) -> (u64, u64) {
    let held = u32::try_from(good).ok().and_then(|good| spare?.get(&good));
    held.map_or((0, 0), |held| (held.look.charged, held.look.opened))
}

/// The heat that the method burnt in a look ahead, in millionths of a unit of heat.
pub(crate) fn burnt_heat(rules: &Rules, spare: Option<&SpareFuel>) -> u128 {
    heat_of(rules, spare, |held| held.look.burnt)
}

fn heat_of(rules: &Rules, spare: Option<&SpareFuel>, part: impl Fn(&Spare) -> u64) -> u128 {
    let held = spare.into_iter().flatten();
    held.filter_map(|(&good, held)| {
        let item = rules.goods.get(usize::try_from(good).ok()?)?;
        Some(u128::from(part(held)) * item.category_supplied("fuel", 1))
    })
    .sum()
}

/// Reckon in a look ahead what one piece of work pays for a fuel by use, in thousandths.
///
/// # Errors
/// Returns an error if the account overflows or more is taken than opened.
pub(crate) fn reckon(
    spare: &mut SpareFuel,
    good: usize,
    taken: Taken,
    own: bool,
) -> Result<u64, DataError> {
    let held = u32::try_from(good)
        .ok()
        .and_then(|good| spare.get_mut(&good));
    held.map_or(Some(0), |held| held.look.take(taken, own))
        .ok_or_else(|| missing_data("fuel.after_homes".into(), "invalid fuel account"))
}

/// The answer for a building of `place` when work is weighed rather than done: this morning's, or if nobody asked then, the one the
/// place gives now. None when no method of its kind works on spare fuel, none is spare, or a home lacks a month of heat.
///
/// A look outside a day's sequence has no book of contracts at hand, so it knows no locks.
///
/// # Errors
/// Returns an error for invalid shares, stock, rules or prices.
pub(crate) fn weighed(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    year: u16,
    prices: &[u64],
) -> Result<Option<SpareFuel>, DataError> {
    let building = &place.buildings[index];
    if !could_work_on_spare(rules, building) {
        return Ok(None);
    }
    match &building.recipe_state.look_fuel {
        LookFuel::Refused => return Ok(None),
        LookFuel::Spare(spare) => {
            let some = spare.values().any(|held| held.left > 0);
            return Ok(some.then(|| spare.clone()));
        }
        LookFuel::NotAsked => {}
    }
    let holds = rules
        .goods
        .iter()
        .zip(&building.stock)
        .any(|(good, &units)| {
            is_home_fuel(good)
                && (units > 0
                    || building
                        .recipe_state
                        .pantry_milli
                        .get(&good.id)
                        .is_some_and(|&n| n > 0))
        });
    if !holds {
        return Ok(None);
    }
    let spare = spare_fuel(rules, building, year, prices)?;
    if spare.values().all(|held| held.left == 0)
        || !homes_have_a_month(rules, place, index, &PlaceEstateLocks::default())?
    {
        return Ok(None);
    }
    Ok(Some(spare))
}

/// `place`'s building with the answer in it, for a look ahead: every projection of the look starts from a copy of it, so that the
/// answer and the fuel are those of the day of the look. None as in [`weighed`].
///
/// # Errors
/// Returns an error for invalid shares, stock, rules or prices.
pub(crate) fn asked(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    year: u16,
    prices: &[u64],
) -> Result<Option<BuildingState>, DataError> {
    let spare = weighed(rules, place, index, year, prices)?;
    Ok(spare.map(|spare| {
        let mut asked = place.buildings[index].clone();
        asked.recipe_state.spare_fuel = Some(spare);
        asked
    }))
}

/// What `building` holds of each fuel of an account, in thousandths of whole and opened stock.
pub(crate) fn held(
    rules: &Rules,
    building: &BuildingState,
    spare: Option<&SpareFuel>,
) -> BTreeMap<usize, u64> {
    let goods = spare.into_iter().flat_map(BTreeMap::keys);
    goods
        .filter_map(|&good| {
            let good = usize::try_from(good).ok()?;
            let id = &rules.goods.get(good)?.id;
            let opened = building.recipe_state.pantry_milli.get(id).copied();
            let whole = building.stock.get(good)?.checked_mul(1000)?;
            Some((good, whole.checked_add(opened.unwrap_or(0))?))
        })
        .collect()
}

/// Take what upkeep used between `before` and `now` out of the account, from what other work claims first.
pub(crate) fn spend_upkeep(
    spare: Option<&mut SpareFuel>,
    before: &BTreeMap<usize, u64>,
    now: &BTreeMap<usize, u64>,
) {
    let Some(spare) = spare else { return };
    for (good, &was) in before {
        let used = was.saturating_sub(now.get(good).copied().unwrap_or(0));
        spend(spare, *good, used, false);
    }
}
