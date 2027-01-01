//! Cases of stored feed (CK-887).

use super::*;
use crate::{
    PlaceState,
    fixtures::good,
    food_plan::GrainPlace,
    grazing::tests::{place_with, species},
    swap_tests::{account, add_building, own, storehouse},
};
use ck_sim::exact_ratio::ExactRatio;

mod owners;

fn days(count: u64) -> ExactRatio {
    ExactRatio::from(count)
}

fn herd(rules: &Rules, building: usize, animal: &str, heads: u64, grazed: u64) -> Eater {
    Eater {
        home: Home::Building(building),
        species: species(rules, animal),
        heads,
        grazed: days(grazed),
    }
}

/// Feeds these groups out of all that lies in the place but its grain, when `left` of their heads are still there.
fn serve(
    rules: &Rules,
    place: &mut PlaceState,
    eaters: Vec<Eater>,
    left: impl Fn(&Eater) -> u64,
) -> stores::Used {
    let view = place.clone();
    let free = |at, pop: usize, good: usize| match at {
        GrainPlace::Store => view.pops[pop].stock[good],
        GrainPlace::Share(building) => {
            let building = &view.buildings[building];
            let accounts = building.storehouse_accounts.as_ref();
            accounts.map_or(building.stock[good], |accounts| accounts.communal[good])
        }
        GrainPlace::Account(building) => {
            let accounts = view.buildings[building].storehouse_accounts.as_ref();
            accounts.map_or(0, |accounts| accounts.pops[pop][good])
        }
    };
    let prices = place.prices_milli.clone();
    let feed = reserve(rules, &view, eaters, &prices, &free, false).unwrap();
    let take = |place: &mut PlaceState, building: usize, good: usize, units: u64| {
        place.buildings[building].stock[good] -= units;
        Ok(())
    };
    let feed = feed.expect("there is feed");
    feed.eat(rules, place, |_, eater| left(eater), take)
        .unwrap()
}

fn all(eater: &Eater) -> u64 {
    eater.heads
}

/// The kilograms of a good that lie open, in thousandths.
fn open(rules: &Rules, feed: &OpenFeed, id: &str) -> u64 {
    let key = u32::try_from(good(rules, id)).unwrap();
    feed.grams()
        .find(|row| row.0 == key)
        .map_or(0, |(_, grams)| grams)
}

/// What lies open in a farm of the first home alone.
fn at_farm(place: &PlaceState, farm: usize) -> OpenFeed {
    part(place, farm, Holder::Share(0))
}

fn part(place: &PlaceState, building: usize, holder: Holder) -> OpenFeed {
    let open = &place.buildings[building].recipe_state.open_feed;
    open.get(&holder).cloned().unwrap_or_default()
}

/// So many grams of a good lying open, with the part of a tick that they have lost.
pub(crate) fn lying(rules: &Rules, good: usize, grams: u64, age: u128) -> OpenFeed {
    let ticks = u128::from(grams) * ration::TICKS_PER_G;
    assert!(rules.goods[good].weight_g > 0);
    let mut feed = OpenFeed::default();
    feed.set(u32::try_from(good).unwrap(), ticks.try_into().unwrap(), age);
    feed
}

#[test]
fn ck887_straw_goes_before_hay_and_what_is_opened_is_eaten_the_next_day() {
    let (rules, mut place) = place_with(&[], &[("cattle", 10)]);
    let [straw, hay] = ["straw", "hay"].map(|id| good(&rules, id));
    place.buildings[0].stock[straw] = 10;
    place.buildings[0].stock[hay] = 10;
    // Ten cattle need 62,500 units. Half of that is 62.5 kg of straw, and the rest 31.25 kg of hay, in trusses of 25 kg.
    let eaters = || vec![herd(&rules, 0, "cattle", 10, 0)];
    let used = serve(&rules, &mut place, eaters(), all);
    let cattle = species(&rules, "cattle");
    assert_eq!(used.meals, [(Home::Building(0), cattle, days(10))]);
    assert_eq!((used.opened[straw], used.opened[hay]), (3, 2));
    let left = at_farm(&place, 0);
    assert_eq!(open(&rules, &left, "straw"), 12_500);
    assert_eq!(open(&rules, &left, "hay"), 18_750);
    assert!(valid_in(&rules, place.pops.len(), &place.buildings[0]));
    // The open part is saved with the farm, and goes first the next day.
    let bytes = left.to_bytes().unwrap();
    assert_eq!(OpenFeed::from_bytes(&bytes).unwrap(), left);
    let used = serve(&rules, &mut place, eaters(), all);
    assert_eq!((used.opened[straw], used.opened[hay]), (2, 1));
    let left = at_farm(&place, 0);
    assert_eq!(open(&rules, &left, "straw"), 0);
    assert_eq!(open(&rules, &left, "hay"), 12_500);
    let stock = &place.buildings[0].stock;
    assert_eq!((stock[straw], stock[hay]), (5, 7));
}

