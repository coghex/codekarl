//! Tests for material byproducts, shellfish draws, sea catch days, and closures.

use super::*;

#[test]
fn ck519_material_byproduct_uses_the_material_season() {
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("clay".into(), vec![1000; 12]);
    rules.seasons.remove("brushwood");
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "clay_digging")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[method] = 1;
    crate::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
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
    let good = crate::fixtures::good(&rules, "brushwood");
    let made = crate::daily_production::accrue_raw_good(
        &rules,
        definition,
        &mut place.buildings[farm],
        u32::try_from(farm).unwrap(),
        method,
        good,
        35,
        false,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        ck_sim::Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 0,
        },
        &today,
        &[1000],
        0,
    )
    .unwrap();
    assert!(made > 0 || place.buildings[farm].production_carries[method][good] > 0);
}

#[test]
fn ck528_shells_month_uses_shellfish_daily_draws_across_reload() {
    use ck_sim::Canonical;

    let mut rules = crate::fixtures::shipped();
    crate::fixtures::flatten_pasture(&mut rules);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|m| m.id == "shore_gathering")
        .unwrap();
    let shells = crate::fixtures::good(&rules, "shells");
    let mut state = crate::fixtures::shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    building.levels = 1;
    building.units = 5;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    crate::fixtures::sync_levels(&rules, building);
    let pools = crate::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1_000_000))
        .collect();
    let start = 123_456_789_u128;
    building.production_carries[method][shells] = start;
    let mut replay = state.clone();
    let waters = crate::PlaceWaters::default();
    let mut expected = start;
    let mut made = [0_u64; 2];
    for day in 1..=31 {
        let date = ck_sim::Date {
            year: 768,
            month: 12,
            day,
            hour: 12,
        };
        let factor =
            crate::daily_production::catch_factor(1, "test", 0, 0, date, "shellfish", 300, 200, 0);
        expected += 36 * 120 * factor * TICKS_PER_UNIT / (1000 * 1_000_000_000 * 31);
        for (index, world) in [&mut state, &mut replay].into_iter().enumerate() {
            let catch = crate::daily_production::CatchDay {
                rules: &rules,
                definition,
                waters: &waters,
                seed: 1,
                place: "test",
                building_index: 0,
                method_index: method,
                good_index: shells,
                annual: 36,
                date,
                today: &today,
                scales: &[],
                upkeep_pm: &[1000],
                opening_price: rules.goods[shells].base_price,
            };
            made[index] += catch.accrue(&mut world.places[0].buildings[0]).unwrap();
        }
        if day == 15 {
            replay = crate::EconomyState::from_bytes(&replay.to_bytes().unwrap()).unwrap();
        }
    }
    assert_eq!(made[0], u64::try_from(expected / TICKS_PER_UNIT).unwrap());
    assert_eq!(
        state.places[0].buildings[0].production_carries[method][shells],
        expected % TICKS_PER_UNIT
    );
    assert_eq!(made[1], made[0]);
    assert_eq!(
        replay.places[0].buildings[0].production_carries[method][shells],
        expected % TICKS_PER_UNIT
    );
}

