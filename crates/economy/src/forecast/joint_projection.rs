//! Joint annual forecasts, input carries and monthly output.

use ck_sim::exact_ratio::ExactRatio;
use std::collections::{BTreeMap, HashMap};

use crate::{
    BuildingState, BuildingType, DataError, LevelRecord, PlaceState, Rules, building_job_pools,
    forecast::allocations::Allocations,
    forecast::crew_staffing::crew_production_staffing,
    forecast::monthly_forecasts::{
        add_weight_byproducts, needed_raw_goods, prime_forecast_raw_cached,
    },
    fractions::{Fraction, SignedFraction, amount},
    herd_supplies, manager_factor, method_suitability_pm, missing_data, pool_staffing,
};

/// What a building makes, uses and loses in a forecast year of all its levels together.
#[derive(Clone)]
pub struct JointProjection {
    /// What the year makes of each good.
    pub output: Vec<Fraction>,
    /// The part of `output` that comes from cutting carcasses. It is worth its price whether ordered or not (CK-783).
    pub cut: Vec<Fraction>,
    /// What the year fails to make of each good for want of upkeep, as if all levels were full grown.
    pub lost_mature: Vec<Fraction>,
    /// The same by level.
    pub lost_mature_by_level: Vec<Vec<Fraction>>,
    /// What the year fails to make of each good for want of upkeep, at the age that the levels have.
    pub lost_ramped: Vec<Fraction>,
    /// The same by level.
    pub lost_ramped_by_level: Vec<Vec<Fraction>>,
    /// What the year uses, in money.
    pub debit: Fraction,
    /// The heat burnt by work on spare fuel (CK-809).
    pub burnt_heat: Fraction,
    /// The whole units of each good that the recipes took from the building's stock, which `debit` holds at their prices.
    pub used: Vec<u64>,
    /// The salted meat that it made, and the most that it had made at any time (CK-835).
    pub salting: crate::salting::Forecast,
    /// The goods that recipes both made and used up within the building, which `output` leaves out.
    pub used_as_made: Vec<bool>,
    /// What the heads born are worth above those that die.
    pub growth: SignedFraction,
    /// The summed tool need the projection scheduled, which follows the nominal staffed days (CK-459 §2.4).
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) tool_need: ExactRatio,
}

impl JointProjection {
    /// The tool need that the projection scheduled, for the tests of the crates above.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn tool_need(&self) -> &ExactRatio {
        &self.tool_need
    }
}

/// What a forecast year knows of the place around the building.
pub struct LookUpkeep<'a> {
    /// The place as it stands.
    /// The place as it stands.
    /// The place as it stands.
    pub place: &'a PlaceState,
    /// How good the land of the place is.
    /// How good the land of the place is.
    /// How good the land of the place is.
    pub quality: &'a crate::FarmlandQuality,
    /// What is reserved of the building's stock, by good.
    /// What is reserved of the building's stock, by good.
    /// What is reserved of the building's stock, by good.
    pub reserved: &'a [u64],
    /// What the other buildings have to spare of each good for this building's work; empty where a forecast receives nothing.
    pub spare: &'a [Fraction],
    /// The pounds of salted meat that the building may make in the year (CK-835). `None` for a forecast that goes by no orders.
    pub salting: Option<&'a ExactRatio>,
}

/// Carry only nonzero quantities, in the original rules order.
#[must_use]
pub fn sparse_output(row: Vec<Fraction>) -> Vec<(usize, Fraction)> {
    row.into_iter()
        .enumerate()
        .filter(|(_, amount)| !amount.numerator.is_zero())
        .collect()
}

/// What a month's output is worth at the prices.
#[must_use]
pub fn raw_gross(row: &[(usize, Fraction)], prices: &[u64]) -> ExactRatio {
    row.iter()
        .filter_map(|(good, amount)| prices.get(*good).map(|price| (amount, *price)))
        .fold(ExactRatio::ZERO, |sum, (amount, price)| {
            sum + amount.to_exact_ratio() * ExactRatio::from(price)
        })
}

// All other look inputs, including the month and prices, are fixed while
// this table lives. Ground strings are borrowed from the immutable source building.
#[derive(PartialEq, Eq)]
struct MonthOutputKey<'a> {
    method: u32,
    ground: Option<&'a str>,
    paused: bool,
    ore_factor_pm: u16,
    /// Such a level's output stops at a full crew, so another with its factor makes another row (CK-740).
    held_by_boat: bool,
    count: u8,
}

impl MonthOutputKey<'_> {
    #[inline]
    fn matches(&self, record: &LevelRecord, count: u8) -> bool {
        self.method == record.method
            && self.count == count
            && self.paused == record.paused
            && self.ore_factor_pm == record.ore_factor_pm
            && self.held_by_boat == record.held_by_boat()
            && self.ground == record.ground.as_deref()
    }
}

/// The output of a level in a month.
pub struct MonthOutput {
    /// How much of each good that it makes.
    pub(crate) sparse: Vec<(usize, Fraction)>,
    /// What it is worth.
    pub(crate) gross: ExactRatio,
}

impl MonthOutput {
    /// How much of each good that it makes, for the tests of the crates above.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn sparse(&self) -> &[(usize, Fraction)] {
        &self.sparse
    }

    /// What it is worth, for the tests of the crates above.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn gross(&self) -> ExactRatio {
        self.gross.clone()
    }
}

