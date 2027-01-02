//! Settlement of structural collapse, upkeep and ruin.

use ck_sim::exact_ratio::ExactRatio;

use crate::{
    BuildingState, BuildingType, DataError, Date, Method, PlaceState, Rules, add_counter_units,
    building_condition::StructuralUpkeepOutcome,
    job_ranking::trim_and_rank_jobs_for_days,
    level_job_pools, missing_data, settle_overflow,
    staffed_production::definition,
    vacated_jobs::{Day, fill_emptied},
    worker_settlement::settle_sex_jobs,
};

/// The heads of a building after a change of levels, and what becomes of the others, by kind in the order of the rules.
pub type HerdSwitch = (Vec<u64>, Vec<u64>, Vec<u64>, Vec<u64>);

/// Complete a staged structural collapse with the normal job and herd transitions.
/// The caller installs the place and its estate book together after all place
/// operations succeed.
///
/// # Errors
/// Rejects inconsistent buildings, jobs, herds, holds, dates or ledger dimensions.
#[expect(
    clippy::too_many_arguments,
    reason = "A collapse settles geometry, workers, herd and estate holds together."
)]
pub fn settle_collapse(
    rules: &Rules,
    place: &mut PlaceState,
    building_index: usize,
    date: Date,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    ledger: &mut crate::PlaceProductionLedger,
    seed: u64,
    book: &mut crate::contracts::ContractBook,
) -> Result<(), DataError> {
    settle_lost_units(
        rules,
        place,
        building_index,
        date,
        prices,
        quality,
        ledger,
        seed,
        book,
        None,
    )
}

