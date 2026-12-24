//! Held workers, released jobs and placement across sex-specific pools.

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, ExactRatio, PlaceState, PopState, Rules,
    building_job_pools, definition, give, missing_data, ranked_jobs, ranking_owners, resolve_alone,
    resolve_alone_in_place,
};

#[derive(Clone, Copy)]
enum HeldPosition {
    Build(usize, usize),
    Expedition(usize, usize, usize),
}

#[derive(Clone)]
struct HeldPlace {
    started: u64,
    pop: usize,
    position: HeldPosition,
    row: crate::away::AwayRow,
}

fn held_places(trade: &crate::trade::PlaceTrade, building: usize, job: &str) -> Vec<HeldPlace> {
    let mut rows = Vec::new();
    for (index, task) in trade.jobs.iter().enumerate() {
        if let Some(hands) = &task.hands {
            for (row_index, row) in hands.rows.iter().enumerate() {
                if row.building.is_some_and(|value| value as usize == building)
                    && row.job.as_deref() == Some(job)
                {
                    rows.push(HeldPlace {
                        started: hands.started,
                        pop: hands.pop as usize,
                        position: HeldPosition::Build(index, row_index),
                        row: row.clone(),
                    });
                }
            }
        }
    }
    for (trip_index, trip) in trade.expeditions.iter().enumerate() {
        for (group_index, group) in trip.groups.iter().enumerate() {
            for (row_index, row) in group.rows.iter().enumerate() {
                if row.building.is_some_and(|value| value as usize == building)
                    && row.job.as_deref() == Some(job)
                {
                    rows.push(HeldPlace {
                        started: trip.left,
                        pop: group.pop as usize,
                        position: HeldPosition::Expedition(trip_index, group_index, row_index),
                        row: row.clone(),
                    });
                }
            }
        }
    }
    rows.sort_by_key(|row| (row.started, row.pop));
    rows
}

