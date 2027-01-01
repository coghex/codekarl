//! Tests for daily food.

use super::*;

#[test]
fn diet_profiles_scale_to_a_thousand_in_good_order_with_fish_kept() {
    let mut rules = tiny_rules();
    rules.goods.extend([
        Good {
            unmilled_kcal: 0,
            spoil_ppm: 0,
            category: "grain".to_owned(),
            learn_pm: 50,
            kcal: 0,
            protein_g: 0,
            vitamin_c_mg: 0,
            vitamin_a_ug: 0,
            iron_mg: 0,
            iodine_ug: 0,
            vitamin_d_ug: 0,
            calcium_mg: 0,

            id: "grain_2".to_owned(),
            tags: Vec::new(),
            supplies: BTreeMap::new(),
            unit: "unit".to_owned(),
            weight_g: 1,
            volume_ml: 1,
            stacked_outside: false,
            stack_spoil_ppm: None,
            clothing_person_days: 0,
            hunger_centi: 100,
            necessities_centi: 100,
            niceties_centi: 0,
            luxuries_centi: 0,
            base_price: 100,
            pop_limit_milli: 1000,
        },
        Good {
            unmilled_kcal: 0,
            spoil_ppm: 0,
            category: "grain".to_owned(),
            learn_pm: 50,
            kcal: 0,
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
            unit: "unit".to_owned(),
            weight_g: 1,
            volume_ml: 1,
            stacked_outside: false,
            stack_spoil_ppm: None,
            clothing_person_days: 0,
            hunger_centi: 100,
            necessities_centi: 100,
            niceties_centi: 0,
            luxuries_centi: 0,
            base_price: 100,
            pop_limit_milli: 1000,
        },
    ]);
    rules.diet_profiles.get_mut("peasant").unwrap().extend([
        ("food".to_owned(), 1),
        ("grain_2".to_owned(), 1),
        ("white_fish".to_owned(), 1),
    ]);
    let profile =
        normalized_diet_shares(&rules, rules.diet_profiles.get("peasant").unwrap()).unwrap();
    assert_eq!(profile, [334, 333, 333]);
}

#[test]
fn shipped_monk_meat_profile_uses_the_meat_class() {
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let monk = &rules.diet_profiles["clergy"];
    // CK-518 r27 §4.4 combines the three entries in the meat class.
    assert_eq!(monk["meat"], 50);
    assert!(
        ["beef", "pork", "mutton"]
            .iter()
            .all(|id| !monk.contains_key(*id))
    );
}

#[test]
fn projected_buy_units_pins_a_literal_diet_profile_projection() {
    let rules = tiny_rules();
    let pop = PopState {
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
        workers: 12,
        dependents: 8,
        employment: Vec::new(),
        stock: vec![0],
        consumption: PopConsumption::default(),
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
    assert_eq!(
        projected_buy_units(&rules, std::slice::from_ref(&pop), "food"),
        Ok(7300)
    );
}

/// CK-538 review 1: the direct-food orders share the target by the largest remainder and keep the one-ceiling rule.
#[test]
fn direct_food_targets_conserve_the_kcal_and_round_the_keep_days_allowance_up_once() {
    let mut rules = fixtures::rules();
    let oats = fixtures::good(&rules, "oats");
    let barley = fixtures::good(&rules, "barley");
    for good in [oats, barley] {
        rules.goods[good].kcal = 1;
        rules.goods[good].spoil_ppm = 0;
    }
    let none = vec![0_u128; rules.goods.len()];
    let mut shares = vec![0_u64; rules.goods.len()];
    shares[oats] = 500;
    shares[barley] = 500;
    // An odd target of 55,981 kcal over two equal shares is 27,991 plus 27,990, the earlier good first.
    let units = direct_food_targets(&rules, &shares, 55_981, &none, 0).unwrap();
    assert_eq!((units[oats], units[barley]), (27_991, 27_990));
    assert_eq!(units.iter().sum::<u128>(), 55_981);
    // A burn of 933 kcal a day at one per mille for one keep day allows 0.933 kcal: a unit of 1,000 kcal is eligible
    // for the one-unit ceiling, so the allowance is one unit and not nothing.
    rules.goods[oats].kcal = 1000;
    rules.goods[oats].spoil_ppm = 500_000;
    assert_eq!(spoilage::keep_days(500_000), Some(Some(1)));
    let mut one = vec![0_u64; rules.goods.len()];
    one[oats] = 1;
    let units = direct_food_targets(&rules, &one, 2000, &none, 933).unwrap();
    assert_eq!(units[oats], 1);
    // With nothing allowed (no daily burn) it is nothing.
    assert_eq!(
        direct_food_targets(&rules, &one, 2000, &none, 0).unwrap()[oats],
        0
    );
}

#[test]
fn food_orders_follow_expected_receipts_and_use_kcal_shares() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let oats = fixtures::good(&rules, "oats");
    let before = live_food_target_units(&rules, &place, 0, oats).unwrap();
    assert!(before > 3);
    place.pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    place.pops[0].consumption.pantry_kcal[oats] = 3 * rules.goods[oats].kcal;
    assert_eq!(
        live_food_target_units(&rules, &place, 0, oats).unwrap(),
        before - 3
    );
    place.pops[0].consumption.pantry_kcal[oats] = 0;
    let burn = food_energy::household_burn(&rules, &place, 0)
        .unwrap()
        .total;
    let year = burn * 365;
    place.pops[0].consumption.food_history = food_energy::FoodHistory::seeded(year);
    let after = live_food_target_units(&rules, &place, 0, oats).unwrap();
    assert!(after < before);
    assert!(after > 0, "the sixty-day floor still applies");
}

