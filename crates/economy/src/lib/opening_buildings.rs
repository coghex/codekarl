//! Opening buildings.

use super::opening_free_ground::FreeGround;
use super::opening_level_selection::{direct_output, opening_level};
use super::{
    BTreeMap, BuildingAssignment, BuildingForm, BuildingState, CampStart, DataError, Employment,
    LandCounts, LevelRecord, MATURE_PAYDAYS, PopState, RecipeState, Rules, StartDemand,
    WAGE_HISTORY_MONTHS, building_condition, carried, derive_level_sums, is_craft_workshop,
    land_claims, level_candidates, missing_data, opening_output_for_records, seasonal_accounts,
    upkeep,
};

/// A wright's workshop of `levels` levels of its one method, standing unstaffed (CK-495).
///
/// # Errors
/// Returns an error when the rules have no wright's workshop or the units overflow.
pub fn wright_workshop(
    rules: &Rules,
    pops: usize,
    levels: u32,
    culture: Option<String>,
) -> Result<BuildingState, DataError> {
    craft_workshop(rules, pops, "wright", levels, culture)
}

/// Build an authored craft workshop with the wright's ownership and storage rules.
///
/// # Errors
/// Returns an error for an unknown workshop or overflowing capacity.
pub fn craft_workshop(
    rules: &Rules,
    pops: usize,
    kind: &str,
    levels: u32,
    culture: Option<String>,
) -> Result<BuildingState, DataError> {
    if !is_craft_workshop(kind) {
        return Err(missing_data(
            "buildings.workshop".into(),
            "unknown workshop",
        ));
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == kind)
        .ok_or_else(|| missing_data(format!("buildings.{kind}"), "definition is missing"))?;
    let records = (0..levels)
        .map(|number| LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: crate::boat_wear::BoatWear::default(),
            paused: false,
            number,
            method: 0,
            ground: None,
            paydays: MATURE_PAYDAYS,
            unpaid_work: BTreeMap::new(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: upkeep::ShearMonth::default(),
            paydays_at_pause: None,
            paused_month: None,
        })
        .collect::<Vec<_>>();
    let (method_suitability, herd_grazing_sums) = derive_level_sums(rules, definition, &records)?;
    let species = rules.herd_species.len();
    Ok(BuildingState {
        form: BuildingForm::Timber,
        condition: building_condition::StructuralCondition::default(),
        monthly_make: BTreeMap::new(),
        workers_part: crate::WorkersPart::default(),
        digging: crate::Digging::default(),
        storage: None,
        hire_carries: BTreeMap::new(),
        fuel_hands: BTreeMap::new(),
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        local_tools: crate::LocalTools::default(),
        heir: None,
        opening_owner: None,
        owner_type: None,
        abandoned: false,
        kind: kind.to_owned(),
        levels,
        units: levels
            .checked_mul(definition.methods[0].size_units)
            .ok_or_else(|| missing_data("buildings.wright".into(), "units overflow"))?,
        method_levels: vec![levels],
        level_records: records.into(),
        herds: vec![0; species],
        employment: vec![Employment::default(); pops],
        stock: vec![0; rules.goods.len()],
        storehouse_accounts: None,
        production_carries: vec![vec![0; rules.goods.len()]; definition.methods.len()],
        method_suitability,
        herd_grazing_sums,
        herd_birth_carries: vec![0; species],
        herd_death_carries: vec![0; species],
        recipe_state: RecipeState {
            culture,
            ..RecipeState::default()
        },
        herd_product_carries: vec![0; rules.herd_species.iter().map(|s| s.products.len()).sum()],
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),
        fee_pending: vec![0; rules.goods.len()],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: crate::workshop_earnings::WorkshopEarnings::default(),
    })
}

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
pub(super) fn place_camp(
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

/// A lumber camp's building state from its placed levels (CK-498): standing unstaffed with the owner type it was placed with.
///
/// # Errors
/// Returns an error when the rules have no lumber camp.
pub(super) fn camp_building(
    rules: &Rules,
    pops: usize,
    assignment: BuildingAssignment,
    owner_type: &str,
) -> Result<BuildingState, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "lumber_camp")
        .ok_or_else(|| missing_data("buildings.lumber_camp".into(), "definition is missing"))?;
    let species = rules.herd_species.len();
    let levels = u32::try_from(assignment.level_records.len())
        .map_err(|_| missing_data("buildings.lumber_camp".into(), "level count overflow"))?;
    Ok(BuildingState {
        form: BuildingForm::Timber,
        condition: building_condition::StructuralCondition::default(),
        storage: None,
        owner_type: Some(owner_type.to_owned()),
        hire_carries: BTreeMap::new(),
        fuel_hands: assignment.fuel_hands,
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        local_tools: crate::LocalTools::default(),
        heir: None,
        opening_owner: None,
        abandoned: false,
        kind: "lumber_camp".to_owned(),
        levels,
        units: assignment.used_units,
        method_levels: assignment.method_levels,
        level_records: assignment.level_records.into(),
        herds: vec![0; species],
        employment: vec![Employment::default(); pops],
        stock: vec![0; rules.goods.len()],
        monthly_make: BTreeMap::new(),
        workers_part: crate::WorkersPart::default(),
        digging: crate::Digging::default(),
        storehouse_accounts: None,
        production_carries: vec![vec![0; rules.goods.len()]; definition.methods.len()],
        method_suitability: assignment.method_suitability,
        herd_grazing_sums: assignment.herd_grazing_sums,
        herd_birth_carries: vec![0; species],
        herd_death_carries: vec![0; species],
        recipe_state: RecipeState::default(),
        herd_product_carries: vec![0; rules.herd_species.iter().map(|s| s.products.len()).sum()],
        wage_offers: BTreeMap::new(),
        wage_arrears: BTreeMap::new(),
        wage_current: BTreeMap::new(),
        fee_pending: vec![0; rules.goods.len()],
        last_made: Vec::new(),
        current_made: Vec::new(),
        fee_carries: Vec::new(),
        wage_history: vec![0; 12],
        paid_history: vec![0; WAGE_HISTORY_MONTHS],
        paid_years: vec![0; WAGE_HISTORY_MONTHS],
        labour_days: BTreeMap::new(),
        earnings: crate::workshop_earnings::WorkshopEarnings::default(),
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
