//! Wage offers, paid owner shares and business valuation.

use ck_sim::exact_ratio::ExactRatio;
use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::{
    BuildingState, BuildingType, DataError, Date, LandCounts, Method, PlaceState, PopState, Rules,
    building_job_pools,
    forecast::monthly_forecasts::{
        CrewFactors, LevelForecast, Span, at_their_distance, method_units, monthly_herding_value,
        monthly_level_forecasts, monthly_level_value,
    },
    fractions::{Fraction, SignedFraction, amount},
    ground_capacity::{Usage, capacity_grounds, free_capacity},
    level_job_pools, missing_data,
    staffed_production::definition,
};

/// The part of the full wage that a building pays.
#[must_use]
pub fn paid_share(
    pops: &[PopState],
    building: &BuildingState,
    job: &crate::ProductionJob,
    owners: &[u64],
) -> Fraction {
    let mut filled = 0_u128;
    let mut paid = 0_u128;
    for (index, entry) in building.employment.iter().enumerate() {
        let count = u128::from(entry.jobs.get(&job.id).copied().unwrap_or(0));
        filled += count;
        if owners.get(index).copied().unwrap_or(0) == 0 {
            paid += count;
        }
    }
    if filled > 0 {
        return Fraction::ratio(paid, filled);
    }
    let eligible = pops
        .iter()
        .enumerate()
        .filter(|(_, pop)| pop.workers > 0 && job.pop_types.contains(&pop.kind))
        .collect::<Vec<_>>();
    if !eligible.is_empty()
        && eligible
            .iter()
            .all(|(index, _)| owners.get(*index).copied().unwrap_or(0) > 0)
    {
        Fraction::integer(0)
    } else {
        Fraction::integer(1)
    }
}

/// Price every job from one building-wide expected profit per weighted place.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn commit_wage_offers(
    rules: &Rules,
    place: &mut PlaceState,
    land: Option<&LandCounts>,
    month: u8,
    quality: &crate::FarmlandQuality,
) -> Result<(), DataError> {
    let days = ck_sim::days_in_month(1, month)
        .map_err(|error| missing_data("wages.month".into(), &error.to_string()))?;
    commit_wage_offers_for_days(rules, place, land, month, u64::from(days), quality).map(|_| ())
}

