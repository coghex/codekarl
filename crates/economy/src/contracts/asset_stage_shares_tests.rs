//! Contract snapshot equivalence against the accepted sequential scratch resolver.

use super::*;
use crate::{fixtures, swap_tests};
use std::collections::BTreeMap;

fn control(
    place: &crate::PlaceState,
    estates: &BTreeMap<u64, EstateHold>,
) -> Option<PlaceAssetStage> {
    // The accepted implementation reused this one clone across all buildings,
    // including recursive prior-building resolutions by untyped storehouses.
    let mut resolved = place.clone();
    PlaceAssetStage::snapshot_with_weights(place, estates, |index| {
        crate::resolve_owner_shares(&mut resolved, index).ok()
    })
}

fn compare(
    place: &crate::PlaceState,
    estates: &BTreeMap<u64, EstateHold>,
) -> Option<PlaceAssetStage> {
    let before = place.clone();
    let expected = control(place, estates);
    let actual = PlaceAssetStage::snapshot_with_estates(place, estates);
    assert_eq!(actual, expected);
    assert_eq!(place, &before);
    if estates.is_empty() {
        assert_eq!(PlaceAssetStage::snapshot(place), expected);
    }
    actual
}

fn three_pops(rules: &crate::Rules) -> crate::PlaceState {
    let mut place = fixtures::place(rules, 3);
    place.id = "ownership".into();
    for (index, (pop, workers)) in place.pops.iter_mut().zip([10, 6, 0]).enumerate() {
        pop.id = index as u64 + 11;
        pop.workers = workers;
        pop.dependents = 0;
    }
    place.pops[2].kind = "noble".into();
    place
}

fn add(rules: &crate::Rules, place: &mut crate::PlaceState, kind: &str) -> usize {
    swap_tests::add_building(rules, place, kind, 1)
}

#[test]
fn ck631_ruins_and_chained_storehouses() {
    let rules = fixtures::rules();
    let mut place = three_pops(&rules);
    let ruin = add(&rules, &mut place, "farm");
    place.buildings[ruin].condition.ruins_only = true;
    place.buildings[ruin].condition.ruin_owners = BTreeMap::from([(0, 1), (1, 2), (2, 999)]);
    place.buildings[ruin].opening_owner = Some(1);
    place.buildings[ruin].paused_owners = BTreeMap::from([(1, 1000)]);
    place.buildings[ruin].heir = Some(1);
    let first = add(&rules, &mut place, "storehouse");
    let second = add(&rules, &mut place, "storehouse");
    let actual = compare(&place, &BTreeMap::new()).unwrap();
    assert_eq!(actual.shares[ruin], [333, 667, 0]);
    assert_eq!(actual.shares[first], [625, 375, 0]);
    assert_eq!(actual.shares[second], [625, 375, 0]);
    // Changing the older read-only entry would change market ownership and
    // other paths unrelated to contract snapshots.
    for building in [ruin, first, second] {
        assert_eq!(
            crate::owner_shares_readonly(&place, building).unwrap(),
            (vec![0, 1000, 0], false)
        );
    }

    // No living ruin owner stays zero even with a live opening, paused or heir
    // claim. With no earlier owner, both storehouses remain without raw shares.
    place.buildings[ruin].condition.ruin_owners = BTreeMap::from([(2, 1000)]);
    let empty = compare(&place, &BTreeMap::new()).unwrap();
    assert_eq!(empty.shares, vec![vec![0; 3]; 3]);

    // Abandoned takes precedence even when living ruin owners are present.
    place.buildings[ruin].condition.ruin_owners = BTreeMap::from([(0, 1000)]);
    place.buildings[ruin].abandoned = true;
    assert_eq!(
        compare(&place, &BTreeMap::new()).unwrap().shares,
        empty.shares
    );
}