#[test]
fn ck525_daily_sea_catch_scales_with_the_staffed_crew() {
    let rules = crate::fixtures::shipped();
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
        .position(|m| m.id == "sea_fishing")
        .unwrap();
    let fish = crate::fixtures::good(&rules, "white_fish");
    place.buildings[farm].method_levels[method] = 1;
    crate::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    let pools = crate::level_job_pools(definition, &place.buildings[farm].method_levels).unwrap();
    let mut waters = crate::PlaceWaters::default();
    waters.rough_pm[6] = 0;
    let run = |parts: u64, condition, work: Option<&ck_sim::exact_ratio::ExactRatio>| {
        let today = pools
            .iter()
            .map(|pool| {
                (
                    (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                    pool.places * parts,
                )
            })
            .collect();
        let mut building = place.buildings[farm].clone();
        building.condition.value = condition;
        building.production_carries[method][fish] = 0;
        let units = crate::daily_production::CatchDay {
            rules: &rules,
            definition,
            waters: &waters,
            seed: 42,
            place: "shore",
            building_index: farm,
            method_index: method,
            good_index: fish,
            annual: 3500,
            date: ck_sim::Date {
                year: 768,
                month: 7,
                day: 1,
                hour: 0,
            },
            today: &today,
            scales: &[],
            upkeep_pm: &[1000],
            opening_price: rules.goods[fish].base_price,
        }
        .accrue_with_work(&mut building, work)
        .unwrap();
        (
            u128::from(units) * TICKS_PER_UNIT + building.production_carries[method][fish],
            building.condition.production_value.current_milli,
        )
    };
    let (full, value) = run(1_000_000, 60_000, None);
    let (half, _) = run(500_000, 60_000, None);
    assert!(full > 0);
    assert!(full.abs_diff(half * 2) <= 1, "daily tick floor");
    assert_eq!(run(0, 60_000, None).0, 0);
    let (worn, worn_value) = run(1_000_000, 30_000, None);
    assert!(
        full.abs_diff(worn * 2) <= 1,
        "condition applied before tick floor"
    );
    assert_eq!(value, worn_value, "value uses full-condition catch");
    let share = ck_sim::exact_ratio::ExactRatio::from_signed(27, 50);
    let (reduced, reduced_value) = run(1_000_000, 60_000, Some(&share));
    assert!((full * 27).abs_diff(reduced * 50) < 50);
    assert_eq!(reduced_value, value * share);
}

#[test]
fn ck519_fishing_uses_each_days_own_draw_and_closure() {
    let factors = (1..=31)
        .map(|day| {
            crate::daily_production::catch_factor(
                42,
                "shore",
                1,
                2,
                ck_sim::Date {
                    year: 768,
                    month: 3,
                    day,
                    hour: 0,
                },
                "white_fish",
                800,
                200,
                500,
            )
        })
        .collect::<Vec<_>>();
    assert!(factors.contains(&0));
    assert!(factors.iter().any(|factor| *factor > 0));
    assert_eq!(factors.iter().sum::<u128>(), 16_072_587_848);
}

#[test]
fn ck499_catch_retains_exact_level_tools_before_tick_floor() {
    use ck_sim::exact_ratio::ExactRatio as R;
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("white_fish".into(), vec![1000; 12]);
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
        .position(|item| item.id == "sea_fishing")
        .unwrap();
    let fish = crate::fixtures::good(&rules, "white_fish");
    place.buildings[farm].method_levels[method] = 1;
    crate::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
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
    let waters = crate::PlaceWaters::default();
    let date = ck_sim::Date {
        year: 768,
        month: 3,
        day: 1,
        hour: 0,
    };
    let catch = crate::daily_production::CatchDay {
        scales: &[],
        rules: &rules,
        definition,
        waters: &waters,
        seed: 42,
        place: "shore",
        building_index: farm,
        method_index: method,
        good_index: fish,
        annual: 3500,
        date,
        today: &today,
        upkeep_pm: &[800],
        opening_price: 1000,
    };
    let mut old = place.buildings[farm].clone();
    let mut exact = old.clone();
    let mut full = old.clone();
    let old_units = catch.accrue(&mut old).unwrap();
    let exact_units = catch
        .accrue_with_exact_factors(
            &mut exact,
            None,
            &[ck_economy::fractions::Fraction::ratio(4, 5)],
        )
        .unwrap();
    assert_eq!(old_units, exact_units);
    assert_eq!(old.production_carries, exact.production_carries);
    assert_eq!(
        old.condition.production_value.current_milli,
        exact.condition.production_value.current_milli
    );
    catch
        .accrue_with_exact_factors(
            &mut full,
            None,
            &[ck_economy::fractions::Fraction::ratio(1, 1)],
        )
        .unwrap();
    assert!(full.condition.production_value.current_milli > R::ZERO);
    assert_eq!(
        exact.condition.production_value.current_milli,
        full.condition.production_value.current_milli * R::from_signed(4, 5)
    );
}

#[test]
fn ck519_closed_sea_day_preserves_carry_then_open_day_advances_it() {
    let mut rules = crate::fixtures::shipped();
    rules.seasons.insert("white_fish".into(), vec![1000; 12]);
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
        .position(|m| m.id == "sea_fishing")
        .unwrap();
    let fish = crate::fixtures::good(&rules, "white_fish");
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    crate::fixtures::sync_levels(&rules, building);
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
    let mut waters = crate::PlaceWaters::default();
    waters.rough_pm[2] = 500;
    let spread = ck_economy::internal::production_tests::water::spreads("sea_fishing").unwrap();
    let date = |day| ck_sim::Date {
        year: 768,
        month: 3,
        day,
        hour: 0,
    };
    let draw = |day| {
        crate::daily_production::catch_factor(
            42,
            "shore",
            farm,
            0,
            date(day),
            "white_fish",
            spread.0,
            spread.1,
            500,
        )
    };
    let closed = (1..=31).find(|&day| draw(day) == 0).unwrap();
    let open = (1..=31).find(|&day| draw(day) > 0).unwrap();
    building.production_carries[method][fish] = 123;
    let mut catch = crate::daily_production::CatchDay {
        rules: &rules,
        definition,
        waters: &waters,
        seed: 42,
        place: "shore",
        building_index: farm,
        method_index: method,
        good_index: fish,
        annual: 3500,
        date: date(closed),
        today: &today,
        scales: &[],
        upkeep_pm: &[1000],
        opening_price: rules.goods[fish].base_price,
    };
    assert_eq!(catch.accrue(building).unwrap(), 0);
    assert_eq!(building.production_carries[method][fish], 123);
    catch.date = date(open);
    let units = catch.accrue(building).unwrap();
    let expected = 123 + 3500 * draw(open) * 2 * TICKS_PER_UNIT / (1_000_000_000 * 31);
    assert_eq!(
        u128::from(units) * TICKS_PER_UNIT + building.production_carries[method][fish],
        expected
    );
}