/// The months' output that a look has worked out, kept for the other levels like it.
#[derive(Default)]
pub struct MonthOutputRows<'a> {
    entries: Vec<(MonthOutputKey<'a>, MonthOutput)>,
}

impl<'a> MonthOutputRows<'a> {
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    /// The row of a record's output, worked out if no level like it has one.
    ///
    /// # Errors
    /// Returns an error if the output cannot be worked out.
    pub fn get_or_compute(
        &mut self,
        record: &'a LevelRecord,
        count: u8,
        prices: &[u64],
        compute: impl FnOnce() -> Result<Vec<Fraction>, DataError>,
    ) -> Result<usize, DataError> {
        self.get_or_compute_with_ground(record, record.ground.as_deref(), count, prices, compute)
    }

    pub(crate) fn get_or_compute_with_ground(
        &mut self,
        record: &LevelRecord,
        ground: Option<&'a str>,
        count: u8,
        prices: &[u64],
        compute: impl FnOnce() -> Result<Vec<Fraction>, DataError>,
    ) -> Result<usize, DataError> {
        debug_assert_eq!(record.ground.as_deref(), ground);
        if let Some(index) = self
            .entries
            .iter()
            .position(|(key, _)| key.matches(record, count))
        {
            return Ok(index);
        }
        let sparse = sparse_output(compute()?);
        let gross = raw_gross(&sparse, prices);
        let key = MonthOutputKey {
            method: record.method,
            ground,
            paused: record.paused,
            ore_factor_pm: record.ore_factor_pm,
            held_by_boat: record.held_by_boat(),
            count,
        };
        let index = self.entries.len();
        self.entries.push((key, MonthOutput { sparse, gross }));
        Ok(index)
    }

    /// A row by its index.
    #[must_use]
    pub fn row(&self, index: usize) -> &MonthOutput {
        &self.entries[index].1
    }
}

fn accumulate_loss(
    row: &[(usize, Fraction)],
    factor: &Fraction,
    total: &mut [Fraction],
    level: &mut [Fraction],
) {
    for (good, amount) in row {
        let loss = amount.mul(factor);
        total[*good] = total[*good].add(&loss);
        level[*good] = level[*good].add(&loss);
    }
}

/// What one level makes in a month, by good, at the staffing that is given.
///
/// # Errors
/// Returns an error if the level, its method or its season does not fit the rules.
#[expect(
    clippy::too_many_arguments,
    reason = "A look month uses the frozen candidate's staffing and level maturity."
)]
pub fn look_month_output(
    rules: &Rules,
    place: &PlaceState,
    def: &BuildingType,
    record: &LevelRecord,
    pools: &[crate::JobPool],
    staffed: &[ExactRatio],
    manager: u64,
    month: u8,
    quality: &crate::FarmlandQuality,
    count: u8,
) -> Result<Vec<Fraction>, DataError> {
    crate::to_order::refuse_real(def, std::slice::from_ref(record));
    let mut values = vec![Fraction::integer(0); rules.goods.len()];
    let method = def
        .methods
        .get(record.method as usize)
        .ok_or_else(|| missing_data("look.upkeep".into(), "unknown method"))?;
    if record.paused {
        return Ok(values);
    }
    // The annual output, then the fixed by-products (CK-495), which an upkeep shortage reduces with the rest of the level's output.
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
        let index = rules
            .goods
            .iter()
            .position(|item| item.id == *good)
            .ok_or_else(|| missing_data("look.upkeep".into(), "unknown output"))?;
        let selected = method.made_by.get(good);
        let mut workers = ExactRatio::ZERO;
        let mut places = 0_u64;
        for (pool, count) in pools.iter().zip(staffed) {
            if selected.map_or(!pool.job.manager, |id| *id == pool.job.id) {
                workers += count;
                places = places
                    .checked_add(pool.places)
                    .ok_or_else(|| missing_data("look.upkeep".into(), "capacity overflow"))?;
            }
        }
        if places == 0 {
            continue;
        }
        if record.held_by_boat() {
            workers = workers.min(ExactRatio::from(places));
        }
        let key = crate::production_season(method, good);
        let share = *rules
            .seasons
            .get(key)
            .and_then(|values| values.get(usize::from(month - 1)))
            .ok_or_else(|| missing_data("look.upkeep".into(), "missing output season"))?;
        let suitability = if fixed {
            1000
        } else {
            method_suitability_pm(rules, def, method, good, record.ground.as_deref())
        };
        let (q, reference) = if method.resource == "usable_land" && !fixed {
            (
                quality.on(record.ground.as_deref()),
                rules.fertility_reference_pm,
            )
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
                u128::from(q),
                u128::from(count.saturating_sub(1)),
                u128::from(share),
            ],
            &[
                1000,
                u128::from(places),
                1000,
                u128::from(reference),
                12,
                1000,
                annual_denominator,
            ],
        )
        .mul(&SignedFraction::from_rational(&workers).magnitude)
        .mul(&Fraction::integer(u128::from(manager)));
    }
    add_weight_byproducts(rules, method, &mut values)?;
    if record.ore_factor_pm != 1000 {
        let carry = Fraction::ratio(u128::from(record.ore_factor_pm), 1000);
        for value in &mut values {
            *value = value.mul(&carry);
        }
    }
    Ok(values)
}

