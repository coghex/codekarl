//! Per-person hourly mortality for named characters, outside anonymous quotas.

use crate::{Character, Error, events::age_on};
use ck_economy::{PlaceState, Rules, deaths::DeathPlans, population::Population};
use ck_sim::GameTime;
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::collections::BTreeMap;
use std::sync::Arc;

fn zero() -> ExactRatio {
    ExactRatio::ZERO
}

fn scale(value: i64, per_point: i64) -> ExactRatio {
    let value = 1_000_000_000_i128 + i128::from(per_point) * (i128::from(value) - 10_000);
    ExactRatio::from_signed(value.max(300_000_000), 1_000_000_000)
}

fn per_person_millionths(value: &ExactRatio, people: u64) -> ExactRatio {
    if value.is_zero() {
        return ExactRatio::ZERO;
    }
    if let Some(denom) = u128::from(people).checked_mul(1_000_000) {
        value / ExactRatio::from(denom)
    } else {
        value / (BigInt::from(people) * 1_000_000_u32)
    }
}

/// Precomputed rules-only conservative upper-bound metadata shared across all places
/// during one hourly named-mortality pass.
#[derive(Clone, Debug)]
pub struct HourlyRulesBound {
    inner: Option<Arc<HourlyRulesSafe>>,
}

#[derive(Clone, Debug)]
struct HourlyRulesSafe {
    steady_ppb: u64,
    constitution_idx: usize,
    longevity_idx: usize,
    pop_cause_indices: Vec<usize>,
    vuln_cause_indices: Vec<usize>,
}

impl HourlyRulesBound {
    /// Validate the static rules invariants once per hour so per-place groups avoid
    /// repeating `BTreeSet` construction and full cause/rule scans.
    #[must_use]
    pub fn new(rules: &Rules) -> Self {
        Self {
            inner: compute_rules_safe(rules).map(Arc::new),
        }
    }
}

fn rules_bounds_valid(rules: &Rules) -> bool {
    let causes = &rules.causes.cause;
    let mut ids = std::collections::BTreeSet::new();
    let death = &rules.lifecycle.death;
    let age_bound = death.live_exponent.iter().all(|factor| {
        factor
            .to_u128()
            .and_then(|v| v.checked_mul(u128::from(death.live_age_ppb)))
            .is_some_and(|v| v <= 1_000_000_000_000_000_000)
    });
    causes.len() <= 64
        && causes.iter().filter(|c| c.category == "genetic").count() <= 8
        && causes.iter().all(|c| {
            let sum: u64 = c.hours.iter().map(|&v| u64::from(v)).sum();
            !c.id.is_empty()
                && ids.insert(&c.id)
                && c.hours.len() == 24
                && sum > 0
                && c.hours.iter().all(|&v| u64::from(v) * 4 <= sum)
        })
        && age_bound
        && rules.food_energy.valid()
        && rules.steady_deaths.valid()
        && rules
            .steady_deaths
            .accident_ppm
            .iter()
            .chain(rules.steady_deaths.suicide_ppm.iter().flatten())
            .chain(rules.steady_deaths.homicide_ppm.iter().flatten())
            .all(|v| *v <= 10_000)
        && rules.steady_deaths.abandonment_ppm <= 10_000
        && rules
            .steady_deaths
            .genetic_ppm
            .values()
            .flatten()
            .all(|v| *v <= 1_000_000)
        && rules.weight.valid()
        && rules.weight.starvation.iter().all(|p| p[1] <= 6_000)
        && rules.weight.starvation_stage_pm.iter().all(|v| *v <= 2_000)
        && rules.weight.starvation_men_pm <= 1_200
        && rules.cold.valid()
        && rules.cold.rate_pm_year.iter().all(|v| *v <= 250)
}

fn steady_bound_ppb(rules: &Rules) -> Option<u64> {
    let sd = &rules.steady_deaths;
    let max_acc = u128::from(sd.accident_ppm.iter().copied().max().unwrap_or(0));
    let max_child_sex = u128::from(
        sd.child_accident_sex_pm
            .iter()
            .copied()
            .max()
            .unwrap_or(1000)
            .max(1000),
    );
    let max_sat = u128::from(
        sd.satisfaction
            .iter()
            .map(|p| u64::try_from(p[1].max(0)).unwrap_or(0))
            .max()
            .unwrap_or(0),
    );
    let max_hun = u128::from(
        sd.hunger
            .iter()
            .map(|p| u64::try_from(p[1].max(0)).unwrap_or(0))
            .max()
            .unwrap_or(0),
    );
    let max_sui = u128::from(sd.suicide_ppm.iter().flatten().copied().max().unwrap_or(0));
    let max_hom = u128::from(sd.homicide_ppm.iter().flatten().copied().max().unwrap_or(0));
    let max_abn = u128::from(sd.abandonment_ppm);
    let denom = 365_u128 * 4;
    let steady_ppb = (max_acc * max_child_sex).div_ceil(denom)
        + (max_sui * max_sat).div_ceil(denom)
        + (max_hom * max_sat).div_ceil(denom)
        + (max_abn * max_hun).div_ceil(denom);
    u64::try_from(steady_ppb).ok()
}

fn compute_rules_safe(rules: &Rules) -> Option<HourlyRulesSafe> {
    let constitution_idx = ck_economy::genetics::ATTRIBUTES
        .iter()
        .position(|a| *a == "constitution")?;
    let longevity_idx = ck_economy::genetics::ATTRIBUTES
        .iter()
        .position(|a| *a == "longevity")?;
    if !rules_bounds_valid(rules) {
        return None;
    }
    let steady_ppb = steady_bound_ppb(rules)?;
    let causes = &rules.causes.cause;
    let pop_cause_indices = causes
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            (c.category == "infectious"
                || c.category == "environmental"
                || c.id == "haemochromatosis")
                .then_some(i)
        })
        .collect();
    let vuln_cause_indices = causes
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            rules
                .food_energy
                .vulnerabilities
                .contains_key(&c.id)
                .then_some(i)
        })
        .collect();
    Some(HourlyRulesSafe {
        steady_ppb,
        constitution_idx,
        longevity_idx,
        pop_cause_indices,
        vuln_cause_indices,
    })
}

fn cold_bound_ppb(rules: &Rules, temperature: i64) -> Option<u64> {
    let exposure = rules.cold.exposure_at(temperature)?;
    if exposure > ExactRatio::from(20) {
        return None;
    }
    if exposure.is_zero() {
        Some(0_u64)
    } else if exposure <= ExactRatio::from(1) {
        Some(100_000_u64)
    } else {
        Some(2_000_000_u64)
    }
}

fn pop_expectation_ppb(expectation: &ExactRatio, people: u64) -> Option<u64> {
    if expectation.is_zero() {
        return Some(0);
    }
    if let Some((num, den)) = expectation.unsigned_parts()
        && let Some(dp) = den.checked_mul(u128::from(people))
        && dp.checked_mul(1_000_000).is_some()
    {
        // `dp * 1_000 < dp * 1_000_000 <= u128::MAX`, so the reduced denominator `d` of
        // `v = expectation / (people * 1_000_000)` is guaranteed to fit in `u128`.
        if num > dp * 1_000 {
            return None;
        }
        // Only take the unreduced fast path when `num * 350_000_000` fits in `u128`,
        // guaranteeing the reduced numerator `n <= num` also never overflows `n * 350_000_000`.
        if num.checked_mul(350_000_000).is_some() {
            let add = u64::try_from((num * 350).div_ceil(dp)).unwrap_or(350_000);
            return Some(add);
        }
    }
    let v = per_person_millionths(expectation, people);
    if v < zero() || v > ExactRatio::from_signed(1, 1000) {
        return None;
    }
    let add = match v.unsigned_parts() {
        Some((n, d)) => n
            .checked_mul(350_000_000)
            .and_then(|num| u64::try_from(num.div_ceil(d)).ok())
            .unwrap_or(350_000),
        None => 350_000,
    };
    Some(add)
}

