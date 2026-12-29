//! Tests for fuel balances.

use super::*;

#[test]
fn fuel_burn_on_first_closes_the_previous_month_window() {
    let mut rules = shipped_rules();
    for kind in &mut rules.pop_types {
        kind.births_pm_year = 0;
        kind.worker_deaths_pm_year = 0;
        kind.dependent_deaths_pm_year = 0;
    }
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 1;
    place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    place.pops[0].consumption.ticking_carries = vec![0; rules.goods.len()];
    place.pops[0].consumption.hearth_milli = 20;
    place.pops[0].consumption.fuel_need_month = 20;
    place.pops[0].consumption.fuel_burned_month = 0;
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    let pop = &state.places[0].pops[0];
    assert_eq!(
        (
            pop.consumption.fuel_need_month,
            pop.consumption.fuel_burned_month
        ),
        (0, 0)
    );
    // Fuel no longer applies a monthly death rate; exposure is handled by
    // the hourly cold plan instead.
    assert_eq!(pop.consumption.fuel_death_carry, 0);
}

#[test]
fn saved_fuel_state_refuses_each_invalid_field_with_pop_location() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    assert!(validate_fuel_state(&rules, &state).is_ok());
    state.places[0].pops[0].consumption.hearth_milli = 1000;
    let error = validate_fuel_state(&rules, &state).unwrap_err();
    assert!(error.entry.contains("pops.0.fuel.hearth"));
    assert!(error.problem.contains("1000"));
    state.places[0].pops[0].consumption.hearth_milli = 999;
    state.places[0].pops[0].consumption.fuel_burned_month = 2;
    state.places[0].pops[0].consumption.fuel_need_month = 1;
    assert!(
        validate_fuel_state(&rules, &state)
            .unwrap_err()
            .entry
            .contains("burned")
    );
    state.places[0].pops[0].consumption.fuel_burned_month = 1;
    state.places[0].pops[0].consumption.fuel_death_carry = 12_000_000;
    assert!(
        validate_fuel_state(&rules, &state)
            .unwrap_err()
            .entry
            .contains("death_carry")
    );
    let pop = &mut state.places[0].pops[0];
    pop.consumption.fuel_death_carry = 0;
    pop.stock.fill(0);
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 1;
    let error = validate_fuel_state(&rules, &state).unwrap_err();
    assert!(error.entry.contains("pops.0.fuel.comfort"));
}

#[test]
fn fuel_burns_two_windows_with_exact_remainders() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    let wood = good_at(&rules, "hardwood");
    place.pops[0].workers = 30;
    place.pops[0].dependents = 0;
    place.pops[0].stock[wood] = 100;
    let key = u32::try_from(wood).unwrap();
    place.pops[0].consumption.stock_spoilage.set(key, 1_000_000);
    let prices: Vec<_> = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    for _ in 0..31 {
        fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    }
    let c = &mut place.pops[0].consumption;
    assert_eq!(c.stock_spoilage.get(key), 810_000);
    assert_eq!(
        (
            c.fuel_need_month,
            c.fuel_burned_month,
            c.hearth_milli,
            ledger.opened[wood]
        ),
        (18_600, 18_600, 400, 19)
    );
    c.fuel_need_month = 0;
    c.fuel_burned_month = 0;
    ledger.opened[wood] = 0;
    for _ in 0..28 {
        fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    }
    let c = &place.pops[0].consumption;
    assert_eq!(c.stock_spoilage.get(key), 640_000);
    assert_eq!(
        (
            c.fuel_need_month,
            c.fuel_burned_month,
            c.hearth_milli,
            ledger.opened[wood]
        ),
        (16_800, 16_800, 600, 17)
    );
}

#[test]
fn fuel_orders_follow_price_and_abundant_fuels_settle_apart() {
    let mut rules = shipped_rules();
    fixtures::without_brushwood_fuel(&mut rules);
    flatten_pasture(&mut rules);
    let mut initial = shipped_production_fixture(&rules);
    let place = &mut initial.places[0];
    place.pops.truncate(1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].employment.truncate(1);
    place.buildings.truncate(1);
    place.buildings[0].employment.truncate(1);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    let wood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    place.buildings[0].stock[wood] = 100;
    let mut only_wood = initial.clone();
    assert!(
        daily_market_orders(&rules, &only_wood.places[0])
            .unwrap()
            .buy_units[peat]
            > 0
    );
    for _ in 0..1000 {
        update_daily_prices(&rules, &mut only_wood).unwrap();
    }
    let order = daily_market_orders(&rules, &only_wood.places[0]).unwrap();
    assert!(order.buy_units[wood] > 0);
    assert_eq!(order.buy_units[peat], 0);
    initial.places[0].buildings[0].stock[peat] = 100;
    for _ in 0..1000 {
        update_daily_prices(&rules, &mut initial).unwrap();
    }
    let place = &initial.places[0];
    let order = daily_market_orders(&rules, place).unwrap();
    assert_eq!(order.buy_units[wood], 0);
    assert!(order.buy_units[peat] > 0);
    assert!(place.prices_milli[wood] < rules.goods[wood].base_price * 1000);
    assert!(place.prices_milli[peat] < rules.goods[peat].base_price * 1000);
}