/// Apply the sex and held-place rule to a changed building, then try the released home workers in transfer order.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The shared switch and pause settlement uses the complete dated building context."
)]
pub(crate) fn settle_sex_jobs(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    trade: &mut crate::trade::PlaceTrade,
    definition: &BuildingType,
    building_index: usize,
    place_id: &str,
    when: ck_sim::GameTime,
    seed: u64,
    month: u8,
    quality: &crate::FarmlandQuality,
    forecast: Option<&[ExactRatio]>,
    waters: &crate::PlaceWaters,
) -> Result<(), DataError> {
    use crate::population::Sex;
    let failure = || {
        missing_data(
            "employment.settlement".into(),
            "invalid sex roster, held place or arithmetic",
        )
    };
    let owners = crate::building_owners(pops, buildings, building_index)?;
    let building = &mut buildings[building_index];
    if building.employment.len() != pops.len()
        || building
            .employment
            .iter()
            .any(|entry| !entry.sex_totals_valid())
    {
        return Err(failure());
    }
    let pools = building_job_pools(definition, &crate::working_method_levels(building)?)?;
    let ids = building
        .employment
        .iter()
        .flat_map(|entry| entry.jobs.keys().cloned())
        .collect::<std::collections::BTreeSet<_>>();
    let mut released = Vec::<(usize, Sex)>::new();
    for id in ids {
        let pool = pools.iter().find(|pool| pool.job.id == id);
        let places = pool.map_or(0, |pool| pool.places);
        let maximum = |sex| {
            pool.and_then(|pool| pool.job.sex_max.as_ref())
                .map_or(1000, |max| match sex {
                    Sex::Man => max.men,
                    Sex::Woman => max.women,
                })
        };
        let limits = crate::SexCounts {
            men: crate::population::sex_capacity(places, maximum(Sex::Man)).ok_or_else(failure)?,
            women: crate::population::sex_capacity(places, maximum(Sex::Woman))
                .ok_or_else(failure)?,
        };
        let rows = held_places(trade, building_index, &id);
        let mut home = vec![crate::SexCounts::default(); pops.len()];
        for (index, entry) in building.employment.iter().enumerate() {
            home[index] = entry.sex_jobs.get(&id).cloned().unwrap_or_default();
        }
        for held in &rows {
            let target = home.get_mut(held.pop).ok_or_else(failure)?;
            let count = held
                .row
                .count
                .checked_sub(held.row.flagged)
                .ok_or_else(failure)?;
            let value = match held.row.sex {
                Sex::Man => &mut target.men,
                Sex::Woman => &mut target.women,
            };
            *value = value.checked_sub(count).ok_or_else(failure)?;
        }
        let total = home
            .iter()
            .try_fold(crate::SexCounts::default(), |mut all, count| {
                all.men = all.men.checked_add(count.men)?;
                all.women = all.women.checked_add(count.women)?;
                Some(all)
            })
            .ok_or_else(failure)?;
        let away = rows.iter().map(|row| row.row.clone()).collect::<Vec<_>>();
        let target = pool
            .and_then(|pool| pool.job.sex_target.as_ref())
            .map(|target| target.women);
        let mut stream = ck_sim::Stream::new(
            seed,
            format!("switch.settlement:{place_id}:{building_index}:{id}"),
            when,
        );
        let settlement = crate::away::settle(&total, &away, places, &limits, target, || {
            stream.draw() & 1 != 0
        })
        .ok_or_else(failure)?;
        for (held, count) in rows.iter().zip(settlement.flags) {
            if count == 0 {
                continue;
            }
            let row = match held.position {
                HeldPosition::Build(task, row) => {
                    &mut trade.jobs[task].hands.as_mut().ok_or_else(failure)?.rows[row]
                }
                HeldPosition::Expedition(trip, group, row) => {
                    &mut trade.expeditions[trip].groups[group].rows[row]
                }
            };
            row.flagged = row.flagged.checked_add(count).ok_or_else(failure)?;
            if !building.employment[held.pop].remove_sex_job(&id, held.row.sex, count) {
                return Err(failure());
            }
        }
        let men = home.iter().map(|count| count.men).collect::<Vec<_>>();
        let women = home.iter().map(|count| count.women).collect::<Vec<_>>();
        let mut awards = [
            give(settlement.home_released.men, &men)?,
            give(settlement.home_released.women, &women)?,
        ];
        for sex in settlement.home_order {
            let side = usize::from(sex == Sex::Woman);
            let pop = awards[side]
                .iter()
                .position(|count| *count > 0)
                .ok_or_else(failure)?;
            awards[side][pop] -= 1;
            let Some(removed_labour) =
                building.employment[pop].remove_sex_job_returning_labour(&id, sex, 1)
            else {
                return Err(failure());
            };
            if removed_labour == 0 {
                released.push((pop, sex));
            }
        }
    }
    offer_released(
        rules,
        prices,
        pops,
        buildings,
        building_index,
        definition,
        month,
        u64::from(
            ck_sim::days_in_month(when.date().map_err(|_| failure())?.year, month)
                .map_err(|_| failure())?,
        ),
        quality,
        released,
        &owners,
        forecast,
        waters,
    )?;
    for (pop, entry) in pops.iter_mut().zip(&buildings[building_index].employment) {
        pop.employment[building_index] = entry.clone();
    }
    resolve_alone(pops, buildings, building_index)?;
    Ok(())
}