#[test]
fn daily_consumption_feeds_from_kcal_and_records_realised_meal() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    let food = fixtures::good(&rules, "oats");
    place.pops[0].stock[food] = 10_000;
    let prior_weight = place.pops[0].cell_weights.clone();
    let mut state = fixtures::world(vec![place]);
    let household = food_energy::household_burn(&rules, &state.places[0], 0).unwrap();
    let (intake, ledger) = run_daily_consumption_with_ledger(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    let pop = &state.places[0].pops[0];
    // CK-538 review 1: each group's intake in the ledger is rounded once from its own exact value.
    assert_eq!(
        ledger.cell_energy[&(state.places[0].id.clone(), 0)],
        food_energy::cell_energies(&household, pop.consumption.last_food_eaten).unwrap()
    );
    assert!(pop.consumption.last_food_burn > 0);
    assert!(pop.consumption.last_food_eaten > 0);
    assert!(pop.consumption.sustainability.is_some());
    assert_eq!(intake[0][0], pop.consumption.food_part_pm);
    assert_ne!(pop.cell_weights, prior_weight);
}

#[test]
fn daily_eating_opens_only_whole_goods_and_drifts_needs() {
    let rules = tiny_rules();
    let goods = rules.goods.len();
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![PlaceState {
            month_food_reference: None,
            market: good_market::Market::default(),
            month_opening_prices_milli: Vec::new(),
            supply_cache: supply::Cache::default(),
            supply_year: 768,
            now: ck_sim::GameTime::from_hours(24),
            id: "test".to_owned(),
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
                workers: 10,
                dependents: 0,
                employment: Vec::new(),
                stock: vec![6],
                consumption: PopConsumption {
                    pantry_hunger_centi: vec![0; goods],
                    ticking_carries: vec![0; goods],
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
            prices_milli: vec![100_000],
            prepared_m2: 0,
            development_pm: 0,
            price_drift_carries: Vec::new(),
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
        }],
        trade: TradeCounters::default(),
    };
    state.places[0].pops[0].cells.men.adults = 10;
    let intake = run_daily_consumption(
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
    assert_eq!(pop.stock, [2]);
    // The half meal is a whole number of kcal, eaten, and the per-mille ratio is rounded down from it.
    assert_eq!(intake, [vec![500]]);
    assert_eq!(pop.consumption.necessities_centi, 0);
    assert_eq!(pop.consumption.necessities_pm, 24);
}

#[test]
fn two_good_food_split_tracks_oats_and_barley_kcal_proportionally() {
    let (mut rules, mut state) = daily_accounting_fixture();
    let food = rules.goods.iter().position(|g| g.id == "food").unwrap();
    rules.goods[food].kcal = 1800;
    let mut barley = rules.goods[food].clone();
    barley.id = "barley".to_owned();
    barley.kcal = 2800;
    rules.goods.push(barley);
    let pop = &mut state.places[0].pops[0];
    pop.stock = vec![0; rules.goods.len()];
    pop.stock[food] = 1;
    let barley = rules.goods.len() - 1;
    pop.stock[barley] = 1;
    pop.consumption.pantry_kcal = vec![0; rules.goods.len()];
    let eaten = food_energy::eat_kcal(&rules, pop, 2300).unwrap();
    assert_eq!(eaten[food], 900);
    assert_eq!(eaten[barley], 1400);
    assert_eq!(pop.consumption.pantry_kcal[food], 900);
    assert_eq!(pop.consumption.pantry_kcal[barley], 1400);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the complete empty-population fixture is explicit"
)]
fn zero_population_skips_food_and_ticking_divisions() {
    let mut rules = tiny_rules();
    rules.goods.push(Good {
        unmilled_kcal: 0,
        spoil_ppm: 0,
        category: "grain".to_owned(),
        learn_pm: 50,
        kcal: 0,
        protein_g: 0,
        vitamin_c_mg: 0,
        vitamin_a_ug: 0,
        iron_mg: 0,
        iodine_ug: 0,
        vitamin_d_ug: 0,
        calcium_mg: 0,
        id: "herbs".to_owned(),
        tags: Vec::new(),
        supplies: BTreeMap::new(),
        unit: "pound".to_owned(),
        weight_g: 1,
        volume_ml: 1,
        stacked_outside: false,
        stack_spoil_ppm: None,
        clothing_person_days: 0,
        hunger_centi: 0,
        necessities_centi: 0,
        niceties_centi: 10,
        luxuries_centi: 0,
        base_price: 1,
        pop_limit_milli: 1000,
    });
    let goods = rules.goods.len();
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![PlaceState {
            month_food_reference: None,
            market: good_market::Market::default(),
            month_opening_prices_milli: Vec::new(),
            supply_cache: supply::Cache::default(),
            supply_year: 768,
            now: ck_sim::GameTime::from_hours(24),
            id: "test".to_owned(),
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
                workers: 0,
                dependents: 0,
                employment: Vec::new(),
                stock: vec![0, 1],
                consumption: PopConsumption {
                    pantry_hunger_centi: vec![0; goods],
                    ticking_carries: vec![0; goods],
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
            prices_milli: vec![1000; goods],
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
        }],
        trade: TradeCounters::default(),
    };
    run_daily_consumption(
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
    assert_eq!(pop.stock[1], 0);
    assert_eq!(pop.consumption.niceties_pm, 0);
    assert_eq!(pop.consumption.food_part_pm, 1000);
    assert!(pop.consumption.sustainability.is_none());
}

#[test]
fn kcal_food_does_not_require_legacy_necessities_value() {
    let mut rules = tiny_rules();
    for good in &mut rules.goods {
        good.necessities_centi = 0;
    }
    assert!(rules.validate("fixture").is_ok());
}