/// Set the wages that every building of a place offers for the coming month, and give the forecast value of each of its levels.
///
/// # Errors
/// Returns an error for an invalid month or inconsistent buildings.
#[expect(
    clippy::too_many_lines,
    reason = "The frozen snapshot prices each building and every job before committing any offer."
)]
pub fn commit_wage_offers_for_days(
    rules: &Rules,
    place: &mut PlaceState,
    land: Option<&LandCounts>,
    month: u8,
    month_days: u64,
    quality: &crate::FarmlandQuality,
) -> Result<Vec<Vec<ExactRatio>>, DataError> {
    if !(1..=12).contains(&month) {
        return Err(missing_data(
            "wages.month".into(),
            "month is outside 1..=12",
        ));
    }
    let mut keeper_rates = vec![None; place.buildings.len()];
    for (index, rate) in keeper_rates.iter_mut().enumerate() {
        if place.buildings[index].storage.is_none() {
            continue;
        }
        let eligible = crate::storage_keeper_pool(place, index)?;
        let mut highest = 0;
        for (pop, eligible) in place.pops.iter().zip(eligible) {
            if eligible {
                let minimum =
                    crate::wages::pop_minimum_wage(rules, &place.prices_milli, pop, &pop.kind)
                        .ok_or_else(|| {
                            missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                        })?;
                highest = highest.max(minimum);
            }
        }
        *rate = Some(highest);
    }
    // What a place is worth is reckoned without work to order. Its own places are then offered the same, by their weight (CK-877).
    let real = rules;
    let rules = crate::to_order::judging(real);
    let usage = land.map(|_| Usage::new(rules, place)).transpose()?;
    let reserves = crate::no_building_fuel_reserves(rules, place, &place.prices_milli);
    let mut committed = Vec::with_capacity(place.buildings.len());
    let mut forecasts = Vec::with_capacity(place.buildings.len());
    for (building_index, building) in place.buildings.iter().enumerate() {
        let def = definition(rules, building)?;
        if def.methods.is_empty() {
            committed.push(
                keeper_rates[building_index].map_or_else(BTreeMap::new, |rate| {
                    BTreeMap::from([("keepers".to_owned(), rate)])
                }),
            );
            forecasts.push(Vec::new());
            continue;
        }
        let all_jobs = level_job_pools(definition(real, building)?, &vec![1; def.methods.len()])?;
        let herd = herd_output(
            rules,
            place,
            building,
            def,
            &building.herds,
            Some(&Fraction::integer(1000)),
        )?;
        let herd_value = herd
            .iter()
            .zip(&place.prices_milli)
            .fold(Fraction::integer(0), |sum, (qty, price)| {
                sum.add(&qty.mul(&Fraction::ratio(u128::from(*price), 12)))
            });
        let level_value = |method: &Method, ground: Option<&str>| {
            monthly_level_value(
                rules,
                def,
                &place.prices_milli,
                method,
                ground,
                month,
                quality,
                &place.waters,
                None,
            )
        };
        let pools = building_job_pools(def, building)?;
        // Each good a standing level makes is valued at its producing job's crew factor (CK-459 §2.4).
        let crew = CrewFactors::of(rules, &place.pops, building, def)?;
        let level_forecasts = monthly_level_forecasts(
            rules,
            place,
            building_index,
            def,
            month,
            month_days,
            quality,
            &reserves[building_index],
        )?;
        // The offer keeps the full month; the pause decision after it reads each level's distance (CK-748).
        forecasts.push(at_their_distance(&level_forecasts, building));
        let recipe_values = level_forecasts
            .iter()
            .map(LevelForecast::full)
            .collect::<Vec<_>>();
        let weighted = pools.iter().fold(0_u128, |sum, pool| {
            sum + u128::from(pool.places) * u128::from(pool.job.wage_weight_pm)
        });
        let p = if weighted > 0 {
            let mut profit = herd_value.clone();
            let mut herd_loss = Fraction::integer(0);
            for (index, record) in building
                .level_records
                .iter()
                .enumerate()
                .filter(|(_, record)| !record.paused)
            {
                let method = def
                    .methods
                    .get(record.method as usize)
                    .ok_or_else(|| missing_data("wages.method".into(), "invalid method"))?;
                profit = profit.add(&monthly_level_value(
                    rules,
                    def,
                    &place.prices_milli,
                    method,
                    record.ground.as_deref(),
                    month,
                    quality,
                    &place.waters,
                    Some((&crew, record)),
                )?);
                let recipe = SignedFraction::from_rational(&recipe_values[index]);
                if recipe.negative {
                    herd_loss = herd_loss.add(&recipe.magnitude);
                } else {
                    profit = profit.add(&recipe.magnitude);
                }
                let growth = monthly_herding_value(
                    rules,
                    def,
                    &place.prices_milli,
                    method,
                    record.ground.as_deref(),
                    &building.recipe_state.conditions,
                )?;
                if growth.negative {
                    herd_loss = herd_loss.add(&growth.magnitude);
                } else {
                    profit = profit.add(&growth.magnitude);
                }
            }
            profit
                .saturating_sub(&herd_loss)
                .mul(&Fraction::ratio(1000, weighted))
        } else {
            let mut best = Fraction::integer(0);
            let free = free_capacity(def, building)?;
            for (method_index, method) in def.methods.iter().enumerate() {
                let places = method.jobs.iter().fold(0_u128, |sum, job| {
                    sum + u128::from(job.places) * u128::from(job.wage_weight_pm)
                });
                if places == 0 || method.size_units > building.units {
                    continue;
                }
                let mut grounds = building
                    .level_records
                    .iter()
                    .filter(|record| record.method as usize == method_index)
                    .map(|record| record.ground.clone())
                    .collect::<Vec<_>>();
                if let (Some(land), Some(usage)) = (land, usage.as_ref()) {
                    if free >= u64::from(method.size_units) {
                        grounds.extend(capacity_grounds(
                            rules,
                            def,
                            land,
                            quality,
                            usage,
                            &[],
                            method,
                            1,
                        ));
                    }
                    for source in &building.level_records {
                        let source_method = &def.methods[source.method as usize];
                        if !crate::to_order::judged(source_method) {
                            continue;
                        }
                        if free + u64::from(source_method.size_units)
                            >= u64::from(method.size_units)
                        {
                            grounds.extend(capacity_grounds(
                                rules,
                                def,
                                land,
                                quality,
                                usage,
                                &[source],
                                method,
                                1,
                            ));
                        }
                    }
                }
                for ground in grounds {
                    let mut candidate = level_value(method, ground.as_deref())?.add(&herd_value);
                    let mut recipe_best: Option<SignedFraction> = None;
                    for (record, value) in building.level_records.iter().zip(&recipe_values) {
                        if record.method as usize == method_index {
                            let value = SignedFraction::from_rational(value);
                            if recipe_best
                                .as_ref()
                                .is_none_or(|best| value.cmp(best) == Ordering::Greater)
                            {
                                recipe_best = Some(value);
                            }
                        }
                    }
                    if let Some(recipe_best) = recipe_best {
                        candidate = if recipe_best.negative {
                            candidate.saturating_sub(&recipe_best.magnitude)
                        } else {
                            candidate.add(&recipe_best.magnitude)
                        };
                    }
                    let growth = monthly_herding_value(
                        rules,
                        def,
                        &place.prices_milli,
                        method,
                        ground.as_deref(),
                        &building.recipe_state.conditions,
                    )?;
                    candidate = if growth.negative {
                        candidate.saturating_sub(&growth.magnitude)
                    } else {
                        candidate.add(&growth.magnitude)
                    };
                    let candidate = candidate.mul(&Fraction::ratio(1000, places));
                    if candidate.cmp(&best) == Ordering::Greater {
                        best = candidate;
                    }
                }
            }
            best
        };
        let mut offers = BTreeMap::new();
        for pool in &all_jobs {
            let job = &pool.job;
            let weight = Fraction::ratio(u128::from(job.wage_weight_pm), 1000);
            let cap = p.mul(&weight);
            let share = cap.mul(&Fraction::ratio(u128::from(def.labour_share_pm), 1000));
            let living = place
                .pops
                .iter()
                .filter(|pop| {
                    job.pop_types.contains(&pop.kind) && (pop.workers > 0 || pop.dependents > 0)
                })
                .collect::<Vec<_>>();
            // Monks and nuns ask no wage: beside them a job of several kinds offers what its paid kinds need (CK-818).
            let asks_a_wage = |pop: &PopState| {
                let mut kinds = rules.pop_types.iter();
                kinds.any(|kind| kind.id == pop.kind && kind.min_wage_pm > 0)
            };
            let paid_only = job.is_mixed() && living.iter().any(|pop| asks_a_wage(pop));
            let minimum = living
                .into_iter()
                .filter(|pop| !paid_only || asks_a_wage(pop))
                .map(|pop| {
                    crate::wages::pop_minimum_wage(rules, &place.prices_milli, pop, &pop.kind)
                        .ok_or_else(|| {
                            missing_data("wages.minimum".into(), "minimum wage cannot be computed")
                        })
                })
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .min()
                .unwrap_or(0);
            let mut rival = 0;
            for (other_index, other) in place.buildings.iter().enumerate() {
                if other_index == building_index {
                    continue;
                }
                let other_def = definition(real, other)?;
                if other_def.methods.is_empty() {
                    continue;
                }
                for candidate in building_job_pools(other_def, other)? {
                    let kinds = &candidate.job.pop_types;
                    let for_clergy_only =
                        !kinds.is_empty() && kinds.iter().all(|kind| kind == "clergy");
                    if !kinds.iter().any(|kind| job.pop_types.contains(kind))
                        || (job.is_mixed() && for_clergy_only)
                    {
                        continue;
                    }
                    let filled = other
                        .employment
                        .iter()
                        .map(|entry| entry.jobs.get(&candidate.job.id).copied().unwrap_or(0))
                        .sum::<u64>();
                    if candidate.places > filled {
                        rival = rival.max(
                            other
                                .wage_offers
                                .get(&candidate.job.id)
                                .copied()
                                .unwrap_or(0),
                        );
                    }
                }
            }
            let floor = Fraction::integer(u128::from(minimum)).mul(&weight);
            let rival = Fraction::integer(u128::from(rival));
            let desired = if floor.cmp(&rival) == Ordering::Greater {
                floor
            } else {
                rival
            };
            let desired = if share.cmp(&desired) == Ordering::Greater {
                share
            } else {
                desired
            };
            let offer = cap.min(&desired);
            let value = u64::try_from(
                offer
                    .numerator
                    .divmod(&offer.denominator)
                    .0
                    .to_u128()
                    .ok_or_else(|| missing_data("wages.offer".into(), "offer exceeds u128"))?,
            )
            .map_err(|_| missing_data("wages.offer".into(), "offer exceeds u64"))?;
            offers.insert(job.id.clone(), value);
        }
        committed.push(offers);
    }
    for (building, offers) in place.buildings.iter_mut().zip(committed) {
        if building.storehouse_accounts.is_none() {
            building.wage_offers = offers;
        }
    }
    Ok(forecasts)
}

