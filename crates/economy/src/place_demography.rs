//! Joint noon transitions for life stages, disease, mortality and deliveries.

use crate::{
    DataError, EconomyState, LandCounts, NearbyPlace, Rules, missing_data, population::Population,
};
use rayon::prelude::*;
use std::collections::BTreeMap;

/// Inputs fixed for a noon step, in the same order as their places and populations.
pub struct Inputs<'a> {
    /// Named census by place and pop.
    pub named: &'a BTreeMap<String, Vec<Population>>,
    /// Natural shelter capacity by place.
    pub shelter: &'a BTreeMap<String, u64>,
    /// Disease travel neighbours by place.
    pub neighbours: &'a BTreeMap<String, Vec<NearbyPlace>>,
    /// Direct map-position neighbours for sea spread.
    pub sea_neighbours: &'a BTreeMap<String, Vec<NearbyPlace>>,
    /// Land and sea access by place.
    pub land: &'a BTreeMap<String, LandCounts>,
    /// Master random seed.
    pub seed: u64,
    /// Noon game time.
    pub when: ck_sim::GameTime,
    /// Calendar month from one to twelve.
    pub month: u8,
    /// Whether religious marriage limits are enforced.
    pub marriage_law: bool,
}
fn fail() -> DataError {
    missing_data("demography.noon".into(), "missing place inputs")
}

/// Run noon transitions and create the new daily plans as one transaction.
/// # Errors
/// Rejects inconsistent inputs and leaves the world untouched.
pub fn apply(
    rules: &Rules,
    economy: &mut EconomyState,
    inputs: &Inputs<'_>,
) -> Result<(), DataError> {
    let mut next = economy.clone();
    apply_in_transaction(rules, &mut next, inputs)?;
    *economy = next;
    Ok(())
}

/// Apply noon transitions to a private transaction. On error the caller
/// must discard the entire target, which may have been partly changed.
pub(crate) fn apply_in_transaction(
    rules: &Rules,
    next: &mut EconomyState,
    inputs: &Inputs<'_>,
) -> Result<(), DataError> {
    let ageing: Vec<Result<(), DataError>> = next
        .places
        .par_iter_mut()
        .map(|place| {
            let named = inputs.named.get(&place.id).ok_or_else(fail)?;
            crate::place_ageing::advance_in_place(rules, place, named)
        })
        .collect();
    for result in ageing {
        result?;
    }
    let mut crowding = BTreeMap::new();
    let fills: Vec<Result<_, DataError>> = next
        .places
        .par_iter()
        .map(|place| {
            let shelter = *inputs.shelter.get(&place.id).ok_or_else(fail)?;
            let fill = crate::housing_fill(rules, place, shelter)?;
            Ok((
                place.id.clone(),
                fill.pops
                    .iter()
                    .map(|pop| pop.crowding_pm.unwrap_or(1000))
                    .collect(),
            ))
        })
        .collect();
    for fill in fills {
        let (id, rows) = fill?;
        crowding.insert(id, rows);
    }
    let plans = crate::place_disease::apply_world_in_transaction(
        rules,
        next,
        &crate::place_disease::WorldInputs {
            named: inputs.named,
            crowding_pm: &crowding,
            neighbours: inputs.neighbours,
            sea_neighbours: inputs.sea_neighbours,
            land: inputs.land,
            seed: inputs.seed,
            when: inputs.when,
            month: inputs.month,
        },
    )?;
    let onsets: Vec<Result<(), DataError>> = next
        .places
        .par_iter_mut()
        .map(|place| {
            crate::condition_start::apply_genetic_onsets(rules, place)?;
            crate::condition_start::apply_environmental_onsets(rules, place)?;
            crate::condition_start::apply_food_onsets(rules, place)?;
            let named = inputs.named.get(&place.id).ok_or_else(fail)?;
            crate::diet_rows::disability_day_in_place(rules, place, named)?;
            let disease = plans.get(&place.id).ok_or_else(fail)?;
            crate::place_death_plan::plan(rules, place, named, disease)?;
            let shelter = *inputs.shelter.get(&place.id).ok_or_else(fail)?;
            crate::place_births::plan(rules, place, named, shelter, inputs.marriage_law)
        })
        .collect();
    for result in onsets {
        result?;
    }
    Ok(())
}