#[test]
fn ck887_feed_only_fills_what_the_grass_left_and_what_survivors_lack() {
    let (rules, place) = place_with(&[], &[("cattle", 10)]);
    let [straw, hay] = ["straw", "hay"].map(|id| good(&rules, id));
    let eaters = || vec![herd(&rules, 0, "cattle", 10, 4)];
    let mut fed = place.clone();
    fed.buildings[0].stock[straw] = 10;
    fed.buildings[0].stock[hay] = 10;
    let mut fewer = fed.clone();
    // Six days are missing: five of straw, by its limit on the full need, and one of hay.
    let used = serve(&rules, &mut fed, eaters(), all);
    assert_eq!(used.meals[0].2, days(6));
    assert_eq!((used.opened[straw], used.opened[hay]), (3, 1));
    // If five are cut up first, the other five lack one day, which is 12.5 kg of straw.
    let used = serve(&rules, &mut fewer, eaters(), |_| 5);
    assert_eq!(used.meals[0].2, days(1));
    assert_eq!((used.opened[straw], used.opened[hay]), (1, 0));
    assert_eq!(open(&rules, &at_farm(&fewer, 0), "straw"), 12_500);
}

#[test]
fn ck887_a_farm_feeds_its_own_herd_first_and_owners_share_theirs_by_need() {
    let (rules, mut place) = place_with(&[], &[("cattle", 10)]);
    let second = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, second, 0, 1);
    let straw = good(&rules, "straw");
    let eaters = |more: u64| {
        vec![
            herd(&rules, 0, "cattle", 10, 0),
            herd(&rules, second, "cattle", more, 0),
        ]
    };
    // The first farm's three trusses hold more than its herd may eat, and the other herd of the same owner has the rest.
    let mut farms = place.clone();
    farms.buildings[0].stock[straw] = 3;
    let used = serve(&rules, &mut farms, eaters(10), all);
    assert_eq!(used.meals[0].2, days(5));
    assert_eq!(used.meals[1].2, days(1));
    assert_eq!(used.opened[straw], 3);
    // One truss in the owner's own store goes to both by what they lack, as 25 kg for two days in all.
    place.pops[0].stock[straw] = 1;
    place.pops[1].stock[straw] = 9;
    let used = serve(&rules, &mut place, eaters(30), all);
    assert_eq!(used.meals[0].2, ExactRatio::from_unsigned(1, 2));
    assert_eq!(used.meals[1].2, ExactRatio::from_unsigned(3, 2));
    // Nobody else's animals eat what belongs to another household.
    assert_eq!(
        (place.pops[0].stock[straw], place.pops[1].stock[straw]),
        (0, 9)
    );
    assert!(place.pops[0].consumption.open_feed.is_empty());
}

#[test]
fn ck887_pigs_beside_cattle_leave_the_straw_and_eat_a_little_hay() {
    let (rules, mut place) = place_with(&[], &[("cattle", 1), ("pigs", 1)]);
    let [straw, hay] = ["straw", "hay"].map(|id| good(&rules, id));
    place.buildings[0].stock[straw] = 1;
    place.buildings[0].stock[hay] = 1;
    let eaters = vec![
        herd(&rules, 0, "cattle", 1, 0),
        herd(&rules, 0, "pigs", 1, 0),
    ];
    let used = serve(&rules, &mut place, eaters, all);
    assert_eq!(used.meals[0].2, days(1));
    assert_eq!(used.meals[1].2, ExactRatio::from_unsigned(1, 10));
    // The cow has 6.25 kg of straw and 3.125 kg of hay, the pig 1.5 kg of hay.
    let left = at_farm(&place, 0);
    assert_eq!(open(&rules, &left, "straw"), 18_750);
    assert_eq!(open(&rules, &left, "hay"), 20_375);
}

