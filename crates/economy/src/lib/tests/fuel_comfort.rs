//! Tests for fuel comfort.

use super::*;

/// Takes `units` of a good from a pop that holds nothing for others.
fn pay_from(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    trade::pay_from_with_locks(
        rules,
        place,
        pop,
        good,
        units,
        &contracts::PlaceEstateLocks::default(),
    )
    .map(|_| ())
}

#[test]
fn degree_hours_roll_months_and_reject_invalid_or_overflowing_records() {
    let (rules, mut state) = daily_accounting_fixture();
    let place = &mut state.places[0];
    place.dh_months = (1..=12).collect();
    let original = place.dh_months.clone();
    record_degree_hours(place, true, 0).unwrap();
    assert_eq!(
        place.dh_months, original,
        "the first step of a January start must retain the normal year"
    );
    place.dh_month_now = 99;
    record_degree_hours(place, false, 4).unwrap();
    assert_eq!(place.dh_month_now, 103);
    record_degree_hours(place, true, 7).unwrap();
    assert_eq!(
        place.dh_months,
        vec![2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 103]
    );
    assert_eq!(place.dh_month_now, 7);
    // Food pantries are saved in kcal; the legacy test-only buffer is not saved.
    for pop in &mut state.places[0].pops {
        pop.consumption.pantry_hunger_centi.clear();
    }
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    let loaded = EconomyState::decode(&mut input).unwrap();
    input.finish().unwrap();
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
    assert_eq!(loaded.places[0].dh_months, state.places[0].dh_months);
    assert_eq!(loaded.places[0].dh_month_now, state.places[0].dh_month_now);
    let place = &mut state.places[0];
    place.dh_month_now = u64::MAX;
    assert!(record_degree_hours(place, false, 1).is_err());
    place.dh_months.pop();
    assert!(record_degree_hours(place, true, 0).is_err());
    let error = validate_fuel_state(&rules, &state).unwrap_err().to_string();
    assert!(error.contains(&state.places[0].id) && error.contains("dh_months"));
}

#[test]
fn mid_month_opening_replaces_that_calendar_month_on_the_first_roll() {
    for start in [1_usize, 10] {
        let (_, mut state) = daily_accounting_fixture();
        let place = &mut state.places[0];
        let mut normal: Vec<u64> = (1..=12).collect();
        normal.rotate_left(start - 1);
        place.dh_months = normal.clone();
        place.dh_month_now = 100 + start as u64;
        place.dh_days_now = 31;
        record_degree_hours(place, true, 7).unwrap();
        normal.rotate_left(1);
        normal[11] = 100 + start as u64;
        assert_eq!(place.dh_months, normal, "start month {start}");
        assert_eq!(place.dh_month_now, 7);
        assert_eq!(place.dh_days_now, 1);
    }
}

#[test]
fn comfort_above_the_new_target_returns_to_survival_without_losing_fuel() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    let wood = good_at(&rules, "hardwood");
    let pop = &mut place.pops[0];
    pop.kind = "peasant".into();
    pop.workers = 1;
    pop.dependents = 0;
    pop.stock.fill(0);
    pop.stock[wood] = 2;
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 700;
    place.dh_months = vec![6000; 12];
    rules.comfort_heat_pm = 1000;
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap()
        .fuel_heat_micro_per_degree_day = 1000;
    assert_eq!(
        fuel::comfort_target(&rules, place, &place.pops[0]).unwrap(),
        300
    );
    fuel::assign_comfort(&rules, place).unwrap();
    assert_eq!(place.pops[0].consumption.comfort_milli, 300);
    assert_eq!(
        fuel::fuel_holding(&rules, &place.pops[0].stock, 0).unwrap(),
        2000
    );
}

