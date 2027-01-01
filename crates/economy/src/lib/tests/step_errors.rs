//! Tests for step errors.

use super::*;

/// A one-place state for the character accounting tests: one peasant pop of `workers` and `dependents`.
pub(super) fn accounting_state(workers: u64, dependents: u64) -> EconomyState {
    let mut state = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![reserve_test_place(reserve_test_pop(workers), Vec::new())],
        trade: TradeCounters::default(),
    };
    state.places[0].pops[0].dependents = dependents;
    state.places[0].prices_milli = vec![1000];
    state
}

fn accounting_rules(births_pm_year: u16, worker_deaths_pm_year: u16) -> Rules {
    let mut rules = tiny_rules();
    rules.pop_types[0].births_pm_year = births_pm_year;
    rules.pop_types[0].worker_deaths_pm_year = worker_deaths_pm_year;
    rules.pop_types[0].dependent_deaths_pm_year = 0;
    rules
}

#[test]
fn the_pending_counts_are_saved_and_a_failing_step_leaves_them() {
    let mut state = accounting_state(12, 3);
    state.places[0].pops[0].pending_births = 4;
    state.places[0].pops[0].pending_deaths = 2;
    let bytes = state.to_bytes().unwrap();
    let loaded = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(loaded.places[0].pops[0].pending_births, 4);
    assert_eq!(loaded.places[0].pops[0].pending_deaths, 2);
    // A malformed heating history fails before commit, preserving the saved counters.
    let rules = accounting_rules(0, 0);
    let mut failing = state.clone();
    failing.places[0].dh_months.clear();
    let before = failing.clone();
    assert!(
        run_daily_economy(
            &rules,
            &mut failing,
            Date {
                year: 800,
                month: 1,
                day: 1,
                hour: 12
            }
        )
        .is_err()
    );
    assert_eq!(failing, before);
}

#[test]
fn ck480_comfort_pass_returns_first_place_error_without_changing_state() {
    let rules = accounting_rules(0, 0);
    let mut state = accounting_state(12, 3);
    let mut second = state.places[0].clone();
    second.id = "second".into();
    state.places[0].dh_months.clear();
    second.dh_months.clear();
    state.places.push(second);
    let first_id = state.places[0].id.clone();
    for threads in [1, 8] {
        let mut candidate = state.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool.install(|| {
            run_daily_economy(
                &rules,
                &mut candidate,
                Date {
                    year: 800,
                    month: 1,
                    day: 1,
                    hour: 12,
                },
            )
            .unwrap_err()
        });
        assert!(error.to_string().contains(&first_id));
        assert_eq!(candidate, state);
    }
}

#[test]
fn ck480_price_pass_returns_first_place_error_without_changing_state() {
    let rules = accounting_rules(0, 0);
    let mut state = accounting_state(12, 3);
    let mut second = state.places[0].clone();
    second.id = "second".into();
    state.places[0].price_drift_carries.clear();
    second.price_drift_carries.clear();
    state.places.push(second);
    let expected = format!("places.{}.prices", state.places[0].id);
    for threads in [1, 8] {
        let mut candidate = state.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool.install(|| {
            run_daily_economy(
                &rules,
                &mut candidate,
                Date {
                    year: 800,
                    month: 1,
                    day: 2,
                    hour: 12,
                },
            )
            .unwrap_err()
        });
        assert_eq!(error.entry, expected);
        assert_eq!(error.problem, "saved price dimensions do not match goods");
        assert_eq!(candidate, state);
    }

    // With noncontiguous connected components [0, 2] and [1], simultaneous failures at places 1
    // and 2 must still report place 1 in global economy order and leave caller state unchanged.
    let mut grouped = accounting_state(12, 3);
    let mut place1 = grouped.places[0].clone();
    place1.id = "place_1".into();
    place1.price_drift_carries.clear();
    let mut place2 = grouped.places[0].clone();
    place2.id = "place_2".into();
    place2.price_drift_carries.clear();
    let place0_id = grouped.places[0].id.clone();
    grouped.places.extend([place1, place2]);
    let nearby = BTreeMap::from([
        (
            place0_id.clone(),
            vec![NearbyPlace {
                id: "place_2".into(),
                distance_m: 1_000,
            }],
        ),
        (
            "place_2".into(),
            vec![NearbyPlace {
                id: place0_id,
                distance_m: 1_000,
            }],
        ),
    ]);
    for threads in [1, 8] {
        let mut candidate = grouped.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool.install(|| {
            run_daily_economy_with_trade_neighbours(
                &rules,
                &mut candidate,
                Date {
                    year: 800,
                    month: 1,
                    day: 2,
                    hour: 12,
                },
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &nearby,
            )
            .unwrap_err()
        });
        assert_eq!(error.entry, "places.place_1.prices");
        assert_eq!(error.problem, "saved price dimensions do not match goods");
        assert_eq!(candidate, grouped);
    }
}

