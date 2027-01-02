//! Input records and the place-level plan entry points.

use super::{
    AfterState, BTreeMap, DataError, Date, Fraction, LandCounts, PlaceLookContext, PlaceState,
    Rules, SignedFraction, definition, downsize, fixed_place_wants, free_capacity,
    look_in_year_with_context, look_on_day, missing_data,
};

#[derive(Clone, Debug, PartialEq, Eq)]
/// One possible move and its exact score.
pub struct MoveLook {
    /// Stable level number.
    pub level: u32,
    /// Target method index.
    pub method: usize,
    /// Target ground, or none at sea.
    pub ground: Option<String>,
    /// Multiple-source or multi-level transition, when not a one-for-one move.
    pub plan: Option<MovePlan>,
    /// Value of the current method.
    pub staying: Fraction,
    /// Value of the alternative.
    pub switching: Fraction,
    /// Value of work lost.
    pub unpaid: Fraction,
    /// Value lost during the first year.
    pub slow_start: Fraction,
    /// Net loss of animals or founder cost.
    pub herd_cost: Fraction,
    /// Gain after losses and the margin.
    pub surplus: SignedFraction,
    /// Whether the building makes more after the move of at least one good that the new work makes (CK-776). It is not asked of
    /// work that keeps a herd.
    pub makes_more: bool,
    /// Whether the place's people can eat no less of its yearly output after the move than before (CK-776). It is asked only of
    /// a move that would gain, and is true of any other.
    pub keeps_food: bool,
}

impl MoveLook {
    /// Whether the move may be the look's answer: it gains, it makes something, and it costs the place no food.
    pub(super) fn passes(&self) -> bool {
        self.surplus.positive() && self.makes_more && self.keeps_food
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// The sources removed and destination grounds created by a capacity move.
pub struct MovePlan {
    /// The exact ore claims chosen by the look, one per destination.
    pub ore_claims: Vec<crate::ore_claims::SavedOreClaim>,
    /// Existing record numbers to remove.
    pub sources: Vec<u32>,
    /// Ground for each newly created level.
    pub grounds: Vec<Option<String>>,
    /// The new levels of other work that feed the destination's.
    pub feeders: Vec<crate::PlannedLevels>,
}

impl MovePlan {
    /// How many levels the move creates.
    fn founded(&self) -> usize {
        self.feeders
            .iter()
            .fold(self.grounds.len(), |sum, group| sum + group.grounds.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
/// Every tried move and the index of the best passing move, if any.
pub struct Look {
    /// Moves tried, in tie-break order.
    pub moves: Vec<MoveLook>,
    /// Index of the best passing move.
    pub answer: Option<usize>,
    /// The state each move would leave, in the order of `moves`, kept only when the look is made to judge a downsize (CK-541
    /// §3.3) and empty otherwise.
    pub(crate) after: Vec<AfterState>,
}

/// Calculates one building's best method switch without changing the place. No level is locked: see [`look_in_year`].
///
/// # Errors
/// Returns a data error for invalid inputs or missing rule definitions.
pub fn look(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building_index: usize,
    month: u8,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
) -> Result<Look, DataError> {
    look_in_year(
        rules,
        place,
        land,
        building_index,
        month,
        None,
        prices,
        jobs,
    )
}

/// Calculates one building's best method switch without changing the place, leaving out the levels that switched in `year`: a
/// level that has switched does not switch again in the same calendar year (owner, S6). With no year, no level is locked.
///
/// # Errors
/// Returns a data error for invalid inputs or missing rule definitions.
#[expect(
    clippy::too_many_arguments,
    reason = "A look uses the frozen demand and calendar inputs."
)]
pub fn look_in_year(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building_index: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
) -> Result<Look, DataError> {
    look_in_year_seeded(
        rules,
        place,
        land,
        building_index,
        month,
        year,
        prices,
        jobs,
        0,
    )
}

/// Forecast a switch with the master seed used for its dated settlement.
///
/// # Errors
/// Returns a data error for invalid inputs or missing rule definitions.
#[expect(
    clippy::too_many_arguments,
    reason = "Each alternative follows the score and settlement at a stated moment."
)]
pub fn look_in_year_seeded(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building_index: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
    seed: u64,
) -> Result<Look, DataError> {
    look_in_year_with_context(
        rules,
        place,
        land,
        building_index,
        month,
        year,
        prices,
        jobs,
        seed,
        None,
    )
}

/// As `look_in_year_with_test_offers`, in no year.
///
/// # Errors
/// Returns an error if the place does not fit the rules, or a total overflows.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn look_with_test_offers(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building: usize,
    month: u8,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
) -> Result<Look, DataError> {
    look_in_year_with_test_offers(rules, place, land, building, month, None, prices, jobs)
}

/// The look of a building in a month, where a job without a wage offer has one of nothing.
///
/// # Errors
/// Returns an error if the place does not fit the rules, or a total overflows.
#[cfg(any(test, feature = "test-fixtures"))]
#[expect(
    clippy::too_many_arguments,
    reason = "The fixture wrapper preserves the forecast API."
)]
pub fn look_in_year_with_test_offers(
    rules: &Rules,
    place: &PlaceState,
    land: &LandCounts,
    building: usize,
    month: u8,
    year: Option<u16>,
    prices: &[u64],
    jobs: &BTreeMap<String, u64>,
) -> Result<Look, DataError> {
    let mut place = place.clone();
    for building in &mut place.buildings {
        let def = definition(rules, building)?;
        for method in &def.methods {
            for job in &method.jobs {
                building.wage_offers.entry(job.id.clone()).or_insert(0);
            }
        }
    }
    look_in_year(rules, &place, land, building, month, year, prices, jobs)
}

