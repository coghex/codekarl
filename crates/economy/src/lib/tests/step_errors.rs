//! Tests for step errors.

use super::*;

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
