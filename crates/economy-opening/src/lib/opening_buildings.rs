//! Opening buildings.

use super::opening_free_ground::FreeGround;
use super::opening_level_selection::{direct_output, opening_level};
use super::{
    BTreeMap, BuildingAssignment, BuildingState, CampStart, DataError, LandCounts, LevelRecord,
    PopState, Rules, StartDemand, carried, derive_level_sums, is_craft_workshop, land_claims,
    level_candidates, missing_data, opening_output_for_records, seasonal_accounts,
};

/// The next level of a camp listed at an island place, on what it holds or reaches by boat and credited at its factor (CK-740); none
/// where that is not enough for a level.
fn island_level(
    rules: &Rules,
    definition: &crate::BuildingType,
    budget: &mut land_claims::LandBudget,
    free: &mut FreeGround,
    demand: &mut StartDemand,
    quality_pm: &crate::FarmlandQuality,
    number: usize,
) -> Result<Option<LevelRecord>, DataError> {
    let method = &definition.methods[0];
    let Some(level) = free.level(method, budget) else {
        return Ok(None);
    };
    free.take(method, &level, budget)?;
    let ground = Some(method.resource.clone());
    let mut output = direct_output(rules, definition, method, ground.as_deref(), quality_pm)?;
    for (_, units) in &mut output {
        *units = carried(*units, level.carriage.factor_pm);
    }
    demand.provide(rules, &output);
    let accounts = seasonal_accounts(rules, definition, method);
    let mut record = opening_level(number, 0, ground, accounts)?;
    record.ore_claim = level.claim;
    record.ore_factor_pm = level.carriage.factor_pm;
    record.weight_pm = level.carriage.weight_pm;
    record.boat = level.boat;
    Ok(Some(record))
}

/// Places one authored lumber camp (CK-498) before any other building of its place: each level claims its forest cells from the place's
/// shared budget on its owned land and is credited to the fuel need, before any need-first pick, by the function that credits any picked
/// level (the terrain-adjusted estimate of its annual output, 3,000,000 fuel units of hardwood). At an island place a level takes its
/// ground and its boat as any other level there does (CK-740). A camp that does not fit refuses the load.
///
/// # Errors
/// Returns an error naming the place and the camp when its claim does not fit, or when the rules have no lumber camp.
#[expect(
    clippy::too_many_arguments,
    reason = "The camp takes the opening's shared budgets like any building"
)]
pub fn place_camp(
    rules: &Rules,
    place: &str,
    index: usize,
    authored: &CampStart,
    land: &mut LandCounts,
    remaining_sea: &mut u32,
    demand: &mut StartDemand,
    quality_pm: &crate::FarmlandQuality,
    mut budget: Option<&mut land_claims::LandBudget>,
    free: &mut FreeGround,
    calendar: (u16, u8),
) -> Result<BuildingAssignment, DataError> {
    let entry = format!("places.{place}.lumber_camps.{index}");
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "lumber_camp")
        .ok_or_else(|| missing_data("buildings.lumber_camp".into(), "definition is missing"))?;
    let method = &definition.methods[0];
    let mut assigned = vec![0_u32; definition.methods.len()];
    let mut level_records = Vec::new();
    let capacity = authored
        .levels
        .checked_mul(method.size_units)
        .ok_or_else(|| missing_data(entry.clone(), "camp units overflow"))?;
    let mut used_units = 0_u32;
    let island = land
        .ore_reach
        .as_ref()
        .is_some_and(|place| place.across.is_some());
    while used_units < capacity {
        if island && let Some(budget) = budget.as_deref_mut() {
            let record = island_level(
                rules,
                definition,
                budget,
                free,
                demand,
                quality_pm,
                level_records.len(),
            )?
            .ok_or_else(|| {
                missing_data(entry.clone(), "no boat reaches enough forest for the camp")
            })?;
            level_records.push(record);
            used_units += method.size_units;
            assigned[0] += 1;
            continue;
        }
        let mut candidates = level_candidates(
            rules,
            definition,
            land,
            *remaining_sea,
            quality_pm,
            &assigned,
            budget.as_deref(),
            capacity - used_units,
            &level_records,
            None,
            calendar,
            None,
        )?;
        if candidates.is_empty() {
            return Err(missing_data(
                entry,
                "the camp's forest claim does not fit the place's owned forest",
            ));
        }
        // The camp is credited as the accepted opening credits a picked wood level: the terrain-adjusted estimate of its annual output.
        let candidate = candidates.swap_remove(0);
        let output = candidate.output;
        demand.provide(rules, &output);
        if let Some(budget) = budget.as_deref_mut() {
            budget.claim_extraction(
                &method.resource,
                u64::from(method.cells_per_level.unwrap_or(0)),
            )?;
        }
        used_units += method.size_units;
        assigned[candidate.index] += 1;
        level_records.push(opening_level(
            level_records.len(),
            candidate.index,
            candidate.terrain,
            seasonal_accounts(rules, definition, method),
        )?);
    }
    let (method_suitability, herd_grazing_sums) =
        derive_level_sums(rules, definition, &level_records)?;
    let output = opening_output_for_records(
        rules,
        definition,
        &level_records,
        None,
        calendar,
        quality_pm,
    )?;
    Ok(BuildingAssignment {
        method_levels: assigned,
        level_records,
        method_suitability,
        herd_grazing_sums,
        used_land: 0,
        used_sea: 0,
        used_units,
        output,
        hands: Vec::new(),
        without: std::collections::BTreeSet::new(),
        short: None,
        no_herders: false,
        fuel_hands: BTreeMap::new(),
    })
}

/// An authored workshop nobody was hired to at the opening is owned until its first hire by the place's largest peasant pop, or with
/// no peasant pop its largest labourer pop, and then its largest clergy pop, who may work there too (CK-821). With none of them it is
/// abandoned (CK-495). Ties go to the first pop.
pub(super) fn assign_opening_owners(pops: &[PopState], buildings: &mut [BuildingState]) {
    let largest = |kind: &str| {
        pops.iter()
            .enumerate()
            .filter(|(_, pop)| pop.kind == kind && pop.workers + pop.dependents > 0)
            .max_by(|(a, left), (b, right)| {
                (left.workers + left.dependents)
                    .cmp(&(right.workers + right.dependents))
                    .then_with(|| b.cmp(a))
            })
            .and_then(|(index, _)| u32::try_from(index).ok())
    };
    for building in buildings.iter_mut().filter(|building| {
        is_craft_workshop(&building.kind)
            && building.opening_owner.is_none()
            && building.employment.iter().all(|entry| entry.workers == 0)
    }) {
        // Ownership resolved while the workshop stood unstaffed may have left it with nobody: the opening owner is its owner.
        match ["peasant", "labourer", "clergy"]
            .into_iter()
            .find_map(largest)
        {
            Some(slot) => {
                building.opening_owner = Some(slot);
                building.abandoned = false;
            }
            None => building.abandoned = true,
        }
    }
}
