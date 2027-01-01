//! Anonymous hourly work, delivery, cold and death phases.

use crate::vacated_jobs::{Day, fill_vacated_jobs};
use crate::{DataError, EconomyState, Rules, missing_data, population::Population};
use rayon::prelude::{IntoParallelRefIterator, ParallelIterator};
use std::collections::BTreeMap;
fn fail() -> DataError {
    missing_data(
        "demography.hour".into(),
        "missing place input or invalid opening",
    )
}

/// Set the place's clock. A date outside the calendar has no hour. The day's own steps refuse it.
pub(crate) fn set_clock(place: &mut crate::PlaceState, date: ck_sim::Date) {
    if let Ok(now) = ck_sim::GameTime::from_date(date) {
        place.now = now;
    }
}

fn prepare_place_counters(place: &mut crate::PlaceState, date: ck_sim::Date) {
    set_clock(place, date);
    place.security.violence.prepare_month(date.year, date.month);
    let month = u64::from(date.year) * 12 + u64::from(date.month);
    let must_roll = |open: Option<u64>| open.is_some_and(|old| old != month);
    // Pop slots persist, so the first slot's saved month also marks the place's
    // aggregate counters. A place with no slots has no demographic events.
    if place
        .pops
        .first()
        .is_some_and(|pop| must_roll(pop.demography.open_month))
    {
        roll_births_and_deaths(&mut place.counters);
    }
    for pop in &mut place.pops {
        if must_roll(pop.demography.open_month) {
            roll_births_and_deaths(&mut pop.counters);
        }
        pop.demography.prepare_month(date.year, date.month);
        pop.consumption.food_history.begin_day(date.day);
        pop.consumption.food_out_history.begin_day(date.day);
    }
}

fn roll_births_and_deaths(counters: &mut crate::CounterBuckets) {
    counters.last.births = std::mem::take(&mut counters.current.births);
    counters.last.deaths = std::mem::take(&mut counters.current.deaths);
}

/// Prepare calendar-month birth and death counters and the day of the food records before the hour's events.
/// Production and price counters continue to close at noon.
pub fn prepare_counters(economy: &mut EconomyState, date: ck_sim::Date) {
    for place in &mut economy.places {
        prepare_place_counters(place, date);
    }
}

/// Inputs fixed at an hour boundary after named-character events.
pub struct Inputs<'a> {
    /// Named characters in place and pop order.
    pub named: &'a BTreeMap<String, Vec<Population>>,
    /// Place temperature in tenths of a degree Celsius.
    pub temperature: &'a BTreeMap<String, i64>,
    /// Farmland by place, for a job that loses its last worker this hour.
    pub quality: &'a BTreeMap<String, crate::FarmlandQuality>,
    /// Master game seed.
    pub seed: u64,
    /// The current game hour.
    pub when: ck_sim::GameTime,
}

/// Set up empty noon-to-noon death plans for the first hours of a new game.
///
/// # Errors
/// Rejects inconsistent or already-initialized plans without changing the world.
pub fn opening(rules: &Rules, economy: &mut EconomyState, clock_hour: u8) -> Result<(), DataError> {
    let mut next = economy.clone();
    for place in &mut next.places {
        crate::place_death_plan::opening(rules, place, clock_hour)?;
    }
    *economy = next;
    Ok(())
}