/// Settle the structural transition of a collapse, or of a downsize (CK-541 §3.6) when `order` names the records it removes after
/// the unused units. The two share every step but the choice of records.
///
/// # Errors
/// Returns an error if the building or its method does not fit the rules, or a total overflows.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "A collapse settles geometry, workers, herd and estate holds together."
)]
pub fn settle_lost_units(
    rules: &Rules,
    place: &mut PlaceState,
    building_index: usize,
    date: Date,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    ledger: &mut crate::PlaceProductionLedger,
    seed: u64,
    book: &mut crate::contracts::ContractBook,
    order: Option<&[u32]>,
) -> Result<(), DataError> {
    let fail = || missing_data("building.collapse".into(), "invalid collapse settlement");
    let species = rules.herd_species.len();
    if ledger.produced.len() != rules.goods.len()
        || ledger.herd_deaths.len() != species
        || ledger.herd_slaughter.len() != species
        || ledger.herd_arrivals.len() != species
    {
        return Err(fail());
    }
    let mut staged = place.clone();
    let mut staged_book = book.clone();
    let mut staged_ledger = ledger.clone();
    let owners = crate::resolve_owner_shares(&mut staged, building_index)?;
    let original = staged.buildings.get(building_index).ok_or_else(fail)?;
    let def = definition(rules, original)?;
    let old_working = crate::working_method_levels(original)?;
    let prepared = match order {
        Some(order) => crate::building_condition::prepare_downsize_geometry(
            rules, original, date.year, date.month, order,
        )?,
        None => crate::building_condition::prepare_collapse_geometry(
            rules, original, date.year, date.month,
        )?,
    };
    let Some(mut geometry) = prepared else {
        return Ok(());
    };
    if geometry.plan.remaining_units == 0 {
        geometry
            .building
            .condition
            .snapshot_ruin_owners(&owners)
            .map_err(|_| fail())?;
    }
    let freed = original
        .level_records
        .iter()
        .filter(|record| geometry.plan.removed_records.contains(&record.number))
        .filter_map(|record| record.boat)
        .collect::<Vec<_>>();
    let owner = crate::owner_pop_kind(original);
    staged.trade.free_boats(owner, freed);
    staged.buildings[building_index] = geometry.building;
    let building = &mut staged.buildings[building_index];
    let new_working = crate::working_method_levels(building)?;
    validate_carries_across_levels(rules, building, def, &old_working, &new_working)?;
    let month_days = u64::from(ck_sim::days_in_month(date.year, date.month).map_err(|_| fail())?);
    let when = ck_sim::GameTime::from_date(date).map_err(|_| fail())?;
    // The jobs left are ranked by what each makes, a boiler's on the fuel spare today (CK-809).
    let spare =
        crate::fuel::after_homes::weighed(rules, &staged, building_index, date.year, prices)?;
    crate::fuel::after_homes::set_weighed(&mut staged.buildings[building_index], spare);
    let mut emptied = None;
    if staged
        .pops
        .iter()
        .any(|pop| !pop.disease_state.diseases.is_empty())
    {
        emptied = settle_sex_jobs(
            rules,
            prices,
            &mut staged.pops,
            &mut staged.buildings,
            &mut staged.trade,
            def,
            building_index,
            &staged.id,
            when,
            seed,
            date.month,
            quality,
            None,
            &staged.waters,
        )?;
    } else {
        trim_and_rank_jobs_for_days(
            rules,
            prices,
            &mut staged.pops,
            &mut staged.buildings,
            def,
            building_index,
            date.month,
            month_days,
            quality,
            None,
            &staged.waters,
        )?;
    }
    crate::fuel::after_homes::set_weighed(&mut staged.buildings[building_index], None);
    let day = Day {
        year: date.year,
        month: date.month,
        quality: Some(quality),
    };
    fill_emptied(rules, &mut staged, building_index, prices, &day, emptied)?;
    let building = &mut staged.buildings[building_index];
    let (_, gone, founders, dead) =
        switching_heads_for(rules, building, def, &building.method_levels, false, None)?;
    let mut output = vec![0_u64; rules.goods.len()];
    if building.herds.len() == rules.herd_species.len() {
        for species_index in 0..rules.herd_species.len() {
            let leaving = gone[species_index]
                .checked_add(dead[species_index])
                .ok_or_else(fail)?;
            let mut animals =
                crate::herd_condition::take_heads(building, rules, species_index, leaving)?;
            let cut = animals.split(gone[species_index])?;
            for (good, units) in crate::herd_condition::carcasses(rules, species_index, &cut)? {
                output[good] = output[good].checked_add(units).ok_or_else(fail)?;
            }
            crate::herd_condition::put_heads(
                building,
                rules,
                species_index,
                crate::herd_condition::HerdTransfer::healthy(founders[species_index], 0),
            )?;
            staged_ledger.herd_deaths[species_index] = staged_ledger.herd_deaths[species_index]
                .checked_add(dead[species_index])
                .ok_or_else(fail)?;
            staged_ledger.herd_slaughter[species_index] = staged_ledger.herd_slaughter
                [species_index]
                .checked_add(gone[species_index])
                .ok_or_else(fail)?;
            staged_ledger.herd_arrivals[species_index] = staged_ledger.herd_arrivals[species_index]
                .checked_add(founders[species_index])
                .ok_or_else(fail)?;
            staged_book
                .reconcile_herd_locks(
                    &staged.id,
                    u32::try_from(building_index).map_err(|_| fail())?,
                    u32::try_from(species_index).map_err(|_| fail())?,
                    building.herds[species_index],
                )
                .map_err(|_| fail())?;
        }
    }
    let alms = crate::food_plan::alms::alms_day_of(rules, &staged)?;
    for (good, &units) in output.iter().enumerate() {
        if units == 0 {
            continue;
        }
        add_counter_units(
            &mut staged.counters.current.produced,
            rules.goods.len(),
            good,
            units,
            "counters.produced",
        )?;
        staged_ledger.produced[good] = staged_ledger.produced[good]
            .checked_add(units)
            .ok_or_else(fail)?;
        settle_overflow(
            rules,
            &alms,
            &ck_economy_production::internal::stores::LiveCaps,
            &mut staged.pops,
            &mut staged.buildings,
            building_index,
            good,
            &[(None, units)],
            &mut staged.counters,
            &mut staged_ledger,
        )?;
    }
    if let Some(target) = staged.buildings[building_index]
        .condition
        .repair_intent
        .as_ref()
        .map(|intent| intent.target)
    {
        let materials = crate::building_condition::remaining_repair_materials(
            rules,
            &staged.buildings[building_index],
            target,
        )?;
        staged.buildings[building_index]
            .condition
            .repair_intent
            .as_mut()
            .ok_or_else(fail)?
            .remaining_materials = materials;
    }
    *place = staged;
    *book = staged_book;
    *ledger = staged_ledger;
    Ok(())
}

