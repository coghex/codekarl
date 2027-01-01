//! Level replacement, carry validation and settlement of a proposed move.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, Date, Day, LevelGroup, LevelRecord,
    PlaceState, PopState, Rules, add_counter_units, definition, derive_level_sums, fill_emptied,
    is_land, level_claim, level_job_pools, missing_data, monthly_forecast_values,
    seasonal_accounts, settle_overflow, settle_sex_jobs, switching_heads_for,
    trim_and_rank_jobs_for_days,
};

#[derive(Clone, Debug, PartialEq, Eq)]
/// A building as one move would leave it, and the herds it would hold.
pub(crate) struct AfterState {
    pub(crate) building: BuildingState,
    pub(crate) heads: Vec<u64>,
}

#[cfg(test)]
pub(super) fn validate_carries_for_levels(
    rules: &Rules,
    building: &mut BuildingState,
    definition: &BuildingType,
    levels: &[u32],
) -> Result<(), DataError> {
    let old = building.method_levels.clone();
    validate_carries_across_levels(rules, building, definition, &old, levels)
}

pub(super) struct SettlementContext<'a> {
    pub(super) trade: &'a mut crate::trade::PlaceTrade,
    pub(super) place: &'a str,
    pub(super) when: ck_sim::GameTime,
    pub(super) seed: u64,
}

/// A level as a move founds it, not yet numbered.
pub(super) fn new_level(
    rules: &Rules,
    def: &BuildingType,
    method_index: usize,
    ground: Option<String>,
    planned: Option<&crate::ore_claims::OreClaim>,
    date: (u16, u8),
) -> Result<LevelRecord, DataError> {
    let method = def
        .methods
        .get(method_index)
        .ok_or_else(|| missing_data("switch.method".into(), "unknown method"))?;
    let (ore_claim, ore_factor_pm) = level_claim(rules, method, planned);
    Ok(LevelRecord {
        ore_claim,
        ore_factor_pm,
        weight_pm: ore_factor_pm,
        boat: None,
        boat_wear: crate::boat_wear::BoatWear::default(),
        paused: false,
        number: 0,
        method: u32::try_from(method_index)
            .map_err(|_| missing_data("switch.method".into(), "method index exceeds u32"))?,
        ground,
        paydays: if method.grows { 0 } else { 13 },
        unpaid_work: seasonal_accounts(rules, def, method),
        upkeep_year: BTreeMap::new(),
        unpaid_month: BTreeMap::new(),
        shear_month: crate::upkeep::ShearMonth::default(),
        last_switch: Some(date),
        byproduct_carries: BTreeMap::new(),
        paydays_at_pause: None,
        paused_month: None,
    })
}

