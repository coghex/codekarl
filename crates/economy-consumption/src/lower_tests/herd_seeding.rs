//! Tests for herd seeding.

use crate::DailyConsumptionLedger;
use crate::food_draw::{butcher_emergency, held_hunger};
use ck_economy::fixtures::{flatten_pasture, shipped_production_fixture, shipped_rules};

#[test]
fn starving_demesne_never_butchers_horses_even_when_floor_is_waived() {
    let mut rules = shipped_rules();
    for (necessities, expected_herds, expected_slaughter) in [
        (400, [0, 0, 0, 6], [24, 16, 14, 0]),
        (200, [0, 0, 0, 6], [24, 16, 14, 0]),
    ] {
        flatten_pasture(&mut rules);
        let mut state = shipped_production_fixture(&rules);
        let place = &mut state.places[0];
        let building = &mut place.buildings[0];
        building.kind = "demesne".into();
        building.levels = 2;
        building.method_levels = vec![2];
        building.herds = vec![24, 16, 14, 6];
        place.pops[0].workers = 100_000;
        place.pops[0].consumption.necessities_pm = necessities;
        place.pops[0].consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        let mut ledger = DailyConsumptionLedger {
            butchered: vec![0; rules.goods.len()],
            lost: vec![0; rules.goods.len()],
            herd_slaughter: vec![0; rules.herd_species.len()],
            ..DailyConsumptionLedger::default()
        };
        let threshold = u128::MAX;
        butcher_emergency(&rules, place, 0, threshold, &mut ledger).unwrap();
        assert!(held_hunger(&rules, &place.pops[0]).unwrap() < threshold);
        assert_eq!(place.buildings[0].herds, expected_herds);
        assert_eq!(ledger.herd_slaughter, expected_slaughter);
    }
}