/// Run all anonymous phases in hour order, atomically across the world.
///
/// # Errors
/// Rejects missing inputs or inconsistent state without changing the world.
pub fn apply(
    rules: &Rules,
    economy: &mut EconomyState,
    inputs: &Inputs<'_>,
) -> Result<(), DataError> {
    enum Staged {
        Events(Box<crate::PlaceState>),
        Quiet(Vec<QuietPop>),
    }
    let date = inputs.when.date().map_err(|_| fail())?;
    let cold_index = rules.causes.cause.iter().position(|c| c.id == "cold");
    let eligibility_table = crate::place_death_plan::RulesEligibilityTable::new(rules);
    let work_risk = (6..18)
        .contains(&date.hour)
        .then(|| crate::deaths::WorkRiskIndex::new(&rules.causes));
    // Keep one result per original position, including preparation errors.
    // Event processing may fail before a later preparation error is reached.
    let prepare = |place: &crate::PlaceState| {
        prepare_hour(
            rules,
            place,
            inputs,
            cold_index,
            &eligibility_table,
            work_risk.as_ref(),
        )
    };
    let prepared: Vec<_> = if economy.places.len() <= 1 {
        economy.places.iter().map(prepare).collect()
    } else {
        economy.places.par_iter().map(prepare).collect()
    };
    let mut staged = Vec::with_capacity(economy.places.len());
    let mut contracts: Option<crate::contracts::ContractBook> = None;
    let mut supper = None;
    for (place, preparation) in economy.places.iter().zip(prepared) {
        match preparation? {
            Prepared::Quiet(pops) => staged.push(Staged::Quiet(pops)),
            Prepared::Events { named, temperature } => {
                let contracts = contracts.get_or_insert_with(|| economy.contracts.clone());
                let mut next = place.clone();
                prepare_place_counters(&mut next, date);
                crate::place_accidents::hour_in_place(
                    rules,
                    &mut next,
                    named,
                    inputs.seed,
                    inputs.when,
                    Some(contracts),
                )?;
                crate::place_deliveries::hour_in_place(rules, &mut next, named, Some(contracts))?;
                crate::place_death_plan::hour_at_temperature_in_place(
                    rules,
                    &mut next,
                    named,
                    temperature,
                    Some(contracts),
                )?;
                let day = Day {
                    year: date.year,
                    month: date.month,
                    quality: inputs.quality.get(&place.id),
                };
                let lost = crate::lost_jobs::LostJobs::between(place, &next);
                fill_vacated_jobs(rules, &mut next, &lost, &day, |_, _, _, _| 0)?;
                if let Some(joined) = estate_job_goods(rules, place, &next)? {
                    supper
                        .get_or_insert_with(|| economy.supper.clone())
                        .interval_flow(&place.id, "given-up job goods returned", &joined, true)?;
                }
                staged.push(Staged::Events(Box::new(next)));
            }
        }
    }
    for (place, changes) in economy.places.iter_mut().zip(staged) {
        match changes {
            Staged::Events(next) => *place = *next,
            Staged::Quiet(pops) => {
                prepare_place_counters(place, date);
                let cold_index = cold_index.ok_or_else(crate::place_death_plan::fail)?;
                for (pop, change) in place.pops.iter_mut().zip(pops) {
                    pop.delivery_plan = change.delivery;
                    pop.cold_state = change.cold;
                    for (cell, update) in pop.death_plans.cells.iter_mut().zip(change.death_updates)
                    {
                        let (carry, cold_credit, next_hour) =
                            update.ok_or_else(crate::place_death_plan::fail)?;
                        cell.as_mut()
                            .ok_or_else(crate::place_death_plan::fail)?
                            .apply_preview(cold_index, carry, cold_credit, next_hour);
                    }
                }
            }
        }
    }
    if let Some(contracts) = contracts {
        economy.contracts = contracts;
    }
    if let Some(supper) = supper {
        economy.supper = supper;
    }
    Ok(())
}

/// The goods that joined the place's stores this hour from the unstarted trade jobs of pops that died out, or none if no such job
/// ended. Job goods are outside the stored total and nothing else in the hour changes it.
fn estate_job_goods(
    rules: &Rules,
    before: &crate::PlaceState,
    after: &crate::PlaceState,
) -> Result<Option<Vec<u64>>, DataError> {
    let ended = before.trade.jobs.iter().any(|job| {
        after
            .pops
            .get(job.pop as usize)
            .is_some_and(|pop| pop.workers == 0 && pop.dependents == 0)
            && !after
                .trade
                .jobs
                .iter()
                .any(|kept| kept.number == job.number)
    });
    if !ended {
        return Ok(None);
    }
    crate::total_stored_goods(rules, after)?
        .into_iter()
        .zip(crate::total_stored_goods(rules, before)?)
        .map(|(now, was)| now.checked_sub(was))
        .collect::<Option<Vec<_>>>()
        .map(Some)
        .ok_or_else(|| missing_data("demography.hour".into(), "stored goods fell in a death"))
}

enum Prepared<'a> {
    Quiet(Vec<QuietPop>),
    Events {
        named: &'a [Population],
        temperature: i64,
    },
}

fn prepare_hour<'a>(
    rules: &Rules,
    place: &crate::PlaceState,
    inputs: &Inputs<'a>,
    cold_index: Option<usize>,
    eligibility_table: &crate::place_death_plan::RulesEligibilityTable<'_>,
    work_risk: Option<&crate::deaths::WorkRiskIndex<'_>>,
) -> Result<Prepared<'a>, DataError> {
    let named = inputs.named.get(&place.id).ok_or_else(fail)?.as_slice();
    let temperature = *inputs.temperature.get(&place.id).ok_or_else(fail)?;
    if crate::place_accidents::quiet_with_index(
        rules,
        work_risk,
        place,
        named,
        inputs.seed,
        inputs.when,
    )? && let Some(pops) = quiet_populations_with_table(
        rules,
        place,
        named,
        temperature,
        cold_index,
        eligibility_table,
    )? {
        return Ok(Prepared::Quiet(pops));
    }
    Ok(Prepared::Events { named, temperature })
}

type CellDeathUpdate = Option<(
    ck_sim::exact_ratio::ExactRatio,
    Option<ck_sim::exact_ratio::ExactRatio>,
    u8,
)>;

struct QuietPop {
    delivery: crate::births::DeliveryPlan,
    cold: crate::cold::ColdState,
    death_updates: [CellDeathUpdate; 10],
}

#[cfg(test)]
fn quiet_populations(
    rules: &Rules,
    place: &crate::PlaceState,
    named: &[Population],
    temperature: i64,
) -> Result<Option<Vec<QuietPop>>, DataError> {
    let cold_index = rules.causes.cause.iter().position(|c| c.id == "cold");
    let eligibility_table = crate::place_death_plan::RulesEligibilityTable::new(rules);
    quiet_populations_with_table(
        rules,
        place,
        named,
        temperature,
        cold_index,
        &eligibility_table,
    )
}