/// Replace a set of levels and rebuild the pooled jobs once for the complete move.
#[expect(
    clippy::too_many_arguments,
    reason = "The transition needs its source, destination, staffing and date together."
)]
pub(super) fn replace_levels(
    rules: &Rules,
    pops: &mut Vec<PopState>,
    buildings: &mut Vec<BuildingState>,
    def: &BuildingType,
    building_index: usize,
    sources: &[u32],
    groups: &[LevelGroup],
    year: u16,
    month: u8,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    settlement: Option<SettlementContext<'_>>,
    waters: &crate::PlaceWaters,
    forecast_place: Option<PlaceState>,
) -> Result<(), DataError> {
    replace_levels_owned(
        rules,
        pops,
        buildings,
        def,
        building_index,
        sources,
        groups,
        year,
        month,
        prices,
        quality,
        settlement,
        waters,
        forecast_place,
        false,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "A forecast carries the exact candidate transition inputs."
)]
pub(super) fn candidate_for_move(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    building_index: usize,
    sources: &[u32],
    groups: &[LevelGroup],
    year: u16,
    month: u8,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    when: ck_sim::GameTime,
    seed: u64,
) -> Result<BuildingState, DataError> {
    let mut snapshot = place.clone();
    let mut buildings = std::mem::take(&mut snapshot.buildings);
    buildings
        .get_mut(building_index)
        .ok_or_else(|| missing_data("look.building".into(), "unknown index"))?
        .clone_from(building);
    let mut pops = std::mem::take(&mut snapshot.pops);
    let has_freed_boats = buildings[building_index]
        .level_records
        .iter()
        .any(|record| sources.contains(&record.number) && record.boat.is_some());
    let mut trade = if has_freed_boats {
        snapshot.trade.clone()
    } else {
        std::mem::take(&mut snapshot.trade)
    };
    replace_levels_owned(
        rules,
        &mut pops,
        &mut buildings,
        def,
        building_index,
        sources,
        groups,
        year,
        month,
        prices,
        quality,
        Some(SettlementContext {
            trade: &mut trade,
            place: &place.id,
            when,
            seed,
        }),
        &place.waters,
        Some(snapshot),
        !has_freed_boats,
    )?;
    Ok(buildings.swap_remove(building_index))
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "Lends candidate pops and trade into the forecast snapshot without extra clones."
)]
fn replace_levels_owned(
    rules: &Rules,
    pops: &mut Vec<PopState>,
    buildings: &mut Vec<BuildingState>,
    def: &BuildingType,
    building_index: usize,
    sources: &[u32],
    groups: &[LevelGroup],
    year: u16,
    month: u8,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    mut settlement: Option<SettlementContext<'_>>,
    waters: &crate::PlaceWaters,
    forecast_place: Option<PlaceState>,
    lend_trade: bool,
) -> Result<(), DataError> {
    let building = &mut buildings[building_index];
    let old_working = crate::working_method_levels(building)?;
    let records = &building.level_records;
    if sources
        .iter()
        .any(|number| !records.iter().any(|record| record.number == *number))
    {
        return Err(missing_data(
            "switch.level".into(),
            "a source level has no record",
        ));
    }
    let insertion = building
        .level_records
        .iter()
        .position(|record| sources.contains(&record.number))
        .unwrap_or(building.level_records.len());
    building.records_version = building
        .records_version
        .checked_add(1)
        .ok_or_else(|| missing_data("switch.records_version".into(), "version overflow"))?;
    let mut freed = Vec::new();
    for record in &building.level_records {
        if sources.contains(&record.number)
            && let Some(boat) = record.boat
        {
            freed.push(boat);
        }
    }
    if let Some(context) = &mut settlement
        && !freed.is_empty()
    {
        let owner = crate::owner_pop_kind(building);
        context.trade.free_boats(owner, freed);
    }
    building
        .level_records
        .retain(|record| !sources.contains(&record.number));
    let mut founded = Vec::new();
    for group in groups {
        for (index, ground) in group.grounds.iter().enumerate() {
            let claim = group.ore_claims.get(index);
            founded.push(new_level(
                rules,
                def,
                group.method,
                ground.clone(),
                claim,
                (year, month),
            )?);
        }
    }
    building.level_records.splice(insertion..insertion, founded);
    for (index, record) in building.level_records.iter_mut().enumerate() {
        record.number = u32::try_from(index)
            .map_err(|_| missing_data("switch.level".into(), "level count exceeds u32"))?;
    }
    building.levels = u32::try_from(building.level_records.len())
        .map_err(|_| missing_data("switch.level".into(), "level count exceeds u32"))?;
    let mut counts = vec![0_u32; def.methods.len()];
    for record in &building.level_records {
        counts[record.method as usize] += 1;
    }
    building.method_levels = counts;
    let new_working = crate::working_method_levels(building)?;
    validate_carries_across_levels(rules, building, def, &old_working, &new_working)?;
    let mut rest = forecast_place;
    let forecast = if let Some(snapshot) = &mut rest {
        snapshot.prices_milli.clear();
        snapshot.prices_milli.extend_from_slice(prices);
        snapshot.supply_year = year;
        let days = u64::from(
            ck_sim::days_in_month(year.max(1), month)
                .map_err(|error| missing_data("employment.month".into(), &error.to_string()))?,
        );
        std::mem::swap(buildings, &mut snapshot.buildings);
        std::mem::swap(pops, &mut snapshot.pops);
        if lend_trade && let Some(context) = &mut settlement {
            std::mem::swap(context.trade, &mut snapshot.trade);
        }
        let values =
            monthly_forecast_values(rules, snapshot, building_index, def, month, days, quality);
        if lend_trade && let Some(context) = &mut settlement {
            std::mem::swap(context.trade, &mut snapshot.trade);
        }
        std::mem::swap(pops, &mut snapshot.pops);
        std::mem::swap(buildings, &mut snapshot.buildings);
        Some(values?)
    } else {
        None
    };
    let mut emptied = None;
    if let Some(context) = settlement.filter(|_| {
        pops.iter()
            .any(|pop| !pop.disease_state.diseases.is_empty())
    }) {
        emptied = settle_sex_jobs(
            rules,
            prices,
            pops,
            buildings,
            context.trade,
            def,
            building_index,
            context.place,
            context.when,
            context.seed,
            month,
            quality,
            forecast.as_deref(),
            waters,
        )?;
    } else {
        trim_and_rank_jobs_for_days(
            rules,
            prices,
            pops,
            buildings,
            def,
            building_index,
            month,
            u64::from(
                ck_sim::days_in_month(year.max(1), month)
                    .map_err(|error| missing_data("employment.month".into(), &error.to_string()))?,
            ),
            quality,
            forecast.as_deref(),
            waters,
        )?;
    }
    let building = &mut buildings[building_index];
    let (suitability, grazing) = derive_level_sums(rules, def, &building.level_records)?;
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    if let Some(snapshot) = &mut rest {
        let day = Day {
            year: year.max(1),
            month,
            quality: Some(quality),
        };
        std::mem::swap(buildings, &mut snapshot.buildings);
        std::mem::swap(pops, &mut snapshot.pops);
        let filled = fill_emptied(rules, snapshot, building_index, prices, &day, emptied);
        std::mem::swap(pops, &mut snapshot.pops);
        std::mem::swap(buildings, &mut snapshot.buildings);
        filled?;
    }
    Ok(())
}

