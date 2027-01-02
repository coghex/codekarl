//! Tests for fuel opening.

use crate::food_draw::butcher_emergency;
use crate::{DailyConsumptionLedger, initialize_cold_coverage};
use ck_economy::fixtures::{
    flatten_pasture, good_at, shipped_production_fixture, shipped_rules, sync_levels,
};
use std::collections::BTreeMap;

#[test]
fn opening_cold_coverage_uses_held_survival_fuel_before_first_noon() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(2);
    for pop in &mut place.pops {
        pop.workers = 1;
        pop.dependents = 0;
        pop.stock.fill(0);
        pop.consumption.hearth_milli = 0;
    }
    let wood = good_at(&rules, "hardwood");
    place.pops[1].stock[wood] = 1000;
    initialize_cold_coverage(&rules, &mut state, &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops[0].cold_state.cover_pm, 0);
    assert!(state.places[0].pops[1].cold_state.cover_pm > 0);
    assert_eq!(state.places[0].pops[1].stock[wood], 1000);
}

#[test]
fn fuel_and_crop_levels_do_not_add_an_emergency_breeding_floor() {
    let mut rules = shipped_rules();
    for levels in [vec![0, 0, 1, 1], vec![1, 0, 1, 0]] {
        flatten_pasture(&mut rules);
        let mut state = shipped_production_fixture(&rules);
        let place = &mut state.places[0];
        place.pops[0].consumption.necessities_pm = 400;
        place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        place.buildings[0].method_levels = levels;
        sync_levels(&rules, &mut place.buildings[0]);
        place.buildings[0].herds = vec![4, 4, 4];
        let mut ledger = DailyConsumptionLedger {
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; 3],
            ..DailyConsumptionLedger::default()
        };
        butcher_emergency(&rules, place, 0, 1_000_000, &mut ledger).unwrap();
        assert!(ledger.herd_slaughter.iter().sum::<u64>() > 0);
        for (before, (after, slaughtered)) in [4_u64; 3]
            .into_iter()
            .zip(place.buildings[0].herds.iter().zip(&ledger.herd_slaughter))
        {
            assert_eq!(before, after + slaughtered);
        }
    }
}
