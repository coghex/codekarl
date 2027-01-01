//! A field that reopens before its harvest.

use super::*;

#[test]
fn marginal_crop_reopens_before_harvest_at_its_previous_maturity() {
    let (mut rules, mut place) = fixture(100, "oats");
    crate::tests::stock_fixture_upkeep(&rules, &mut place.buildings[0]);
    crate::fixtures::without_byproducts(&mut rules);
    rules
        .buildings
        .retain(|definition| definition.id != "other");
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.pops[0].workers = 1;
    place.pops[1].workers = 1;
    place.prices_milli.fill(1000);
    let def = rules.buildings.iter_mut().find(|d| d.id == "farm").unwrap();
    def.methods[0].jobs[0].places = 1;
    def.methods[0].annual_output = BTreeMap::from([("oats".into(), 1200)]);
    def.methods[0].made_by.clear();
    let job = def.methods[0].jobs[0].id.clone();
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1000, 0, 0, 0]);
    let building = &mut place.buildings[0];
    building.abandoned = false;
    building.heir = Some(1);
    building.wage_offers = BTreeMap::from([(job.clone(), 100_001)]);
    building.employment.fill(crate::Employment::default());
    building.employment[0].jobs.insert(job.clone(), 1);
    building.employment[0].workers = 1;
    *building.level_records[0]
        .unpaid_work
        .get_mut("oats")
        .unwrap() = Big::new(42);
    place.pops[0].employment[0] = building.employment[0].clone();
    let may = Date {
        year: 768,
        month: 5,
        day: 1,
        hour: 12,
    };
    monthly_pause_seeded(
        &rules,
        &mut place,
        may,
        &crate::FarmlandQuality::uniform(1000),
        0,
        None,
        None,
    )
    .unwrap();
    assert!(place.buildings[0].level_records[0].paused);
    assert_eq!(
        place.buildings[0].level_records[0].unpaid_work["oats"],
        Big::default()
    );
    place.buildings[0].wage_offers.insert(job.clone(), 0);
    let august = Date {
        year: 768,
        month: 8,
        day: 1,
        hour: 12,
    };
    monthly_pause_seeded(
        &rules,
        &mut place,
        august,
        &crate::FarmlandQuality::uniform(1000),
        0,
        None,
        None,
    )
    .unwrap();
    assert!(!place.buildings[0].level_records[0].paused);
    assert_eq!(place.buildings[0].level_records[0].paydays, 13);
    place.buildings[0].employment[0].jobs.insert(job, 1);
    place.buildings[0].employment[0].workers = 1;
    place.pops[0].employment[0] = place.buildings[0].employment[0].clone();
    let mut state = shipped_production_fixture(&rules);
    state.places = vec![place];
    crate::tests::prepare_test_people(&mut state.places[0]);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    let mut reset = state.clone();
    reset.places[0].buildings[0].level_records[0].paydays = 0;
    let september = Date {
        year: 768,
        month: 9,
        day: 15,
        hour: 12,
    };
    let oats = good_at(&rules, "oats");
    let mature = crate::run_daily_economy(&rules, &mut state, september).unwrap();
    let immature = crate::run_daily_economy(&rules, &mut reset, september).unwrap();
    assert_eq!(mature.produced[oats], 40, "one day of the mature harvest");
    assert_eq!(immature.produced[oats], 0, "old reset loses the harvest");
}
