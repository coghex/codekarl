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
    job_id: String,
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
    for (building_index, building) in place.buildings.iter().enumerate() {
        let building_id = u32::try_from(building_index).map_err(|_| fail())?;
        let def = rules.building_def(&building.kind).ok_or_else(fail)?;
        let pools = crate::building_job_pools(def, building).map_err(|_| fail())?;
        if building.employment.len() < pop_count {
            return Err(fail());
        }
        let mut pool_totals: Vec<Option<[u64; 2]>> = vec![Some([0_u64; 2]); pools.len()];
        for (pop_index, employment) in building.employment.iter().take(pop_count).enumerate() {
            if !employment.sex_totals_valid()
                || employment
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
        for (pool, totals) in pools.into_iter().zip(pool_totals) {
            match totals {
                None => active_pools.push(QuietActivePool {
                    building_index,
                    def,
                    job_id: pool.job.id,
                    counts: QuietPoolCounts::Overflow,
                }),
                Some(totals) => match totals[0].checked_add(totals[1]) {
                    None => active_pools.push(QuietActivePool {
                        building_index,
                        def,
                        job_id: pool.job.id,
                        counts: QuietPoolCounts::Overflow,
                    }),
                    Some(0) => {}
                    Some(workers) => active_pools.push(QuietActivePool {
                        building_index,
                        def,
                        job_id: pool.job.id,
                        counts: QuietPoolCounts::Active { totals, workers },
                    }),
                },
            }
        }
    }
    Ok(active_pools)
}

/// Validate the work-hour draws without changing the place. True means no accident is scheduled.
pub(crate) fn quiet(
    rules: &Rules,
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
        let QuietPoolCounts::Active { totals, workers: n } = pool.counts else {
            return Err(fail());
        };
        let building = &place.buildings[pool.building_index];
        let men = rules
            .causes
            .standing_work_rate(pool.def, building, &pool.job_id, Sex::Man)
            .ok_or_else(fail)?;
        let women = rules
            .causes
            .standing_work_rate(pool.def, building, &pool.job_id, Sex::Woman)
            .ok_or_else(fail)?;
        let mut weighted = ExactRatio::ZERO;
        if totals[0] > 0 {
            weighted += (&men.0 + &men.1) * ExactRatio::from(totals[0]);
        }
        if totals[1] > 0 {
            weighted += (&women.0 + &women.1) * ExactRatio::from(totals[1]);
        }
        if weighted.is_zero() {
            continue;
        }
        let expected = weighted / &hour_denom;
        let capped_mean = ExactRatio::from_signed(
            i128::from(800 + 120 * n.min(2) + 60 * n.min(4) + 20 * n.min(12)),
            1000,
        );
        let idx_bytes = ck_sim::u64_decimal(pool.building_index as u64, &mut idx_buf);
        let accidents = accident_count_with_draw(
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
            &(expected / capped_mean),
            n,
        )?;
        if accidents > 0 {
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
        let def = rules
            .buildings
            .iter()
            .find(|row| row.id == building.kind)
            .ok_or_else(fail)?;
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
            let men = rules
                .causes
                .standing_work_rate(def, building, &pool.job.id, Sex::Man)
                .ok_or_else(fail)?;
            let women = rules
                .causes
                .standing_work_rate(def, building, &pool.job.id, Sex::Woman)
                .ok_or_else(fail)?;
            let rates = [men, women];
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

    fn make_away_job(pop: u32, row: crate::away::AwayRow) -> crate::trade::Job {
        crate::trade::Job {
            number: 1,
            pop,
            kind: crate::trade::JobKind::Build {
                vehicle: 0,
                trip: None,
            },
            made: 0,
            need_goods: Vec::new(),
            need_animals: Vec::new(),
            stock: Vec::new(),
            animals: Vec::new(),
            fleece: std::collections::BTreeMap::new(),
            hands: Some(crate::trade::Hands {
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
            cargo_spoilage: crate::spoilage::Ages::default(),
            leg: 0,
            done: crate::expedition::ratio(0, 1),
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
}