#[test]
fn ck631_repeated_claims_and_fallback_ties() {
    let rules = fixtures::rules();
    let mut place = three_pops(&rules);
    let b0 = add(&rules, &mut place, "farm");
    place.buildings[b0].opening_owner = Some(0);
    let b1 = add(&rules, &mut place, "farm");
    place.buildings[b1].opening_owner = Some(1);
    place.buildings[b1].paused_owners = BTreeMap::from([(1, 1000)]);
    place.buildings[b1].employment[0].workers = 4;
    let b2 = add(&rules, &mut place, "farm");
    place.buildings[b2].opening_owner = Some(2);
    place.buildings[b2].paused_owners = BTreeMap::from([(0, 3), (1, 5), (2, 2)]);
    let b3 = add(&rules, &mut place, "farm");
    place.buildings[b3].paused_owners = BTreeMap::from([(2, 1000)]);
    place.buildings[b3].heir = Some(1);
    let b4 = add(&rules, &mut place, "demesne");
    place.buildings[b4].heir = Some(2);
    place.buildings[b4].employment[0].workers = 4;
    place.buildings[b4].employment[1].workers = 4;
    let b5 = add(&rules, &mut place, "demesne");
    place.buildings[b5].heir = Some(2);
    let typed = add(&rules, &mut place, "storehouse");
    place.buildings[typed].storage = Some(crate::StorageIdentity {
        owner_type: "religious".into(),
    });
    place.buildings[typed].owner_type = Some("peasant".into());
    let owner_type = add(&rules, &mut place, "farm");
    place.buildings[owner_type].owner_type = Some("peasant".into());
    let first = add(&rules, &mut place, "storehouse");
    let second = add(&rules, &mut place, "storehouse");

    let stage = compare(&place, &BTreeMap::new()).unwrap();
    assert_eq!(stage.shares[b0], [1000, 0, 0]);
    assert_eq!(stage.shares[b1], [1000, 0, 0]);
    assert_eq!(stage.shares[b2], [375, 625, 0]);
    assert_eq!(stage.shares[b3], [0, 1000, 0]);
    assert_eq!(stage.shares[b4], [1000, 0, 0]);
    assert_eq!(stage.shares[b5], [0, 0, 0]);
    assert_eq!(stage.shares[typed], [0, 1000, 0]);
    assert_eq!(stage.shares[owner_type], [1000, 0, 0]);
    assert_eq!(stage.shares[first], [625, 375, 0]);
    assert_eq!(stage.shares[second], [625, 375, 0]);
}

#[test]
fn ck631_estate_weights_reserves_herds_and_private_accounts() {
    let rules = fixtures::rules();
    let oats = fixtures::good(&rules, "oats");
    let good = u32::try_from(oats).unwrap();
    let mut place = three_pops(&rules);
    let farm = add(&rules, &mut place, "farm");
    place.buildings[farm].paused_owners = BTreeMap::from([(0, 300), (1, 700)]);
    place.buildings[farm].stock[oats] = 40;
    place.buildings[farm].herds = vec![7, 0];
    place.buildings[farm]
        .condition
        .repair_reserve
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            good,
            crate::building_condition::RepairReserveLot::new(4000, 0, 40).unwrap(),
        );
    let house = swap_tests::storehouse(&rules, &mut place);
    place.buildings[house].stock[oats] = 20;
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[0][oats] = 20;
    let second = add(&rules, &mut place, "storehouse");
    let empty = BTreeMap::new();
    assert!(compare(&place, &empty).is_some());
    let mut estates = BTreeMap::from([(
        place.pops[0].id,
        EstateHold {
            pop: place.pops[0].id,
            place: place.id.clone(),
            owner_shares: BTreeMap::from([(0, 250)]),
            ..EstateHold::default()
        },
    )]);
    let stage = compare(&place, &estates).unwrap();
    assert_eq!(stage.shares[farm], [0, 750, 0]);
    assert_eq!(stage.totals[farm], 1000);
    assert_eq!(stage.shares[house], [625, 375, 0]);
    assert_eq!(stage.shares[second], [625, 375, 0]);
    assert_eq!(stage.allowances.remaining(1, 0, Resource::Good(good)), 27);
    assert_eq!(stage.allowances.remaining(1, 0, Resource::Herd(0)), 5);
    assert_eq!(stage.allowances.0.get(&(1, 0, Resource::Herd(1))), Some(&0));
    assert!(
        stage
            .allowances
            .0
            .keys()
            .all(|(_, slot, _)| *slot != u32::try_from(house).unwrap())
    );
    let supper = stage.remaining_for_supper(&place).unwrap();
    assert_eq!(
        supper.remaining(place.pops[1].id, 0, Resource::Good(good)),
        27
    );

    estates
        .get_mut(&place.pops[0].id)
        .unwrap()
        .owner_shares
        .insert(0, 1000);
    let spent = compare(&place, &estates).unwrap();
    assert_eq!(spent.shares[farm], [0, 0, 0]);
    assert_eq!(spent.totals[farm], 1000);
    assert_eq!(spent.shares[second], [625, 375, 0]);
    assert!(spent.allowances.0.keys().all(|(_, slot, _)| *slot != 0));
    estates
        .get_mut(&place.pops[0].id)
        .unwrap()
        .owner_shares
        .insert(0, 1001);
    assert!(compare(&place, &estates).is_none());
}