#[derive(Clone, Default)]
enum RulesBound {
    #[default]
    Unchecked,
    Unsafe,
    Safe {
        rules: Arc<HourlyRulesSafe>,
        cold_ppb: u64,
    },
}

#[derive(Clone, Copy, Default)]
enum CachedBound {
    #[default]
    Unchecked,
    Unsafe,
    Bound(u64),
}

/// Shared population-derived rates for one immutable place snapshot and hour.
#[derive(Default)]
pub struct PopulationRates {
    rates: BTreeMap<(usize, usize, usize), ExactRatio>,
    /// Cached `anonymous_at_home` per pop index so we never recompute it per cause.
    home_at: Vec<Option<Population>>,
    /// Cached place-wide fallback rate keyed by `(cell, cause)` when a pop has 0 anonymous people in `cell`.
    place_fallback: BTreeMap<(usize, usize), ExactRatio>,
    /// Cached place-wide fallback `pop_ppb` upper bound for each of the 10 demographic cells.
    place_fallback_ppb: [CachedBound; 10],
    /// Per `(pop * 10 + cell)` conservative upper bound in parts-per-billion on the sum of
    /// population causes (infectious + environmental + haemochromatosis) × max constitution (1.4) × max share (1/4).
    safe_cells_ppb: Vec<CachedBound>,
    /// Per `pop` validated maximum malnutrition vulnerability multiplier across all causes, in millionths.
    pop_max_vuln_millionths: Vec<CachedBound>,
    /// Cached `when.date()` for the current `(when)` hour so we don't recompute calendar division per person.
    cached_date: Option<(GameTime, Option<ck_sim::Date>)>,
    /// Cached rule validity + conservative steady-cause and cold upper bounds in parts-per-billion.
    safe_rules_info: RulesBound,
}

impl PopulationRates {
    /// Construct place-local rates initialized from a precomputed [`HourlyRulesBound`],
    /// avoiding repeated per-place rule validation and calendar conversion.
    #[must_use]
    pub fn with_rules_bound(
        rules: &Rules,
        bound: &HourlyRulesBound,
        temperature: i64,
        when: GameTime,
        today: Option<ck_sim::Date>,
    ) -> Self {
        let safe_rules_info = match (&bound.inner, cold_bound_ppb(rules, temperature)) {
            (Some(safe), Some(cold_ppb)) => RulesBound::Safe {
                rules: Arc::clone(safe),
                cold_ppb,
            },
            _ => RulesBound::Unsafe,
        };
        Self {
            cached_date: Some((when, today)),
            safe_rules_info,
            ..Self::default()
        }
    }

    fn home_for(
        &mut self,
        place: &PlaceState,
        named: &[Population],
        pop_index: usize,
    ) -> Result<Population, Error> {
        if self.home_at.len() < place.pops.len() {
            self.home_at.resize(place.pops.len(), None);
        }
        if let Some(home) = &self.home_at[pop_index] {
            return Ok(home.clone());
        }
        let pop = place.pops.get(pop_index).ok_or(Error::MissingPop)?;
        let census = named.get(pop_index).ok_or(Error::Lifecycle)?;
        let home = place
            .trade
            .anonymous_at_home(pop_index, &pop.cells, census)
            .ok_or(Error::Lifecycle)?;
        self.home_at[pop_index] = Some(home.clone());
        Ok(home)
    }

    fn place_fallback_rate(
        &mut self,
        place: &PlaceState,
        named: &[Population],
        person: ck_economy::population::PersonCell,
        cause: usize,
    ) -> Result<ExactRatio, Error> {
        let cell = DeathPlans::index(person.sex, person.stage);
        let key = (cell, cause);
        if let Some(rate) = self.place_fallback.get(&key) {
            return Ok(rate.clone());
        }
        let mut place_total = zero();
        let mut place_people = 0_u64;
        for index in 0..place.pops.len() {
            let home = self.home_for(place, named, index)?;
            let people = home.cell_count(person.sex, person.stage);
            let expectation = place.pops[index].death_plans.cells[cell]
                .as_ref()
                .ok_or(Error::Lifecycle)?
                .expected()
                .get(cause)
                .ok_or(Error::Lifecycle)?;
            if !expectation.is_zero() {
                place_total += expectation;
            }
            place_people = place_people.checked_add(people).ok_or(Error::Overflow)?;
        }
        let rate = if place_people > 0 {
            per_person_millionths(&place_total, place_people)
        } else {
            zero()
        };
        self.place_fallback.insert(key, rate.clone());
        Ok(rate)
    }

    fn rate(
        &mut self,
        place: &PlaceState,
        named: &[Population],
        pop_index: usize,
        person: ck_economy::population::PersonCell,
        cause: usize,
    ) -> Result<ExactRatio, Error> {
        let cell = DeathPlans::index(person.sex, person.stage);
        let key = (pop_index, cell, cause);
        if let Some(rate) = self.rates.get(&key) {
            return Ok(rate.clone());
        }
        let home = self.home_for(place, named, pop_index)?;
        let people = home.cell_count(person.sex, person.stage);
        let rate = if people > 0 {
            let expectation = place.pops[pop_index].death_plans.cells[cell]
                .as_ref()
                .ok_or(Error::Lifecycle)?
                .expected()
                .get(cause)
                .ok_or(Error::Lifecycle)?;
            per_person_millionths(expectation, people)
        } else {
            self.place_fallback_rate(place, named, person, cause)?
        };
        self.rates.insert(key, rate.clone());
        Ok(rate)
    }
}

