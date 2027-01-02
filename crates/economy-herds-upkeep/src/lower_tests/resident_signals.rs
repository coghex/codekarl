//! Which goods are there and which are asked for, without any price.

use crate::fixtures;
use crate::fixtures::{fishery, good};
use crate::herd_condition::Conditions;
use crate::internal::market::resident_signals::resident_signals;
use ck_economy::{Job, JobKind};
use std::collections::BTreeMap;

#[test]
fn resident_stock_and_stockless_functional_demand_are_distinct() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    place.buildings.clear();
    place.pops[0].stock.fill(0);
    let oats = good(&rules, "oats");
    let wood = good(&rules, "hardwood");
    let peat = good(&rules, "peat");
    place.pops[0].stock[oats] = 1;
    let (present, wanted) = resident_signals(&rules, &place).unwrap();
    assert!(present[oats]);
    assert!(!present[wood] && !present[peat]);
    assert!(wanted[wood] && wanted[peat]);
    place.pops[0].stock[oats] = 0;
    place.pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    place.pops[0].consumption.pantry_kcal[oats] = 1;
    assert!(resident_signals(&rules, &place).unwrap().0[oats]);
    place.pops[0].stock.pop();
    assert_eq!(resident_signals(&rules, &place), None);
}

#[test]
fn a_placed_method_makes_its_product_present_before_output() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    place.pops[0].stock.fill(0);
    place.buildings.clear();
    fishery(&rules, &mut place);
    let fish = good(&rules, "white_fish");
    assert_eq!(place.buildings[0].stock[fish], 0);
    let (present, _) = resident_signals(&rules, &place).unwrap();
    assert!(present[fish]);
}

#[test]
fn a_waiting_job_wants_its_missing_horse_without_requiring_knowledge() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 1);
    place.buildings.clear();
    let horse = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "horses")
        .unwrap();
    let horse_good = good(&rules, "horses");
    let mut animals = vec![0; rules.herd_species.len()];
    animals[horse] = 1;
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![0; rules.goods.len()],
        need_animals: animals,
        stock: vec![0; rules.goods.len()],
        animals: vec![0; rules.herd_species.len()],
        fleece: BTreeMap::new(),
        conditions: Conditions::default(),
        hands: None,
        given_up: None,
    });
    let (_, wanted) = resident_signals(&rules, &place).unwrap();
    assert!(wanted[horse_good]);
}
