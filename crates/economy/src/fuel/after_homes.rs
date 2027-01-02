//! Fuel for a method that burns only what the homes leave (CK-809).
//!
//! Before a day's work, or on entry to a look ahead, the building is asked once whether every owner's home has a month of heat, and
//! what home fuel it holds that no other purpose of its own claims. The method burns no more than that, whatever comes in later.

use std::collections::BTreeMap;

use num_bigint::BigInt;

use super::{fuel_holding, fuel_year_target, is_home_fuel};
pub use crate::ledger_ops::fuel_margin_allows;
pub use crate::ledger_ops::held;
pub(crate) use crate::ledger_ops::reckon;
pub use crate::ledger_ops::set_weighed;
pub(crate) use crate::ledger_ops::spend;
pub(crate) use crate::ledger_ops::spend_tallow;
pub(crate) use crate::ledger_ops::within_spare_for;
pub(crate) use crate::ledger_ops::works_on_spare;
pub use crate::rules_data::is_zero_procurement_input;
pub(crate) use crate::rules_data::is_zero_procurement_recipe_input;
pub use crate::state_records::fuel::LookFuel;
pub(crate) use crate::state_records::fuel::MorningSpare;
pub(crate) use crate::state_records::fuel::Reckoning;
pub use crate::state_records::fuel::Spare;
pub use crate::state_records::fuel::SpareFuel;
pub use crate::state_records::fuel::SpareTallow;
pub(crate) use crate::state_records::fuel::Taken;
use crate::{
    BuildingState, DataError, Method, PlaceState, Rules, contracts::PlaceEstateLocks, missing_data,
    supply,
};

/// Whether `input` is the fuel of a method that burns only what the homes leave.
#[must_use]
pub fn only_spare_fuel(method: &Method, input: &supply::Input) -> bool {
    method.fuel_after_homes && matches!(input, supply::Input::Class { id, .. } if id == "fuel")
}

