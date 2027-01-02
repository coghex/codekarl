//! Monthly method values, crew factors, inputs and upkeep reserves.

use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

use crate::{
    BuildingState, BuildingType, DataError, LevelRecord, Method, PlaceState, PopState, Rules,
    bigint::Big,
    building_job_pools,
    forecast::crew_staffing::{crew_production_staffing, scale_fraction},
    forecast::joint_projection::{MonthOutputRows, look_month_output},
    fractions::{Fraction, SignedFraction, amount, as_rational},
    herd_supplies, method_suitability_pm, missing_data,
    wage_offers::paid_share,
};

/// What a level makes in a month, at the prices.
///
/// # Errors
/// Returns an error if the level does not fit the rules, or a good has no price.
#[expect(
    clippy::too_many_arguments,
    reason = "A standing level is valued against its place and month"
)]
pub fn monthly_level_value(
    rules: &Rules,
    def: &BuildingType,
    prices: &[u64],
    method: &Method,
    ground: Option<&str>,
    month: u8,
    quality: &crate::FarmlandQuality,
    waters: &crate::PlaceWaters,
    crew: Option<(&CrewFactors, &LevelRecord)>,
) -> Result<Fraction, DataError> {
    let units = method_units(
        rules,
        def,
        method,
        ground,
        quality,
        waters,
        Span::Month(month),
    )?;
    let mut sum = Fraction::integer(0);
    for (index, quantity) in units.iter().enumerate() {
        if quantity.numerator == Big::default() {
            continue;
        }
        let price = *prices
            .get(index)
            .ok_or_else(|| missing_data("wages.prices".into(), "missing price"))?;
        let mut value = quantity.mul(&Fraction::integer(u128::from(price)));
        // Each good is made by its own job, at that crew's factor (CK-459 §2.4).
        if let (Some((crew, record)), Some(good)) = (crew, rules.goods.get(index)) {
            value = value.mul(&crew.good_factor(method, &good.id, record));
        }
        sum = sum.add(&value);
    }
    Ok(sum)
}

/// The output factor of each job's standing crew over a full pool (CK-459 §2.4): its present workers at their own cells'
/// factor and every open place at one (an estimated hire), as the offers and the pause decision value a level at full staffing.
pub struct CrewFactors {
    by_job: BTreeMap<String, ExactRatio>,
}

impl CrewFactors {
    /// The factors of the workers that a building has.
    ///
    /// # Errors
    /// Returns an error if the workers do not fit the building.
    pub fn of(
        rules: &Rules,
        pops: &[PopState],
        building: &BuildingState,
        def: &BuildingType,
    ) -> Result<Self, DataError> {
        crate::to_order::refuse_real(def, &building.level_records);
        let pools = building_job_pools(def, building)?;
        let staffed = crew_production_staffing(rules, pops, building, &pools, true)?;
        let by_job = pools
            .into_iter()
            .zip(staffed)
            .filter(|(pool, _)| !pool.job.manager && pool.places > 0)
            .map(|(pool, staffed)| (pool.job.id, staffed / ExactRatio::from(pool.places)))
            .collect();
        Ok(Self { by_job })
    }

    /// The factor of the job that makes `good` on a level of `method`; where no one job does, the places-weighted mean of its
    /// jobs'. A level held by its boat makes no more with a strong crew (CK-740).
    #[must_use]
    pub fn good_factor(&self, method: &Method, good: &str, record: &LevelRecord) -> Fraction {
        let factor = self.crew_factor(method, good, record);
        let one = Fraction::integer(1);
        if record.held_by_boat() && factor.cmp(&one) == std::cmp::Ordering::Greater {
            one
        } else {
            factor
        }
    }

