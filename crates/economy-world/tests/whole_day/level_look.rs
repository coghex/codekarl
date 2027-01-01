//! Whole days: level look.

use super::*;

#[test]
fn the_last_herding_level_leaves_a_roomless_herd_without_automatic_products() {
    let mut rules = level_rules();
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 0;
    rules.herd_species[cattle].deaths_pm_year = 0;
    let farm = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    let mut state = shipped_production_fixture(&rules);
    farm_with(
        &rules,
        &mut state,
        vec![level(
            0,
            u32::try_from(method).unwrap(),
            Some("pasture"),
            13,
        )],
    );
    state.places[0].buildings[0].herds.fill(0);
    state.places[0].buildings[0].herds[cattle] = 10;
    assert!(herd_rooms(&rules, &state.places[0].buildings[0]).unwrap()[cattle].unwrap() > 0);
    farm_with(&rules, &mut state, vec![level(0, 1, None, 13)]);
    assert_eq!(
        herd_rooms(&rules, &state.places[0].buildings[0]).unwrap()[cattle],
        Some(0)
    );
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 7,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].buildings[0].herds[cattle], 10);
    assert_eq!(ledger.herd_slaughter[cattle], 0);
    assert_eq!(ledger.produced[good_at(&rules, "cow_milk")], 0);
}
