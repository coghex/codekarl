//! Salting goes no further than what a place wants, and at the speed of its tools (CK-835).

use crate::evening_keeping::{work_left, work_place};
use crate::{PlaceState, Rules, total_stored_goods};
use ck_economy::contracts::{ContractBook, EstateHold};
use ck_economy::daily_ledger::Segment;
use ck_economy::fixtures::evening_keeping::farm;
use ck_economy::fractions::Fraction;
use ck_economy::internal::consumption::salting::good;
use ck_economy::internal::consumption::state_records::evening::EveningWork;
use ck_economy::internal::salting::GOOD;
use ck_economy::{fixtures, fixtures as swap_tests};
use ck_sim::Date;
use std::collections::BTreeMap;

const SALTER: [(&str, u32); 1] = [("meat_salting", 1)];

/// Oats feed everyone, no meat spoils, and there is room for any amount of what is kept.
fn rules() -> Rules {
    let mut rules = fixtures::evening_keeping::rules("oats", 0);
    for id in [GOOD, "cured_fish"] {
        let good = fixtures::good(&rules, id);
        rules.goods[good].volume_ml = 1;
        rules.goods[good].pop_limit_milli = 1_000_000_000;
    }
    rules
}

/// A home with a farm that has a salter, and fresh pork, salt and barrels for 300 pounds.
fn salter(rules: &Rules) -> PlaceState {
    let store = [("pork", 334), ("sea_salt", 60), ("hardwood", 20)];
    farm(rules, &SALTER, 1, &store)
}

/// A second farm like the first, and a storehouse with an account for the home.
fn two_salters(rules: &Rules) -> PlaceState {
    let mut place = salter(rules);
    place.buildings.push(place.buildings[0].clone());
    let own = place.pops[0].employment[0].clone();
    place.pops[0].employment.push(own);
    let store = swap_tests::add_building(rules, &mut place, "storehouse", 1);
    let salted = good(rules).unwrap();
    let mut accounts = ck_economy::internal::opening::empty_storehouse_accounts(rules, 1);
    accounts.pops[0][salted] = 100;
    place.buildings[store].storehouse_accounts = Some(accounts);
    place.buildings[store].stock[salted] = 100;
    place
}

/// Works `days` of salting with these tools at each of the first farms, and returns the pounds that each has made since the start.
fn evening(
    rules: &Rules,
    place: &mut PlaceState,
    days: &[Fraction],
    tools: &Fraction,
    book: &ContractBook,
    on_plates: u128,
) -> (Vec<u64>, Segment) {
    let definition = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut rows: Vec<EveningWork> = Vec::new();
    for (index, days) in days.iter().enumerate() {
        let building = &place.buildings[index];
        let mut left = vec![Vec::new(); definition.unwrap().methods.len()];
        for level in &building.level_records {
            left[level.method as usize].push((level.number, days.clone()));
        }
        let levels = building.level_records.len();
        let (factors, tools) = (vec![1000; levels], vec![tools.clone(); levels]);
        rows.extend(work_left(rules, building, index, &left, &factors, &tools).unwrap());
    }
    let date = Date {
        year: 768,
        month: 6,
        day: 6,
        hour: 18,
    };
    let prices = place.prices_milli.clone();
    let opening = total_stored_goods(rules, place).unwrap();
    let kept = work_place(rules, place, book, &prices, date, &rows, opening, on_plates).unwrap();
    assert!(kept.segment.reconciles());
    let salted = good(rules).unwrap();
    let made = place.buildings[..days.len()].iter();
    let made = made.map(|farm| farm.current_made.get(salted).copied().unwrap_or(0));
    (made.collect(), kept.segment)
}

/// The days of work for so many pounds with iron tools.
fn for_pounds(pounds: u64) -> Fraction {
    Fraction::ratio(u128::from(pounds) * 20, 1000)
}

fn iron() -> Fraction {
    Fraction::integer(1)
}

/// What the farm has opened of its salt, in thousandths, less what lies open in it still.
fn salt_used(rules: &Rules, place: &PlaceState, before: u64) -> u64 {
    let farm = &place.buildings[0];
    let left = farm.stock[fixtures::good(rules, "sea_salt")];
    let open = farm.recipe_state.pantry_milli.get("sea_salt").copied();
    (before - left) * 1000 - open.unwrap_or(0)
}

