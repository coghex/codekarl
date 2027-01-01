//! Production payday.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, Date, EconomyState, LandCounts,
    MATURE_PAYDAYS, Method, PendingOverflow, PlaceProductionLedger, ProductionLedger, Rules,
    WAGE_HISTORY_MONTHS, add_counter_units, building_job_pools, church_light, contracts,
    daily_recipe, daily_sequence, days_in_month, food_credit, herd, herd_maximums, herd_rooms,
    herding_care, liquidate_insolvent_with_locks, manager_factor, missing_data, ore_claims,
    pay_committed_wages_with_locks, payday_plan, place_hour, pool_staffing, prepare_place_counters,
    resolve_owner_shares, roll_counter_month, roll_counter_month_preserving_demography,
    settle_overflow_credited, storage_keeper_claims_with_days, switching, to_order, total_herds,
    total_stored_goods, trade, upkeep, water, workers_part::settle_unpaid_draws,
};

/// The land counts of each place by id, and the place's prices as the day began, in place order: what the month's switching looks
/// at (the look's own inputs; none of it is saved).
type SwitchInputs<'a> = (&'a BTreeMap<String, LandCounts>, &'a [Vec<u64>]);

/// Run only the closing payday and monthly herd/clip steps for daily production.
///
/// # Errors
/// Returns an error for malformed saved state or overflowing balances.
pub fn run_closing_payday(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
) -> Result<ProductionLedger, DataError> {
    let ledger = monthly_production(rules, state, date, &BTreeMap::new(), None, 0)?;
    daily_sequence::forget_resumes(&mut state.places);
    Ok(ledger)
}

/// The goods a method's annual output makes that supply the `tools` class (CK-454, CK-498), in the rules' good order: its levels meet
/// their tools need from that nominal output first, counted once in forecasts, drawing the goods one after another in this order.
/// By-products do not count, and neither does a water method's catch, which is not debited from a nominal output.
pub(super) fn tools_goods(rules: &Rules, method: &Method) -> Vec<usize> {
    rules
        .goods
        .iter()
        .enumerate()
        .filter(|(_, good)| {
            method.annual_output.contains_key(&good.id)
                && good.category_supplied("tools", 1) > 0
                && water::spread(&method.id).is_none()
        })
        .map(|(index, _)| index)
        .collect()
}