pub(super) fn forecast_start(date: Date) -> Result<(u16, u8), DataError> {
    if date.month == 12 {
        Ok((
            date.year
                .checked_add(1)
                .ok_or_else(|| missing_data("look.date".into(), "year overflow"))?,
            1,
        ))
    } else if (1..12).contains(&date.month) {
        Ok((date.year, date.month + 1))
    } else {
        Err(missing_data("look.date".into(), "invalid month"))
    }
}

/// Decide on scheduled days, after exchange and consumption; decisions wait for the next payday.
///
/// # Errors
/// Returns an error for inconsistent buildings or land.
///
/// # Panics
/// Only if the look names a level that the building does not have, which it never does.
#[expect(
    clippy::too_many_lines,
    reason = "One look day weighs the building's downsize and its best move together."
)]
pub fn plan_place_switches(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    date: Date,
    seed: u64,
    latitude_e4: Option<i32>,
    book: &crate::contracts::ContractBook,
) -> Result<(), DataError> {
    // The look tries its moves by the real rules and judges by those for forecasts (CK-877).
    let real = rules;
    let rules = crate::to_order::judging(real);
    let (forecast_year, forecast_month) = forecast_start(date)?;
    let jobs = fixed_place_wants(&place.id);
    let prices = place.month_opening_prices_milli.clone();
    let mut shared = None;
    for building_index in 0..place.buildings.len() {
        let building = &place.buildings[building_index];
        let def = definition(rules, building)?;
        if building.abandoned
            || building.planned_move.is_some()
            || def.methods.is_empty()
            || !look_on_day(def.look, &place.id, building_index, date)?
        {
            continue;
        }
        let free = free_capacity(def, building)?;
        let crowded = crate::workshop_store::crowded(rules, building)?;
        let can_open = def
            .methods
            .iter()
            .any(|method| method.size_units > 0 && u64::from(method.size_units) <= free)
            // A workshop whose store is filling up opens no new level (CK-657).
            && !crowded;
        // A building with nothing to change can still be downsized (CK-541 §3.3: a full single-method workshop has only `E`).
        let mut records = building.level_records.iter();
        let can_swap = records.any(|record| crate::to_order::judges(def, record));
        let can_look = can_open || (def.methods.len() >= 2 && can_swap);
        let downsizable = building.units > 0;
        let workshop = crate::is_craft_workshop(&building.kind);
        if workshop && downsizable && building.earnings.loses() {
            place.buildings[building_index].planned_move =
                Some(downsize::workshop_plan(def, building));
            continue;
        }
        if !can_look && (workshop || !downsizable) {
            continue;
        }
        if shared.is_none() {
            let context = PlaceLookContext::under(
                rules,
                place,
                land,
                &jobs,
                forecast_month,
                Some(forecast_year),
                &prices,
                latitude_e4,
                book,
            )?;
            // Noon and supper go by these orders until the next look (CK-835).
            place.salted_meat_orders = context.base.salted_orders;
            shared = Some(PlaceLookContext {
                eligibility: Some((date.year, date.month)),
                ..context
            });
        }
        let building = &place.buildings[building_index];
        // The yearly figure of the building as it stands (CK-541 §3.2), worked once for the look and its downsize. A craft
        // workshop is judged on what it really earned instead (CK-655).
        let standing = if downsizable && !workshop {
            let context = shared.as_ref().expect("just initialized");
            Some(downsize::Standing::new(
                rules,
                place,
                &context.base,
                building_index,
                forecast_month,
                &context.quality,
                &prices,
            )?)
        } else {
            None
        };
        let judging = standing.as_ref().is_some_and(downsize::Standing::loses);
        let result = if can_look {
            if let Some(context) = shared.as_mut() {
                context.collect_after = judging;
            }
            let looked = look_in_year_with_context(
                real,
                place,
                land,
                building_index,
                forecast_month,
                Some(forecast_year),
                &prices,
                &jobs,
                seed,
                shared.as_ref(),
            )?;
            if let Some(context) = shared.as_mut() {
                context.collect_after = false;
            }
            Some(looked)
        } else {
            None
        };
        if let Some(standing) = &standing
            && judging
        {
            let quality = &shared.as_ref().expect("just initialized").quality;
            let afters = result.as_ref().map_or(&[][..], |look| &look.after[..]);
            if let Some(plan) =
                standing.plan(rules, place, building_index, quality, &prices, afters)?
            {
                place.buildings[building_index].planned_move = Some(plan);
                continue;
            }
        }
        let Some(result) = result else { continue };
        if let Some(answer) = result.answer {
            let entry = &result.moves[answer];
            let fallback = MovePlan {
                ore_claims: Vec::new(),
                sources: vec![entry.level],
                grounds: vec![entry.ground.clone()],
                feeders: Vec::new(),
            };
            let selected = entry.plan.as_ref().unwrap_or(&fallback);
            if crowded && selected.founded() > selected.sources.len() {
                continue;
            }
            let sources = selected
                .sources
                .iter()
                .map(|number| {
                    let record = building
                        .level_records
                        .iter()
                        .find(|record| record.number == *number)
                        .expect("look selects existing records");
                    crate::PlannedSource {
                        number: record.number,
                        method: record.method,
                        ground: record.ground.clone(),
                    }
                })
                .collect();
            let plan = crate::PlannedMove {
                ore_claims: selected.ore_claims.clone(),
                records_version: building.records_version,
                sources,
                target: u32::try_from(entry.method)
                    .map_err(|_| missing_data("look.method".into(), "method index overflow"))?,
                grounds: selected.grounds.clone(),
                feeders: selected.feeders.clone(),
                downsize: None,
            };
            place.buildings[building_index].planned_move = Some(plan);
        }
    }
    Ok(())
}
