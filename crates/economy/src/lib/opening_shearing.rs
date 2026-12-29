//! Opening projections and placement of shearing levels.

use super::{
    BTreeMap, BuildingAssignment, BuildingState, BuildingType, DataError, Ground, LandCounts,
    LevelRecord, MATURE_PAYDAYS, Method, RecipeInput, Rules, Site, StartDemand, counts_hands,
    days_in_month, derive_level_sums, land_claims, method_suitability_pm, missing_data,
    opening_recipes, seasonal_accounts, upkeep,
};
use crate::opening_hands::{
    FreeHands, LevelHands, Levels, crew, weight_byproducts, work_output, worked, working_crew,
};

pub(super) fn report_unstaffed_shearers(
    rules: &Rules,
    place: &str,
    buildings: &[BuildingState],
    report: &mut Vec<String>,
) {
    for building in buildings {
        let Some(definition) = rules
            .buildings
            .iter()
            .find(|definition| definition.id == building.kind)
        else {
            continue;
        };
        for record in &building.level_records {
            let method = &definition.methods[record.method as usize];
            if method.id != "shearing" {
                continue;
            }
            let Some(producer) = &method.producer else {
                continue;
            };
            let staffed = building
                .employment
                .iter()
                .any(|entry| entry.jobs.get(producer).copied().unwrap_or(0) > 0);
            if !staffed {
                report.push(format!(
                    "{place} {} level {}: shearers not staffed",
                    building.kind, record.number
                ));
            }
        }
    }
}

/// Rebuild the final startup supply from the records that survived the food pass and trade.
pub(super) fn opening_output_for_records(
    rules: &Rules,
    building: &BuildingType,
    records: &[LevelRecord],
    culture: Option<&str>,
    calendar: (u16, u8),
    quality_pm: &crate::FarmlandQuality,
) -> Result<BTreeMap<String, u64>, DataError> {
    let levels = (records, None);
    opening_output_of_herds(rules, building, levels, None, culture, calendar, quality_pm)
}

/// As `opening_output_for_records`, with the given `herds`, the heads of each kind of animal, and with the people that each level has,
/// where some are given. With people it has what comes by weight with their harvest, as a level's pick has (CK-815).
pub(super) fn opening_output_of_herds(
    rules: &Rules,
    building: &BuildingType,
    (records, hands): (&[LevelRecord], Option<&[LevelHands]>),
    herds: Option<&[u64]>,
    culture: Option<&str>,
    calendar: (u16, u8),
    quality_pm: &crate::FarmlandQuality,
) -> Result<BTreeMap<String, u64>, DataError> {
    let mut output = BTreeMap::<String, u64>::new();
    for (number, record) in records.iter().enumerate() {
        let method = &building.methods[record.method as usize];
        let level = hands.and_then(|hands| hands.get(number));
        let mut add = |id: &str, amount: u128| {
            let amount = u64::try_from(amount)
                .map_err(|_| missing_data("projection".into(), "annual output overflow"))?;
            let current = output.entry(id.to_owned()).or_default();
            *current = current
                .checked_add(amount)
                .ok_or_else(|| missing_data("projection".into(), "annual output sum overflow"))?;
            Ok::<_, DataError>(())
        };
        let mut harvest = BTreeMap::new();
        for (id, base) in &method.annual_output {
            let amount = starting_method_output(
                rules,
                building,
                method,
                id,
                *base,
                record.ground.as_deref(),
                quality_pm,
            )?;
            let carried = super::carried(amount, record.ore_factor_pm);
            let amount = level.map_or(carried, |level| worked(carried, level.making(method, id)));
            add(id, amount)?;
            harvest.insert(id.as_str(), amount);
        }
        if level.is_some() {
            let harvest = |id: &str| harvest.get(id).copied().unwrap_or(0);
            for (good, amount) in weight_byproducts(rules, method, harvest) {
                add(&rules.goods[good].id, amount)?;
            }
        }
    }
    if let Some(culture) = culture {
        for (good, amount) in opening_recipes::project_herds(
            rules,
            building,
            (records, hands),
            herds,
            culture,
            calendar,
        )?
        .into_iter()
        .enumerate()
        {
            let amount = u64::try_from(amount.to_integer())
                .map_err(|_| missing_data("projection".into(), "recipe output overflow"))?;
            if amount > 0 {
                let current = output.entry(rules.goods[good].id.clone()).or_default();
                *current = current.checked_add(amount).ok_or_else(|| {
                    missing_data("projection".into(), "recipe output sum overflow")
                })?;
            }
        }
    }
    opening_drink_projection(building, (records, hands), calendar, output)
}

