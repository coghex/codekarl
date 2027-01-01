//! Tests for inland diet.

use super::*;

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
        necessities_centi: 0,
        niceties_centi: 0,
        luxuries_centi: 0,
        base_price: 100,
        pop_limit_milli: 1000,
        ..tiny_rules().goods.remove(0)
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
        necessities_centi: 0,
        niceties_centi: 0,
        luxuries_centi: 0,
        base_price: 100,
        pop_limit_milli: 1000,
        ..tiny_rules().goods.remove(0)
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
