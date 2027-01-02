//! Home population, sickness attendance, and household readouts.

use ck_economy::StorehouseAccounts;
use ck_economy::fixtures::{add_building, good, herd_rules, place};

#[test]
fn displayed_fuel_days_walk_seasonal_need_and_include_the_pop_account() {
    let mut rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 2_500;
    place.pops[0].consumption.comfort_milli = 1_000;
    let kind = rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == place.pops[0].kind)
        .unwrap();
    kind.fuel_need_milli_day = 100;
    kind.fuel_heat_micro_per_degree_day = 2_400_000;
    place.dh_month_days = vec![30; 12];
    place.dh_months = vec![0; 12];
    place.dh_months[1] = 300;
    let storehouse = add_building(&rules, &mut place, "storehouse", 1);
    let mut stock = vec![0; rules.goods.len()];
    stock[good(&rules, "hardwood")] = 4;
    place.buildings[storehouse].storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![stock],
        communal: vec![0; rules.goods.len()],
    });
    // 5,500 survival heat pays 3,000 for the first month, then 2,500/6,000 of 30 days.
    assert_eq!(crate::fuel::holding_days(&rules, &place, 0), Some(42));
    place.pops[0].consumption.comfort_milli = 0;
    assert_eq!(crate::fuel::holding_days(&rules, &place, 0), Some(47));
}

#[test]
fn displayed_clothing_holding_includes_the_pop_account() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.pops[0].clothing_state.balance_tenths = 15;
    let (index, garment) = rules
        .goods
        .iter()
        .enumerate()
        .find(|(_, good)| good.clothing_person_days > 0)
        .unwrap();
    let storehouse = add_building(&rules, &mut place, "storehouse", 1);
    let mut stock = vec![0; rules.goods.len()];
    stock[index] = 2;
    place.buildings[storehouse].storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![stock],
        communal: vec![0; rules.goods.len()],
    });
    assert_eq!(
        crate::clothing::holding_with_accounts(&rules, &place, 0).unwrap(),
        15 + u128::from(garment.clothing_person_days) * 20
    );
}
