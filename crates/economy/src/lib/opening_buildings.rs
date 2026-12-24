//! Opening buildings.

use super::{
    BTreeMap, BuildingAssignment, BuildingForm, BuildingState, CampStart, DataError, Employment,
    LandCounts, LevelRecord, MATURE_PAYDAYS, PopState, RecipeState, Rules, StartDemand,
    WAGE_HISTORY_MONTHS, building_condition, derive_level_sums, is_craft_workshop, land_claims,
    level_candidates, missing_data, opening_output_for_records, seasonal_accounts, upkeep,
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
        digging: crate::Digging::default(),
        storage: None,
        hire_carries: BTreeMap::new(),
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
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
        level_records: records,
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

/// Places one authored lumber camp (CK-498) before any other building of its place: each level claims its forest cells from the place's
/// shared budget on its owned land and is credited to the fuel need, before any need-first pick, by the function that credits any picked
/// level (the terrain-adjusted estimate of its annual output, 3,000,000 fuel units of hardwood). A camp that does not fit refuses the
/// load.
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
    while used_units < capacity {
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
        level_records.push(LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            paused: false,
            number: u32::try_from(level_records.len())
                .map_err(|_| missing_data(entry.clone(), "level count overflow"))?,
            method: u32::try_from(candidate.index)
                .map_err(|_| missing_data(entry.clone(), "method count overflow"))?,
            ground: candidate.terrain,
            paydays: MATURE_PAYDAYS,
            unpaid_work: seasonal_accounts(rules, definition, method),
            unpaid_month: BTreeMap::new(),
            shear_month: upkeep::ShearMonth::default(),
            upkeep_year: BTreeMap::new(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        });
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
        cut_for_room: None,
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
        records_version: 0,
        planned_move: None,
        paused_owners: BTreeMap::new(),
        resumed: false,
        heir: None,
        opening_owner: None,
        abandoned: false,
        kind: "lumber_camp".to_owned(),
        levels,
        units: assignment.used_units,
        method_levels: assignment.method_levels,
        level_records: assignment.level_records,
        herds: vec![0; species],
        employment: vec![Employment::default(); pops],
        stock: vec![0; rules.goods.len()],
        monthly_make: BTreeMap::new(),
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
/// no peasant pop its largest labourer pop, and with neither it is abandoned (CK-495). Ties go to the first pop.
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
        match largest("peasant").or_else(|| largest("labourer")) {
            Some(slot) => {
                building.opening_owner = Some(slot);
                building.abandoned = false;
            }
            None => building.abandoned = true,
        }
    }
}