/// Whether `building` is of a kind that has such a method.
fn could_work_on_spare(rules: &Rules, building: &BuildingState) -> bool {
    let mut kinds = rules.buildings.iter();
    let definition = kinds.find(|kind| kind.id == building.kind);
    definition.is_some_and(|kind| kind.methods.iter().any(|method| method.fuel_after_homes))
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
#[cfg(test)]
pub(crate) fn spare_fuel(
    rules: &Rules,
    building: &BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<SpareFuel, DataError> {
    let claims = supply::claimed_stock(rules, building, year, prices)?;
    spare_fuel_with_claims(rules, building, &claims)
}

fn spare_fuel_with_claims(
    rules: &Rules,
    building: &BuildingState,
    claims: &supply::Claims,
) -> Result<SpareFuel, DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid building fuel");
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
        let claimed = (&claims.total[good] * BigInt::from(1000)).ceil();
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

/// The tallow that a church keeps for its month of light (CK-801), in thousandths, out of the whole units that nothing in the building
/// claims, as CK-801 counts them: what a purpose takes of an opened unit takes nothing off the whole ones. Light already opened, and
/// goods that burn before tallow, count first.
fn church_light_tallow_reserve_milli(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    building: &BuildingState,
    year: u16,
    prices: &[u64],
    claims: &supply::Claims,
) -> Result<u64, DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid church light");
    let Some(&lamps) = crate::church_light::lamps(rules, place)?.get(&index) else {
        return Ok(0);
    };
    let free = |good: usize| building.stock[good].saturating_sub(claims.whole[good]);
    let (kept, _) = crate::church_light::kept(rules, building, lamps, year, prices, free);
    let tallow = kept
        .iter()
        .find(|(good, _)| rules.goods[*good].id == "tallow");
    tallow.map_or(Ok(0), |(_, units)| {
        units.checked_mul(1000).ok_or_else(overflow)
    })
}

fn spare_tallow_with_claims(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    building: &BuildingState,
    year: u16,
    prices: &[u64],
    claims: &supply::Claims,
) -> Result<Option<SpareTallow>, DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid tallow reserve");
    let Some((tallow_good, tallow_item)) = rules
        .goods
        .iter()
        .enumerate()
        .find(|(_, g)| g.id == "tallow")
    else {
        return Ok(None);
    };
    let opened = building
        .recipe_state
        .pantry_milli
        .get(&tallow_item.id)
        .copied()
        .unwrap_or(0)
        .checked_sub(
            crate::building_condition::reserved_building_pantry(building, tallow_good)
                .ok_or_else(overflow)?,
        )
        .ok_or_else(overflow)?;
    let held = building.stock[tallow_good]
        .checked_mul(1000)
        .and_then(|whole| whole.checked_add(opened))
        .ok_or_else(overflow)?;
    let claimed = (&claims.total[tallow_good] * BigInt::from(1000)).ceil();
    let claimed = u64::try_from(claimed.to_integer())
        .map_err(|_| overflow())?
        .min(held);
    let free_tallow = held - claimed;

    let (shares, _) = crate::resolved_owner_shares_readonly(place, index)?;
    let mut personal_reserve = 0_u128;
    for (owner, &share) in shares.iter().enumerate() {
        if share == 0 {
            continue;
        }
        let pop = place.pops.get(owner).ok_or_else(overflow)?;
        let groups = crate::comfort_groups::comfort_groups(rules, pop, None, prices)?;
        if let Some(group) = crate::comfort_groups::group_of(&groups, tallow_good)
            && let Some(tallow_supply) = group.supply(tallow_good)
        {
            let near = group
                .store
                .checked_mul(u128::from(rules.comfort_near_pm))
                .ok_or_else(overflow)?
                .div_ceil(1000);
            let pop_held = group.held(place, owner)?;
            let gap = near.saturating_sub(pop_held).div_ceil(tallow_supply);
            personal_reserve = personal_reserve
                .checked_add(gap.checked_mul(1000).ok_or_else(overflow)?)
                .ok_or_else(overflow)?;
        }
    }
    let personal_reserve = u64::try_from(personal_reserve).map_err(|_| overflow())?;
    let church_reserve =
        church_light_tallow_reserve_milli(rules, place, index, building, year, prices, claims)?;
    let reserve = personal_reserve
        .checked_add(church_reserve)
        .ok_or_else(overflow)?;
    Ok(Some(SpareTallow {
        good: u32::try_from(tallow_good).map_err(|_| overflow())?,
        claimed,
        reserve,
        left: free_tallow.saturating_sub(reserve),
        opened: 0,
    }))
}

/// The answer for a building of `place`: none if a home lacks a month of heat, otherwise the fuel and tallow the method may use.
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
) -> Result<Option<MorningSpare>, DataError> {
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
    let claims = supply::claimed_stock(rules, building, year, prices)?;
    let fuels = spare_fuel_with_claims(rules, building, &claims)?;
    let tallow = spare_tallow_with_claims(rules, place, index, building, year, prices, &claims)?;
    Ok(Some(MorningSpare { fuels, tallow }))
}