    fn crew_factor(&self, method: &Method, good: &str, record: &LevelRecord) -> Fraction {
        let one = || Fraction::integer(1);
        if let Some(job) = method.made_by.get(good) {
            return self
                .by_job
                .get(job.as_str())
                .map_or_else(one, scale_fraction);
        }
        let mut sum = Fraction::integer(0);
        let mut places = 0_u128;
        for job in &method.jobs {
            let weight = u128::from(record.places_of(job.places));
            if let Some(factor) = self.by_job.get(job.id.as_str()) {
                sum = sum.add(&scale_fraction(factor).mul(&Fraction::integer(weight)));
                places += weight;
            }
        }
        if places == 0 {
            one()
        } else {
            sum.mul(&Fraction::ratio(1, places))
        }
    }
}

/// The span a method's units are projected over.
#[derive(Clone, Copy)]
pub enum Span {
    /// A mature year.
    Year,
    /// One month, the numbered one: a growing method's twelfth of its year, any other method's season share.
    Month(u8),
}

/// The units of each good one standing level makes over a span at full staffing and maturity: its annual output on its ground and its
/// fixed by-products (CK-495: brushwood, which no ground, fertility or water changes and which keeps its season on a growing method),
/// and the goods made of the weight of its grain (straw). A good no job of the method makes counts for nothing.
///
/// # Errors
/// Returns an error if the building or its method does not fit the rules, or a total overflows.
pub fn method_units(
    rules: &Rules,
    def: &BuildingType,
    method: &Method,
    ground: Option<&str>,
    quality: &crate::FarmlandQuality,
    waters: &crate::PlaceWaters,
    span: Span,
) -> Result<Vec<Fraction>, DataError> {
    let mut units = vec![Fraction::integer(0); rules.goods.len()];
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
        if herd_supplies(rules, def, good) {
            continue;
        }
        let has_maker = method.jobs.iter().any(|job| {
            job.places > 0
                && method
                    .made_by
                    .get(good)
                    .map_or(!job.manager, |id| *id == job.id)
        });
        if !has_maker {
            continue;
        }
        let idx = rules
            .goods
            .iter()
            .position(|item| item.id == *good)
            .ok_or_else(|| missing_data(format!("goods.{good}"), "missing good"))?;
        let (suitability, q, reference) = if fixed {
            (1000, 1, 1)
        } else if method.resource == "usable_land" {
            (
                method_suitability_pm(rules, def, method, good, ground),
                quality.on(ground),
                rules.fertility_reference_pm,
            )
        } else {
            (
                method_suitability_pm(rules, def, method, good, ground),
                1,
                1,
            )
        };
        if reference == 0 {
            return Err(missing_data(
                "fertility_reference_pm".into(),
                "zero denominator",
            ));
        }
        let (season, divisor) = match span {
            Span::Year => (1_u128, 1_u128),
            Span::Month(_) if method.grows && !fixed => (1, 12),
            Span::Month(month) => {
                let key = crate::production_season(method, good);
                let season = rules
                    .seasons
                    .get(key)
                    .ok_or_else(|| missing_data(format!("seasons.{key}"), "missing season"))?;
                (u128::from(season[usize::from(month - 1)]), 1000)
            }
        };
        let (annual_numerator, annual_denominator) = if fixed {
            (u128::from(*annual), 1)
        } else {
            crate::water::annual_mean(&method.id, good, *annual, waters)
        };
        units[idx] = units[idx].add(&amount(
            &[
                annual_numerator,
                u128::from(suitability),
                u128::from(q),
                season,
            ],
            &[1000, u128::from(reference), divisor, annual_denominator],
        ));
    }
    add_weight_byproducts(rules, method, &mut units)?;
    Ok(units)
}

/// What a level of a method makes in a month at full staffing, at the prices.
///
/// # Errors
/// Returns an error if the method does not fit the rules, or a good has no price.
#[expect(
    clippy::too_many_arguments,
    reason = "Business projections use the same normal output valuation as wage offers."
)]
pub fn normal_forecast_value(
    rules: &Rules,
    def: &BuildingType,
    prices: &[u64],
    method: &Method,
    ground: Option<&str>,
    month: u8,
    quality: &crate::FarmlandQuality,
    waters: &crate::PlaceWaters,
) -> Result<ExactRatio, DataError> {
    Ok(as_rational(&monthly_level_value(
        rules, def, prices, method, ground, month, quality, waters, None,
    )?))
}

