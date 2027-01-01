//! Tests for satisfaction.

use super::*;

#[test]
fn intake_curve_and_joint_apportionment_cover_boundaries_without_overdraw() {
    let curve = [[30, 500], [120, 800], [240, 1000]];
    assert_eq!(curve_value(&curve, 240).unwrap(), 1000);
    assert_eq!(curve_value(&curve, 120).unwrap(), 800);
    assert_eq!(curve_value(&curve, 30).unwrap(), 500);
    assert_eq!(curve_value(&curve, 0).unwrap(), 500);

    for (total, monastery) in [
        (7, vec![2, 3, 4]),
        (19, vec![6, 10, 15]),
        (17, vec![8, 8, 8]),
        (20, vec![2, 7, 11]),
    ] {
        let apportioned = apportion_food(total, &monastery).unwrap();
        assert_eq!(apportioned.iter().sum::<u128>(), total);
        assert!(
            apportioned
                .iter()
                .zip(&monastery)
                .all(|(eaten, held)| eaten <= held)
        );
    }
    assert_eq!(apportion_food(24, &[8, 8, 8]).unwrap(), [8, 8, 8]);
}

#[test]
fn needs_drift_reverses_without_carrying_the_old_direction() {
    let mut carry = 500;
    assert_eq!(
        drift_value(100, 0, 50, 1000, &mut carry, 0, 1000).unwrap(),
        95
    );
    assert_eq!(carry, 0);
    assert_eq!(
        drift_value(95, 100, 50, 1000, &mut carry, 0, 1000).unwrap(),
        95
    );
    assert_eq!(carry, 250);
    assert_eq!(
        satisfaction_baseline(
            &PopType {
                opening_credit_pm: Some([0, 1000]),
                id: "peasant".to_owned(),
                dependent_pm: 400,
                min_wage_pm: 0,
                births_pm_year: 0,
                worker_deaths_pm_year: 0,
                dependent_deaths_pm_year: 0,
                necessities_expectation_pm: 1000,
                niceties_expectation_pm: 0,
                luxuries_expectation_pm: 0,
                fuel_need_milli_day: 0,
                fuel_heat_micro_per_degree_day: 0,
                fuel_comfort_niceties_pm: 0,
                security_retinue_pm: 0,
            },
            [400, 0, 0]
        ),
        -80
    );
}

#[test]
fn satisfaction_baseline_covers_both_niceties_sides_luxuries_extra_and_clamp() {
    let mut labourer = tiny_rules().pop_types[0].clone();
    labourer.id = "labourer".to_owned();
    labourer.niceties_expectation_pm = 300;
    assert_eq!(satisfaction_baseline(&labourer, [1000, 200, 0]), -3);
    assert_eq!(satisfaction_baseline(&labourer, [1000, 400, 200]), 18);
    labourer.niceties_expectation_pm = 10_000;
    assert_eq!(satisfaction_baseline(&labourer, [0, 0, 0]), -100);
}

