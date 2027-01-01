//! Tests for daily ledger.

use super::*;

#[test]
fn noon_sheds_stock_after_a_person_is_already_gone() {
    let (rules, mut state) = daily_accounting_fixture();
    let hides = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    let place = &mut state.places[0];
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.employment.clear();
        pop.stock.fill(0);
        pop.stock[hides] = 1;
    }
    // The first pop had two people's allowance before one left.
    place.pops[0].stock[hides] = 2;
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
    assert_eq!(state.places[0].pops[0].stock[hides], 1);
    assert_eq!(state.places[0].pops[1].stock[hides], 1);
    assert_eq!(ledger.daily_consumption.unwrap().lost[hides], 1);
    assert_eq!(state.places[0].pops[0].counters.current.losses, 1);
}

#[test]
fn noon_shedding_gives_the_earlier_pop_the_last_building_room() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let hides = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    rules.goods[hides].pop_limit_milli = 450_000;
    let place = &mut state.places[0];
    place.buildings.remove(0);
    let building = &mut place.buildings[0];
    building.herds.fill(0);
    building.stock[hides] = 59;
    building.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::new(),

        workers: 1,
        labour: BTreeMap::new(),
    };
    building.employment[1] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::new(),

        workers: 0,
        labour: BTreeMap::new(),
    };
    for pop in &mut place.pops {
        pop.employment = vec![Employment::default()];
        pop.stock.fill(0);
        pop.stock[hides] = 451;
    }
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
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
    assert_eq!(place.buildings[0].stock[hides], 60);
    assert_eq!(place.pops[0].counters.current.losses, 0);
    assert_eq!(place.pops[1].counters.current.losses, 1);
    assert_eq!(ledger.daily_consumption.unwrap().lost[hides], 1);
}

