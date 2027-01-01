//! CK-713: the owners' people are back in their building the noon a paused level resumes.

use super::*;
use population::Population;

/// A place of three households with these free men and women; each has one elder besides, so that all can own.
fn village(rules: &Rules, free: [(u64, u64); 3]) -> PlaceState {
    let mut place = place(rules, 3);
    for (pop, (men, women)) in place.pops.iter_mut().zip(free) {
        pop.cells = Population::default();
        pop.cells.men.adults = men;
        pop.cells.women.adults = women;
        pop.cells.men.elders = 1;
        pop.workers = men + women;
        pop.dependents = 1;
    }
    place
}

/// A building of one working level that stood wholly paused, with the record of its last owners, and that resumed this noon.
fn resumed(rules: &Rules, place: &mut PlaceState, kind: &str, owners: &[(u32, u64)]) -> usize {
    let index = add_building(rules, place, kind, 1);
    let building = &mut place.buildings[index];
    building.method_levels[0] = 1;
    building.paused_owners = owners.iter().copied().collect();
    building.resumed = true;
    index
}

/// Make a household peasants beside the first one's.
fn norse_peasants(place: &mut PlaceState, pop: usize) {
    place.pops[pop].kind = "peasant".into();
    place.pops[pop].culture = "norse".into();
}

/// `men` of a household at work in a job.
fn employ(place: &mut PlaceState, building: usize, pop: usize, job: &str, men: u64) {
    let entry = Employment {
        sex_jobs: BTreeMap::from([(job.to_owned(), SexCounts { men, women: 0 })]),
        jobs: BTreeMap::from([(job.to_owned(), men)]),
        workers: men,
        labour: BTreeMap::new(),
    };
    place.buildings[building].employment[pop] = entry.clone();
    place.pops[pop].employment[building] = entry;
}

/// The charcoal pile's job is for peasants alone: owners of a job's later kinds wait for the month's hiring (CK-818).
fn pile_rules() -> Rules {
    let mut rules = demography_fixture_rules();
    job(&mut rules, "charcoal_pile").pop_types = vec!["peasant".into()];
    rules
}

/// The place after the month's hiring.
fn hired(rules: &Rules, place: PlaceState, named: Vec<Population>) -> PlaceState {
    let mut economy = state_of(place);
    let input = place_hiring::FillInputs {
        named: &BTreeMap::from([("fixture".into(), named)]),
        nearby: &BTreeMap::new(),
        degree_hours: &BTreeMap::new(),
        placement: None,
    };
    place_hiring::fill_places(rules, &mut economy, &input).unwrap();
    economy.places.remove(0)
}

fn nobody() -> Vec<Population> {
    vec![Population::default(); 3]
}

/// How many of each household work in a job.
fn workers(place: &PlaceState, building: usize, job: &str) -> Vec<u64> {
    place.buildings[building]
        .employment
        .iter()
        .map(|entry| entry.jobs.get(job).copied().unwrap_or(0))
        .collect()
}

fn job<'a>(rules: &'a mut Rules, kind: &str) -> &'a mut ProductionJob {
    let building = rules.buildings.iter_mut().find(|item| item.id == kind);
    &mut building.unwrap().methods[0].jobs[0]
}

/// Test 1: by the game's ordinary noon a pile that stood paused resumes on the 1st. Its owner's people come at once though the pile
/// offers less than their least pay, and burn from the 2nd. A wright's workshop that did not resume takes one, as before.
#[test]
fn ck713_the_owners_are_back_on_the_first_and_burn_from_the_second() {
    let mut rules = fixtures::shipped();
    for kind in ["charcoal_pile", "wright"] {
        swap_tests::hire_kinds(&mut rules, kind, &["peasant", "labourer"]);
    }
    tests::flatten_pasture(&mut rules);
    let mut state = tests::shipped_production_fixture(&rules);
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
    tests::prepare_test_people(place);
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

/// Test 2: only the owner's people without work come: not the named one, not the one on a trip, not those in another job.
#[test]
fn ck713_only_the_owners_free_people_come() {
    let mut rules = pile_rules();
    rules.leave_pm = 0;
    let mut place = village(&rules, [(6, 0), (0, 0), (0, 0)]);
    let pile = resumed(&rules, &mut place, "charcoal_pile", &[(0, 1000)]);
    let farm = resumed(&rules, &mut place, "farm", &[]);
    place.buildings[farm].resumed = false;
    employ(&mut place, farm, PEASANT, "peasant_labour", 2);
    place.trade.jobs.push(Job {
        number: 1,
        pop: 0,
        kind: JobKind::Build {
            vehicle: 0,
            trip: None,
            parts: Vec::new(),
        },
        made: 0,
        need_goods: vec![],
        need_animals: vec![],
        stock: vec![],
        animals: vec![],
        fleece: BTreeMap::new(),
        conditions: herd_condition::Conditions::default(),
        hands: Some(Hands {
            pop: 0,
            count: 1,
            by_building: vec![],
            rows: vec![away::AwayRow {
                building: None,
                job: None,
                sex: population::Sex::Man,
                count: 1,
                flagged: 0,
                disease: BTreeMap::new(),
                conditions: BTreeMap::new(),
                plague: [1, 0, 0, 0],
            }],
            started: 0,
            done: 1,
            paid: vec![],
        }),
        given_up: None,
    });
    let mut named = nobody();
    named[0].men.adults = 1;
    let after = hired(&rules, place, named);
    assert_eq!(workers(&after, pile, "colliers"), [2, 0, 0]);
    assert_eq!(workers(&after, farm, "peasant_labour"), [2, 0, 0]);
}

/// Test 3: a demesne that resumes gets its hired labourers a tenth a month, as one that did not.
#[test]
fn ck713_hired_labourers_do_not_come_back_at_once() {
    let rules = pile_rules();
    let mut place = village(&rules, [(0, 0), (1, 0), (9, 0)]);
    place.pops[1].kind = "noble".into();
    let demesne = resumed(&rules, &mut place, "demesne", &[(1, 1000)]);
    place.buildings[demesne]
        .wage_offers
        .insert("field_hands".into(), 100_000_000);
    let mut ordinary = place.clone();
    ordinary.buildings[demesne].resumed = false;
    let after = hired(&rules, place, nobody());
    assert_eq!(workers(&after, demesne, "field_hands"), [0, 0, 1]);
    assert_eq!(
        workers(&hired(&rules, ordinary, nobody()), demesne, "field_hands"),
        [0, 0, 1]
    );
}

/// Test 4: two owners with 3 shares to 1. What one cannot fill in a job for men goes to the other, and the shares read before
/// anybody came hold for the building's second job too.
#[test]
fn ck713_owners_are_dealt_the_places_by_the_shares_they_had() {
    let mut rules = pile_rules();
    let mut second = job(&mut rules, "charcoal_pile").clone();
    second.id = "carriers".into();
    second.sex_target = None;
    second.sex_max = None;
    let pile = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "charcoal_pile");
    pile.unwrap().methods[0].jobs.push(second);
    let owners = [(0, 750), (2, 250)];
    let mut place = village(&rules, [(1, 3), (0, 0), (4, 0)]);
    norse_peasants(&mut place, THIRD);
    let pile = resumed(&rules, &mut place, "charcoal_pile", &owners);
    let after = hired(&rules, place, nobody());
    assert_eq!(workers(&after, pile, "colliers"), [1, 0, 3]);
    assert_eq!(workers(&after, pile, "carriers"), [3, 0, 1]);
    // The first job's one place goes to the first owner; the second owner still has its part of the next job.
    job(&mut rules, "charcoal_pile").places = 1;
    let mut place = village(&rules, [(8, 0), (0, 0), (8, 0)]);
    norse_peasants(&mut place, THIRD);
    let pile = resumed(&rules, &mut place, "charcoal_pile", &owners);
    let after = hired(&rules, place, nobody());
    assert_eq!(workers(&after, pile, "colliers"), [1, 0, 0]);
    assert_eq!(workers(&after, pile, "carriers"), [3, 0, 1]);
}

