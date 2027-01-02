//! Contract snapshot equivalence against the accepted sequential scratch resolver.

use super::*;
use crate::fixtures;
use crate::fixtures::stage_shares::{add, compare, three_pops};
use std::collections::BTreeMap;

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
    let date = ck_sim::Date {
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