#[test]
fn noon_sheds_per_good_limits_before_cheapest_volume() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let cheap = rules.goods.iter().position(|g| g.id == "hides").unwrap();
    let dear = rules.goods.iter().position(|g| g.id == "beeswax").unwrap();
    rules.goods[cheap].volume_ml = 720_000;
    rules.goods[cheap].pop_limit_milli = 2_000;
    rules.goods[dear].volume_ml = 720_000;
    rules.goods[dear].pop_limit_milli = 1_000;
    rules.goods[dear].base_price = 10;
    rules
        .ticking_rates_million
        .get_mut("beeswax")
        .unwrap()
        .insert("peasant".to_owned(), 0);
    let place = &mut state.places[0];
    place.buildings.clear();
    place.pops.truncate(1);
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].stock[cheap] = 1;
    place.pops[0].stock[dear] = 2;
    place.prices_milli[cheap] = 1_000;
    place.prices_milli[dear] = 10_000;
    let mut per_good_rules = rules.clone();
    per_good_rules.goods[cheap].volume_ml = 360_000;
    per_good_rules.goods[dear].volume_ml = 360_000;
    let mut per_good_state = state.clone();
    let mut outside_rules = rules.clone();
    outside_rules.goods[cheap].stacked_outside = true;
    outside_rules.goods[cheap].pop_limit_milli = 1_000;
    outside_rules.goods[dear].pop_limit_milli = 2_000;
    let mut outside_state = state.clone();
    outside_state.places[0].pops[0].stock[cheap] = 2;
    let outside = run_daily_economy(
        &outside_rules,
        &mut outside_state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(outside_state.places[0].pops[0].stock[cheap], 1);
    assert_eq!(outside_state.places[0].pops[0].stock[dear], 1);
    let outside_lost = outside.daily_consumption.unwrap().lost;
    assert_eq!((outside_lost[cheap], outside_lost[dear]), (1, 1));
    let first = run_daily_economy(
        &per_good_rules,
        &mut per_good_state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(per_good_state.places[0].pops[0].stock[cheap], 1);
    assert_eq!(per_good_state.places[0].pops[0].stock[dear], 1);
    assert_eq!(first.daily_consumption.unwrap().lost[dear], 1);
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
    let pop = &state.places[0].pops[0];
    assert_eq!((pop.stock[cheap], pop.stock[dear]), (0, 1));
    let lost = ledger.daily_consumption.unwrap().lost;
    assert_eq!((lost[cheap], lost[dear]), (1, 1));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One full-day accounting witness reconciles all the segments"
)]
fn daily_ledger_conserves_drawing_butchering_opening_ticking_and_benefits() {
    let (mut rules, mut state) = daily_accounting_fixture();
    // This controlled accounting fixture fixes both kcal and output; shipped
    // pork output changed under CK-518 r27 §4.6.
    rules
        .herd_species
        .iter_mut()
        .find(|s| s.animal == "pigs")
        .unwrap()
        .yields
        .iter_mut()
        .find(|y| y.good == "pork")
        .unwrap()
        .units = 88;
    for good in &mut rules.goods {
        if matches!(good.id.as_str(), "food" | "beef" | "pork" | "mutton") {
            good.kcal = 1_000;
            good.necessities_centi = 0;
        }
    }
    for pop in &mut state.places[0].pops {
        pop.cells.men.adults = 1;
    }
    rules.buildings[0].methods[0].jobs[0].places = 1;
    let system_ledger = run_daily_economy(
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
    let noon = system_ledger.daily_consumption.unwrap();
    let ledger = system_ledger.supper_consumption.unwrap();
    assert_eq!(noon.kcal_eaten, 0);
    assert!(ledger.kcal_eaten > 0, "the live meal records its calories");
    assert_eq!(
        ledger.butchered[rules.goods.iter().position(|g| g.id == "pork").unwrap()],
        88
    );
    assert_eq!(
        ledger.lost[rules.goods.iter().position(|g| g.id == "pork").unwrap()],
        86
    );
    assert_eq!(state.places[0].counters.current.losses, 86);
    assert_eq!(state.places[0].pops[1].counters.current.losses, 86);
    let pork = rules
        .goods
        .iter()
        .position(|good| good.id == "pork")
        .unwrap();
    let herbs = rules
        .goods
        .iter()
        .position(|good| good.id == "herbs")
        .unwrap();
    let counters = &state.places[0].counters.current;
    assert_eq!(counters.produced[pork], 88, "slaughter output is produced");
    assert_eq!(
        counters.used_by_pops[herbs], 1,
        "zero-hunger ticking is use"
    );
    assert_eq!(
        counters.lost[pork], 86,
        "overflow loss is attributed by good"
    );
    assert_eq!(counters.lost.iter().sum::<u64>(), counters.losses);
    for good in 0..rules.goods.len() {
        assert_eq!(
            counters.used_by_pops[good],
            noon.opened[good] + noon.ticked[good] + ledger.opened[good] + ledger.ticked[good],
            "{} counts both opened and ticked units",
            rules.goods[good].id
        );
    }
    for index in 0..rules.goods.len() {
        assert_eq!(
            ledger.stock_before[index] + ledger.butchered[index] + ledger.made[index],
            ledger.stock_after[index]
                + ledger.opened[index]
                + ledger.ticked[index]
                + ledger.lost[index],
            "{} balances in whole units",
            rules.goods[index].id
        );
    }
    assert_eq!(ledger.herds_before, [0, 1, 0]);
    assert_eq!(ledger.herd_slaughter, [0, 1, 0]);
    assert_eq!(ledger.herds_after, [0, 0, 0]);
    for species in 0..3 {
        assert_eq!(
            ledger.herds_before[species],
            ledger.herds_after[species] + ledger.herd_slaughter[species]
        );
    }
    for tier in 0..3 {
        let remaining = state.places[0]
            .pops
            .iter()
            .map(|pop| match tier {
                0 => pop.consumption.necessities_centi,
                1 => pop.consumption.niceties_centi + pop.consumption.food_niceties_centi,
                _ => pop.consumption.luxuries_centi,
            })
            .map(u128::from)
            .sum::<u128>();
        assert_eq!(
            noon.opened_benefits_centi[tier]
                + noon.ticked_benefits_centi[tier]
                + ledger.opened_benefits_centi[tier]
                + ledger.ticked_benefits_centi[tier],
            remaining + noon.benefits_taken_centi[tier] + ledger.benefits_taken_centi[tier],
            "tier {tier} credits equal opened and ticked values"
        );
    }
}

#[test]
fn conservation_ledger_balances_goods_and_herds_after_monthly_systems() {
    let mut rules = tiny_rules();
    rules.goods[0].pop_limit_milli = 1_000_000_000;
    rules.seasons.insert(
        "food".to_owned(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    rules.seasons.insert(
        "herd_births".to_owned(),
        vec![1000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    );
    install_fixture_herds(&mut rules);
    let (mut state, _) = starting_state(
        &rules,
        &tiny_start_data(),
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: LandCounts {
                land_cells: BTreeMap::from([("pasture".to_owned(), 4)]),
                fertility_pm: BTreeMap::from([("pasture".to_owned(), 4000)]),
                fertile_cells: 4,
                fertile_cells_by_terrain: BTreeMap::new(),
                sea: 0,
                ..Default::default()
            },
        }],
        10,
    )
    .unwrap();
    place_hour::prepare_counters(
        &mut state,
        Date {
            year: 767,
            month: 12,
            day: 31,
            hour: 12,
        },
    );
    state.places[0].counters.current.births = 7;
    state.places[0].pops[0].counters.current.losses = 3;
    let date = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    let ledger = run_closing_payday(&rules, &mut state, date).unwrap();
    let place = &ledger.places[0];
    assert_eq!(state.places[0].counters.last.births, 7);
    assert_eq!(
        state.places[0].counters.current,
        MonthlyCounters {
            losses: place.lost.iter().sum(),
            produced: place.produced.clone(),
            lost: place.lost.clone(),
            ..MonthlyCounters::for_goods(rules.goods.len())
        }
    );
    assert!(state.places[0].counters.closed);
    assert_eq!(state.places[0].pops[0].counters.last.losses, 3);
    for good in 0..rules.goods.len() {
        assert_eq!(
            place.stock_before[good] + place.produced[good],
            place.stock_after[good] + place.unpaid_wages[good] + place.lost[good],
            "good {} must balance",
            rules.goods[good].id
        );
    }
    for species in 0..3 {
        assert_eq!(
            place.herds_before[species] + place.herd_births[species],
            place.herds_after[species] + place.herd_deaths[species] + place.herd_slaughter[species],
            "herd index {species} must balance"
        );
    }
}

#[test]
fn place_counter_rollover_values_goods_at_the_updated_local_price() {
    let mut counters = CounterBuckets::for_place(1);
    counters.current.produced[0] = 12;
    counters.current.used_by_pops[0] = 2;
    counters.current.lost[0] = 3;

    roll_counter_month(&mut counters, Some(&[96_500])).unwrap();

    assert!(counters.closed);
    assert_eq!(counters.last.produced, [12]);
    assert_eq!(counters.last.produced_value_milli, [1_158_000]);
    assert_eq!(counters.last.used_by_pops, [2]);
    assert_eq!(counters.last.used_by_pops_value_milli, [193_000]);
    assert_eq!(counters.last.lost, [3]);
    assert_eq!(counters.current, MonthlyCounters::for_goods(1));
}

#[test]
fn first_of_month_rollover_uses_the_price_updated_by_that_days_market() {
    let rules = tiny_rules();
    let mut place = PlaceState {
        month_food_reference: None,
        market: good_market::Market::default(),
        month_opening_prices_milli: Vec::new(),
        supply_cache: supply::Cache::default(),
        supply_year: 768,
        now: ck_sim::GameTime::from_hours(24),
        id: "fixture".to_owned(),
        pops: vec![PopState {
            delivery_plan: births::DeliveryPlan::default(),
            leave_carry: 0,
            ageing: population::Ageing::default(),
            employment_allocations: Default::default(),
            condition_states: None,
            cell_weights: weight::CellWeights::default(),
            cold_state: cold::ColdState::default(),
            clothing_state: clothing::ClothingState::default(),
            disease_state: disease::DiseaseStates::default(),
            death_plans: deaths::DeathPlans::default(),
            demography: deaths::DemographyCounters::default(),
            cells: population::Population::default(),
            id: 0,
            kind: "peasant".to_owned(),
            culture: "connachta".to_owned(),
            religion: "christianity".to_owned(),
            literacy_pm: 0,
            workers: 1,
            dependents: 0,
            employment: Vec::new(),
            stock: vec![241],
            consumption: PopConsumption {
                pantry_hunger_centi: vec![0],
                ticking_carries: vec![0],
                ..PopConsumption::default()
            },
            counters: CounterBuckets::default(),
            short_on_rent: false,
            housed_last: false,
            genetics: PopGenetics::default(),
            pending_births: 0,
            pending_deaths: 0,
        }],
        buildings: Vec::new(),
        prices_milli: vec![100_001],
        prepared_m2: 0,
        development_pm: 0,
        price_drift_carries: vec![0],
        dh_months: vec![0; 12],
        dh_month_days: vec![31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
        dh_month_now: 0,
        dh_days_now: 0,
        waters: PlaceWaters::default(),
        last_market_orders: None,
        counters: CounterBuckets::for_place(1),
        trade: PlaceTrade::default(),
        security: security::PlaceRecord::default(),
        dug_ground: Vec::new(),
        opening_food: Vec::new(),
        food_day: food_plan::FoodDay::default(),
        salted_meat_orders: 0,
    };
    place.counters.current.produced[0] = 12;
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place],
        trade: TradeCounters::default(),
    };

    run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 0,
        },
    )
    .unwrap();

    let place = &state.places[0];
    assert_eq!(place.prices_milli, [95_001], "the market moves price first");
    assert_eq!(place.counters.last.produced, [12]);
    assert_eq!(place.counters.last.produced_value_milli, [1_140_012]);
}