/// One month of a joint forecast, with all that its two settlements share.
struct LookMonth<'a, 'src> {
    rules: &'a Rules,
    good_indices: &'a HashMap<&'a str, usize>,
    source_records: &'src [LevelRecord],
    def: &'a BuildingType,
    pools: &'a [crate::JobPool],
    staffed: &'a [ExactRatio],
    nominal_staffed: &'a [ExactRatio],
    manager: u64,
    year: u16,
    month: u8,
    days: u64,
    prices: &'a [u64],
    limits: &'a [Option<u64>],
    upkeep: Option<&'a LookUpkeep<'a>>,
    /// Which levels work with tools.
    uses: &'a crate::upkeep::ToolUse,
    step: usize,
    head_months: &'a [ExactRatio],
}

/// Reusable per-month buffers shared across the 12 months of one projection.
struct MonthBuffers {
    made: Vec<u64>,
    opened: Vec<u64>,
    slaughter: Vec<u64>,
    head_months: Vec<ExactRatio>,
    nominal: Vec<BTreeMap<String, ExactRatio>>,
    cuts: Vec<BTreeMap<String, ExactRatio>>,
    internal_consumed: Vec<ExactRatio>,
}

impl MonthBuffers {
    fn new(goods: usize, species: usize, levels: usize) -> Self {
        Self {
            made: vec![0_u64; goods],
            opened: vec![0_u64; goods],
            slaughter: vec![0_u64; species],
            head_months: Vec::with_capacity(species),
            nominal: vec![BTreeMap::new(); levels],
            cuts: vec![BTreeMap::new(); levels],
            internal_consumed: vec![ExactRatio::ZERO; goods],
        }
    }

    fn reset(&mut self, levels: usize, head_months: &[ExactRatio]) {
        self.made.fill(0);
        self.opened.fill(0);
        self.slaughter.fill(0);
        self.head_months.clear();
        self.head_months.extend_from_slice(head_months);
        self.nominal.resize_with(levels, BTreeMap::new);
        self.nominal.truncate(levels);
        for map in &mut self.nominal {
            map.clear();
        }
        self.cuts.resize_with(levels, BTreeMap::new);
        self.cuts.truncate(levels);
        for map in &mut self.cuts {
            map.clear();
        }
        self.internal_consumed.fill(ExactRatio::ZERO);
    }
}

/// What the levels get to work with in a month.
struct KeptMonth {
    forecast: crate::upkeep::ForecastMonthUpkeep,
    /// The value of each level's work, by which its tools were chosen.
    gross: Vec<ExactRatio>,
    /// Each level's maturity and its row of the month's output.
    raw_by_level: Vec<(u8, usize)>,
    #[cfg(any(test, feature = "test-fixtures"))]
    tool_need: ExactRatio,
}