#[test]
fn comfort_burn_is_capped_and_excluded_from_survival_totals() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.dh_months = vec![2400; 12];
    let wood = good_at(&rules, "hardwood");
    let pop = &mut place.pops[0];
    pop.kind = "peasant".to_owned();
    pop.workers = 1;
    pop.dependents = 0;
    pop.stock.fill(0);
    // One load to open and one that stays whole: without a whole load of wood or turf there is no extra fire (CK-739).
    pop.stock[wood] = 2;
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 500;
    pop.consumption.fuel_need_month = 0;
    pop.consumption.fuel_burned_month = 0;
    pop.consumption.niceties_centi = 0;
    let initial = place.clone();
    let prices: Vec<_> = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    fuel::draw_and_burn_with_owners(&rules, place, 0, &prices, &mut ledger, &[], &mut [], 2400)
        .unwrap();
    let pop = &place.pops[0];
    assert_eq!(pop.consumption.fuel_need_month, 114);
    assert_eq!(pop.consumption.fuel_burned_month, 114);
    assert_eq!(pop.consumption.comfort_milli, 453);
    assert_eq!(pop.consumption.niceties_centi, 5);
    assert_eq!(pop.consumption.hearth_milli, 839);
    let mut partial = initial.clone();
    partial.pops[0].consumption.comfort_milli = 20;
    fuel::draw_and_burn_with_owners(
        &rules,
        &mut partial,
        0,
        &prices,
        &mut ledger,
        &[],
        &mut [],
        2400,
    )
    .unwrap();
    assert_eq!(partial.pops[0].consumption.comfort_milli, 0);
    assert_eq!(partial.pops[0].consumption.niceties_centi, 2);
    let mut warm = initial.clone();
    fuel::draw_and_burn_with_owners(&rules, &mut warm, 0, &prices, &mut ledger, &[], &mut [], 0)
        .unwrap();
    assert_eq!(warm.pops[0].consumption.niceties_centi, 0);
    assert_eq!(warm.pops[0].consumption.comfort_milli, 500);
    let mut short = initial;
    short.pops[0].stock[wood] = 0;
    short.pops[0].consumption.hearth_milli = 100;
    short.pops[0].consumption.comfort_milli = 80;
    fuel::draw_and_burn_with_owners(
        &rules,
        &mut short,
        0,
        &prices,
        &mut ledger,
        &[],
        &mut [],
        2400,
    )
    .unwrap();
    assert_eq!(short.pops[0].consumption.fuel_burned_month, 100);
    assert_eq!(short.pops[0].consumption.comfort_milli, 0);
}

