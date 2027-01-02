//! Whole-day herd work test (moved from `ck-economy` in CK-924).

use std::collections::BTreeMap;

use ck_economy_consumption::internal::testing::butcher_emergency;

use super::*;

#[test]
fn an_unstaffed_butcher_does_not_stop_a_hungry_owner_slaughtering() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
        pop.stock.fill(0);
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    place.pops[0].kind = "noble".into();
    place.pops[0].consumption.necessities_pm = 200;
    let farm = &mut place.buildings[0];
    farm.kind = "demesne".into();
    farm.levels = 1;
    farm.method_levels = vec![1];
    farm.production_carries = vec![vec![0; rules.goods.len()]];
    farm.herds = vec![0, 2, 0, 0];
    farm.employment = vec![Employment::default(); place.pops.len()];
    farm.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("steward".into(), 1)]),
        workers: 1,
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[0] = farm.employment[0].clone();
    sync_levels(&rules, farm);
    let month = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(month.herd_births[1], 0);
    assert_eq!(month.herd_slaughter[1], 0);
    assert_eq!(state.places[0].buildings[0].herds[1], 2);
    let mut daily = DailyConsumptionLedger {
        butchered: vec![0; rules.goods.len()],
        lost: vec![0; rules.goods.len()],
        herd_slaughter: vec![0; rules.herd_species.len()],
        ..DailyConsumptionLedger::default()
    };
    butcher_emergency(&rules, &mut state.places[0], 0, u128::MAX, &mut daily).unwrap();
    assert_eq!(daily.herd_slaughter[1], 2);
    // CK-518 r27 §4.6 yields 117 units of fresh pork per pig.
    assert_eq!(daily.butchered[good_at(&rules, "pork")], 234);
    assert_eq!(state.places[0].buildings[0].herds[1], 0);
}