/// Apply the building's own projected ingredients to its placed drink companions exactly once.
fn opening_drink_projection(
    building: &BuildingType,
    (records, hands): (&[LevelRecord], Option<&[LevelHands]>),
    calendar: (u16, u8),
    output: BTreeMap<String, u64>,
) -> Result<BTreeMap<String, u64>, DataError> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    if !["monastery", "nunnery"].contains(&building.id.as_str()) {
        return Ok(output);
    }
    let mut ledger = output
        .into_iter()
        .map(|(id, amount)| (id, ExactRatio::from(amount)))
        .collect::<BTreeMap<_, _>>();
    let mut days = 0_u64;
    for offset in 0..12_u16 {
        let absolute = u16::from(calendar.1 - 1) + offset;
        let year = calendar
            .0
            .checked_add(absolute / 12)
            .ok_or_else(|| missing_data("projection.drinks".into(), "calendar overflow"))?;
        let month = u8::try_from(absolute % 12 + 1).expect("month fits");
        days += u64::from(
            days_in_month(year, month)
                .map_err(|error| missing_data("projection.drinks".into(), &error.to_string()))?,
        );
    }
    for (number, record) in records.iter().enumerate() {
        let method = &building.methods[record.method as usize];
        if !["brewing", "mead_making"].contains(&method.id.as_str()) {
            continue;
        }
        let Some(recipe) = method.recipes.first() else {
            continue;
        };
        let RecipeInput::Good(input) = &recipe.input else {
            continue;
        };
        let level = hands
            .and_then(|hands| hands.get(number).cloned())
            .unwrap_or_else(|| crew(&mut None, method, Some(record)));
        let (makers, _) = level.producing(method);
        if recipe.work_milli == 0 || recipe.input_units == 0 {
            return Err(missing_data(
                "projection.drinks".into(),
                "invalid recipe rate",
            ));
        }
        let available = ledger.get(input).cloned().unwrap_or(ExactRatio::ZERO);
        let input_per_batch = ExactRatio::from(recipe.input_units);
        let capacity = ExactRatio::new(
            BigInt::from(days) * BigInt::from(makers) * BigInt::from(1000),
            BigInt::from(recipe.work_milli),
        );
        let batches = (available / &input_per_batch).min(capacity);
        *ledger
            .entry(input.clone())
            .or_insert_with(|| ExactRatio::ZERO) -= &batches * input_per_batch;
        for (good, amount) in &recipe.outputs_milli {
            *ledger
                .entry(good.clone())
                .or_insert_with(|| ExactRatio::ZERO) +=
                &batches * ExactRatio::from_signed(i128::from(*amount), 1000);
        }
    }
    ledger
        .into_iter()
        .filter_map(|(id, amount)| {
            if amount == ExactRatio::ZERO {
                return None;
            }
            Some(
                u64::try_from(amount.to_integer())
                    .map(|units| (id, units))
                    .map_err(|_| missing_data("projection.drinks".into(), "output overflow")),
            )
        })
        .collect()
}

/// Give the flock of the place's building `index` of so many `units` its shearing level, in the stead of a small food pick where no unit is
/// left, and let the place's keeping levels follow what changes (CK-775).
pub(super) fn settle_shearers(
    site: &Site,
    (index, units, sheep): (usize, u32, bool),
    assignment: &mut BuildingAssignment,
    ground: &mut Ground,
    demand: &mut StartDemand,
) -> Result<(), DataError> {
    let (rules, building) = (site.rules, site.building);
    // A year's make of the levels as they stand.
    let make = |assignment: &BuildingAssignment| {
        opening_output_of_herds(
            rules,
            building,
            (&assignment.level_records, Some(&assignment.hands)),
            None,
            site.culture,
            site.calendar,
            site.quality_pm,
        )
    };
    let before = demand.keeps().then(|| make(assignment)).transpose()?;
    let mut hands = ground.hands.as_mut().filter(|_| counts_hands(building));
    if sheep && assignment.used_units == units {
        trade_food_for_opening_shearing(
            rules,
            building,
            assignment,
            ground.land,
            ground.budget.as_deref_mut(),
            site.quality_pm,
            hands.as_deref_mut(),
        )?;
    }
    place_opening_shearing(rules, building, assignment, units, sheep, hands)?;
    if let Some(before) = before {
        let now = make(assignment)?;
        let levels = Levels {
            records: assignment.level_records.clone(),
            hands: assignment.hands.clone(),
        };
        demand.turn_to(index);
        demand.end_building(rules, building, &levels, (&before, &now));
    }
    Ok(())
}