fn collect_cold_amounts(
    rules: &Rules,
    place: &crate::PlaceState,
    homes: &[Population],
    changes: &mut [QuietPop],
    temperature: i64,
    stages: [crate::population::Stage; 5],
) -> Result<Option<Vec<[ck_sim::exact_ratio::ExactRatio; 10]>>, DataError> {
    use crate::population::Sex;
    let mut amounts: Option<Vec<[ck_sim::exact_ratio::ExactRatio; 10]>> = None;
    let exposure = rules.cold.exposure_at(temperature);
    for (index, home) in homes.iter().enumerate() {
        let pop = &place.pops[index];
        let pressure = changes[index]
            .cold
            .hour_with_exposure(
                exposure
                    .as_ref()
                    .ok_or_else(crate::place_death_plan::fail)?,
                pop.clothing_state.condition_pm,
            )
            .ok_or_else(crate::place_death_plan::fail)?;
        if !pressure.is_zero() {
            let table = amounts.get_or_insert_with(|| {
                (0..homes.len())
                    .map(|_| std::array::from_fn(|_| ck_sim::exact_ratio::ExactRatio::ZERO))
                    .collect()
            });
            let values = &mut table[index];
            for stage in stages {
                for sex in [Sex::Man, Sex::Woman] {
                    let cell = crate::deaths::DeathPlans::index(sex, stage);
                    values[cell] = crate::cold::expected_deaths_millionths_validated(
                        &rules.cold,
                        home.cell_count(sex, stage),
                        stage,
                        &pressure,
                        pop.clothing_state.condition_pm,
                    )
                    .ok_or_else(crate::place_death_plan::fail)?;
                }
            }
        }
    }
    Ok(amounts)
}

/// Prepare the small hourly changes. An event needs a full place transaction instead.
fn quiet_populations_with_table(
    rules: &Rules,
    place: &crate::PlaceState,
    named: &[Population],
    temperature: i64,
    cold_index: Option<usize>,
    eligibility_table: &crate::place_death_plan::RulesEligibilityTable<'_>,
) -> Result<Option<Vec<QuietPop>>, DataError> {
    use crate::population::{Sex, Stage};
    const STAGES: [Stage; 5] = [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ];
    if named.len() != place.pops.len() {
        return Err(crate::place_deliveries::fail());
    }
    let mut changes = Vec::with_capacity(named.len());
    let mut homes = Vec::with_capacity(named.len());
    // The real phase completes every delivery check before accruing any cold.
    for (index, census) in named.iter().enumerate() {
        let pop = &place.pops[index];
        let mut delivery = pop.delivery_plan.clone();
        if !delivery.accrue_hour() {
            return Err(crate::place_deliveries::fail());
        }
        let home = place
            .trade
            .anonymous_at_home(index, &pop.cells, census)
            .ok_or_else(crate::place_deliveries::fail)?;
        let eligible = home
            .women
            .adults
            .checked_add(home.women.disabled)
            .ok_or_else(crate::place_deliveries::fail)?;
        if delivery.take_delivery(eligible > 0) {
            return Ok(None);
        }
        changes.push(QuietPop {
            delivery,
            cold: pop.cold_state.clone(),
            death_updates: std::array::from_fn(|_| None),
        });
        homes.push(home);
    }
    let amounts = collect_cold_amounts(rules, place, &homes, &mut changes, temperature, STAGES)?;
    let cold_index = cold_index.ok_or_else(crate::place_death_plan::fail)?;
    let causes_len = rules.causes.cause.len();
    let threshold = ck_sim::exact_ratio::ExactRatio::from(1_000_000);
    let mut eligibility = crate::place_death_plan::PopEligibilityPlan::new(eligibility_table);
    for (index, home) in homes.iter().enumerate() {
        let pop = &place.pops[index];
        eligibility.populate(eligibility_table, pop);
        let pop_amounts = amounts.as_deref().map(|table| &table[index]);
        for stage in STAGES {
            for sex in [Sex::Man, Sex::Woman] {
                let cell = crate::deaths::DeathPlans::index(sex, stage);
                let plan = pop.death_plans.cells[cell]
                    .as_ref()
                    .ok_or_else(crate::place_death_plan::fail)?;
                let cold_amount =
                    pop_amounts.map_or(&ck_sim::exact_ratio::ExactRatio::ZERO, |v| &v[cell]);
                let (carry, cold_credit, next_hour) = plan
                    .preview_hour_validated(causes_len, cold_index, cold_amount)
                    .ok_or_else(crate::place_death_plan::fail)?;
                if carry >= threshold {
                    return Ok(None);
                }
                eligibility.validate_cell(pop, home, sex, stage)?;
                changes[index].death_updates[cell] = Some((carry, cold_credit, next_hour));
            }
        }
    }
    Ok(Some(changes))
}

#[cfg(test)]
#[path = "place_hour/parallel_tests.rs"]
mod parallel_tests;
