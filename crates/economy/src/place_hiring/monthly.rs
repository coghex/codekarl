//! Filling place jobs and the monthly hiring phase.

use super::{
    DataError, IndexedParallelIterator, IntoParallelRefIterator, IntoParallelRefMutIterator,
    ParallelIterator, PlaceState, Population, Rules, TurnInputs, fail, run_turn_inner,
};

#[derive(Clone)]
struct PlaceJob {
    building: usize,
    order: usize,
    pool: crate::JobPool,
    offer: u64,
    special: u8,
}

fn place_jobs(rules: &Rules, place: &PlaceState) -> Result<Vec<PlaceJob>, DataError> {
    let mut jobs = Vec::new();
    for (building, state) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == state.kind)
            .ok_or_else(fail)?;
        for (order, pool) in crate::building_job_pools(definition, state)?
            .into_iter()
            .enumerate()
        {
            let special = if state.kind == "storehouse" || state.storage.is_some() {
                2
            } else {
                u8::from(
                    !pool.job.pop_types.is_empty()
                        && pool.job.pop_types.iter().all(|kind| kind == "clergy"),
                )
            };
            let offer = if special == 2 {
                0
            } else if definition.methods.is_empty() {
                u64::try_from(
                    u128::from(state.posted_wage()) * u128::from(pool.job.wage_weight_pm) / 1000,
                )
                .map_err(|_| fail())?
            } else {
                state.wage_offers.get(&pool.job.id).copied().unwrap_or(0)
            };
            jobs.push(PlaceJob {
                building,
                order,
                pool,
                offer,
                special,
            });
        }
    }
    jobs.sort_by_key(|job| {
        (
            job.special,
            std::cmp::Reverse(if job.special == 0 { job.offer } else { 0 }),
            job.building,
            job.order,
        )
    });
    Ok(jobs)
}

/// A job's places that nobody holds, harvest labour not counted as holding one.
pub(super) fn open_places(
    building: &crate::BuildingState,
    pool: &crate::JobPool,
) -> Result<u64, DataError> {
    let held = building.employment.iter().try_fold(0_u64, |sum, entry| {
        let all = entry.jobs.get(&pool.job.id).copied().unwrap_or(0);
        sum.checked_add(all.checked_sub(entry.labour_total(&pool.job.id))?)
    });
    Ok(pool.places.saturating_sub(held.ok_or_else(fail)?))
}

/// Inputs for internal owner placement before job turns.
pub struct FillPlacement<'a> {
    /// Calendar year.
    pub year: u16,
    /// Calendar month.
    pub month: u8,
    /// Number of days in the calendar month.
    pub month_days: u64,
    /// Frozen prices by place order.
    pub prices: &'a [Vec<u64>],
    /// Place fertility quality.
    pub quality: &'a std::collections::BTreeMap<String, crate::FarmlandQuality>,
}

/// Inputs for the place-wide monthly hiring and movement phase, after housing and rent.
pub struct FillInputs<'a> {
    /// Named census by place and population slot.
    pub named: &'a std::collections::BTreeMap<String, Vec<Population>>,
    /// Recruitment neighbours in nearest-first order.
    pub nearby: &'a std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    /// Optional owner placement, after below-minimum quits.
    pub placement: Option<FillPlacement<'a>>,
    /// Full-day heating degree-hours by destination place.
    pub degree_hours: &'a std::collections::BTreeMap<String, u64>,
}

/// Fill all places' jobs in two ordinary passes, then the special religious and keeper turns.
/// Returns movement counts in destination place and population order.
///
/// # Errors
/// Rejects inconsistent inputs, hiring, or grouped movement without mutation.
pub fn fill_places(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    input: &FillInputs<'_>,
) -> Result<Vec<Vec<u64>>, DataError> {
    fill_places_traced(rules, economy, input).map(|(movement, _)| movement)
}

