//! The condition of animals: what a day's feed does to it, what it gives, and how it moves with the animals (CK-886).
//!
//! Condition is kept for a group: the animals of one species at one building, or in one lot. It is counted in thousandths of a
//! point, from nothing to a thousand points. Below 250 points a group also owes deaths, in parts of a head.

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;

pub use crate::ledger_ops::herds::Give;
pub use crate::ledger_ops::herds::carcass_pm;
pub use crate::ledger_ops::herds::carcass_units;
pub use crate::ledger_ops::herds::carcasses;
pub(crate) use crate::ledger_ops::herds::herd_of;
pub use crate::ledger_ops::herds::herd_of_job;
pub use crate::ledger_ops::herds::put_heads;
pub use crate::ledger_ops::herds::record_starved;
use crate::ledger_ops::herds::share_of;
pub use crate::ledger_ops::herds::share_pm;
pub use crate::state_records::herds::Condition;
pub use crate::state_records::herds::Conditions;
pub use crate::state_records::herds::FULL;
pub use crate::state_records::herds::Fed;
pub use crate::state_records::herds::Group;
pub use crate::state_records::herds::HerdTransfer;
pub use crate::state_records::herds::Meal;
use crate::state_records::herds::portion;
pub use crate::state_records::herds::price_pm;
pub use crate::state_records::herds::worth_at;
use crate::{DataError, Rules, missing_data};

/// What the carcass of one animal in this condition gives, from what a healthy one gives, in thousandths of a unit.
#[must_use]
pub fn carcass_milli(
    rules: &Rules,
    healthy: &BTreeMap<String, u64>,
    points: u32,
) -> BTreeMap<String, u64> {
    if points == FULL {
        return healthy.clone();
    }
    healthy
        .iter()
        .map(|(good, &milli)| {
            (
                good.clone(),
                share_of(milli, carcass_pm(rules, good, points)),
            )
        })
        .filter(|(_, milli)| *milli > 0)
        .collect()
}

/// The price of one animal in this condition, from the price of a healthy one.
#[inline]
#[must_use]
pub fn worth(healthy: u64, points: u32) -> u64 {
    u64::try_from(worth_at(healthy.into(), price_pm(points))).unwrap_or(healthy)
}

/// The yearly births less the deaths of animals in this condition, in millionths of a head.
#[inline]
#[must_use]
pub fn net_births(species: &crate::HerdSpecies, points: u32) -> i128 {
    i128::from(species.births_pm_year) * i128::from(share_pm(points, Give::Births))
        - 1000 * i128::from(species.deaths_pm_year)
}

/// What animals in this condition give of the milk of `heads` healthy ones.
#[inline]
#[must_use]
pub fn milk_share(heads: &ExactRatio, points: u32) -> ExactRatio {
    match share_pm(points, Give::Milk) {
        1000 => heads.clone(),
        share => heads * ExactRatio::from_unsigned(share.into(), 1000),
    }
}

/// The meal of so many heads on grass of their own, on common ground and out of the stores, all in days of one head. They eat their
/// own grass first, and what is stored last.
#[must_use]
pub fn meal_of(
    heads: u64,
    own: &ExactRatio,
    common: Option<&ExactRatio>,
    stored: Option<&ExactRatio>,
) -> Meal {
    let share = crate::grazing::fed_pm;
    let own_pm = share(heads, own);
    let grazed = common.map(|common| own + common);
    let grazed = grazed.as_ref().unwrap_or(own);
    let grazed_pm = common.map_or(own_pm, |_| share(heads, grazed));
    let fed_pm = stored.map_or(grazed_pm, |stored| share(heads, &(grazed + stored)));
    Meal {
        fed_pm,
        common_pm: grazed_pm - own_pm,
        stored_pm: fed_pm - grazed_pm,
    }
}

/// The last day on which the noon that feeds the animals has passed at the game hour `now`, whose systems have not yet run.
fn last_feeding(now: u64) -> Result<u32, DataError> {
    const AFTER_NOON: u64 = 13;
    let Some(hour) = now.checked_sub(AFTER_NOON) else {
        return Ok(0);
    };
    ck_sim::GameTime::from_hours(hour)
        .date()
        .map(day_number)
        .map_err(|_| missing_data("herds.condition".into(), "the hour is outside the calendar"))
}

