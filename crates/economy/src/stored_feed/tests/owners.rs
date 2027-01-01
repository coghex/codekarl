//! Whose the opened feed is, what goes first, and what a save may hold (CK-887).

use super::*;
use crate::{
    contracts::{ContractBook, PlaceAssetStage, PlaceEstateLocks, Resource},
    food_lots::FoodLots,
    food_plan::{Delivery, GrainSource, GrainUse, accept},
};
use ck_sim::Canonical;

fn key(good: usize) -> u32 {
    u32::try_from(good).unwrap()
}

fn lot(rules: &Rules, heads: u64) -> Vec<Eater> {
    vec![Eater {
        home: Home::Lot { job: 0, pop: 0 },
        species: species(rules, "cattle"),
        heads,
        grazed: ExactRatio::ZERO,
    }]
}

#[test]
fn ck887_each_owner_opens_only_the_whole_trusses_that_are_its_own() {
    let (rules, mut place) = place_with(&[], &[]);
    own(&mut place, 0, 1, 1);
    let other = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, other, 0, 1);
    let straw = good(&rules, "straw");
    let parts = |place: &PlaceState| {
        [0, 1].map(|pop| open(&rules, &part(place, 0, Holder::Share(pop)), "straw"))
    };
    let sealed = |place: &PlaceState| {
        let farm = &place.buildings[0];
        parts_of(farm, straw, farm.stock[straw].into(), &[1, 1]).unwrap()
    };
    let cow = |building, heads| vec![herd(&rules, building, "cattle", heads, 0)];
    // Both households own the farm with the two trusses. Only the first has another farm, whose cow eats 6.25 kg.
    place.buildings[0].stock[straw] = 2;
    let start = place.clone();
    let used = serve(&rules, &mut place, cow(other, 1), all);
    assert_eq!((used.opened[straw], parts(&place)), (1, [18_750, 0]));
    // Whoever divides the stock again that noon finds the second household's truss, and the first has none any more.
    assert_eq!(sealed(&place), [0, 1]);
    let (prices, locks) = (place.prices_milli.clone(), PlaceEstateLocks::default());
    let food = crate::food_lots::PlaceFood::now(&rules, &place, &prices, None).unwrap();
    let market =
        crate::swap::BuildingParts::whole(&rules, &place, &place, &prices, 0, &locks, food)
            .unwrap();
    assert_eq!([0, 1].map(|pop| market.spare[0][pop][straw]), [0, 1]);
    // The open part is saved, and goes first the next day. Nobody divides it.
    let saved = place.buildings[0].recipe_state.to_bytes().unwrap();
    place.buildings[0].recipe_state = crate::RecipeState::from_bytes(&saved).unwrap();
    assert!(valid_in(&rules, place.pops.len(), &place.buildings[0]));
    let used = serve(&rules, &mut place, cow(other, 2), all);
    assert_eq!((used.opened[straw], parts(&place)), (0, [6250, 0]));

    // A single truss goes to the first of equal owners, and the other's animals have none of it.
    let mut one = start.clone();
    one.buildings[0].stock[straw] = 1;
    let lot = vec![Eater {
        home: Home::Lot { job: 0, pop: 1 },
        ..cow(0, 1)[0].clone()
    }];
    let used = serve(&rules, &mut one, lot, all);
    assert_eq!((used.opened[straw], used.meals.len()), (0, 0));

    // The farm's own herd eats first, of as few trusses as it needs. What it leaves open feeds the owner's other herd.
    let mut both = start.clone();
    let eaters = [cow(0, 1), cow(other, 1)].concat();
    let used = serve(&rules, &mut both, eaters, all);
    assert_eq!((used.opened[straw], parts(&both)), (1, [12_500, 0]));
    let mut six = start.clone();
    let used = serve(&rules, &mut six, cow(0, 6), all);
    assert_eq!((used.opened[straw], parts(&six)), (2, [0, 12_500]));
    // If three of six are left by then, they need one truss.
    let mut three = start;
    let used = serve(&rules, &mut three, cow(0, 6), |_| 3);
    assert_eq!((used.opened[straw], parts(&three)), (1, [6250, 0]));
}