impl<'src> LookMonth<'_, 'src> {
    /// Settle the month's recipes and upkeep on `projected` using reusable `buffers`.
    /// `slowed` holds how fast each level cuts, and the value of the full work by which
    /// the tools were chosen.
    fn settle(
        &self,
        projected: &mut BuildingState,
        monthly_output: &mut MonthOutputRows<'src>,
        buffers: &mut MonthBuffers,
        slowed: Option<(&[ExactRatio], &[ExactRatio])>,
        salting: &mut crate::salting::Forecast,
    ) -> Result<Option<KeptMonth>, DataError> {
        let Self {
            rules,
            def,
            pools,
            staffed,
            nominal_staffed,
            manager,
            year,
            month,
            days,
            prices,
            limits,
            upkeep,
            ..
        } = *self;
        buffers.reset(projected.level_records.len(), self.head_months);
        let workshop = if upkeep.is_some() {
            crate::recipe::workshop_staffing(
                rules,
                def,
                projected,
                pools,
                staffed,
                nominal_staffed,
                manager,
                (year, month),
                prices,
                limits,
            )?
        } else {
            None
        };
        // Like the yearly business value, this leaves the room in a workshop's store out (CK-657 A2).
        crate::recipe::settle_all_exact_with_nominal(
            rules,
            def,
            projected,
            pools,
            workshop.as_deref().unwrap_or(staffed),
            1,
            days,
            manager,
            month,
            prices,
            &mut buffers.made,
            &mut buffers.opened,
            &mut buffers.slaughter,
            &mut buffers.head_months,
            limits,
            None,
            None,
            None,
            upkeep.map(|_| buffers.nominal.as_mut_slice()),
            Some(&mut buffers.internal_consumed),
            Some(crate::recipe::Cutting {
                speeds: slowed.map(|(speeds, _)| speeds),
                made: &mut buffers.cuts,
                salting: Some(salting),
            }),
        )?;
        let kept = upkeep
            .map(|context| {
                self.keep(
                    projected,
                    monthly_output,
                    context,
                    &buffers.nominal,
                    slowed.map(|(_, full)| full),
                )
            })
            .transpose()?
            .map(|mut kept| {
                if workshop.is_some() {
                    kept.forecast.without_tools();
                }
                kept
            });
        Ok(kept)
    }

    /// The upkeep and tools of the month's levels. The tools are chosen by the value of the `full` work, which is that of
    /// `nominal` if none is given.
    fn keep(
        &self,
        projected: &mut BuildingState,
        monthly_output: &mut MonthOutputRows<'src>,
        context: &LookUpkeep<'_>,
        nominal: &[BTreeMap<String, ExactRatio>],
        full: Option<&[ExactRatio]>,
    ) -> Result<KeptMonth, DataError> {
        let Self {
            rules,
            def,
            pools,
            staffed,
            manager,
            year,
            month,
            prices,
            step,
            ..
        } = *self;
        let year_days = if ck_sim::days_in_month(year, 2)
            .map_err(|error| missing_data("look.upkeep".into(), &error.to_string()))?
            == 29
        {
            366
        } else {
            365
        };
        if step == 0 && month == 1 {
            for record in &mut projected.level_records {
                record.upkeep_year.clear();
            }
        }
        // Production reads the strength-scaled days, tools and crew upkeep the nominal ones (CK-459 §2.4).
        let mut needs = crate::upkeep::schedule_levels_exact(
            def,
            projected,
            pools,
            self.nominal_staffed,
            crate::upkeep::Period {
                day_scale: 1,
                month_days: self.days,
                year_days,
                closes_year: month == 12,
            },
        )?;
        #[cfg(any(test, feature = "test-fixtures"))]
        let tool_need = needs
            .iter()
            .filter(|need| need.class == "tools")
            .fold(ExactRatio::ZERO, |sum, need| sum + &need.amount);
        needs.extend(crate::upkeep::container_needs(def, projected, nominal)?);
        let mut gross = Vec::with_capacity(projected.level_records.len());
        let mut raw_by_level = Vec::with_capacity(projected.level_records.len());
        for (index, record) in projected.level_records.iter().enumerate() {
            let count = record
                .paydays
                .saturating_add(u8::try_from(step + 1).unwrap_or(u8::MAX))
                .min(13);
            let ground = self.source_records[index].ground.as_deref();
            let row =
                monthly_output.get_or_compute_with_ground(record, ground, count, prices, || {
                    look_month_output(
                        rules,
                        context.place,
                        def,
                        record,
                        pools,
                        staffed,
                        manager,
                        month,
                        context.quality,
                        count,
                    )
                })?;
            let mut value = monthly_output.row(row).gross.clone();
            for (id, amount) in &nominal[index] {
                let good = *self
                    .good_indices
                    .get(id.as_str())
                    .ok_or_else(|| missing_data("look.upkeep".into(), "unknown output"))?;
                value += amount * ExactRatio::from(prices[good]);
            }
            gross.push(value);
            raw_by_level.push((count, row));
        }
        let spare = projected.recipe_state.spare_fuel.as_ref();
        let before = crate::fuel::after_homes::held(rules, projected, spare);
        let forecast = crate::upkeep::forecast_month_upkeep_disposable(
            rules,
            prices,
            projected,
            &needs,
            full.unwrap_or(&gross),
            self.uses,
            month,
        )?;
        let spare = projected.recipe_state.spare_fuel.as_ref();
        let now = crate::fuel::after_homes::held(rules, projected, spare);
        let spare = projected.recipe_state.spare_fuel.as_mut();
        crate::fuel::after_homes::spend_upkeep(spare, &before, &now);
        Ok(KeptMonth {
            forecast,
            gross,
            raw_by_level,
            #[cfg(any(test, feature = "test-fixtures"))]
            tool_need,
        })
    }
}

/// The forecast year of all levels together without the place around the building.
///
/// # Errors
/// Returns an error if the building does not fit the rules, or a total overflows.
#[cfg(any(test, feature = "test-fixtures"))]
#[expect(
    clippy::too_many_arguments,
    reason = "Tests exercise the joint projection without upkeep context."
)]
pub fn joint_projection(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    pools: &[crate::JobPool],
    staffed: &[ExactRatio],
    manager: u64,
    year: u16,
    month: u8,
    prices: &[u64],
) -> Result<JointProjection, DataError> {
    joint_projection_with_upkeep(
        rules, building, def, pools, staffed, manager, year, month, prices, None, None,
    )
}