/// Test 5: the earlier of two resumed buildings is served first; and one place among three owners reaches the only one with somebody
/// free, though it was dealt none at first and the job offers less than that household's least pay.
/// Test 7: the mark goes with its building when that is removed, and without a mark nobody comes.
#[test]
fn ck713_places_go_on_to_whoever_has_somebody_free() {
    let mut rules = pile_rules();
    job(&mut rules, "charcoal_pile").places = 2;
    let mut place = village(&rules, [(3, 0), (0, 0), (0, 0)]);
    let earlier = resumed(&rules, &mut place, "charcoal_pile", &[(0, 1000)]);
    let later = resumed(&rules, &mut place, "charcoal_pile", &[(0, 1000)]);
    let mut removed = place.clone();
    let after = hired(&rules, place, nobody());
    assert_eq!(workers(&after, earlier, "colliers"), [2, 0, 0]);
    assert_eq!(workers(&after, later, "colliers"), [1, 0, 0]);
    removed.buildings[later].resumed = false;
    removed.buildings.remove(earlier);
    for pop in &mut removed.pops {
        pop.employment.remove(earlier);
    }
    let after = hired(&rules, removed, nobody());
    assert_eq!(workers(&after, 0, "colliers"), [0, 0, 0]);

    job(&mut rules, "charcoal_pile").places = 1;
    // All may hold it, so that no woman or man is shut out of a single place.
    job(&mut rules, "charcoal_pile").sex_max = None;
    let mut place = village(&rules, [(0, 0), (0, 0), (1, 0)]);
    norse_peasants(&mut place, 1);
    norse_peasants(&mut place, THIRD);
    place.pops[THIRD].religion = "paganism".into();
    let pile = resumed(
        &rules,
        &mut place,
        "charcoal_pile",
        &[(0, 600), (1, 350), (2, 50)],
    );
    place.buildings[pile]
        .wage_offers
        .insert("colliers".into(), 1);
    let mut ordinary = place.clone();
    ordinary.buildings[pile].resumed = false;
    let after = hired(&rules, place, nobody());
    assert_eq!(workers(&after, pile, "colliers"), [0, 0, 1]);
    let after = hired(&rules, ordinary, nobody());
    assert_eq!(workers(&after, pile, "colliers"), [0, 0, 0]);
}

/// Test 6: a job that pays may take one of the returned people the same day, within its own cap and the household's leave.
#[test]
fn ck713_a_better_job_may_take_one_the_same_day() {
    let mut rules = pile_rules();
    rules.leave_pm = 250;
    swap_tests::hire_kinds(&mut rules, "bloomery", &["peasant", "labourer"]);
    let mut place = village(&rules, [(4, 0), (0, 0), (3, 0)]);
    let pile = resumed(&rules, &mut place, "charcoal_pile", &[(0, 1000)]);
    let bloomery = resumed(&rules, &mut place, "bloomery", &[(2, 1000)]);
    place.buildings[bloomery].resumed = false;
    employ(&mut place, bloomery, THIRD, "smelters", 3);
    place.buildings[bloomery]
        .wage_offers
        .insert("smelters".into(), 100_000_000);
    let after = hired(&rules, place, nobody());
    assert_eq!(workers(&after, pile, "colliers"), [3, 0, 0]);
    assert_eq!(workers(&after, bloomery, "smelters"), [1, 0, 3]);
}