#[test]
fn the_salters_of_a_place_share_what_it_wants() {
    let rules = rules();
    let salted = good(&rules).unwrap();
    let none = ContractBook::default();
    // The first can make as much as its work, and the second no more than the first leaves of 428.
    for (first, made) in [(300, [300, 128]), (100, [100, 300]), (0, [0, 300])] {
        let mut place = two_salters(&rules);
        place.pops[0].stock[salted] = 300;
        place.buildings[1].stock[salted] = 600;
        place.salted_meat_orders = 1428;
        let days = [for_pounds(first), for_pounds(300)];
        let (all, _) = evening(&rules, &mut place, &days, &iron(), &none, 0);
        assert_eq!(all, made);
        // The next evening finds what was made in the stores.
        let left = 428 - made[0] - made[1];
        let before = all;
        let (all, _) = evening(&rules, &mut place, &days[1..], &iron(), &none, 0);
        assert_eq!(all[0] - before[0], left.min(300 - made[0]), "{first}");
    }
}

#[test]
fn a_place_that_has_what_it_wants_takes_no_work_and_no_salt() {
    let rules = rules();
    let salted = good(&rules).unwrap();
    for (orders, held, made) in [(0, 0, 0), (50, 50, 0), (50, 60, 0), (50, 49, 1)] {
        let mut place = salter(&rules);
        place.pops[0].stock[salted] = held;
        place.salted_meat_orders = orders;
        let before = place.clone();
        let book = ContractBook::default();
        let (all, segment) = evening(&rules, &mut place, &[for_pounds(9)], &iron(), &book, 0);
        assert_eq!(all, [made], "{orders} {held}");
        if made == 0 {
            assert_eq!(segment.opening, segment.closing);
            assert_eq!(place, before);
        }
    }
    // What an estate holds is nobody's to eat, so it is still wanted.
    let mut place = salter(&rules);
    place.pops[0].stock[salted] = 50;
    place.salted_meat_orders = 50;
    let heir = place.pops[0].id;
    let hold = EstateHold {
        pop: heir,
        place: place.id.clone(),
        personal: BTreeMap::from([(u32::try_from(salted).unwrap(), 8)]),
        ..EstateHold::default()
    };
    let mut book = ContractBook::default();
    book.estates.insert(heir, hold);
    let (all, _) = evening(&rules, &mut place, &[for_pounds(9)], &iron(), &book, 0);
    assert_eq!(all, [8]);
}

#[test]
fn half_a_pound_on_a_plate_leaves_room_for_half_a_batch() {
    let rules = rules();
    let salted = good(&rules).unwrap();
    let pound = rules.goods[salted].kcal;
    let book = ContractBook::default();
    let mut place = salter(&rules);
    place.salted_meat_orders = 10;
    place.pops[0].stock[salted] = 9;
    // Of the open pound the home has half on its plate.
    place.pops[0].consumption.pantry_kcal = vec![0; rules.goods.len()];
    place.pops[0].consumption.pantry_kcal[salted] = pound;
    let half = pound / 2;
    let days = [for_pounds(9)];
    let salt = place.buildings[0].stock[fixtures::good(&rules, "sea_salt")];
    let (all, _) = evening(&rules, &mut place, &days, &iron(), &book, half.into());
    assert_eq!(all, [0]);
    let carry = |place: &PlaceState| {
        place.buildings[0]
            .recipe_state
            .output_milli
            .get(GOOD)
            .copied()
    };
    assert_eq!(carry(&place), Some(500));
    assert_eq!(salt_used(&rules, &place, salt), 100);
    // The home eats, and the half pound that is made and lies nowhere yet still counts.
    place.pops[0].consumption.pantry_kcal[salted] -= half;
    let before = place.clone();
    evening(&rules, &mut place, &days, &iron(), &book, 0);
    assert_eq!(place, before);
    // A pound is eaten.
    place.pops[0].stock[salted] -= 1;
    let (all, _) = evening(&rules, &mut place, &days, &iron(), &book, 0);
    assert_eq!((all, carry(&place)), (vec![1], Some(500)));
    assert_eq!(salt_used(&rules, &place, salt), 300);
}