/// The buildings whose homes are asked today: every one where such a method works, and of those `looked` at every one where it could.
#[must_use]
pub fn to_ask(rules: &Rules, place: &PlaceState, looked: &[bool]) -> Vec<bool> {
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
pub fn ask_in_the_morning(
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
#[must_use]
pub fn any_spare(place: &PlaceState) -> bool {
    let mut buildings = place.buildings.iter();
    buildings.any(|building| matches!(building.recipe_state.look_fuel, LookFuel::Spare(_)))
}

/// Before the looks of the day: of the fuel spare in the morning, only what is still held and free counts. What came during the day
/// does not.
///
/// # Errors
/// Returns an error for invalid stock, locks, rules or prices.
pub fn keep_for_the_looks(
    rules: &Rules,
    place: &mut PlaceState,
    locks: &PlaceEstateLocks,
    year: u16,
    prices: &[u64],
) -> Result<(), DataError> {
    let overflow = || missing_data("fuel.after_homes".into(), "invalid look fuel");
    for index in 0..place.buildings.len() {
        let LookFuel::Spare(morning) = &place.buildings[index].recipe_state.look_fuel else {
            continue;
        };
        let morning = morning.clone();
        let view = if locks.is_empty() {
            None
        } else {
            let view = locks.supply_view(place, rules);
            Some(view.ok_or_else(overflow)?)
        };
        let building = &view.as_ref().unwrap_or(place).buildings[index];
        let claims = supply::claimed_stock(rules, building, year, prices)?;
        let mut fuels = spare_fuel_with_claims(rules, building, &claims)?;
        for (good, held) in &mut fuels {
            held.left = held
                .left
                .min(morning.fuels.get(good).map_or(0, |held| held.left));
        }
        let tallow = if let Some(morning_tallow) = morning.tallow {
            let tallow_good = usize::try_from(morning_tallow.good).map_err(|_| overflow())?;
            let tallow_item = rules.goods.get(tallow_good).ok_or_else(overflow)?;
            let opened = building
                .recipe_state
                .pantry_milli
                .get(&tallow_item.id)
                .copied()
                .unwrap_or(0)
                .checked_sub(
                    crate::building_condition::reserved_building_pantry(building, tallow_good)
                        .ok_or_else(overflow)?,
                )
                .ok_or_else(overflow)?;
            let held = building.stock[tallow_good]
                .checked_mul(1000)
                .and_then(|whole| whole.checked_add(opened))
                .ok_or_else(overflow)?;
            let claimed = (&claims.total[tallow_good] * BigInt::from(1000)).ceil();
            let claimed = u64::try_from(claimed.to_integer())
                .map_err(|_| overflow())?
                .min(held);
            let free_now = held - claimed;
            Some(SpareTallow {
                good: morning_tallow.good,
                claimed,
                reserve: morning_tallow.reserve,
                left: free_now
                    .saturating_sub(morning_tallow.reserve)
                    .min(morning_tallow.left),
                opened: 0,
            })
        } else {
            None
        };
        place.buildings[index].recipe_state.look_fuel =
            LookFuel::Spare(MorningSpare { fuels, tallow });
    }
    Ok(())
}

/// The day is over: its answer, what its noon had for sale and what it was asked to make hold no longer.
pub fn forget(place: &mut PlaceState) {
    for building in &mut place.buildings {
        building.recipe_state.look_fuel = LookFuel::NotAsked;
        building.recipe_state.look_lots.clear();
        building.recipe_state.to_order.orders.clear();
        building.recipe_state.to_order.homes.clear();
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

/// The answer for a building of `place` when work is weighed rather than done: this morning's, or if nobody asked then, the one the
/// place gives now. None when no method of its kind works on spare fuel, none is spare, or a home lacks a month of heat.
///
/// A look outside a day's sequence has no book of contracts at hand, so it knows no locks.
///
/// # Errors
/// Returns an error for invalid shares, stock, rules or prices.
pub fn weighed(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    year: u16,
    prices: &[u64],
) -> Result<Option<MorningSpare>, DataError> {
    let building = &place.buildings[index];
    if !could_work_on_spare(rules, building) {
        return Ok(None);
    }
    match &building.recipe_state.look_fuel {
        LookFuel::Refused => return Ok(None),
        LookFuel::Spare(spare) => {
            let some = spare.fuels.values().any(|held| held.left > 0);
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
    let claims = supply::claimed_stock(rules, building, year, prices)?;
    let fuels = spare_fuel_with_claims(rules, building, &claims)?;
    if fuels.values().all(|held| held.left == 0)
        || !homes_have_a_month(rules, place, index, &PlaceEstateLocks::default())?
    {
        return Ok(None);
    }
    let tallow = spare_tallow_with_claims(rules, place, index, building, year, prices, &claims)?;
    Ok(Some(MorningSpare { fuels, tallow }))
}

/// `place`'s building with the answer in it, for a look ahead: every projection of the look starts from a copy of it, so that the
/// answer and the fuel are those of the day of the look. None as in [`weighed`].
///
/// # Errors
/// Returns an error for invalid shares, stock, rules or prices.
pub fn asked(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    year: u16,
    prices: &[u64],
) -> Result<Option<BuildingState>, DataError> {
    let spare = weighed(rules, place, index, year, prices)?;
    Ok(spare.map(|spare| {
        let mut asked = place.buildings[index].clone();
        set_weighed(&mut asked, Some(spare));
        asked
    }))
}

/// Take what upkeep used between `before` and `now` out of the account, from what other work claims first.
pub fn spend_upkeep(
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
