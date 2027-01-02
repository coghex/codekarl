//! Places of three homes for the ownership shares of a contract stage, and the comparison with the accepted way to find them (CK-631).

use std::collections::BTreeMap;

use crate::{
    contracts::{EstateHold, PlaceAssetStage},
    fixtures,
};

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

pub fn compare(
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

pub fn three_pops(rules: &crate::Rules) -> crate::PlaceState {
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

pub fn add(rules: &crate::Rules, place: &mut crate::PlaceState, kind: &str) -> usize {
    fixtures::add_building(rules, place, kind, 1)
}
