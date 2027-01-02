//! CK-810: the barn keeps the food its owners count on, and one division of it serves the whole noon.

use std::collections::BTreeMap;

use super::*;
use crate::contracts::PlaceEstateLocks;
pub(crate) use crate::fixtures::food_lots::{eaters, lacks, read};
pub(crate) use ck_economy::fixtures::food_lots::{eel_rules, farm, locked};
use ck_economy::fixtures::good;

#[test]
fn each_home_counts_its_own_whole_units_and_no_others() {
    let (rules, eels) = eel_rules();
    // By the owners, what each still counts on and has at home: what it has to hold at home, and its spare in the farm.
    for (owners, lack, home, hold, spare) in [
        ([(0, 600), (1, 400)], [0, 40], [0, 1], [0, 1], [1, 0]),
        ([(0, 500), (1, 500)], [150, 150], [2, 2], [1, 2], [0, 0]),
    ] {
        let mut place = eaters(&rules, eels, 2);
        let farm = farm(&rules, &mut place, &owners, eels, 1);
        for pop in [0, 1] {
            lacks(&rules, &mut place, pop, eels, lack[pop]);
            place.pops[pop].stock[eels] = home[pop];
        }
        let food = read(&rules, &place);
        assert_eq!(
            [0, 1].map(|pop| food.home(pop).unwrap().targets[eels]),
            hold
        );
        assert_eq!([0, 1].map(|pop| food.spare(farm, pop, eels)), spare);
    }
}

#[test]
fn ck894_each_owner_of_a_farm_keeps_its_own_grain_there_and_no_bushel_counts_twice() {
    let mut rules = ck_economy::fixtures::rules();
    let oats = good(&rules, "oats");
    ck_economy::fixtures::mark_unmilled(&mut rules.goods[oats]);
    let eels_only = BTreeMap::from([("eels".to_owned(), 1000)]);
    for diet in rules.diet_profiles.values_mut() {
        diet.clone_from(&eels_only);
    }
    let rules = rules.clone();
    let mut place = ck_economy::fixtures::place(&rules, 2);
    crate::swap_tests::small(&mut place, 1);
    for pop in &mut place.pops {
        pop.kind = "peasant".into();
    }
    let farm = farm(&rules, &mut place, &[(0, 600), (1, 400)], oats, 1_000);
    place.pops[0].stock[oats] = 3;
    let burn = crate::food_energy::household_burn(&rules, &place, 0).unwrap();
    let date = place.now.date().unwrap();
    let (days, _) = crate::food_energy::harvest_month_end(&rules, date).unwrap();
    let bushels = (u128::from(burn.total / 2) * u128::from(days)).div_ceil(40_600);
    assert!(bushels > 3);

    let locks = locked(&place, farm, oats, 200);
    for (locks, shares) in [
        (PlaceEstateLocks::default(), [600, 400]),
        (locks, [480, 320]),
    ] {
        let view = locks.supply_view(&place, &rules).unwrap();
        let food = read(&rules, &view);
        for (pop, share) in shares.into_iter().enumerate() {
            let grain = crate::food_plan::kept_at(&rules, &place, pop, &locks).unwrap();
            let at_farm = grain.at(GrainPlace::Share(farm), oats);
            // What it offers in the farm is what its plan calls free, and what it keeps is enough for all its days.
            assert_eq!(food.spare(farm, pop, oats), share - at_farm);
            let kept = grain.of(oats, false);
            assert!(u128::from(kept) >= bushels);
            // All that the barn loses by then may fall on it, and no more. The home with the larger share leaves enough there for the other one
            // to find its own at the next division (CK-895).
            let lost = 1_000 * u128::from(rules.goods[oats].spoil_ppm) * u128::from(days);
            let most = bushels + lost.div_ceil(1_000_000) + 3;
            let most = if pop == 0 {
                (most * 6).div_ceil(4)
            } else {
                most
            };
            assert!(u128::from(kept) <= most, "{kept}");
            let own = grain.of(oats, true);
            assert_eq!(food.home(pop).unwrap().targets[oats], u128::from(own));
        }
    }
}
