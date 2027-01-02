//! Animals that graze, are fed from the stores and give milk.

use ck_economy::contracts::{ContractBook, PlaceAssetStage, Resource};
use ck_economy::internal::consumption::stored_feed::left_of;
use ck_economy::stored_feed::{Eater, Holder, Home, OpenFeed};
use ck_economy::{EconomyState, PlaceState};
use ck_economy_consumption::fixtures::food_homes;
use ck_economy_consumption::internal::daily_stage::feed_place;
use ck_economy_consumption::internal::market::food_lots::divide_lots;
use ck_economy_consumption::internal::testing::plan_place_morning;
use ck_economy_consumption::stored_feed::reserve;
use ck_economy_herds_upkeep::grazing::GrazingAccess;
use ck_economy_herds_upkeep::internal::trade_tests::grazing::allot;
use ck_economy_herds_upkeep::stored_feed::forget;
use ck_economy_world::fixtures;
use ck_economy_world::fixtures::open_feed::species;
use ck_economy_world::fixtures::stored_feed_tests_owners::key;
use ck_economy_world::fixtures::{add_building, noon, own, world};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

#[test]
fn ck887_stores_feed_what_the_pasture_does_not_and_never_what_work_has_bound() {
    use ck_economy_world::fixtures::open_feed::place_with;
    use ck_economy_world::fixtures::open_feed::species;
    use ck_sim::Canonical;
    use ck_sim::Reader;
    let (rules, mut place) = place_with(
        &[("cattle_herding", "pasture")],
        &[("cattle", 25), ("pigs", 0)],
    );
    let cattle = species(&rules, "cattle");
    let [straw, hay] = ["straw", "hay"].map(|id| fixtures::good(&rules, id));
    place.buildings[0].stock[straw] = 20;
    place.buildings[0].stock[hay] = 20;
    let date = noon(768, 7, 2);
    // The pasture feeds ten of the twenty-five.
    let places = std::slice::from_ref(&place);
    let part = [(&*place.id, "pasture", 400)];
    let access = GrazingAccess::new(&rules, places, part).unwrap();
    let book = ContractBook::default();
    let prices = place.prices_milli.clone();
    let day = |bound: [u64; 2]| {
        let mut place = place.clone();
        let today = BTreeMap::new();
        let plans = plan_place_morning(&rules, &place, &book, &prices, 7, &today);
        let mut plans = plans.unwrap();
        let mut reserved = vec![vec![0; rules.goods.len()]];
        [reserved[0][straw], reserved[0][hay]] = bound;
        let mut feed = |place: &mut PlaceState| {
            let grass = allot(&rules, place, date, &access).unwrap();
            let day = (date, &prices[..]);
            feed_place(&rules, place, &mut plans, grass, day, &book, &reserved)
        };
        let opened = feed(&mut place).unwrap().opened;
        (opened, place)
    };
    // Half a day's need is 12.5 days of straw, 156.25 kg, and 2.5 days of hay are 15.625 kg.
    let (opened, mut fed) = day([0, 0]);
    assert_eq!((opened[straw], opened[hay]), (7, 1));
    let condition = fed.buildings[0].recipe_state.conditions.of(cattle);
    assert_eq!((condition.fed_pm, condition.stored_pm), (1000, 600));
    assert_eq!(fed.buildings[0].stock[straw], 13);
    // Whoever asks again that day finds nobody hungry, after a reload too. Whose straw it was is known until the noon is over.
    assert!(!fed.buildings[0].recipe_state.fed_units.is_empty());
    forget(&mut fed);
    let state = world(vec![fed]);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    let fed = &loaded.places[0];
    assert_eq!(fed.buildings, state.places[0].buildings);
    let open = fed.buildings[0].recipe_state.open_feed.values();
    let open = open.flat_map(OpenFeed::grams);
    let goods = open.map(|(good, _)| good);
    assert_eq!(goods.collect::<std::collections::BTreeSet<_>>().len(), 2);
    let again = allot(&rules, fed, date, &access).unwrap();
    assert!(again.eaters(fed).is_empty());
    // The farm keeps its last straw for its roof. The work leaves one truss of hay, which is 25,000 units of 6,250 a day.
    let (opened, fed) = day([19, 19]);
    assert_eq!((opened[straw], opened[hay]), (0, 1));
    let condition = fed.buildings[0].recipe_state.conditions.of(cattle);
    assert_eq!((condition.fed_pm, condition.stored_pm), (560, 160));
    let (opened, fed) = day([20, 20]);
    assert_eq!((opened[straw], opened[hay]), (0, 0));
    let condition = fed.buildings[0].recipe_state.conditions.of(cattle);
    assert_eq!((condition.fed_pm, condition.stored_pm), (400, 0));
}

#[test]
fn ck887_the_grain_that_one_owners_animals_eat_comes_off_that_owners_part_alone() {
    // Of 100 bushels the first owner protects 30 and its animals eat the other 20. The second protects all its 50.
    let fed = BTreeMap::from([(0, 20)]);
    assert_eq!(left_of(Some(&fed), 80, &[1, 1]).unwrap(), [30, 50]);
    assert_eq!(left_of(None, 80, &[1, 1]).unwrap(), [40, 40]);
    // If less is free by then, nobody has more than there is.
    assert_eq!(left_of(Some(&fed), 10, &[1, 1]).unwrap(), [0, 10]);

    let case = food_homes::case(2, 7, 1);
    let (rules, mut place, oats) = (case.rules, case.place, case.oats);
    let farm = add_building(&rules, &mut place, "farm", 1);
    for pop in [0, 1] {
        own(&mut place, farm, pop, 1);
    }
    place.buildings[farm].stock[oats] = 2_000_000;
    let prices = place.prices_milli.clone();
    let lots = |place: &PlaceState| {
        let lots = divide_lots(&rules, place, &prices).unwrap();
        [0, 1].map(|pop| lots.of(farm, pop, oats))
    };
    let may_give = |place: &PlaceState| {
        let stage = PlaceAssetStage::snapshot(place).unwrap();
        let of = |pop| stage.remaining_allowance(pop, farm, Resource::Good(key(oats)));
        [0, 1].map(|pop| of(pop).unwrap())
    };
    let (divided, allowed) = (lots(&place), may_give(&place));
    let eaters = vec![Eater {
        home: Home::Lot { job: 0, pop: 0 },
        species: species(&rules, "pigs"),
        heads: 1000,
        grazed: ExactRatio::ZERO,
    }];
    let reserved = reserve(&rules, &place, eaters, &prices, &|_, _, _| 0, true).unwrap();
    let take = |place: &mut PlaceState, building: usize, good: usize, units: u64| {
        place.buildings[building].stock[good] -= units;
        Ok(())
    };
    let used = reserved
        .unwrap()
        .eat(&rules, &mut place, |_, eater| eater.heads, take)
        .unwrap();
    let eaten = used.opened[oats];
    assert!(eaten > 1);
    assert_eq!(place.buildings[farm].stock[oats], 2_000_000 - eaten);
    // The markets and the kitchens of that noon read the first, rents and deliveries the second.
    assert_eq!(lots(&place), [divided[0] - eaten, divided[1]]);
    assert_eq!(may_give(&place), [allowed[0] - eaten, allowed[1]]);
    // What is open of it belongs to the owner of the animals. The next day divides the rest anew.
    let open = &place.buildings[farm].recipe_state.open_feed;
    assert!(open.keys().all(|&holder| holder == Holder::Share(0)));
    forget(&mut place);
    let anew = lots(&place);
    assert!(anew[0].abs_diff(anew[1]) <= 1);
}
