use super::*;

/// Test 1: by the game's ordinary noon a pile that stood paused resumes on the 1st. Its owner's people come at once though the pile
/// offers less than their least pay, and burn from the 2nd. A wright's workshop that did not resume takes one, as before.
#[test]
fn ck713_the_owners_are_back_on_the_first_and_burn_from_the_second() {
    let mut rules = shipped();
    for kind in ["charcoal_pile", "wright"] {
        hire_kinds(&mut rules, kind, &["peasant", "labourer"]);
    }
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    let pops = place.pops.len();
    place.buildings = ["charcoal_pile", "wright"]
        .map(|kind| craft_workshop(&rules, pops, kind, 1, None).unwrap())
        .into();
    for (pop, workers) in place.pops.iter_mut().zip([5, 0, 0]) {
        pop.workers = workers;
        pop.dependents = 1;
        pop.consumption.food_part_pm = 1000;
        pop.stock[good(&rules, "oats")] = 1000;
        pop.employment = vec![Employment::default(); 2];
    }
    let (hardwood, charcoal, beams) = (
        good(&rules, "hardwood"),
        good(&rules, "charcoal"),
        good(&rules, "hewn_timber_hard"),
    );
    for building in &mut place.buildings {
        building.stock[hardwood] = 5000;
        building.paused_owners = BTreeMap::from([(0, 1000)]);
    }
    place.buildings[0].level_records[0].paused = true;
    prepare_test_people(place);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    // A sack brings hardly more than its wood costs, and a beam much more.
    let prices = &mut state.places[0].prices_milli;
    prices[hardwood] = 10_000;
    prices[charcoal] = 14_000;
    prices[beams] *= 4;
    let noon = |state: &mut EconomyState, day| {
        let date = Date {
            month: 12,
            ..at(day, 12)
        };
        run_daily_economy(&rules, state, date).unwrap()
    };
    let mut again = state.clone();
    let first = noon(&mut state, 1);
    let place = &state.places[0];
    assert!(!place.buildings[0].level_records[0].paused);
    assert_eq!(workers(place, 0, "colliers"), [4, 0, 0]);
    assert_eq!(workers(place, 1, "wrights"), [1, 0, 0]);
    assert_eq!(first.produced[charcoal], 0);
    let least =
        wages::pop_minimum_wage(&rules, &place.prices_milli, &place.pops[0], "peasant").unwrap();
    let offer = place.buildings[0].wage_offers["colliers"];
    assert!(offer < least, "the pile offers {offer}, least pay {least}");
    // Test 7: no mark outlives the noon, and the same noon again gives the same.
    assert!(place.buildings.iter().all(|building| !building.resumed));
    noon(&mut again, 1);
    assert_eq!(state, again);
    assert!(noon(&mut state, 2).produced[charcoal] > 0);
}
