//! Tests for raw level accrual, weighted suitability, attendance sampling, and bogs.

use super::*;

#[test]
fn ck499_unpaid_work_keeps_exact_tools_across_reload() {
    use ck_sim::{Canonical, Reader};
    let factor = crate::fractions::Fraction::ratio(2, 3);
    for negative in [false, true] {
        let mut account = crate::bigint::Big::new(if negative { 10 } else { 0 });
        let mut basis = crate::daily_rounding::MonthlyRound::default();
        for day in 0..3 {
            crate::daily_production::accrue_unpaid_daily_exact(
                &mut account,
                &mut basis,
                &[1],
                1,
                &factor,
                negative,
            )
            .unwrap();
            if day == 0 {
                let mut bytes = Vec::new();
                basis.encode(&mut bytes).unwrap();
                basis =
                    crate::daily_rounding::MonthlyRound::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(
            account,
            crate::bigint::Big::new(if negative { 8 } else { 2 })
        );
    }
}

#[test]
fn ck519_unpaid_work_rounds_cumulatively_across_reload() {
    use ck_sim::{Canonical, Reader};
    for negative in [false, true] {
        let mut account = crate::bigint::Big::new(if negative { 100 } else { 0 });
        let mut basis = crate::daily_rounding::MonthlyRound::default();
        for day in 1..=30 {
            crate::daily_production::accrue_unpaid_daily(
                &mut account,
                &mut basis,
                &[1],
                2,
                negative,
            )
            .unwrap();
            if day == 15 {
                let mut bytes = Vec::new();
                basis.encode(&mut bytes).unwrap();
                basis =
                    crate::daily_rounding::MonthlyRound::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
        assert_eq!(account.to_u128(), Some(if negative { 85 } else { 15 }));
    }
}

#[test]
fn ck519_unpaid_month_is_saved_with_its_level() {
    use ck_sim::Reader;
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[0] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let mut records = place.buildings[farm].level_records.clone();
    records[0]
        .unpaid_work
        .insert("oats".into(), crate::bigint::Big::default());
    for day in 1..=30 {
        let record = &mut records[0];
        let account = record.unpaid_work.get_mut("oats").unwrap();
        let basis = record.unpaid_month.entry("oats".into()).or_default();
        crate::daily_production::accrue_unpaid_daily(account, basis, &[1], 2, false).unwrap();
        if day == 15 {
            let mut bytes = Vec::new();
            crate::encode_level_records(&records, &mut bytes).unwrap();
            records = crate::decode_level_records(&mut Reader::new(&bytes))
                .unwrap()
                .into();
        }
    }
    assert_eq!(records[0].unpaid_work["oats"].to_u128(), Some(15));
}

#[test]
fn ck519_raw_yield_uses_current_month_effective_days_and_upkeep() {
    let mut day = crate::daily_production::RawYield {
        annual: 31,
        season_pm: 1000,
        weighted_suitability: 1000 * 12 * 1000,
        weighted_scale: 1,
        filled: 1_000_000,
        places: 1_000_000,
        manager_pm: 1000,
        quality: 1000,
        quality_reference: 1000,
        month_days: 31,
    };
    assert_eq!(day.accrue(0), Some((1, 0)));
    assert_eq!(day.nominal_milli(), Some(1000));
    assert_eq!(
        day.accrue_after_own_tools(0, 200 * 1000),
        Some((0, TICKS_PER_UNIT * 4 / 5))
    );
    assert_eq!(
        day.accrue_at_condition(0, 200 * 1000, 30_000),
        Some((0, TICKS_PER_UNIT * 2 / 5))
    );
    assert_eq!(day.accrue_at_condition(0, 0, 0), Some((0, 0)));
    let work = ck_sim::exact_ratio::ExactRatio::from_signed(27, 50);
    assert_eq!(day.full_at_work(&work, 0), Some(work.clone()));
    assert_eq!(
        day.accrue_at_work_and_condition(0, &work, 0, 30_000),
        Some((0, TICKS_PER_UNIT * 27 / 100))
    );
    day.filled = 500_000;
    assert_eq!(day.nominal_milli(), Some(500));
    day.weighted_suitability = 1000 * 12 * 800;
    let (units, carry) = day.accrue(0).unwrap();
    assert_eq!(units, 0);
    assert_eq!(carry, TICKS_PER_UNIT * 2 / 5);
    day.season_pm = 0;
    assert_eq!(day.accrue(carry), Some((0, carry)));
}

#[test]
fn ck519_daily_milk_is_limited_by_work_and_head_count() {
    let mut day = crate::daily_production::MilkDay {
        heads: 30,
        work_numerator: 2_000_000,
        work_denominator: 1_000_000,
        head_months_per_batch: 1,
        head_months_denominator: 1,
        work_milli_per_batch: 2400,
        output_milli_per_batch: 120_000,
        output_factor_pm: 1000,
        season_pm: 1000,
        month_days: 30,
    };
    // Two worker-days milk 25 of the 30 cows: 25 × 120 / 30 = 100 units.
    let (heads, denominator) = day.head_days().unwrap();
    assert_eq!(heads, 25 * denominator);
    let (work, denominator) = day.work_used().unwrap();
    assert_eq!(work, 2 * denominator);
    assert_eq!(day.accrue(0), Some((100, 0)));
    day.head_months_per_batch = 2;
    day.work_milli_per_batch = 4800;
    day.output_milli_per_batch = 240_000;
    assert_eq!(day.accrue(0), Some((100, 0)));
    day.head_months_per_batch = 1;
    day.head_months_denominator = 2;
    day.work_milli_per_batch = 1200;
    day.output_milli_per_batch = 60_000;
    assert_eq!(day.accrue(0), Some((100, 0)));
    day.output_factor_pm = 800;
    assert_eq!(day.accrue(0), Some((80, 0)));
    day.output_factor_pm = 1000;
    day.season_pm = 500;
    assert_eq!(day.accrue(0), Some((50, 0)));
    day.season_pm = 1000;
    day.heads = 10;
    assert_eq!(day.accrue(0), Some((40, 0)));
    let (work, denominator) = day.work_used().unwrap();
    assert_eq!(work * 5, denominator * 4);
    day.work_numerator = 0;
    assert_eq!(day.accrue(123), Some((0, 123)));
}

#[test]
fn ck519_raw_levels_sum_before_the_single_tick_floor() {
    let mut rules = crate::fixtures::rules();
    crate::tests::flatten_pasture(&mut rules);
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    let building = &mut place.buildings[farm];
    building.method_levels[0] = 2;
    crate::tests::sync_levels(&rules, building);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
    let staffed = pools.iter().map(|_| 5_000_000).collect::<Vec<_>>();
    assert_eq!(
        crate::daily_production::level_staffed_micro(definition, building, &pools, &staffed)
            .unwrap(),
        vec![2_500_000, 2_500_000]
    );
    let mut daily_building = building.clone();
    let mut reference_building = building.clone();
    let daily =
        crate::upkeep::schedule_daily(definition, &mut daily_building, &pools, &staffed, 365)
            .unwrap();
    assert!(!daily.is_empty());
    let reference_staffed = staffed
        .iter()
        .map(|n| ck_sim::exact_ratio::ExactRatio::from(*n))
        .collect::<Vec<_>>();
    let reference = crate::upkeep::schedule_levels_exact(
        definition,
        &mut reference_building,
        &pools,
        &reference_staffed,
        crate::upkeep::Period {
            day_scale: 1_000_000,
            month_days: 1,
            year_days: 365,
            closes_year: false,
        },
    )
    .unwrap();
    for expected in &daily {
        let found = reference
            .iter()
            .find(|need| need.level == expected.level && need.class == expected.class)
            .unwrap();
        assert_eq!(
            found.amount,
            ck_sim::exact_ratio::ExactRatio::from_signed(i128::from(expected.milli), 1000)
        );
    }
    assert_eq!(
        crate::daily_production::weighted_suitability(
            &rules,
            definition,
            building,
            0,
            "oats",
            false,
            None,
            &[800, 1000]
        ),
        Some(1000 * 12 * 1800)
    );
    building.level_records[0].paused = true;
    assert_eq!(
        crate::daily_production::weighted_suitability(
            &rules,
            definition,
            building,
            0,
            "oats",
            false,
            None,
            &[800, 1000]
        ),
        Some(1000 * 12 * 1000)
    );
}

#[test]
fn ck519_level_attribution_floors_only_after_adding_job_shares() {
    assert_eq!(
        crate::daily_production::raw_accrual_and_staffing::floor_fraction_sum(&[(1, 2), (1, 2)]),
        Some(1)
    );
    assert_eq!(
        crate::daily_production::raw_accrual_and_staffing::floor_fraction_sum(&[(1, 3), (1, 3)]),
        Some(0)
    );
    assert_eq!(
        crate::daily_production::raw_accrual_and_staffing::floor_fraction_sum(&[
            (u128::MAX - 1, u128::MAX),
            (u128::MAX - 2, u128::MAX - 1)
        ]),
        Some(1)
    );
    assert_eq!(
        crate::daily_production::raw_accrual_and_staffing::floor_fraction_sum(&[(1, 0)]),
        None
    );
}

#[test]
fn ck519_daily_raw_accrues_a_month_from_the_saved_attendance() {
    let mut rules = crate::fixtures::rules();
    crate::tests::flatten_pasture(&mut rules);
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.jobs.iter().any(|job| job.id == "peasant_labour"))
        .unwrap();
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let oats = crate::fixtures::good(&rules, "oats");
    let date = ck_sim::Date {
        year: 768,
        month: 3,
        day: 1,
        hour: 0,
    };
    let mut total = 0;
    for _ in 0..31 {
        total += crate::daily_production::accrue_raw_good(
            &rules,
            definition,
            building,
            u32::try_from(farm).unwrap(),
            method,
            oats,
            31,
            false,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            date,
            &today,
            &[1000],
            0,
        )
        .unwrap();
    }
    assert_eq!(total, 31);
    assert_eq!(building.production_carries[method][oats], 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_raw_month_matches_after_midmonth_world_reload() {
    use ck_sim::Canonical;
    let mut rules = crate::fixtures::rules();
    crate::tests::flatten_pasture(&mut rules);
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.jobs.iter().any(|job| job.id == "peasant_labour"))
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let pools = crate::level_job_pools(definition, &place.buildings[farm].method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut uninterrupted = crate::fixtures::world(vec![place]);
    let mut reloaded = uninterrupted.clone();
    // A closed February becomes productive on 1 March, including after a
    // save immediately before the season opens.
    let mut seasonal_rules = rules.clone();
    seasonal_rules.seasons.get_mut("grain").unwrap()[1] = 0;
    let seasonal_definition = seasonal_rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let mut seasonal = uninterrupted.clone();
    let production = |state: &mut crate::EconomyState, month, day| {
        crate::daily_production::accrue_raw_good(
            &seasonal_rules,
            seasonal_definition,
            &mut state.places[0].buildings[farm],
            u32::try_from(farm).unwrap(),
            method,
            oats,
            31,
            false,
            &crate::FarmlandQuality::uniform(seasonal_rules.fertility_reference_pm),
            ck_sim::Date {
                year: 768,
                month,
                day,
                hour: 0,
            },
            &today,
            &[1000],
            0,
        )
        .unwrap()
    };
    assert_eq!(production(&mut seasonal, 2, 29), 0);
    seasonal = crate::EconomyState::from_bytes(&seasonal.to_bytes().unwrap()).unwrap();
    assert_eq!(production(&mut seasonal, 3, 1), 1);
    let mut made = [0_u64; 2];
    for day in 1..=31 {
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day,
            hour: 0,
        };
        for (index, state) in [&mut uninterrupted, &mut reloaded].into_iter().enumerate() {
            made[index] += crate::daily_production::accrue_raw_good(
                &rules,
                definition,
                &mut state.places[0].buildings[farm],
                u32::try_from(farm).unwrap(),
                method,
                oats,
                31,
                false,
                &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
                date,
                &today,
                &[1000],
                0,
            )
            .unwrap();
        }
        if day == 15 {
            let mut bytes = Vec::new();
            reloaded.encode(&mut bytes).unwrap();
            reloaded = crate::EconomyState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(made, [31, 31]);
    assert_eq!(
        reloaded.places[0].buildings[farm].production_carries,
        uninterrupted.places[0].buildings[farm].production_carries
    );
}

#[test]
fn ck519_one_of_thirteen_places_keeps_the_yield_denominator() {
    use ck_sim::Canonical;
    let mut rules = crate::fixtures::rules();
    crate::tests::flatten_pasture(&mut rules);
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    let data = &mut rules.buildings[kind].methods[method];
    data.jobs.retain(|job| job.id == "peasant_labour");
    data.jobs[0].places = 13;
    data.jobs[0].manager = false;
    data.made_by.clear();
    let definition = &rules.buildings[kind];
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let today = std::collections::BTreeMap::from([(
        (u32::try_from(farm).unwrap(), 0, "peasant_labour".into()),
        1_000_000,
    )]);
    let oats = crate::fixtures::good(&rules, "oats");
    let mut state = crate::fixtures::world(vec![place]);
    for day in 1..=31 {
        let made = crate::daily_production::accrue_raw_good(
            &rules,
            definition,
            &mut state.places[0].buildings[farm],
            u32::try_from(farm).unwrap(),
            method,
            oats,
            1,
            false,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            ck_sim::Date {
                year: 768,
                month: 3,
                day,
                hour: 0,
            },
            &today,
            &[1000],
            0,
        )
        .unwrap();
        assert_eq!(made, 0);
        if day == 1 {
            assert_eq!(
                state.places[0].buildings[farm].production_carries[method][oats],
                TICKS_PER_UNIT / (31 * 13)
            );
        }
        if day == 20 {
            state = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        }
    }
    let march = state.places[0].buildings[farm].production_carries[method][oats];
    assert!(TICKS_PER_UNIT / 13 - march <= 31);
    let made = crate::daily_production::accrue_raw_good(
        &rules,
        definition,
        &mut state.places[0].buildings[farm],
        u32::try_from(farm).unwrap(),
        method,
        oats,
        1,
        false,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        ck_sim::Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 0,
        },
        &today,
        &[1000],
        0,
    )
    .unwrap();
    assert_eq!(made, 0);
    assert_eq!(
        state.places[0].buildings[farm].production_carries[method][oats],
        march + TICKS_PER_UNIT / (30 * 13)
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness compares both goods and mixed-level factors on one fixture."
)]
fn ck519_daily_bog_output_preserves_ck524_carry_factor() {
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("bog_ore".into(), vec![1000; 12]);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "bog_ore_digging")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 5);
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let pools = crate::level_job_pools(definition, &place.buildings[farm].method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    for (id, fixed) in [("bog_ore", false), ("brushwood", false)] {
        let good = crate::fixtures::good(&rules, id);
        let annual = if fixed {
            definition.methods[method].byproducts[id]
        } else {
            definition.methods[method].annual_output[id]
        };
        let run = |factor| {
            let mut building = place.buildings[farm].clone();
            building.level_records[0].ore_factor_pm = factor;
            let units = crate::daily_production::accrue_raw_good(
                &rules,
                definition,
                &mut building,
                u32::try_from(farm).unwrap(),
                method,
                good,
                annual,
                fixed,
                &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
                ck_sim::Date {
                    year: 768,
                    month: 7,
                    day: 1,
                    hour: 0,
                },
                &today,
                &[1000],
                0,
            )
            .unwrap();
            u128::from(units) * TICKS_PER_UNIT + building.production_carries[method][good]
        };
        let local = run(1000);
        let distant = run(400);
        assert!(local > 0, "{id}");
        assert!((distant * 5).abs_diff(local * 2) <= 5, "{id}");
        let mut mixed = place.buildings[farm].clone();
        mixed.units = 10;
        mixed.method_levels[method] = 2;
        crate::tests::sync_levels(&rules, &mut mixed);
        mixed.level_records[0].ore_factor_pm = 1000;
        mixed.level_records[1].ore_factor_pm = 400;
        let pools = crate::level_job_pools(definition, &mixed.method_levels).unwrap();
        let days = pools
            .iter()
            .map(|pool| {
                (
                    (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                    pool.places * 1_000_000,
                )
            })
            .collect();
        let units = crate::daily_production::accrue_raw_good(
            &rules,
            definition,
            &mut mixed,
            u32::try_from(farm).unwrap(),
            method,
            good,
            annual,
            fixed,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            ck_sim::Date {
                year: 768,
                month: 7,
                day: 1,
                hour: 0,
            },
            &days,
            &[1000, 1000],
            0,
        )
        .unwrap();
        let mixed_ticks =
            u128::from(units) * TICKS_PER_UNIT + mixed.production_carries[method][good];
        assert!(
            (mixed_ticks * 5).abs_diff(local * 7) <= 5,
            "{id} pooled levels"
        );
    }
}
