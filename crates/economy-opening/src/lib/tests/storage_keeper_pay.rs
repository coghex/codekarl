//! Tests for storage keeper pay.

use super::*;
use ck_economy_consumption::storage_keeper_claims;

#[test]
fn keeper_claims_prorate_each_pop_then_split_and_omit_self_payment() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    let pops = &state.places[0].pops[..2];
    let row = StorageStart {
        kind: "barn".into(),
        levels: 2,
        owner_type: "peasant".into(),
        method: "timber_wattle".into(),
    };
    let mut barn = opening_storage(&rules, pops, &row, "fixture", 0).unwrap();
    assert!(barn.employment[0].add_sex_job("keepers", population::Sex::Man, 1));
    assert!(barn.employment[1].add_sex_job("keepers", population::Sex::Man, 1));
    barn.wage_offers.insert("keepers".into(), 40_000);
    assert_eq!(
        storage_keeper_claims(&rules, &barn, &[750, 250], &[0, 0], 30).unwrap(),
        [vec![0, 30_000], vec![10_000, 0]]
    );
    assert_eq!(
        storage_keeper_claims(&rules, &barn, &[750, 250], &[0, 15], 30).unwrap(),
        [vec![0, 15_000], vec![10_000, 0]]
    );
    let worked = BTreeMap::from([
        ((9, 0, "keepers".to_owned()), 30_000_000),
        ((9, 1, "keepers".to_owned()), 15_000_000),
    ]);
    assert_eq!(
        storage_keeper_claims_with_days(&rules, &barn, &[750, 250], &[], 30, Some((9, &worked)))
            .unwrap(),
        [vec![0, 15_000], vec![10_000, 0]]
    );
    assert!(storage_keeper_claims(&rules, &barn, &[750, 251], &[], 30).is_err());
}
