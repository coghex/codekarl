//! Noon death plans and the live pools to which their credits apply.

use crate::{
    DataError, PlaceState, Rules,
    deaths::{DayPlan, DeathPlans, Ledger},
    missing_data,
    place_disease::CellPlan,
    population::{Population, Sex, Stage},
};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::HashMap;

pub(crate) fn fail() -> DataError {
    missing_data(
        "deaths.plan".into(),
        "inconsistent census, pool, or daily plan",
    )
}

/// Live eligible counts in cause-table order for one anonymous home cell.
///
/// # Errors
/// Rejects an inconsistent census or condition roster.
pub fn eligible_counts(
    rules: &Rules,
    place: &PlaceState,
    pop_index: usize,
    named: &Population,
    sex: Sex,
    stage: Stage,
) -> Result<Vec<u64>, DataError> {
    let pop = place.pops.get(pop_index).ok_or_else(fail)?;
    let home = place
        .trade
        .anonymous_at_home(pop_index, &pop.cells, named)
        .ok_or_else(fail)?;
    eligible_counts_for_home(rules, pop, &home, sex, stage)
}

// The caller may reuse the same validated home census while the place is immutable.
pub(crate) fn eligible_counts_for_home(
    rules: &Rules,
    pop: &crate::PopState,
    home: &Population,
    sex: Sex,
    stage: Stage,
) -> Result<Vec<u64>, DataError> {
    let people = home.cell_count(sex, stage);
    let cell = DeathPlans::index(sex, stage);
    rules
        .causes
        .cause
        .iter()
        .map(|cause| match cause.category.as_str() {
            "infectious" => {
                if cause.id == "plague_bubonic" || cause.id == "plague_pneumonic" {
                    let p = &pop.disease_state.plague[cell];
                    if [p.susceptible, p.bubonic, p.pneumonic, p.immune]
                        .into_iter()
                        .try_fold(0_u64, u64::checked_add)
                        != Some(people)
                    {
                        return Err(fail());
                    }
                    Ok(if cause.id == "plague_bubonic" {
                        p.bubonic
                    } else {
                        p.pneumonic
                    })
                } else if let Some(track) = pop.disease_state.diseases.get(&cause.id) {
                    let d = &track.cells[cell];
                    if [d.susceptible, d.infected, d.immune]
                        .into_iter()
                        .try_fold(0_u64, u64::checked_add)
                        != Some(people)
                    {
                        return Err(fail());
                    }
                    Ok(d.infected)
                } else {
                    Ok(0)
                }
            }
            "genetic" | "environmental" => {
                let id = match cause.id.as_str() {
                    "haemophilia" => "bleeder",
                    "phenylketonuria" => "pku_mark",
                    id => id,
                };
                let Some(conditions) = &pop.condition_states else {
                    return Ok(0);
                };
                let Ok(pos) = conditions.ids().binary_search_by(|s| s.as_str().cmp(id)) else {
                    return Ok(0);
                };
                let states = conditions
                    .cell(cell)
                    .ok_or_else(fail)?
                    .states()
                    .nth(pos)
                    .ok_or_else(fail)?;
                if states.iter().try_fold(0_u64, |sum, &n| sum.checked_add(n)) != Some(people) {
                    return Err(fail());
                }
                if id == "pku_mark" {
                    states
                        .get(2)
                        .and_then(|a| states.get(3).and_then(|b| a.checked_add(*b)))
                        .ok_or_else(fail)
                } else {
                    states
                        .get(if id == "haemochromatosis" { 2 } else { 1 })
                        .copied()
                        .ok_or_else(fail)
                }
            }
            "childbirth" | "work" => Ok(0),
            _ => Ok(people),
        })
        .collect()
}

#[derive(Clone, Copy)]
enum ConditionCheck {
    Standard(usize),
    Haemochromatosis(usize),
    PkuMark(usize),
}

/// Pre-resolved cause-table breakdown reused across all pops in a place during an hour.
pub(crate) struct RulesEligibilityTable<'a> {
    has_plague: bool,
    disease_ids: Vec<&'a str>,
    condition_ids: Vec<(&'a str, ConditionKind)>,
}

