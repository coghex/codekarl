//! Per-person hourly mortality for named characters, outside anonymous quotas.

use crate::{Character, Error, events::age_on};
use ck_economy::{PlaceState, Rules, deaths::DeathPlans, population::Population};
use ck_sim::GameTime;
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::collections::BTreeMap;

fn zero() -> ExactRatio {
    ExactRatio::ZERO
}

fn scale(value: i64, per_point: i64) -> ExactRatio {
    let value = 1_000_000_000_i128 + i128::from(per_point) * (i128::from(value) - 10_000);
    ExactRatio::from_signed(value.max(300_000_000), 1_000_000_000)
}

fn per_person_millionths(value: &ExactRatio, people: u64) -> ExactRatio {
    value / (BigInt::from(people) * 1_000_000_u32)
}

fn population_rate(
    place: &PlaceState,
    named: &[Population],
    pop_index: usize,
    person: ck_economy::population::PersonCell,
    cause: usize,
) -> Result<ExactRatio, Error> {
    let pop = place.pops.get(pop_index).ok_or(Error::MissingPop)?;
    let census = named.get(pop_index).ok_or(Error::Lifecycle)?;
    let home = place
        .trade
        .anonymous_at_home(pop_index, &pop.cells, census)
        .ok_or(Error::Lifecycle)?;
    let people = home.cell_count(person.sex, person.stage);
    let cell = DeathPlans::index(person.sex, person.stage);
    if people > 0 {
        let expectation = pop.death_plans.cells[cell]
            .as_ref()
            .ok_or(Error::Lifecycle)?
            .expected()
            .get(cause)
            .ok_or(Error::Lifecycle)?;
        return Ok(per_person_millionths(expectation, people));
    }
    let mut place_total = zero();
    let mut place_people = 0_u64;
    for (index, (pop, census)) in place.pops.iter().zip(named).enumerate() {
        let home = place
            .trade
            .anonymous_at_home(index, &pop.cells, census)
            .ok_or(Error::Lifecycle)?;
        let people = home.cell_count(person.sex, person.stage);
        let expectation = pop.death_plans.cells[cell]
            .as_ref()
            .ok_or(Error::Lifecycle)?
            .expected()
            .get(cause)
            .ok_or(Error::Lifecycle)?
            .clone();
        place_total += expectation;
        place_people = place_people.checked_add(people).ok_or(Error::Overflow)?;
    }
    Ok(if place_people > 0 {
        per_person_millionths(&place_total, place_people)
    } else {
        zero()
    })
}

/// Shared population-derived rates for one immutable place snapshot and hour.
#[derive(Default)]
pub struct PopulationRates {
    rates: BTreeMap<(usize, usize, usize), ExactRatio>,
    safe_cells: BTreeMap<(usize, usize), bool>,
    safe_rules: Option<bool>,
}

impl PopulationRates {
    fn rate(
        &mut self,
        place: &PlaceState,
        named: &[Population],
        pop: usize,
        cell: ck_economy::population::PersonCell,
        cause: usize,
    ) -> Result<ExactRatio, Error> {
        let key = (pop, DeathPlans::index(cell.sex, cell.stage), cause);
        if let Some(rate) = self.rates.get(&key) {
            return Ok(rate.clone());
        }
        let rate = population_rate(place, named, pop, cell, cause)?;
        self.rates.insert(key, rate.clone());
        Ok(rate)
    }
}

/// Whether the seeded hit roll is provably above all of this person's causes.
/// Falls back to the exact calculation outside the deliberately narrow bounds.
/// Only applies when work odds are absent. At the simultaneous maxima, cold
/// is below 0.002, starvation below 0.014, age and other steady causes below
/// 0.002, genetic causes below 0.008, and population causes below 0.023.
/// Their sum is below 1/8. Each bound below is checked before taking this path.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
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
    // Skip even the precheck for rolls that might fall in the conservative 1/8.
    if crate::character_stream(seed, person.id, "hourly.death", when).draw() < (1_u64 << 61) {
        return false;
    }
    let valid_rules = *rates.safe_rules.get_or_insert_with(|| {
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
            && rules.steady_deaths.valid()
            && rules
                .steady_deaths
                .accident_ppm
                .iter()
                .chain(rules.steady_deaths.suicide_ppm.iter().flatten())
                .chain(rules.steady_deaths.homicide_ppm.iter().flatten())
                .all(|v| *v <= 10_000)
            && rules.steady_deaths.abandonment_ppm <= 10_000
            && rules.weight.valid()
            && rules.weight.starvation.iter().all(|p| p[1] <= 6_000)
            && rules.weight.starvation_stage_pm.iter().all(|v| *v <= 2_000)
            && rules.weight.starvation_men_pm <= 1_200
            && rules.cold.valid()
            && rules.cold.rate_pm_year.iter().all(|v| *v <= 250)
            && rules
                .cold
                .exposure_at(temperature)
                .is_some_and(|v| v <= ExactRatio::from(20))
    });
    if !valid_rules || named.len() != place.pops.len() || person.pop.place != place.id {
        return false;
    }
    let Ok(index) = usize::try_from(person.pop.slot) else {
        return false;
    };
    let Some(pop) = place.pops.get(index) else {
        return false;
    };
    let store = &pop.consumption.nutrients;
    if store.millionths(0) < i64::from(rules.food_energy.vulnerability_threshold_pm[1]) * 1000
        || store.millionths(1) < i64::from(rules.food_energy.vulnerability_threshold_pm[0]) * 1000
        || store.millionths(4) < i64::from(rules.food_energy.vulnerability_threshold_pm[2]) * 1000
    {
        return false;
    }
    let (Ok(today), Ok(birth), Ok(cell)) = (
        when.date(),
        person.birth.date(),
        person.population_cell(when),
    ) else {
        return false;
    };
    if age_on(birth, today) > 104
        || pop.clothing_state.condition_pm > 1000
        || pop.cold_state.cover_pm > 1000
        || pop.consumption.food_part_pm > 1000
        || !(-100..=100).contains(&pop.consumption.satisfaction)
    {
        return false;
    }
    for attr in ["constitution", "longevity"] {
        let Some(i) = ck_economy::genetics::ATTRIBUTES
            .iter()
            .position(|a| *a == attr)
        else {
            return false;
        };
        if person.genetics.value[i] < 0 {
            return false;
        }
    }
    let base = person.base_weight(&rules.genetics);
    if base <= 0
        || i64::try_from(i128::from(person.shown_weight()) * 1_000_000 / i128::from(base)).is_err()
    {
        return false;
    }
    let key = (index, DeathPlans::index(cell.sex, cell.stage));
    if let Some(safe) = rates.safe_cells.get(&key) {
        return *safe;
    }
    let safe = rules
        .causes
        .cause
        .iter()
        .enumerate()
        .filter(|(_, c)| {
            c.category == "infectious"
                || c.category == "environmental"
                || c.id == "haemochromatosis"
        })
        .all(|(i, _)| {
            rates
                .rate(place, named, index, cell, i)
                .is_ok_and(|v| v >= zero() && v <= ExactRatio::from_signed(1, 1000))
        });
    rates.safe_cells.insert(key, safe);
    safe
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
        let vulnerability = ExactRatio::new(
            ck_economy::food_energy::vulnerability(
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
}