/// Signed full-staffing herd growth value of one standing record per month, for a herd in the condition of the building's.
///
/// # Errors
/// Returns an error if the building or its method does not fit the rules, or a total overflows.
pub(crate) fn monthly_herding_value(
    rules: &Rules,
    def: &BuildingType,
    prices: &[u64],
    method: &Method,
    ground: Option<&str>,
    conditions: &crate::herd_condition::Conditions,
) -> Result<SignedFraction, DataError> {
    let Some(name) = &method.herding else {
        return Ok(SignedFraction::difference(
            &Fraction::integer(0),
            &Fraction::integer(0),
        ));
    };
    let (index, species) = rules
        .herd_species
        .iter()
        .enumerate()
        .find(|(_, species)| species.animal == *name)
        .ok_or_else(|| missing_data("herds.value".into(), "unknown species"))?;
    let net = crate::herd_condition::net_births(species, conditions.points(index));
    let room = def
        .herds
        .get(name)
        .ok_or_else(|| missing_data("herds.value".into(), "species not kept"))?
        .maximum;
    let grazing = ground
        .and_then(|terrain| rules.grazing.get(terrain))
        .and_then(|values| values.get(name))
        .copied()
        .unwrap_or(0);
    let good = rules
        .goods
        .iter()
        .position(|good| good.id == *name)
        .ok_or_else(|| missing_data("herds.value".into(), "animal price missing"))?;
    let price = *prices
        .get(good)
        .ok_or_else(|| missing_data("herds.value".into(), "animal price missing"))?;
    let price = crate::herd_condition::worth(price, conditions.points(index));
    let magnitude = amount(
        &[
            u128::from(room),
            u128::from(grazing),
            7,
            net.unsigned_abs(),
            u128::from(price),
        ],
        &[1000, 10, 1_000_000, 12],
    );
    Ok(SignedFraction {
        negative: net < 0 && magnitude.numerator != Big::default(),
        magnitude,
    })
}

/// Whether each good goes into a recipe of the building's levels.
#[must_use]
pub(crate) fn needed_raw_goods(
    rules: &Rules,
    definition: &BuildingType,
    source: &BuildingState,
) -> Vec<bool> {
    crate::to_order::refuse_real(definition, &source.level_records);
    let needed = |good: &crate::Good| {
        source
            .level_records
            .iter()
            .filter_map(|record| definition.methods.get(record.method as usize))
            .flat_map(|method| &method.recipes)
            .any(|recipe| {
                let inputs = std::iter::once(&recipe.input)
                    .chain(recipe.extra_inputs.iter().map(|item| &item.input));
                inputs.into_iter().any(|input| match input {
                    crate::RecipeInput::Good(id) => id == &good.id,
                    crate::RecipeInput::Class(id) => good.category_supplied(id, 1) > 0,
                    _ => false,
                })
            })
    };
    rules.goods.iter().map(needed).collect()
}

fn receive_primed_raw(
    rules: &Rules,
    source: &mut BuildingState,
    needed: &[bool],
    raw: &[Fraction],
) -> Result<(), DataError> {
    for (index, amount) in raw.iter().enumerate() {
        if !needed[index] {
            continue;
        }
        let units = amount
            .numerator
            .divmod(&amount.denominator)
            .0
            .to_u128()
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| missing_data("recipe.forecast".into(), "raw output overflow"))?;
        if units == 0 {
            continue;
        }
        receive_forecast(rules, source, index, units)?;
    }
    Ok(())
}

