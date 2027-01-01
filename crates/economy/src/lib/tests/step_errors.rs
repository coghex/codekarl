//! Tests for step errors.

use super::*;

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
