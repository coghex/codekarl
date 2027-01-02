//! Read-only diagnostics of staffed capability and opening holdings.

use super::{StageAHandoff, error, herd::work_budgets};
use crate::{
    DataError, EconomyState, Method, PlaceState, RecipeInput, Rules, food_energy, fuel,
    trade_data::expedition::species_of,
};
use std::collections::BTreeSet;

/// Why a place's pops have no fuel of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FuelCause {
    /// No staffed heat-producing method.
    CannotMake,
    /// Staffed capability, but no gross production in Stage A.
    MadeNone,
    /// Positive gross production in Stage A.
    MadeSome,
}

/// One place whose pops hold no fuel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuelReadiness {
    /// Scenario place identifier.
    pub place_id: String,
    /// What staffed capability and gross output show.
    pub cause: FuelCause,
    /// Fuel goods and units outside pops' personal stocks, in rules order.
    pub outside_pops: Vec<(String, u64)>,
}

/// Accessible food by pop type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoodReadiness {
    /// Pop type key.
    pub kind: String,
    /// Number of pops of this kind.
    pub count: usize,
    /// Place identifier and pop slot for each zero-food cohort.
    pub zero_food: Vec<(String, usize)>,
}

/// Staffed and realized production by good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductionReadiness {
    /// Good key.
    pub good: String,
    /// Number of places with staffed capacity.
    pub able: usize,
    /// Number of places with positive gross production.
    pub made: usize,
}

/// Opening diagnostics that are not persisted or used by the simulation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadinessReport {
    /// Places with no fuel in any pop's stock or hearth.
    pub fuel: Vec<FuelReadiness>,
    /// Food statistics in pop type order.
    pub food: Vec<FoodReadiness>,
    /// Non-herd goods in rules order.
    pub production: Vec<ProductionReadiness>,
}

/// The goods a place has staffed production capacity for, without predicting
/// whether the inputs, season or profitability will permit positive output.
///
/// # Errors
/// Rejects invalid staffing, levels or an unknown building definition.
pub fn staffed_made_goods(rules: &Rules, place: &PlaceState) -> Result<BTreeSet<usize>, DataError> {
    let mut made = BTreeSet::new();
    let mut mark = |id: &str| {
        if let Some(g) = rules.goods.iter().position(|good| good.id == id) {
            made.insert(g);
        }
    };
    for building in &place.buildings {
        if building.abandoned || building.level_records.is_empty() {
            continue;
        }
        let definition = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .ok_or_else(|| error("unknown building definition"))?;
        let working = crate::working_method_levels(building)?;
        let pools = crate::building_job_pools(definition, building)?;
        let away = vec![0; building.employment.len()];
        let staffed = crate::pool_staffing(&pools, &building.employment, &away, 1)?;
        let work = work_budgets(definition, building, &pools, &staffed, 1000)?;
        let herders = staffed.iter().map(|&days| days.into()).collect::<Vec<_>>();
        if crate::manure::yearly_milli(rules, definition, building, &pools, &herders, 1, 1000)? > 0
        {
            mark(crate::manure::MANURE);
        }
        for ((method, &levels), work) in definition.methods.iter().zip(&working).zip(work) {
            if levels == 0 {
                continue;
            }
            let can_make = |id: &str| staffed_output(method, id, &pools, &staffed);
            for (id, &amount) in method.annual_output.iter().chain(&method.byproducts) {
                if amount > 0 && can_make(id) {
                    mark(id);
                }
            }
            for byproduct in &method.weight_byproducts {
                if byproduct.ratio_pm > 0
                    && byproduct.from.iter().any(|id| {
                        method
                            .annual_output
                            .get(id)
                            .is_some_and(|amount| *amount > 0)
                            && can_make(id)
                    })
                {
                    mark(&byproduct.good);
                }
            }
            if work.is_zero() {
                continue;
            }
            for recipe in &method.recipes {
                let culture = building.recipe_state.culture.as_deref();
                let heads = |animal: &str| {
                    rules
                        .herd_species
                        .iter()
                        .position(|s| s.animal == animal)
                        .and_then(|s| building.herds.get(s))
                        .is_some_and(|count| *count > 0)
                };
                let eligible = match &recipe.input {
                    RecipeInput::Milk(animal) => {
                        heads(animal) && culture.is_some_and(|c| rules.peoples.milks(c, animal))
                    }
                    RecipeInput::Butcher(animal) => {
                        heads(animal) && culture.is_some_and(|c| rules.peoples.eats(c, animal))
                    }
                    RecipeInput::Shear(animal) => heads(animal),
                    RecipeInput::Good(_) | RecipeInput::Class(_) => true,
                };
                if !eligible {
                    continue;
                }
                for (id, &amount) in &recipe.outputs_milli {
                    if amount > 0 {
                        mark(id);
                    }
                }
                for byproduct in &recipe.physical_byproducts {
                    mark(&byproduct.output_good);
                }
            }
        }
    }
    Ok(made)
}

