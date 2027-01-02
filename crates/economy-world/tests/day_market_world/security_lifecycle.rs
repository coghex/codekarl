//! Whole-day security lifecycle tests (moved from `ck-economy` in CK-924).

use super::security_support::{
    basic_world, clientship_kind, date, make_contract, set_pop_people, shipped_rules,
};
use super::*;

#[test]
fn monthly_pass_samples_status_before_security_in_the_same_snapshot() {
    let mut rules = shipped_rules();
    rules
        .contract_kinds
        .retain(|kind| kind.id != "base_clientship");
    rules
        .contract_kinds
        .push(clientship_kind("base_clientship", 250, None, None));
    let mut state = basic_world(&rules, 2);
    state.places[0].pops[0].kind = "peasant".to_owned();
    state.places[0].pops[1].kind = "noble".to_owned();
    set_pop_people(&mut state.places[0].pops[0], 60, 40);
    set_pop_people(&mut state.places[0].pops[1], 10, 0);
    // Set stale status_pm = 0 on the noble, but give the noble 100% luxuries (1000‰ -> 10% share = 100‰ status -> +1 strength!).
    state.places[0].pops[1].consumption.status = None;
    state.places[0].pops[1].consumption.status_pm = 0;
    state.places[0].pops[1].consumption.luxuries_pm = 1000;
    let client = state.places[0].pops[0].id;
    let lord = state.places[0].pops[1].id;
    state
        .contracts
        .insert(make_contract(
            0,
            "base_clientship",
            lord,
            client,
            date(768, 10, 1),
        ))
        .unwrap();

    run_daily_economy(&rules, &mut state, date(768, 11, 1)).unwrap();
    // Gaelic noble with 100% luxuries gets status_pm = 100 in pass 1a -> protector strength = +10‰ -> security = 500 + 250 + 10 = 760‰!
    assert_eq!(state.places[0].pops[1].consumption.status_pm, 100);
    assert_eq!(state.places[0].pops[0].consumption.security_pm, 760);
}
