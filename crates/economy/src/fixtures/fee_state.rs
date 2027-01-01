//! A place that charges the fees of its storehouse in the shipped rules, without the drift of prices.

use std::path::Path;

use super::{flatten_pasture, prepare_test_people, shipped_production_fixture};
use crate::{EconomyState, Rules};

pub fn daily_storehouse_fee_state() -> (Rules, EconomyState) {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    rules.price_k_pm = 0;
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    for pop in &mut place.pops {
        #[cfg(any(test, feature = "legacy-hunger"))]
        {
            pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        }
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    place.pops[0].workers = 20;
    place.buildings[0].employment[0].workers = 10;
    place.pops[0].employment[0].workers = 10;
    place.buildings[1].employment[1].workers = 0;
    place.pops[1].employment[1].workers = 0;
    place.buildings[1].employment[2].workers = 4;
    place.pops[2].employment[1].workers = 4;
    prepare_test_people(place);
    (rules, state)
}