/// The forecast year of all levels together, month by month from the given one, with the upkeep and the inputs that the place leaves it.
///
/// # Errors
/// Returns an error if the building, its herd or its stock does not fit the rules, or a total overflows.
///
/// # Panics
/// Only if a herd with room has no growth factors, which never happens.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The projection advances one frozen staffing, herd and input snapshot month by month."
)]
pub fn joint_projection_with_upkeep(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    pools: &[crate::JobPool],
    staffed: &[ExactRatio],
    manager: u64,
    mut year: u16,
    mut month: u8,
    prices: &[u64],
    upkeep: Option<&LookUpkeep<'_>>,
    nominal_staffed: Option<&[ExactRatio]>,
) -> Result<JointProjection, DataError> {
    crate::to_order::refuse_real(def, &building.level_records);
    let mut projected = building.clone();
    if let Some(context) = upkeep {
        crate::upkeep::protect_forecast_reserves(rules, &mut projected, context.reserved)?;
    }
    projected.recipe_state.output_milli.clear();
    projected.recipe_state.output_fractions.clear();
    let rooms = crate::herd_rooms(rules, &projected)?;
    let limits = crate::herding_soft_maximums_exact(rules, def, &projected, pools, staffed)?;
    let season = rules
        .seasons
        .get("herd_births")
        .ok_or_else(|| missing_data("seasons.herd_births".into(), "missing season"))?;
    let mut output = vec![Fraction::integer(0); rules.goods.len()];
    let mut lost_mature = output.clone();
    let mut lost_mature_by_level = vec![output.clone(); projected.level_records.len()];
    let mut lost_ramped = output.clone();
    let mut lost_ramped_by_level = vec![output.clone(); projected.level_records.len()];
    let mut debit = Fraction::integer(0);
    let mut used = vec![0_u64; rules.goods.len()];
    let mut used_as_made = vec![false; rules.goods.len()];
    #[cfg(any(test, feature = "test-fixtures"))]
    let mut tool_need = ExactRatio::ZERO;
    let mut births_value = Fraction::integer(0);
    let mut deaths_value = Fraction::integer(0);
    // With no heads, unfinished carcass or ordinary-stock recipe, no animal product or growth can arise.
    if upkeep.is_none()
        && (1..=12).contains(&month)
        && (year < u16::MAX || month == 1)
        && season.len() == 12
        && projected.herds.len() == rules.herd_species.len()
        && projected.herd_birth_carries.len() == rules.herd_species.len()
        && projected.herd_death_carries.len() == rules.herd_species.len()
        && prices.len() == rules.goods.len()
        && rules
            .herd_species
            .iter()
            .all(|species| rules.goods.iter().any(|good| good.id == species.animal))
        && projected.herds.iter().all(|heads| *heads == 0)
        && projected.recipe_state.work_in_hand.is_empty()
        && def
            .methods
            .iter()
            .flat_map(|method| &method.recipes)
            .all(|recipe| {
                !matches!(
                    recipe.input,
                    crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
                )
            })
    {
        return Ok(JointProjection {
            cut: output.clone(),
            output,
            lost_mature,
            lost_mature_by_level,
            lost_ramped,
            lost_ramped_by_level,
            debit,
            burnt_heat: Fraction::integer(0),
            used,
            salting: crate::salting::Forecast::default(),
            used_as_made,
            growth: SignedFraction::difference(&births_value, &deaths_value),
            #[cfg(any(test, feature = "test-fixtures"))]
            tool_need,
        });
    }
    // Staffing, standing records and grazing do not change inside this projection.
    let mut herd_factors = Vec::with_capacity(rules.herd_species.len());
    for (index, species) in rules.herd_species.iter().enumerate() {
        if rooms[index].is_none() {
            herd_factors.push(None);
            continue;
        }
        let standing = projected
            .level_records
            .iter()
            .filter(|record| {
                def.methods
                    .get(record.method as usize)
                    .is_some_and(|method| {
                        method.herding.as_deref() == Some(species.animal.as_str())
                    })
            })
            .count() as u64;
        let grazing = if standing == 0 {
            0
        } else {
            projected.herd_grazing_sums[index] / standing
        };
        let care = crate::herding_care_exact(
            def,
            &projected,
            pools,
            staffed,
            &species.animal,
            1,
            manager,
        )?;
        herd_factors.push(Some((grazing, care)));
    }
    // Staffing and the standing levels do not change inside this projection either.
    let tool_use = match upkeep {
        Some(_) => crate::upkeep::ToolUse::forecast(
            rules,
            def,
            &projected,
            pools,
            nominal_staffed.unwrap_or(staffed),
        )?,
        None => crate::upkeep::ToolUse::default(),
    };
    let good_indices: HashMap<&str, usize> = rules
        .goods
        .iter()
        .enumerate()
        .map(|(index, good)| (good.id.as_str(), index))
        .collect();
    let species_goods: Vec<Option<usize>> = rules
        .herd_species
        .iter()
        .map(|species| good_indices.get(species.animal.as_str()).copied())
        .collect();
    let mut cut_year = crate::recipe::CutYear::new(rules);
    let mut salting =
        crate::salting::Forecast::within(upkeep.and_then(|context| context.salting.cloned()));
    let salters = crate::salting::hands(def, &projected, pools, staffed, manager)?;
    let mut raw_needed = None;
    let mut allocations = upkeep
        .map(|context| Allocations::new(rules, def, &projected, context.spare, year, prices))
        .transpose()?;
    let mut monthly_output = MonthOutputRows::default();
    let mut month_buffers = MonthBuffers::new(
        rules.goods.len(),
        rules.herd_species.len(),
        projected.level_records.len(),
    );
    let mut head_months = vec![ExactRatio::ZERO; rules.herd_species.len()];
    for step in 0..12 {
        for (index, species) in rules.herd_species.iter().enumerate() {
            let Some(room) = rooms[index] else { continue };
            let heads = *projected
                .herds
                .get(index)
                .ok_or_else(|| missing_data("look.herds".into(), "head dimensions do not match"))?;
            let (grazing, care) = herd_factors[index].as_ref().expect("room has factors");
            let result = crate::herd::step(&crate::herd::Step {
                heads,
                room,
                soft_limit: limits[index].unwrap_or(0),
                births_pm_year: species.births_pm_year,
                deaths_pm_year: species.deaths_pm_year,
                grazing_pm: *grazing,
                birth_season_pm: u64::from(season[usize::from(month - 1)]),
                care,
                condition_pm: crate::herd_condition::share_pm(
                    projected.recipe_state.conditions.points(index),
                    crate::herd_condition::Give::Births,
                ),
                birth_carry: projected.herd_birth_carries[index],
                death_carry: projected.herd_death_carries[index],
            })?;
            let animal = species_goods[index]
                .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
            let price = *prices
                .get(animal)
                .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
            let points = projected.recipe_state.conditions.points(index);
            let price = crate::herd_condition::worth(price, points);
            if result.births > 0 {
                births_value = births_value.add(&Fraction::integer(
                    u128::from(result.births) * u128::from(price),
                ));
            }
            if result.deaths > 0 {
                deaths_value = deaths_value.add(&Fraction::integer(
                    u128::from(result.deaths) * u128::from(price),
                ));
            }
            if !species.shearing_months.is_empty() {
                let fleece = projected
                    .recipe_state
                    .fleece
                    .get(&species.animal)
                    .copied()
                    .unwrap_or(0);
                let fleece =
                    crate::herd::grow_fleece(fleece, heads, &result, room, *grazing, care)?;
                projected
                    .recipe_state
                    .fleece
                    .insert(species.animal.clone(), fleece);
            }
            projected.herds[index] = result.heads;
            projected.herd_birth_carries[index] = result.birth_carry;
            projected.herd_death_carries[index] = result.death_carry;
        }
        let days = u64::from(
            ck_sim::days_in_month(year, month)
                .map_err(|error| missing_data("look.month".into(), &error.to_string()))?,
        );
        for (index, slot) in head_months.iter_mut().enumerate() {
            *slot = ExactRatio::from(projected.herds.get(index).copied().unwrap_or(0));
        }
        monthly_output.clear();
        if let Some(context) = upkeep {
            let needed = raw_needed.get_or_insert_with(|| needed_raw_goods(rules, def, &projected));
            prime_forecast_raw_cached(
                rules,
                context.place,
                def,
                &building.level_records,
                &mut projected,
                month,
                context.quality,
                pools,
                staffed,
                manager,
                prices,
                needed,
                &mut monthly_output,
            )?;
            if let Some(allocations) = &mut allocations {
                allocations.offer(rules, &mut projected, month)?;
            }
        }
        let primed_milk = crate::recipe::prime_forecast_milk(
            rules,
            def,
            &mut projected,
            pools,
            staffed,
            manager,
            month,
            days,
            prices,
            &limits,
            &head_months,
        )?;
        let look_month = LookMonth {
            rules,
            good_indices: &good_indices,
            source_records: &building.level_records,
            def,
            pools,
            staffed,
            nominal_staffed: nominal_staffed.unwrap_or(staffed),
            manager,
            year,
            month,
            days,
            prices,
            limits: &limits,
            upkeep,
            uses: &tool_use,
            step,
            head_months: &head_months,
        };
        let before = (!tool_use.cutters.is_empty()).then(|| (projected.clone(), salting.clone()));
        let mut kept = look_month.settle(
            &mut projected,
            &mut monthly_output,
            &mut month_buffers,
            None,
            &mut salting,
        )?;
        // A butcher short of tools cuts more slowly, so he takes fewer animals, and a salter salts less. The month is settled again from its start with
        // the tools that were chosen for his full work (CK-783).
        if let Some((before, salted)) = before
            && let Some(prev) = &kept
            && prev.forecast.slows(&month_buffers.cuts)
        {
            projected = before;
            salting.back_to(salted);
            let slowed = (prev.forecast.cutting.as_slice(), prev.gross.as_slice());
            kept = look_month.settle(
                &mut projected,
                &mut monthly_output,
                &mut month_buffers,
                Some(slowed),
                &mut salting,
            )?;
        }
        let mut cut_milli = BTreeMap::new();
        if let (Some(context), Some(kept)) = (upkeep, kept) {
            let KeptMonth {
                forecast,
                gross: _,
                raw_by_level,
                #[cfg(any(test, feature = "test-fixtures"))]
                    tool_need: month_tools,
            } = kept;
            #[cfg(any(test, feature = "test-fixtures"))]
            {
                tool_need += month_tools;
            }
            salting.count_month(&salters, &forecast.cutting, days);
            let factors = &forecast.factors;
            // The forecast changes only inventory and its accounting. It preserves the
            // order and output inputs of the level records (method, pause, ground, ore
            // factor and paydays); all other look inputs are unchanged for this month.
            for (index, (record, (count, ramped))) in
                projected.level_records.iter().zip(raw_by_level).enumerate()
            {
                let mature = if count == 13 {
                    ramped
                } else {
                    let ground = building.level_records[index].ground.as_deref();
                    monthly_output.get_or_compute_with_ground(record, ground, 13, prices, || {
                        look_month_output(
                            rules,
                            context.place,
                            def,
                            record,
                            pools,
                            staffed,
                            manager,
                            month,
                            context.quality,
                            13,
                        )
                    })?
                };
                let loss_factor =
                    SignedFraction::from_rational(&(ExactRatio::ONE - &factors[index])).magnitude;
                if !loss_factor.numerator.is_zero() {
                    accumulate_loss(
                        &monthly_output.row(mature).sparse,
                        &loss_factor,
                        &mut lost_mature,
                        &mut lost_mature_by_level[index],
                    );
                    accumulate_loss(
                        &monthly_output.row(ramped).sparse,
                        &loss_factor,
                        &mut lost_ramped,
                        &mut lost_ramped_by_level[index],
                    );
                }
            }
            for cost in &forecast.costs {
                if !cost.is_zero() {
                    debit = debit.add(&SignedFraction::from_rational(cost).magnitude);
                }
            }
            let (all, cut) = forecast.reduce(&month_buffers.nominal, &month_buffers.cuts)?;
            for (id, milli) in all {
                crate::recipe::credit_output(
                    rules,
                    &mut projected,
                    &mut month_buffers.made,
                    &id,
                    milli,
                )?;
            }
            cut_milli = cut;
        } else {
            let thousand = ExactRatio::from(1000_u64);
            for (id, amount) in month_buffers.cuts.iter().flatten() {
                *cut_milli.entry(id.clone()).or_insert(ExactRatio::ZERO) += amount * &thousand;
            }
        }
        // Salted meat is worth no more than its orders, whatever tools it was made with (CK-835).
        cut_milli.remove(crate::salting::GOOD);
        let primed_opened =
            crate::recipe::clear_primed_milk(&mut projected, &primed_milk, &month_buffers.opened)?;
        for (good, units) in primed_opened.into_iter().enumerate() {
            if units > 0 {
                month_buffers.opened[good] -= units;
                month_buffers.internal_consumed[good] += ExactRatio::from(u128::from(units) * 1000);
            }
        }
        crate::recipe::net_internal_outputs(
            rules,
            &mut projected,
            &mut month_buffers.made,
            &month_buffers.internal_consumed,
        )?;
        cut_year.add_month(
            rules,
            &cut_milli,
            &month_buffers.internal_consumed,
            &projected.recipe_state,
        )?;
        for (inside, amount) in used_as_made
            .iter_mut()
            .zip(&month_buffers.internal_consumed)
        {
            *inside |= !amount.is_zero();
        }
        for (index, &quantity) in month_buffers.made.iter().enumerate() {
            if quantity > 0 {
                output[index] = output[index].add(&Fraction::integer(u128::from(quantity)));
                projected.stock[index] = projected.stock[index]
                    .checked_add(quantity)
                    .ok_or_else(|| missing_data("look.stock".into(), "stock overflow"))?;
            }
            let opened_units = month_buffers.opened[index];
            if opened_units > 0 {
                debit = debit.add(&Fraction::integer(
                    u128::from(opened_units) * u128::from(prices[index]),
                ));
                used[index] = used[index]
                    .checked_add(opened_units)
                    .ok_or_else(|| missing_data("look.stock".into(), "use overflow"))?;
            }
        }
        for (index, &count) in month_buffers.slaughter.iter().enumerate() {
            let animal = species_goods[index]
                .ok_or_else(|| missing_data("look.herds".into(), "animal price missing"))?;
            if count > 0 {
                let points = projected.recipe_state.conditions.points(index);
                let live = crate::herd_condition::worth(prices[animal], points);
                debit = debit.add(&Fraction::integer(u128::from(count) * u128::from(live)));
            }
        }
        if month == 12 {
            month = 1;
            if step != 11 {
                year = year
                    .checked_add(1)
                    .ok_or_else(|| missing_data("look.month".into(), "year overflow"))?;
            }
        } else {
            month += 1;
        }
    }
    let thousand = ExactRatio::from(1000_u64);
    for (index, good) in rules.goods.iter().enumerate() {
        let carry = projected
            .recipe_state
            .output_milli
            .get(&good.id)
            .copied()
            .unwrap_or(0);
        if carry > 0 {
            output[index] = output[index].add(&Fraction::ratio(u128::from(carry), 1000));
        }
        let exact =
            crate::recipe::fraction_value(projected.recipe_state.output_fractions.get(&good.id))?
                / &thousand;
        if !exact.is_zero() {
            output[index] = output[index].add(&SignedFraction::from_rational(&exact).magnitude);
        }
    }
    // Work on spare fuel pays for what it burns, not for the units it opens (CK-809), and what it burns is wanted as heat.
    let spare = projected.recipe_state.spare_fuel.as_ref();
    for (index, &price) in prices.iter().enumerate() {
        let (by_use, opened) = crate::fuel::after_homes::paid_by_use(spare, index);
        if by_use > 0 || opened > 0 {
            let price = u128::from(price);
            debit = debit
                .add(&Fraction::ratio(u128::from(by_use) * price, 1000))
                .saturating_sub(&Fraction::integer(u128::from(opened) * price));
            used[index] = used[index].saturating_sub(opened);
        }
    }
    // Tallow boiled into soap is paid for as opened, but gives no heat (CK-820).
    if let Some(tallow) = &projected.recipe_state.spare_tallow
        && let Some(used) = usize::try_from(tallow.good)
            .ok()
            .and_then(|good| used.get_mut(good))
    {
        *used = used.saturating_sub(tallow.opened);
    }
    let burnt = crate::fuel::after_homes::burnt_heat(rules, spare);
    let cut = cut_year
        .units()
        .iter()
        .map(|units| SignedFraction::from_rational(units).magnitude)
        .collect();
    Ok(JointProjection {
        output,
        cut,
        lost_mature,
        lost_mature_by_level,
        lost_ramped,
        lost_ramped_by_level,
        debit,
        burnt_heat: Fraction::ratio(burnt, 1_000_000),
        used,
        salting,
        used_as_made,
        growth: SignedFraction::difference(&births_value, &deaths_value),
        #[cfg(any(test, feature = "test-fixtures"))]
        tool_need,
    })
}

