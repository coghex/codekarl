//! Parity of the noon paths after the month's hiring has changed who owns a farm (CK-744, CK-745).

use std::collections::BTreeMap;

use ck_economy::internal::testing::set_supper_last_completed;
use ck_economy_market::fixtures::noon_parity::{
    assert_noon_and_supper_match_unoptimized, roomy_rules, set_men_pop, verify_p4_read_parity,
};
use ck_economy_world::fixtures::sync_levels;
use place_hiring::{FillInputs, fill_places};
use population::{Population, Sex};

use super::*;

#[test]
fn batch19_changed_staffing_rebuilds_ownership_and_preserves_p4_p5_parity() {
    let mut rules = roomy_rules(20, 80);
    hire_kinds(&mut rules, "lumber_camp", &["peasant", "labourer"]);
    let oats = good(&rules, "oats");
    let mut place = place(&rules, 2);
    place.id = "zeta".to_owned();
    set_men_pop(&mut place.pops[0], 1, "peasant", 135);
    set_men_pop(&mut place.pops[1], 2, "peasant", 15);

    let farm = add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[0] = 1;
    sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 100_000);
    assert!(place.buildings[farm].employment[0].add_sex_job("peasant_labour", Sex::Man, 61));
    assert!(place.buildings[farm].employment[1].add_sex_job("peasant_labour", Sex::Man, 9));
    place.pops[0].employment[farm] = place.buildings[farm].employment[0].clone();
    place.pops[1].employment[farm] = place.buildings[farm].employment[1].clone();
    place.buildings[farm].stock[oats] = 1_000;

    let camp = add_building(&rules, &mut place, "lumber_camp", 1);
    place.buildings[camp].method_levels[0] = 1;
    sync_levels(&rules, &mut place.buildings[camp]);
    place.buildings[camp]
        .wage_offers
        .insert("fellers".into(), 100_000);
    place.buildings[camp].owner_type = Some("peasant".into());
    place.buildings[camp].stock[oats] = 500;

    verify_p4_read_parity(&rules, &place);
    let camp_before = resolved_owner_shares_readonly(&place, camp).unwrap().0;
    let farm_before = resolved_owner_shares_readonly(&place, farm).unwrap().0;

    let mut state = world(vec![place]);
    let yesterday = Date {
        year: 768,
        month: 10,
        day: 8,
        hour: 18,
    };
    set_supper_last_completed(
        &mut state,
        Some(GameTime::from_date(yesterday).unwrap().hours()),
    );
    state.next_pop_serial = 3;

    // Hiring fills both farm (worker-owned) and camp (type-owned) across the two peasant
    // households, shifting farm ownership shares from [871, 129] while keeping camp at [900, 100].
    let named = BTreeMap::from([(
        state.places[0].id.clone(),
        vec![Population::default(); state.places[0].pops.len()],
    )]);
    let fill = FillInputs {
        named: &named,
        nearby: &BTreeMap::new(),
        degree_hours: &BTreeMap::new(),
        placement: None,
    };
    fill_places(&rules, &mut state, &fill).unwrap();

    let updated = &state.places[0];
    assert!(updated.buildings[camp].employment[0].workers > 0);
    assert!(updated.buildings[camp].employment[1].workers > 0);
    assert!(updated.buildings[farm].employment[0].workers > 61);
    assert_eq!(camp_before, vec![900, 100]);
    assert_eq!(farm_before, vec![871, 129]);
    assert_eq!(
        resolved_owner_shares_readonly(updated, camp).unwrap().0,
        vec![900, 100]
    );
    assert_ne!(
        resolved_owner_shares_readonly(updated, farm).unwrap().0,
        farm_before
    );
    verify_p4_read_parity(&rules, updated);

    let noon_date = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 12,
    };
    for threads in [1, 8] {
        assert_noon_and_supper_match_unoptimized(&rules, &state, noon_date, threads);
    }
}