#[test]
fn ck887_held_animals_eat_from_their_owners_account_and_store_and_open_feed_stays_there() {
    let (rules, mut place) = place_with(&[], &[]);
    let house = storehouse(&rules, &mut place);
    let husks = good(&rules, "husks");
    account(&mut place, house, 0, husks, 1);
    account(&mut place, house, 1, husks, 5);
    place.pops[0].stock[husks] = 1;
    let cattle = species(&rules, "cattle");
    let lot = || {
        vec![Eater {
            home: Home::Lot { job: 0, pop: 0 },
            species: cattle,
            heads: 2,
            grazed: ExactRatio::ZERO,
        }]
    };
    // Two cattle may have a fifth of their day in husks, 6.25 kg. The sack at home spoils faster than the one in the storehouse
    // and goes first, and then 2.25 kg from the account.
    let used = serve(&rules, &mut place, lot(), all);
    assert_eq!(used.meals[0].2, ExactRatio::from_unsigned(2, 5));
    assert_eq!(used.opened[husks], 2);
    let in_account = |place: &PlaceState| part(place, house, Holder::Account(0));
    assert_eq!(open(&rules, &in_account(&place), "husks"), 1750);
    assert!(place.pops[0].consumption.open_feed.is_empty());
    assert_eq!(place.pops[0].stock[husks], 0);
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!((accounts.pops[0][husks], accounts.pops[1][husks]), (0, 5));
    // Once nobody is left in the home, nobody has what it opened.
    let mut left = place.clone();
    throw_away(&mut left, 0);
    assert!(in_account(&left).is_empty());
    // The next day only the open part is left for them.
    let used = serve(&rules, &mut place, lot(), all);
    assert_eq!(
        used.meals[0].2,
        ExactRatio::from_unsigned(1750 * 400, 6_250_000)
    );
    assert_eq!(used.opened[husks], 0);
    assert!(in_account(&place).is_empty());
}

#[test]
fn ck887_open_feed_wastes_with_the_days_and_takes_room_only_indoors() {
    let (rules, mut place) = place_with(&[], &[("cattle", 1)]);
    let [straw, husks] = ["straw", "husks"].map(|id| good(&rules, id));
    place.buildings[0].stock[straw] = 1;
    place.buildings[0].stock[husks] = 1;
    // Husks are usually the dearer of the two. Here they go first.
    place.prices_milli[straw] = 100 * place.prices_milli[husks];
    serve(
        &rules,
        &mut place,
        vec![herd(&rules, 0, "cattle", 1, 0)],
        all,
    );
    let mut feed = at_farm(&place, 0);
    // 875 g of a sack of 32 litres are seven litres. The straw stands outside.
    assert_eq!(open(&rules, &feed, "husks"), 875);
    assert_eq!(feed.volume_ml(&rules).unwrap(), 7000);
    let before = feed.of(straw);
    feed.spoil(|_| Ok(500_000)).unwrap();
    assert_eq!(feed.of(straw), before / 2);
    feed.spoil(|_| Ok(1_000_000)).unwrap();
    assert!(feed.is_empty() && feed == OpenFeed::default());
}

#[test]
fn ck887_animals_have_only_the_marked_grain_that_no_home_needs() {
    let crate::food_plan::reader_tests::Case {
        rules, mut place, ..
    } = crate::food_plan::reader_tests::case(1, 7, 1);
    let oats = good(&rules, "oats");
    let pigs = species(&rules, "pigs");
    let eaters = || {
        vec![Eater {
            home: Home::Lot { job: 0, pop: 0 },
            species: pigs,
            heads: 1,
            grazed: ExactRatio::ZERO,
        }]
    };
    let prices = place.prices_milli.clone();
    let none = |_, _, _| 0;
    let mut fed = |units, with_grain| {
        place.pops[0].stock[oats] = units;
        let feed = reserve(&rules, &place, eaters(), &prices, &none, with_grain).unwrap();
        let mut place = place.clone();
        feed.map_or(0, |feed| {
            let take = |_: &mut PlaceState, _, _, _| unreachable!("nothing lies in a building");
            let used = feed.eat(&rules, &mut place, |_, eater| eater.heads, take);
            used.unwrap().opened[oats]
        })
    };
    assert_eq!(fed(1, true), 0);
    assert_eq!(fed(1_000_000, true), 1);
    assert_eq!(fed(1_000_000, false), 0);
}