/// The forecast year of a building as it stands, with its present workers.
///
/// # Errors
/// Returns an error if the building does not fit the rules, or a total overflows.
pub fn current_joint_projection(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    year: u16,
    month: u8,
    prices: &[u64],
    context: &LookUpkeep<'_>,
) -> Result<JointProjection, DataError> {
    let pools = building_job_pools(def, building)?;
    let nominal = pool_staffing(
        &pools,
        &building.employment,
        &vec![0; building.employment.len()],
        1,
    )?
    .into_iter()
    .map(ExactRatio::from)
    .collect::<Vec<_>>();
    // The standing crew produces at its own cells' factor (CK-459 §2.4); upkeep keeps the nominal days.
    let staffed = crew_production_staffing(rules, &context.place.pops, building, &pools, false)?;
    let manager = manager_factor(def, building, &vec![0; context.place.pops.len()], 1)?;
    joint_projection_with_upkeep(
        rules,
        building,
        def,
        &pools,
        &staffed,
        manager,
        year,
        month,
        prices,
        Some(context),
        Some(&nominal),
    )
}

#[cfg(test)]
mod month_output_rows_tests {
    use super::{Fraction, MonthOutputRows};
    use crate::LevelRecord;
    use std::collections::BTreeMap;

    fn stub_record(
        method: u32,
        ground: Option<&str>,
        paused: bool,
        ore_factor_pm: u16,
    ) -> LevelRecord {
        LevelRecord {
            ore_claim: None,
            ore_factor_pm,
            weight_pm: ore_factor_pm,
            boat: None,
            boat_wear: crate::boat_wear::BoatWear::default(),
            paused,
            number: 0,
            method,
            ground: ground.map(str::to_owned),
            paydays: 13,
            unpaid_work: BTreeMap::new(),
            upkeep_year: BTreeMap::new(),
            unpaid_month: BTreeMap::new(),
            shear_month: crate::upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: BTreeMap::new(),
            paydays_at_pause: None,
            paused_month: None,
        }
    }

