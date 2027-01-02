//! Tests for fuel storage.

use crate::{DailyConsumptionLedger, fuel};
use ck_economy::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};

#[test]
fn fuel_draw_uses_building_order_and_obeys_the_pop_cap() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.truncate(1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.buildings[0].employment.truncate(1);
    let wood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    place.buildings[0].stock[wood] = 2;
    let mut second = place.buildings[0].clone();
    second.stock[wood] = 0;
    second.stock[peat] = 2;
    place.buildings.push(second);
    let prices: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let mut ledger = DailyConsumptionLedger {
        opened: vec![0; rules.goods.len()],
        ..Default::default()
    };
    fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    assert_eq!(
        (
            place.pops[0].stock[wood],
            place.buildings[0].stock[wood],
            place.buildings[1].stock[peat]
        ),
        (2, 0, 0)
    );
    assert_eq!(place.pops[0].consumption.hearth_milli, 680);
    place.pops[0].consumption.hearth_milli = 0;
    place.pops[0].stock[wood] = 45;
    place.pops[0].stock[peat] = 0;
    place.buildings[0].stock[wood] = 2;
    place.buildings[1].stock[peat] = 0;
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap()
        .fuel_need_milli_day = 1000;
    fuel::draw_and_burn(&rules, place, 0, &prices, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].stock[wood], 2);
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 0;
    fuel::draw_and_burn_with_owners(&rules, place, 0, &prices, &mut ledger, &[], &mut [], 0)
        .unwrap();
    assert_eq!(
        place.buildings[0].stock[wood], 2,
        "no owner rows means no building draw"
    );
}