/// Put units into the store of a forecast's building, as far as it has room; what it has no room for is returned.
pub(crate) fn receive_forecast(
    rules: &Rules,
    source: &mut BuildingState,
    good: usize,
    units: u64,
) -> Result<u64, DataError> {
    if source.storehouse_accounts.is_some() {
        crate::receive_storehouse(rules, source, None, good, units)
    } else {
        crate::receive_building(rules, source, good, units)
    }
}

/// Put the raw goods that the levels make in a month into the stock of a forecast, for its recipes.
///
/// # Errors
/// Returns an error if the levels or the stock do not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "Priming uses the same frozen monthly output inputs and table as the look."
)]
pub(crate) fn prime_forecast_raw_cached<'a>(
    rules: &Rules,
    place: &PlaceState,
    definition: &BuildingType,
    records: &'a [LevelRecord],
    source: &mut BuildingState,
    month: u8,
    quality: &crate::FarmlandQuality,
    pools: &[crate::JobPool],
    staffed: &[ExactRatio],
    manager: u64,
    prices: &[u64],
    needed: &[bool],
    rows: &mut MonthOutputRows<'a>,
) -> Result<(), DataError> {
    if !needed.iter().any(|value| *value) {
        return Ok(());
    }
    let mut raw = vec![Fraction::integer(0); rules.goods.len()];
    // Every active record is evaluated in order, including outputs that no
    // recipe needs. All output checks still precede the first receipt.
    for record in records.iter().filter(|record| !record.paused) {
        let count = record.paydays.saturating_add(1).min(13);
        let index = rows.get_or_compute(record, count, prices, || {
            look_month_output(
                rules, place, definition, record, pools, staffed, manager, month, quality, count,
            )
        })?;
        for (good, amount) in &rows.row(index).sparse {
            raw[*good] = raw[*good].add(amount);
        }
    }
    receive_primed_raw(rules, source, needed, &raw)
}

// Make this month's own raw goods available to a forecast recipe, without
// adding them to the real building. They are still valued by their producing
// levels separately; opening them remains a cost to the consuming recipe.
///
/// `staffing` gives the look's own pools and production staffing: the raw output primed is then that crew's, from the levels
/// that are active in the projection (CK-459 §2.4, CK-519 §9). The monthly wage and pause projection passes `None` and primes
/// from a full pool with every level standing.
///
/// # Errors
/// Returns an error if the place does not fit the rules, or a total overflows.
pub fn prime_forecast_raw(
    rules: &Rules,
    place: &PlaceState,
    definition: &BuildingType,
    source: &mut BuildingState,
    month: u8,
    quality: &crate::FarmlandQuality,
    staffing: Option<(&[crate::JobPool], &[ExactRatio], u64)>,
) -> Result<(), DataError> {
    let needed = needed_raw_goods(rules, definition, source);
    if !needed.iter().any(|value| *value) {
        return Ok(());
    }
    let mut projected = source.clone();
    // The look passes its own side's nominal manager factor with its crew (a vacant prior costs the building's penalty); the
    // monthly full-pool projection assumes a full manager.
    let (pools, staffed, manager) = if let Some((pools, staffed, manager)) = staffing {
        (pools.to_vec(), staffed.to_vec(), manager)
    } else {
        for record in &mut projected.level_records {
            record.paused = false;
        }
        let pools = building_job_pools(definition, &projected)?;
        let staffed = crew_production_staffing(rules, &place.pops, &projected, &pools, true)?;
        (pools, staffed, 1000)
    };
    let mut raw = vec![Fraction::integer(0); rules.goods.len()];
    for record in projected
        .level_records
        .iter()
        .filter(|record| staffing.is_none() || !record.paused)
    {
        let count = record.paydays.saturating_add(1).min(13);
        let output = look_month_output(
            rules, place, definition, record, &pools, &staffed, manager, month, quality, count,
        )?;
        for (sum, amount) in raw.iter_mut().zip(output) {
            *sum = sum.add(&amount);
        }
    }
    receive_primed_raw(rules, source, &needed, &raw)
}

