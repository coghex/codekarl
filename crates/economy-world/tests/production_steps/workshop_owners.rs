//! Workshops that keep their last owner.

use ck_economy::internal::hiring::ForgottenOwner;
use ck_economy::internal::hiring_tests::{figures, wages};
use ck_economy::internal::record_workshop_owners;
use ck_economy::population::{Population, Sex, Stage};
use ck_economy::{EconomyState, Employment, PlaceState, resolve_owner_shares};
use ck_economy_hiring::place_deaths::remove_with_estates;
use ck_economy_production::internal::hiring_tests::building_target_cap;
use ck_economy_production::validate_level_records;
use ck_economy_world::fixtures::workshops::{quarter_day, workshop};
use ck_economy_world::fixtures::{good, prepare_test_people, world};
use ck_sim::Canonical;
use std::collections::BTreeMap;

/// Give `pop` this many of the wright's places.
fn hire(place: &mut PlaceState, pop: usize, workers: u64) {
    let jobs = if workers == 0 {
        BTreeMap::new()
    } else {
        BTreeMap::from([("wrights".into(), workers)])
    };
    let employment = Employment {
        jobs,
        workers,
        ..Employment::default()
    };
    place.buildings[0].employment[pop] = employment.clone();
    place.pops[pop].employment[0] = employment;
}

fn owners(place: &PlaceState) -> Vec<u64> {
    let mut place = place.clone();
    let shares = resolve_owner_shares(&mut place, 0).unwrap();
    assert_eq!(
        place.buildings[0].abandoned,
        shares.iter().all(|share| *share == 0)
    );
    shares
}

/// The last anonymous person of an owner pop dies during the day. A save made before the next morning must still load.
fn a_pop_that_dies_out_leaves_the_record_at_once() {
    let (rules, mut place) = workshop("wright", 2, 1);
    let people = |place: &mut PlaceState, workers: [u64; 2], hired: [u64; 2]| {
        for (pop, id) in [(0, 1), (1, 2)] {
            place.pops[pop].id = id;
            place.pops[pop].workers = workers[pop];
            place.pops[pop].dependents = 0;
            hire(place, pop, hired[pop]);
        }
        prepare_test_people(place);
    };
    let die = |state: &mut EconomyState, pop: usize| {
        remove_with_estates(
            &rules,
            &mut state.places[0],
            pop,
            &Population::default(),
            Sex::Man,
            Stage::Adult,
            None,
            &mut state.contracts,
        )
        .unwrap();
        assert_eq!(state.places[0].pops[pop].workers, 0);
        let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
        validate_level_records(&rules, &loaded).unwrap();
        loaded.places[0].buildings[0].paused_owners.clone()
    };
    // The other owner's three people still work there.
    people(&mut place, [1, 3], [1, 3]);
    record_workshop_owners(&mut place).unwrap();
    assert_eq!(
        place.buildings[0].paused_owners,
        BTreeMap::from([(0, 250), (1, 750)])
    );
    let mut state = world(vec![place]);
    assert_eq!(die(&mut state, 0), BTreeMap::from([(1, 1000)]));

    // The last owner of an empty wright.
    people(&mut state.places[0], [0, 1], [0, 0]);
    assert_eq!(owners(&state.places[0]), [0, 1000]);
    assert_eq!(die(&mut state, 1), BTreeMap::new());
    assert_eq!(owners(&state.places[0]), [0, 0]);
}

#[test]
fn an_empty_wright_keeps_its_last_owner() {
    let (rules, mut place) = workshop("wright", 3, 1);
    let wood = good(&rules, "hardwood");
    hire(&mut place, 0, 1);
    hire(&mut place, 1, 3);
    record_workshop_owners(&mut place).unwrap();
    assert_eq!(owners(&place), [250, 750, 0]);
    quarter_day(&rules, &mut place, 1);
    wages(&mut place.buildings[0], 700).unwrap();
    quarter_day(&rules, &mut place, 4);
    let earned = place.buildings[0].earnings;
    assert_eq!(figures(&earned), (0, [-700, 0, 0, 0], 1, 0));

    // The first owner's last worker dies on an ordinary day, and a week later the second's leaves.
    hire(&mut place, 0, 0);
    record_workshop_owners(&mut place).unwrap();
    hire(&mut place, 1, 0);
    record_workshop_owners(&mut place).unwrap();
    assert_eq!(owners(&place), [0, 1000, 0]);
    assert!(
        building_target_cap(&rules, &place.buildings[0], wood).unwrap() > 0,
        "the empty wright still orders wood"
    );
    let saved = world(vec![place]);
    let loaded = EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded.places[0].buildings, saved.places[0].buildings);
    let mut place = loaded.places.into_iter().next().unwrap();
    assert_eq!(owners(&place), [0, 1000, 0]);

    // It keeps its earnings record, and its quarters go on counting.
    resolve_owner_shares(&mut place, 0).unwrap();
    assert_eq!(place.buildings[0].earnings, earned);
    quarter_day(&rules, &mut place, 7);
    assert_eq!(
        figures(&place.buildings[0].earnings),
        (0, [0, -700, 0, 0], 2, 0)
    );

    // Hired workers decide again, and the record follows the next morning.
    hire(&mut place, 2, 1);
    assert_eq!(owners(&place), [0, 0, 1000]);
    record_workshop_owners(&mut place).unwrap();
    hire(&mut place, 2, 0);
    assert_eq!(owners(&place), [0, 0, 1000]);

    // If both owners' workers go on one day, both keep their part, until one of the pops is gone.
    hire(&mut place, 0, 1);
    hire(&mut place, 1, 3);
    record_workshop_owners(&mut place).unwrap();
    hire(&mut place, 0, 0);
    hire(&mut place, 1, 0);
    assert_eq!(owners(&place), [250, 750, 0]);
    place.pops[1].workers = 0;
    place.pops[1].dependents = 1;
    let mut state = world(vec![place]);
    state.begin_provisional_opening();
    let undo = state.remove_character_head("fixture", 1, true).unwrap();
    assert_eq!(owners(&state.places[0]), [1000, 0, 0]);
    let mut back = state.clone();
    back.restore_character_head(&undo);
    assert_eq!(owners(&back.places[0]), [250, 750, 0]);

    // The new pop in a lost owner's slot does not own the workshop, which is abandoned if nobody else does.
    let mut place = state.places.remove(0);
    place.pops[1].dependents = 10;
    assert_eq!(owners(&place), [1000, 0, 0]);
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    ForgottenOwner::clear(&mut place, 0);
    assert_eq!(owners(&place), [0, 0, 0]);
    a_pop_that_dies_out_leaves_the_record_at_once();
}
