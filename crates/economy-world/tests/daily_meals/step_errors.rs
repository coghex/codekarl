//! Tests for step errors.

use ck_economy::fixtures::{accounting_rules, accounting_state};
use ck_economy_world::fixtures::meals::daily_consumption::run_daily_consumption_at_prices;
use ck_sim::Date;
use std::collections::BTreeMap;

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