/// What a level's recipes, upkeep and tools add to its month beside the value it makes.
pub(crate) struct LevelForecast {
    /// The recipes' margin less the bill for upkeep and tools, and less what their lack takes off the recipes.
    rest: ExactRatio,
    /// What the lack of upkeep and tools takes off the value the level makes itself, at the place's own land.
    loss: ExactRatio,
}

impl LevelForecast {
    /// At the full month, as the wage offers value a level.
    pub(crate) fn full(&self) -> ExactRatio {
        &self.rest - &self.loss
    }

    /// At the part of the month that a level of this distance factor brings home: what is not made is not lost (CK-748).
    pub(crate) fn at(&self, factor_pm: u16) -> ExactRatio {
        &self.rest - &self.loss * ExactRatio::from_signed(i128::from(factor_pm), 1000)
    }
}

/// Each level's forecast at its own distance factor, for the pause decision and the rank of its jobs.
///
/// # Errors
/// Returns an error if the place does not fit the rules, or a total overflows.
pub fn monthly_forecast_values(
    rules: &Rules,
    place: &PlaceState,
    building_index: usize,
    def: &BuildingType,
    month: u8,
    month_days: u64,
    quality: &crate::FarmlandQuality,
) -> Result<Vec<ExactRatio>, DataError> {
    let def = crate::to_order::judging_type(rules, def);
    let rules = crate::to_order::judging(rules);
    let zero_reserve = vec![0; rules.goods.len()];
    let forecasts = monthly_level_forecasts(
        rules,
        place,
        building_index,
        def,
        month,
        month_days,
        quality,
        &zero_reserve,
    )?;
    Ok(at_their_distance(
        &forecasts,
        &place.buildings[building_index],
    ))
}

/// The forecasts of a building's levels, each at its own distance factor.
pub(crate) fn at_their_distance(
    forecasts: &[LevelForecast],
    building: &BuildingState,
) -> Vec<ExactRatio> {
    forecasts
        .iter()
        .zip(&building.level_records)
        .map(|(forecast, record)| forecast.at(record.ore_factor_pm))
        .collect()
}

#[expect(
    clippy::too_many_arguments,
    reason = "The forecast shares one recipe and upkeep allocation."
)]
pub(crate) fn monthly_level_forecasts(
    rules: &Rules,
    place: &PlaceState,
    building_index: usize,
    def: &BuildingType,
    month: u8,
    month_days: u64,
    quality: &crate::FarmlandQuality,
    reserved: &[u64],
) -> Result<Vec<LevelForecast>, DataError> {
    let prices = &place.prices_milli;
    // A boiler's month ahead burns what its building can spare today (CK-809).
    let year = place.supply_year.max(1);
    let mut source = crate::fuel::after_homes::asked(rules, place, building_index, year, prices)?
        .unwrap_or_else(|| place.buildings[building_index].clone());
    crate::upkeep::protect_forecast_reserves(rules, &mut source, reserved)?;
    prime_forecast_raw(rules, place, def, &mut source, month, quality, None)?;
    // The incumbent crew produces at its own cells' factor and an open place at one (CK-459 §2.4); upkeep keeps nominal days.
    let production = crew_production_staffing(
        rules,
        &place.pops,
        &source,
        &crate::standing_job_pools(def, &source)?,
        true,
    )?;
    let project = |tools: Option<&[ExactRatio]>, cutting: Option<&[ExactRatio]>| {
        crate::recipe::monthly_projection_with_tools(
            rules,
            def,
            &source,
            month,
            month_days,
            prices,
            Some(&production),
            tools,
            cutting,
        )
    };
    let upkeep = |projection: &mut crate::recipe::MonthlyRecipeProjection,
                  full: Option<&[LevelGross]>| {
        projected_upkeep(
            rules,
            place,
            building_index,
            def,
            month,
            month_days,
            quality,
            projection,
            full,
        )
    };
    let mut projection = project(None, None)?;
    let (mut gross_by_level, mut forecast) = upkeep(&mut projection, None)?;
    if crate::is_craft_workshop(&source.kind)
        && forecast
            .tools
            .iter()
            .any(|factor| *factor != ExactRatio::ONE)
    {
        // Missing tools slow a workshop, so it uses less material too (CK-657).
        projection = project(Some(&forecast.tools), None)?;
        (gross_by_level, forecast) = upkeep(&mut projection, None)?;
        forecast.without_tools();
    } else if forecast.slows(&projection.cuts) {
        // A butcher short of tools cuts more slowly, so he takes fewer animals. His tools stay as they were chosen (CK-783).
        projection = project(None, Some(&forecast.cutting))?;
        (gross_by_level, forecast) = upkeep(&mut projection, Some(&gross_by_level))?;
    }
    Ok(projection
        .values
        .into_iter()
        .enumerate()
        .map(|(index, margin)| {
            let lacking = ExactRatio::ONE - &forecast.factors[index];
            let gross = &gross_by_level[index];
            let uncut = &gross.recipes - &gross.cuts;
            LevelForecast {
                rest: margin
                    - uncut * &lacking
                    - &gross.cuts * (ExactRatio::ONE - &forecast.others[index])
                    - &forecast.costs[index],
                loss: &gross.own * &lacking,
            }
        })
        .collect())
}