/// Refuse a saved economy with animals that cannot stand as it says. With the game hour `now` all animals at home must have been fed
/// at the last noon before it, or have come since; without it no day of feeding is compared with the clock.
///
/// # Errors
/// Names the first place where they are.
pub(crate) fn validate(
    rules: &Rules,
    state: &crate::EconomyState,
    now: Option<u64>,
) -> Result<(), DataError> {
    const STAND: &str = "these animals cannot stand so";
    let last = now.map(last_feeding).transpose()?;
    let (home, away) = last.map_or((Fed::AnyDay, Fed::AnyDay), |last| {
        (Fed::Home(last), Fed::Away(last))
    });
    let refuse = |place: &str, holder: &str, problem| {
        Err(missing_data(
            format!("places.{place}.{holder}.condition"),
            problem,
        ))
    };
    let live = |goods: &[u64]| {
        let mut heads = vec![0; rules.herd_species.len()];
        for (good, &units) in goods.iter().enumerate() {
            if let Some(species) = crate::trade_data::expedition::species_of(rules, good) {
                heads[species] = units;
            }
        }
        heads
    };
    for place in &state.places {
        for building in &place.buildings {
            let conditions = &building.recipe_state.conditions;
            if !carries_fit(rules, building) {
                return refuse(
                    &place.id,
                    "buildings",
                    "the herds' counts or carries cannot be",
                );
            }
            if !building.herds.is_empty() && !conditions.valid(&building.herds, home) {
                return refuse(&place.id, "buildings", STAND);
            }
        }
        for job in &place.trade.jobs {
            if !job.conditions.valid(&job.animals, home) {
                return refuse(&place.id, "trade.jobs", STAND);
            }
        }
        for (vehicle, at_home) in place.trade.vehicles.iter().zip(place.trade.at_home()) {
            let fed = if at_home { home } else { away };
            if !vehicle.conditions.valid(&vehicle.animals, fed) {
                return refuse(&place.id, "trade.vehicles", STAND);
            }
        }
        for trip in &place.trade.expeditions {
            if !trip.conditions.valid(&live(&trip.cargo), away)
                || !trip
                    .received_conditions
                    .valid(&live(&trip.received_live), away)
            {
                return refuse(&place.id, "trade.expeditions", STAND);
            }
        }
    }
    Ok(())
}

/// Whether a building counts every species or none, and keeps only such births and deaths as the monthly step leaves.
fn carries_fit(rules: &Rules, building: &crate::BuildingState) -> bool {
    let species = rules.herd_species.len();
    let (births, deaths) = (&building.herd_birth_carries, &building.herd_death_carries);
    let counted = building.herds.iter().any(|&heads| heads > 0);
    let sized = |len: usize| len == species || (len == 0 && !counted);
    let empty = |index: usize| building.herds.get(index).is_none_or(|&heads| heads == 0);
    let fits = |carries: &[u64], whole: u64| {
        let carries = carries.iter().enumerate();
        carries
            .into_iter()
            .all(|(index, &carry)| carry < whole && (carry == 0 || !empty(index)))
    };
    sized(building.herds.len())
        && sized(births.len())
        && sized(deaths.len())
        && fits(births, crate::herd::BIRTH)
        && fits(deaths, crate::herd::DEATH)
        && (!building.herds.is_empty() || building.recipe_state.conditions.is_empty())
}

/// Some of `before` animals have died of another cause, and the deaths by starvation that they owed go with them.
pub(crate) fn retire(
    conditions: &mut Conditions,
    species: usize,
    before: u64,
    dead: u64,
    left: u64,
) {
    if left == 0 {
        conditions.emptied(species);
        return;
    }
    let mut condition = conditions.of(species);
    if condition.starving == 0 || dead == 0 {
        return;
    }
    let gone = portion(condition.starving.into(), before, dead);
    condition.starving -= u32::try_from(gone).expect("no more than before");
    conditions.set(species, condition);
}

/// A day as one number that grows with time.
#[inline]
#[must_use]
pub fn day_number(date: ck_sim::Date) -> u32 {
    (u32::from(date.year) * 100 + u32::from(date.month)) * 100 + u32::from(date.day)
}

/// Take animals away from the building. An emptied herd starts its births and deaths anew.
///
/// # Errors
/// Returns an error when there are not so many.
pub fn take_heads(
    building: &mut crate::BuildingState,
    rules: &Rules,
    species: usize,
    heads: u64,
) -> Result<HerdTransfer, DataError> {
    let taken = herd_of(building, rules, species)?.take(heads)?;
    clear_empty_herd(building, species);
    Ok(taken)
}

pub(crate) fn clear_empty_herd(building: &mut crate::BuildingState, species: usize) {
    if building.herds.get(species) != Some(&0) {
        return;
    }
    for carries in [
        &mut building.herd_birth_carries,
        &mut building.herd_death_carries,
    ] {
        if let Some(carry) = carries.get_mut(species) {
            *carry = 0;
        }
    }
}

#[cfg(test)]
#[path = "herd_condition_tests.rs"]
mod tests;