fn staffed_output(method: &Method, good: &str, pools: &[crate::JobPool], staffed: &[u64]) -> bool {
    let selected = method.made_by.get(good);
    pools.iter().zip(staffed).any(|(pool, &filled)| {
        filled > 0
            && method.jobs.iter().any(|job| {
                job.id == pool.job.id
                    && job.places > 0
                    && selected.map_or(!job.manager, |id| job.id == *id)
            })
    })
}

/// Observe fuel, accessible food and production after Stage A.
///
/// # Errors
/// Rejects an incompatible handoff, malformed state or overflowing holdings.
pub fn readiness_report(
    rules: &Rules,
    state: &EconomyState,
    handoff: &StageAHandoff,
) -> Result<ReadinessReport, DataError> {
    handoff.validate_for_state(rules, state)?;
    let mut report = ReadinessReport {
        fuel: Vec::new(),
        food: rules
            .pop_types
            .iter()
            .map(|kind| FoodReadiness {
                kind: kind.id.clone(),
                count: 0,
                zero_food: Vec::new(),
            })
            .collect(),
        production: rules
            .goods
            .iter()
            .filter(|good| {
                !rules
                    .herd_species
                    .iter()
                    .any(|species| species.animal == good.id)
            })
            .map(|good| ProductionReadiness {
                good: good.id.clone(),
                able: 0,
                made: 0,
            })
            .collect(),
    };
    let fuel_goods = rules
        .goods
        .iter()
        .enumerate()
        .filter(|(_, good)| good.category_supplied("fuel", 1) > 0)
        .map(|(g, _)| g)
        .collect::<Vec<_>>();
    for (place, provenance) in state.places.iter().zip(&handoff.places) {
        // The live food calculation memoizes supply plans. A private cache keeps
        // diagnostic reads from populating the world's cache.
        let mut observed = place.clone();
        observed.supply_cache = crate::supply::Cache::default();
        let place = &observed;
        let made = staffed_made_goods(rules, place)?;
        let mut has_fuel = false;
        let owners = (0..place.buildings.len())
            .map(|b| crate::owner_shares_readonly(place, b).map(|(shares, _)| shares))
            .collect::<Result<Vec<_>, _>>()?;
        for (slot, pop) in place.pops.iter().enumerate() {
            has_fuel |= fuel::fuel_holding(rules, &pop.stock, pop.consumption.hearth_milli)? > 0;
            let row = report
                .food
                .iter_mut()
                .find(|row| row.kind == pop.kind)
                .ok_or_else(|| error("unknown population type"))?;
            row.count += 1;
            let food = food_energy::held_kcal(rules, place, slot, &owners)
                .ok_or_else(|| error("invalid food holding"))?;
            if food == 0 {
                row.zero_food.push((place.id.clone(), slot));
            }
        }
        if !has_fuel {
            report.fuel.push(fuel_readiness(
                rules,
                place,
                &fuel_goods,
                &made,
                &provenance.gross_produced,
            )?);
        }
        let non_herd = (0..rules.goods.len()).filter(|&g| species_of(rules, g).is_none());
        for (g, row) in non_herd.zip(&mut report.production) {
            row.able += usize::from(made.contains(&g));
            row.made += usize::from(provenance.gross_produced[g] > 0);
        }
    }
    Ok(report)
}

fn fuel_readiness(
    rules: &Rules,
    place: &PlaceState,
    fuel_goods: &[usize],
    made: &BTreeSet<usize>,
    gross: &[u64],
) -> Result<FuelReadiness, DataError> {
    let cause = if !fuel_goods.iter().any(|g| made.contains(g)) {
        FuelCause::CannotMake
    } else if fuel_goods.iter().any(|&g| gross[g] > 0) {
        FuelCause::MadeSome
    } else {
        FuelCause::MadeNone
    };
    let outside_pops = fuel_goods
        .iter()
        .map(|&g| {
            // The storehouse stock already represents all of its accounts.
            let units = place
                .buildings
                .iter()
                .try_fold(0_u64, |sum, building| {
                    sum.checked_add(*building.stock.get(g)?)
                })
                .ok_or_else(|| error("invalid or overflowing outside fuel stock"))?;
            Ok((rules.goods[g].id.clone(), units))
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    Ok(FuelReadiness {
        place_id: place.id.clone(),
        cause,
        outside_pops,
    })
}

#[cfg(test)]
mod tests;
