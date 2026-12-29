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
