//! Goods and supplies of a trip, and their ages (CK-518).

use ck_economy::EconomyState;
use ck_economy::daily_ledger::SpoilageHolding;
use ck_economy::internal::trade_tests::food_expedition::feed;
use ck_economy_consumption::fixtures::expeditions::two_places;
use ck_economy_production::internal::spoilage::spoil_place;
use ck_economy_trade::TradeOrders;
use ck_economy_trade::internal::trade::{start_ready, take_waiting};
use ck_economy_world::fixtures::expeditions::{at, hours, the_plan};
use ck_economy_world::fixtures::{PEASANT, good, herd_rules};
use ck_sim::{Canonical, Reader};

#[test]
fn ck518_dispatch_splits_waiting_job_age_between_cargo_and_supplies() {
    let mut rules = herd_rules();
    let oats = good(&rules, "oats");
    rules.goods[oats].spoil_ppm = 500_000;
    let key = u32::try_from(oats).unwrap();
    let mut state = two_places(&mut rules);
    let pop = &mut state.places[0].pops[PEASANT];
    pop.stock.fill(0);
    pop.stock[oats] = 2;
    pop.consumption.stock_spoilage.set(key, 500_000);
    let mut plan = the_plan(&rules, 100, 100);
    plan.cargo.fill(0);
    plan.wanted.fill(0);
    plan.supplies.fill(0);
    plan.cargo[oats] = 1;
    plan.supplies[oats] = 1;
    let made = hours(at(10, 5));
    state.order_trade(&rules, 0, PEASANT, plan, made).unwrap();
    let prices = state.places[0].prices_milli.clone();
    take_waiting(&rules, &mut state.places[0], &prices).unwrap();
    start_ready(&rules, &mut state.places[0], &mut state.trade, made, true).unwrap();
    let trip = &state.places[0].trade.expeditions[0];
    assert_eq!(trip.food.supply_spoilage.get(key), 250_000);
    assert_eq!(trip.cargo_spoilage.get(key), 250_000);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut restored = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(restored.places[0].trade, state.places[0].trade);
    let first = spoil_place(&rules, &mut restored.places[0], &mut restored.contracts).unwrap();
    assert!(!first.travelling.iter().any(|entry| entry.good == key));
    let trip = &restored.places[0].trade.expeditions[0];
    assert_eq!(trip.food.supply_spoilage.get(key), 750_000);
    assert_eq!(trip.cargo_spoilage.get(key), 750_000);
    feed(&rules, &mut restored.places[0], made + 13).unwrap();
    let second = spoil_place(&rules, &mut restored.places[0], &mut restored.contracts).unwrap();
    assert!(
        second
            .travelling
            .iter()
            .any(|entry| entry.holding == SpoilageHolding::Cargo(1)
                && entry.good == key
                && entry.amount == 1)
    );
    assert_eq!(restored.places[0].trade.expeditions[0].cargo[oats], 0);
}