#[test]
fn ck887_the_grain_that_one_owners_animals_eat_comes_off_that_owners_part_alone() {
    // Of 100 bushels the first owner protects 30 and its animals eat the other 20. The second protects all its 50.
    let fed = BTreeMap::from([(0, 20)]);
    assert_eq!(left_of(Some(&fed), 80, &[1, 1]).unwrap(), [30, 50]);
    assert_eq!(left_of(None, 80, &[1, 1]).unwrap(), [40, 40]);
    // If less is free by then, nobody has more than there is.
    assert_eq!(left_of(Some(&fed), 10, &[1, 1]).unwrap(), [0, 10]);

    let case = crate::food_plan::reader_tests::case(2, 7, 1);
    let (rules, mut place, oats) = (case.rules, case.place, case.oats);
    let farm = add_building(&rules, &mut place, "farm", 1);
    for pop in [0, 1] {
        own(&mut place, farm, pop, 1);
    }
    place.buildings[farm].stock[oats] = 2_000_000;
    let prices = place.prices_milli.clone();
    let lots = |place: &PlaceState| {
        let lots = FoodLots::divide(&rules, place, &prices).unwrap();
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

#[test]
fn ck887_no_animal_opens_the_grain_that_backs_another_owners_bread_of_tomorrow() {
    // What the first owner's pigs open of so many bushels, and the bags that stand the next day.
    let run = |bushels: u64, promised: bool, hungry: bool| {
        let mut case = crate::food_plan::reader_tests::case(2, 7, 1);
        case.feed(0, 100);
        case.feed(1, u64::from(promised));
        let (rules, mut place, oats) = (case.rules, case.place, case.oats);
        let farm = add_building(&rules, &mut place, "farm", 1);
        for pop in [0, 1] {
            own(&mut place, farm, pop, 1);
        }
        place.buildings[farm].stock[oats] = bushels;
        let (prices, locks) = (place.prices_milli.clone(), PlaceEstateLocks::default());
        if promised {
            let source = GrainSource {
                pop: 1,
                at: GrainPlace::Share(farm),
                good: oats,
            };
            let units = ExactRatio::from(1);
            let bread = Delivery {
                pop: 1,
                good: case.meal,
                bags: 5,
                by: 1,
                grain: vec![GrainUse { source, units }],
            };
            accept(&rules, &mut place, &locks, &[bread], &[]).unwrap();
        }
        let kept = |place: &PlaceState| {
            let lots = FoodLots::divide(&rules, place, &prices).unwrap();
            let kept = crate::food_plan::HomePlan::of(&rules, place, 1, Some(&lots), None);
            let rows = kept.unwrap().unwrap().grain().unwrap();
            rows.iter().map(|row| row.own_food_only).sum::<u64>()
        };
        let before = kept(&place);
        let mut opened = 0;
        if hungry {
            let eaters = vec![Eater {
                home: Home::Lot { job: 0, pop: 0 },
                species: species(&rules, "pigs"),
                heads: 1000,
                grazed: ExactRatio::ZERO,
            }];
            let feed = reserve(&rules, &place, eaters, &prices, &|_, _, _| 0, true).unwrap();
            let take = |place: &mut PlaceState, building: usize, good: usize, units: u64| {
                place.buildings[building].stock[good] -= units;
                Ok(())
            };
            let heads = |_: &PlaceState, eater: &Eater| eater.heads;
            opened = feed
                .unwrap()
                .eat(&rules, &mut place, heads, take)
                .unwrap()
                .opened[oats];
        }
        // The next day.
        forget(&mut place);
        let after = kept(&place);
        place.now = ck_sim::GameTime::from_hours(place.now.hours() + 24);
        crate::food_plan::renew(&rules, &mut place, &ContractBook::default()).unwrap();
        let bags = place.food_day.deliveries(place.now).map(|row| row.bags);
        (opened, bags.sum::<u64>(), before, after)
    };
    for hungry in [false, true] {
        let (opened, bags, ..) = run(2, true, hungry);
        assert_eq!((opened, bags), (0, 5), "{hungry}");
    }
    // The third bushel is the first owner's by the remainder, and nobody needs it.
    let (opened, bags, ..) = run(3, true, true);
    assert_eq!((opened, bags), (1, 5));
    // The same for grain that is kept for a hungry day and promised to no mill.
    let (opened, _, before, after) = run(2, false, true);
    assert_eq!((opened, before, after), (0, 1, 1));
}

#[test]
fn ck887_open_feed_changes_no_order_between_the_owners() {
    let (rules, mut place) = place_with(&[], &[]);
    let straw = good(&rules, "straw");
    own(&mut place, 0, 0, 1);
    let add = |place: &mut PlaceState, pops: &[usize]| {
        let farm = add_building(&rules, place, "farm", 1);
        for &pop in pops {
            own(place, farm, pop, 1);
        }
        farm
    };
    // The first home's truss is sealed and lies before the second's, of which a quarter is open. Each has a cow, and both have a third.
    let other = add(&mut place, &[1]);
    let herds = [vec![0], vec![1], vec![0, 1]].map(|pops| add(&mut place, &pops));
    place.buildings[0].stock[straw] = 1;
    let quarter = lying(&rules, straw, 6250, 0);
    place.buildings[other].recipe_state.open_feed = BTreeMap::from([(Holder::Share(1), quarter)]);
    let eaters = herds.map(|farm| herd(&rules, farm, "cattle", 1, 0));
    let used = serve(&rules, &mut place, eaters.to_vec(), all);
    let half = ExactRatio::from_unsigned(1, 2);
    let meals = used.meals.iter().map(|meal| meal.2.clone());
    assert_eq!(
        meals.collect::<Vec<_>>(),
        [half.clone(), half.clone(), half]
    );
    assert_eq!(used.opened[straw], 1);
    assert_eq!(open(&rules, &at_farm(&place, 0), "straw"), 12_500);
    assert_eq!(
        open(&rules, &part(&place, other, Holder::Share(1)), "straw"),
        0
    );
}

#[test]
fn ck887_what_lies_open_anywhere_goes_before_a_sealed_sack() {
    let (rules, mut place) = place_with(&[], &[]);
    let house = storehouse(&rules, &mut place);
    let husks = good(&rules, "husks");
    account(&mut place, house, 0, husks, 1);
    // 3.125 kg at home are all the husks that one cow may have.
    place.pops[0].consumption.open_feed = lying(&rules, husks, 3125, 0);
    let sealed = |place: &PlaceState| place.buildings[house].stock[husks];
    let mut one = place.clone();
    let used = serve(&rules, &mut one, lot(&rules, 1), all);
    assert_eq!(used.meals[0].2, ExactRatio::from_unsigned(1, 5));
    assert_eq!((used.opened[husks], sealed(&one)), (0, 1));
    assert!(one.pops[0].consumption.open_feed.is_empty());
    // Of two cows that are fed for only one is left. The sack that was set aside for the other stays sealed.
    let used = serve(&rules, &mut place, lot(&rules, 2), |_| 1);
    assert_eq!((used.opened[husks], sealed(&place)), (0, 1));
    assert!(place.pops[0].consumption.open_feed.is_empty());
}

#[test]
fn ck887_feed_from_a_building_an_account_and_a_home_serves_one_meal() {
    let (rules, mut place) = place_with(&[], &[("cattle", 10)]);
    let house = storehouse(&rules, &mut place);
    let straw = good(&rules, "straw");
    place.buildings[0].stock[straw] = 1;
    account(&mut place, house, 0, straw, 1);
    place.pops[0].stock[straw] = 1;
    // Ten cows may eat 62.5 kg of straw: the farm's own truss, and then the other two.
    let eaters = vec![herd(&rules, 0, "cattle", 10, 0)];
    let used = serve(&rules, &mut place, eaters, all);
    assert_eq!((used.meals[0].2.clone(), used.opened[straw]), (days(5), 3));
    let at_home = open(&rules, &place.pops[0].consumption.open_feed, "straw");
    let in_account = open(&rules, &part(&place, house, Holder::Account(0)), "straw");
    assert_eq!(at_home + in_account, 12_500);
    assert_eq!(open(&rules, &at_farm(&place, 0), "straw"), 0);
}

#[test]
fn ck887_the_old_feed_leaves_with_its_own_age_before_a_new_unit_is_opened() {
    let (rules, mut place) = place_with(&[], &[]);
    let hay = good(&rules, "hay");
    let unit = u128::from(unit_ticks(&rules, hay).unwrap());
    place.pops[0].stock[hay] = 1;
    let mut old = place.clone();
    let of = |place: &PlaceState| {
        let feed = &place.pops[0].consumption.open_feed;
        (open(&rules, feed, "hay"), feed.ages.get(key(hay)))
    };
    // A cow eats the old kilogram and 5.25 kg of a fresh truss. Nothing of the old kilogram is left.
    old.pops[0].consumption.open_feed = lying(&rules, hay, 1000, 500);
    serve(&rules, &mut old, lot(&rules, 1), all);
    assert_eq!(of(&old), (19_750, 0));
    // An older truss keeps the part of its age that the rest of it has.
    let ages = &mut place.pops[0].consumption.stock_spoilage;
    ages.set(key(hay), 1000);
    place.pops[0].consumption.open_feed = lying(&rules, hay, 1000, 0);
    serve(&rules, &mut place, lot(&rules, 1), all);
    let (grams, age) = of(&place);
    assert_eq!((grams, age.div_ceil(unit)), (19_750, 790));
    assert_eq!(place.pops[0].consumption.stock_spoilage.get(key(hay)), 0);
    // The next losses are the same after a reload.
    let feed = &mut place.pops[0].consumption.open_feed;
    let mut saved = OpenFeed::from_bytes(&feed.to_bytes().unwrap()).unwrap();
    for feed in [&mut *feed, &mut saved] {
        feed.spoil(|_| Ok(1700)).unwrap();
    }
    assert_eq!(*feed, saved);
    assert!(feed.valid_at_home(&rules));
}

#[test]
fn ck887_people_take_only_the_open_feed_that_their_new_home_has_room_for() {
    let (rules, mut place) = place_with(&[], &[]);
    let house = storehouse(&rules, &mut place);
    let husks = good(&rules, "husks");
    for (pop, people) in [(0, 5), (1, 1)] {
        (place.pops[pop].workers, place.pops[pop].dependents) = (people, 0);
        crate::fixtures::clear_fixture_pop_stock(&mut place.pops[pop]);
    }
    // A sack of four kilograms is 32 litres. 22 sacks leave 16 of the 720 litres of one person.
    place.pops[0].stock[husks] = 5;
    place.pops[1].stock[husks] = 22;
    let feed = BTreeMap::from([(Holder::Account(0), lying(&rules, husks, 3000, 0))]);
    place.buildings[house].recipe_state.open_feed = feed;
    let before = place.pops[0].clone();
    let mut places = vec![place];
    crate::transfer_movement_assets(&rules, &mut places, 0, 0, 0, 1, &before, 4, 4, 5).unwrap();
    let home = &places[0].pops[1];
    assert_eq!(open(&rules, &home.consumption.open_feed, "husks"), 2000);
    assert_eq!(home.stock[husks], 22);
    let used = crate::HomeSize::of(&rules, home).unwrap();
    assert_eq!(used.used_ml(&rules, &home.stock).unwrap(), 720_000);
    let rest = part(&places[0], house, Holder::Account(0));
    assert_eq!(open(&rules, &rest, "husks"), 1000);
}

#[test]
fn ck887_a_home_that_others_joined_keeps_its_feed_through_a_save_a_meal_and_the_losses() {
    let (rules, mut place) = place_with(&[], &[]);
    let husks = good(&rules, "husks");
    let sound = |place: &PlaceState| {
        let bytes = crate::fixtures::world(vec![place.clone()]).to_bytes();
        let state = crate::EconomyState::from_bytes(&bytes.unwrap()).unwrap();
        crate::validate_food_state(&rules, &state).unwrap();
        let mut saved = state.places.into_iter().next().unwrap();
        // Prices are worked out anew after a load.
        saved.prices_milli.clone_from(&place.prices_milli);
        saved
    };
    // Two homes had nearly a sack open each.
    place.pops[0].consumption.open_feed = lying(&rules, husks, 7998, 70);
    let mut place = sound(&place);
    let used = serve(&rules, &mut place, lot(&rules, 1), all);
    assert_eq!(used.opened[husks], 0);
    let mut place = sound(&place);
    let feed = &mut place.pops[0].consumption.open_feed;
    assert_eq!(open(&rules, feed, "husks"), 4873);
    feed.spoil(|_| Ok(100_000)).unwrap();
    assert!(open(&rules, feed, "husks") < 4873);
    sound(&place);
}

#[test]
fn ck887_a_save_with_impossible_open_feed_is_refused() {
    let (rules, mut place) = place_with(&[("cattle_herding", "pasture")], &[]);
    own(&mut place, 0, 0, 0);
    let house = storehouse(&rules, &mut place);
    let [husks, straw, hemp] = ["husks", "straw", "hemp"].map(|id| good(&rules, id));
    let unit = unit_ticks(&rules, husks).unwrap();
    let of = |good: usize, ticks: u64, age: u128| {
        let mut feed = OpenFeed::default();
        feed.ticks.insert(key(good), ticks);
        feed.ages.set(key(good), age);
        feed
    };
    let in_building = |holder, feed| {
        let mut place = place.clone();
        place.buildings[house].recipe_state.open_feed = BTreeMap::from([(holder, feed)]);
        let state = crate::fixtures::world(vec![place]);
        let problem = crate::validate_level_records(&rules, &state).err();
        problem.is_some_and(|problem| {
            assert!(problem.contains("opened feed"), "{problem}");
            true
        })
    };
    let at_home = |feed| {
        let mut place = place.clone();
        place.pops[0].consumption.open_feed = feed;
        let state = crate::fixtures::world(vec![place]);
        crate::validate_food_state(&rules, &state).is_err()
    };
    let (share, account) = (Holder::Share(0), Holder::Account(0));
    for holder in [share, account] {
        // Nobody has a whole sack open in a building. Homes that were joined may have more.
        assert!(!in_building(holder, of(husks, unit - 1, 0)));
        assert!(in_building(holder, of(husks, unit, 0)));
    }
    assert!(!at_home(of(husks, MOST_UNITS * unit, 0)));
    for (good, ticks, age) in [
        (husks, u64::MAX, 0),
        (straw, u64::MAX, 0),
        (husks, MOST_UNITS * unit + 1, 0),
        (husks, 0, 0),
        (husks, 1, u128::MAX),
        (hemp, 1, 0),
    ] {
        let feed = of(good, ticks, age);
        assert!(in_building(share, feed.clone()) && in_building(account, feed.clone()));
        assert!(at_home(feed));
    }
    let nobody = key(place.pops.len());
    for holder in [Holder::Share(nobody), Holder::Account(nobody)] {
        assert!(in_building(holder, of(husks, 1, 0)));
    }
}