    #[test]
    fn month_output_rows_matches_borrowed_keys_and_clears_between_months() {
        let mut rows = MonthOutputRows::default();
        let prices = [100_u64, 250];
        let a = stub_record(0, Some("loam"), false, 1000);
        let b = stub_record(0, Some("peat"), false, 1000);
        let c = stub_record(0, None, false, 1000);
        let paused = stub_record(0, Some("loam"), true, 1000);
        let mut calls = 0_usize;
        let i0 = rows
            .get_or_compute(&a, 13, &prices, || {
                calls += 1;
                Ok(vec![Fraction::integer(2), Fraction::integer(0)])
            })
            .unwrap();
        let i0_hit = rows
            .get_or_compute(&a, 13, &prices, || {
                calls += 1;
                Ok(vec![Fraction::integer(99), Fraction::integer(0)])
            })
            .unwrap();
        assert_eq!(i0, i0_hit);
        assert_eq!(calls, 1);
        assert_eq!(rows.row(i0).gross, super::ExactRatio::from(200_u64));
        // Prove the stored cache key borrows the source string slice directly without cloning.
        let expected_ptr = a.ground.as_deref().unwrap().as_ptr();
        let stored_ptr = rows.entries[i0].0.ground.unwrap().as_ptr();
        assert_eq!(stored_ptr, expected_ptr);
        let i1 = rows
            .get_or_compute(&b, 13, &prices, || {
                calls += 1;
                Ok(vec![Fraction::integer(0), Fraction::integer(3)])
            })
            .unwrap();
        let i2 = rows
            .get_or_compute(&c, 13, &prices, || {
                calls += 1;
                Ok(vec![Fraction::integer(1), Fraction::integer(1)])
            })
            .unwrap();
        let i3 = rows
            .get_or_compute(&paused, 13, &prices, || {
                calls += 1;
                Ok(vec![Fraction::integer(0), Fraction::integer(0)])
            })
            .unwrap();
        assert_eq!(calls, 4);
        assert_ne!(i0, i1);
        assert_ne!(i1, i2);
        assert_ne!(i2, i3);
        rows.clear();
        let i_after = rows
            .get_or_compute(&a, 13, &prices, || {
                calls += 1;
                Ok(vec![Fraction::integer(5), Fraction::integer(0)])
            })
            .unwrap();
        assert_eq!(i_after, 0);
        assert_eq!(calls, 5);
        assert_eq!(rows.row(i_after).gross, super::ExactRatio::from(500_u64));
    }
}