/// A level's gross value in a projected month: what it makes itself and what its recipes make.
struct LevelGross {
    own: ExactRatio,
    recipes: ExactRatio,
    /// The part of `recipes` that comes from cutting carcasses.
    cuts: ExactRatio,
}

impl LevelGross {
    fn all(&self) -> ExactRatio {
        &self.own + &self.recipes
    }
}

/// Each level's gross value in the projected month, and the upkeep and tools that it would get. The tools are chosen by the
/// value of the `full` work, which is the projection's own if none is given.
#[expect(
    clippy::too_many_arguments,
    reason = "The upkeep reads the same frozen month as the projection."
)]
fn projected_upkeep(
    rules: &Rules,
    place: &PlaceState,
    building_index: usize,
    def: &BuildingType,
    month: u8,
    month_days: u64,
    quality: &crate::FarmlandQuality,
    projection: &mut crate::recipe::MonthlyRecipeProjection,
    full: Option<&[LevelGross]>,
) -> Result<(Vec<LevelGross>, crate::upkeep::ForecastMonthUpkeep), DataError> {
    let prices = &place.prices_milli;
    let good_indices: std::collections::HashMap<&str, usize> = rules
        .goods
        .iter()
        .enumerate()
        .map(|(index, good)| (good.id.as_str(), index))
        .collect();
    let year = place.supply_year;
    let year_days = if ck_sim::days_in_month(year, 2)
        .map_err(|error| missing_data("upkeep.forecast".into(), &error.to_string()))?
        == 29
    {
        366
    } else {
        365
    };
    let mut needs = crate::upkeep::schedule_levels_exact(
        def,
        &mut projection.projected,
        &projection.pools,
        &projection.staffed,
        crate::upkeep::Period {
            day_scale: 1,
            month_days,
            year_days,
            closes_year: month == 12,
        },
    )?;
    needs.extend(crate::upkeep::container_needs(
        def,
        &projection.projected,
        &projection.nominal,
    )?);
    // The shortage operates on the same strength-adjusted per-good gross the raw output is valued at (CK-459 §2.4); worker and
    // crew needs stay on the nominal days.
    let crew = CrewFactors::of(rules, &place.pops, &place.buildings[building_index], def)?;
    let mut gross_by_level = Vec::with_capacity(projection.projected.level_records.len());
    for (index, record) in projection.projected.level_records.iter().enumerate() {
        let method = def
            .methods
            .get(record.method as usize)
            .ok_or_else(|| missing_data("upkeep.forecast".into(), "unknown method"))?;
        let own = as_rational(&monthly_level_value(
            rules,
            def,
            prices,
            method,
            record.ground.as_deref(),
            month,
            quality,
            &place.waters,
            Some((&crew, record)),
        )?);
        let worth_of = |goods: &BTreeMap<String, ExactRatio>| {
            goods
                .iter()
                .try_fold(ExactRatio::ZERO, |sum, (id, amount)| {
                    let good = *good_indices
                        .get(id.as_str())
                        .ok_or_else(|| missing_data("upkeep.forecast".into(), "unknown output"))?;
                    Ok::<_, DataError>(sum + amount * ExactRatio::from(prices[good]))
                })
        };
        gross_by_level.push(LevelGross {
            own,
            recipes: worth_of(&projection.nominal[index])?,
            cuts: worth_of(&projection.cuts[index])?,
        });
    }
    let totals = full
        .unwrap_or(&gross_by_level)
        .iter()
        .map(LevelGross::all)
        .collect::<Vec<_>>();
    let uses = crate::upkeep::ToolUse::forecast(
        rules,
        def,
        &projection.projected,
        &projection.pools,
        &projection.staffed,
    )?;
    let forecast = crate::upkeep::forecast_month_upkeep(
        rules,
        prices,
        &mut projection.projected,
        &needs,
        &totals,
        &uses,
        month,
    )?;
    Ok((gross_by_level, forecast))
}