#[test]
fn ck480_price_pass_dense_clamp_error_precedes_other_groups() {
    let rules = accounting_rules(0, 0);
    let mut grouped = accounting_state(12, 3);
    let mut place1 = grouped.places[0].clone();
    place1.id = "place_1".into();
    let mut place2 = grouped.places[0].clone();
    place2.id = "place_2".into();
    let place0_id = grouped.places[0].id.clone();
    grouped.places.extend([place1, place2]);
    let nearby = BTreeMap::from([
        (
            place0_id.clone(),
            vec![NearbyPlace {
                id: "place_2".into(),
                distance_m: 1_000,
            }],
        ),
        (
            "place_2".into(),
            vec![NearbyPlace {
                id: place0_id,
                distance_m: 1_000,
            }],
        ),
    ]);
    let maximum = rules.goods[0].base_price * 5000;
    let good_id = &rules.goods[0].id;
    let expected_clamp = format!("places.place_1.prices.{good_id}");
    for (p1_price, p2_price) in [(0, maximum + 1), (maximum + 1, 0)] {
        grouped.places[1].prices_milli[0] = p1_price;
        grouped.places[2].prices_milli[0] = p2_price;
        for threads in [1, 8] {
            let mut candidate = grouped.clone();
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            let error = pool.install(|| {
                run_daily_economy_with_trade_neighbours(
                    &rules,
                    &mut candidate,
                    Date {
                        year: 800,
                        month: 1,
                        day: 2,
                        hour: 12,
                    },
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &nearby,
                )
                .unwrap_err()
            });
            assert_eq!(error.entry, expected_clamp);
            assert_eq!(error.problem, "saved local price is outside its clamp");
            assert_eq!(candidate, grouped);
        }
    }
}

#[test]
fn ck480_non_first_day_validates_rules_before_production_and_leaves_state_unchanged() {
    let mut rules = fixtures::shipped();
    let farm_index = rules
        .buildings
        .iter()
        .position(|def| def.id == "farm")
        .unwrap();
    let method = rules.buildings[farm_index]
        .methods
        .iter_mut()
        .find(|method| method.id == "cheese_making")
        .unwrap();
    method
        .containers_per_output
        .get_mut("cow_cheese")
        .unwrap()
        .denominator = 0;

    let mut place = fixtures::place(&rules, 1);
    let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
    let cheese_method = rules.buildings[farm_index]
        .methods
        .iter()
        .position(|m| m.id == "cheese_making")
        .unwrap();
    place.buildings[farm].method_levels.fill(0);
    place.buildings[farm].method_levels[cheese_method] = 1;
    place.buildings[farm].level_records =
        vec![level(0, u32::try_from(cheese_method).unwrap(), None, 13)].into();
    let state = fixtures::world(vec![place]);
    let mut candidate = state.clone();
    let error = run_daily_economy(
        &rules,
        &mut candidate,
        Date {
            year: 768,
            month: 10,
            day: 2,
            hour: 12,
        },
    )
    .unwrap_err();
    assert_eq!(
        error,
        missing_data(
            format!("buildings[{farm_index}].methods.cheese_making.containers_per_output"),
            "containers need a known output and a positive ratio",
        )
    );
    assert_eq!(candidate, state);
}

#[test]
fn ck480_reconciliation_checks_each_place_before_summing_the_world() {
    let rules = accounting_rules(0, 0);
    let mut state = accounting_state(1, 0);
    state.places[0].pops[0].stock[0] = u64::MAX;
    let mut second = state.places[0].clone();
    second.id = "second".into();
    second.pops[0].stock[0] = 1;
    let mut third = second.clone();
    third.id = "third".into();
    state.places.extend([second, third]);
    let mut ledger = ProductionLedger::new(rules.goods.len(), rules.herd_species.len());
    ledger.places = state
        .places
        .iter()
        .map(|place| {
            PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len())
        })
        .collect();
    ledger.places[2].place_id = "wrong".into();
    for threads in [1, 8] {
        let mut candidate = ledger.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool
            .install(|| reconcile_intervening_stock(&rules, &state, &mut candidate).unwrap_err());
        assert_eq!(error.entry, "ledger.places");
        assert_eq!(
            error.problem,
            "place order does not match the economy state"
        );
    }
}