#[expect(
    clippy::too_many_lines,
    reason = "The monthly production and herd updates stay together inside the daily rollback boundary."
)]
pub(super) fn monthly_production(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality_by_place: &BTreeMap<String, crate::FarmlandQuality>,
    switch_inputs: Option<SwitchInputs<'_>>,
    seed: u64,
) -> Result<ProductionLedger, DataError> {
    if date.day != 1 {
        return Ok(ProductionLedger::new(
            rules.goods.len(),
            rules.herd_species.len(),
        ));
    }
    if !(1..=12).contains(&date.month) {
        return Err(missing_data(
            "calendar.month".to_owned(),
            "month is outside 1..=12",
        ));
    }
    rules.validate("economy rules")?;
    let mut next = state.clone();
    place_hour::prepare_counters(&mut next, date);
    let mut ledger = ProductionLedger::new(rules.goods.len(), rules.herd_species.len());
    let water_seed = next.waters.seed;
    let opening_prices = next
        .places
        .iter()
        .enumerate()
        .map(|(index, place)| {
            switch_inputs
                .and_then(|(_, prices)| prices.get(index))
                .unwrap_or(&place.prices_milli)
                .clone()
        })
        .collect::<Vec<_>>();
    let mut keeper_claims = Vec::new();
    let mut staged_place_ledgers = Vec::with_capacity(next.places.len());
    let mut ore_holders = if let Some((lands, _)) = switch_inputs {
        ore_claims::standing_holders(&next.places, lands).ok_or_else(|| {
            missing_data("switch.ore_claim".into(), "duplicate standing ore holder")
        })?
    } else {
        ore_claims::OreHolders::default()
    };
    let recipe_rates_by_kind: BTreeMap<_, _> = rules
        .buildings
        .iter()
        .map(|definition| {
            (
                definition.id.clone(),
                food_credit::building_recipe_rates(rules, definition),
            )
        })
        .collect();
    let mut recipe_rates_seen = std::collections::BTreeSet::new();
    for (place_index, place) in next.places.iter_mut().enumerate() {
        place.supply_year = date.year;
        let mut locks = contracts::PlaceEstateLocks::before_parts(place, &next.contracts)
            .ok_or_else(|| missing_data("production.estate".into(), "invalid estate locks"))?;
        let waters = &mut place.waters;
        if waters.oily_share_pm > 1000
            || waters.rough_pm.len() != 12
            || waters.rough_pm.iter().any(|chance| *chance > 900)
            || !(50..=2000).contains(&waters.abundance_pm)
        {
            return Err(missing_data(
                format!("places.{}.waters", place.id),
                "invalid water conditions",
            ));
        }
        let year_key = date.year.to_string();
        let month_key = date.month.to_string();
        waters.abundance_pm = water::abundance(
            water_seed,
            &["abundance", &place.id, &year_key, &month_key],
            waters.abundance_pm,
        );
        prepare_place_counters(&mut place.counters, rules.goods.len())?;
        if place.pops.is_empty() {
            roll_counter_month(&mut place.counters, Some(&place.prices_milli))?;
        } else {
            roll_counter_month_preserving_demography(
                &mut place.counters,
                Some(&place.prices_milli),
            )?;
        }
        for pop in &mut place.pops {
            roll_counter_month_preserving_demography(&mut pop.counters, None)?;
            pop.consumption.food_history.advance_month();
            pop.consumption.food_out_history.advance_month();
        }
        let mut place_ledger =
            PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
        place_ledger.stock_before = total_stored_goods(rules, place)?;
        place_ledger.herds_before = total_herds(place, rules.herd_species.len())?;
        let mut pending_overflow = PendingOverflow::new();
        // The days each building's workers were away on jobs since its last payday, which this payday counts and clears (r5 3.6), and
        // the days of the month just ended, which a day away is a share of.
        let mut away_by_building: Vec<Vec<u64>> = (0..place.buildings.len())
            .map(|building| trade::take_days_away(place, building))
            .collect();
        let (previous_year, previous_month) = if date.month == 1 {
            (date.year.saturating_sub(1), 12)
        } else {
            (date.year, date.month - 1)
        };
        let month_days = u64::from(days_in_month(previous_year, previous_month).unwrap_or(31));
        let mut owner_shares = Vec::with_capacity(place.buildings.len());
        for index in 0..place.buildings.len() {
            owner_shares.push(resolve_owner_shares(place, index)?);
        }
        let worked_days = place.trade.worked_days_millionths.clone();
        for (index, building) in place.buildings.iter().enumerate() {
            if building.storage.is_none() {
                continue;
            }
            let claims = storage_keeper_claims_with_days(
                rules,
                building,
                &owner_shares[index],
                &away_by_building[index],
                month_days,
                Some((index, &worked_days)),
            )?;
            for (owner, recipients) in claims.iter().enumerate() {
                for (keeper, &amount) in recipients.iter().enumerate() {
                    if amount > 0 {
                        keeper_claims.push((place.pops[owner].id, place.pops[keeper].id, amount));
                    }
                }
            }
        }
        let opening_prices = switch_inputs
            .and_then(|(_, prices)| prices.get(place_index))
            .unwrap_or(&place.prices_milli)
            .clone();
        let lamps = church_light::lamps(rules, place)?;
        for (building_index, building) in place.buildings.iter_mut().enumerate() {
            // Before the early exits below: a building abandoned or closed during the month still reports what it made.
            building.last_made.clear();
            let month_made = std::mem::take(&mut building.current_made);
            if !month_made.is_empty() && month_made.len() != rules.goods.len() {
                return Err(missing_data(
                    format!(
                        "places.{}.buildings.{}.current_made",
                        place.id, building.kind
                    ),
                    "saved current month output does not match goods",
                ));
            }
            if month_made.iter().any(|&units| units != 0) {
                building.last_made = month_made;
            }
            let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind)
            else {
                return Err(missing_data(
                    format!("buildings.{}", building.kind),
                    "definition is missing",
                ));
            };
            if building.wage_history.len() != WAGE_HISTORY_MONTHS
                || building.paid_history.len() != WAGE_HISTORY_MONTHS
                || building.paid_years.len() != WAGE_HISTORY_MONTHS
            {
                return Err(missing_data(
                    format!(
                        "places.{}.buildings.{}.wage_history",
                        place.id, building.kind
                    ),
                    "saved wage history must have exactly 12 calendar months",
                ));
            }
            let uses_herding_methods = !building.herds.is_empty()
                || definition
                    .methods
                    .iter()
                    .any(|method| method.herding.is_some() || !method.recipes.is_empty());
            if definition.methods.is_empty() || (building.abandoned && !uses_herding_methods) {
                continue;
            }
            let has_positions = building.levels != 0;
            if definition.methods.len() != building.method_levels.len()
                || (has_positions
                    && (building.production_carries.len() != definition.methods.len()
                        || building.method_suitability.len() != definition.methods.len()))
                || building.stock.len() != rules.goods.len()
            {
                return Err(missing_data(
                    format!("places.{}.buildings.{}", place.id, building.kind),
                    "saved method or good dimensions do not match rules",
                ));
            }
            let positions = u64::from(building.levels);
            // A worker away for some days counts as that much less of a worker (r5 3.6): with days away the building's staffing is
            // worked in days of the month, every worker counting a full month less what each pop's hands were away. With none the
            // arithmetic below is the whole-worker arithmetic, unchanged.
            let away = std::mem::take(&mut away_by_building[building_index]);
            let away_total = away
                .iter()
                .fold(0_u64, |sum, days| sum.saturating_add(*days));
            let day_scale = if away_total == 0 { 1 } else { month_days };
            let manager_efficiency = manager_factor(definition, building, &away, day_scale)?;
            let job_pools = building_job_pools(definition, building)?;
            let job_staffed = pool_staffing(&job_pools, &building.employment, &away, day_scale)?;
            // A payday counts itself first: each level's count for the day is its completed paydays and one more, at most
            // thirteen, and after the day that is the number it has completed.
            let _level_groups = payday_groups(&place.id, building, definition)?;
            for record in building
                .level_records
                .iter_mut()
                .filter(|record| !record.paused)
            {
                record.paydays = (record.paydays + 1).min(MATURE_PAYDAYS);
            }
            if positions == 0 && !uses_herding_methods {
                let kept = payday_plan::month_of_inputs(
                    rules,
                    building,
                    building_index,
                    &locks,
                    date.year,
                    &place.prices_milli,
                    lamps.get(&building_index).copied(),
                )?;
                pending_overflow.extend(pay_committed_wages_with_locks(
                    rules,
                    &place.prices_milli,
                    &mut place.pops,
                    building,
                    definition,
                    building_index,
                    &vec![0; rules.goods.len()],
                    &away,
                    month_days,
                    &owner_shares[building_index],
                    &locks,
                    &kept,
                    None,
                    None,
                    Some(&worked_days),
                    &mut place_ledger.payday_wages,
                )?);
                continue;
            }
            if building.stock.len() != rules.goods.len() {
                return Err(missing_data(
                    format!("places.{}.buildings.{}", place.id, building.kind),
                    "saved payday dimensions do not match goods",
                ));
            }
            if !building.herds.is_empty() {
                let species_count = rules.herd_species.len();
                let product_count: usize = rules
                    .herd_species
                    .iter()
                    .map(|species| species.products.len())
                    .sum();
                if building.herds.len() != species_count
                    || building.herd_birth_carries.len() != species_count
                    || building.herd_death_carries.len() != species_count
                    || building.herd_product_carries.len() != product_count
                    || building.herd_grazing_sums.len() != species_count
                {
                    return Err(missing_data(
                        format!("places.{}.buildings.{}.herds", place.id, building.kind),
                        "herd and carry dimensions do not match species",
                    ));
                }
                let birth_season = rules.seasons.get("herd_births").ok_or_else(|| {
                    missing_data("seasons.herd_births".to_owned(), "season table is missing")
                })?;
                let mut order = (0..rules.herd_species.len()).collect::<Vec<_>>();
                order.sort_by_key(|index| rules.herd_species[*index].emergency_order);
                let rooms = herd_rooms(rules, building)?;
                let soft_limits = herd_maximums(rules, building)?;
                for species in order {
                    let species_rules = &rules.herd_species[species];
                    let herd = building.herds[species];
                    if rooms[species].is_some() {
                        let standing = building
                            .level_records
                            .iter()
                            .filter(|record| {
                                definition.methods.get(record.method as usize).is_some_and(
                                    |method| {
                                        method.herding.as_deref()
                                            == Some(species_rules.animal.as_str())
                                    },
                                )
                            })
                            .count() as u64;
                        let grazing = if standing == 0 {
                            0
                        } else {
                            building.herd_grazing_sums[species] / standing
                        };
                        let care = herding_care(
                            definition,
                            building,
                            &job_pools,
                            &job_staffed,
                            &species_rules.animal,
                            day_scale,
                            manager_efficiency,
                        )?;
                        let settled = herd::step(&herd::Step {
                            heads: herd,
                            room: rooms[species].unwrap_or(0),
                            soft_limit: soft_limits[species].unwrap_or(0),
                            births_pm_year: species_rules.births_pm_year,
                            deaths_pm_year: species_rules.deaths_pm_year,
                            grazing_pm: grazing,
                            birth_season_pm: u64::from(
                                birth_season[usize::from(previous_month - 1)],
                            ),
                            care: &care,
                            condition_pm: crate::herd_condition::share_pm(
                                building.recipe_state.conditions.points(species),
                                crate::herd_condition::Give::Births,
                            ),
                            birth_carry: building.herd_birth_carries[species],
                            death_carry: building.herd_death_carries[species],
                        })?;
                        place_ledger.herd_births[species] = place_ledger.herd_births[species]
                            .checked_add(settled.births)
                            .ok_or_else(|| {
                                missing_data("ledger.herds".into(), "birth total overflow")
                            })?;
                        place_ledger.herd_deaths[species] = place_ledger.herd_deaths[species]
                            .checked_add(settled.deaths)
                            .ok_or_else(|| {
                                missing_data("ledger.herds".into(), "death total overflow")
                            })?;
                        if !species_rules.shearing_months.is_empty() {
                            let prior = building
                                .recipe_state
                                .fleece
                                .get(&species_rules.animal)
                                .copied()
                                .unwrap_or(0);
                            let total = herd::grow_fleece(
                                prior,
                                herd,
                                &settled,
                                rooms[species].unwrap_or(0),
                                grazing,
                                &care,
                            )?;
                            building
                                .recipe_state
                                .fleece
                                .insert(species_rules.animal.clone(), total);
                        }
                        building.herds[species] = settled.heads;
                        crate::herd_condition::retire(
                            &mut building.recipe_state.conditions,
                            species,
                            herd + settled.births,
                            settled.deaths,
                            settled.heads,
                        );
                        let species_id = u32::try_from(species).map_err(|_| {
                            missing_data("production.estate".into(), "herd index overflow")
                        })?;
                        let building_id = u32::try_from(building_index).map_err(|_| {
                            missing_data("production.estate".into(), "building index overflow")
                        })?;
                        let reserved_heads = next
                            .contracts
                            .reconcile_herd_step(&place.id, building_id, species_id, herd, &settled)
                            .map_err(|problem| missing_data("production.estate".into(), problem))?;
                        locks.set_herd_total(building_index, species_id, reserved_heads);
                        building.herd_birth_carries[species] = settled.birth_carry;
                        building.herd_death_carries[species] = settled.death_carry;
                    }
                }
            }
            // The tools of the month's noons decide the clip (CK-778).
            let monthly_output = daily_recipe::shear_close_with_exact_tools(
                rules,
                definition,
                building,
                &opening_prices,
                previous_month,
            )?;
            let recipe_output = monthly_output.clone();
            for (good_index, output_units) in monthly_output.iter().copied().enumerate() {
                if output_units > 0 {
                    add_counter_units(
                        &mut building.last_made,
                        rules.goods.len(),
                        good_index,
                        output_units,
                        "building.last_made",
                    )?;
                }
                add_counter_units(
                    &mut place.counters.current.produced,
                    rules.goods.len(),
                    good_index,
                    output_units,
                    "counters.produced",
                )?;
                place_ledger.produced[good_index] = place_ledger.produced[good_index]
                    .checked_add(output_units)
                    .ok_or_else(|| {
                        missing_data("ledger.production".to_owned(), "production total overflow")
                    })?;
            }
            if recipe_output.iter().any(|units| *units > 0) {
                recipe_rates_by_kind[&building.kind]
                    .as_ref()
                    .map_err(Clone::clone)?;
                recipe_rates_seen.insert(building.kind.clone());
            }
            let recipe_rates = if recipe_rates_seen.contains(&building.kind) {
                Some(
                    recipe_rates_by_kind[&building.kind]
                        .as_ref()
                        .map_err(Clone::clone)?
                        .as_slice(),
                )
            } else {
                None
            };
            let kept = payday_plan::month_of_inputs(
                rules,
                building,
                building_index,
                &locks,
                date.year,
                &place.prices_milli,
                lamps.get(&building_index).copied(),
            )?;
            let overflow = pay_committed_wages_with_locks(
                rules,
                &place.prices_milli,
                &mut place.pops,
                building,
                definition,
                building_index,
                &monthly_output,
                &away,
                month_days,
                &owner_shares[building_index],
                &locks,
                &kept,
                Some(&recipe_output),
                recipe_rates,
                Some(&worked_days),
                &mut place_ledger.payday_wages,
            )?;
            pending_overflow.extend(overflow);
        }
        let alms = crate::food_plan::AlmsDay::of(rules, place)?;
        for (building_index, good_index, contributions) in pending_overflow {
            settle_overflow_credited(
                rules,
                &alms,
                &mut place.pops,
                &mut place.buildings,
                building_index,
                good_index,
                &contributions,
                &mut place.counters,
                &mut place_ledger,
                true,
            )?;
        }
        // Once the closing payday and clip routing finish, every remaining unit is old stock.
        for building in &mut place.buildings {
            settle_unpaid_draws(building);
            building.monthly_make.clear();
            building.labour_days.clear();
            to_order::close_month(rules, building)?;
            building.recipe_state.monthly_outputs.clear();
            building.recipe_state.monthly_containers.clear();
            for level in &mut building.level_records {
                level.shear_month = upkeep::ShearMonth::default();
                level.unpaid_month.clear();
            }
        }
        for hold in next
            .contracts
            .estates
            .values_mut()
            .filter(|hold| hold.place == place.id)
        {
            hold.building_made.clear();
        }
        staged_place_ledgers.push(place_ledger);
    }
    let losses_before = next
        .places
        .iter()
        .map(|place| place.counters.current.lost.clone())
        .collect::<Vec<_>>();
    if !next.contracts.keeper_debts.is_empty() {
        let flows = contracts::pay_keeper_debts_traced(rules, &mut next, date, &opening_prices)
            .map_err(|error| missing_data("wages.debt".into(), error))?;
        for (entry, (paid, routed)) in staged_place_ledgers.iter_mut().zip(flows) {
            for good in 0..rules.goods.len() {
                entry.payday_keeper_paid[good] = entry.payday_keeper_paid[good]
                    .checked_add(paid[good])
                    .ok_or_else(|| {
                        missing_data("ledger.wages".into(), "keeper payment overflow")
                    })?;
                entry.payday_keeper_routed[good] = entry.payday_keeper_routed[good]
                    .checked_add(routed[good])
                    .ok_or_else(|| {
                        missing_data("ledger.wages".into(), "keeper receipt overflow")
                    })?;
            }
        }
    }
    if !keeper_claims.is_empty() {
        let flows = contracts::pay_keeper_wages_traced(
            rules,
            &mut next,
            date,
            &keeper_claims,
            &opening_prices,
        )
        .map_err(|error| missing_data("wages.keeper".into(), error))?;
        for (entry, (paid, routed)) in staged_place_ledgers.iter_mut().zip(flows) {
            for good in 0..rules.goods.len() {
                entry.payday_keeper_paid[good] = entry.payday_keeper_paid[good]
                    .checked_add(paid[good])
                    .ok_or_else(|| {
                        missing_data("ledger.wages".into(), "keeper payment overflow")
                    })?;
                entry.payday_keeper_routed[good] = entry.payday_keeper_routed[good]
                    .checked_add(routed[good])
                    .ok_or_else(|| {
                        missing_data("ledger.wages".into(), "keeper receipt overflow")
                    })?;
            }
        }
    }
    for (place_index, (place, mut place_ledger)) in
        next.places.iter_mut().zip(staged_place_ledgers).enumerate()
    {
        for (good, (&before, &after)) in losses_before[place_index]
            .iter()
            .zip(&place.counters.current.lost)
            .enumerate()
        {
            let lost = after
                .checked_sub(before)
                .ok_or_else(|| missing_data("wages.loss".into(), "loss counter went backwards"))?;
            place_ledger.lost[good] = place_ledger.lost[good]
                .checked_add(lost)
                .ok_or_else(|| missing_data("wages.loss".into(), "loss overflow"))?;
        }
        let locks = contracts::PlaceEstateLocks::snapshot(place, &next.contracts)
            .ok_or_else(|| missing_data("production.estate".into(), "invalid estate locks"))?;
        crate::food_plan::tell(rules, place, &locks);
        let scale = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
        let quality_pm = quality_by_place.get(&place.id).unwrap_or(&scale);
        for building_index in 0..place.buildings.len() {
            liquidate_insolvent_with_locks(
                rules,
                place,
                building_index,
                quality_pm,
                &mut place_ledger,
                date,
                &locks,
            )?;
        }
        crate::boat_wear::settle(rules, place, &locks, &mut place_ledger.boat_wear)?;
        let land = switch_inputs.and_then(|(lands, _)| lands.get(&place.id));
        let coming_days = u64::from(
            days_in_month(date.year, date.month)
                .map_err(|error| missing_data("wages.month".into(), &error.to_string()))?,
        );
        let forecasts = switching::commit_wage_offers_for_days(
            rules,
            place,
            land,
            date.month,
            coming_days,
            quality_pm,
        )?;
        switching::monthly_pause_seeded(
            rules,
            place,
            date,
            quality_pm,
            seed,
            Some(&forecasts),
            land,
        )?;
        if let Some((land_by_place, day_prices)) = switch_inputs
            && let Some(land) = land_by_place.get(&place.id)
        {
            let prices = day_prices.get(place_index).ok_or_else(|| {
                missing_data(
                    format!("places.{}.prices_milli", place.id),
                    "the day's prices do not cover every place",
                )
            })?;
            switching::run_place_switches_with_estates(
                rules,
                place,
                land,
                date,
                prices,
                &mut place_ledger,
                seed,
                Some(&mut next.contracts),
                Some(&mut ore_holders),
            )?;
        } else if switch_inputs.is_some() {
            for building in &mut place.buildings {
                building.planned_move = None;
            }
        }
        place_ledger.stock_after = total_stored_goods(rules, place)?;
        place_ledger
            .production_stock_after
            .clone_from(&place_ledger.stock_after);
        place_ledger.herds_after = total_herds(place, rules.herd_species.len())?;
        for building in &place.buildings {
            if building.fee_pending.len() != rules.goods.len() {
                return Err(missing_data(
                    format!(
                        "places.{}.buildings.{}.fee_pending",
                        place.id, building.kind
                    ),
                    "saved payday dimensions do not match goods",
                ));
            }
            for (total, unpaid) in place_ledger
                .unpaid_wages
                .iter_mut()
                .zip(&building.fee_pending)
            {
                *total = total.checked_add(*unpaid).ok_or_else(|| {
                    missing_data("ledger.unpaid_wages".to_owned(), "unpaid total overflow")
                })?;
            }
        }
        for (total, part) in ledger.produced.iter_mut().zip(&place_ledger.produced) {
            *total = total.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.production".to_owned(), "production total overflow")
            })?;
        }
        for (total, part) in ledger
            .recipe_inputs_opened
            .iter_mut()
            .zip(&place_ledger.recipe_inputs_opened)
        {
            *total = total
                .checked_add(*part)
                .ok_or_else(|| missing_data("ledger.recipe".into(), "input total overflow"))?;
        }
        for (total, part) in ledger.boat_wear.iter_mut().zip(&place_ledger.boat_wear) {
            *total = total
                .checked_add(*part)
                .ok_or_else(|| missing_data("ledger.boats".into(), "wear total overflow"))?;
        }
        for (total, part) in ledger.lost.iter_mut().zip(&place_ledger.lost) {
            *total = total
                .checked_add(*part)
                .ok_or_else(|| missing_data("ledger.loss".to_owned(), "loss total overflow"))?;
        }
        for (total, part) in ledger.herd_births.iter_mut().zip(&place_ledger.herd_births) {
            *total = total
                .checked_add(*part)
                .ok_or_else(|| missing_data("ledger.herds".to_owned(), "birth total overflow"))?;
        }
        for (total, part) in ledger.herd_deaths.iter_mut().zip(&place_ledger.herd_deaths) {
            *total = total
                .checked_add(*part)
                .ok_or_else(|| missing_data("ledger.herds".to_owned(), "death total overflow"))?;
        }
        for (totals, parts) in [
            (&mut ledger.herd_starved, &place_ledger.herd_starved),
            (&mut ledger.held_starved, &place_ledger.held_starved),
        ] {
            for (total, part) in totals.iter_mut().zip(parts) {
                *total = total.checked_add(*part).ok_or_else(|| {
                    missing_data("ledger.herds".to_owned(), "starved total overflow")
                })?;
            }
        }
        for (total, part) in ledger
            .herd_slaughter
            .iter_mut()
            .zip(&place_ledger.herd_slaughter)
        {
            *total = total.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.herds".to_owned(), "slaughter total overflow")
            })?;
        }
        for (total, part) in ledger
            .herd_arrivals
            .iter_mut()
            .zip(&place_ledger.herd_arrivals)
        {
            *total = total
                .checked_add(*part)
                .ok_or_else(|| missing_data("ledger.herds".to_owned(), "arrival total overflow"))?;
        }
        for (total, part) in ledger
            .stock_before
            .iter_mut()
            .zip(&place_ledger.stock_before)
        {
            *total = total.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.stock".to_owned(), "opening stock total overflow")
            })?;
        }
        for (total, part) in ledger.stock_after.iter_mut().zip(&place_ledger.stock_after) {
            *total = total.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.stock".to_owned(), "closing stock total overflow")
            })?;
        }
        for (total, part) in ledger
            .unpaid_wages
            .iter_mut()
            .zip(&place_ledger.unpaid_wages)
        {
            *total = total.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.unpaid_wages".to_owned(), "unpaid total overflow")
            })?;
        }
        for (total, part) in ledger
            .herds_before
            .iter_mut()
            .zip(&place_ledger.herds_before)
        {
            *total = total.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.herds".to_owned(), "opening herd total overflow")
            })?;
        }
        for (total, part) in ledger.herds_after.iter_mut().zip(&place_ledger.herds_after) {
            *total = total.checked_add(*part).ok_or_else(|| {
                missing_data("ledger.herds".to_owned(), "closing herd total overflow")
            })?;
        }
        ledger.places.push(place_ledger);
    }
    ledger
        .production_stock_after
        .clone_from(&ledger.stock_after);
    trade::give_freed_boats(rules, &mut next.places, &mut next.trade)?;
    *state = next;
    Ok(ledger)
}

