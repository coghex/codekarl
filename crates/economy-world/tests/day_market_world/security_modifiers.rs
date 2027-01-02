//! Whole-day security modifier tests (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy_world::security;

use super::security_support::{
    basic_world, clientship_kind, date, make_contract, shipped_rules, status_sample,
};
use super::*;

#[test]
fn default_value_clamping_and_same_day_invariance() {
    let mut rules = shipped_rules();
    rules
        .contract_kinds
        .retain(|kind| kind.id != "base_clientship");
    rules
        .contract_kinds
        .push(clientship_kind("base_clientship", 250, None, None));
    let mut state = basic_world(&rules, 1);
    security::sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    let pop = &state.places[0].pops[0];
    assert_eq!(pop.consumption.security_pm, 500);
    let snap = pop.consumption.security.as_ref().unwrap();
    assert_eq!(snap.security_pm, 500);
    assert_eq!(snap.wanted_pm, 600);
    assert!(snap.modifiers.is_empty());

    // Clamping at 0 and 100 (1000‰).
    let low = security::Snapshot::from_modifiers(
        600,
        vec![
            security::Modifier {
                source: security::ModifierSource::Violence,
                amount_pm: -250,
            },
            security::Modifier {
                source: security::ModifierSource::Violence,
                amount_pm: -400,
            },
        ],
    );
    assert_eq!(low.security_pm, 0);
    assert!(low.valid());
    let high = security::Snapshot::from_modifiers(
        600,
        vec![
            security::Modifier {
                source: security::ModifierSource::Retinue,
                amount_pm: 400,
            },
            security::Modifier {
                source: security::ModifierSource::HomeStrength,
                amount_pm: 300,
            },
        ],
    );
    assert_eq!(high.security_pm, 1000);
    assert!(high.valid());

    // Computed on the 1st's snapshot and unchanged by events later that day (e.g. a homicide or
    // adding a protector or growing above 1,000 people on day 1 after the snapshot).
    let mut daily_state = basic_world(&rules, 2);
    daily_state.places[0].pops[1].kind = "noble".to_owned();
    daily_state.places[0].pops[1].consumption.status = Some(status_sample(800, 900));
    daily_state.places[0].pops[1].consumption.status_pm = 800;
    run_daily_economy(&rules, &mut daily_state, date(768, 11, 1)).unwrap();
    let after_day_1 = daily_state.places[0].pops[0].consumption.security.clone();
    assert_eq!(daily_state.places[0].pops[0].consumption.security_pm, 500);

    // Events later on the 1st (or on day 2) do not rewrite the month's snapshot until the next 1st.
    let lord_id = daily_state.places[0].pops[1].id;
    let client_id = daily_state.places[0].pops[0].id;
    let contract = make_contract(1, "base_clientship", lord_id, client_id, date(768, 11, 1));
    daily_state.contracts.records.insert(1, contract);
    assert!(daily_state.places[0].security.violence.record_homicide());
    run_daily_economy(&rules, &mut daily_state, date(768, 11, 2)).unwrap();
    assert_eq!(
        daily_state.places[0].pops[0].consumption.security, after_day_1,
        "protection or violence changes after the 1st's snapshot do not alter that month's value"
    );
}
