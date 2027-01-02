//! Which purposes are upkeep.

use crate::fixtures::replay::farm;
use crate::fixtures::shipped;
use crate::supply::reserve::upkeep_purposes;
use crate::supply::targets::annual_targets;
use ck_economy::internal::production::state_records::supply::{Input, Purpose};

#[test]
fn container_purposes_are_excluded_from_upkeep_but_other_purposes_remain() {
    let rules = shipped();
    let b = farm(&rules, &[("butter_making", 1)], "pasture");
    let definition = rules
        .buildings
        .iter()
        .find(|definition| definition.id == b.kind)
        .unwrap();
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let all = annual_targets(&rules, definition, &b, 1, &prices).unwrap();
    let is_container =
        |purpose: &Purpose| matches!(&purpose.input, Input::Class { id, .. } if id == "container");
    assert!(all.iter().any(is_container));
    let upkeep = upkeep_purposes(&rules, &b, 1, &prices).unwrap();
    assert!(!upkeep.is_empty());
    assert!(!upkeep.iter().any(is_container));
}
