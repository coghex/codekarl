//! Shared market fixture helpers used across `market_tests` topic submodules.

use super::*;
use ck_economy::fixtures::good;

/// Gives a place an ample market pool (both volume and weight) via a 1-unit farm.
pub(super) fn ample_pool(rules: &mut Rules, place: &mut PlaceState) {
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.market_capacity_ml_per_unit = 1_000_000_000;
    farm.market_capacity_g_per_unit = 1_000_000_000;
    let b = add_building(rules, place, "farm", 1);
    place.buildings[b].levels = 0;
}

/// Gives a place an exact `(volume_ml, weight_g)` pool via a 1-unit farm.
pub(super) fn exact_pool(rules: &mut Rules, place: &mut PlaceState, ml: u64, g: u64) {
    let farm = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    farm.market_capacity_ml_per_unit = ml;
    farm.market_capacity_g_per_unit = g;
    let b = add_building(rules, place, "farm", 1);
    place.buildings[b].levels = 0;
}

/// Builds a place with `n` pops (`fixtures::place` supports up to 3 directly).
pub(super) fn place_n(rules: &Rules, n: usize) -> PlaceState {
    let mut p = place(rules, n.min(3));
    while p.pops.len() < n {
        let extra = p.pops[0].clone();
        p.pops.push(extra);
    }
    p
}

/// Runs the market on a single place and returns the settled fills.
pub(super) fn run_single(rules: &Rules, place: &mut PlaceState) -> Vec<MarketFill> {
    let prices = vec![place.prices_milli.clone()];
    let mut state = fixtures::world(vec![place.clone()]);
    let outcome =
        run_noon_market_traced(rules, &mut state, &prices, &BTreeMap::new(), 0, None).unwrap();
    assert!(outcome.segments[0].reconciles());
    *place = state.places.remove(0);
    outcome.trace
}

/// Helper: configures `oats`, `white_fish` (acting as salt), `wool`, `barley`, `honey` with simple
/// `base_price` and large store limits so exact unit counts match worked examples cleanly.
pub(super) fn clean_market_rules() -> Rules {
    let mut r = rules();
    // In these worked market examples white_fish stands for keeping salt;
    // keep its pre-CK-518 food target while testing bidding and settlement.
    let salt = good(&r, "white_fish");
    r.goods[salt].spoil_ppm = 0;
    r.goods[salt].kcal = 1320;
    for g in &mut r.goods {
        g.pop_limit_milli = 1_000_000_000;
        g.weight_g = 1;
        g.volume_ml = 1;
    }
    r
}

pub(super) fn pl_r(r: &Rules) -> &Rules {
    r
}