/// Free the least-credit small food pick for the flock's shearing level. The people of that pick go back to `free`, the ones the start
/// counts, if they and the others there can shear; else it stands (CK-815).
#[expect(
    clippy::too_many_lines,
    reason = "Scoring, removing and releasing a traded level form one operation"
)]
pub(super) fn trade_food_for_opening_shearing(
    rules: &Rules,
    building: &BuildingType,
    assignment: &mut BuildingAssignment,
    land: &mut LandCounts,
    budget: Option<&mut land_claims::LandBudget>,
    quality_pm: &crate::FarmlandQuality,
    free: Option<&mut FreeHands>,
) -> Result<(), DataError> {
    let Some(shearing) = building
        .methods
        .iter()
        .position(|method| method.id == "shearing")
    else {
        return Ok(());
    };
    if assignment.method_levels[shearing] != 0 || building.methods[shearing].size_units != 1 {
        return Ok(());
    }
    let mut victim = None;
    for (index, record) in assignment.level_records.iter().enumerate() {
        let method = &building.methods[record.method as usize];
        if method.size_units != 1
            || ![
                "beekeeping",
                "river_fishing",
                "shore_gathering",
                "seabird_fowling",
                "monastic_garden",
            ]
            .contains(&method.id.as_str())
        {
            continue;
        }
        let mut output = Vec::new();
        for (id, base) in &method.annual_output {
            let good = rules
                .goods
                .iter()
                .position(|good| good.id == *id)
                .ok_or_else(|| {
                    missing_data(
                        format!("goods.{id}"),
                        "method output references unknown good",
                    )
                })?;
            output.push((
                good,
                starting_method_output(
                    rules,
                    building,
                    method,
                    id,
                    *base,
                    record.ground.as_deref(),
                    quality_pm,
                )?,
            ));
        }
        if let Some(hands) = assignment.hands.get(index) {
            work_output(rules, method, hands, &mut output);
        }
        let score = StartDemand::food_credit(rules, &output);
        if victim.is_none_or(|(best, _)| score <= best) {
            victim = Some((score, index));
        }
    }
    let Some((_, index)) = victim else {
        return Ok(());
    };
    if let Some(free) = free {
        let mut trial = free.clone();
        trial.give_back(assignment.hands[index].clone());
        if working_crew(&mut Some(trial.clone()), &building.methods[shearing], None).is_none() {
            assignment.without.insert(shearing);
            return Ok(());
        }
        *free = trial;
    }
    assignment.hands.remove(index);
    let record = assignment.level_records.remove(index);
    let method = &building.methods[record.method as usize];
    assignment.method_levels[record.method as usize] -= 1;
    assignment.used_units -= 1;
    if method.resource == "usable_land" {
        let ground = record
            .ground
            .as_deref()
            .ok_or_else(|| missing_data("projection.shearing".into(), "missing crop ground"))?;
        let cost = u64::from(building.land_per_level) * 1000;
        let available = land
            .fertility_pm
            .get_mut(ground)
            .ok_or_else(|| missing_data("projection.shearing".into(), "missing crop terrain"))?;
        *available = available
            .checked_add(cost)
            .ok_or_else(|| missing_data("projection.shearing".into(), "fertility overflow"))?;
        assignment.used_land = assignment
            .used_land
            .saturating_sub(u32::from(building.land_per_level));
        if let Some(budget) = budget {
            let claim = budget
                .terrains
                .get_mut(ground)
                .ok_or_else(|| missing_data("projection.shearing".into(), "missing crop claim"))?;
            claim.used_fertility = claim.used_fertility.checked_sub(cost).ok_or_else(|| {
                missing_data("projection.shearing".into(), "crop claim underflow")
            })?;
        }
    } else if ["forest", "bog"].contains(&method.resource.as_str()) {
        if let Some(budget) = budget {
            let claim = budget.terrains.get_mut(&method.resource).ok_or_else(|| {
                missing_data("projection.shearing".into(), "missing extraction claim")
            })?;
            claim.extraction_cells = claim
                .extraction_cells
                .checked_sub(u64::from(method.cells_per_level.unwrap_or(0)))
                .ok_or_else(|| {
                    missing_data("projection.shearing".into(), "extraction claim underflow")
                })?;
        }
    } else if method.resource == "sea" {
        assignment.used_sea = assignment.used_sea.saturating_sub(1);
    }
    for (number, record) in assignment.level_records.iter_mut().enumerate() {
        record.number = u32::try_from(number)
            .map_err(|_| missing_data("projection.shearing".into(), "level number overflow"))?;
    }
    Ok(())
}

