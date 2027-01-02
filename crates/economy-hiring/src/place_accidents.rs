//! Seeded hourly work accidents over anonymous at-home job rosters.

use crate::{
    DataError, PlaceState, Rules, missing_data,
    population::{EmploymentChoice, Population, Sex},
};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

fn fail() -> DataError {
    missing_data(
        "work.accident".into(),
        "invalid job, roster, rate, or event",
    )
}

fn roll_draw(draw: u64, chance: &ExactRatio) -> Result<bool, DataError> {
    if chance < &ExactRatio::ZERO {
        return Err(fail());
    }
    if chance >= &ExactRatio::ONE {
        return Ok(true);
    }
    if let Some((num, den)) = chance.unsigned_parts()
        && num < (1_u128 << 64)
        && let Some(lhs) = u128::from(draw).checked_mul(den)
    {
        return Ok(lhs < (num << 64));
    }
    Ok(BigInt::from(draw) * chance.denom() < chance.numer() * (BigInt::from(1_u8) << 64))
}

fn roll(stream: &mut ck_sim::Stream, chance: &ExactRatio) -> Result<bool, DataError> {
    if chance < &ExactRatio::ZERO {
        return Err(fail());
    }
    if chance >= &ExactRatio::ONE {
        return Ok(true);
    }
    roll_draw(stream.draw(), chance)
}

fn accident_count_with_draw(
    draw_once: impl FnOnce() -> u64,
    expected: &ExactRatio,
    people: u64,
) -> Result<u64, DataError> {
    if expected < &ExactRatio::ZERO {
        return Err(fail());
    }
    if expected < &ExactRatio::ONE {
        return Ok(u64::from(roll_draw(draw_once(), expected)?).min(people));
    }
    let whole = expected.numer() / expected.denom();
    let fraction = expected - ExactRatio::from_integer(whole.clone());
    let additional = u64::from(roll_draw(draw_once(), &fraction)?);
    Ok(u64::try_from(whole)
        .unwrap_or(people)
        .min(people)
        .saturating_add(additional)
        .min(people))
}

fn accident_count(
    stream: &mut ck_sim::Stream,
    expected: &ExactRatio,
    people: u64,
) -> Result<u64, DataError> {
    accident_count_with_draw(|| stream.draw(), expected, people)
}

type AwayWorkKey<'a> = (usize, u32, &'a str, u8);
type AwayWorkCounts<'a> = std::collections::BTreeMap<AwayWorkKey<'a>, u64>;

enum QuietPoolCounts {
    Active { totals: [u64; 2], workers: u64 },
    Overflow,
}

struct QuietActivePool<'a> {
    building_index: usize,
    def: &'a crate::BuildingType,
    job_id: &'a str,
    counts: QuietPoolCounts,
}

fn collect_away_work_counts<'a>(place: &'a PlaceState) -> Option<AwayWorkCounts<'a>> {
    let mut away = AwayWorkCounts::new();
    if place.trade.jobs.is_empty() && place.trade.expeditions.is_empty() {
        return Some(away);
    }
    let pop_count = place.pops.len();
    let mut record = |pop: u32, rows: &'a [crate::away::AwayRow]| -> Option<()> {
        let pop_index = pop as usize;
        if pop_index >= pop_count {
            return Some(());
        }
        for row in rows {
            if let (Some(building), Some(job)) = (row.building, row.job.as_deref()) {
                let net = row.count.checked_sub(row.flagged)?;
                let key = (pop_index, building, job, u8::from(row.sex == Sex::Woman));
                let value = away.entry(key).or_insert(0_u64);
                *value = value.checked_add(net)?;
            }
        }
        Some(())
    };
    for job in &place.trade.jobs {
        if let Some(hands) = &job.hands {
            record(hands.pop, &hands.rows)?;
        }
    }
    for trip in &place.trade.expeditions {
        for group in &trip.groups {
            record(group.pop, &group.rows)?;
        }
    }
    Some(away)
}

fn collect_quiet_active_pools<'a>(
    rules: &'a Rules,
    place: &PlaceState,
    away: &AwayWorkCounts<'_>,
) -> Result<Vec<QuietActivePool<'a>>, DataError> {
    let has_away = !away.is_empty();
    let pop_count = place.pops.len();
    let mut active_pools = Vec::new();
    let mut pools: Vec<crate::BorrowedJobPool<'a>> = Vec::new();
    let mut pool_totals: Vec<Option<[u64; 2]>> = Vec::new();
    for (building_index, building) in place.buildings.iter().enumerate() {
        let building_id = u32::try_from(building_index).map_err(|_| fail())?;
        let def = rules.building_def(&building.kind).ok_or_else(fail)?;
        crate::borrowed_building_job_pools_into(def, building, &mut pools).map_err(|_| fail())?;
        if building.employment.len() < pop_count {
            return Err(fail());
        }
        pool_totals.clear();
        pool_totals.resize(pools.len(), Some([0_u64; 2]));
        for (pop_index, employment) in building.employment.iter().take(pop_count).enumerate() {
            if !employment.sex_totals_valid() {
                return Err(fail());
            }
            if !has_away && employment.sex_jobs.is_empty() {
                continue;
            }
            if employment
                .jobs
                .keys()
                .any(|job| !pools.iter().any(|pool| pool.job.id == *job))
            {
                return Err(fail());
            }
            for (pool_idx, pool) in pools.iter().enumerate() {
                let job_id = pool.job.id.as_str();
                let counts = employment
                    .sex_jobs
                    .get(job_id)
                    .map_or((0, 0), |c| (c.men, c.women));
                let men_away = if has_away {
                    away.get(&(pop_index, building_id, job_id, 0))
                        .copied()
                        .unwrap_or(0)
                } else {
                    0
                };
                let women_away = if has_away {
                    away.get(&(pop_index, building_id, job_id, 1))
                        .copied()
                        .unwrap_or(0)
                } else {
                    0
                };
                let men = counts.0.checked_sub(men_away).ok_or_else(fail)?;
                let women = counts.1.checked_sub(women_away).ok_or_else(fail)?;
                if let Some(totals) = pool_totals[pool_idx] {
                    pool_totals[pool_idx] = totals[0]
                        .checked_add(men)
                        .zip(totals[1].checked_add(women))
                        .map(|(m, w)| [m, w]);
                }
            }
        }
        for (pool, &totals) in pools.iter().zip(&pool_totals) {
            match totals {
                None => active_pools.push(QuietActivePool {
                    building_index,
                    def,
                    job_id: pool.job.id.as_str(),
                    counts: QuietPoolCounts::Overflow,
                }),
                Some(totals) => match totals[0].checked_add(totals[1]) {
                    None => active_pools.push(QuietActivePool {
                        building_index,
                        def,
                        job_id: pool.job.id.as_str(),
                        counts: QuietPoolCounts::Overflow,
                    }),
                    Some(0) => {}
                    Some(workers) => active_pools.push(QuietActivePool {
                        building_index,
                        def,
                        job_id: pool.job.id.as_str(),
                        counts: QuietPoolCounts::Active { totals, workers },
                    }),
                },
            }
        }
    }
    Ok(active_pools)
}