#[expect(
    clippy::too_many_lines,
    reason = "The monthly phase shares leave, job budgets and movement flows across its ordered passes."
)]
fn fill_places_traced(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    input: &FillInputs<'_>,
) -> Result<(Vec<Vec<u64>>, crate::place_movement::StagedLedger), DataError> {
    let mut next = economy.clone();
    let mut named = next
        .places
        .iter()
        .map(|place| input.named.get(&place.id).cloned().ok_or_else(fail))
        .collect::<Result<Vec<_>, _>>()?;
    if next
        .places
        .iter()
        .zip(&named)
        .any(|(place, census)| place.pops.len() != census.len())
    {
        return Err(fail());
    }
    let mut ledger =
        crate::place_movement::StagedLedger::snapshot_world_with_named(rules, &next, &named)
            .map_err(|mut error| {
                error.problem = format!("{}; hiring snapshot", error.problem);
                error
            })?;
    let placements: Vec<Result<Vec<_>, DataError>> = next
        .places
        .par_iter_mut()
        .enumerate()
        .map(|(place_index, place)| {
            let mut placed = Vec::new();
            crate::fill_monthly_hiring(rules, place)?;
            if let Some(placement) = &input.placement {
                let prices = placement.prices.get(place_index).ok_or_else(fail)?;
                let scale = crate::FarmlandQuality::uniform(rules.fertility_reference_pm);
                let quality = placement.quality.get(&place.id).unwrap_or(&scale);
                for building_index in 0..place.buildings.len() {
                    let definition = rules
                        .buildings
                        .iter()
                        .find(|item| item.id == place.buildings[building_index].kind)
                        .ok_or_else(fail)?;
                    if definition.methods.is_empty() || place.buildings[building_index].abandoned {
                        continue;
                    }
                    let mut held = vec![std::collections::BTreeMap::new(); place.pops.len()];
                    for (pop, jobs) in held.iter_mut().enumerate() {
                        for id in place.buildings[building_index].employment[pop].jobs.keys() {
                            jobs.insert(
                                id.clone(),
                                crate::trade_data::held_job_counts(place, building_index, pop, id)?,
                            );
                        }
                    }
                    // The jobs are ranked by what each makes, a boiler's on the fuel spare today (CK-809).
                    let year = place.supply_year.max(1);
                    let spare = crate::fuel::after_homes::weighed(
                        rules,
                        place,
                        building_index,
                        year,
                        prices,
                    )?;
                    crate::fuel::after_homes::set_weighed(
                        &mut place.buildings[building_index],
                        spare,
                    );
                    let moves = crate::worker_settlement::place_internal_for_days(
                        rules,
                        prices,
                        &mut place.pops,
                        &mut place.buildings,
                        definition,
                        building_index,
                        placement.month,
                        placement.month_days,
                        quality,
                        &held,
                        &place.waters,
                    )
                    .map_err(|mut error| {
                        error.problem = format!(
                            "{}; owner placement at {} building {}",
                            error.problem, place.id, building_index
                        );
                        error
                    })?;
                    crate::fuel::after_homes::set_weighed(
                        &mut place.buildings[building_index],
                        None,
                    );
                    placed.push((building_index, moves));
                }
            }
            Ok(placed)
        })
        .collect();
    for (place, placed) in placements.into_iter().enumerate() {
        for (building, moves) in placed? {
            ledger.record_internal(place, building, &moves)?;
        }
    }
    let leaves: Vec<Result<Vec<u64>, DataError>> = next
        .places
        .par_iter_mut()
        .zip(named.par_iter())
        .map(|(place, census)| {
            let mut per_pop = Vec::new();
            for (index, pop) in place.pops.iter_mut().enumerate() {
                let home = place
                    .trade
                    .anonymous_at_home(index, &pop.cells, &census[index])
                    .ok_or_else(fail)?;
                per_pop.push(crate::accrue_leave(
                    home.workers(),
                    0,
                    rules.leave_pm,
                    &mut pop.leave_carry,
                )?);
            }
            Ok(per_pop)
        })
        .collect();
    let mut leave = Vec::with_capacity(leaves.len());
    for item in leaves {
        leave.push(item?);
    }
    if input
        .placement
        .as_ref()
        .is_some_and(|placement| crate::harvest_labour::is_harvest_labour_month(placement.month))
    {
        crate::harvest_labour::hire_harvest_labour(rules, &mut next, &named)?;
    }
    for destination in 0..next.places.len() {
        super::owners_back::fill_resumed(
            rules,
            &mut next,
            &mut ledger,
            &mut named,
            &mut leave,
            destination,
        )?;
        let jobs = place_jobs(rules, &next.places[destination])?;
        let mut per_job = std::collections::BTreeMap::<(usize, String), u64>::new();
        for pass in 1..=2 {
            for row in jobs
                .iter()
                .filter(|row| row.special == 0 && (pass == 2 || row.pool.job.sex_target.is_some()))
            {
                let key = (row.building, row.pool.job.id.clone());
                if !per_job.contains_key(&key) {
                    // Harvest labour workers do not consume the job's monthly ordinary intake budget (CK-475 §4.3);
                    // live job and sex capacities still count them inside `run_turn_inner`.
                    let open =
                        open_places(&next.places[destination].buildings[row.building], &row.pool)?;
                    per_job.insert(key.clone(), crate::hiring_cap(open, rules.hire_pm)?);
                }
                let budget = *per_job.get(&key).ok_or_else(fail)?;
                if budget == 0 {
                    continue;
                }
                let degree_hours = input
                    .degree_hours
                    .get(&next.places[destination].id)
                    .copied()
                    .unwrap_or(0);
                let result = run_turn_inner(
                    rules,
                    &mut next,
                    &mut ledger,
                    &mut named,
                    &mut leave,
                    &TurnInputs {
                        destination_place: destination,
                        destination_building: row.building,
                        job: &row.pool.job,
                        places: row.pool.places,
                        offer: row.offer,
                        pass,
                        budget,
                        nearby: input.nearby,
                        degree_hours,
                    },
                )
                .map_err(|mut error| {
                    error.problem = format!(
                        "{}; ordinary turn at {} job {}",
                        error.problem, next.places[destination].id, row.pool.job.id
                    );
                    error
                })?;
                *per_job.get_mut(&key).ok_or_else(fail)? =
                    budget.checked_sub(result.hired).ok_or_else(fail)?;
            }
        }
        for row in jobs.iter().filter(|row| row.special > 0) {
            let open = open_places(&next.places[destination].buildings[row.building], &row.pool)?;
            let budget = if next.places[destination].buildings[row.building]
                .storage
                .is_some()
            {
                open
            } else {
                crate::hiring_cap(open, rules.hire_pm)?
            };
            let degree_hours = input
                .degree_hours
                .get(&next.places[destination].id)
                .copied()
                .unwrap_or(0);
            run_turn_inner(
                rules,
                &mut next,
                &mut ledger,
                &mut named,
                &mut leave,
                &TurnInputs {
                    destination_place: destination,
                    destination_building: row.building,
                    job: &row.pool.job,
                    places: row.pool.places,
                    offer: row.offer,
                    pass: 2,
                    budget,
                    nearby: input.nearby,
                    degree_hours,
                },
            )
            .map_err(|mut error| {
                error.problem = format!(
                    "{}; special turn at {} job {}",
                    error.problem, next.places[destination].id, row.pool.job.id
                );
                error
            })?;
        }
    }
    let placements = ledger.placements();
    let movement = ledger
        .settle_with_movement(rules, &mut next, &named)
        .map_err(|mut error| {
            error.problem = format!("{}; household settlement", error.problem);
            error
        })?;
    if let Some(placement) = &input.placement {
        settle_vacated(rules, economy, &mut next, placement, &placements)?;
    }
    *economy = next;
    Ok((movement, ledger))
}

