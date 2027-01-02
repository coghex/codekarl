//! Which purposes of a building a good of another place can serve.

use crate::fixtures::imported_goods::{structural, walked_target};
use ck_economy::BuildingCost;

#[test]
fn the_members_of_cut_stone_and_lime_purposes_include_those_goods() {
    let cost = BuildingCost {
        cut_stone: 5,
        lime: 5,
        work_days: 1,
        ..BuildingCost::default()
    };
    let (rules, home, works) = structural(&cost);
    for class in ["cut_stone", "lime"] {
        let (target, members) = walked_target(&rules, &home, works, class);
        assert!(target > ck_sim::exact_ratio::ExactRatio::ZERO, "{class}");
        assert!(members.contains(&class.to_owned()), "{class}: {members:?}");
    }
}
