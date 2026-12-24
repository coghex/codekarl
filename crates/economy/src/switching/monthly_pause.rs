//! Monthly pause and reopening decisions.

use super::{
    Big, DataError, Date, ExactRatio, LandCounts, PlaceState, Rules, SignedFraction, definition,
    derive_level_sums, missing_data, monthly_forecast_values, monthly_level_profit,
    settle_sex_jobs, trim_and_rank_jobs_for_days, validate_carries_across_levels,
};

#[cfg(test)]
pub(crate) fn monthly_pause(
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

#[expect(
    clippy::too_many_lines,
    reason = "Pause decisions and the resulting settlement are one transaction."
)]
pub(crate) fn monthly_pause_seeded(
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
                rules,
                &place.pops,
                &place.prices_milli,
                building,
                def,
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
            record.paused = paused;
            if paused {
                if def.methods[record.method as usize].grows {
                    record.paydays_at_pause = Some(record.paydays);
                    record.paused_month = Some((date.year, date.month));
                }
                for account in record.unpaid_work.values_mut() {
                    *account = Big::default();
                }
            } else {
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
            settle_sex_jobs(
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
