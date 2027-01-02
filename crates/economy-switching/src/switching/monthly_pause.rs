//! Monthly pause and reopening decisions.

use super::{
    Big, BuildingState, BuildingType, DataError, Date, Day, ExactRatio, LandCounts, LevelRecord,
    PlaceState, Rules, SignedFraction, definition, derive_level_sums, fill_emptied, missing_data,
    monthly_forecast_values, monthly_level_profit, settle_sex_jobs, trim_and_rank_jobs_for_days,
    validate_carries_across_levels,
};

/// Pauses and reopens the levels of a place on the first of a month.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn monthly_pause(
    rules: &Rules,
    place: &mut PlaceState,
    month: u8,
    quality: &crate::FarmlandQuality,
) -> Result<(), DataError> {
    monthly_pause_seeded(
        rules,
        place,
        Date {
            year: 1,
            month,
            day: 1,
            hour: 12,
        },
        quality,
        0,
        None,
        None,
    )
}

/// Pause the levels of a place that would lose by working this month, and resume those that would gain. `forecasts` spares it the forecast.
///
/// # Errors
/// Returns an error for an invalid date or inconsistent buildings.
#[expect(
    clippy::too_many_lines,
    reason = "Pause decisions and the resulting settlement are one transaction."
)]
pub fn monthly_pause_seeded(
    rules: &Rules,
    place: &mut PlaceState,
    date: Date,
    quality: &crate::FarmlandQuality,
    seed: u64,
    forecasts: Option<&[Vec<ExactRatio>]>,
    land: Option<&LandCounts>,
) -> Result<(), DataError> {
    let month = date.month;
    let when = ck_sim::GameTime::from_date(date)
        .map_err(|_| missing_data("switch.date".into(), "invalid settlement date"))?;
    let month_days = u64::from(
        ck_sim::days_in_month(date.year, month)
            .map_err(|error| missing_data("pause.month".into(), &error.to_string()))?,
    );
    for building_index in 0..place.buildings.len() {
        if place.buildings[building_index].abandoned {
            keep_owing_boats_home(rules, &mut place.buildings[building_index], date)?;
            continue;
        }
        let owners = crate::resolve_owner_shares(place, building_index)?;
        let building = &place.buildings[building_index];
        if building.abandoned {
            continue;
        }
        let def = definition(rules, building)?;
        if def.methods.is_empty() {
            continue;
        }
        let recipe_values = if let Some(forecasts) = forecasts {
            forecasts.get(building_index).cloned().ok_or_else(|| {
                missing_data("recipe.forecast".into(), "building dimensions do not match")
            })?
        } else {
            monthly_forecast_values(
                rules,
                place,
                building_index,
                def,
                month,
                month_days,
                quality,
            )?
        };
        if recipe_values.len() != building.level_records.len() {
            return Err(missing_data(
                "recipe.forecast".into(),
                "record dimensions do not match",
            ));
        }
        let mut decisions = Vec::with_capacity(building.level_records.len());
        for (index, record) in building.level_records.iter().enumerate() {
            let method = &def.methods[record.method as usize];
            // No forecast tells whether work to order pays, so it stays as it is (CK-877).
            if !crate::to_order::judged(method) {
                decisions.push(record.paused);
                continue;
            }
            // A boat without the good for its wear stays home (CK-741).
            if crate::boat_wear::owes(rules, method, record)? {
                decisions.push(true);
                continue;
            }
            if crate::land_claims::MATERIALS.contains(&method.resource.as_str()) {
                let key = crate::production_season(method, "");
                let season = rules.seasons.get(key).ok_or_else(|| {
                    missing_data(format!("seasons.{key}"), "season table is missing")
                })?;
                if season.get(usize::from(month - 1)).copied() == Some(0) {
                    decisions.push(true);
                    continue;
                }
            }
            let mut profit = monthly_level_profit(
                crate::to_order::judging(rules),
                &place.pops,
                &place.prices_milli,
                building,
                crate::to_order::judging_type(rules, def),
                record,
                &owners,
                month,
                quality,
                &place.waters,
            )?;
            profit = profit.add(&SignedFraction::from_rational(&recipe_values[index]));
            decisions.push(
                if record.paused
                    && land.is_some_and(|land| {
                        !crate::water_access(land, &def.methods[record.method as usize].id)
                    })
                {
                    true
                } else if profit.magnitude.numerator == Big::default() {
                    record.paused
                } else {
                    profit.negative
                },
            );
        }
        if decisions
            .iter()
            .zip(&building.level_records)
            .all(|(paused, record)| *paused == record.paused)
        {
            continue;
        }
        let old_working = crate::working_method_levels(building)?;
        let last_paused =
            !building.level_records.is_empty() && decisions.iter().all(|paused| *paused);
        let building = &mut place.buildings[building_index];
        // A workshop nobody was hired to keeps its opening owner through the pause: that is its one ownership state (CK-495).
        if last_paused
            && crate::is_farm_like(&building.kind)
            && building.paused_owners.is_empty()
            && building.opening_owner.is_none()
        {
            building.paused_owners = owners
                .iter()
                .enumerate()
                .filter(|(_, share)| **share > 0)
                .map(|(index, share)| {
                    u32::try_from(index)
                        .map(|slot| (slot, *share))
                        .map_err(|_| missing_data("ownership".into(), "pop slot overflow"))
                })
                .collect::<Result<_, _>>()?;
        }
        for (record, paused) in building.level_records.iter_mut().zip(decisions) {
            if paused == record.paused {
                continue;
            }
            if paused {
                close_for_the_month(def, record, date);
            } else {
                record.paused = false;
                building.resumed = true;
                record.paydays = if def.methods[record.method as usize].grows {
                    match (record.paydays_at_pause.take(), record.paused_month.take()) {
                        (Some(saved), Some((year, month))) => {
                            let paused_at = u32::from(year) * 12 + u32::from(month);
                            let now = u32::from(date.year) * 12 + u32::from(date.month);
                            if now >= paused_at && now - paused_at < 12 {
                                saved
                            } else {
                                0
                            }
                        }
                        _ => 0,
                    }
                } else {
                    crate::MATURE_PAYDAYS
                };
            }
        }
        let new_working = crate::working_method_levels(building)?;
        validate_carries_across_levels(rules, building, def, &old_working, &new_working)?;
        let (suitability, grazing) = derive_level_sums(rules, def, &building.level_records)?;
        building.method_suitability = suitability;
        building.herd_grazing_sums = grazing;
        if place
            .pops
            .iter()
            .any(|pop| !pop.disease_state.diseases.is_empty())
        {
            let emptied = settle_sex_jobs(
                rules,
                &place.prices_milli,
                &mut place.pops,
                &mut place.buildings,
                &mut place.trade,
                def,
                building_index,
                &place.id,
                when,
                seed,
                month,
                quality,
                Some(&recipe_values),
                &place.waters,
            )?;
            let day = Day {
                year: date.year,
                month,
                quality: Some(quality),
            };
            let prices = place.prices_milli.clone();
            fill_emptied(rules, place, building_index, &prices, &day, emptied)?;
        } else {
            trim_and_rank_jobs_for_days(
                rules,
                &place.prices_milli,
                &mut place.pops,
                &mut place.buildings,
                def,
                building_index,
                month,
                month_days,
                quality,
                Some(&recipe_values),
                &place.waters,
            )?;
        }
    }
    Ok(())
}