/// Whether the seeded hit roll is provably above all of this person's causes.
/// Falls back to the exact calculation outside the deliberately narrow bounds.
/// Only applies when work odds are absent. Uses a tight, sound per-person upper
/// bound in parts-per-billion so almost every non-lethal roll skips `BigInt` work.
#[expect(
    clippy::too_many_arguments,
    reason = "The conservative check verifies the same snapshot as exact mortality."
)]
pub fn provably_misses(
    rules: &Rules,
    place: &PlaceState,
    named: &[Population],
    person: &Character,
    when: GameTime,
    temperature: i64,
    seed: u64,
    rates: &mut PopulationRates,
) -> bool {
    let draw = crate::store::character_stream_first_draw(seed, person.id, "hourly.death", when);
    provably_misses_draw(rules, place, named, person, when, temperature, draw, rates)
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The conservative check verifies the same snapshot as exact mortality."
)]
fn provably_misses_draw(
    rules: &Rules,
    place: &PlaceState,
    named: &[Population],
    person: &Character,
    when: GameTime,
    temperature: i64,
    draw: u64,
    rates: &mut PopulationRates,
) -> bool {
    if matches!(rates.safe_rules_info, RulesBound::Unchecked) {
        rates.safe_rules_info = match (
            compute_rules_safe(rules),
            cold_bound_ppb(rules, temperature),
        ) {
            (Some(safe), Some(cold_ppb)) => RulesBound::Safe {
                rules: Arc::new(safe),
                cold_ppb,
            },
            _ => RulesBound::Unsafe,
        };
    }
    let RulesBound::Safe {
        rules: ref safe_rules,
        cold_ppb,
    } = rates.safe_rules_info
    else {
        return false;
    };
    let steady_ppb = safe_rules.steady_ppb;
    let constitution_idx = safe_rules.constitution_idx;
    let longevity_idx = safe_rules.longevity_idx;
    if named.len() != place.pops.len() || person.pop.place != place.id {
        return false;
    }
    let Ok(index) = usize::try_from(person.pop.slot) else {
        return false;
    };
    let Some(pop) = place.pops.get(index) else {
        return false;
    };
    if rates.pop_max_vuln_millionths.len() < place.pops.len() {
        rates
            .pop_max_vuln_millionths
            .resize(place.pops.len(), CachedBound::Unchecked);
    }
    let max_vuln_millionths = match rates.pop_max_vuln_millionths[index] {
        CachedBound::Bound(bound) => bound,
        CachedBound::Unsafe => return false,
        CachedBound::Unchecked => {
            let store = &pop.consumption.nutrients;
            let thresh = rules.food_energy.vulnerability_threshold_pm;
            let a_m = store.millionths(1);
            let c_m = store.millionths(0);
            let d_m = store.millionths(4);
            let cached = if !(0..=1_000_000).contains(&a_m)
                || !(0..=1_000_000).contains(&c_m)
                || !(0..=1_000_000).contains(&d_m)
            {
                CachedBound::Unsafe
            } else if a_m >= i64::from(thresh[0]) * 1000
                && c_m >= i64::from(thresh[1]) * 1000
                && d_m >= i64::from(thresh[2]) * 1000
            {
                CachedBound::Bound(1_000_000_u64)
            } else {
                let mut max_v = 1_000_000_u64;
                let mut ok = true;
                let vuln_indices = match &rates.safe_rules_info {
                    RulesBound::Safe { rules, .. } => rules.vuln_cause_indices.as_slice(),
                    _ => &[],
                };
                for &cause_idx in vuln_indices {
                    let cause = &rules.causes.cause[cause_idx];
                    if let Some(v) = ck_economy::food_energy::vulnerability_validated(
                        &rules.food_energy,
                        &cause.id,
                        store,
                    )
                    .and_then(|v| u64::try_from(v).ok())
                    {
                        max_v = max_v.max(v);
                    } else {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    CachedBound::Bound(max_v)
                } else {
                    CachedBound::Unsafe
                }
            };
            rates.pop_max_vuln_millionths[index] = cached;
            match cached {
                CachedBound::Bound(bound) => bound,
                CachedBound::Unsafe | CachedBound::Unchecked => return false,
            }
        }
    };
    let today = match rates.cached_date {
        Some((cached_when, Some(d))) if cached_when == when => d,
        Some((cached_when, None)) if cached_when == when => return false,
        _ => {
            let date = when.date().ok();
            rates.cached_date = Some((when, date));
            match date {
                Some(d) => d,
                None => return false,
            }
        }
    };
    let Ok(birth) = person.birth.date() else {
        return false;
    };
    let cell = person.population_cell_on_dates(birth, today);
    let age = age_on(birth, today);
    if age > 104
        || pop.clothing_state.condition_pm > 1000
        || pop.cold_state.cover_pm > 1000
        || pop.consumption.food_part_pm > 1000
        || !(-100..=100).contains(&pop.consumption.satisfaction)
    {
        return false;
    }
    if person.genetics.value[constitution_idx] < 0 || person.genetics.value[longevity_idx] < 0 {
        return false;
    }
    let base = person.base_weight(&rules.genetics);
    if base <= 0 {
        return false;
    }
    let Ok(share_millionths) =
        i64::try_from(i128::from(person.shown_weight()) * 1_000_000 / i128::from(base))
    else {
        return false;
    };
    let cell_idx = DeathPlans::index(cell.sex, cell.stage);
    let slot = index * 10 + cell_idx;
    if rates.safe_cells_ppb.len() < place.pops.len() * 10 {
        rates
            .safe_cells_ppb
            .resize(place.pops.len() * 10, CachedBound::Unchecked);
    }
    let pop_ppb = match rates.safe_cells_ppb[slot] {
        CachedBound::Bound(bound) => bound,
        CachedBound::Unsafe => return false,
        CachedBound::Unchecked => {
            let Ok(home) = rates.home_for(place, named, index) else {
                rates.safe_cells_ppb[slot] = CachedBound::Unsafe;
                return false;
            };
            let has_pop_causes = match &rates.safe_rules_info {
                RulesBound::Safe { rules, .. } => !rules.pop_cause_indices.is_empty(),
                _ => false,
            };
            let people = home.cell_count(cell.sex, cell.stage);
            let cached = if !has_pop_causes {
                CachedBound::Bound(0)
            } else if people == 0 {
                match rates.place_fallback_ppb[cell_idx] {
                    CachedBound::Unchecked => {
                        let mut place_people = 0_u64;
                        let mut ok = true;
                        for pop_idx in 0..place.pops.len() {
                            let Ok(pop_home) = rates.home_for(place, named, pop_idx) else {
                                ok = false;
                                break;
                            };
                            let Some(sum) =
                                place_people.checked_add(pop_home.cell_count(cell.sex, cell.stage))
                            else {
                                ok = false;
                                break;
                            };
                            place_people = sum;
                        }
                        let mut sum_ppb = 0_u64;
                        if ok {
                            let pop_causes = match &rates.safe_rules_info {
                                RulesBound::Safe { rules, .. } => {
                                    rules.pop_cause_indices.as_slice()
                                }
                                _ => &[],
                            };
                            for &cause_idx in pop_causes {
                                let mut place_total = zero();
                                for pop_state in &place.pops {
                                    let Some(expectation) = pop_state.death_plans.cells[cell_idx]
                                        .as_ref()
                                        .and_then(|plan| plan.expected().get(cause_idx))
                                    else {
                                        ok = false;
                                        break;
                                    };
                                    if !expectation.is_zero() {
                                        place_total += expectation;
                                    }
                                }
                                if !ok {
                                    break;
                                }
                                if place_people > 0 && !place_total.is_zero() {
                                    let Some(add) = pop_expectation_ppb(&place_total, place_people)
                                    else {
                                        ok = false;
                                        break;
                                    };
                                    sum_ppb = sum_ppb.saturating_add(add);
                                }
                            }
                        }
                        let bound = if ok {
                            CachedBound::Bound(sum_ppb)
                        } else {
                            CachedBound::Unsafe
                        };
                        rates.place_fallback_ppb[cell_idx] = bound;
                        bound
                    }
                    existing => existing,
                }
            } else {
                let mut sum_ppb = 0_u64;
                let mut ok = true;
                if let Some(plan) = place.pops[index].death_plans.cells[cell_idx].as_ref() {
                    let expected = plan.expected();
                    let pop_causes = match &rates.safe_rules_info {
                        RulesBound::Safe { rules, .. } => rules.pop_cause_indices.as_slice(),
                        _ => &[],
                    };
                    for &cause_idx in pop_causes {
                        let Some(expectation) = expected.get(cause_idx) else {
                            ok = false;
                            break;
                        };
                        let Some(add) = pop_expectation_ppb(expectation, people) else {
                            ok = false;
                            break;
                        };
                        sum_ppb = sum_ppb.saturating_add(add);
                    }
                } else {
                    ok = false;
                }
                if ok {
                    CachedBound::Bound(sum_ppb)
                } else {
                    CachedBound::Unsafe
                }
            };
            rates.safe_cells_ppb[slot] = cached;
            match cached {
                CachedBound::Bound(bound) => bound,
                CachedBound::Unsafe | CachedBound::Unchecked => return false,
            }
        }
    };
    let starvation_ppb = if rules
        .weight
        .starvation
        .last()
        .is_some_and(|p| p[1] == 0 && share_millionths >= p[0] * 1000)
    {
        0_u64
    } else {
        14_000_000_u64
    };
    let age_ppb = if age < rules.lifecycle.death.live_age_from {
        0_u64
    } else {
        2_000_000_u64
    };
    let genetic_ppb = if person.genetics.mendelian.values().any(|t| t.shows) {
        8_000_000_u64
    } else {
        0_u64
    };
    let direct_ppb = u128::from(steady_ppb)
        + u128::from(cold_ppb)
        + u128::from(starvation_ppb)
        + u128::from(age_ppb)
        + u128::from(genetic_ppb);
    let scaled_direct_ppb = direct_ppb
        .checked_mul(u128::from(max_vuln_millionths))
        .map_or(1_000_000_000, |n| n.div_ceil(1_000_000));
    let total_ppb = scaled_direct_ppb.saturating_add(u128::from(pop_ppb));
    if total_ppb >= 1_000_000_000 {
        return false;
    }
    u128::from(draw) * 1_000_000_000 > (total_ppb << 64)
}

/// Construct hourly cause chances for one named person from the current plans.
/// `work_ppm_year` is the job's annual rate when the character holds a job.
///
/// # Errors
/// Rejects inconsistent censuses, plans, dates, weights or rules.
pub fn hourly_odds(
    rules: &Rules,
    place: &PlaceState,
    named: &[Population],
    person: &Character,
    when: GameTime,
    temperature_tenths: i64,
    work_ppm_year: Option<&ExactRatio>,
) -> Result<Vec<(String, ExactRatio)>, Error> {
    hourly_odds_cached(
        rules,
        place,
        named,
        person,
        when,
        temperature_tenths,
        work_ppm_year,
        &mut PopulationRates::default(),
    )
}

/// Construct hourly chances while sharing population rates for this place snapshot.
/// Create a fresh cache whenever the place, census, or hour changes.
///
/// # Errors
/// Rejects inconsistent censuses, plans, dates, weights or rules.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "The ordered causes share the character, population and cached snapshot inputs."
)]
pub fn hourly_odds_cached(
    rules: &Rules,
    place: &PlaceState,
    named: &[Population],
    person: &Character,
    when: GameTime,
    temperature_tenths: i64,
    work_ppm_year: Option<&ExactRatio>,
    rates: &mut PopulationRates,
) -> Result<Vec<(String, ExactRatio)>, Error> {
    if named.len() != place.pops.len() || person.pop.place != place.id {
        return Err(Error::Lifecycle);
    }
    let index = usize::try_from(person.pop.slot).map_err(|_| Error::Overflow)?;
    let pop = place.pops.get(index).ok_or(Error::MissingPop)?;
    let cell = person.population_cell(when)?;
    let today = when.date().map_err(|_| Error::Event)?;
    let birth = person.birth.date().map_err(|_| Error::Event)?;
    let age = age_on(birth, today);
    let stat = |name: &str| {
        ck_economy::genetics::ATTRIBUTES
            .iter()
            .position(|s| *s == name)
            .ok_or(Error::Lifecycle)
    };
    let constitution = scale(person.genetics.value[stat("constitution")?], -40_000);
    let longevity = scale(person.genetics.value[stat("longevity")?], -50_000);
    let base_weight = person.base_weight(&rules.genetics);
    if base_weight <= 0 {
        return Err(Error::Lifecycle);
    }
    // The character's shown weight against its own base weight, both in grams, as whole millionths.
    let share_millionths =
        i64::try_from(i128::from(person.shown_weight()) * 1_000_000 / i128::from(base_weight))
            .map_err(|_| Error::Overflow)?;
    let cold_pressure = pop
        .cold_state
        .pressure(&rules.cold, temperature_tenths)
        .ok_or(Error::Lifecycle)?;
    let cold = ck_economy::cold::expected_deaths(
        &rules.cold,
        1,
        cell.stage,
        &cold_pressure,
        pop.clothing_state.condition_pm,
    )
    .ok_or(Error::Lifecycle)?;
    let mut food_energy_validated = false;
    let mut result = Vec::with_capacity(rules.causes.cause.len());
    for (cause_index, cause) in rules.causes.cause.iter().enumerate() {
        let hourly_share = cause
            .share(usize::from(today.hour))
            .ok_or(Error::Lifecycle)?;
        let chance = match cause.id.as_str() {
            "cold" => cold.clone(),
            "age" => {
                let death = &rules.lifecycle.death;
                if age < death.live_age_from {
                    zero()
                } else {
                    let factor = death
                        .live_age_factor(age)
                        .to_u128()
                        .ok_or(Error::Overflow)?;
                    ExactRatio::new(
                        BigInt::from(factor) * BigInt::from(death.live_age_ppb),
                        BigInt::from(1_000_000_000_u64) * BigInt::from(1_000_000_000_u64) * 365,
                    ) * &longevity
                        * hourly_share
                }
            }
            "work" => {
                work_ppm_year.cloned().unwrap_or_else(zero) / BigInt::from(1_000_000_u64 * 365)
                    * hourly_share
            }
            "starvation" | "accident" | "suicide" | "homicide" | "abandonment" => {
                let annual = rules
                    .steady_deaths
                    .annual_ppm(
                        &cause.id,
                        cell.sex,
                        cell.stage,
                        share_millionths,
                        &rules.weight,
                        pop.consumption.satisfaction,
                        pop.consumption.food_part_pm,
                    )
                    .ok_or(Error::Lifecycle)?;
                let modifier = if cause.id == "starvation" {
                    constitution.clone()
                } else {
                    ExactRatio::ONE
                };
                annual / BigInt::from(1_000_000_u64 * 365) * modifier * hourly_share
            }
            _ if cause.category == "infectious"
                || cause.category == "environmental"
                || cause.id == "haemochromatosis" =>
            {
                // The noon plan already carries the pop's malnutrition factor, so skip the one below.
                let chance = rates.rate(place, named, index, cell, cause_index)?
                    * &constitution
                    * hourly_share;
                result.push((cause.id.clone(), chance));
                continue;
            }
            _ if cause.category == "genetic" => {
                let trait_name = if cause.id == "haemophilia" {
                    "bleeder"
                } else {
                    &cause.id
                };
                let affected = person
                    .genetics
                    .mendelian
                    .get(trait_name)
                    .is_some_and(|trait_| trait_.shows);
                let stage = match cell.stage {
                    ck_economy::population::Stage::Infant => 0,
                    ck_economy::population::Stage::Child => 1,
                    ck_economy::population::Stage::Adult
                    | ck_economy::population::Stage::Disabled => 2,
                    ck_economy::population::Stage::Elder => 3,
                };
                let rate = if affected {
                    rules
                        .steady_deaths
                        .genetic_ppm
                        .get(&cause.id)
                        .map_or(0, |rates| rates[stage])
                } else {
                    0
                };
                ExactRatio::from_signed(i128::from(rate), i128::from(1_000_000_u64 * 365))
                    * &constitution
                    * hourly_share
            }
            _ => zero(),
        };
        if !food_energy_validated {
            if !rules.food_energy.valid() {
                return Err(Error::Lifecycle);
            }
            food_energy_validated = true;
        }
        let vulnerability = ExactRatio::new(
            ck_economy::food_energy::vulnerability_validated(
                &rules.food_energy,
                &cause.id,
                &pop.consumption.nutrients,
            )
            .ok_or(Error::Lifecycle)?
            .into(),
            1_000_000.into(),
        );
        result.push((cause.id.clone(), chance * vulnerability));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_person_millionths_matches_separate_divisions() {
        let values = [
            ExactRatio::from_signed(0, 7),
            ExactRatio::from_signed(2, 4),
            ExactRatio::from_signed(-7, 11),
            ExactRatio::new((BigInt::from(1_u8) << 200) + 1, 3.into()),
        ];
        for value in &values {
            for people in [1, 2, 50, 100_000, u64::MAX] {
                let reference = value / BigInt::from(people) / BigInt::from(1_000_000_u32);
                let actual = per_person_millionths(value, people);
                assert_eq!(
                    (actual.numer(), actual.denom()),
                    (reference.numer(), reference.denom())
                );
            }
        }
    }

    #[test]
    fn genetic_scale_matches_the_original_exact_reduction() {
        for value in [i64::MIN, -1, 0, 9_999, 10_000, 10_001, 100_000, i64::MAX] {
            for per_point in [i64::MIN, -50_000, -40_000, 0, 1, i64::MAX] {
                let raw = 1_000_000_000_i128 + i128::from(per_point) * (i128::from(value) - 10_000);
                let reference =
                    ExactRatio::new(raw.max(300_000_000).into(), 1_000_000_000_u64.into());
                let actual = scale(value, per_point);
                assert_eq!(
                    (actual.numer(), actual.denom()),
                    (reference.numer(), reference.denom()),
                    "value={value} per_point={per_point}"
                );
            }
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "One snapshot carries a planned and a direct cause through the real noon plan."
    )]
    fn malnutrition_factor_is_applied_once_to_planned_and_direct_causes() {
        const DISEASED: usize = 4; // Adult men, in `DeathPlans::index` order.
        let rules = ck_economy::fixtures::shipped();
        let adults = |count| {
            let mut cells = Population::default();
            cells.men.adults = count;
            cells
        };
        let mut place = ck_economy::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        pop.cells = adults(11);
        pop.workers = 11;
        pop.dependents = 0;
        pop.disease_state.plague[DISEASED] = ck_economy::disease::PlagueCell::new(10, 0, 0, 0);
        pop.consumption.nutrients.units = [0; 6];
        let nutrients = pop.consumption.nutrients;
        let named = [adults(1)];
        let factor = |cause: &str| {
            let millionths =
                ck_economy::food_energy::vulnerability(&rules.food_energy, cause, &nutrients)
                    .unwrap();
            assert!(millionths > 1_000_000, "{cause}: {millionths}");
            ExactRatio::from_signed(millionths.into(), 1_000_000)
        };

        // The real noon plan, with half a measles death expected among the ten anonymous men.
        let deaths = ExactRatio::from_signed(1, 2);
        ck_economy::place_death_plan::plan(
            &rules,
            &mut place,
            &named,
            &[ck_economy::place_disease::CellPlan {
                pop: 0,
                cell: DISEASED,
                disease: "measles".into(),
                flows: ck_economy::disease::DailyFlows {
                    infections: zero(),
                    recoveries: zero(),
                    waning: zero(),
                    immunity: true,
                },
                deaths: deaths.clone(),
            }],
        )
        .unwrap();

        let date = |year, hour| {
            GameTime::from_date(ck_sim::Date {
                year,
                month: 10,
                day: 9,
                hour,
            })
            .unwrap()
        };
        let mut genetics = crate::GeneticRecord::default();
        genetics.value.fill(10_000);
        genetics.value[0] = 170_000;
        genetics.value[1] = 70_000;
        let constitution = ck_economy::genetics::ATTRIBUTES
            .iter()
            .position(|name| *name == "constitution")
            .unwrap();
        // Five points above the middle: four fifths of the average risk.
        genetics.value[constitution] = 15_000;
        let mut person = Character {
            id: 7,
            name: "Person".into(),
            sex: crate::Sex::Male,
            birth: date(730, 0),
            death: None,
            pop: crate::PopLocator {
                place: place.id.clone(),
                slot: 0,
            },
            father: crate::UNKNOWN,
            mother: crate::UNKNOWN,
            spouses: Vec::new(),
            children: Vec::new(),
            office: None,
            full_until: None,
            genetics: Box::new(genetics),
            personality: crate::PersonalityRecord::default(),
            life: Box::default(),
            ties: Box::default(),
        };
        person.life.weight = 70_000;

        let odds = hourly_odds(&rules, &place, &named, &person, date(768, 12), 100, None).unwrap();
        let row = |id: &str| {
            let index = rules.causes.cause.iter().position(|c| c.id == id).unwrap();
            assert_eq!(odds[index].0, id);
            (
                index,
                rules.causes.cause[index].share(12).unwrap(),
                &odds[index].1,
            )
        };

        // Homicide is computed for the person, not read from the plan, so the factor is still due.
        let (_, share, chance) = row("homicide");
        let annual = rules
            .steady_deaths
            .annual_ppm(
                "homicide",
                ck_economy::population::Sex::Man,
                ck_economy::population::Stage::Adult,
                1_000_000,
                &rules.weight,
                place.pops[0].consumption.satisfaction,
                1000,
            )
            .unwrap();
        assert!(annual > zero());
        assert_eq!(
            chance,
            &(annual / BigInt::from(1_000_000_u64 * 365) * share * factor("homicide"))
        );

        let (measles, share, chance) = row("measles");
        let planned = &place.pops[0].death_plans.cells[DISEASED]
            .as_ref()
            .unwrap()
            .expected()[measles];
        assert_eq!(
            planned,
            &(deaths * BigInt::from(1_000_000) * factor("measles")),
            "the plan already carries the factor"
        );
        let expected =
            planned / BigInt::from(10 * 1_000_000) * ExactRatio::from_signed(4, 5) * share;
        assert_eq!(
            chance,
            &expected,
            "measles: actual / expected = {:?}",
            chance / &expected
        );
    }

    fn healthy_mortality_fixture() -> (Rules, PlaceState, [Population; 1], Character, GameTime) {
        let rules = ck_economy::fixtures::shipped();
        let mut adults = Population::default();
        adults.men.adults = 10;
        let mut named_adults = Population::default();
        named_adults.men.adults = 1;
        let mut place = ck_economy::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        pop.cells = adults;
        pop.workers = 10;
        pop.dependents = 0;
        let adult_men = DeathPlans::index(
            ck_economy::population::Sex::Man,
            ck_economy::population::Stage::Adult,
        );
        pop.disease_state.plague[adult_men] = ck_economy::disease::PlagueCell::new(9, 0, 0, 0);
        // Full nutrients (1_000_000 millionths = 100%) so vulnerability is 1.0x.
        pop.consumption.nutrients.units = [1_000_000; 6];
        let named = [named_adults];
        ck_economy::place_death_plan::plan(&rules, &mut place, &named, &[]).unwrap();

        let date = |year, hour| {
            GameTime::from_date(ck_sim::Date {
                year,
                month: 6,
                day: 15,
                hour,
            })
            .unwrap()
        };
        let mut genetics = crate::GeneticRecord::default();
        genetics.value.fill(10_000);
        genetics.value[0] = 170_000;
        genetics.value[1] = 70_000;
        let mut person = Character {
            id: 11,
            name: "Healthy".into(),
            sex: crate::Sex::Male,
            birth: date(738, 0),
            death: None,
            pop: crate::PopLocator {
                place: place.id.clone(),
                slot: 0,
            },
            father: crate::UNKNOWN,
            mother: crate::UNKNOWN,
            spouses: Vec::new(),
            children: Vec::new(),
            office: None,
            full_until: None,
            genetics: Box::new(genetics),
            personality: crate::PersonalityRecord::default(),
            life: Box::default(),
            ties: Box::default(),
        };
        person.life.weight = person.base_weight(&rules.genetics);
        (rules, place, named, person, date(768, 12))
    }

    fn assert_sound_at_temp(
        rules: &Rules,
        place: &PlaceState,
        named: &[Population],
        person: &Character,
        when: GameTime,
        temp: i64,
    ) {
        let mut r = PopulationRates::default();
        let odds =
            hourly_odds_cached(rules, place, named, person, when, temp, None, &mut r).unwrap();
        let total: ExactRatio = odds.iter().map(|(_, c)| c).sum();
        let scale = BigInt::from(1_u8) << 64;
        let hit_limit = (total.numer() * &scale) / total.denom();
        let hit_draw = u64::try_from(&hit_limit).unwrap_or(u64::MAX);
        for draw in [0_u64, hit_draw.saturating_sub(1), hit_draw] {
            assert!(
                !provably_misses_draw(rules, place, named, person, when, temp, draw, &mut r),
                "provably_misses_draw skipped hitting draw {draw} at temp {temp}"
            );
        }
    }

    #[test]
    fn provably_misses_tight_bound_is_sound_and_catches_mid_draws() {
        let (rules, place, named, person, when) = healthy_mortality_fixture();
        let mut rates = PopulationRates::default();
        // Healthy person at mild temperature: tight ppb bound skips draws far below 1 << 61.
        assert!(provably_misses_draw(
            &rules,
            &place,
            &named,
            &person,
            when,
            120,
            1_u64 << 54,
            &mut rates,
        ));
        assert_sound_at_temp(&rules, &place, &named, &person, when, 120);

        // Edge case: clothing_pm == 0 (3x cold factor), cover_pm == 0, mild and severe frost.
        let mut cold_place = place.clone();
        cold_place.pops[0].clothing_state.condition_pm = 0;
        cold_place.pops[0].cold_state.cover_pm = 0;
        assert_sound_at_temp(&rules, &cold_place, &named, &person, when, 0);
        assert_sound_at_temp(&rules, &cold_place, &named, &person, when, -200);

        // Edge case: depleted nutrients -> vulnerability > 1.0x -> bound scales by max_vuln_millionths
        // and stays sound across temperatures while still fast-skipping high draws at mild temperature.
        let mut malnourished = place.clone();
        malnourished.pops[0].consumption.nutrients.units = [0; 6];
        assert_sound_at_temp(&rules, &malnourished, &named, &person, when, 120);
        assert_sound_at_temp(&rules, &malnourished, &named, &person, when, -200);
        let mut r = PopulationRates::default();
        assert!(provably_misses_draw(
            &rules,
            &malnourished,
            &named,
            &person,
            when,
            120,
            1_u64 << 56,
            &mut r,
        ));

        // Edge case: overfull nutrient stores (> FULL_STORE) reject in `hourly_odds_cached`
        // with `Error::Lifecycle`, so `provably_misses_draw` must never suppress that error.
        for idx in [0, 1, 4] {
            let mut overfull = place.clone();
            overfull.pops[0].consumption.nutrients.units[idx] =
                ck_economy::food_energy::FULL_STORE + 1;
            let mut r = PopulationRates::default();
            assert!(!provably_misses_draw(
                &rules,
                &overfull,
                &named,
                &person,
                when,
                140,
                1_u64 << 54,
                &mut r,
            ));
            assert_eq!(
                hourly_odds_cached(&rules, &overfull, &named, &person, when, 140, None, &mut r),
                Err(Error::Lifecycle)
            );
        }
    }

    #[test]
    fn provably_misses_handles_large_reduced_population_fraction() {
        let (rules, mut big_frac_place, named, person, when) = healthy_mortality_fixture();
        let adult_men = DeathPlans::index(
            ck_economy::population::Sex::Man,
            ck_economy::population::Stage::Adult,
        );
        // Large reduced population fraction `(10^35 - 1) / 10^38` where `n * 350_000_000`
        // overflows `u128` must fall back to the conservative 350_000 ppb cap, never underestimate.
        let cause = rules
            .causes
            .cause
            .iter()
            .position(|row| row.category == "infectious")
            .unwrap();
        let mut expected = vec![ExactRatio::ZERO; rules.causes.cause.len()];
        let num = BigInt::from(10_u128.pow(35) - 1) * 9_000_000_u64;
        let den = BigInt::from(10_u128.pow(38));
        expected[cause] = ExactRatio::new(num, den);
        big_frac_place.pops[0].death_plans.cells[adult_men] = Some(
            ck_economy::deaths::DayPlan::new(
                ck_economy::deaths::Ledger::new(expected.len()),
                expected,
                &rules.causes,
            )
            .unwrap(),
        );
        // Use temperature 140 so cold exposure is zero (`cold_ppb == 0`), isolating the
        // population bound: a saturating-mul bug would drop the total bound to ~6,427 ppb.
        assert_sound_at_temp(&rules, &big_frac_place, &named, &person, when, 140);
        let mut r = PopulationRates::default();
        // ~8,526 ppb draw (well below smallpox noon chance ~38,462 ppb) must NOT be fast-skipped.
        let draw_8526_ppb = u64::try_from((8_526_u128 << 64) / 1_000_000_000).unwrap();
        assert!(!provably_misses_draw(
            &rules,
            &big_frac_place,
            &named,
            &person,
            when,
            140,
            draw_8526_ppb,
            &mut r,
        ));
    }

    #[test]
    fn provably_misses_handles_genetic_trait_at_and_above_cap() {
        let (mut rules, place, named, mut person, when) = healthy_mortality_fixture();
        // Showing genetic trait (`bleeder` -> `haemophilia`) at the exact 1_000_000 ppm cap:
        // must never skip exact hitting draws, and still fast-skips draws safely above 8_000_000 ppb.
        rules
            .steady_deaths
            .genetic_ppm
            .insert("haemophilia".into(), [1_000_000; 4]);
        person.genetics.mendelian.insert(
            "bleeder".into(),
            crate::Mendel {
                copies: 2,
                shows: true,
            },
        );
        assert_sound_at_temp(&rules, &place, &named, &person, when, 140);
        let mut r = PopulationRates::default();
        // 1 << 59 is ~31.25M ppb (well above the 8M genetic + steady allowance, below 1 << 61).
        assert!(provably_misses_draw(
            &rules,
            &place,
            &named,
            &person,
            when,
            140,
            1_u64 << 59,
            &mut r,
        ));

        // Any genetic rate above the 1_000_000 ppm cap must force exact evaluation.
        rules
            .steady_deaths
            .genetic_ppm
            .insert("haemophilia".into(), [1_000_001; 4]);
        let mut r = PopulationRates::default();
        assert!(!provably_misses_draw(
            &rules,
            &place,
            &named,
            &person,
            when,
            140,
            u64::MAX,
            &mut r,
        ));
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "Fallback parity test verifies nonzero infectious expectation, bounds, and u128 division."
    )]
    fn place_fallback_rates_and_bounds_match_uncached_across_multiple_zero_anon_pops() {
        let (rules, _, named_one, mut person_a, when) = healthy_mortality_fixture();
        // Pop 0 has 10 adult men with 1 named -> 9 anonymous with plague.
        // Pops 1 and 2 have 1 adult man each, all named (0 anonymous), forcing the place fallback.
        let mut place = ck_economy::fixtures::place(&rules, 3);
        let adult_men = DeathPlans::index(
            ck_economy::population::Sex::Man,
            ck_economy::population::Stage::Adult,
        );
        place.pops[0].cells = Population::default();
        place.pops[0].cells.men.adults = 10;
        place.pops[0].workers = 10;
        place.pops[0].dependents = 0;
        place.pops[0].disease_state.plague[adult_men] =
            ck_economy::disease::PlagueCell::new(9, 0, 0, 0);
        place.pops[0].consumption.nutrients.units = [1_000_000; 6];
        for slot in [1, 2] {
            place.pops[slot].cells = Population::default();
            place.pops[slot].cells.men.adults = 1;
            place.pops[slot].workers = 1;
            place.pops[slot].dependents = 0;
            place.pops[slot].consumption.nutrients.units = [1_000_000; 6];
        }

        let mut named_b = Population::default();
        named_b.men.adults = 1;
        let named = [named_one[0].clone(), named_b.clone(), named_b];
        ck_economy::place_death_plan::plan(&rules, &mut place, &named, &[]).unwrap();

        // Inject a nonzero infectious expectation in pop 0's adult men plan (9 anonymous people):
        // 9_000 millionths / 9 people = 1_000 millionths = 1/1000 per person (within fast-path cap),
        // giving pop_ppb = 350_000 ppb in the shared place fallback for both named-only pops 1 and 2.
        let cause_idx = rules
            .causes
            .cause
            .iter()
            .position(|c| c.category == "infectious")
            .unwrap();
        let mut expected = vec![ExactRatio::ZERO; rules.causes.cause.len()];
        expected[cause_idx] = ExactRatio::from(9_000);
        place.pops[0].death_plans.cells[adult_men] = Some(
            ck_economy::deaths::DayPlan::new(
                ck_economy::deaths::Ledger::new(expected.len()),
                expected,
                &rules.causes,
            )
            .unwrap(),
        );

        person_a.pop.slot = 1;
        let mut person_b = person_a.clone();
        person_b.id = 12;
        person_b.pop.slot = 2;

        // A 100_000 ppb draw sits well above steady causes (< 20_000 ppb) but below the 350_000 ppb
        // place-wide fallback bound, so it distinguishes nonzero fallback rates from zero.
        let draw_100k_ppb = u64::try_from((100_000_u128 << 64) / 1_000_000_000).unwrap();
        let draw_1m_ppb = u64::try_from((1_000_000_u128 << 64) / 1_000_000_000).unwrap();
        let mut shared = PopulationRates::default();
        for person in [&person_a, &person_b] {
            let mut fresh = PopulationRates::default();
            let actual =
                hourly_odds_cached(&rules, &place, &named, person, when, 140, None, &mut shared)
                    .unwrap();
            let expected =
                hourly_odds_cached(&rules, &place, &named, person, when, 140, None, &mut fresh)
                    .unwrap();
            assert_eq!(actual, expected);
            assert!(
                actual[cause_idx].1 > ExactRatio::ZERO,
                "fallback infectious rate must be nonzero"
            );
            assert_sound_at_temp(&rules, &place, &named, person, when, 140);
            assert!(
                !provably_misses_draw(
                    &rules,
                    &place,
                    &named,
                    person,
                    when,
                    140,
                    draw_100k_ppb,
                    &mut shared
                ),
                "nonzero place fallback bound must not fast-skip a 100_000 ppb draw"
            );
            assert!(
                provably_misses_draw(
                    &rules,
                    &place,
                    &named,
                    person,
                    when,
                    140,
                    draw_1m_ppb,
                    &mut shared
                ),
                "draw above total bound must still fast-skip"
            );
            assert_eq!(
                provably_misses_draw(
                    &rules,
                    &place,
                    &named,
                    person,
                    when,
                    140,
                    draw_100k_ppb,
                    &mut shared
                ),
                provably_misses_draw(
                    &rules,
                    &place,
                    &named,
                    person,
                    when,
                    140,
                    draw_100k_ppb,
                    &mut fresh
                ),
            );
        }
        // Also verify zero fast-path and large-people u128 division in per_person_millionths.
        assert_eq!(
            per_person_millionths(&ExactRatio::ZERO, 1),
            ExactRatio::ZERO
        );
        let value = ExactRatio::from_signed(17, 19);
        assert_eq!(
            per_person_millionths(&value, u64::MAX),
            &value / (BigInt::from(u64::MAX) * 1_000_000_u32)
        );
    }

    #[test]
    fn provably_misses_rejects_overfull_store_with_empty_vulnerabilities_and_keeps_strict_zero_draw()
     {
        let (mut rules, mut place, named, person, when) = healthy_mortality_fixture();
        rules.food_energy.vulnerabilities.clear();
        place.pops[0].consumption.nutrients.units[0] = ck_economy::food_energy::FULL_STORE + 1;
        let mut r = PopulationRates::default();
        assert!(!provably_misses_draw(
            &rules,
            &place,
            &named,
            &person,
            when,
            140,
            u64::MAX,
            &mut r,
        ));

        let (mut zero_rules, zero_place, named, person, when) = healthy_mortality_fixture();
        zero_rules.steady_deaths.accident_ppm = [0; 4];
        zero_rules.steady_deaths.suicide_ppm = [[0; 4]; 2];
        zero_rules.steady_deaths.homicide_ppm = [[0; 4]; 2];
        zero_rules.steady_deaths.abandonment_ppm = 0;
        let mut r = PopulationRates::default();
        assert!(!provably_misses_draw(
            &zero_rules,
            &zero_place,
            &named,
            &person,
            when,
            140,
            0,
            &mut r,
        ));
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "Lazy food-energy validation test covers all four precedence cases."
    )]
    fn hourly_odds_cached_preserves_lazy_food_energy_validation_precedence() {
        let (base_rules, place, named, person, when) = healthy_mortality_fixture();
        // 1. Empty causes with invalid food_energy succeeds (no cause reaches vulnerability).
        let mut empty_causes = base_rules.clone();
        empty_causes.causes.cause.clear();
        empty_causes.food_energy.minimum_bmi = 0;
        let mut r = PopulationRates::default();
        assert_eq!(
            hourly_odds_cached(
                &empty_causes,
                &place,
                &named,
                &person,
                when,
                140,
                None,
                &mut r
            ),
            Ok(Vec::new())
        );

        // 2. Exclusively population-derived causes with invalid food_energy succeed.
        let mut pop_only = base_rules.clone();
        let inf = pop_only
            .causes
            .cause
            .iter()
            .find(|c| c.category == "infectious")
            .unwrap()
            .clone();
        let mut pop_only_place = place.clone();
        let adult_men = DeathPlans::index(
            ck_economy::population::Sex::Man,
            ck_economy::population::Stage::Adult,
        );
        pop_only.causes.cause = vec![inf];
        pop_only_place.pops[0].death_plans.cells[adult_men] = Some(
            ck_economy::deaths::DayPlan::new(
                ck_economy::deaths::Ledger::new(1),
                vec![ExactRatio::ZERO],
                &pop_only.causes,
            )
            .unwrap(),
        );
        pop_only.food_energy.minimum_bmi = 0;
        let mut r = PopulationRates::default();
        assert!(
            hourly_odds_cached(
                &pop_only,
                &pop_only_place,
                &named,
                &person,
                when,
                140,
                None,
                &mut r,
            )
            .is_ok()
        );

        // 3. Direct cause with invalid food_energy fails with Error::Lifecycle.
        let mut invalid_direct = base_rules.clone();
        invalid_direct.food_energy.minimum_bmi = 0;
        let mut r = PopulationRates::default();
        assert_eq!(
            hourly_odds_cached(
                &invalid_direct,
                &place,
                &named,
                &person,
                when,
                140,
                None,
                &mut r,
            ),
            Err(Error::Lifecycle)
        );

        // 4. An earlier population-rate error (Error::Overflow) retains precedence over invalid
        // food_energy (which would otherwise fail with Error::Lifecycle if validated eagerly).
        let mut precedence_rules = base_rules.clone();
        let inf = precedence_rules
            .causes
            .cause
            .iter()
            .find(|c| c.category == "infectious")
            .unwrap()
            .clone();
        let cold = precedence_rules
            .causes
            .cause
            .iter()
            .find(|c| c.id == "cold")
            .unwrap()
            .clone();
        precedence_rules.causes.cause = vec![inf, cold];
        precedence_rules.food_energy.minimum_bmi = 0;
        let mut prec_place = ck_economy::fixtures::place(&precedence_rules, 3);
        prec_place.pops[0].cells = Population::default();
        prec_place.pops[0].cells.men.adults = 1;
        prec_place.pops[1].cells = Population::default();
        prec_place.pops[1].cells.men.adults = u64::MAX;
        prec_place.pops[2].cells = Population::default();
        prec_place.pops[2].cells.men.adults = 1;
        for pop in &mut prec_place.pops {
            pop.death_plans.cells[adult_men] = Some(
                ck_economy::deaths::DayPlan::new(
                    ck_economy::deaths::Ledger::new(2),
                    vec![ExactRatio::ZERO, ExactRatio::ZERO],
                    &precedence_rules.causes,
                )
                .unwrap(),
            );
        }
        let mut prec_named = vec![Population::default(); 3];
        prec_named[0].men.adults = 1;
        let mut r = PopulationRates::default();
        assert_eq!(
            hourly_odds_cached(
                &precedence_rules,
                &prec_place,
                &prec_named,
                &person,
                when,
                140,
                None,
                &mut r,
            ),
            Err(Error::Overflow)
        );
    }

    #[test]
    fn character_stream_first_draw_and_pop_expectation_ppb_match_reference() {
        let when = GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 10,
            day: 9,
            hour: 12,
        })
        .unwrap();
        for (seed, id, purpose) in [
            (0, 0, "hourly.death"),
            (42, 7, "hourly.death"),
            (u64::MAX, u64::MAX, "test.purpose"),
        ] {
            assert_eq!(
                crate::store::character_stream_first_draw(seed, id, purpose, when),
                crate::character_stream(seed, id, purpose, when).draw()
            );
        }
        let reference = |exp: &ExactRatio, people: u64| -> Option<u64> {
            let v = per_person_millionths(exp, people);
            if v < zero() || v > ExactRatio::from_signed(1, 1000) {
                return None;
            }
            Some(match v.unsigned_parts() {
                Some((n, d)) => n
                    .checked_mul(350_000_000)
                    .and_then(|num| u64::try_from(num.div_ceil(d)).ok())
                    .unwrap_or(350_000),
                None => 350_000,
            })
        };
        let ten_34: BigInt = BigInt::from(10_u32).pow(34);
        let reducible_num: BigInt = BigInt::from(180_u32) * &ten_34;
        let reducible_den: BigInt = &ten_34 + 1_u32;
        let coprime_big_num: BigInt = (BigInt::from(1_u8) << 105) + 3_u32;
        let coprime_big_den: BigInt = (BigInt::from(1_u8) << 105) + 5_u32;
        let large_den: BigInt = (BigInt::from(1_u8) << 100) + 1_u32;
        let den_2_110: BigInt = (BigInt::from(1_u8) << 110) + 1_u32;
        let huge_den: BigInt = (BigInt::from(1_u8) << 120) + 1_u32;
        for (exp, people, expected) in [
            (ExactRatio::ZERO, 10_u64, Some(0_u64)),
            (ExactRatio::from_signed(-1, 10), 10, None),
            (ExactRatio::from_signed(10_000, 1), 10, Some(350_000)),
            (ExactRatio::from_signed(10_001, 1), 10, None),
            (ExactRatio::from_signed(1, 1), 10, Some(35)),
            (ExactRatio::new(BigInt::from(1_u8), large_den), 10, Some(1)),
            // Reduced denominator (2^110 + 1) * 10^6 exceeds u128::MAX -> original fallback returns 350_000.
            (
                ExactRatio::new(BigInt::from(1_u8), den_2_110),
                1,
                Some(350_000),
            ),
            // Unreduced num * 350 overflows u128, but reduced fraction (9 * 10^6 cancels) yields 7_000.
            (
                ExactRatio::new(reducible_num, reducible_den),
                9,
                Some(7_000),
            ),
            // Unreduced num * 350 fits in u128, but reduced n * 350_000_000 overflows -> 350_000.
            (
                ExactRatio::new(coprime_big_num, coprime_big_den),
                1,
                Some(350_000),
            ),
            (
                ExactRatio::new(BigInt::from(1_u8), huge_den),
                10,
                Some(350_000),
            ),
        ] {
            assert_eq!(pop_expectation_ppb(&exp, people), expected);
            assert_eq!(pop_expectation_ppb(&exp, people), reference(&exp, people));
        }
    }

    #[test]
    fn hourly_rules_bound_matches_default_rates_for_safe_fallback_and_unsafe() {
        let (rules, _, _, mut person, when) = healthy_mortality_fixture();
        let mut place = ck_economy::fixtures::place(&rules, 2);
        person.pop = crate::PopLocator {
            place: place.id.clone(),
            slot: 0,
        };
        place.pops[0].cells.men.adults = 1;
        place.pops[1].cells.men.adults = 25;
        let adult_men = DeathPlans::index(
            ck_economy::population::Sex::Man,
            ck_economy::population::Stage::Adult,
        );
        let causes_len = rules.causes.cause.len();
        for pop in &mut place.pops {
            pop.death_plans.cells[adult_men] = Some(
                ck_economy::deaths::DayPlan::new(
                    ck_economy::deaths::Ledger::new(causes_len),
                    vec![ExactRatio::ZERO; causes_len],
                    &rules.causes,
                )
                .unwrap(),
            );
        }
        let mut named = vec![Population::default(); 2];
        named[0].men.adults = 1;
        let bound = HourlyRulesBound::new(&rules);
        let today = when.date().ok();
        let mut default_rates = PopulationRates::default();
        let mut bound_rates = PopulationRates::with_rules_bound(&rules, &bound, 140, when, today);
        for seed in 0..16 {
            assert_eq!(
                provably_misses(
                    &rules,
                    &place,
                    &named,
                    &person,
                    when,
                    140,
                    seed,
                    &mut bound_rates,
                ),
                provably_misses(
                    &rules,
                    &place,
                    &named,
                    &person,
                    when,
                    140,
                    seed,
                    &mut default_rates,
                )
            );
        }
        let mut bad_rules = rules.clone();
        bad_rules.food_energy.minimum_bmi = 0;
        let bad_bound = HourlyRulesBound::new(&bad_rules);
        let mut bad_rates =
            PopulationRates::with_rules_bound(&bad_rules, &bad_bound, 140, when, today);
        assert!(!provably_misses(
            &bad_rules,
            &place,
            &named,
            &person,
            when,
            140,
            42,
            &mut bad_rates,
        ));
    }

    #[test]
    fn direct_only_rules_return_zero_pop_bound_without_consulting_plans_or_other_pops() {
        let (mut rules, mut place, named_one, mut person, when) = healthy_mortality_fixture();
        // Retain only the direct accident cause so pop_cause_indices is empty.
        rules.causes.cause.retain(|c| c.id == "accident");
        assert_eq!(rules.causes.cause.len(), 1);
        let adult_men = DeathPlans::index(
            ck_economy::population::Sex::Man,
            ck_economy::population::Stage::Adult,
        );
        // 1. Active cell (people > 0) with missing death plan must still skip via Bound(0).
        place.pops[0].death_plans.cells[adult_men] = None;
        let bound = HourlyRulesBound::new(&rules);
        let today = when.date().ok();
        let mut bound_rates = PopulationRates::with_rules_bound(&rules, &bound, 120, when, today);
        let mut default_rates = PopulationRates::default();
        assert!(provably_misses(
            &rules,
            &place,
            &named_one,
            &person,
            when,
            120,
            42,
            &mut bound_rates,
        ));
        assert!(provably_misses(
            &rules,
            &place,
            &named_one,
            &person,
            when,
            120,
            42,
            &mut default_rates,
        ));
        // 2. Zero-anonymous cell (people == 0 in pop 0) with an inconsistent unrelated pop 1
        // must also return Bound(0) without scanning pop 1.
        let mut two_pop = ck_economy::fixtures::place(&rules, 2);
        person.pop = crate::PopLocator {
            place: two_pop.id.clone(),
            slot: 0,
        };
        two_pop.pops[0].cells.men.adults = 1;
        two_pop.pops[0].consumption.nutrients.units = [1_000_000; 6];
        two_pop.pops[1].cells.men.adults = 0;
        let mut two_named = vec![Population::default(); 2];
        two_named[0].men.adults = 1; // pop 0 has 0 anonymous adult men
        two_named[1].men.adults = 5; // pop 1 named > total -> home_for(1) would fail
        let mut bound_rates_2 = PopulationRates::with_rules_bound(&rules, &bound, 120, when, today);
        let mut default_rates_2 = PopulationRates::default();
        assert!(provably_misses(
            &rules,
            &two_pop,
            &two_named,
            &person,
            when,
            120,
            42,
            &mut bound_rates_2,
        ));
        assert!(provably_misses(
            &rules,
            &two_pop,
            &two_named,
            &person,
            when,
            120,
            42,
            &mut default_rates_2,
        ));
    }
}
