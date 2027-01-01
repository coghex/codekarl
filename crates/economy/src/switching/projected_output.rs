//! Projected method output and weighted by-products.

use super::{
    BuildingState, BuildingType, DataError, Fraction, LevelRecord, Method, PlaceState, Rules,
    amount, building_job_pools, forecast_staffing_crew, herd_supplies, method_suitability_pm,
    missing_data, projected_staffing_candidate, staffing,
};

#[expect(
    clippy::too_many_arguments,
    reason = "The formula needs the place, level and alternative at a stated moment."
)]
#[expect(
    clippy::too_many_lines,
    reason = "The output and the fixed by-products share one staffing and seasonal projection."
)]
pub(super) fn output(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    def: &BuildingType,
    method: &Method,
    ground: Option<&str>,
    paydays: u8,
    month: u8,
    quality: &crate::FarmlandQuality,
    full: bool,
    candidate: Option<&BuildingState>,
    level: Option<&LevelRecord>,
) -> Result<Vec<Fraction>, DataError> {
    crate::to_order::refuse_real(def, &building.level_records);
    let mut values = vec![Fraction::integer(0); rules.goods.len()];
    let (_, _, efficiency) = staffing(place, building, def)?;
    let standing_scales = crate::body::production_factors_for(
        rules,
        &place.pops,
        building,
        &building_job_pools(def, building)?,
        None,
    )
    .ok_or_else(|| missing_data("look.jobs".into(), "strength factor overflow"))?;
    let projection = candidate
        .map(|exact| projected_staffing_candidate(rules, place, building, def, exact))
        .transpose()?;
    // The annual output, then the fixed by-products (CK-495), which no ground, fertility or water changes.
    let entries = method
        .annual_output
        .iter()
        .map(|(good, annual)| (good, annual, false))
        .chain(
            method
                .byproducts
                .iter()
                .map(|(good, annual)| (good, annual, true)),
        );
    for (good, annual, fixed) in entries {
        let (workers, positions, factor) = if let Some((pools, forecast, factor)) = &projection {
            let selected = pools
                .iter()
                .zip(forecast)
                .filter(|(pool, _)| {
                    method
                        .made_by
                        .get(good)
                        .map_or(!pool.job.manager, |id| *id == pool.job.id)
                })
                .collect::<Vec<_>>();
            let workers = selected
                .iter()
                .fold(Fraction::integer(0), |sum, (_, count)| sum.add(count));
            let places = selected
                .iter()
                .try_fold(0_u64, |sum, (pool, _)| sum.checked_add(pool.places))
                .ok_or_else(|| missing_data("look.jobs".into(), "capacity overflow"))?;
            (workers, places, factor.clone())
        } else {
            // The standing crew counts at its own cells' strength factor (CK-459 §2.4).
            let (workers, places) =
                forecast_staffing_crew(def, building, method, good, &standing_scales)?;
            // The boat carries no more for a strong crew (CK-740).
            let full = Fraction::integer(u128::from(places));
            let workers = if level.is_some_and(LevelRecord::held_by_boat)
                && workers.cmp(&full) == std::cmp::Ordering::Greater
            {
                full
            } else {
                workers
            };
            (workers, places, Fraction::integer(u128::from(efficiency)))
        };
        if positions == 0 {
            continue;
        }
        if herd_supplies(rules, def, good) {
            continue;
        }
        let index = rules
            .goods
            .iter()
            .position(|g| g.id == *good)
            .ok_or_else(|| missing_data(format!("goods.{good}"), "missing good"))?;
        let key = crate::production_season(method, good);
        let season = rules
            .seasons
            .get(key)
            .ok_or_else(|| missing_data(format!("seasons.{key}"), "season missing"))?;
        let mut seasonal_weight = 0u128;
        for next in 1..=12u8 {
            let count = if full {
                13
            } else {
                paydays.saturating_add(next).min(13)
            };
            let m = usize::from((month - 1 + (next - 1)) % 12);
            seasonal_weight += u128::from(count - 1) * u128::from(season[m]);
        }
        let suitability = if fixed {
            1000
        } else {
            method_suitability_pm(rules, def, method, good, ground)
        };
        let (q, reference) = if method.resource == "usable_land" && !fixed {
            (quality.on(ground), rules.fertility_reference_pm)
        } else {
            (1, 1)
        };
        let (annual_numerator, annual_denominator) = if fixed {
            (u128::from(*annual), 1)
        } else {
            crate::water::annual_mean(&method.id, good, *annual, &place.waters)
        };
        values[index] = amount(
            &[
                annual_numerator,
                u128::from(suitability),
                1,
                1,
                u128::from(q),
                seasonal_weight,
            ],
            &[
                1000,
                u128::from(positions),
                1000,
                u128::from(reference),
                12,
                1000,
                annual_denominator,
            ],
        )
        .mul(&workers)
        .mul(&factor);
    }
    add_weight_byproducts(rules, method, &mut values)?;
    // The candidate's new levels average the factors of the claims the look planned for them.
    let carried = candidate.map_or_else(
        || level.is_some_and(|record| record.ore_factor_pm != 1000),
        |exact| {
            building
                .level_records
                .iter()
                .chain(&exact.level_records)
                .any(|record| record.ore_factor_pm != 1000)
        },
    );
    if carried {
        let factor = if let Some(exact) = candidate {
            let index = def
                .methods
                .iter()
                .position(|item| item.id == method.id)
                .ok_or_else(|| missing_data("look.ore".into(), "unknown method"))?;
            let index = u32::try_from(index)
                .map_err(|_| missing_data("look.ore".into(), "method index exceeds u32"))?;
            let old = building.level_records.iter().filter(|r| r.method == index);
            let new = exact.level_records.iter().filter(|r| r.method == index);
            let old_sum: u64 = old.clone().map(|r| u64::from(r.ore_factor_pm)).sum();
            let new_sum: u64 = new.clone().map(|r| u64::from(r.ore_factor_pm)).sum();
            let added = new.count().saturating_sub(old.count());
            if added == 0 {
                Fraction::integer(1)
            } else {
                Fraction::ratio(
                    u128::from(new_sum.saturating_sub(old_sum)),
                    u128::try_from(added)
                        .map_err(|_| missing_data("look.ore".into(), "level count overflow"))?
                        * 1000,
                )
            }
        } else {
            Fraction::ratio(
                u128::from(level.map_or(1000, |record| record.ore_factor_pm)),
                1000,
            )
        };
        for value in &mut values {
            *value = value.mul(&factor);
        }
    }
    Ok(values)
}

/// The goods a method makes of the weight of the grain it harvests (CK-495: straw), added to the values of its output: the weight of each
/// grain's value at the ratio, in units of the good.
pub(super) fn add_weight_byproducts(
    rules: &Rules,
    method: &Method,
    values: &mut [Fraction],
) -> Result<(), DataError> {
    for byproduct in &method.weight_byproducts {
        let index = rules
            .goods
            .iter()
            .position(|good| good.id == byproduct.good)
            .ok_or_else(|| missing_data(format!("goods.{}", byproduct.good), "missing good"))?;
        let weight = u128::from(rules.goods[index].weight_g);
        if weight == 0 {
            continue;
        }
        for from in &byproduct.from {
            let from_index = rules
                .goods
                .iter()
                .position(|good| good.id == *from)
                .ok_or_else(|| missing_data(format!("goods.{from}"), "missing good"))?;
            let made = values[from_index].mul(&Fraction::ratio(
                u128::from(rules.goods[from_index].weight_g) * u128::from(byproduct.ratio_pm),
                1000 * weight,
            ));
            values[index] = values[index].add(&made);
        }
    }
    Ok(())
}