#[derive(Clone, Copy)]
enum ConditionKind {
    Standard,
    Haemochromatosis,
    PkuMark,
}

impl<'a> RulesEligibilityTable<'a> {
    pub(crate) fn new(rules: &'a Rules) -> Self {
        let mut has_plague = false;
        let mut disease_ids = Vec::new();
        let mut condition_ids = Vec::new();
        for cause in &rules.causes.cause {
            match cause.category.as_str() {
                "infectious" => {
                    if cause.id == "plague_bubonic" || cause.id == "plague_pneumonic" {
                        has_plague = true;
                    } else {
                        disease_ids.push(cause.id.as_str());
                    }
                }
                "genetic" | "environmental" => {
                    let id = match cause.id.as_str() {
                        "haemophilia" => "bleeder",
                        "phenylketonuria" => "pku_mark",
                        id => id,
                    };
                    let kind = if id == "pku_mark" {
                        ConditionKind::PkuMark
                    } else if id == "haemochromatosis" {
                        ConditionKind::Haemochromatosis
                    } else {
                        ConditionKind::Standard
                    };
                    condition_ids.push((id, kind));
                }
                _ => {}
            }
        }
        Self {
            has_plague,
            disease_ids,
            condition_ids,
        }
    }
}

/// Pre-resolved per-pop disease and condition pool handles for validating all 10 cells of a
/// quiet pop without repeating `BTreeMap` lookups and binary searches on every cell.
pub(crate) struct PopEligibilityPlan<'a> {
    has_plague: bool,
    diseases: Vec<&'a crate::disease::DiseaseTrack>,
    conditions: Vec<ConditionCheck>,
}

impl<'a> PopEligibilityPlan<'a> {
    pub(crate) fn new(table: &RulesEligibilityTable<'_>) -> Self {
        Self {
            has_plague: table.has_plague,
            diseases: Vec::new(),
            conditions: Vec::new(),
        }
    }

    pub(crate) fn populate(&mut self, table: &RulesEligibilityTable<'_>, pop: &'a crate::PopState) {
        self.has_plague = table.has_plague;
        self.diseases.clear();
        if !pop.disease_state.diseases.is_empty() {
            for &id in &table.disease_ids {
                if let Some(track) = pop.disease_state.diseases.get(id) {
                    self.diseases.push(track);
                }
            }
        }
        self.conditions.clear();
        if let Some(roster) = &pop.condition_states {
            let ids = roster.ids();
            for &(id, kind) in &table.condition_ids {
                if let Ok(pos) = ids.binary_search_by(|s| s.as_str().cmp(id)) {
                    let check = match kind {
                        ConditionKind::PkuMark => ConditionCheck::PkuMark(pos),
                        ConditionKind::Haemochromatosis => ConditionCheck::Haemochromatosis(pos),
                        ConditionKind::Standard => ConditionCheck::Standard(pos),
                    };
                    self.conditions.push(check);
                }
            }
        }
    }