/// Fill the jobs that the whole month's quits, hires and moves left without anybody. Who was placed this month stays.
fn settle_vacated(
    rules: &Rules,
    before: &crate::EconomyState,
    next: &mut crate::EconomyState,
    placement: &FillPlacement<'_>,
    placements: &crate::place_movement::Placements,
) -> Result<(), DataError> {
    let filled: Vec<Result<(), DataError>> = next
        .places
        .par_iter_mut()
        .zip(before.places.par_iter())
        .enumerate()
        .map(|(index, (place, before))| {
            let lost = crate::lost_jobs::LostJobs::between(before, place);
            let day = crate::vacated_jobs::Day {
                year: placement.year,
                month: placement.month,
                quality: placement.quality.get(&place.id),
            };
            crate::vacated_jobs::fill_vacated_jobs(
                rules,
                place,
                &lost,
                &day,
                |building, pop, job, sex| placements.placed(index, pop, building, job, sex),
            )
        })
        .collect();
    filled.into_iter().collect()
}

/// Inputs for the monthly housing, rent, hiring, movement and satisfaction phase.
pub struct MonthlyInputs<'a> {
    /// Game date, on the first day of a month.
    pub date: ck_sim::Date,
    /// Named census by place and pop.
    pub named: &'a std::collections::BTreeMap<String, Vec<Population>>,
    /// Natural shelter by place.
    pub shelter: &'a std::collections::BTreeMap<String, u64>,
    /// Recruitment neighbours in nearest-first order.
    pub nearby: &'a std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    /// Committed prices by place order.
    pub prices: &'a [Vec<u64>],
    /// Place fertility quality.
    pub quality: &'a std::collections::BTreeMap<String, crate::FarmlandQuality>,
    /// Destination full-day heating degree-hours.
    pub degree_hours: &'a std::collections::BTreeMap<String, u64>,
}