fn close_for_the_month(def: &BuildingType, record: &mut LevelRecord, date: Date) {
    record.paused = true;
    if def.methods[record.method as usize].grows {
        record.paydays_at_pause = Some(record.paydays);
        record.paused_month = Some((date.year, date.month));
    }
    for account in record.unpaid_work.values_mut() {
        *account = Big::default();
    }
}

/// An abandoned building has no owner to decide its levels' month, but a boat in arrears stays home there too, so that nobody
/// hired during the month works it (CK-741).
fn keep_owing_boats_home(
    rules: &Rules,
    building: &mut BuildingState,
    date: Date,
) -> Result<(), DataError> {
    if building.level_records.iter().all(|it| it.boat.is_none()) {
        return Ok(());
    }
    let def = definition(rules, building)?;
    let old_working = crate::working_method_levels(building)?;
    let mut closed = false;
    for record in &mut building.level_records {
        let method = &def.methods[record.method as usize];
        if !record.paused && crate::boat_wear::owes(rules, method, record)? {
            close_for_the_month(def, record, date);
            closed = true;
        }
    }
    if closed {
        let new_working = crate::working_method_levels(building)?;
        validate_carries_across_levels(rules, building, def, &old_working, &new_working)?;
        (building.method_suitability, building.herd_grazing_sums) =
            derive_level_sums(rules, def, &building.level_records)?;
    }
    Ok(())
}
