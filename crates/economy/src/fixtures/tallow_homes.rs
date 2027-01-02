//! Households with tallow for light and heat (CK-724, CK-728).

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test fixtures: a failure to build one is a failing test"
)]

use crate::{
    DailyConsumptionLedger, Date, EconomyState, Rules,
    daily_consumption::run_daily_consumption_with_ledger,
    fixtures::{good as good_at, shipped_production_fixture},
};

/// One pop of this kind with these goods and nothing else, on a day without cold, at the rules' prices.
pub fn household(rules: &Rules, kind: &str, people: u64, stock: &[(&str, u64)]) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.dh_months.fill(0);
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let pop = &mut place.pops[0];
    kind.clone_into(&mut pop.kind);
    pop.employment.clear();
    pop.workers = people;
    pop.dependents = 0;
    pop.stock.fill(0);
    for &(id, units) in stock {
        pop.stock[good_at(rules, id)] = units;
    }
    #[cfg(any(test, feature = "legacy-hunger"))]
    {
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    }
    pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 0;
    state
}

pub fn noon(rules: &Rules, state: &mut EconomyState) -> DailyConsumptionLedger {
    let noon = Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 12,
    };
    run_daily_consumption_with_ledger(rules, state, noon)
        .unwrap()
        .1
}
