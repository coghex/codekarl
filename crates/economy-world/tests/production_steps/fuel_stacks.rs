//! Stacks of fuel from the day's make to a sale and to wages.

use ck_economy_consumption::fixtures::fuel_stacks::make;
use ck_economy_production::daily_production::{DrawSource, HoldSplit, debit_building};
use ck_economy_production::internal::testing::pay_committed_wages;
use ck_economy_world::fixtures::fuel_stacks::{made, stack_rules, turf_farm};
use ck_economy_world::fixtures::good;
use std::collections::BTreeMap;

#[test]
fn a_sale_takes_the_stack_before_the_months_make_and_wages_may_be_paid_from_it() {
    let rules = stack_rules();
    let peat = good(&rules, "peat");
    let (mut place, farm) = turf_farm(&rules, 1);
    make(&rules, &mut place, farm, peat, 300);
    let building = &mut place.buildings[farm];
    let split = HoldSplit::default();
    debit_building(building, peat, 240, split, DrawSource::Ordinary).unwrap();
    assert_eq!((building.stock[peat], made(&place, farm, peat)), (60, 50));
    let building = &mut place.buildings[farm];
    debit_building(building, peat, 30, split, DrawSource::Ordinary).unwrap();
    assert_eq!((building.stock[peat], made(&place, farm, peat)), (30, 30));

    // Arrears worth 40 loads, no output of the month: they are paid from the stack.
    let (mut place, farm) = turf_farm(&rules, 1);
    place.pops[0].stock.fill(0);
    let building = &mut place.buildings[farm];
    building.stock.fill(0);
    building.stock[peat] = 300;
    building.wage_arrears = BTreeMap::from([(0, 40 * place.prices_milli[peat])]);
    let kind = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let none = vec![0; rules.goods.len()];
    let paid = pay_committed_wages(
        &rules,
        &place.prices_milli,
        &mut place.pops,
        building,
        kind,
        1,
        &none,
        &[],
        30,
        &[0],
    )
    .unwrap();
    assert!(paid.is_empty());
    assert_eq!((building.stock[peat], place.pops[0].stock[peat]), (260, 40));
}