/// What a level earns its owners in a month: its output at the prices with the gain or loss of its herd, less the wages that they pay.
///
/// # Errors
/// Returns an error if the level or its workers do not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "The decision uses one frozen building, ownership and price snapshot."
)]
pub fn monthly_level_profit(
    rules: &Rules,
    pops: &[PopState],
    prices: &[u64],
    building: &BuildingState,
    def: &BuildingType,
    record: &LevelRecord,
    owners: &[u64],
    month: u8,
    quality: &crate::FarmlandQuality,
    waters: &crate::PlaceWaters,
) -> Result<SignedFraction, DataError> {
    let method = def
        .methods
        .get(record.method as usize)
        .ok_or_else(|| missing_data("pause.method".into(), "unknown method"))?;
    // The standing crew produces at its own cells' factor, an open place at one (CK-459 §2.4).
    let crew = CrewFactors::of(rules, pops, building, def)?;
    // A level on ground beyond the place's land brings home its factor's part, and pays its workers in full (CK-748).
    let mut value = monthly_level_value(
        rules,
        def,
        prices,
        method,
        record.ground.as_deref(),
        month,
        quality,
        waters,
        Some((&crew, record)),
    )?
    .mul(&Fraction::ratio(u128::from(record.ore_factor_pm), 1000));
    let herd = monthly_herding_value(
        rules,
        def,
        prices,
        method,
        record.ground.as_deref(),
        &building.recipe_state.conditions,
    )?;
    let mut wages = Fraction::integer(0);
    if herd.negative {
        wages = wages.add(&herd.magnitude);
    } else {
        value = value.add(&herd.magnitude);
    }
    for job in &method.jobs {
        let offer = building
            .wage_offers
            .get(&job.id)
            .copied()
            .ok_or_else(|| missing_data("pause.offer".into(), "missing committed offer"))?;
        let cost = Fraction::integer(u128::from(record.places_of(job.places)) * u128::from(offer))
            .mul(&paid_share(pops, building, job, owners));
        wages = wages.add(&cost);
    }
    Ok(SignedFraction::difference(&value, &wages))
}

/// The goods a method makes of the weight of the grain it harvests (CK-495: straw), added to the values of its output: the weight of each
/// grain's value at the ratio, in units of the good.
///
/// # Errors
/// Returns an error if a good is not in the rules, or a total overflows.
pub fn add_weight_byproducts(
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
