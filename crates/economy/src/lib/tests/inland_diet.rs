//! Tests for inland diet.

use super::*;

fn inland_place(
    rules: &Rules,
    pops: Vec<PopState>,
    mut buildings: Vec<BuildingState>,
) -> PlaceState {
    let goods = rules.goods.len();
    for building in &mut buildings {
        if let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind)
            && !definition.methods.is_empty()
            && building.method_levels.len() != definition.methods.len()
        {
            building.method_levels = vec![0; definition.methods.len()];
            building.method_levels[0] = building.levels;
        }
    }
    PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "inland".to_owned(),
        pops,
        buildings,
        prices_milli: rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect(),
        prepared_m2: 0,
        development_pm: 0,
        price_drift_carries: vec![0; goods],
        dh_months: vec![0; 12],
        dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
        dh_month_now: 0,
        dh_days_now: 0,
        waters: PlaceWaters::default(),
        last_market_orders: None,
        counters: CounterBuckets::default(),
        trade: PlaceTrade::default(),
        security: security::PlaceRecord::default(),
        dug_ground: Vec::new(),
        opening_food: Vec::new(),
        food_day: food_plan::FoodDay::default(),
        salted_meat_orders: 0,
    }
}

#[test]
fn a_place_with_no_sea_posts_fish_buy_orders_and_no_fish_sell_order() {
    let rules = direct_diet_fixture();
    let fish = good_at(&rules, "white_fish");
    // CK-518 r27 §5.1 caps fresh-fish buying to its keep days.
    for (kind, wanted) in [
        ("peasant", 26),
        ("labourer", 26),
        ("clergy", 84),
        ("noble", 42),
    ] {
        let place = inland_place(
            &rules,
            vec![inland_pop(&rules, kind, 100, &[("wool", 1_000_000)])],
            Vec::new(),
        );
        let orders = daily_market_orders(&rules, &place).unwrap();
        assert_eq!(orders.buy_units[fish], wanted, "{kind} fish buy order");
        assert_eq!(orders.sell_units[fish], 0, "{kind} fish sell order");
    }
}

#[test]
fn inland_pops_keep_the_profile_share_of_every_other_food() {
    let rules = direct_diet_fixture();
    let oats = good_at(&rules, "oats");
    assert_eq!(
        normalized_diet_shares(&rules, &rules.diet_profiles["peasant"]).unwrap()[oats],
        400
    );
    assert_eq!(
        normalized_diet_shares(&rules, &rules.diet_profiles["clergy"]).unwrap()[oats],
        350
    );
    // 100 peasants at 2,400 kcal for 240 days, 40% oats, rounded up to units.
    assert_eq!(
        food_target_units(&rules, "peasant", 100, oats, 240),
        Ok(568)
    );
}

#[test]
fn a_farm_keeps_its_owners_fresh_fish_and_the_rent_basket_holds_fish_with_no_sea() {
    let rules = direct_diet_fixture();
    let fish = good_at(&rules, "white_fish");
    let mut building = reserve_test_building(1, 0);
    building.stock = vec![0; rules.goods.len()];
    building.stock[fish] = 1000;
    let place = inland_place(
        &rules,
        vec![inland_pop(&rules, "peasant", 100, &[])],
        vec![building],
    );
    // Fresh fish counts for the few days it keeps, so the farm holds that much of it for the home and offers the rest (CK-810).
    let mut empty = place.clone();
    empty.buildings[0].stock[fish] = 0;
    let counted = live_food_targets(&rules, &empty, 0).unwrap()[fish];
    assert_eq!(counted, 26);
    assert_eq!(
        daily_market_orders(&rules, &place).unwrap().sell_units[fish],
        1000 - counted
    );
    // At 370 kcal/lb and price 8, the 30-day basket uses six lb of fish.
    assert_eq!(
        rent_basket_milli(&rules, &place, "peasant", 30),
        Ok(798_000)
    );
    let mut without_fish = place.clone();
    without_fish.prices_milli[fish] = 0;
    assert_eq!(
        rent_basket_milli(&rules, &without_fish, "peasant", 30),
        Ok(798_000 - 6 * 8_000)
    );
}

#[test]
fn fish_wanted_and_never_offered_climbs_to_one_and_a_half_times_base_and_stays() {
    let mut rules = direct_diet_fixture();
    let fish = good_at(&rules, "white_fish");
    // This price-drift witness needs a stable deficit and its original
    // fixture base price; fresh-fish spoilage is tested separately.
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].base_price = 30;
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![inland_place(
            &rules,
            vec![inland_pop(&rules, "peasant", 100, &[("wool", 1_000_000)])],
            Vec::new(),
        )],
        trade: TradeCounters::default(),
    };
    assert_eq!(state.places[0].prices_milli[fish], 30_000);
    update_daily_prices(&rules, &mut state).unwrap();
    assert_eq!(state.places[0].prices_milli[fish], 31_500);
    let mut reached = None;
    for day in 2..=120 {
        update_daily_prices(&rules, &mut state).unwrap();
        let price = state.places[0].prices_milli[fish];
        assert!(price <= 45_000, "day {day}: price {price} passed the cap");
        if price == 45_000 && reached.is_none() {
            reached = Some(day);
        }
        if reached.is_some() {
            assert_eq!(price, 45_000, "day {day}: the price left the cap");
        }
    }
    assert_eq!(reached, Some(97));
}

#[test]
fn eating_does_not_depend_on_the_fish_share() {
    let rules = direct_diet_fixture();
    let oats = good_at(&rules, "oats");
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![inland_place(
            &rules,
            vec![inland_pop(&rules, "peasant", 100, &[("oats", 1000)])],
            Vec::new(),
        )],
        trade: TradeCounters::default(),
    };
    prepare_test_people(&mut state.places[0]);
    let mut other_rules = rules.clone();
    let profile = other_rules.diet_profiles.get_mut("peasant").unwrap();
    let fish_share = profile.insert("white_fish".into(), 1).unwrap();
    *profile.get_mut("oats").unwrap() += fish_share - 1;
    let mut other = state.clone();
    let date = Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    let intake = run_daily_consumption(&rules, &mut state, date).unwrap();
    let other_intake = run_daily_consumption(&other_rules, &mut other, date).unwrap();
    assert!(state.places[0].pops[0].stock[oats] < 1000);
    assert_eq!(
        state.places[0].pops[0].stock[oats],
        other.places[0].pops[0].stock[oats]
    );
    assert_eq!(intake, other_intake);
    assert_eq!(
        state.places[0].pops[0].consumption.food_part_pm,
        other.places[0].pops[0].consumption.food_part_pm
    );
}

#[test]
fn the_start_up_projection_sees_the_whole_diet_at_a_place_with_no_sea() {
    let rules = direct_diet_fixture();
    let pop = inland_pop(&rules, "peasant", 100, &[]);
    assert_eq!(
        projected_buy_units(&rules, std::slice::from_ref(&pop), "oats"),
        Ok(863)
    );
    assert_eq!(
        projected_buy_units(&rules, std::slice::from_ref(&pop), "white_fish"),
        // CK-518 r27 §4.1 changes fish from 1,320 to 370 kcal/lb.
        Ok(7102)
    );
}