    /// Validates the same disease and condition pool invariants as [`eligible_counts_for_home`]
    /// for one cell, preserving exact per-cell error precedence.
    pub(crate) fn validate_cell(
        &self,
        pop: &crate::PopState,
        home: &Population,
        sex: Sex,
        stage: Stage,
    ) -> Result<(), DataError> {
        let people = home.cell_count(sex, stage);
        let cell = DeathPlans::index(sex, stage);
        if self.has_plague {
            let p = &pop.disease_state.plague[cell];
            if p.susceptible
                .checked_add(p.bubonic)
                .and_then(|s| s.checked_add(p.pneumonic))
                .and_then(|s| s.checked_add(p.immune))
                != Some(people)
            {
                return Err(fail());
            }
        }
        for track in &self.diseases {
            let d = &track.cells[cell];
            if d.susceptible
                .checked_add(d.infected)
                .and_then(|s| s.checked_add(d.immune))
                != Some(people)
            {
                return Err(fail());
            }
        }
        if !self.conditions.is_empty() {
            let roster = pop.condition_states.as_ref().ok_or_else(fail)?;
            let cell_states = roster.cell(cell).ok_or_else(fail)?;
            for &check in &self.conditions {
                let (pos, min_need) = match check {
                    ConditionCheck::Standard(pos) => (pos, 0_u8),
                    ConditionCheck::Haemochromatosis(pos) => (pos, 1_u8),
                    ConditionCheck::PkuMark(pos) => (pos, 2_u8),
                };
                let states = cell_states.states().nth(pos).ok_or_else(fail)?;
                if states.iter().try_fold(0_u64, |sum, &n| sum.checked_add(n)) != Some(people) {
                    return Err(fail());
                }
                match min_need {
                    0 => {
                        states.get(1).ok_or_else(fail)?;
                    }
                    1 => {
                        states.get(2).ok_or_else(fail)?;
                    }
                    _ => {
                        states
                            .get(2)
                            .and_then(|a| states.get(3).and_then(|b| a.checked_add(*b)))
                            .ok_or_else(fail)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Replace all noon plans atomically, retaining and capping signed prior credits.
/// Disease deaths are exact people from the pre-transition snapshot.
///
/// # Errors
/// Rejects malformed expectations, rosters, or an unfinished prior plan.
#[expect(
    clippy::too_many_lines,
    reason = "Applies steady, disease, nutrient vulnerability and per-cell day plans atomically."
)]
pub fn plan(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    diseases: &[CellPlan],
) -> Result<(), DataError> {
    let mut expected = crate::place_steady::expectations(rules, place, named)?;
    let million = ExactRatio::from(1_000_000_u64);
    if !diseases.is_empty() {
        let mut infectious_cause = HashMap::<&str, usize>::new();
        for (index, cause) in rules.causes.cause.iter().enumerate() {
            if cause.category == "infectious" {
                infectious_cause.entry(cause.id.as_str()).or_insert(index);
            }
        }
        for disease in diseases {
            let cause = *infectious_cause
                .get(disease.disease.as_str())
                .ok_or_else(fail)?;
            let amount = expected
                .get_mut(disease.pop)
                .and_then(|p| p.get_mut(disease.cell))
                .and_then(|c| c.get_mut(cause))
                .ok_or_else(fail)?;
            if !disease.deaths.is_zero() {
                *amount += &disease.deaths * &million;
            }
        }
    }
    let has_causes = !rules.causes.cause.is_empty();
    let mut rules_checked = false;
    let thresh = rules.food_energy.vulnerability_threshold_pm;
    let mut pop_vuln_factors = Vec::with_capacity(rules.causes.cause.len());
    for (pop_index, cells) in expected.iter_mut().enumerate() {
        let pop = place.pops.get(pop_index).ok_or_else(fail)?;
        if !has_causes {
            continue;
        }
        if !rules_checked {
            if !rules.food_energy.valid() {
                return Err(fail());
            }
            rules_checked = true;
        }
        let store = &pop.consumption.nutrients;
        let a_m = store.millionths(1);
        let c_m = store.millionths(0);
        let d_m = store.millionths(4);
        let well_fed = thresh[0] > 0
            && thresh[1] > 0
            && thresh[2] > 0
            && (0..=1_000_000).contains(&a_m)
            && (0..=1_000_000).contains(&c_m)
            && (0..=1_000_000).contains(&d_m)
            && a_m >= i64::from(thresh[0]) * 1000
            && c_m >= i64::from(thresh[1]) * 1000
            && d_m >= i64::from(thresh[2]) * 1000;
        if well_fed {
            continue;
        }
        pop_vuln_factors.clear();
        for cause in &rules.causes.cause {
            let vuln =
                crate::food_energy::vulnerability_validated(&rules.food_energy, &cause.id, store)
                    .ok_or_else(fail)?;
            pop_vuln_factors.push(
                (vuln != 1_000_000).then(|| ExactRatio::from_signed(i128::from(vuln), 1_000_000)),
            );
        }
        for causes in cells.iter_mut() {
            for (amount, factor) in causes.iter_mut().zip(&pop_vuln_factors) {
                if let Some(factor) = factor
                    && !amount.is_zero()
                {
                    *amount *= factor;
                }
            }
        }
    }
    let mut next_plans = Vec::with_capacity(named.len());
    for (pop_index, census) in named.iter().enumerate() {
        let pop = place.pops.get(pop_index).ok_or_else(fail)?;
        let home = place
            .trade
            .anonymous_at_home(pop_index, &pop.cells, census)
            .ok_or_else(fail)?;
        let mut pop_cells: [Option<DayPlan>; 10] = std::array::from_fn(|_| None);
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            for sex in [Sex::Man, Sex::Woman] {
                let cell = DeathPlans::index(sex, stage);
                let eligible = eligible_counts_for_home(rules, pop, &home, sex, stage)?;
                let ledger = if let Some(previous) = &pop.death_plans.cells[cell] {
                    previous
                        .clone()
                        .finish(&rules.causes, &eligible)
                        .ok_or_else(fail)?
                } else {
                    Ledger::new(rules.causes.cause.len())
                };
                pop_cells[cell] = Some(
                    DayPlan::new(
                        ledger,
                        std::mem::take(&mut expected[pop_index][cell]),
                        &rules.causes,
                    )
                    .ok_or_else(fail)?,
                );
            }
        }
        next_plans.push(pop_cells);
    }
    for (pop, cells) in place.pops.iter_mut().zip(next_plans) {
        pop.death_plans.cells = cells;
    }
    Ok(())
}
/// Accrue one hour and remove due people from their live cause pools atomically.
/// `cold` contains exact millionths per pop and cell for this hour.
///
/// # Errors
/// Rejects invalid plans, pools, cold values, or counter overflow without mutation.
pub fn hour(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    cold: &[[ExactRatio; 10]],
) -> Result<(), DataError> {
    let mut next = place.clone();
    hour_in_place(rules, &mut next, named, cold, None)?;
    *place = next;
    Ok(())
}

pub(crate) fn hour_in_place(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    cold: &[[ExactRatio; 10]],
    mut book: Option<&mut crate::contracts::ContractBook>,
) -> Result<(), DataError> {
    if named.len() != place.pops.len() || cold.len() != named.len() {
        return Err(fail());
    }
    let cold_index = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "cold")
        .ok_or_else(fail)?;
    let next = &mut *place;
    for (pop_index, census) in named.iter().enumerate() {
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            for sex in [Sex::Man, Sex::Woman] {
                let cell = DeathPlans::index(sex, stage);
                let mut plan = next.pops[pop_index].death_plans.cells[cell]
                    .take()
                    .ok_or_else(fail)?;
                if !plan.hour(&rules.causes, cold_index, &cold[pop_index][cell]) {
                    return Err(fail());
                }
                loop {
                    let counts = eligible_counts(rules, &*next, pop_index, census, sex, stage)?;
                    let allowed = counts.iter().map(|&n| n > 0).collect::<Vec<_>>();
                    let Some(index) = plan.take(&rules.causes, &allowed) else {
                        break;
                    };
                    let cause = &rules.causes.cause[index];
                    let fixed = match cause.category.as_str() {
                        "infectious" => Some(match cause.id.as_str() {
                            "plague_bubonic" => {
                                crate::place_deaths::CausePool::Disease("plague", 1)
                            }
                            "plague_pneumonic" => {
                                crate::place_deaths::CausePool::Disease("plague", 2)
                            }
                            id => crate::place_deaths::CausePool::Disease(id, 1),
                        }),
                        "genetic" | "environmental" => Some(match cause.id.as_str() {
                            "haemophilia" => {
                                crate::place_deaths::CausePool::Condition("bleeder", 1)
                            }
                            "haemochromatosis" => {
                                crate::place_deaths::CausePool::Condition("haemochromatosis", 2)
                            }
                            "phenylketonuria" => crate::place_deaths::CausePool::Condition(
                                "pku_mark",
                                if matches!(stage, Stage::Infant | Stage::Child) {
                                    2
                                } else {
                                    3
                                },
                            ),
                            id => crate::place_deaths::CausePool::Condition(id, 1),
                        }),
                        _ => None,
                    };
                    if let Some(book) = book.as_deref_mut() {
                        crate::place_deaths::remove_with_estates(
                            rules, &mut *next, pop_index, census, sex, stage, fixed, book,
                        )?;
                    } else {
                        crate::place_deaths::remove(
                            rules, &mut *next, pop_index, census, sex, stage, fixed,
                        )?;
                    }
                    if !next.pops[pop_index].demography.death(&cause.id, sex) {
                        return Err(fail());
                    }
                    if cause.id == "homicide" && !next.security.violence.record_homicide() {
                        return Err(fail());
                    }
                    next.pops[pop_index].counters.current.deaths = next.pops[pop_index]
                        .counters
                        .current
                        .deaths
                        .checked_add(1)
                        .ok_or_else(fail)?;
                    next.counters.current.deaths = next
                        .counters
                        .current
                        .deaths
                        .checked_add(1)
                        .ok_or_else(fail)?;
                }
                next.pops[pop_index].death_plans.cells[cell] = Some(plan);
            }
        }
    }
    Ok(())
}
/// Create zero-expectation plans at an opening hour, preserving morning cold accrual until noon.
///
/// # Errors
/// Rejects malformed cause data, clock hour, or an already-started plan atomically.
pub fn opening(rules: &Rules, place: &mut PlaceState, clock_hour: u8) -> Result<(), DataError> {
    if clock_hour >= 24 || !rules.causes.cause.iter().any(|cause| cause.id == "cold") {
        return Err(fail());
    }
    let mut next = place.clone();
    for pop in &mut next.pops {
        opening_pop(rules, pop, clock_hour)?;
    }
    *place = next;
    Ok(())
}

/// Create zero-expectation plans for one newly created pop at an hour boundary.
///
/// # Errors
/// Rejects malformed cause data, clock hour, or an already-started plan without mutation.
pub fn opening_pop(
    rules: &Rules,
    pop: &mut crate::PopState,
    clock_hour: u8,
) -> Result<(), DataError> {
    if clock_hour >= 24 {
        return Err(fail());
    }
    let cold = rules
        .causes
        .cause
        .iter()
        .position(|c| c.id == "cold")
        .ok_or_else(fail)?;
    let zero = ExactRatio::ZERO;
    let mut next = pop.clone();
    for slot in &mut next.death_plans.cells {
        if slot.is_some() {
            return Err(fail());
        }
        let mut plan = DayPlan::new(
            Ledger::new(rules.causes.cause.len()),
            vec![zero.clone(); rules.causes.cause.len()],
            &rules.causes,
        )
        .ok_or_else(fail)?;
        for _ in 0..((clock_hour + 12) % 24) {
            if !plan.hour(&rules.causes, cold, &zero) {
                return Err(fail());
            }
        }
        *slot = Some(plan);
    }
    *pop = next;
    Ok(())
}
/// Apply one hour's protected cold exposure and the death carry together.
///
/// # Errors
/// Rejects invalid inputs or state without modifying the place.
pub fn hour_at_temperature(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    temperature_tenths: i64,
) -> Result<(), DataError> {
    let mut next = place.clone();
    hour_at_temperature_in_place(rules, &mut next, named, temperature_tenths, None)?;
    *place = next;
    Ok(())
}

pub(crate) fn hour_at_temperature_in_place(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    temperature_tenths: i64,
    book: Option<&mut crate::contracts::ContractBook>,
) -> Result<(), DataError> {
    if named.len() != place.pops.len() {
        return Err(fail());
    }
    let next = &mut *place;
    let mut cold = Vec::with_capacity(named.len());
    for (index, census) in named.iter().enumerate() {
        let pop = &next.pops[index];
        let home = next
            .trade
            .anonymous_at_home(index, &pop.cells, census)
            .ok_or_else(fail)?;
        let clothing = pop.clothing_state.condition_pm;
        let pressure = next.pops[index]
            .cold_state
            .hour(&rules.cold, temperature_tenths, clothing)
            .ok_or_else(fail)?;
        let mut amounts = std::array::from_fn(|_| ExactRatio::ZERO);
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            for sex in [Sex::Man, Sex::Woman] {
                let cell = DeathPlans::index(sex, stage);
                amounts[cell] = crate::cold::expected_deaths(
                    &rules.cold,
                    home.cell_count(sex, stage),
                    stage,
                    &pressure,
                    clothing,
                )
                .ok_or_else(fail)?
                    * ExactRatio::from(1_000_000_u64);
            }
        }
        cold.push(amounts);
    }
    hour_in_place(rules, &mut *next, named, &cold, book)?;
    Ok(())
}