/// A method's levels grouped by ground and by the day's count: the levels' completed paydays and one more, at most
/// [`MATURE_PAYDAYS`]. Each group holds its number of levels. The records must agree with the building's counts.
type PaydayGroups = Vec<BTreeMap<(Option<String>, u8), u64>>;

pub(super) fn payday_groups(
    place_id: &str,
    building: &BuildingState,
    definition: &BuildingType,
) -> Result<PaydayGroups, DataError> {
    let mut groups = vec![BTreeMap::new(); definition.methods.len()];
    let mut counts = vec![0_u32; definition.methods.len()];
    for record in &building.level_records {
        let method = usize::try_from(record.method).unwrap_or(usize::MAX);
        if method >= groups.len() || record.paydays > MATURE_PAYDAYS {
            return Err(missing_data(
                format!("places.{place_id}.buildings.{}.levels", building.kind),
                "saved level record names no method or has too many paydays",
            ));
        }
        counts[method] += 1;
        if record.paused {
            continue;
        }
        *groups[method]
            .entry((
                record.ground.clone(),
                (record.paydays + 1).min(MATURE_PAYDAYS),
            ))
            .or_insert(0_u64) += 1;
    }
    if counts != building.method_levels {
        return Err(missing_data(
            format!("places.{place_id}.buildings.{}.levels", building.kind),
            "saved level records do not add up to the method levels",
        ));
    }
    Ok(groups)
}
