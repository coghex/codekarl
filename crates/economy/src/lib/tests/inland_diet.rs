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
fn two_places_that_differ_only_in_their_sea_cells_give_the_same_orders_and_basket() {
    let mut rules = tiny_rules();
    rules.goods.push(Good {
        unmilled_kcal: 0,
        spoil_ppm: 0,
        category: "grain".to_owned(),
        learn_pm: 50,
        kcal: 2400,
        protein_g: 0,
        vitamin_c_mg: 0,
        vitamin_a_ug: 0,
        iron_mg: 0,
        iodine_ug: 0,
        vitamin_d_ug: 0,
        calcium_mg: 0,

        id: "white_fish".to_owned(),
        tags: Vec::new(),
        supplies: BTreeMap::new(),
        unit: "pound".to_owned(),
        weight_g: 1,
        volume_ml: 1,
        stacked_outside: false,
        stack_spoil_ppm: None,
        clothing_person_days: 0,
        hunger_centi: 100,
        necessities_centi: 0,
        niceties_centi: 0,
        luxuries_centi: 0,
        base_price: 100,
        pop_limit_milli: 1000,
    });
    rules
        .diet_profiles
        .get_mut("peasant")
        .unwrap()
        .extend([("food".to_owned(), 700), ("white_fish".to_owned(), 300)]);
    let data = tiny_start_data();
    let location = |id: &str, sea| StartLocation {
        id: id.to_owned(),
        kind: "ringfort".to_owned(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".to_owned(), 2)]),
            fertility_pm: BTreeMap::from([("pasture".to_owned(), 2000)]),
            fertile_cells: 2,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea,
            ..Default::default()
        },
    };
    let (mut state, _) = starting_state(
        &rules,
        &data,
        &[location("inland", 0), location("coast", 1)],
        10,
    )
    .unwrap();
    for place in &mut state.places {
        place
            .buildings
            .iter_mut()
            .find(|building| building.kind == "farm")
            .unwrap()
            .stock[1] = 2000;
    }
    let (inland, coast) = (&state.places[0], &state.places[1]);
    assert_ne!(inland.pops[0].id, coast.pops[0].id);
    let mut coast_pops = coast.pops.clone();
    for (inland_pop, coast_pop) in inland.pops.iter().zip(&mut coast_pops) {
        coast_pop.id = inland_pop.id;
    }
    assert_eq!(inland.pops, coast_pops);
    assert_eq!(inland.buildings, coast.buildings);
    assert_eq!(inland.prices_milli, coast.prices_milli);
    let orders = daily_market_orders(&rules, inland).unwrap();
    assert_eq!(orders, daily_market_orders(&rules, coast).unwrap());
    let farm = inland
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .expect("both places start the farm");
    assert_eq!(
        inland.buildings[farm].stock[1], 2000,
        "with fish in its store"
    );
    // The home counts on part of its farm's fish, so it wants none, and the farm offers the rest.
    let mut bare = inland.clone();
    bare.buildings[farm].stock[1] = 0;
    let counted: u128 = (0..bare.pops.len())
        .map(|pop| live_food_targets(&rules, &bare, pop).unwrap()[1])
        .sum();
    assert!((1..2000).contains(&counted), "{counted}");
    assert_eq!(
        (orders.buy_units[1], orders.sell_units[1]),
        (0, 2000 - counted)
    );
    assert_eq!(
        rent_basket_milli(&rules, inland, "peasant", 30),
        rent_basket_milli(&rules, coast, "peasant", 30)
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

fn fish_without_nutrients() -> Good {
    Good {
        unmilled_kcal: 0,
        spoil_ppm: 0,
        category: "grain".to_owned(),
        learn_pm: 50,
        kcal: 2400,
        protein_g: 0,
        vitamin_c_mg: 0,
        vitamin_a_ug: 0,
        iron_mg: 0,
        iodine_ug: 0,
        vitamin_d_ug: 0,
        calcium_mg: 0,
        id: "white_fish".to_owned(),
        tags: Vec::new(),
        supplies: BTreeMap::new(),
        unit: "pound".to_owned(),
        weight_g: 1,
        volume_ml: 1,
        stacked_outside: false,
        stack_spoil_ppm: None,
        clothing_person_days: 0,
        hunger_centi: 100,
        necessities_centi: 0,
        niceties_centi: 0,
        luxuries_centi: 0,
        base_price: 100,
        pop_limit_milli: 1000,
    }
}

#[test]
fn fish_demand_opens_no_sea_level_at_a_place_with_no_sea_cell() {
    let mut rules = tiny_rules();
    rules.goods.push(fish_without_nutrients());
    rules
        .diet_profiles
        .get_mut("peasant")
        .unwrap()
        .extend([("food".to_owned(), 700), ("white_fish".to_owned(), 300)]);
    rules.buildings[0].methods.push(Method {
        grows: false,
        jobs: Vec::new(),
        made_by: BTreeMap::new(),
        producer: None,
        herding: None,
        herding_terrain: Vec::new(),
        herding_land_size: None,
        recipes: Vec::new(),
        input_quality_pm: BTreeMap::new(),
        gear_annual_milli: BTreeMap::new(),
        dug_by_the_day: None,
        fuel_after_homes: false,
        worker_tools_milli: 100,
        made_to_order: None,
        containers_per_output: BTreeMap::new(),
        id: "coastal".to_owned(),
        size_units: 5,
        resource: "sea".to_owned(),
        cells_per_level: None,
        annual_output: BTreeMap::from([("white_fish".to_owned(), 1000)]),
        suitability: "sea".to_owned(),
        score_share_pm: BTreeMap::from([("white_fish".to_owned(), 1000)]),
        serves: "food".to_owned(),
        byproducts: BTreeMap::new(),
        weight_byproducts: Vec::new(),
        apart: None,
    });
    let mut data = tiny_start_data();
    data.defaults
        .get_mut("ringfort")
        .unwrap()
        .get_mut("1")
        .unwrap()
        .farm_levels = 3;
    let (mut state, _) = starting_state(
        &rules,
        &data,
        &[StartLocation {
            id: "inland".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 2)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 2000)]),
                fertile_cells: 2,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        }],
        10,
    )
    .unwrap();
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.method_levels[1], 0, "no sea cell, no sea level");
    let pop = &mut state.places[0].pops[0];
    let target = pop_target_units(&rules, &pop.kind, pop.workers + pop.dependents, 0).unwrap();
    pop.stock[0] = u64::try_from(target + 10_000).unwrap();
    assert!(
        daily_market_orders(&rules, &state.places[0])
            .unwrap()
            .buy_units[1]
            > 0,
        "the peasants still want the fish they cannot catch"
    );
}
