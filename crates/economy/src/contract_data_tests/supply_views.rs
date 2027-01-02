//! What a building has past the locks of estates.

use std::borrow::Cow;
use std::collections::BTreeMap;

use super::*;

#[test]
fn building_supply_view_matches_full_supply_view_and_borrows_unlocked_buildings() {
    let rules = crate::fixtures::rules();
    let mut place = crate::swap_tests::place(&rules, 2);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let store = crate::swap_tests::storehouse(&rules, &mut place);
    let good = 0_usize;
    let good_u32 = u32::try_from(good).unwrap();
    let good_id = rules.goods[good].id.clone();

    place.buildings[farm].stock[good] = 10;
    place.buildings[farm].monthly_make.insert(good_u32, 4);
    place.buildings[farm]
        .recipe_state
        .pantry_milli
        .insert(good_id.clone(), 1_500);
    place.buildings[farm].condition.repair_reserve.insert(
        crate::building_condition::RepairSource::Building,
        BTreeMap::from([(
            good_u32,
            crate::building_condition::RepairReserveLot {
                pantry_milli: 500,
                earmarked_units: 3,
                reserved_milli: 3_500,
            },
        )]),
    );
    place.buildings[store].stock[good] = 12;
    let accounts = place.buildings[store]
        .storehouse_accounts
        .as_mut()
        .expect("storehouse fixture has accounts");
    accounts.communal[good] = 5;
    accounts.pops[0][good] = 4;
    accounts.pops[1][good] = 3;

    let mut locks = PlaceEstateLocks::default();
    locks.buildings.insert((farm, Resource::Good(good_u32)), 3);
    locks.building_made.insert((farm, good_u32), 2);
    locks.building_pantry.insert((farm, good_u32), 500);

    let full = locks.supply_view(&place, &rules).unwrap();
    // Locked farm returns Cow::Owned matching full.buildings[farm].
    let farm_view = locks.building_supply_view(&place, farm, &rules).unwrap();
    assert!(matches!(farm_view, Cow::Owned(_)));
    assert_eq!(farm_view.as_ref(), &full.buildings[farm]);
    // Unlocked storehouse returns Cow::Borrowed matching full.buildings[store].
    let store_view = locks.building_supply_view(&place, store, &rules).unwrap();
    assert!(matches!(store_view, Cow::Borrowed(_)));
    assert_eq!(store_view.as_ref(), &full.buildings[store]);

    // An invalid lock on a different building or pop must fail validation identically to supply_view.
    let mut bad_pop = locks.clone();
    bad_pop
        .personal
        .insert((0, good), place.pops[0].stock[good] + 1);
    assert!(bad_pop.supply_view(&place, &rules).is_none());
    assert!(
        bad_pop
            .building_supply_view(&place, store, &rules)
            .is_none()
    );

    // Cumulative storehouse account + communal locks exceeding physical stock must fail identically.
    place.buildings[store].stock[good] = 6;
    let mut over_store = locks;
    over_store.accounts.insert((store, 0, good), 4);
    over_store
        .buildings
        .insert((store, Resource::Good(good_u32)), 3);
    assert!(over_store.supply_view(&place, &rules).is_none());
    assert!(
        over_store
            .building_supply_view(&place, farm, &rules)
            .is_none()
    );
}

#[test]
fn building_supply_view_validates_cumulative_pantry_locks_sharing_good_id() {
    let mut rules = crate::fixtures::rules();
    let dup_index = rules.goods.len();
    let mut dup = rules.goods[0].clone();
    let shared_id = dup.id.clone();
    dup.id = shared_id.clone();
    rules.goods.push(dup);
    rules.invalidate_derived_caches();

    let mut place = crate::swap_tests::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    let other = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm]
        .recipe_state
        .pantry_milli
        .insert(shared_id, 1_000);

    // Exactly matching combined pantry balance succeeds identically for both views.
    let mut exact = PlaceEstateLocks::default();
    exact.building_pantry.insert((farm, 0), 600);
    exact
        .building_pantry
        .insert((farm, u32::try_from(dup_index).unwrap()), 400);
    let full = exact.supply_view(&place, &rules).unwrap();
    let farm_view = exact.building_supply_view(&place, farm, &rules).unwrap();
    let other_view = exact.building_supply_view(&place, other, &rules).unwrap();
    assert_eq!(farm_view.as_ref(), &full.buildings[farm]);
    assert_eq!(other_view.as_ref(), &full.buildings[other]);

    // Combined pantry locks exceeding balance reject both full and unrelated building views.
    let mut over = exact;
    over.building_pantry
        .insert((farm, u32::try_from(dup_index).unwrap()), 401);
    assert!(over.supply_view(&place, &rules).is_none());
    assert!(over.building_supply_view(&place, farm, &rules).is_none());
    assert!(over.building_supply_view(&place, other, &rules).is_none());
}