/// Release returned workers from a ruins-only building using the collapse path.
///
/// # Errors
/// Rejects invalid workers, building definitions or calendar inputs.
pub fn release_ruin_employment(
    rules: &Rules,
    place: &mut PlaceState,
    building_index: usize,
    date: Date,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    seed: u64,
) -> Result<(), DataError> {
    let fail = || missing_data("building.ruin".into(), "invalid ruin workers");
    let building = place.buildings.get(building_index).ok_or_else(fail)?;
    let definition = definition(rules, building)?;
    if crate::building_condition::standing_units(definition, building).map_err(|_| fail())? != 0 {
        return Err(fail());
    }
    let month_days = u64::from(ck_sim::days_in_month(date.year, date.month).map_err(|_| fail())?);
    let when = ck_sim::GameTime::from_date(date).map_err(|_| fail())?;
    if place
        .pops
        .iter()
        .any(|pop| !pop.disease_state.diseases.is_empty())
    {
        // A building of ruins alone has no job left to fill.
        settle_sex_jobs(
            rules,
            prices,
            &mut place.pops,
            &mut place.buildings,
            &mut place.trade,
            definition,
            building_index,
            &place.id,
            when,
            seed,
            date.month,
            quality,
            None,
            &place.waters,
        )?;
    } else {
        trim_and_rank_jobs_for_days(
            rules,
            prices,
            &mut place.pops,
            &mut place.buildings,
            definition,
            building_index,
            date.month,
            month_days,
            quality,
            None,
            &place.waters,
        )?;
    }
    Ok(())
}

/// Apply one month's upkeep outcome and settle a collapse, if due, together.
/// Reaching zero this month does not collapse until a later unmet month.
///
/// # Errors
/// Rejects invalid upkeep shares or an inconsistent collapse transition.
#[expect(
    clippy::too_many_arguments,
    reason = "The monthly condition transition shares collapse inputs."
)]
pub fn settle_structural_upkeep(
    rules: &Rules,
    place: &mut PlaceState,
    building_index: usize,
    date: Date,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    ledger: &mut crate::PlaceProductionLedger,
    seed: u64,
    book: &mut crate::contracts::ContractBook,
    unmet: &ExactRatio,
    iron: &ExactRatio,
    makeshift: &ExactRatio,
) -> Result<bool, DataError> {
    let fail = || {
        missing_data(
            "building.upkeep".into(),
            "invalid structural upkeep outcome",
        )
    };
    let mut next_condition = place
        .buildings
        .get(building_index)
        .ok_or_else(fail)?
        .condition
        .clone();
    let due = crate::building_condition::apply_month(&mut next_condition, unmet, iron, makeshift)
        .map_err(|_| fail())?;
    if !due {
        if let Some(target) = next_condition
            .repair_intent
            .as_ref()
            .map(|intent| intent.target)
        {
            let mut building = place.buildings[building_index].clone();
            building.condition = next_condition;
            let materials =
                crate::building_condition::remaining_repair_materials(rules, &building, target)?;
            building
                .condition
                .repair_intent
                .as_mut()
                .ok_or_else(fail)?
                .remaining_materials = materials;
            next_condition = building.condition;
        }
        place.buildings[building_index].condition = next_condition;
        return Ok(false);
    }
    let mut staged = place.clone();
    staged.buildings[building_index].condition = next_condition;
    settle_collapse(
        rules,
        &mut staged,
        building_index,
        date,
        prices,
        quality,
        ledger,
        seed,
        book,
    )?;
    *place = staged;
    Ok(true)
}

/// Settle a place's already-computed upkeep outcomes in building order.
/// A `None` entry denotes a row without standing capacity. The place, ledger
/// and estate book are committed together only after every outcome succeeds.
///
/// # Errors
/// Rejects a mismatched outcome vector or any invalid transition atomically.
#[expect(
    clippy::too_many_arguments,
    reason = "Each place uses the collapse inputs."
)]
pub fn settle_place_structural_upkeep(
    rules: &Rules,
    place: &mut PlaceState,
    date: Date,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    ledger: &mut crate::PlaceProductionLedger,
    seed: u64,
    book: &mut crate::contracts::ContractBook,
    outcomes: &[Option<StructuralUpkeepOutcome>],
) -> Result<Vec<bool>, DataError> {
    if outcomes.len() != place.buildings.len() {
        return Err(missing_data("building.upkeep".into(), "outcome dimensions"));
    }
    let mut staged_place = place.clone();
    let mut staged_ledger = ledger.clone();
    let mut staged_book = book.clone();
    let mut collapsed = Vec::with_capacity(outcomes.len());
    for (index, outcome) in outcomes.iter().enumerate() {
        let building = &staged_place.buildings[index];
        let definition = rules
            .buildings
            .iter()
            .find(|definition| definition.id == building.kind)
            .ok_or_else(|| missing_data("building.upkeep".into(), "unknown building"))?;
        let units = crate::building_condition::standing_units(definition, building)
            .map_err(|problem| missing_data("building.upkeep".into(), problem))?;
        if (units == 0) != outcome.is_none() {
            return Err(missing_data(
                "building.upkeep".into(),
                "missing or unexpected outcome",
            ));
        }
        collapsed.push(if let Some(outcome) = outcome {
            settle_structural_upkeep(
                rules,
                &mut staged_place,
                index,
                date,
                prices,
                quality,
                &mut staged_ledger,
                seed,
                &mut staged_book,
                &outcome.unmet,
                &outcome.iron,
                &outcome.makeshift,
            )?
        } else {
            false
        });
    }
    *place = staged_place;
    *ledger = staged_ledger;
    *book = staged_book;
    Ok(collapsed)
}

