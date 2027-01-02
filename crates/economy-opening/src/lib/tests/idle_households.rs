//! CK-745: where two households are of one kind, the next local is of the one with the most of its people idle.

use super::*;
use crate::fixtures::households::{CAMP, FARM, building, hands, households, rules};

#[test]
fn ck745_the_start_fills_each_building_from_both_households() {
    let rules = rules(20, 80);
    for camp_first in [true, false] {
        let mut place = households(&rules, &[("peasant", 90), ("peasant", 10)]);
        let order = if camp_first {
            [CAMP, FARM]
        } else {
            [FARM, CAMP]
        };
        let built = order.map(|what| building(&rules, &mut place, what, &[]));
        fill_starting_employment(&rules, &mut place.pops, &mut place.buildings);
        let filled = built.map(|index| hands(&place, index));
        let expected = [vec![18, 2], vec![72, 8]];
        let [first, second] = &expected;
        let expected = if camp_first {
            [first.clone(), second.clone()]
        } else {
            [second.clone(), first.clone()]
        };
        assert_eq!(filled, expected);
    }
}

#[test]
fn ck745_hiring_gives_no_share_of_a_camp() {
    let rules = rules(20, 80);
    for (camp_hands, farm_hands, farm_shares) in [
        ([20, 0], [61, 9], [871, 129]),
        ([18, 2], [72, 8], [900, 100]),
        ([10, 10], [72, 8], [900, 100]),
    ] {
        let mut place = households(&rules, &[("peasant", 135), ("peasant", 15)]);
        let camp = building(&rules, &mut place, CAMP, &camp_hands);
        place.buildings[camp].owner_type = Some("peasant".into());
        let farm = building(&rules, &mut place, FARM, &farm_hands);
        assert_eq!(resolve_owner_shares(&mut place, camp).unwrap(), [900, 100]);
        assert_eq!(resolve_owner_shares(&mut place, farm).unwrap(), farm_shares);
    }
}