#[test]
fn bog_opening_year_survives_to_july_without_additional_fuel() {
    use ck_sim::weather::{WeatherPlace, WeatherRules, julian_day};
    let weather =
        WeatherRules::parse(include_str!("../../../../../assets/game/weather.toml")).unwrap();
    let location = WeatherPlace {
        latitude_e4: 530_000,
        longitude_e4: -80_000,
        mean: 90,
        half_range: 50,
        nearness: 500,
        phase: 0,
    };
    let epoch = julian_day(1, 1, 1);
    let year_start = julian_day(768, 1, 1) - epoch;
    let year_end = julian_day(768, 12, 31) - epoch;
    let mut months = [0_u64; 12];
    for month in 1..=12_u8 {
        for day in 1..=days_in_month(768, month).unwrap() {
            let offset = julian_day(768, i64::from(month), i64::from(day)) - epoch;
            let daily = if offset == year_start {
                let previous = (12..24)
                    .map(|hour| (140 - location.hour(&weather, year_end, hour).unwrap()).max(0));
                let current = (0..12)
                    .map(|hour| (140 - location.hour(&weather, offset, hour).unwrap()).max(0));
                u64::try_from(previous.chain(current).sum::<i64>()).unwrap()
            } else {
                location.noon_degree_hours(&weather, offset, 140).unwrap()
            };
            months[usize::from(month - 1)] += daily;
        }
    }
    months.rotate_left(9);
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.buildings[0].method_levels = vec![0, 0, 0, 1];
    place.pops[0].kind = "peasant".to_owned();
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].consumption = PopConsumption::default();
    place.dh_months = months.to_vec();
    let pop = &place.pops[0];
    let target = fuel::fuel_year_target(&rules, place, pop).unwrap()
        + fuel::comfort_target(&rules, place, pop).unwrap();
    let peat = good_at(&rules, "peat");
    let per = rules.goods[peat].category_supplied("fuel", 1);
    place.pops[0].stock[peat] = u64::try_from(target.div_ceil(per)).unwrap();
    fuel::assign_comfort_with_locks(&rules, place, &contracts::PlaceEstateLocks::default())
        .unwrap();
    let prices: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    let start = julian_day(768, 10, 9) - epoch;
    let july_end = julian_day(769, 7, 31) - epoch;
    let end = julian_day(769, 10, 8) - epoch;
    for offset in start..=end {
        let dh = location.noon_degree_hours(&weather, offset, 140).unwrap();
        fuel::draw_and_burn_with_owners(&rules, place, 0, &prices, &mut ledger, &[], &mut [], dh)
            .unwrap();
        assert_eq!(
            place.pops[0].consumption.fuel_need_month,
            place.pops[0].consumption.fuel_burned_month
        );
        if offset == july_end {
            let pop = &place.pops[0];
            let holding =
                fuel::fuel_holding(&rules, &pop.stock, pop.consumption.hearth_milli).unwrap();
            assert!(holding > u128::from(pop.consumption.comfort_milli));
        }
    }
    let pop = &place.pops[0];
    let holding = fuel::fuel_holding(&rules, &pop.stock, pop.consumption.hearth_milli).unwrap();
    assert!(holding >= u128::from(pop.consumption.comfort_milli));
}

#[test]
fn partial_job_fuel_debit_spends_the_700_heat_comfort_balance() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let peat = good_at(&rules, "peat");
    let place = &mut state.places[0];
    let pop = &mut place.pops[0];
    pop.stock.fill(0);
    pop.stock[peat] = 1;
    pop.consumption.hearth_milli = 1000;
    pop.consumption.comfort_milli = 700;
    pay_from(&rules, place, 0, peat, 1).unwrap();
    let pop = &place.pops[0];
    assert_eq!(
        fuel::fuel_holding(&rules, &pop.stock, pop.consumption.hearth_milli).unwrap(),
        1000
    );
    assert_eq!(pop.consumption.comfort_milli, 0);
}

#[test]
fn job_fuel_debit_spends_comfort_first_and_remains_loadable() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let wood = good_at(&rules, "hardwood");
    let place = &mut state.places[0];
    let pop = &mut place.pops[0];
    pop.stock.fill(0);
    pop.stock[wood] = 1;
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 700;
    pay_from(&rules, place, 0, wood, 1).unwrap();
    assert_eq!(place.pops[0].stock[wood], 0);
    assert_eq!(place.pops[0].consumption.comfort_milli, 0);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut input = Reader::new(&bytes);
    let loaded = EconomyState::decode(&mut input).unwrap();
    input.finish().unwrap();
    validate_fuel_state(&rules, &loaded).unwrap();
}

#[test]
fn fuel_orders_choose_cheapest_per_unit_and_preserve_fractional_target() {
    let mut rules = shipped_rules();
    fixtures::without_brushwood_fuel(&mut rules);
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let hardwood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    let pop = &mut place.pops[0];
    pop.workers = 100;
    pop.dependents = 0;
    pop.stock[hardwood] = 300;
    pop.stock[peat] = 100;
    swap_tests::settle_the_rest(&rules, place, &["hardwood", "peat"]);
    swap_tests::spare(&rules, place, 0, "wool", 100_000);
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!(
        (orders.buy_units[hardwood], orders.buy_units[peat]),
        (0, 514)
    );
    place.prices_milli[peat] = 8000;
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!(
        (orders.buy_units[hardwood], orders.buy_units[peat]),
        (308, 0)
    );
}

