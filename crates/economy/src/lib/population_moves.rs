//! Population moves.

use crate::{
    CounterBuckets, DataError, Employment, PlaceState, PopConsumption, PopGenetics, PopState,
    allocate_pop_id, births, cold, contracts, deaths, disease, missing_data, population, weight,
};

#[cfg(test)]
use crate::Rules;

/// Finds the pop of this kind, culture and religion at a place, or founds it.
///
/// # Errors
/// Returns an error for an inconsistent place.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn ensure_pop(
    place: &mut PlaceState,
    kind: &str,
    culture: &str,
    religion: &str,
    next: &mut u64,
) -> Result<usize, DataError> {
    ensure_pop_with_estates(
        place,
        kind,
        culture,
        religion,
        next,
        &contracts::ContractBook::default(),
    )
}

/// The slot of a pop of this kind in a place. A new slot is made, or an empty one is taken, if there is none.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn ensure_pop_with_estates(
    place: &mut PlaceState,
    kind: &str,
    culture: &str,
    religion: &str,
    next: &mut u64,
    book: &contracts::ContractBook,
) -> Result<usize, DataError> {
    let matches = |pop: &PopState| {
        pop.kind == kind
            && pop.culture == culture
            && pop.religion == religion
            && !book.estates.contains_key(&pop.id)
    };
    if let Some(index) = place
        .pops
        .iter()
        .position(|pop| matches(pop) && (pop.workers > 0 || pop.dependents > 0))
        .or_else(|| {
            // The contracts of a pop emptied this month move with its people only when the ledger is settled.
            place
                .pops
                .iter()
                .position(|pop| matches(pop) && book.for_pop(pop.id).next().is_none())
        })
    {
        return Ok(index);
    }
    let pop = PopState {
        delivery_plan: births::DeliveryPlan::default(),
        leave_carry: 0,
        ageing: population::Ageing::default(),
        employment_allocations: Default::default(),
        condition_states: None,
        cell_weights: weight::CellWeights::default(),
        cold_state: cold::ColdState::default(),
        clothing_state: crate::state_records::body::ClothingState::default(),
        disease_state: disease::DiseaseStates::default(),
        death_plans: deaths::DeathPlans::default(),
        demography: deaths::DemographyCounters::default(),
        cells: population::Population::default(),
        id: allocate_pop_id(next)?,
        kind: kind.to_owned(),
        culture: culture.to_owned(),
        religion: religion.to_owned(),
        literacy_pm: 0,
        workers: 0,
        dependents: 0,
        employment: Vec::new(),
        stock: vec![0; place.prices_milli.len()],
        consumption: PopConsumption {
            pantry_kcal: vec![0; place.prices_milli.len()],
            ticking_carries: vec![0; place.prices_milli.len()],
            ..PopConsumption::default()
        },
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    Ok(append_pop(place, pop))
}

/// Add a household at the end of the place's, with its rows in every record of employment and in every storehouse's accounts.
pub fn append_pop(place: &mut PlaceState, mut pop: PopState) -> usize {
    let goods = place.prices_milli.len();
    pop.employment = vec![Employment::default(); place.buildings.len()];
    let index = place.pops.len();
    place.pops.push(pop);
    for building in &mut place.buildings {
        building.employment.push(Employment::default());
        if let Some(accounts) = &mut building.storehouse_accounts {
            accounts.pops.push(vec![0; goods]);
            // The last fee carry belongs to the communal account. Insert the new pop's
            // carry immediately before it so the account and fee vectors stay aligned.
            let pop_carry_index = accounts.pops.len() - 1;
            building.fee_carries.insert(pop_carry_index, vec![0; goods]);
        }
    }
    index
}

/// The part of an amount that goes with those who leave, rounded down.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn scaled_share(amount: u64, movers: u64, source_size: u64) -> Result<u64, DataError> {
    if source_size == 0 {
        return Err(missing_data(
            "movement.share".to_owned(),
            "source pop is empty",
        ));
    }
    u64::try_from(u128::from(amount) * u128::from(movers) / u128::from(source_size))
        .map_err(|_| missing_data("movement.share".to_owned(), "share exceeds u64"))
}

#[cfg(test)]
pub(super) fn receive_pantry_share(
    rules: &Rules,
    destination: &mut PopState,
    good_index: usize,
    offered: u64,
) -> Result<bool, DataError> {
    if offered == 0 {
        return Ok(true);
    }
    let good = rules
        .goods
        .get(good_index)
        .ok_or_else(|| missing_data("movement.pantry".to_owned(), "good index is missing"))?;
    if good.hunger_centi == 0 {
        return Err(missing_data(
            format!("movement.pantry.{}", good.id),
            "a non-food good has a hunger remainder",
        ));
    }
    let pantry = destination
        .consumption
        .pantry_hunger_centi
        .get(good_index)
        .copied()
        .ok_or_else(|| missing_data("movement.pantry".to_owned(), "pantry index is missing"))?;
    let combined = pantry
        .checked_add(offered)
        .ok_or_else(|| missing_data("movement.pantry".to_owned(), "pantry total overflow"))?;
    destination.consumption.pantry_hunger_centi[good_index] = combined;
    Ok(true)
}

pub(super) fn weighted_average(
    old: u16,
    old_people: u64,
    moved: u16,
    moved_people: u64,
) -> Result<u16, DataError> {
    let total = old_people
        .checked_add(moved_people)
        .ok_or_else(|| missing_data("movement.average".to_owned(), "population overflow"))?;
    if total == 0 {
        return Ok(0);
    }
    let weighted = u128::from(old)
        .checked_mul(u128::from(old_people))
        .and_then(|value| value.checked_add(u128::from(moved) * u128::from(moved_people)))
        .ok_or_else(|| missing_data("movement.average".to_owned(), "weighted average overflow"))?;
    u16::try_from(weighted / u128::from(total))
        .map_err(|_| missing_data("movement.average".to_owned(), "average exceeds u16"))
}