/// Whether a method stands on fields, forest or bog.
#[must_use]
pub fn is_land(method: &Method) -> bool {
    ["usable_land", "forest", "bog"].contains(&method.resource.as_str())
}

/// The heads that the given levels keep, and what becomes of the others.
///
/// # Errors
/// Returns an error if the herd or the levels do not fit the building.
pub fn switching_heads_for(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    levels: &[u32],
    creates_land: bool,
    created_herding: Option<(&str, u64)>,
) -> Result<HerdSwitch, DataError> {
    if !building.herds.is_empty()
        || def
            .methods
            .iter()
            .any(|method| method.herding.is_some() || !method.recipes.is_empty())
    {
        let rooms = crate::herd_rooms(rules, building)?;
        let mut next = Vec::new();
        let mut gone = Vec::new();
        let mut founders = Vec::new();
        let mut dead = Vec::new();
        for (index, species) in rules.herd_species.iter().enumerate() {
            let current = building.herds.get(index).copied().unwrap_or(0);
            let room = rooms[index].unwrap_or(0);
            let lost = if room == 0 {
                0
            } else {
                current.saturating_sub(room.saturating_mul(2))
            };
            let created = if current == 0 {
                created_herding
                    .filter(|(name, _)| *name == species.animal)
                    .map_or(0, |(_, count)| count.saturating_mul(2))
            } else {
                0
            };
            let created = if room == 0 {
                created
            } else {
                created.min(room.saturating_mul(2))
            };
            next.push(current - lost + created);
            gone.push(0);
            founders.push(created);
            dead.push(lost);
        }
        return Ok((next, gone, founders, dead));
    }
    let keeping = def
        .methods
        .iter()
        .zip(levels)
        .filter(|(method, _)| is_land(method))
        .fold(0_u64, |sum, (_, levels)| {
            sum.saturating_add(u64::from(*levels))
        });
    let pools = level_job_pools(def, levels)?;
    let herder = pools.iter().find(|pool| pool.job.id == "herder");
    let has_butcher = pools.iter().any(|pool| pool.job.id == "butcher");
    let herders = herder.map_or(0, |pool| {
        building
            .employment
            .iter()
            .fold(0_u64, |sum, entry| {
                sum.saturating_add(entry.jobs.get("herder").copied().unwrap_or(0))
            })
            .min(pool.places)
    });
    let mut next = Vec::new();
    let mut gone = Vec::new();
    let mut founders = Vec::new();
    let mut dead = Vec::new();
    for (i, species) in rules.herd_species.iter().enumerate() {
        let current = building.herds.get(i).copied().unwrap_or(0);
        let land = keeping.saturating_mul(def.herds.get(&species.animal).map_or(0, |c| c.maximum));
        let soft = if herder.is_some() {
            land.min(herders.saturating_mul(species.head_per_herder))
        } else {
            land
        };
        let deaths = current.saturating_sub(land.saturating_mul(2));
        let survivors = current - deaths;
        let slaughter = if has_butcher {
            0
        } else {
            survivors.saturating_sub(soft)
        };
        let founder = if current == 0 && creates_land {
            keeping.saturating_mul(2).min(soft)
        } else {
            0
        };
        next.push(survivors - slaughter + founder);
        gone.push(slaughter);
        founders.push(founder);
        dead.push(deaths);
    }
    Ok((next, gone, founders, dead))
}

/// Check the unfinished work of a building against its levels before and after a change.
///
/// # Errors
/// Returns an error if unfinished work does not fit the levels.
pub fn validate_carries_across_levels(
    rules: &Rules,
    building: &mut BuildingState,
    definition: &BuildingType,
    old_levels: &[u32],
    levels: &[u32],
) -> Result<(), DataError> {
    // Fixed ticks do not depend on the number of active places (CK-519 §5.1).
    level_job_pools(definition, old_levels)?;
    level_job_pools(definition, levels)?;
    if building.production_carries.len() > definition.methods.len()
        || building
            .production_carries
            .iter()
            .any(|row| row.len() > rules.goods.len())
    {
        return Err(missing_data(
            "production.carries".into(),
            "dimensions do not match",
        ));
    }
    Ok(())
}