#[test]
fn the_equilibrium_is_the_baseline_of_the_pops_present_needs_and_none_for_an_unknown_kind() {
    let rules = tiny_rules();
    let mut pop = PopState {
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
        kind: rules.pop_types[0].id.clone(),
        culture: "connachta".to_owned(),
        religion: "christianity".to_owned(),
        literacy_pm: 0,
        workers: 0,
        dependents: 0,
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
    pop.consumption.necessities_pm = 1000;
    pop.consumption.niceties_pm = 200;
    pop.consumption.luxuries_pm = 0;
    assert_eq!(
        satisfaction_equilibrium(&rules, &pop),
        Some(satisfaction_baseline(&rules.pop_types[0], [1000, 200, 0]))
    );
    let clothed = satisfaction_equilibrium(&rules, &pop).unwrap();
    pop.clothing_state.condition_pm = 800;
    assert_eq!(satisfaction_equilibrium(&rules, &pop), Some(clothed));
    pop.clothing_state.condition_pm = 1000;
    pop.consumption.necessities_pm = 0;
    assert_eq!(satisfaction_equilibrium(&rules, &pop), Some(-100));
    pop.kind = "no such kind".to_owned();
    assert_eq!(satisfaction_equilibrium(&rules, &pop), None);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture compares consecutive daily satisfaction snapshots."
)]
fn monthly_satisfaction_drift_runs_on_day_one_only() {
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
        workers: 0,
        dependents: 0,
        employment: Vec::new(),
        stock: vec![0],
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
    };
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
            id: "empty".to_owned(),
            pops: vec![pop],
            buildings: Vec::new(),
            prices_milli: vec![1000],
            prepared_m2: 0,
            development_pm: 0,
            price_drift_carries: vec![0],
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
    let mut ragged = state.clone();
    ragged.places[0].pops[0].clothing_state.condition_pm = 0;
    let first_noon = Date {
        year: 768,
        month: 1,
        day: 1,
        hour: 12,
    };
    run_daily_economy(&rules, &mut ragged, first_noon).unwrap();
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
    assert_eq!(state.places[0].pops[0].consumption.satisfaction, -10);
    assert_eq!(
        ragged.places[0].pops[0].consumption.satisfaction,
        state.places[0].pops[0].consumption.satisfaction,
        "clothing affects satisfaction through necessities, not a second penalty"
    );
    run_daily_economy(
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
    assert_eq!(state.places[0].pops[0].consumption.satisfaction, -10);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The complete fixture verifies the missing good-specific rate in production."
)]
fn missing_ticking_rate_is_refused_by_good_name() {
    let mut rules = tiny_rules();
    // A good without a row is not burned (CK-724); a row without the household's kind is refused.
    rules
        .ticking_rates_million
        .insert("herbs".to_owned(), BTreeMap::new());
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
        workers: 1,
        dependents: 0,
        employment: Vec::new(),
        stock: vec![1, 1],
        consumption: PopConsumption {
            pantry_hunger_centi: vec![0; 2],
            ticking_carries: vec![0; 2],
            ..PopConsumption::default()
        },
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics: PopGenetics::default(),
        pending_births: 0,
        pending_deaths: 0,
    };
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
            pops: vec![pop.clone()],
            buildings: Vec::new(),
            prices_milli: vec![1000, 1000],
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
    let error = run_daily_consumption(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 2,
            hour: 12,
        },
    )
    .unwrap_err();
    assert_eq!(error.entry, "ticking_rates_million.herbs.peasant");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture and tier-benefit assertions form one consumption witness."
)]
fn zero_hunger_tick_spends_goods_and_contributes_tier_benefits() {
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
        niceties_centi: 100,
        luxuries_centi: 0,
        base_price: 1,
        pop_limit_milli: 1000,
    });
    rules.ticking_rates_million.insert(
        "herbs".to_owned(),
        BTreeMap::from([("peasant".to_owned(), 500_000)]),
    );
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
                workers: 1,
                dependents: 0,
                employment: Vec::new(),
                stock: vec![0, 1],
                consumption: PopConsumption {
                    pantry_hunger_centi: vec![0; 2],
                    ticking_carries: vec![0; 2],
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
            prices_milli: vec![1000, 1000],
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
    state.culture_goods.insert(
        "connachta".into(),
        vec![
            culture_goods::CultureGood {
                known: true,
                factor_pm: 1000,
                used_year: 0,
                wanted_year: 0,
                arrival: None,
                comparison: None,
                skipped_year: None,
            };
            rules.goods.len()
        ],
    );
    state.places[0].pops[0]
        .consumption
        .stock_spoilage
        .set(1, 500_000);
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
    assert_eq!(state.places[0].pops[0].stock[1], 1);
    assert_eq!(state.culture_goods["connachta"][1].used_year, 0);
    assert_eq!(
        state.places[0].pops[0].consumption.ticking_carries[1],
        500_000
    );
    run_daily_consumption(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 3,
            hour: 12,
        },
    )
    .unwrap();
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.stock[1], 0);
    assert_eq!(pop.consumption.stock_spoilage.get(1), 0);
    assert_eq!(pop.consumption.ticking_carries[1], 0);
    assert_eq!(state.culture_goods["connachta"][1].used_year, 1000);
    // Non-food goods contribute half the niceties tier under the kcal rules.
    assert_eq!(pop.consumption.niceties_pm, 25);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the explicit fixture checks both unticked goods"
)]
fn wool_and_hides_are_held_without_ticking_or_niceties() {
    let mut rules = tiny_rules();
    for id in ["wool", "hides"] {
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

            id: id.to_owned(),
            tags: Vec::new(),
            supplies: BTreeMap::new(),
            unit: "unit".to_owned(),
            weight_g: 1,
            volume_ml: 1,
            stacked_outside: false,
            stack_spoil_ppm: None,
            clothing_person_days: 0,
            hunger_centi: 0,
            necessities_centi: 0,
            niceties_centi: 0,
            luxuries_centi: 0,
            base_price: 1,
            pop_limit_milli: 100_000,
        });
    }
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
                workers: 1,
                dependents: 0,
                employment: Vec::new(),
                stock: vec![0, 3, 2],
                consumption: PopConsumption {
                    pantry_hunger_centi: vec![0; 3],
                    ticking_carries: vec![0; 3],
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
            prices_milli: vec![1000; 3],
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
    assert_eq!(pop.stock, [0, 3, 2]);
    assert_eq!(pop.consumption.niceties_centi, 0);
}