#[test]
fn ck462_fuel_use_is_recorded_when_opened_not_when_hearth_burns() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    let wood = good_at(&rules, "hardwood");
    place.pops[0].workers = 15;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].stock[wood] = 1;
    place.pops[0].consumption.hearth_milli = 0;
    let culture = place.pops[0].culture.clone();
    let prices = rules
        .goods
        .iter()
        .map(|g| g.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    assert_eq!(
        ledger.culture_used.get(&(culture.clone(), wood)),
        Some(&1000)
    );
    assert!(place.pops[0].consumption.hearth_milli > 0);
    fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    assert_eq!(ledger.culture_used.get(&(culture, wood)), Some(&1000));
    assert_eq!(ledger.opened[wood], 1);
}

#[test]
fn ck462_fuel_opened_for_comfort_is_recorded_by_culture() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.dh_months = vec![2400; 12];
    let wood = good_at(&rules, "hardwood");
    let pop = &mut place.pops[0];
    pop.kind = "peasant".into();
    pop.workers = 1;
    pop.dependents = 0;
    pop.stock.fill(0);
    pop.stock[wood] = 1;
    pop.consumption.hearth_milli = 120;
    pop.consumption.comfort_milli = 500;
    let culture = pop.culture.clone();
    let prices = rules
        .goods
        .iter()
        .map(|g| g.base_price * 1000)
        .collect::<Vec<_>>();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    fuel::draw_and_burn_with_owners(&rules, place, 0, &prices, &mut ledger, &[], &mut [], 2400)
        .unwrap();
    assert_eq!(ledger.opened[wood], 1);
    assert_eq!(ledger.culture_used.get(&(culture, wood)), Some(&1000));
}

#[test]
fn fuel_burning_carries_balance_and_never_repays_missed_days() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let hardwood = good_at(&rules, "hardwood");
    let pop = &mut place.pops[0];
    pop.workers = 30;
    pop.dependents = 0;
    let prices = place.prices_milli.clone();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    for _ in 0..5 {
        fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    }
    place.pops[0].stock[hardwood] = 100;
    for _ in 0..31 {
        fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    }
    let consumption = &place.pops[0].consumption;
    assert_eq!(
        (
            consumption.fuel_need_month,
            consumption.fuel_burned_month,
            consumption.hearth_milli,
            ledger.opened[hardwood]
        ),
        (21_600, 18_600, 400, 19)
    );
}

#[test]
fn noon_burn_uses_the_price_before_the_price_step() {
    let mut rules = shipped_rules();
    fixtures::without_brushwood_fuel(&mut rules);
    flatten_pasture(&mut rules);
    let wool_index = good_at(&rules, "wool");
    rules.goods[wool_index].stacked_outside = true;
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.pops[0].employment.clear();
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock[wool_index] = 1000;
    place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    place.pops[0].consumption.ticking_carries = vec![0; rules.goods.len()];
    let wood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    place.pops[0].stock[wood] = 1;
    place.pops[0].stock[peat] = 1;
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.prices_milli[peat] = 6999;
    place.price_drift_carries = vec![0; rules.goods.len()];
    let orders = daily_market_orders(&rules, place).unwrap();
    assert_eq!(orders.buy_units[peat], 8);
    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let place = &state.places[0];
    assert_eq!(
        place.pops[0].cold_state.cover_pm,
        cold::coverage_pm(
            place.pops[0].consumption.fuel_need_month,
            place.pops[0].consumption.fuel_burned_month,
            1,
            rules.cold.hearth_capacity_milli_day,
        )
        .unwrap()
    );
    assert_eq!(place.prices_milli[peat], 7199);
    assert_eq!(place.pops[0].consumption.hearth_milli, 680);
    assert_eq!(
        (place.pops[0].stock[wood], place.pops[0].stock[peat]),
        (1, 0)
    );
    assert_eq!(ledger.daily_consumption.unwrap().opened[peat], 1);
}