fn quiet_roll_from_totals(
    sum: crate::deaths::StandingWorkTotals,
    totals: [u64; 2],
    workers: u64,
    draw_once: impl FnOnce() -> u64,
    hour_denom: &ExactRatio,
) -> Result<bool, DataError> {
    let capped_mean_num = 800_u128
        + 120 * u128::from(workers.min(2))
        + 60 * u128::from(workers.min(4))
        + 20 * u128::from(workers.min(12));
    let men_sum = sum.death[0] + sum.injury[0];
    let women_sum = sum.death[1] + sum.injury[1];
    if let Some(men_weighted) = men_sum.checked_mul(u128::from(totals[0]))
        && let Some(women_weighted) = women_sum.checked_mul(u128::from(totals[1]))
        && let Some(weighted_num) = men_weighted.checked_add(women_weighted)
    {
        if weighted_num == 0 {
            return Ok(false);
        }
        if let Some(den) = u128::from(sum.places)
            .checked_mul(4_380_000_u128)
            .and_then(|v| v.checked_mul(capped_mean_num))
            && weighted_num < den
        {
            let draw = draw_once();
            let hit = if weighted_num < (1_u128 << 64)
                && let Some(lhs) = u128::from(draw).checked_mul(den)
            {
                lhs < (weighted_num << 64)
            } else {
                BigInt::from(draw) * BigInt::from(den)
                    < BigInt::from(weighted_num) * (BigInt::from(1_u8) << 64)
            };
            return Ok(hit);
        }
    }
    let [men, women] = sum.into_rates();
    let mut weighted = ExactRatio::ZERO;
    if totals[0] > 0 {
        weighted += (&men.0 + &men.1) * ExactRatio::from(totals[0]);
    }
    if totals[1] > 0 {
        weighted += (&women.0 + &women.1) * ExactRatio::from(totals[1]);
    }
    if weighted.is_zero() {
        return Ok(false);
    }
    let expected = weighted / hour_denom;
    let capped_mean = ExactRatio::from_signed(
        i128::try_from(capped_mean_num).expect("capped mean fits"),
        1000,
    );
    let accidents = accident_count_with_draw(draw_once, &(expected / capped_mean), workers)?;
    Ok(accidents > 0)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Passes the pre-validated quiet pool inputs directly without allocating a temporary struct."
)]
fn quiet_pool_rolls_accident(
    rules: &Rules,
    work_risk: Option<&crate::deaths::WorkRiskIndex<'_>>,
    place: &PlaceState,
    pool: &QuietActivePool<'_>,
    totals: [u64; 2],
    workers: u64,
    seed: u64,
    when: ck_sim::GameTime,
    hour_denom: &ExactRatio,
    idx_buf: &mut [u8; 20],
) -> Result<bool, DataError> {
    let building = &place.buildings[pool.building_index];
    let sum = rules
        .causes
        .standing_work_totals(work_risk, pool.def, building, pool.job_id)
        .ok_or_else(fail)?;
    let idx_bytes = ck_sim::u64_decimal(pool.building_index as u64, idx_buf);
    quiet_roll_from_totals(
        sum,
        totals,
        workers,
        || {
            ck_sim::draw_first_from_parts(
                seed,
                &[
                    b"work.accident:",
                    place.id.as_bytes(),
                    b":",
                    idx_bytes,
                    b":",
                    pool.job_id.as_bytes(),
                ],
                when,
            )
        },
        hour_denom,
    )
}

/// Validate the work-hour draws without changing the place. True means no accident is scheduled.
#[cfg(test)]
pub(crate) fn quiet(
    rules: &Rules,
    place: &PlaceState,
    named: &[Population],
    seed: u64,
    when: ck_sim::GameTime,
) -> Result<bool, DataError> {
    let work_risk = crate::deaths::WorkRiskIndex::new(&rules.causes);
    quiet_with_index(rules, Some(&work_risk), place, named, seed, when)
}

