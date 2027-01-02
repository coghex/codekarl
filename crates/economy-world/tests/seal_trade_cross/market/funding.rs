//! What a waiting job orders, before and after it has taken stock.

use std::collections::BTreeMap;

use ck_economy_consumption::internal::market::live_pop_target_units;
use ck_economy_market::internal::testing::{Destination, Want, budget_orders};

use crate::pop_market_holding;

#[test]
fn waiting_job_changes_the_exchange_snapshot_after_taking_stock() {
    use crate::swap_tests::{good, herd_rules, place};
    use ck_economy_consumption::fixtures::{settle_the_rest, spare};
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    settle_the_rest(&rules, &mut place, &[]);

    spare(&rules, &mut place, 0, "oats", 10);
    let oats = good(&rules, "oats");
    let mut needs = vec![0; rules.goods.len()];
    needs[oats] = 4;
    place.trade.jobs.push(crate::Job {
        number: 1,
        pop: 0,
        kind: crate::JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: needs,
        need_animals: vec![0; rules.herd_species.len()],
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::default(),
        conditions: crate::herd_condition::Conditions::default(),
        hands: None,
        given_up: None,
    });
    let prices = place.prices_milli.clone();
    let before = budget_orders(&rules, &place, &prices).unwrap();
    let job_amount = |rows: &[Want]| {
        rows.iter().filter(|row| matches!(row.destination, Destination::Job { job: 0, good, .. } if good == oats)).map(|row| row.funded).sum::<u128>()
    };
    assert_eq!(job_amount(&before[0]), 4);
    crate::trade::take_waiting(&rules, &mut place, &prices).unwrap();
    let after = budget_orders(&rules, &place, &prices).unwrap();
    assert_eq!(job_amount(&after[0]), 0);
    assert_eq!(place.trade.jobs[0].stock[oats], 4);
    assert_eq!(
        pop_market_holding(&place, 0, oats).unwrap()
            - live_pop_target_units(&rules, &place, 0, oats).unwrap(),
        6
    );
}
