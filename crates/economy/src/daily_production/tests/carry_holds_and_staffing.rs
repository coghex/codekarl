//! Tests for fixed-tick carry, unpaid work, building hold debits, and staffing days.

use super::*;

#[test]
fn ck519_fixed_ticks_carry_thirteen_months_without_early_rounding() {
    use ck_sim::{Canonical, Reader};
    let daily = TICKS_PER_UNIT / (31 * 13);
    let mut carry = 0;
    let mut made = 0_u128;
    for day in 0..31 * 13 {
        let (whole, next) = accrue(carry, 1, 31 * 13).unwrap();
        made += u128::from(whole);
        carry = next;
        if day == 19 {
            let mut bytes = Vec::new();
            carry.encode(&mut bytes).unwrap();
            carry = u128::decode(&mut Reader::new(&bytes)).unwrap();
        }
    }
    assert_eq!(made * TICKS_PER_UNIT + carry, daily * 31 * 13);
    assert!(TICKS_PER_UNIT - (made * TICKS_PER_UNIT + carry) < 31 * 13);
    let (next, _) = accrue(carry, 1, 31 * 13).unwrap();
    assert_eq!(made + u128::from(next), 1);
}

#[test]
fn ck519_fractional_daily_output_makes_first_unit_on_day_three() {
    let mut carry = 0;
    let mut whole = Vec::new();
    for _ in 0..3 {
        let (made, next) = accrue(carry, 2, 5).unwrap();
        whole.push(made);
        carry = next;
    }
    assert_eq!(whole, [0, 0, 1]);
    assert_eq!(carry, TICKS_PER_UNIT / 5);
}

#[test]
fn ck519_saved_worked_jobs_pay_each_pop_at_its_own_offer() {
    use ck_sim::Canonical;
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 2);
    place
        .trade
        .worked_days_millionths
        .insert((0, 0, "manager".into()), 10_000_000);
    place
        .trade
        .worked_days_millionths
        .insert((0, 1, "labourer".into()), 9_000_000);
    let offers =
        std::collections::BTreeMap::from([("manager".into(), 155), ("labourer".into(), 62)]);
    let world = crate::fixtures::world(vec![place]);
    let restored = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    for state in [&world, &restored] {
        let worked = &state.places[0].trade.worked_days_millionths;
        assert_eq!(
            crate::daily_production::worked_pay(worked, &offers, 0, 0, 31),
            Some(50)
        );
        assert_eq!(
            crate::daily_production::worked_pay(worked, &offers, 0, 1, 31),
            Some(18)
        );
    }
}

#[test]
fn ck499_raw_yield_uses_exact_level_factors_before_tick_floor() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let pools =
        crate::building_job_pools(definition, &place.buildings[farm].method_levels).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| pool.places * 1_000_000)
        .collect::<Vec<_>>();
    let oats = crate::fixtures::good(&rules, "oats");
    let date = ck_sim::Date {
        year: 768,
        month: 3,
        day: 1,
        hour: 12,
    };
    let mut legacy = place.buildings[farm].clone();
    let mut exact = legacy.clone();
    let mut full = legacy.clone();
    let legacy_units = crate::daily_production::accrue_raw_pooled(
        &rules,
        definition,
        &mut legacy,
        method,
        oats,
        310,
        false,
        &crate::FarmlandQuality::uniform(1000),
        date,
        (&pools, &staffed, 1000),
        &[800],
        0,
        1000,
        None,
    )
    .unwrap();
    let exact_units = crate::daily_production::accrue_raw_pooled_exact(
        &rules,
        definition,
        &mut exact,
        method,
        oats,
        310,
        false,
        &crate::FarmlandQuality::uniform(1000),
        date,
        (&pools, &staffed, 1000),
        &[crate::switching::Fraction::ratio(4, 5)],
        &R::ZERO,
        1000,
        None,
    )
    .unwrap();
    assert_eq!(legacy_units, exact_units);
    assert_eq!(legacy.production_carries, exact.production_carries);
    assert_eq!(
        legacy.condition.production_value.current_milli,
        exact.condition.production_value.current_milli
    );
    crate::daily_production::accrue_raw_pooled_exact(
        &rules,
        definition,
        &mut full,
        method,
        oats,
        310,
        false,
        &crate::FarmlandQuality::uniform(1000),
        date,
        (&pools, &staffed, 1000),
        &[crate::switching::Fraction::ratio(1, 1)],
        &R::ZERO,
        1000,
        None,
    )
    .unwrap();
    assert!(full.condition.production_value.current_milli > R::ZERO);
    assert_eq!(
        exact.condition.production_value.current_milli,
        full.condition.production_value.current_milli * R::from_signed(4, 5)
    );
}