#[test]
fn poor_tools_make_less_and_use_less() {
    let rules = rules();
    let book = ContractBook::default();
    let pork = fixtures::good(&rules, "pork");
    for (tools, wanted, made, salt) in [
        (iron(), 1000, 4, 800),
        (Fraction::ratio(3, 4), 1000, 3, 600),
        (Fraction::ratio(1, 2), 1000, 2, 400),
        (Fraction::ratio(3, 4), 2, 2, 400),
        (Fraction::ratio(1, 2), 1, 1, 200),
    ] {
        let mut place = salter(&rules);
        place.salted_meat_orders = wanted;
        let before = place.buildings[0].stock.clone();
        let days = [for_pounds(4)];
        let (all, _) = evening(&rules, &mut place, &days, &tools, &book, 0);
        assert_eq!(all, [made]);
        let held = before[fixtures::good(&rules, "sea_salt")];
        assert_eq!(salt_used(&rules, &place, held), salt);
        // A pound of pork gives 1,350 of the 1,500 that a pound of salted meat takes.
        let farm = &place.buildings[0];
        let open = farm.recipe_state.pantry_milli.get("pork").copied();
        let used = (before[pork] - farm.stock[pork]) * 1000 - open.unwrap_or(0);
        assert!(used.abs_diff(made * 1500 * 1000 / 1350) <= 1, "{used}");
    }
}

#[test]
fn a_curer_works_on_where_nobody_wants_salted_meat() {
    let rules = rules();
    let levels = [("fish_curing", 1), ("meat_salting", 1)];
    let store = [
        ("pork", 100),
        ("white_fish", 100),
        ("sea_salt", 60),
        ("hardwood", 20),
    ];
    let cured = fixtures::good(&rules, "cured_fish");
    let slow = Fraction::ratio(1, 2);
    let made = [0, 1000].map(|orders| {
        let mut place = farm(&rules, &levels, 2, &store);
        place.salted_meat_orders = orders;
        let days = [Fraction::ratio(120, 1000)];
        let book = ContractBook::default();
        let (all, _) = evening(&rules, &mut place, &days, &slow, &book, 0);
        (place.buildings[0].current_made[cured], all[0])
    });
    // Four batches of fish at half their yield, and six of meat in half the time.
    assert_eq!(made, [(2, 0), (2, 3)]);
}

#[test]
fn the_smaller_of_what_is_wanted_and_what_finds_room_is_made() {
    use crate::dated_alms::StandingRooms;
    use ck_economy::internal::consumption::overflow_routes::Rooms;
    use ck_economy_production::internal::consumption_tests::stock_receipts::own_store_room;
    let mut rules = fixtures::evening_keeping::room::rules("oats", 0);
    let pork = fixtures::good(&rules, "pork");
    rules.goods[pork].stacked_outside = true;
    let good = good(&rules).unwrap();
    let wrought = fixtures::good(&rules, "wrought_iron");
    let made = |wanted: u64| {
        // The farm's store has room for twenty pounds, and the home for none.
        let mut place = salter(&rules);
        let held = own_store_room(&rules, &place.buildings[0], good).unwrap() - 20;
        place.buildings[0].stock[good] = held;
        let room = |place: &PlaceState| {
            let rooms = StandingRooms {
                rules: &rules,
                place,
                good,
            };
            rooms.home(0).unwrap()
        };
        let [each, filler] = [good, wrought].map(|good| rules.goods[good].volume_ml);
        place.pops[0].stock[wrought] += room(&place) * each / filler;
        assert_eq!(room(&place), 0);
        place.salted_meat_orders = u128::from(held + wanted);
        let salt = place.buildings[0].stock[fixtures::good(&rules, "sea_salt")];
        let book = ContractBook::default();
        let (all, _) = evening(&rules, &mut place, &[for_pounds(300)], &iron(), &book, 0);
        assert_eq!(salt_used(&rules, &place, salt), all[0] * 200);
        all[0]
    };
    assert_eq!([5, 19, 20, 21, 1000].map(made), [5, 19, 20, 20, 20]);
}