/// Offer freed workers the building's open jobs, best first. `owners` holds the households that owned the building before the
/// workers were freed: theirs take a place whatever it pays (CK-700).
#[expect(
    clippy::too_many_arguments,
    reason = "Returns and switches share the dated building context."
)]
pub(super) fn offer_released(
    rules: &Rules,
    prices: &[u64],
    pops: &[PopState],
    buildings: &mut [BuildingState],
    building_index: usize,
    definition: &BuildingType,
    month: u8,
    month_days: u64,
    quality: &crate::FarmlandQuality,
    released: Vec<(usize, crate::population::Sex)>,
    owners: &[bool],
    forecast: Option<&[ExactRatio]>,
    waters: &crate::PlaceWaters,
) -> Result<(), DataError> {
    use crate::population::Sex;
    let failure = || {
        missing_data(
            "employment.settlement".into(),
            "invalid sex roster or arithmetic",
        )
    };
    let ranked_by = ranking_owners(pops, buildings, building_index)?;
    let building = &mut buildings[building_index];
    let pools = building_job_pools(definition, &crate::working_method_levels(building)?)?;
    let order = ranked_jobs(
        rules, pops, prices, building, definition, &ranked_by, month, month_days, quality,
        forecast, waters,
    )?;
    for (pop, sex) in released {
        for id in &order {
            let pool = pools
                .iter()
                .find(|pool| pool.job.id == *id)
                .ok_or_else(failure)?;
            if !pool.job.pop_types.contains(&pops[pop].kind) {
                continue;
            }
            let minimum =
                crate::wages::pop_minimum_wage(rules, prices, &pops[pop], &pops[pop].kind)
                    .ok_or_else(failure)?;
            if !owners[pop] && building.wage_offers.get(id).copied().unwrap_or(0) < minimum {
                continue;
            }
            let mut total = 0_u64;
            let mut same = 0_u64;
            for entry in &building.employment {
                total = total
                    .checked_add(entry.jobs.get(id).copied().unwrap_or(0))
                    .ok_or_else(failure)?;
                let count = entry.sex_jobs.get(id).cloned().unwrap_or_default();
                same = same
                    .checked_add(match sex {
                        Sex::Man => count.men,
                        Sex::Woman => count.women,
                    })
                    .ok_or_else(failure)?;
            }
            let maximum = pool.job.sex_max.as_ref().map_or(1000, |max| match sex {
                Sex::Man => max.men,
                Sex::Woman => max.women,
            });
            let cap = crate::population::sex_capacity(pool.places, maximum).ok_or_else(failure)?;
            if total < pool.places && same < cap {
                if !building.employment[pop].add_sex_job(id, sex, 1) {
                    return Err(failure());
                }
                break;
            }
        }
    }
    Ok(())
}