#[test]
fn ck499_weighted_raw_suitability_keeps_exact_tool_factors() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].method_levels[method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let full = crate::daily_production::weighted_suitability(
        &rules,
        definition,
        &place.buildings[farm],
        method,
        "oats",
        false,
        None,
        &[1000],
    )
    .unwrap();
    let exact = crate::daily_production::weighted_suitability_exact(
        &rules,
        definition,
        &place.buildings[farm],
        method,
        "oats",
        false,
        None,
        &[crate::switching::Fraction::ratio(2, 3)],
    )
    .unwrap();
    assert_eq!(exact, R::new(num_bigint::BigInt::from(full) * 2, 3.into()));
    let rounded = crate::daily_production::weighted_suitability(
        &rules,
        definition,
        &place.buildings[farm],
        method,
        "oats",
        false,
        None,
        &[666],
    )
    .unwrap();
    assert_ne!(exact, R::from(rounded));
}

#[test]
fn ck499_exact_raw_weight_matches_whole_scale_and_preserves_fraction() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let day = crate::daily_production::RawYield {
        annual: 310,
        season_pm: 1000,
        weighted_suitability: 12_000_000,
        weighted_scale: 1,
        filled: 10,
        places: 10,
        manager_pm: 1000,
        quality: 1000,
        quality_reference: 1000,
        month_days: 31,
    };
    let one = R::ONE;
    let zero = R::ZERO;
    let weighted = R::from(day.weighted_suitability);
    let (whole, carry, full) = day
        .accrue_with_exact_weight(0, &weighted, &one, &zero, 120_000)
        .unwrap();
    assert_eq!(
        (whole, carry),
        day.accrue_at_condition(0, 0, 120_000).unwrap()
    );
    let reduced = &weighted * R::from_signed(2, 3);
    let (_, _, fraction) = day
        .accrue_with_exact_weight(0, &reduced, &one, &zero, 120_000)
        .unwrap();
    assert_eq!(fraction, full * R::from_signed(2, 3));
}

#[test]
fn ck519_raw_carry_crosses_leap_february_without_reset() {
    use ck_sim::{Canonical, Reader};
    let mut carry = 0_u128;
    let mut expected = 0_u128;
    for days in [31_u128, 29, 31] {
        let month_opening = carry;
        for day in 0..days {
            let (whole, next) = accrue(carry, 1, days * 10).unwrap();
            assert_eq!(whole, 0);
            carry = next;
            expected += TICKS_PER_UNIT / (days * 10);
            if day == 0 {
                assert_eq!(carry, month_opening + TICKS_PER_UNIT / (days * 10));
            }
            if days == 29 && day == 14 {
                let mut bytes = Vec::new();
                carry.encode(&mut bytes).unwrap();
                carry = u128::decode(&mut Reader::new(&bytes)).unwrap();
            }
        }
    }
    assert_eq!(carry, expected);
}

#[test]
fn ck519_shearing_work_keeps_daily_fraction_until_payday() {
    let rules = crate::fixtures::shipped();
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "shearing")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    let mut work = vec![Vec::new(); definition.methods.len()];
    work[method].push((
        building.level_records[0].number,
        crate::switching::Fraction::ratio(2, 3),
    ));
    crate::daily_production::save_shearing_work(definition, building, &work).unwrap();
    crate::daily_production::save_shearing_work(definition, building, &work).unwrap();
    assert_eq!(
        building.level_records[0].shear_month.work(),
        Some(crate::switching::Fraction::ratio(4, 3))
    );
}