/// Validate the work-hour draws without changing the place using a prebuilt per-hour work-risk
/// index. True means no accident is scheduled.
pub(crate) fn quiet_with_index(
    rules: &Rules,
    work_risk: Option<&crate::deaths::WorkRiskIndex<'_>>,
    place: &PlaceState,
    named: &[Population],
    seed: u64,
    when: ck_sim::GameTime,
) -> Result<bool, DataError> {
    if named.len() != place.pops.len() {
        return Err(fail());
    }
    let date = when.date().map_err(|_| fail())?;
    if !(6..18).contains(&date.hour) {
        return Ok(true);
    }
    let away = collect_away_work_counts(place).ok_or_else(fail)?;
    // Validate every building and every pop's roster before rolling any accident so
    // an invalid roster on a later building still returns Err even if an earlier one rolls > 0.
    let active_pools = collect_quiet_active_pools(rules, place, &away)?;
    let hour_denom = ExactRatio::from(1_000_000_u64 * 365 * 12);
    let mut idx_buf = [0_u8; 20];
    for pool in active_pools {
        let QuietPoolCounts::Active { totals, workers } = pool.counts else {
            return Err(fail());
        };
        if quiet_pool_rolls_accident(
            rules,
            work_risk,
            place,
            &pool,
            totals,
            workers,
            seed,
            when,
            &hour_denom,
            &mut idx_buf,
        )? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Run work accidents during the working day, atomically for one place.
///
/// # Errors
/// Rejects inconsistent rosters or rates without changing the place.
pub fn hour(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    seed: u64,
    when: ck_sim::GameTime,
) -> Result<(), DataError> {
    let mut next = place.clone();
    hour_in_place(rules, &mut next, named, seed, when, None)?;
    *place = next;
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "The roster and casualty draws form one ordered event."
)]
pub(crate) fn hour_in_place(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    seed: u64,
    when: ck_sim::GameTime,
    mut book: Option<&mut crate::contracts::ContractBook>,
) -> Result<(), DataError> {
    if named.len() != place.pops.len() {
        return Err(fail());
    }
    let date = when.date().map_err(|_| fail())?;
    if !(6..18).contains(&date.hour) {
        return Ok(());
    }
    let next = &mut *place;
    // Each worker holds one job, so an accident cannot change another job's roster.
    let job_rosters = (0..next.pops.len())
        .map(|pop| crate::place_ageing::rosters(rules, &*next, pop))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(fail)?;
    for building_index in 0..next.buildings.len() {
        let building = &next.buildings[building_index];
        let def = rules.building_def(&building.kind).ok_or_else(fail)?;
        let pools = crate::building_job_pools(def, building).map_err(|_| fail())?;
        for pool in pools {
            let mut roster = Vec::with_capacity(next.pops.len());
            for jobs in &job_rosters {
                let get = |sex: usize| {
                    jobs[sex]
                        .iter()
                        .find(|row| {
                            row.building as usize == building_index && row.job == pool.job.id
                        })
                        .map_or(0, |row| row.count)
                };
                roster.push([get(0), get(1)]);
            }
            let totals = roster
                .iter()
                .try_fold([0_u64; 2], |mut sum, row| {
                    sum[0] = sum[0].checked_add(row[0])?;
                    sum[1] = sum[1].checked_add(row[1])?;
                    Some(sum)
                })
                .ok_or_else(fail)?;
            let n = totals[0].checked_add(totals[1]).ok_or_else(fail)?;
            if n == 0 {
                continue;
            }
            let building = &next.buildings[building_index];
            let rates = rules
                .causes
                .standing_work_rate_both(None, def, building, &pool.job.id)
                .ok_or_else(fail)?;
            let expected = (0..2)
                .map(|sex| (&rates[sex].0 + &rates[sex].1) * BigInt::from(totals[sex]))
                .sum::<ExactRatio>()
                / BigInt::from(1_000_000_u64 * 365 * 12);
            let capped_mean = ExactRatio::from_signed(
                i128::from(800 + 120 * n.min(2) + 60 * n.min(4) + 20 * n.min(12)),
                1000,
            );
            let mut stream = ck_sim::Stream::new(
                seed,
                format!("work.accident:{}:{building_index}:{}", next.id, pool.job.id),
                when,
            );
            let accidents = accident_count(&mut stream, &(expected / capped_mean), n)?;
            let job = EmploymentChoice::Job {
                building: u32::try_from(building_index).map_err(|_| fail())?,
                job: pool.job.id.clone(),
            };
            'accidents: for _ in 0..accidents {
                let remaining = roster
                    .iter()
                    .try_fold(0_u64, |sum, row| {
                        sum.checked_add(row[0])?.checked_add(row[1])
                    })
                    .ok_or_else(fail)?;
                if remaining == 0 {
                    break;
                }
                let draw = stream.below(1000).map_err(|_| fail())?;
                let victims = (if draw < 800 {
                    1
                } else if draw < 920 {
                    2
                } else if draw < 980 {
                    4
                } else {
                    12
                })
                .min(remaining);
                for _ in 0..victims {
                    let weighted = [0, 1].map(|sex| {
                        (&rates[sex].0 + &rates[sex].1)
                            * BigInt::from(roster.iter().map(|row| row[sex]).sum::<u64>())
                    });
                    let total = &weighted[0] + &weighted[1];
                    if total == ExactRatio::ZERO {
                        break 'accidents;
                    }
                    let sex_index = usize::from(!roll(&mut stream, &(&weighted[0] / &total))?);
                    let sex = if sex_index == 0 { Sex::Man } else { Sex::Woman };
                    let count = roster
                        .iter()
                        .try_fold(0_u64, |sum, row| sum.checked_add(row[sex_index]))
                        .ok_or_else(fail)?;
                    let mut choice = stream.below(count).map_err(|_| fail())?;
                    let mut chosen = None;
                    for (pop, row) in roster.iter_mut().enumerate() {
                        if choice < row[sex_index] {
                            row[sex_index] -= 1;
                            chosen = Some(pop);
                            break;
                        }
                        choice -= row[sex_index];
                    }
                    let pop = chosen.ok_or_else(fail)?;
                    let factor = ExactRatio::new(
                        crate::food_energy::vulnerability(
                            &rules.food_energy,
                            "work",
                            &next.pops[pop].consumption.nutrients,
                        )
                        .ok_or_else(fail)?
                        .into(),
                        1_000_000.into(),
                    );
                    let death_chance = (&rates[sex_index].0
                        / (&rates[sex_index].0 + &rates[sex_index].1)
                        * factor)
                        .min(ExactRatio::ONE);
                    let death = roll(&mut stream, &death_chance)?;
                    if death {
                        if let Some(book) = book.as_deref_mut() {
                            crate::place_deaths::remove_from_job_with_estates(
                                rules,
                                &mut *next,
                                pop,
                                &named[pop],
                                sex,
                                &job,
                                book,
                            )?;
                        } else {
                            crate::place_deaths::remove_from_job(
                                rules,
                                &mut *next,
                                pop,
                                &named[pop],
                                sex,
                                &job,
                            )?;
                        }
                        if !next.pops[pop].demography.death("work", sex) {
                            return Err(fail());
                        }
                        next.pops[pop].counters.current.deaths = next.pops[pop]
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
                    } else {
                        crate::place_disability::move_adult_from_job(
                            rules,
                            &mut *next,
                            pop,
                            &named[pop],
                            sex,
                            &job,
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_expected_accident_count_keeps_whole_events_and_caps_to_people() {
        let time = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 6,
        })
        .unwrap();
        let mut stream = ck_sim::Stream::new(42, "test.work", time);
        let expectation = ExactRatio::from_signed(21, 4);
        let count = accident_count(&mut stream, &expectation, 20).unwrap();
        assert!((5..=6).contains(&count));
        let mut stream = ck_sim::Stream::new(42, "test.work", time);
        assert_eq!(accident_count(&mut stream, &expectation, 2).unwrap(), 2);
    }

    #[test]
    fn roll_draw_matches_bigint_across_fast_and_fallback_paths() {
        let reference = |draw: u64, chance: &ExactRatio| -> Result<bool, DataError> {
            if chance < &ExactRatio::ZERO {
                return Err(fail());
            }
            if chance >= &ExactRatio::ONE {
                return Ok(true);
            }
            Ok(BigInt::from(draw) * chance.denom() < chance.numer() * (BigInt::from(1_u8) << 64))
        };
        let huge_den: BigInt = (BigInt::from(1_u8) << 120) + 7_u32;
        let huge_num: BigInt = (BigInt::from(1_u8) << 119) + 3_u32;
        let chances = [
            ExactRatio::from_signed(-1, 10),
            ExactRatio::ZERO,
            ExactRatio::from_signed(1, 1_000_000_000),
            ExactRatio::from_signed(1, 2),
            ExactRatio::from_signed(999_999, 1_000_000),
            ExactRatio::ONE,
            ExactRatio::from_signed(3, 2),
            ExactRatio::new(BigInt::from(1_u8), huge_den.clone()),
            ExactRatio::new(huge_num, huge_den),
        ];
        for chance in &chances {
            for draw in [0_u64, 1, 1_u64 << 63, (1_u64 << 63) - 1, u64::MAX] {
                assert_eq!(
                    roll_draw(draw, chance).is_ok(),
                    reference(draw, chance).is_ok()
                );
                if let Ok(actual) = roll_draw(draw, chance) {
                    assert_eq!(actual, reference(draw, chance).unwrap());
                }
            }
        }
    }

    #[test]
    fn quiet_validates_later_buildings_before_returning_accident() {
        let rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 1);
        crate::fixtures::fishery(&rules, &mut place);
        crate::fixtures::fishery(&rules, &mut place);
        let def = rules.building_def(&place.buildings[0].kind).unwrap();
        let pools = crate::building_job_pools(def, &place.buildings[0]).unwrap();
        let job_id = pools[0].job.id.clone();
        place.buildings[0].employment[0].workers = 50_000;
        place.buildings[0].employment[0]
            .jobs
            .insert(job_id.clone(), 50_000);
        place.buildings[0].employment[0].sex_jobs.insert(
            job_id.clone(),
            crate::SexCounts {
                men: 50_000,
                women: 0,
            },
        );
        place.buildings[1].employment[0].workers = 1;
        place.buildings[1].employment[0]
            .jobs
            .insert("nonexistent_job".into(), 1);
        place.buildings[1].employment[0].sex_jobs.insert(
            "nonexistent_job".into(),
            crate::SexCounts { men: 1, women: 0 },
        );
        let mut high_rules = rules.clone();
        for risk in &mut high_rules.causes.work_risk {
            if risk.job == job_id {
                risk.death_ppm_year = [u32::MAX, u32::MAX];
            }
        }
        let named = vec![Population::default(); place.pops.len()];
        let day_time = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 10,
        })
        .unwrap();
        // Building 1 has an unknown job key, so quiet must reject rather than returning Ok(false) on building 0.
        assert!(quiet(&high_rules, &place, &named, 42, day_time).is_err());
        // Night hour skips validation just like hour_in_place.
        let night_time = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 3,
        })
        .unwrap();
        assert!(quiet(&high_rules, &place, &named, 42, night_time).unwrap());
        // Fixing building 1 lets building 0's guaranteed accident return Ok(false).
        place.buildings[1].employment[0] = crate::Employment::default();
        assert!(!quiet(&high_rules, &place, &named, 42, day_time).unwrap());
    }

    #[test]
    fn quiet_defers_later_aggregate_overflow_until_that_pool_is_reached() {
        let rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 2);
        crate::fixtures::fishery(&rules, &mut place);
        crate::fixtures::fishery(&rules, &mut place);
        let def = rules.building_def(&place.buildings[0].kind).unwrap();
        let pools = crate::building_job_pools(def, &place.buildings[0]).unwrap();
        let job_id = pools[0].job.id.clone();

        // Building 0: 50,000 workers in pop 0.
        place.buildings[0].employment[0].workers = 50_000;
        place.buildings[0].employment[0]
            .jobs
            .insert(job_id.clone(), 50_000);
        place.buildings[0].employment[0].sex_jobs.insert(
            job_id.clone(),
            crate::SexCounts {
                men: 50_000,
                women: 0,
            },
        );
        // Building 1: individually valid counts u64::MAX and 1 whose aggregate overflows u64.
        place.buildings[1].employment[0].workers = u64::MAX;
        place.buildings[1].employment[0]
            .jobs
            .insert(job_id.clone(), u64::MAX);
        place.buildings[1].employment[0].sex_jobs.insert(
            job_id.clone(),
            crate::SexCounts {
                men: u64::MAX,
                women: 0,
            },
        );
        place.buildings[1].employment[1].workers = 1;
        place.buildings[1].employment[1]
            .jobs
            .insert(job_id.clone(), 1);
        place.buildings[1].employment[1]
            .sex_jobs
            .insert(job_id.clone(), crate::SexCounts { men: 1, women: 0 });

        let named = vec![Population::default(); place.pops.len()];
        let day_time = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 10,
        })
        .unwrap();

        // Guaranteed accident on building 0 returns Ok(false) before reaching building 1's overflow.
        let mut high_rules = rules.clone();
        for risk in &mut high_rules.causes.work_risk {
            if risk.job == job_id {
                risk.death_ppm_year = [u32::MAX, u32::MAX];
            }
        }
        assert!(!quiet(&high_rules, &place, &named, 42, day_time).unwrap());

        // Zero accident rate on building 0 advances to building 1 and returns Err on overflow.
        let mut zero_rules = rules.clone();
        for risk in &mut zero_rules.causes.work_risk {
            if risk.job == job_id {
                risk.death_ppm_year = [0, 0];
                risk.injury_ppm_year = [0, 0];
            }
        }
        assert!(quiet(&zero_rules, &place, &named, 42, day_time).is_err());
    }

    fn make_away_row(building: u32, job: &str, count: u64, flagged: u64) -> crate::away::AwayRow {
        crate::away::AwayRow {
            building: Some(building),
            job: Some(job.into()),
            sex: Sex::Man,
            count,
            flagged,
            disease: std::collections::BTreeMap::new(),
            conditions: std::collections::BTreeMap::new(),
            plague: [count, 0, 0, 0],
        }
    }

    fn make_away_job(pop: u32, row: crate::away::AwayRow) -> crate::Job {
        crate::Job {
            number: 1,
            pop,
            kind: crate::JobKind::Build {
                vehicle: 0,
                trip: None,
                parts: Vec::new(),
            },
            made: 0,
            need_goods: Vec::new(),
            need_animals: Vec::new(),
            stock: Vec::new(),
            animals: Vec::new(),
            fleece: std::collections::BTreeMap::new(),
            conditions: crate::herd_condition::Conditions::default(),
            hands: Some(crate::Hands {
                pop,
                count: row.count,
                by_building: Vec::new(),
                rows: vec![row],
                started: 0,
                done: 1,
                paid: Vec::new(),
            }),
            given_up: None,
        }
    }

    fn make_away_expedition(
        rules: &Rules,
        pop: u32,
        row: crate::away::AwayRow,
    ) -> crate::Expedition {
        let goods = rules.goods.len();
        crate::Expedition {
            number: 1,
            trader: 0,
            plan: crate::Plan {
                market_days: 1,
                back_load: None,
                destination: 0,
                out: Vec::new(),
                back: Vec::new(),
                vehicles: Vec::new(),
                people: Vec::new(),
                cargo: vec![0; goods],
                wanted: Vec::new(),
                supplies: vec![0; goods],
                arrival: None,
                planned_food_kcal: 0,
                planning_food: crate::food_expedition::FoodRoster::default(),
            },
            groups: vec![crate::Group {
                pop,
                count: row.count,
                by_building: Vec::new(),
                rows: vec![row],
                paid: Vec::new(),
            }],
            vehicles: Vec::new(),
            cargo: vec![0; goods],
            fleece: std::collections::BTreeMap::new(),
            conditions: crate::herd_condition::Conditions::default(),
            supplies: vec![0; goods],
            food: crate::food_expedition::FoodRoster::default(),
            gone: false,
            fed: None,
            phase: crate::Phase::Waiting,
            traded: false,
            received: vec![0; goods],
            received_live: vec![0; goods],
            received_spoilage: crate::spoilage::Ages::default(),
            sold: vec![0; goods],
            homeward_load: vec![0; goods],
            market_packed_cargo: vec![0; goods],
            market_packed_supplies: vec![0; goods],
            market_appended: vec![0; goods],
            market_departure_bought: vec![0; goods],
            market_departure_supplies: vec![0; goods],
            received_fleece: std::collections::BTreeMap::new(),
            received_conditions: crate::herd_condition::Conditions::default(),
            cargo_spoilage: crate::spoilage::Ages::default(),
            leg: 0,
            done: ck_economy::internal::testing::ratio(0, 1),
            pace_pm: 1000,
            limiter: crate::Limiter::Walkers,
            reckoned: vec![0; goods],
            reckoned_cargo: vec![0; goods],
            reckoned_mode: crate::Mode::Land,
            left: 0,
            arrived: Some(0),
            daily: false,
            loaded: vec![0; goods],
        }
    }

    #[test]
    fn quiet_away_worker_validation_eagerly_rejects_in_range_and_ignores_out_of_range() {
        let rules = crate::fixtures::shipped();
        let mut base = crate::fixtures::place(&rules, 1);
        crate::fixtures::fishery(&rules, &mut base);
        crate::fixtures::fishery(&rules, &mut base);
        let def = rules.building_def(&base.buildings[0].kind).unwrap();
        let pools = crate::building_job_pools(def, &base.buildings[0]).unwrap();
        let job_id = pools[0].job.id.clone();

        // Building 0: 50,000 men (guaranteed accident under high_rules).
        base.buildings[0].employment[0].workers = 50_000;
        base.buildings[0].employment[0]
            .jobs
            .insert(job_id.clone(), 50_000);
        base.buildings[0].employment[0].sex_jobs.insert(
            job_id.clone(),
            crate::SexCounts {
                men: 50_000,
                women: 0,
            },
        );
        // Building 1: 5 men employed in job_id.
        base.buildings[1].employment[0].workers = 5;
        base.buildings[1].employment[0]
            .jobs
            .insert(job_id.clone(), 5);
        base.buildings[1].employment[0]
            .sex_jobs
            .insert(job_id.clone(), crate::SexCounts { men: 5, women: 0 });

        let mut high_rules = rules.clone();
        for risk in &mut high_rules.causes.work_risk {
            if risk.job == job_id {
                risk.death_ppm_year = [u32::MAX, u32::MAX];
            }
        }
        let named = vec![Population::default(); base.pops.len()];
        let day_time = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 10,
        })
        .unwrap();

        // 1. Flagged > count on an in-range pop must fail eagerly before building 0 returns Ok(false).
        let mut bad_flagged = base.clone();
        bad_flagged
            .trade
            .jobs
            .push(make_away_job(0, make_away_row(1, &job_id, 2, 3)));
        assert!(quiet(&high_rules, &bad_flagged, &named, 42, day_time).is_err());

        // 2. Combined job (3) + expedition (3) = 6 > 5 employed on building 1 must fail eagerly.
        let mut over_away = base.clone();
        over_away
            .trade
            .jobs
            .push(make_away_job(0, make_away_row(1, &job_id, 3, 0)));
        over_away.trade.expeditions.push(make_away_expedition(
            &rules,
            0,
            make_away_row(1, &job_id, 3, 0),
        ));
        assert!(quiet(&high_rules, &over_away, &named, 42, day_time).is_err());

        // 3. Malformed rows (flagged > count and excessive count) on an out-of-range pop (99) are ignored,
        // so building 0 still rolls its guaranteed accident and returns Ok(false).
        let mut ignored_oob = base;
        ignored_oob
            .trade
            .jobs
            .push(make_away_job(99, make_away_row(1, &job_id, 1, 5)));
        ignored_oob.trade.expeditions.push(make_away_expedition(
            &rules,
            99,
            make_away_row(1, &job_id, 999, 0),
        ));
        assert!(!quiet(&high_rules, &ignored_oob, &named, 42, day_time).unwrap());
    }

    fn make_level_record(method: u32) -> crate::LevelRecord {
        crate::LevelRecord {
            ore_claim: None,
            ore_factor_pm: 1000,
            weight_pm: 1000,
            boat: None,
            boat_wear: ck_economy_consumption::boat_wear::BoatWear::default(),
            paused: false,
            number: 0,
            method,
            ground: None,
            paydays: crate::MATURE_PAYDAYS,
            paydays_at_pause: None,
            paused_month: None,
            unpaid_work: std::collections::BTreeMap::new(),
            unpaid_month: std::collections::BTreeMap::new(),
            upkeep_year: std::collections::BTreeMap::new(),
            shear_month: crate::upkeep::ShearMonth::default(),
            last_switch: None,
            byproduct_carries: std::collections::BTreeMap::new(),
        }
    }

    fn assert_pools_match<'a>(
        def: &'a crate::BuildingType,
        b: &crate::BuildingState,
        buf: &mut Vec<crate::BorrowedJobPool<'a>>,
    ) {
        let owned = crate::building_job_pools(def, b);
        let res = crate::borrowed_building_job_pools_into(def, b, buf);
        match (owned, res) {
            (Ok(owned), Ok(())) => {
                assert_eq!(buf.len(), owned.len());
                for (b_pool, o_pool) in buf.iter().zip(&owned) {
                    assert_eq!(*b_pool.job, o_pool.job);
                    assert_eq!(
                        ck_economy::internal::hiring_tests::pool_places(b_pool),
                        o_pool.places
                    );
                }
            }
            (Err(owned_err), Err(res_err)) => assert_eq!(owned_err, res_err),
            (owned, res) => panic!("mismatched pool results: owned={owned:?}, borrowed={res:?}"),
        }
    }

    #[test]
    fn standing_work_totals_and_borrowed_pools_match_reference_paths() {
        let mut rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 1);
        crate::fixtures::fishery(&rules, &mut place);
        let building = &mut place.buildings[0];
        let def = rules.building_def(&building.kind).unwrap().clone();
        let active_method = building.method_levels.iter().position(|&n| n > 0).unwrap();
        let active_method_u32 = u32::try_from(active_method).unwrap();
        building.level_records = vec![make_level_record(active_method_u32)].into();

        // 1. Borrowed pools match owned building_job_pools across active, paused, and boat-held states.
        let mut borrowed = Vec::new();
        assert_pools_match(&def, building, &mut borrowed);
        let full_places = ck_economy::internal::hiring_tests::pool_places(&borrowed[0]);
        let job_id = borrowed[0].job.id.clone();
        assert!(full_places > 0);

        building.level_records[0].paused = true;
        assert_pools_match(&def, building, &mut borrowed);
        assert!(
            borrowed.is_empty()
                || ck_economy::internal::hiring_tests::pool_places(&borrowed[0]) < full_places
        );
        building.level_records[0].paused = false;

        // 2. Boat-held partial capacity (ore_factor_pm < weight_pm) and full pruning (ore_factor_pm == 0).
        let mut boat_b = building.clone();
        boat_b.level_records[0].boat = Some(0);
        boat_b.level_records[0].weight_pm = 1000;
        boat_b.level_records[0].ore_factor_pm = 400;
        assert!(boat_b.level_records[0].held_by_boat());
        assert_pools_match(&def, &boat_b, &mut borrowed);
        assert!(
            ck_economy::internal::hiring_tests::pool_places(&borrowed[0]) > 0
                && ck_economy::internal::hiring_tests::pool_places(&borrowed[0]) < full_places
        );
        let boat_index = crate::deaths::WorkRiskIndex::new(&rules.causes);
        let boat_both =
            rules
                .causes
                .standing_work_rate_both(Some(&boat_index), &def, &boat_b, &job_id);
        let boat_man = rules
            .causes
            .standing_work_rate(&def, &boat_b, &job_id, Sex::Man);
        let boat_woman = rules
            .causes
            .standing_work_rate(&def, &boat_b, &job_id, Sex::Woman);
        assert_eq!(boat_both, boat_man.zip(boat_woman).map(|(m, w)| [m, w]));

        boat_b.level_records[0].ore_factor_pm = 0;
        assert!(boat_b.level_records[0].held_by_boat());
        assert_pools_match(&def, &boat_b, &mut borrowed);
        assert!(borrowed.is_empty());

        // 3. Single-pass standing_work_rate_both matches standing_work_rate after in-place rate mutation.
        let assert_rates_match = |r: &Rules, b: &crate::BuildingState| {
            let idx = crate::deaths::WorkRiskIndex::new(&r.causes);
            let both_indexed = r
                .causes
                .standing_work_rate_both(Some(&idx), &def, b, &job_id);
            let both_linear = r.causes.standing_work_rate_both(None, &def, b, &job_id);
            let man = r.causes.standing_work_rate(&def, b, &job_id, Sex::Man);
            let woman = r.causes.standing_work_rate(&def, b, &job_id, Sex::Woman);
            let expected = man.zip(woman).map(|(m, w)| [m, w]);
            assert_eq!(both_indexed, expected);
            assert_eq!(both_linear, expected);
        };
        assert_rates_match(&rules, building);
        for row in &mut rules.causes.work_risk {
            if row.job == job_id {
                row.death_ppm_year = [12_345, 6_789];
                row.injury_ppm_year = [54_321, 9_876];
            }
        }
        assert_rates_match(&rules, building);
    }

    #[test]
    fn borrowed_pools_error_parity_methodless_paused_and_large_totals() {
        let rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 1);
        crate::fixtures::fishery(&rules, &mut place);
        let building = &mut place.buildings[0];
        let def = rules.building_def(&building.kind).unwrap().clone();
        let active_method =
            u32::try_from(building.method_levels.iter().position(|&n| n > 0).unwrap()).unwrap();
        let mut borrowed = Vec::new();
        assert_pools_match(&def, building, &mut borrowed);
        let job_id = borrowed[0].job.id.clone();
        let mut j1 = borrowed[0].job.clone();

        // 1. Mismatched method_levels and excessive paused records match exact DataError.
        let mut bad_levels = building.clone();
        bad_levels.method_levels.push(0);
        assert!(crate::building_job_pools(&def, &bad_levels).is_err());
        assert_pools_match(&def, &bad_levels, &mut borrowed);

        let mut bad_paused = building.clone();
        let mut paused_rec = make_level_record(active_method);
        paused_rec.paused = true;
        bad_paused.level_records = vec![paused_rec.clone()].into();
        bad_paused.method_levels.fill(0);
        assert!(crate::building_job_pools(&def, &bad_paused).is_err());
        assert_pools_match(&def, &bad_paused, &mut borrowed);

        // 2. Methodless building (granary) with valid state and with an invalid paused record
        // matches building_job_pools error parity AND is rejected by quiet().
        let granary_def = rules.building_def("granary").unwrap();
        let mut granary = building.clone();
        granary.kind = "granary".into();
        granary.levels = 5;
        granary.method_levels.clear();
        granary.level_records.clear();
        let mut granary_borrowed = Vec::new();
        assert_pools_match(granary_def, &granary, &mut granary_borrowed);

        let mut bad_granary = granary;
        bad_granary.level_records = vec![paused_rec].into();
        assert!(crate::building_job_pools(granary_def, &bad_granary).is_err());
        assert_pools_match(granary_def, &bad_granary, &mut granary_borrowed);
        let mut bad_place = crate::fixtures::place(&rules, 1);
        bad_place.buildings.push(bad_granary);
        let named = vec![Population::default()];
        let day_time = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 1,
            month: 1,
            day: 1,
            hour: 10,
        })
        .unwrap();
        assert!(quiet(&rules, &bad_place, &named, 7, day_time).is_err());

        // 3. Large counts and u32::MAX rates remain exact in StandingWorkTotals and match BigInt.
        drop(borrowed);
        let mut large_def = def;
        large_def.methods.clear();
        j1.places = u16::MAX;
        large_def.jobs = vec![j1.clone(), j1];
        let mut large_building = building.clone();
        large_building.levels = u32::MAX;
        large_building.method_levels.clear();
        large_building.level_records.clear();
        let mut large_rules = rules.clone();
        large_rules
            .causes
            .work_risk
            .push(ck_economy::deaths::WorkRisk {
                method: String::new(),
                job: job_id.clone(),
                death_ppm_year: [u32::MAX, u32::MAX],
                injury_ppm_year: [u32::MAX, u32::MAX],
            });
        let large_idx = crate::deaths::WorkRiskIndex::new(&large_rules.causes);
        let sum = large_rules
            .causes
            .standing_work_totals(Some(&large_idx), &large_def, &large_building, &job_id)
            .unwrap();
        let expected_man = large_rules
            .causes
            .standing_work_rate(&large_def, &large_building, &job_id, Sex::Man)
            .unwrap();
        let expected_woman = large_rules
            .causes
            .standing_work_rate(&large_def, &large_building, &job_id, Sex::Woman)
            .unwrap();
        assert_eq!(sum.into_rates(), [expected_man, expected_woman]);
    }

    #[test]
    fn quiet_empty_sex_jobs_rejects_invalid_totals_and_preview_hour_validated_matches() {
        let rules = crate::fixtures::shipped();
        let mut bad_place = crate::fixtures::place(&rules, 1);
        crate::fixtures::fishery(&rules, &mut bad_place);
        bad_place.buildings[0].employment[0].workers = 1;
        bad_place.buildings[0].employment[0].jobs.clear();
        bad_place.buildings[0].employment[0].sex_jobs.clear();
        let named = vec![Population::default()];
        let day_time = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 1,
            month: 1,
            day: 1,
            hour: 10,
        })
        .unwrap();
        assert!(quiet(&rules, &bad_place, &named, 7, day_time).is_err());

        // preview_hour_validated matches preview_hour for zero, positive, and negative cold.
        let cold_index = rules
            .causes
            .cause
            .iter()
            .position(|c| c.id == "cold")
            .unwrap();
        let causes_len = rules.causes.cause.len();
        let expected = vec![ExactRatio::ZERO; causes_len];
        let plan = crate::deaths::DayPlan::new(
            crate::deaths::Ledger::new(causes_len),
            expected,
            &rules.causes,
        )
        .unwrap();
        for cold in [
            ExactRatio::ZERO,
            ExactRatio::from_signed(250, 1),
            ExactRatio::from_signed(-1, 1),
        ] {
            assert_eq!(
                plan.preview_hour_validated(causes_len, cold_index, &cold),
                ck_economy::internal::hiring_tests::preview_hour(
                    &plan,
                    &rules.causes,
                    cold_index,
                    &cold
                )
            );
        }
        assert!(
            plan.preview_hour_validated(causes_len + 1, cold_index, &ExactRatio::ZERO)
                .is_none()
        );
    }

    #[test]
    fn work_risk_index_preserves_first_match_after_in_place_duplicate_and_swap() {
        let mut rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 1);
        crate::fixtures::fishery(&rules, &mut place);
        let building = &place.buildings[0];
        let def = rules.building_def(&building.kind).unwrap().clone();
        let active_method = building.method_levels.iter().position(|&n| n > 0).unwrap();
        let method_id = def.methods[active_method].id.clone();
        let job_id = def.methods[active_method].jobs[0].id.clone();
        let target_idx = rules
            .causes
            .work_risk
            .iter()
            .position(|r| r.method == method_id && r.job == job_id)
            .unwrap();
        // Ensure there is an earlier distinct row to mutate into a duplicate key.
        let earlier_idx = if target_idx > 0 {
            0
        } else {
            rules.causes.work_risk.swap(0, 1);
            0
        };
        let target_idx = rules
            .causes
            .work_risk
            .iter()
            .position(|r| r.method == method_id && r.job == job_id)
            .unwrap();
        assert!(earlier_idx < target_idx);

        // Warm via one call, then mutate the earlier row to share (method_id, job_id) with distinct rates.
        let _before = crate::deaths::WorkRiskIndex::new(&rules.causes);
        rules.causes.work_risk[earlier_idx].method = method_id.clone();
        rules.causes.work_risk[earlier_idx].job = job_id.clone();
        rules.causes.work_risk[earlier_idx].death_ppm_year = [99_999, 88_888];
        rules.causes.work_risk[earlier_idx].injury_ppm_year = [77_777, 66_666];

        let after_idx = crate::deaths::WorkRiskIndex::new(&rules.causes);
        assert_eq!(
            ck_economy::internal::hiring_tests::work_risk(&after_idx, &method_id, &job_id),
            Some(&rules.causes.work_risk[earlier_idx])
        );
        let both_indexed =
            rules
                .causes
                .standing_work_rate_both(Some(&after_idx), &def, building, &job_id);
        let both_linear = rules
            .causes
            .standing_work_rate_both(None, &def, building, &job_id);
        let man = rules
            .causes
            .standing_work_rate(&def, building, &job_id, Sex::Man);
        let woman = rules
            .causes
            .standing_work_rate(&def, building, &job_id, Sex::Woman);
        let expected = man.zip(woman).map(|(m, w)| [m, w]);
        assert_eq!(both_indexed, expected);
        assert_eq!(both_linear, expected);
    }

    fn reference_quiet_roll(
        sum: crate::deaths::StandingWorkTotals,
        totals: [u64; 2],
        workers: u64,
        draw: u64,
        hour_denom: &ExactRatio,
    ) -> Result<bool, DataError> {
        let [men, women] = sum.into_rates();
        let mut weighted = ExactRatio::ZERO;
        if totals[0] > 0 {
            weighted += (&men.0 + &men.1) * ExactRatio::from(totals[0]);
        }
        if totals[1] > 0 {
            weighted += (&women.0 + &women.1) * ExactRatio::from(totals[1]);
        }
        if weighted.is_zero() {
            return Ok(false);
        }
        let expected = weighted / hour_denom;
        let capped_mean = ExactRatio::from_signed(
            i128::from(800 + 120 * workers.min(2) + 60 * workers.min(4) + 20 * workers.min(12)),
            1000,
        );
        Ok(accident_count_with_draw(|| draw, &(expected / capped_mean), workers)? > 0)
    }

    fn assert_quiet_roll_matches(
        sum: crate::deaths::StandingWorkTotals,
        totals: [u64; 2],
        workers: u64,
        draws: &[u64],
        hour_denom: &ExactRatio,
    ) {
        for &draw in draws {
            let got = quiet_roll_from_totals(sum, totals, workers, || draw, hour_denom).unwrap();
            let exp = reference_quiet_roll(sum, totals, workers, draw, hour_denom).unwrap();
            assert_eq!(got, exp, "mismatch workers={workers} draw={draw}");
        }
    }

    #[test]
    fn quiet_roll_from_totals_matches_exact_ratio_across_arithmetic_boundaries() {
        let hour_denom = ExactRatio::from(1_000_000_u64 * 365 * 12);

        // 1. Zero weighted rate skips the draw closure completely.
        let zero_sum = crate::deaths::StandingWorkTotals {
            places: 10,
            death: [0, 0],
            injury: [0, 0],
        };
        let res = quiet_roll_from_totals(
            zero_sum,
            [5, 5],
            10,
            || panic!("draw should not be invoked when weighted rate is zero"),
            &hour_denom,
        )
        .unwrap();
        assert!(!res);

        // 2. Fractional u128 fast path (hit and miss).
        let frac_sum = crate::deaths::StandingWorkTotals {
            places: 1,
            death: [1_000_000, 0],
            injury: [1_000_000, 0],
        };
        assert_quiet_roll_matches(
            frac_sum,
            [100, 0],
            100,
            &[0, 1, 1_u64 << 40, u64::MAX],
            &hour_denom,
        );

        // 3. Overflowing draw * den exercises the BigInt comparison branch (hit and miss).
        let big_den_places = 1_000_000_000_000_000_u64;
        let big_den = u128::from(big_den_places) * 4_380_000_u128 * 1000_u128;
        assert!(u128::from(u64::MAX).checked_mul(big_den).is_none());
        let big_den_sum = crate::deaths::StandingWorkTotals {
            places: big_den_places,
            death: [big_den / 2, 0],
            injury: [0, 0],
        };
        assert_quiet_roll_matches(
            big_den_sum,
            [1, 0],
            1,
            &[0, (1_u64 << 63) - 1, 1_u64 << 63, u64::MAX],
            &hour_denom,
        );

        // 4. Overflowing weighted product falls back to ExactRatio path.
        let overflow_sum = crate::deaths::StandingWorkTotals {
            places: u64::MAX,
            death: [u128::from(u64::MAX) * u128::from(u32::MAX), 0],
            injury: [u128::from(u64::MAX) * u128::from(u32::MAX), 0],
        };
        assert!(
            (overflow_sum.death[0] + overflow_sum.injury[0])
                .checked_mul(u128::from(u64::MAX))
                .is_none()
        );
        assert_quiet_roll_matches(
            overflow_sum,
            [u64::MAX, 0],
            u64::MAX,
            &[0, u64::MAX / 2, u64::MAX],
            &hour_denom,
        );

        // 5. Transition right around expected / capped_mean == 1 (den - 1, den, den + 1).
        for workers in [1_u64, 5_u64] {
            let capped_mean_num = 800_u128
                + 120 * u128::from(workers.min(2))
                + 60 * u128::from(workers.min(4))
                + 20 * u128::from(workers.min(12));
            let den = 4_380_000_u128 * capped_mean_num;
            for weighted_num in [den - 1, den, den + 1] {
                let sum = crate::deaths::StandingWorkTotals {
                    places: 1,
                    death: [weighted_num, 0],
                    injury: [0, 0],
                };
                assert_quiet_roll_matches(
                    sum,
                    [1, 0],
                    workers,
                    &[0, u64::MAX / 2, u64::MAX],
                    &hour_denom,
                );
            }
        }
    }
}
