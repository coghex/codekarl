//! Places and rules that the tests of more than one crate share (from `owner_shares.rs`).

use crate::fixtures::indebted_monastery::indebted_monastery;
use crate::rules_data::missing_data;
use ck_economy::fixtures::indebted_monastery::{FARM, MONASTERY};
use ck_economy::{DataError, EconomyState, Rules, StorageIdentity, contracts};
use ck_economy_herds_upkeep::building_condition;
use std::collections::BTreeMap;

/// The step that takes the last monk is refused at the storehouse, whose owner type is unknown once its heir, the monk, is gone, and
/// leaves the state as it was. With a known owner type it succeeds and the labourers inherit the monastery, so the refusal came after
/// that change. The monk is owed for work on the farm and the monastery holds a repair reserve, so both have to be put back.
pub fn assert_late_refusal_rolls_back(
    step: impl Fn(&Rules, &mut EconomyState) -> Result<(), DataError>,
) {
    let (rules, mut state) = indebted_monastery("clergy", 1, 0);
    for id in [1, 2] {
        state
            .contracts
            .credit
            .insert(id, contracts::Credit::new(500).unwrap());
    }
    let place = &mut state.places[0];
    place.buildings[FARM].wage_arrears.insert(1, 42);
    place.buildings[FARM].wage_current.insert(1, 7);
    place.trade.worked_days_millionths = BTreeMap::from([
        ((0, 1, "peasant_labour".to_owned()), 12_000_000),
        ((1, 2, "fishers".to_owned()), 3_000_000),
    ]);
    place.buildings[MONASTERY].stock[0] = 4;
    place.buildings[MONASTERY].condition.repair_reserve = BTreeMap::from([(
        building_condition::RepairSource::Building,
        BTreeMap::from([(
            0,
            building_condition::RepairReserveLot::new(3400, 0, 4).unwrap(),
        )]),
    )]);
    let storehouse = MONASTERY + 1;
    place.buildings[storehouse].heir = Some(1);
    place.buildings[storehouse].storage = Some(StorageIdentity {
        owner_type: "nobody".into(),
    });
    let before = state.clone();
    assert_eq!(
        step(&rules, &mut state).unwrap_err(),
        missing_data("ownership.storage".into(), "unknown storage owner type")
    );
    assert_eq!(state, before);
    state.places[0].buildings[storehouse].storage = Some(StorageIdentity {
        owner_type: "peasant".into(),
    });
    step(&rules, &mut state).unwrap();
    let monastery = &state.places[0].buildings[MONASTERY];
    assert_eq!(monastery.heir, Some(2));
    assert!(monastery.wage_arrears.is_empty());
}