/// Add the non-food processor only after the allocator has made every food pick, if somebody of `free` can work it.
pub(super) fn place_opening_shearing(
    rules: &Rules,
    building: &BuildingType,
    assignment: &mut BuildingAssignment,
    capacity: u32,
    has_sheep: bool,
    free: Option<&mut FreeHands>,
) -> Result<(), DataError> {
    if !has_sheep {
        return Ok(());
    }
    let Some(index) = building
        .methods
        .iter()
        .position(|method| method.id == "shearing")
    else {
        return Ok(());
    };
    let method = &building.methods[index];
    if assignment.method_levels[index] != 0
        || capacity.saturating_sub(assignment.used_units) < method.size_units
    {
        return Ok(());
    }
    let mut left = free.as_deref().cloned();
    let Some(hands) = working_crew(&mut left, method, None) else {
        assignment.without.insert(index);
        return Ok(());
    };
    if let (Some(free), Some(left)) = (free, left) {
        *free = left;
    }
    assignment.hands.push(hands);
    assignment.used_units = assignment
        .used_units
        .checked_add(method.size_units)
        .ok_or_else(|| missing_data("projection.shearing".into(), "unit count overflow"))?;
    assignment.method_levels[index] = 1;
    assignment.level_records.push(LevelRecord {
        ore_claim: None,
        ore_factor_pm: 1000,
        weight_pm: 1000,
        boat: None,
        boat_wear: crate::boat_wear::BoatWear::default(),
        paused: false,
        number: u32::try_from(assignment.level_records.len())
            .map_err(|_| missing_data("projection.shearing".into(), "level count overflow"))?,
        method: u32::try_from(index)
            .map_err(|_| missing_data("projection.shearing".into(), "method index overflow"))?,
        ground: None,
        paydays: MATURE_PAYDAYS,
        unpaid_work: seasonal_accounts(rules, building, method),
        upkeep_year: BTreeMap::new(),
        unpaid_month: BTreeMap::new(),
        shear_month: upkeep::ShearMonth::default(),
        last_switch: None,
        byproduct_carries: BTreeMap::new(),
        paydays_at_pause: None,
        paused_month: None,
    });
    (assignment.method_suitability, assignment.herd_grazing_sums) =
        derive_level_sums(rules, building, &assignment.level_records)?;
    Ok(())
}

pub(super) fn starting_method_output(
    rules: &Rules,
    building: &BuildingType,
    method: &Method,
    good_id: &str,
    base_output: u64,
    terrain: Option<&str>,
    quality_pm: &crate::FarmlandQuality,
) -> Result<u128, DataError> {
    let suitability = method_suitability_pm(rules, building, method, good_id, terrain);
    let mut numerator = u128::from(base_output)
        .checked_mul(u128::from(suitability))
        .ok_or_else(|| {
            missing_data(
                format!("buildings.methods.{}.annual_output.{good_id}", method.id),
                "annual output estimate overflow",
            )
        })?;
    let mut denominator = 1000_u128;
    if method.resource == "usable_land" {
        numerator = numerator
            .checked_mul(u128::from(quality_pm.on(terrain)))
            .ok_or_else(|| {
                missing_data(
                    format!("buildings.methods.{}.annual_output.{good_id}", method.id),
                    "fertility scaled output overflow",
                )
            })?;
        denominator = denominator
            .checked_mul(u128::from(rules.fertility_reference_pm))
            .ok_or_else(|| {
                missing_data(
                    "fertility_reference_pm".to_owned(),
                    "output denominator overflow",
                )
            })?;
    }
    Ok(numerator / denominator)
}
