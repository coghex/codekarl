//! Whole days: herd seeding.

use super::*;

#[test]
fn an_absent_pig_herd_has_no_births() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let pig = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "pigs")
        .unwrap();
    state.places[0].buildings[0].herds[pig] = 0;
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(ledger.herd_births[pig], 0);
    assert_eq!(state.places[0].buildings[0].herds[pig], 0);
}

#[test]
fn horses_breed_and_die_without_automatic_hides() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "demesne")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("horses"))
        .unwrap();
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops[0].kind = "noble".into();
    let building = &mut place.buildings[0];
    building.kind = "demesne".into();
    building.levels = 1;
    building.units = 1;
    building.method_levels = vec![0; def.methods.len()];
    building.method_levels[method] = 1;
    building.herds = vec![0, 0, 0, 4];
    building.employment.fill(Employment::default());
    building.employment[0] = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("herder".into(), 2)]),
        workers: 2,
        labour: BTreeMap::new(),
    };
    place.pops[0].employment[0] = building.employment[0].clone();
    sync_levels(&rules, building);
    let mut births = 0;
    let mut deaths = 0;
    for year in 768..788 {
        for month in 1..=12 {
            let before = state.places[0].buildings[0].herds[3];
            let ledger = run_closing_payday(
                &rules,
                &mut state,
                Date {
                    year,
                    month,
                    day: 1,
                    hour: 12,
                },
            )
            .unwrap();
            births += ledger.herd_births[3];
            deaths += ledger.herd_deaths[3];
            assert_eq!(ledger.herd_slaughter[3], 0);
            assert_eq!(ledger.produced[good_at(&rules, "hides")], 0);
            assert_eq!(
                before + ledger.herd_births[3],
                state.places[0].buildings[0].herds[3] + ledger.herd_deaths[3]
            );
        }
    }
    assert!(births > 0 && deaths > 0);
}