/// Full-staffing annual production plus herd assets and recurring products at base prices.
///
/// # Errors
/// Returns an error if the building or its method does not fit the rules, or a total overflows.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn business_value(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    building_index: usize,
    quality: &crate::FarmlandQuality,
) -> Result<u64, DataError> {
    business_value_at(
        rules,
        place,
        building,
        building_index,
        quality,
        Date {
            year: 1,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
}

/// What a building is worth to its owners by a year of its work at the prices of the day.
///
/// # Errors
/// Returns an error if the building does not fit the rules, or a total overflows.
#[expect(
    clippy::too_many_lines,
    reason = "The value combines the building's production, stock and yearly maintenance."
)]
pub fn business_value_at(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    building_index: usize,
    quality: &crate::FarmlandQuality,
    date: Date,
) -> Result<u64, DataError> {
    let rules = crate::to_order::judging(rules);
    let def = definition(rules, building)?;
    let mut total = Fraction::integer(0);
    let mut herd_loss = Fraction::integer(0);
    let base_prices = rules
        .goods
        .iter()
        .map(|good| {
            good.base_price
                .checked_mul(1000)
                .ok_or_else(|| missing_data("business.value".into(), "base price overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let building_reserves = crate::no_building_fuel_reserves(rules, place, &base_prices);
    let reserved = building_reserves
        .get(building_index)
        .ok_or_else(|| missing_data("business.upkeep".into(), "unknown building"))?;
    let context = crate::recipe::BusinessUpkeep {
        reserved,
        quality,
        waters: &place.waters,
    };
    // What a boiler makes in the year is worth no more than the fuel the building can spare today (CK-809).
    let spare =
        crate::fuel::after_homes::weighed(rules, place, building_index, date.year, &base_prices)?;
    let answered = spare.map(|spare| {
        let mut answered = building.clone();
        crate::fuel::after_homes::set_weighed(&mut answered, Some(spare));
        answered
    });
    let recipes = SignedFraction::from_rational(&crate::recipe::yearly_business_value(
        rules,
        def,
        answered.as_ref().unwrap_or(building),
        date.year,
        date.month,
        &base_prices,
        &context,
    )?);
    if recipes.negative {
        herd_loss = herd_loss.add(&recipes.magnitude);
    } else {
        total = total.add(&recipes.magnitude);
    }
    for record in &building.level_records {
        let method = def
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("business.method".into(), "invalid method"))?;
        let growth = monthly_herding_value(
            rules,
            def,
            &base_prices,
            method,
            record.ground.as_deref(),
            &building.recipe_state.conditions,
        )?;
        let yearly = growth.magnitude.mul(&Fraction::integer(12));
        if growth.negative {
            herd_loss = herd_loss.add(&yearly);
        } else {
            total = total.add(&yearly);
        }
        let units = method_units(
            rules,
            def,
            method,
            record.ground.as_deref(),
            quality,
            &place.waters,
            Span::Year,
        )?;
        for (quantity, good) in units.iter().zip(&rules.goods) {
            total =
                total.add(&quantity.mul(&Fraction::integer(u128::from(good.base_price) * 1000)));
        }
    }
    let products = herd_output(
        rules,
        place,
        building,
        def,
        &building.herds,
        Some(&Fraction::integer(1000)),
    )?;
    for (quantity, good) in products.iter().zip(&rules.goods) {
        total = total.add(&quantity.mul(&Fraction::integer(u128::from(good.base_price) * 1000)));
    }
    for (species, heads) in rules.herd_species.iter().zip(&building.herds) {
        let good = rules
            .goods
            .iter()
            .find(|good| good.id == species.animal)
            .ok_or_else(|| {
                missing_data(format!("goods.{}", species.animal), "missing animal good")
            })?;
        total = total.add(&amount(
            &[u128::from(*heads), u128::from(good.base_price), 1000],
            &[1],
        ));
    }
    let maintenance = crate::building_condition::forecast_annual_maintenance_cost(
        rules,
        def,
        building,
        &base_prices,
    )?;
    herd_loss = herd_loss.add(&SignedFraction::from_rational(&maintenance).magnitude);
    total = total.saturating_sub(&herd_loss);
    u64::try_from(
        total
            .numerator
            .divmod(&total.denominator)
            .0
            .to_u128()
            .ok_or_else(|| missing_data("business.value".into(), "value exceeds u128"))?,
    )
    .map_err(|_| missing_data("business.value".into(), "value exceeds u64"))
}

/// The output that a herd has by itself: none of any good.
///
/// # Errors
/// Never fails: the forecasts that call it share one fallible form.
pub fn herd_output(
    rules: &Rules,
    _place: &PlaceState,
    _building: &BuildingState,
    _def: &BuildingType,
    _heads: &[u64],
    _candidate_factor: Option<&Fraction>,
) -> Result<Vec<Fraction>, DataError> {
    Ok(vec![Fraction::integer(0); rules.goods.len()])
}