/// Offer each returning worker whose held place was released the current building's jobs.
pub(crate) fn offer_flagged_returns(
    rules: &Rules,
    place: &mut PlaceState,
    pop_index: usize,
    rows: &[crate::away::AwayRow],
    month: u8,
    quality: &crate::FarmlandQuality,
    now: u64,
) -> Result<(), DataError> {
    let failure = || {
        missing_data(
            "employment.return".into(),
            "invalid returning worker or building",
        )
    };
    // Who owns is read before the first of them is offered a place, which could make his household an owner.
    let mut owners = BTreeMap::new();
    for row in rows.iter().filter(|row| row.flagged > 0) {
        let index = usize::try_from(row.building.ok_or_else(failure)?).map_err(|_| failure())?;
        owners.insert(
            index,
            crate::building_owners(&place.pops, &place.buildings, index)?,
        );
    }
    for row in rows {
        if row.flagged == 0 {
            continue;
        }
        if row.flagged > row.count {
            return Err(failure());
        }
        let building_index =
            usize::try_from(row.building.ok_or_else(failure)?).map_err(|_| failure())?;
        let building = place.buildings.get(building_index).ok_or_else(failure)?;
        let definition = definition(rules, building)?;
        if pop_index >= place.pops.len() || building.employment.len() != place.pops.len() {
            return Err(failure());
        }
        let abandoned = building.abandoned;
        let workers = building.employment[pop_index].workers;
        for _ in 0..row.flagged {
            offer_released(
                rules,
                &place.prices_milli,
                &place.pops,
                &mut place.buildings,
                building_index,
                definition,
                month,
                u64::from(
                    ck_sim::days_in_month(
                        ck_sim::GameTime::from_hours(now)
                            .date()
                            .map_err(|_| failure())?
                            .year,
                        month,
                    )
                    .map_err(|_| failure())?,
                ),
                quality,
                vec![(pop_index, row.sex)],
                &owners[&building_index],
                None,
                &place.waters,
            )?;
        }
        let building = &mut place.buildings[building_index];
        if abandoned && building.employment[pop_index].workers == workers {
            // Nobody took it up: even resolving it would drop its repair plan and reserve.
            continue;
        }
        for (pop, entry) in place.pops.iter_mut().zip(&building.employment) {
            pop.employment[building_index] = entry.clone();
        }
        if abandoned {
            // The worker's pop takes the building up as a hire's does, and its own wage claims there lapse.
            building.abandoned = false;
            resolve_alone_in_place(place, building_index)?;
        } else {
            resolve_alone(&place.pops, &mut place.buildings, building_index)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum TransferSex {
    Legacy,
    Known(crate::population::Sex),
}

// A missing source split is accepted only for legacy aggregate fixtures.
pub(super) fn transfer_sex(
    building: &BuildingState,
    source_id: &str,
    destination: &crate::JobPool,
    pop: usize,
    held: &[BTreeMap<String, crate::SexCounts>],
    initialized: bool,
) -> Result<Option<TransferSex>, DataError> {
    use crate::population::Sex;
    let entry = &building.employment[pop];
    let reserved = held
        .get(pop)
        .and_then(|jobs| jobs.get(source_id))
        .cloned()
        .unwrap_or_default();
    let Some(source) = entry.sex_jobs.get(source_id) else {
        if initialized || reserved.men > 0 || reserved.women > 0 {
            return Err(missing_data(
                "employment.jobs".into(),
                "held job has no sex counts",
            ));
        }
        return Ok(Some(TransferSex::Legacy));
    };
    if !entry.sex_totals_valid() {
        if !initialized && reserved.men == 0 && reserved.women == 0 {
            return Ok(Some(TransferSex::Legacy));
        }
        return Err(missing_data(
            "employment.jobs".into(),
            "inconsistent source sex counts",
        ));
    }
    for sex in [Sex::Man, Sex::Woman] {
        let (count, held_count, maximum) = match sex {
            Sex::Man => (
                source.men,
                reserved.men,
                destination.job.sex_max.as_ref().map_or(1000, |max| max.men),
            ),
            Sex::Woman => (
                source.women,
                reserved.women,
                destination
                    .job
                    .sex_max
                    .as_ref()
                    .map_or(1000, |max| max.women),
            ),
        };
        let labour_count = entry.labour_count(source_id, sex);
        let free = count
            .checked_sub(held_count)
            .and_then(|n| n.checked_sub(labour_count))
            .ok_or_else(|| missing_data("employment.jobs".into(), "held people exceed source"))?;
        let mut occupied = 0_u64;
        for employment in &building.employment {
            let count = employment
                .jobs
                .get(&destination.job.id)
                .copied()
                .unwrap_or(0);
            let split = employment.sex_jobs.get(&destination.job.id);
            if count > 0
                && split.is_none_or(|split| split.men.checked_add(split.women) != Some(count))
            {
                if !initialized && reserved.men == 0 && reserved.women == 0 {
                    return Ok(Some(TransferSex::Legacy));
                }
                return Err(missing_data(
                    "employment.jobs".into(),
                    "inconsistent destination sex counts",
                ));
            }
            let amount = split.map_or(0, |split| match sex {
                Sex::Man => split.men,
                Sex::Woman => split.women,
            });
            occupied = occupied
                .checked_add(amount)
                .ok_or_else(|| missing_data("employment.jobs".into(), "sex count overflow"))?;
        }
        let capacity = crate::population::sex_capacity(destination.places, maximum)
            .ok_or_else(|| missing_data("employment.jobs".into(), "invalid sex maximum"))?;
        if free > 0 && occupied < capacity {
            return Ok(Some(TransferSex::Known(sex)));
        }
    }
    Ok(None)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Placement uses a frozen building and monthly price snapshot."
)]
#[cfg(test)]
pub(crate) fn place_internal(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    def: &BuildingType,
    building_index: usize,
    month: u8,
    quality: &crate::FarmlandQuality,
    held: &[BTreeMap<String, crate::SexCounts>],
) -> Result<(), DataError> {
    let days = ck_sim::days_in_month(1, month)
        .map_err(|error| missing_data("employment.month".into(), &error.to_string()))?;
    place_internal_for_days(
        rules,
        prices,
        pops,
        buildings,
        def,
        building_index,
        month,
        u64::from(days),
        quality,
        held,
        &crate::PlaceWaters::default(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "Placement uses a frozen building and monthly price snapshot."
)]
pub(crate) fn place_internal_for_days(
    rules: &Rules,
    prices: &[u64],
    pops: &mut [PopState],
    buildings: &mut [BuildingState],
    def: &BuildingType,
    building_index: usize,
    month: u8,
    month_days: u64,
    quality: &crate::FarmlandQuality,
    held: &[BTreeMap<String, crate::SexCounts>],
    waters: &crate::PlaceWaters,
) -> Result<(), DataError> {
    let owners = resolve_alone(pops, buildings, building_index)?;
    let building = &mut buildings[building_index];
    let pools = building_job_pools(def, &crate::working_method_levels(building)?)?;
    let order = ranked_jobs(
        rules, pops, prices, building, def, &owners, month, month_days, quality, None, waters,
    )?;
    loop {
        let mut chosen = None;
        for (dest_rank, dest_id) in order.iter().enumerate() {
            let dest = pools
                .iter()
                .find(|pool| pool.job.id == *dest_id)
                .expect("ranked pool exists");
            let filled = building
                .employment
                .iter()
                .try_fold(0_u64, |sum, entry| {
                    sum.checked_add(entry.jobs.get(dest_id).copied().unwrap_or(0))
                })
                .ok_or_else(|| missing_data("employment.jobs".into(), "filled count overflow"))?;
            if filled >= dest.places {
                continue;
            }
            let offer = building
                .wage_offers
                .get(dest_id)
                .copied()
                .ok_or_else(|| missing_data("wages.offer".into(), "missing committed offer"))?;
            for source_id in order[dest_rank + 1..].iter().rev() {
                for (pop_index, pop) in pops.iter().enumerate() {
                    if !dest.job.pop_types.contains(&pop.kind)
                        || building.employment[pop_index]
                            .jobs
                            .get(source_id)
                            .copied()
                            .unwrap_or(0)
                            == 0
                    {
                        continue;
                    }
                    let minimum = crate::wages::pop_minimum_wage(rules, prices, pop, &pop.kind)
                        .ok_or_else(|| {
                            missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                        })?;
                    if offer >= minimum {
                        let Some(sex) = transfer_sex(
                            building,
                            source_id,
                            dest,
                            pop_index,
                            held,
                            !pop.disease_state.diseases.is_empty(),
                        )?
                        else {
                            continue;
                        };
                        chosen = Some((dest_id.clone(), source_id.clone(), pop_index, sex));
                        break;
                    }
                }
                if chosen.is_some() {
                    break;
                }
            }
            if chosen.is_some() {
                break;
            }
        }
        let Some((dest, source, pop, sex)) = chosen else {
            break;
        };
        let entry = &mut building.employment[pop];
        if let TransferSex::Known(sex) = sex {
            let mut updated = entry.clone();
            if !updated.remove_sex_job(&source, sex, 1) || !updated.add_sex_job(&dest, sex, 1) {
                return Err(missing_data(
                    "employment.jobs".into(),
                    "cannot transfer sex-specific job",
                ));
            }
            *entry = updated;
        } else {
            entry.sex_jobs.clear();
            let remaining = entry.jobs[&source] - 1;
            if remaining == 0 {
                entry.jobs.remove(&source);
            } else {
                entry.jobs.insert(source, remaining);
            }
            *entry.jobs.entry(dest).or_default() += 1;
        }
        pops[pop].employment[building_index] = entry.clone();
    }
    Ok(())
}
