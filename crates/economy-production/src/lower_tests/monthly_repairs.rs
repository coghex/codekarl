//! What a month of a repair lacks.

use crate::fixtures::payday_levels::fixture;
use crate::fixtures::{good, shipped};
use crate::supply::reserve::boats_and_repairs_lack;
use ck_economy::building_condition::{RepairAmount, RepairIntent};
use ck_sim::exact_ratio::ExactRatio as Ratio;
use std::collections::BTreeMap;

#[test]
fn a_repair_lacks_its_part_of_the_month() {
    let rules = shipped();
    let straw = good(&rules, "straw");
    let mut place = fixture(&rules, "farm", 0, 1);
    place.buildings[0].condition.repair_intent = Some(RepairIntent {
        target: 120_000,
        remaining_materials: BTreeMap::from([("straw".into(), RepairAmount(730.into()))]),
        plan: None,
    });
    let prices: Vec<_> = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    let lack = |stock: u64| {
        let mut building = place.buildings[0].clone();
        building.stock[straw] = stock;
        let goods = [straw].into();
        let lacks = boats_and_repairs_lack(&rules, &building, 769, &prices, &goods).unwrap();
        lacks.get(&straw).cloned().unwrap_or_default()
    };
    // Thirty of 365 days, beside the part of a bundle that the building's own upkeep takes. What it holds counts.
    assert!(lack(0) > Ratio::from(60));
    assert_eq!(lack(1), Ratio::from(60));
    assert_eq!(lack(41), Ratio::from(20));
    assert_eq!(lack(61), Ratio::ZERO);
}
