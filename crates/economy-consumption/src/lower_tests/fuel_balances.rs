//! Tests for fuel balances.

use crate::{DailyConsumptionLedger, fuel};
use ck_economy::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};

#[test]
fn fuel_burns_two_windows_with_exact_remainders() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    let wood = good_at(&rules, "hardwood");
    place.pops[0].workers = 30;
    place.pops[0].dependents = 0;
    place.pops[0].stock[wood] = 100;
    let key = u32::try_from(wood).unwrap();
    place.pops[0].consumption.stock_spoilage.set(key, 1_000_000);
    let prices: Vec<_> = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    for _ in 0..31 {
        fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    }
    let c = &mut place.pops[0].consumption;
    assert_eq!(c.stock_spoilage.get(key), 810_000);
    assert_eq!(
        (
            c.fuel_need_month,
            c.fuel_burned_month,
            c.hearth_milli,
            ledger.opened[wood]
        ),
        (18_600, 18_600, 400, 19)
    );
    c.fuel_need_month = 0;
    c.fuel_burned_month = 0;
    ledger.opened[wood] = 0;
    for _ in 0..28 {
        fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    }
    let c = &place.pops[0].consumption;
    assert_eq!(c.stock_spoilage.get(key), 640_000);
    assert_eq!(
        (
            c.fuel_need_month,
            c.fuel_burned_month,
            c.hearth_milli,
            ledger.opened[wood]
        ),
        (16_800, 16_800, 600, 17)
    );
}