#[test]
fn ck631_dimension_and_overflow_boundaries() {
    let rules = fixtures::rules();
    let mut place = three_pops(&rules);
    let b = add(&rules, &mut place, "farm");
    place.buildings[b].employment.clear();
    assert!(compare(&place, &BTreeMap::new()).is_none());
    place.buildings[b].opening_owner = Some(0);
    assert!(compare(&place, &BTreeMap::new()).is_some());
    place.buildings[b].opening_owner = None;
    place.buildings[b].paused_owners = BTreeMap::from([(1, 1000)]);
    assert!(compare(&place, &BTreeMap::new()).is_some());
    place.buildings[b].paused_owners.clear();
    place.buildings[b].owner_type = Some("peasant".into());
    assert!(compare(&place, &BTreeMap::new()).is_some());
    place.buildings[b].owner_type = Some("noble".into());
    assert!(compare(&place, &BTreeMap::new()).is_none());
    place.buildings[b].storage = Some(crate::StorageIdentity {
        owner_type: "invalid".into(),
    });
    assert!(compare(&place, &BTreeMap::new()).is_none());
    place.buildings[b].heir = Some(1);
    assert!(compare(&place, &BTreeMap::new()).is_some());

    let oats = fixtures::good(&rules, "oats");
    place.buildings[b]
        .condition
        .repair_reserve
        .entry(crate::building_condition::RepairSource::Building)
        .or_default()
        .insert(
            u32::try_from(oats).unwrap(),
            crate::building_condition::RepairReserveLot::new(1000, 0, 1).unwrap(),
        );
    assert!(compare(&place, &BTreeMap::new()).is_none());
    place.buildings[b].abandoned = true;
    assert!(compare(&place, &BTreeMap::new()).is_some());
    place.pops[0].workers = u64::MAX;
    place.pops[0].dependents = 1;
    assert!(compare(&place, &BTreeMap::new()).is_none());
    place.buildings.clear();
    assert!(compare(&place, &BTreeMap::new()).is_some());
}

#[test]
fn ck631_invalid_snapshot_rolls_back_contract_stage() {
    let rules = fixtures::rules();
    let mut place = three_pops(&rules);
    let b = add(&rules, &mut place, "farm");
    place.buildings[b].storage = Some(crate::StorageIdentity {
        owner_type: "invalid".into(),
    });
    assert!(compare(&place, &BTreeMap::new()).is_none());
    let id = place.id.clone();
    let mut state = fixtures::world(vec![place]);
    state.contracts.estates.insert(
        99,
        EstateHold {
            pop: 99,
            place: id,
            ..EstateHold::default()
        },
    );
    let before = state.clone();
    let date = crate::Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 12,
    };
    let now = ck_sim::GameTime::from_date(date).unwrap().hours();
    let error = crate::contracts::run_noon_stage_traced_with_stages(
        &rules,
        &mut state,
        date,
        &BTreeMap::new(),
        now,
    )
    .unwrap_err();
    assert_eq!(error.entry, "contracts.stage");
    assert_eq!(error.problem, "invalid contract world");
    assert_eq!(state, before);
}
