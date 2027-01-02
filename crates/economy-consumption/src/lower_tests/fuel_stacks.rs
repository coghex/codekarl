//! CK-686: wood and turf that nobody has room for stay stacked at their maker.

use crate::fixtures::fuel_stacks::make;
use ck_economy::daily_production::{DrawSource, HoldSplit, debit_building};
use ck_economy::fixtures::fuel_stacks::{ledger, made, stack_rules, turf_farm};
use ck_economy::fixtures::good;
use ck_economy::food_plan;
use ck_economy::internal::settle_overflow;
use ck_economy::internal::testing::pay_committed_wages;
use std::collections::BTreeMap;

#[test]
fn only_a_makers_own_wood_and_turf_stay_and_only_when_no_one_has_room() {
    let rules = stack_rules();
    let (peat, brushwood) = (good(&rules, "peat"), good(&rules, "brushwood"));
    // The household has room for 200, so it ends the day as before.
    let (mut place, farm) = turf_farm(&rules, 1);
    place.pops[0].stock[peat] -= 200;
    let home = place.pops[0].stock[peat];
    assert_eq!(make(&rules, &mut place, farm, peat, 250), 0);
    assert_eq!(place.buildings[farm].stock[peat], 50);
    assert_eq!(place.pops[0].stock[peat], home + 200);
    // Turf the farm receives and has no room for is thrown away, and so is its own brushwood.
    let mut received = ledger(&rules, &place);
    settle_overflow(
        &rules,
        &food_plan::AlmsDay::default(),
        &crate::LiveCaps,
        &mut place.pops,
        &mut place.buildings,
        farm,
        peat,
        &[(None, 70)],
        &mut place.counters,
        &mut received,
    )
    .unwrap();
    assert_eq!(
        (received.lost[peat], place.buildings[farm].stock[peat]),
        (70, 50)
    );
    place.counters.current.losses = 0;
    let room = make(&rules, &mut place.clone(), farm, brushwood, 0);
    assert_eq!(room, 0);
    assert!(make(&rules, &mut place, farm, brushwood, 100_000) > 0);
    assert_eq!(
        place.buildings[farm].stock[brushwood],
        made(&place, farm, brushwood)
    );
}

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