/// Whether a move founds a level on land.
pub(super) fn founds_land(def: &BuildingType, groups: &[LevelGroup]) -> bool {
    groups
        .iter()
        .any(|group| is_land(&def.methods[group.method]))
}

/// The species and the levels of the herding that a move takes up. No feeder keeps a herd, so there is one species at most.
pub(super) fn founded_herd<'a>(
    def: &'a BuildingType,
    groups: &[LevelGroup],
) -> Option<(&'a str, u64)> {
    groups.iter().find_map(|group| {
        let species = def.methods[group.method].herding.as_deref()?;
        Some((species, group.grounds.len() as u64))
    })
}

/// Makes the move the look chose for one building, at once: the level changes method and ground and starts over, the building's
/// sums follow its records, and a herd that no longer fits is slaughtered and its yield goes to stock; where a kind has no
/// animals and the new method keeps animals, founders arrive.
#[expect(
    clippy::too_many_arguments,
    reason = "Settlement needs the chosen move and its dated price snapshot."
)]
#[expect(
    clippy::too_many_lines,
    reason = "The move settles staff, herd and fleece as one operation"
)]
pub(super) fn make_move(
    rules: &Rules,
    place: &mut PlaceState,
    building_index: usize,
    sources: &[u32],
    groups: &[LevelGroup],
    year: u16,
    month: u8,
    prices: &[u64],
    quality: &crate::FarmlandQuality,
    ledger: &mut crate::PlaceProductionLedger,
    seed: u64,
) -> Result<(), DataError> {
    let def = definition(rules, &place.buildings[building_index])?;
    let forecast_place = place.clone();
    let when = ck_sim::GameTime::from_date(Date {
        year,
        month,
        day: 1,
        hour: 12,
    })
    .map_err(|_| missing_data("switch.date".into(), "invalid settlement date"))?;
    replace_levels(
        rules,
        &mut place.pops,
        &mut place.buildings,
        def,
        building_index,
        sources,
        groups,
        year,
        month,
        prices,
        quality,
        Some(SettlementContext {
            trade: &mut place.trade,
            place: &place.id,
            when,
            seed,
        }),
        &place.waters,
        Some(forecast_place),
    )?;
    let building = &mut place.buildings[building_index];
    let (_, gone, founders, dead) = switching_heads_for(
        rules,
        building,
        def,
        &building.method_levels,
        founds_land(def, groups),
        founded_herd(def, groups),
    )?;
    let mut output = vec![0_u64; rules.goods.len()];
    if building.herds.len() == rules.herd_species.len() {
        for (species_index, species) in rules.herd_species.iter().enumerate() {
            let slaughtered = gone[species_index];
            let leaving = slaughtered
                .checked_add(dead[species_index])
                .ok_or_else(|| missing_data("herds.fleece".into(), "head count overflow"))?;
            if let Some(total) = building.recipe_state.fleece.get_mut(&species.animal) {
                *total -=
                    crate::herd::fleece_share(*total, building.herds[species_index], leaving)?;
            }
            if slaughtered > 0 {
                for item in &species.yields {
                    let Some(good_index) = rules.goods.iter().position(|good| good.id == item.good)
                    else {
                        continue;
                    };
                    let units = slaughtered.checked_mul(item.units).ok_or_else(|| {
                        missing_data(
                            format!("herds.slaughter.{}", item.good),
                            "slaughter yield overflow",
                        )
                    })?;
                    output[good_index] =
                        output[good_index].checked_add(units).ok_or_else(|| {
                            missing_data(
                                format!("herds.slaughter.{}", item.good),
                                "slaughter stock overflow",
                            )
                        })?;
                }
            }
            building.herds[species_index] =
                building.herds[species_index] - slaughtered - dead[species_index]
                    + founders[species_index];
            ledger.herd_deaths[species_index] = ledger.herd_deaths[species_index]
                .checked_add(dead[species_index])
                .ok_or_else(|| missing_data("ledger.herds".into(), "death total overflow"))?;
            ledger.herd_slaughter[species_index] = ledger.herd_slaughter[species_index]
                .checked_add(slaughtered)
                .ok_or_else(|| missing_data("ledger.herds".into(), "slaughter total overflow"))?;
            ledger.herd_arrivals[species_index] = ledger.herd_arrivals[species_index]
                .checked_add(founders[species_index])
                .ok_or_else(|| missing_data("ledger.herds".into(), "arrival total overflow"))?;
        }
    }
    if output.iter().all(|units| *units == 0) {
        return Ok(());
    }
    for (good_index, units) in output.iter().copied().enumerate() {
        add_counter_units(
            &mut place.counters.current.produced,
            rules.goods.len(),
            good_index,
            units,
            "counters.produced",
        )?;
        ledger.produced[good_index] = ledger.produced[good_index]
            .checked_add(units)
            .ok_or_else(|| missing_data("ledger.production".into(), "production total overflow"))?;
    }
    let alms = crate::food_plan::AlmsDay::of(rules, place)?;
    for (good_index, units) in output
        .into_iter()
        .enumerate()
        .filter(|(_, units)| *units > 0)
    {
        settle_overflow(
            rules,
            &alms,
            &mut place.pops,
            &mut place.buildings,
            building_index,
            good_index,
            &[(None, units)],
            &mut place.counters,
            ledger,
        )?;
    }
    Ok(())
}

pub(crate) fn validate_carries_across_levels(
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