/// Run the monthly non-vital economy after consumption and before daily demography.
/// Rent precedes movement snapshots; vital events and ageing belong to the daily/hourly plans.
///
/// # Errors
/// Rejects inconsistent housing, ledger, wage, movement or satisfaction data atomically.
pub fn monthly_phase(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    production: &mut crate::ProductionLedger,
    input: &MonthlyInputs<'_>,
) -> Result<(), DataError> {
    monthly_phase_traced(rules, economy, production, input).map(|_| ())
}

/// Collect the month's rent, let workers hire, leave and move, and give each place's stock movements. Nothing changes on an error.
///
/// # Errors
/// Returns an error on any day but the first of a month, or for inconsistent places.
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
pub fn monthly_phase_traced(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    production: &mut crate::ProductionLedger,
    input: &MonthlyInputs<'_>,
) -> Result<Vec<crate::daily_ledger::Segment>, DataError> {
    if input.date.day != 1 || !(1..=12).contains(&input.date.month) {
        return Err(fail());
    }
    let mut next = economy.clone();
    let mut next_production = production.clone();
    let opening = next
        .places
        .iter()
        .map(|place| crate::total_stored_goods(rules, place))
        .collect::<Result<Vec<_>, _>>()?;
    let mut rent_paid = vec![vec![0_u64; rules.goods.len()]; next.places.len()];
    let mut rent_received = rent_paid.clone();
    crate::reconcile_intervening_stock(rules, &next, &mut next_production)?;
    let days = ck_sim::days_in_month(input.date.year, input.date.month).map_err(|_| fail())?;
    let contracts = &next.contracts;
    let rents: Vec<Result<_, DataError>> = next
        .places
        .par_iter_mut()
        .enumerate()
        .map(|(index, place)| {
            let shelter = input.shelter.get(&place.id).copied().unwrap_or(0);
            for pop in &mut place.pops {
                pop.housed_last = pop.short_on_rent;
            }
            let fill = crate::housing_fill(rules, place, shelter)?;
            let mut place_ledger = next_production
                .places
                .get(index)
                .filter(|row| row.place_id == place.id)
                .cloned()
                .ok_or_else(fail)?;
            let lost_before = place_ledger.lost.clone();
            let locks =
                crate::contracts::PlaceEstateLocks::snapshot(place, contracts).ok_or_else(fail)?;
            let paid = crate::collect_monthly_rent_traced(
                rules,
                place,
                &fill,
                u64::from(days),
                &locks,
                &mut place_ledger,
            )?;
            let mut received = vec![0; rules.goods.len()];
            for good in 0..rules.goods.len() {
                let lost = place_ledger.lost[good]
                    .checked_sub(lost_before[good])
                    .ok_or_else(fail)?;
                received[good] = paid[good].checked_sub(lost).ok_or_else(fail)?;
            }
            for pop in &mut place.pops {
                pop.consumption.fuel_need_month = 0;
                pop.consumption.fuel_burned_month = 0;
            }
            Ok((place_ledger, paid, received))
        })
        .collect();
    for (index, result) in rents.into_iter().enumerate() {
        let (place_ledger, paid, received) = result?;
        next_production.places[index] = place_ledger;
        rent_paid[index] = paid;
        rent_received[index] = received;
    }
    let (movement, moves) = fill_places_traced(
        rules,
        &mut next,
        &FillInputs {
            named: input.named,
            nearby: input.nearby,
            degree_hours: input.degree_hours,
            placement: Some(FillPlacement {
                year: input.date.year,
                month: input.date.month,
                month_days: u64::from(days),
                prices: input.prices,
                quality: input.quality,
            }),
        },
    )?;
    crate::reconcile_intervening_stock(rules, &next, &mut next_production)?;
    let fee_flows = crate::charge_storehouse_fees_traced(
        rules,
        &mut next,
        usize::from(input.date.month - 1),
        input.date.year,
        &mut next_production,
    )?;
    let satisfaction: Vec<Result<(), DataError>> = next
        .places
        .par_iter_mut()
        .map(|place| {
            for pop in &mut place.pops {
                let kind = rules
                    .pop_types
                    .iter()
                    .find(|candidate| candidate.id == pop.kind)
                    .ok_or_else(fail)?;
                let target = crate::satisfaction_adjusted(
                    kind,
                    [
                        pop.consumption.necessities_pm,
                        pop.consumption.niceties_pm,
                        pop.consumption.luxuries_pm,
                    ],
                    pop.consumption.status.as_ref(),
                    rules.status_pts,
                    pop.consumption.security.as_ref(),
                    rules.security_pts,
                );
                pop.consumption.satisfaction = i16::try_from(crate::drift_value(
                    i64::from(pop.consumption.satisfaction),
                    target,
                    100,
                    1000,
                    &mut pop.consumption.drift_carries[3],
                    -100,
                    100,
                )?)
                .map_err(|_| fail())?;
            }
            Ok(())
        })
        .collect();
    for result in satisfaction {
        result?;
    }
    next_production.movement_by_pop = movement;
    for (index, place) in next.places.iter().enumerate() {
        let intake = next_production.intake_pm.get_mut(index).ok_or_else(fail)?;
        intake.resize(place.pops.len(), 0);
    }
    let results: Vec<Result<_, DataError>> = next
        .places
        .par_iter()
        .enumerate()
        .map(|(index, place)| {
            let mut segment = crate::daily_ledger::Segment {
                phase: crate::daily_ledger::Phase::Monthly,
                opening: opening[index].clone(),
                entered: std::collections::BTreeMap::from([
                    ("rent received".into(), rent_received[index].clone()),
                    (
                        "household goods arrived".into(),
                        moves.stock_flows()[index].0.clone(),
                    ),
                    ("fees received".into(), fee_flows[index].1.clone()),
                ]),
                left: std::collections::BTreeMap::from([
                    ("rent paid".into(), rent_paid[index].clone()),
                    (
                        "household goods departed".into(),
                        moves.stock_flows()[index].1.clone(),
                    ),
                    ("fees paid".into(), fee_flows[index].0.clone()),
                ]),
                closing: crate::total_stored_goods(rules, place)?,
            };
            // A load that movers' parts make up is new, and nobody carried it here (CK-875).
            if let Some([made, lost]) = moves.night_soil().get(&index) {
                segment
                    .entered
                    .insert("made from meals".into(), made.clone());
                segment.left.insert("moved goods lost".into(), lost.clone());
            }
            if !segment.reconciles() {
                return Err(fail());
            }
            Ok(segment)
        })
        .collect();
    let mut segments = Vec::with_capacity(results.len());
    for result in results {
        segments.push(result?);
    }
    *economy = next;
    *production = next_production;
    Ok(segments)
}