#[test]
fn ck519_daily_herd_limits_match_exact_half_staffing() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "cattle_herding")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::tests::sync_levels(&rules, building);
    let pools = crate::building_job_pools(definition, &building.method_levels).unwrap();
    let micro = pools
        .iter()
        .map(|pool| pool.places * 500_000)
        .collect::<Vec<_>>();
    let exact = micro
        .iter()
        .map(|&n| ck_sim::exact_ratio::ExactRatio::from_signed(i128::from(n), 1_000_000))
        .collect::<Vec<_>>();
    let expected =
        crate::herding_soft_maximums_exact(&rules, definition, building, &pools, &exact).unwrap();
    let actual =
        crate::daily_production::herd_soft_limits(&rules, definition, building, &pools, &micro)
            .unwrap();
    assert_eq!(actual, expected);
    assert!(actual[cattle].unwrap() > 0);
}

#[test]
fn estate_holds_keep_their_old_and_make_parts_through_debits_and_losses() {
    let first = split_hold(10, 6, 0, 0, 4).unwrap();
    assert_eq!(first, HoldSplit { old: 4, made: 0 });
    let second = split_hold(10, 6, 4, 0, 3).unwrap();
    assert_eq!(second, HoldSplit { old: 0, made: 3 });
    assert_eq!(
        debit_hold(first, 2),
        Some((HoldSplit { old: 2, made: 0 }, 0))
    );
    // After three old units arrive, a loss consumes unlocked stock before it reaches the holds.
    let mut holds = [first, second];
    retain_locked(&mut holds, 5).unwrap();
    assert_eq!(
        holds,
        [HoldSplit { old: 3, made: 0 }, HoldSplit { old: 0, made: 2 }]
    );
    let mut equal = [HoldSplit { old: 5, made: 0 }, HoldSplit { old: 0, made: 5 }];
    retain_locked(&mut equal, 9).unwrap();
    assert_eq!(
        equal,
        [HoldSplit { old: 5, made: 0 }, HoldSplit { old: 0, made: 4 }]
    );
    let before = equal;
    assert_eq!(retain_locked(&mut equal, 10), None);
    assert_eq!(equal, before);
}

#[test]
fn stock_draws_preserve_old_make_and_locked_sources() {
    // Forty old and thirty made: a creditor takes make first; an ordinary sale takes old first.
    assert_eq!(
        draw_unlocked(70, 30, 0, 0, 35, DrawSource::Creditor),
        Some((35, 0))
    );
    assert_eq!(
        draw_unlocked(70, 30, 0, 0, 20, DrawSource::Creditor),
        Some((50, 10))
    );
    assert_eq!(
        draw_unlocked(70, 30, 0, 0, 35, DrawSource::Ordinary),
        Some((35, 30))
    );
    // Four old locked and six made: a normal draw cannot take the locked old.
    assert_eq!(
        draw_unlocked(10, 6, 4, 0, 3, DrawSource::Ordinary),
        Some((7, 3))
    );
    assert_eq!(draw_unlocked(10, 6, 4, 0, 7, DrawSource::Ordinary), None);
    assert_eq!(draw_unlocked(10, 6, 0, 0, 7, DrawSource::Owner), None);
    assert_eq!(
        draw_unlocked(10, 6, 0, 2, 4, DrawSource::Owner),
        Some((6, 2))
    );
    assert_eq!(draw_unlocked(10, 6, 5, 0, 0, DrawSource::Ordinary), None);
}

#[test]
fn ck519_only_production_that_fits_own_stock_becomes_make() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels[0] = 1;
    crate::tests::sync_levels(&rules, building);
    building.stock.fill(0);
    let good_cap = crate::building_good_cap(&rules, building, oats).unwrap();
    let volume_cap = crate::receipt_capacity_ml(&rules, building).unwrap()
        / u128::from(rules.goods[oats].volume_ml);
    let cap = good_cap.min(u64::try_from(volume_cap).unwrap());
    building.stock[oats] = cap - 2;
    assert_eq!(
        crate::daily_production::receive_own_make(&rules, building, oats, 5).unwrap(),
        3
    );
    assert_eq!(building.stock[oats], cap);
    assert_eq!(building.monthly_make[&u32::try_from(oats).unwrap()], 2);
}