#[test]
fn ck887_open_feed_goes_along_with_the_people_who_move() {
    let (rules, mut place) = place_with(&[], &[]);
    let house = storehouse(&rules, &mut place);
    let husks = good(&rules, "husks");
    let key = u32::try_from(husks).unwrap();
    account(&mut place, house, 0, husks, 0);
    for (pop, people) in [(0, 5), (1, 1)] {
        (place.pops[pop].workers, place.pops[pop].dependents) = (people, 0);
    }
    let feed = |ticks: u64, age: u128| {
        let mut feed = OpenFeed::default();
        feed.set(key, ticks, age);
        feed
    };
    let unit = unit_ticks(&rules, husks).unwrap();
    place.pops[0].consumption.open_feed = feed(unit - 1, 500);
    place.pops[1].consumption.open_feed = feed(unit - 1, 0);
    place.buildings[house].recipe_state.open_feed =
        BTreeMap::from([(Holder::Account(0), feed(100, 50))]);
    let here = |place: &PlaceState, pop: usize| place.pops[pop].consumption.open_feed.clone();
    let account_of = |place: &PlaceState| part(place, house, Holder::Account(0));

    // Two of five take two fifths of it, rounded down, and as much of its age.
    let part = (unit - 1) * 2 / 5;
    let mut places = vec![place.clone()];
    let before = place.pops[0].clone();
    crate::transfer_movement_assets(&rules, &mut places, 0, 0, 0, 1, &before, 2, 2, 5).unwrap();
    assert_eq!(here(&places[0], 1).of(husks), unit - 1 + part + 40);
    assert_eq!(here(&places[0], 0).of(husks), unit - 1 - part);
    assert_eq!(account_of(&places[0]), feed(60, 30));
    assert_eq!(
        here(&places[0], 1).ages.get(key) + here(&places[0], 0).ages.get(key),
        520
    );
    // The homes together may have more than a sack open, and it keeps in a save.
    assert!(here(&places[0], 1).valid_at_home(&rules));

    // The monthly moves share out what the home had at first. The last take the rest.
    let mut world = crate::fixtures::world(vec![place.clone()]);
    let mut left = crate::staged_assets::Snapshot::capture(&world.places[0], 0).unwrap();
    for people in [2, 3] {
        crate::staged_assets::transfer(&rules, &mut world, (0, 0), (0, 1), &mut left, people)
            .unwrap();
    }
    assert!(here(&world.places[0], 0).is_empty() && account_of(&world.places[0]).is_empty());
    assert_eq!(here(&world.places[0], 1), feed(2 * (unit - 1) + 100, 550));
}

#[test]
fn ck882_a_team_and_a_job_of_one_owner_share_one_ration_before_the_herd() {
    let (rules, mut place) = place_with(&[], &[("cattle", 10)]);
    let straw = good(&rules, "straw");
    let cattle = species(&rules, "cattle");
    place.trade.jobs = vec![crate::grazing::tests::job(&rules, 1, 0, 3)];
    place.trade.vehicles = vec![crate::Vehicle::given(&rules, (1, 0, 0), |_| true).unwrap()];
    let held = |home, heads| Eater {
        home,
        species: cattle,
        heads,
        grazed: ExactRatio::ZERO,
    };
    let (lot, team) = (
        Home::Lot { job: 0, pop: 0 },
        Home::Team { vehicle: 0, pop: 0 },
    );
    let eaters = || {
        vec![
            herd(&rules, 0, "cattle", 10, 0),
            held(lot, 3),
            held(team, 1),
        ]
    };
    // Half the need of four is 25 kg of straw: the whole truss, although it lies in the herd's own farm.
    place.buildings[0].stock[straw] = 1;
    let start = place.clone();
    let used = serve(&rules, &mut place, eaters(), all);
    assert_eq!(
        used.meals,
        [
            (lot, cattle, ExactRatio::from_unsigned(3, 2)),
            (team, cattle, ExactRatio::from_unsigned(1, 2)),
        ]
    );
    assert_eq!(used.opened[straw], 1);
    // The herd has all the second truss.
    let mut two = start;
    two.buildings[0].stock[straw] = 2;
    let used = serve(&rules, &mut two, eaters(), all);
    assert_eq!(used.meals.len(), 3);
    assert_eq!(used.meals[0], (Home::Building(0), cattle, days(2)));
    assert_eq!(used.opened[straw], 2);
}