#[test]
fn ck480_market_snapshot_error_precedes_later_price_pass() {
    let rules = fixtures::rules();
    let mut first = fixtures::place(&rules, 1);
    let mut second = first.clone();
    first.price_drift_carries.clear();
    second.id = "second".into();
    // CK-518 adds a prior spoilage pass that rejects malformed stock.
    // Use an invalid market member to retain the intended snapshot error.
    second
        .market
        .enter(u32::try_from(rules.goods.len()).unwrap(), 1000);
    let culture = first.pops[0].culture.clone();
    let mut state = fixtures::world(vec![first, second]);
    state.culture_goods.insert(
        culture,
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
    for threads in [1, 8] {
        let mut candidate = state.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool.install(|| {
            run_daily_economy(
                &rules,
                &mut candidate,
                Date {
                    year: 768,
                    month: 10,
                    day: 2,
                    hour: 12,
                },
            )
            .unwrap_err()
        });
        assert_eq!(error.entry, "market.snapshot");
        assert_eq!(candidate, state);
    }
}

#[test]
fn ck480_payday_world_tally_error_precedes_later_place_error() {
    let rules = accounting_rules(0, 0);
    let mut state = accounting_state(1, 0);
    state.places[0].pops[0].stock[0] = u64::MAX;
    let mut second = state.places[0].clone();
    second.id = "second".into();
    second.pops[0].stock[0] = 1;
    let mut third = second.clone();
    third.id = "third".into();
    state.places.extend([second, third]);
    let land = state
        .places
        .iter()
        .map(|place| (place.id.clone(), LandCounts::default()))
        .collect();
    let prices = vec![vec![1000; rules.goods.len()]; 2];
    let mut no_overflow = state.clone();
    no_overflow.places[0].pops[0].stock[0] = 0;
    let later = monthly_production(
        &rules,
        &mut no_overflow,
        Date {
            year: 800,
            month: 1,
            day: 1,
            hour: 12,
        },
        &BTreeMap::new(),
        Some((&land, &prices)),
        0,
    )
    .unwrap_err();
    assert_eq!(later.entry, "places.third.prices_milli");
    for threads in [1, 8] {
        let mut candidate = state.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool.install(|| {
            monthly_production(
                &rules,
                &mut candidate,
                Date {
                    year: 800,
                    month: 1,
                    day: 1,
                    hour: 12,
                },
                &BTreeMap::new(),
                Some((&land, &prices)),
                0,
            )
            .unwrap_err()
        });
        assert_eq!(error.entry, "ledger.stock");
        assert_eq!(error.problem, "opening stock total overflow");
        assert_eq!(candidate, state);
    }
}

#[test]
fn ck480_consumption_opening_total_precedes_place_error() {
    let rules = accounting_rules(0, 0);
    let mut state = accounting_state(1, 0);
    state.places[0].pops[0].stock[0] = u64::MAX;
    let mut second = state.places[0].clone();
    second.id = "second".into();
    second.pops[0].stock[0] = 1;
    second.pops[0].kind = "unknown".into();
    state.places.push(second);
    let prices = vec![vec![1000; rules.goods.len()]; 2];
    let date = Date {
        year: 800,
        month: 1,
        day: 2,
        hour: 12,
    };
    for threads in [1, 8] {
        let mut candidate = state.clone();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let error = pool.install(|| {
            run_daily_consumption_at_prices(
                &rules,
                &mut candidate,
                date,
                &prices,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                None,
            )
            .unwrap_err()
        });
        assert_eq!(error.entry, "ledger.stock");
        assert_eq!(error.problem, "stock total overflow");
        assert_eq!(candidate, state);
    }
    let mut control = state.clone();
    control.places[0].pops[0].stock[0] = 0;
    let later = run_daily_consumption_at_prices(
        &rules,
        &mut control,
        date,
        &prices,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &BTreeMap::new(),
        None,
    )
    .unwrap_err();
    assert_ne!(later.entry, "ledger.stock");
}

#[test]
fn ck480_processing_replays_a_building_tally_before_a_later_building_error() {
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| {
            let later = missing_data("production.building".into(), "later building is invalid");
            let mut earlier = PlaceProductionLedger::new("place", 1, 0);
            earlier.produced[0] = 1;
            let staged = || OrderedProduction::<()> {
                parts: vec![earlier.clone()],
                outcome: Err(later.clone()),
            };
            let mut ledger = ProductionLedger::new(1, 0);
            ledger
                .places
                .push(PlaceProductionLedger::new("place", 1, 0));
            ledger.produced[0] = u64::MAX;
            let error = replay_ordered_production(&mut ledger, 0, staged()).unwrap_err();
            assert_eq!(error.entry, "ledger.production");
            assert_eq!(error.problem, "daily total overflow or dimension mismatch");
            ledger.produced[0] = 0;
            assert_eq!(
                replay_ordered_production(&mut ledger, 0, staged()).unwrap_err(),
                later
            );
        });
    }
}