#[test]
fn fractional_days_advance_even_when_no_whole_unit_is_made() {
    let mut carry = 0;
    let mut made = Vec::new();
    for _ in 0..5 {
        let (units, rest) = accrue(carry, 2, 5).unwrap();
        made.push(units);
        carry = rest;
    }
    assert_eq!(made, [0, 0, 1, 0, 1]);
    assert_eq!(carry, 0);
}

#[test]
fn month_lengths_keep_the_same_carry_and_exact_daily_gains() {
    let mut carry = 0;
    let mut output = 0;
    for days in [31_u128, 29, 31] {
        for _ in 0..days {
            let (units, rest) = accrue(carry, 10, days).unwrap();
            output += units;
            carry = rest;
        }
    }
    assert_eq!(output, 30);
    assert_eq!(carry, 0);
}

#[test]
fn one_of_thirteen_places_stays_within_the_tick_drop_bound() {
    let mut carry = 0;
    let mut output = 0;
    let mut days_worked = 0;
    for days in [31_u128, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31, 31] {
        for _ in 0..days {
            let (units, rest) = accrue(carry, 1, 13 * days).unwrap();
            output += units;
            carry = rest;
            days_worked += 1;
        }
    }
    assert_eq!(output, 0);
    assert!(TICKS_PER_UNIT - carry <= days_worked);
    let (units, _) = accrue(carry, 1, 13 * 31).unwrap();
    assert_eq!(units, 1);
}

#[test]
fn wide_products_are_exact_and_invalid_inputs_are_rejected() {
    assert_eq!(
        accrue(0, u128::MAX - 1, u128::MAX),
        Some((0, TICKS_PER_UNIT - 1))
    );
    assert_eq!(accrue(TICKS_PER_UNIT, 0, 1), None);
    assert_eq!(accrue(0, 1, 0), None);
    assert_eq!(accrue(0, u128::MAX, 1), None);
    assert_eq!(accrue_factors(0, &[u128::MAX, 2], u128::MAX), Some((2, 0)));
    assert_eq!(accrue_factors(0, &[2, 3], 5), accrue(0, 6, 5));
    assert_eq!(accrue_factors(0, &[1], 0), None);
}

fn heavy_pools() -> Vec<crate::JobPool> {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let definition = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let turf = definition
        .methods
        .iter()
        .position(|m| m.id == "turf_cutting")
        .unwrap();
    place.buildings[farm].method_levels = vec![0; definition.methods.len()];
    place.buildings[farm].method_levels[turf] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    let levels = crate::working_method_levels(&place.buildings[farm]).unwrap();
    crate::building_job_pools(definition, &levels).unwrap()
}

#[test]
fn production_days_floor_once_never_round_and_hold_to_the_ceiling() {
    let pools = heavy_pools();
    assert_eq!(pools[0].places, 10);
    let factor =
        |n: i64, d: i64| ck_sim::exact_ratio::ExactRatio::from_signed(i128::from(n), i128::from(d));
    let days = |nominal: u64, factors: &[ck_sim::exact_ratio::ExactRatio]| {
        crate::daily_production::production_days(&pools, &[nominal], factors, 1100)
            .map(|days| days[0])
    };
    // A sick crew: 666,667 millionth-days at 26/25 is 693,333.68, so the floor is 693,333 (nearest would be
    // 693,334).
    assert_eq!(days(666_667, &[factor(26, 25)]), Some(693_333));
    // A full crew at the top factor makes exactly 1.10 of its places' days, and no factor goes past the ceiling.
    assert_eq!(days(10_000_000, &[factor(11, 10)]), Some(11_000_000));
    assert_eq!(days(10_000_000, &[factor(3, 2)]), Some(11_000_000));
    // The bottom: 0.85.
    assert_eq!(days(10_000_000, &[factor(17, 20)]), Some(8_500_000));
    // No factor, or a factor of one, leaves the days alone.
    assert_eq!(days(666_667, &[]), Some(666_667));
    assert_eq!(days(666_667, &[factor(1, 1)]), Some(666_667));
    // A factor list that does not match the pools is refused.
    assert_eq!(
        crate::daily_production::production_days(&pools, &[1], &[factor(1, 1), factor(1, 1)], 1100),
        None
    );
}
