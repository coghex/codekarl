//! Places and rules that the tests of more than one crate share (from `soap.rs`).

use crate::{Rules, fixtures as bone_boiling};

pub fn rules_without_monastery_upkeep() -> Rules {
    let mut rules = bone_boiling::rules_without_farm_upkeep();
    for cost in rules
        .building_costs
        .get_mut("monastery")
        .unwrap()
        .values_mut()
    {
        (cost.timber, cost.wood) = (0, 0);
    }
    rules
}