#[test]
fn fuel_method_data_refuses_missing_zero_and_misplaced_cell_limits() {
    for (index, cells) in [
        (2, None),
        (2, Some(0)),
        (3, None),
        (3, Some(0)),
        (0, Some(1)),
        (1, Some(1)),
    ] {
        let mut rules = shipped_rules();
        with_farm_wood(&mut rules);
        rules.buildings[0].methods[index].cells_per_level = cells;
        let error = rules.validate("fixture").unwrap_err();
        assert!(error.entry.contains("cells_per_level"), "{error}");
    }
}

#[test]
fn fuel_output_and_estimates_ignore_field_quality() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    with_farm_wood(&mut rules);
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    for (method_index, terrain, good, monthly) in
        [(2, "forest", "hardwood", 3000), (3, "bog", "peat", 8000)]
    {
        let method = &farm.methods[method_index];
        assert_eq!(
            starting_method_output(
                &rules,
                farm,
                method,
                good,
                method.annual_output[good],
                Some(terrain),
                &FarmlandQuality::uniform(0)
            )
            .unwrap(),
            starting_method_output(
                &rules,
                farm,
                method,
                good,
                method.annual_output[good],
                Some(terrain),
                &FarmlandQuality::uniform(1000)
            )
            .unwrap()
        );
        let mut baseline = None;
        for quality in [0, 1000] {
            let mut produced = Vec::new();
            let mut land = LandCounts {
                land_cells: BTreeMap::from([(terrain.to_owned(), method.cells_per_level.unwrap())]),
                ..LandCounts::default()
            };
            let assignment = assign_building_levels(
                &rules,
                farm,
                1,
                &mut land,
                &mut 0,
                &mut StartDemand::fixture(&rules, 0, 100_000_000),
                &FarmlandQuality::uniform(quality),
            )
            .unwrap();
            assert_eq!(assignment.method_levels[method_index], 1);
            assert_eq!(assignment.output[good], method.annual_output[good]);
            let mut state = shipped_production_fixture(&rules);
            let building = &mut state.places[0].buildings[0];
            building.method_levels = assignment.method_levels;
            building.level_records = assignment.level_records.into();
            building.method_suitability = assignment.method_suitability;
            building.herd_grazing_sums = assignment.herd_grazing_sums;
            building.stock[good_at(&rules, "hardwood")] = 10;
            prepare_test_people(&mut state.places[0]);
            rehydrate_market_prices(&rules, &mut state).unwrap();
            let active_month = if method_index == 2 { 12 } else { 8 };
            let share = u64::from(rules.seasons[good][usize::from(active_month - 1)]);
            assert_eq!(method.annual_output[good] * share / 1000, monthly);
            for month in [active_month, 6] {
                let mut day_state = state.clone();
                let ledger = run_daily_economy_with_quality(
                    &rules,
                    &mut day_state,
                    Date {
                        year: 768,
                        month,
                        day: 15,
                        hour: 12,
                    },
                    &BTreeMap::from([("fixture".to_owned(), FarmlandQuality::uniform(quality))]),
                )
                .unwrap();
                let index = good_at(&rules, good);
                let amount = u128::from(ledger.produced[index]) * daily_production::TICKS_PER_UNIT
                    + day_state.places[0].buildings[0].production_carries[method_index][index];
                assert_eq!(amount > 0, month == active_month);
                produced.push(amount);
                assert_eq!(ledger.produced[good_at(&rules, "oats")], 0);
                assert_eq!(ledger.produced[good_at(&rules, "cow_milk")], 0);
            }
            if let Some(expected) = &baseline {
                assert_eq!(
                    &produced, expected,
                    "field quality must not change fuel output"
                );
            } else {
                baseline = Some(produced);
            }
        }
    }
}

#[test]
fn shipped_fuel_goods_have_the_authored_properties() {
    let rules = shipped_rules();
    for (id, tags, supply, (unit, weight), volume, price, cap) in [
        (
            "hardwood",
            vec!["wood", "fuel", "roundwood", "container", "handle"],
            1000,
            ("load", 50_000),
            100_000,
            10,
            45_000,
        ),
        (
            "peat",
            vec!["fuel"],
            700,
            ("load", 50_000),
            150_000,
            6,
            60_000,
        ),
        (
            "brushwood",
            vec!["wood", "fuel"],
            250,
            ("faggot", 15_000),
            100_000,
            2,
            20_000,
        ),
    ] {
        let good = &rules.goods[good_at(&rules, id)];
        assert_eq!(good.tags, tags);
        assert_eq!(good.supplies["fuel"], supply);
        assert_eq!(
            (
                good.unit.as_str(),
                good.weight_g,
                good.volume_ml,
                good.base_price,
                good.pop_limit_milli
            ),
            (unit, weight, volume, price, cap)
        );
        assert!(good.stacked_outside);
        assert_eq!(
            (
                good.hunger_centi,
                good.necessities_centi,
                good.niceties_centi,
                good.luxuries_centi
            ),
            (0, 0, 0, 0)
        );
    }
}
