//! Tests for owner shares readonly.

use super::*;

fn assert_matches_resolve(place: &PlaceState, b: usize) {
    let mut cloned = place.clone();
    let expected = resolve_owner_shares(&mut cloned, b);
    let actual = owner_shares_readonly(place, b);
    match (actual, expected) {
        (Ok((shares, abandoned)), Ok(exp_shares)) => {
            assert_eq!(shares, exp_shares, "shares mismatch on building {b}");
            assert_eq!(
                abandoned, cloned.buildings[b].abandoned,
                "abandoned mismatch on building {b}"
            );
        }
        (Err(a), Err(e)) => assert_eq!(a.to_string(), e.to_string()),
        (a, e) => panic!("mismatch on building {b}: actual={a:?}, expected={e:?}"),
    }
}

#[test]
fn owner_shares_readonly_matches_resolve_across_all_branches() {
    let rules = fixtures::rules();
    let mut place = fixtures::place(&rules, 3);
    place.pops[0].kind = "peasant".into();
    place.pops[0].workers = 10;
    place.pops[1].kind = "clergy".into();
    place.pops[1].workers = 6;
    place.pops[2].kind = "noble".into();
    place.pops[2].workers = 0; // dead pop
    place.pops[2].dependents = 0;

    // 0: already abandoned
    let b0 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b0].abandoned = true;
    // 1: dead heir -> falls back to employment / newly abandoned
    let b1 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b1].heir = Some(2);
    // 2: live heir
    let b2 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b2].heir = Some(1);
    // 3: opening_owner live & unstaffed
    let b3 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b3].opening_owner = Some(0);
    // 4: opening_owner staffed -> falls through
    let b4 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b4].opening_owner = Some(1);
    place.buildings[b4].employment[0].workers = 4;
    // 5: opening_owner dead -> falls through
    let b5 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b5].opening_owner = Some(2);
    // 6: retained paused_owners (mix of live and dead pops)
    let b6 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b6].paused_owners = BTreeMap::from([(0, 300), (1, 500), (2, 200)]);
    // 7: retained paused_owners all dead -> falls through
    let b7 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b7].paused_owners = BTreeMap::from([(2, 1000)]);
    // 8: storage_owner_weights
    let b8 = swap_tests::add_building(&rules, &mut place, "storehouse", 1);
    place.buildings[b8].storage = Some(StorageIdentity {
        owner_type: "religious".into(),
    });
    // 9: owner_type_weights
    let b9 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b9].owner_type = Some("peasant".into());
    // 10: fallback heir selection (demesne with no living nobles -> zero initial owner weights,
    // so resolver falls through to fallback heir selection on staffed pop 1).
    let b10 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b10].kind = "demesne".into();
    place.buildings[b10].employment[1].workers = 3;
    // 11: newly abandoned (demesne with no living nobles and no workers).
    let b11 = swap_tests::add_building(&rules, &mut place, "farm", 1);
    place.buildings[b11].kind = "demesne".into();
    // 12: storehouse referencing all prior buildings 0..12
    let b12 = swap_tests::add_building(&rules, &mut place, "storehouse", 1);
    place.buildings[b12].storage = None;

    // Confirm b10 truly exercises fallback heir selection and b11 truly exercises abandonment.
    let mut probe = place.clone();
    assert_eq!(
        resolve_owner_shares(&mut probe, b10).unwrap(),
        vec![0, 1000, 0]
    );
    assert_eq!(probe.buildings[b10].heir, Some(1));
    assert!(!probe.buildings[b10].abandoned);
    assert_eq!(
        resolve_owner_shares(&mut probe, b11).unwrap(),
        vec![0, 0, 0]
    );
    assert!(probe.buildings[b11].abandoned);

    for b in 0..=b12 {
        assert_matches_resolve(&place, b);
    }
    // Out-of-range error parity.
    assert_matches_resolve(&place, b12 + 1);
    // Employment dimension mismatch error parity.
    let mut bad = place.clone();
    bad.buildings[b11].employment.pop();
    assert_matches_resolve(&bad, b11);
}
