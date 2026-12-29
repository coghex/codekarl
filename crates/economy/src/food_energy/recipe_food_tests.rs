//! A hungry home eats of the barley that its farm keeps for ale (CK-795).

use super::*;
use crate::contracts::{ContractBook, EstateHold, Resource};
use std::collections::BTreeMap;

const BUSHEL: u64 = 67_600;
const BURN: u64 = 12_000;

/// The rules of these cases: homes that eat oats and barley. The barley lacks nothing, and the oats have no iron.
fn grain() -> Rules {
    let diet: &[(&str, u16)] = &[("oats", 500), ("barley", 500)];
    let mut rules = rules([diet; 2]);
    let (oats, barley) = (good(&rules, "oats"), good(&rules, "barley"));
    rules.goods[oats].iron_mg = 0;
    assert_eq!(rules.goods[barley].kcal, BUSHEL);
    rules
}

/// A farm that brews, with so much barley, all of it kept for the ale. `owners` homes own it in equal shares; nobody lives in the others.
/// The homes have nothing to eat but these calories of oats in their pantries.
fn brewers(rules: &Rules, owners: usize, barley: u64, pantries: [u64; 2]) -> PlaceState {
    let mut place = farm(rules, &["brewing"], &[("barley", barley)], &[]);
    for (pop, kcal) in pantries.into_iter().enumerate() {
        if pop >= owners {
            swap_tests::own(&mut place, 0, pop, 0);
            place.pops[pop].workers = 0;
        }
        place.pops[pop].consumption.pantry_kcal = vec![0; rules.goods.len()];
        place.pops[pop].consumption.pantry_kcal[good(rules, "oats")] = kcal;
    }
    support::prepare_test_people(&mut place);
    let prices = place.prices_milli.clone();
    let kept = crate::building_supply_protection(rules, &place, &prices).unwrap();
    assert_eq!(kept.1[0][good(rules, "barley")], barley, "all is kept");
    place
}

/// What the homes did at one supper.
#[derive(Debug, PartialEq, Eq)]
struct Supper {
    /// What each home ate of oats and of barley.
    ate: [[u64; 2]; 2],
    /// The barley left in each pantry, and its age.
    pantry: [(u64, u128); 2],
    /// The bushels of barley at each home, in the farm, and opened in all.
    home: [u64; 2],
    farm: u64,
    opened: u64,
}

/// One supper of homes that burn so much, have this many days to go with nothing coming, and eat in this order.
fn sit(
    rules: &Rules,
    place: &mut PlaceState,
    book: &ContractBook,
    burns: [u64; 2],
    days: u64,
    order: &[usize],
) -> Supper {
    let foods = Foods::new(&rules.goods).unwrap();
    let prices = place.prices_milli.clone();
    let (owners, allowances) = crate::daily_ownership(place, rules.goods.len()).unwrap();
    let table = Table {
        rules,
        foods: &foods,
        prices: &prices,
        owners: &owners,
        no_supper: &[false; 2],
        latitude: 530_000,
        date: NIGHT,
    };
    let mut ledger = DailyConsumptionLedger::place_totals(rules);
    let locks = PlaceEstateLocks::snapshot(place, book).unwrap();
    let mut evening = table.lay(place, locks, allowances).unwrap();
    let ahead = FoodAhead::by_day(days, 0);
    let mut meals = Vec::new();
    for &pop in order {
        evening.households[pop].total = burns[pop];
        let meal = table.begin_ahead_of(&ahead, place, &mut evening, pop, None, &mut ledger);
        meals.push((pop, meal.unwrap()));
    }
    let received = nobody(place);
    let locks = PlaceEstateLocks::snapshot(place, book).unwrap();
    table
        .after_keeper(place, &mut evening, locks, &received)
        .unwrap();
    let (oats, barley) = (good(rules, "oats"), good(rules, "barley"));
    let mut ate = [[0; 2]; 2];
    for (pop, mut meal) in meals {
        let eaten = table.finish(place, &mut evening, pop, &mut meal, &mut ledger);
        eaten.unwrap();
        let eaten = table.settle(place, &evening, pop, Some(meal), None, &mut ledger);
        let eaten = eaten.unwrap().eaten_by_good;
        ate[pop] = [oats, barley].map(|good| u64::try_from(eaten[good]).unwrap());
    }
    let key = u32::try_from(barley).unwrap();
    let pantry = [0, 1].map(|pop| {
        let own = &place.pops[pop].consumption;
        (own.pantry_kcal[barley], own.pantry_spoilage.get(key))
    });
    Supper {
        ate,
        pantry,
        home: [0, 1].map(|pop: usize| place.pops[pop].stock[barley]),
        farm: place.buildings[0].stock[barley],
        opened: ledger.opened[barley],
    }
}

#[test]
fn a_home_asks_by_the_barley_that_is_kept_for_ale() {
    let rules = grain();
    let half = BURN / 2;
    for (bushels, eats) in [(18, BURN), (10, 6_760), (0, 0)] {
        let mut place = brewers(&rules, 1, bushels, [0; 2]);
        let night = sit(
            &rules,
            &mut place,
            &ContractBook::default(),
            [BURN, 0],
            100,
            &[0],
        );
        assert_eq!(night.ate[0], [0, eats], "{bushels}");
        assert!(bushels == 0 || eats > half);
        let opened = u64::from(bushels > 0);
        assert_eq!((night.farm, night.opened), (bushels - opened, opened));
        assert_eq!(
            (night.pantry[0].0, night.home[0]),
            (opened * BUSHEL - eats, 0)
        );
    }
}

#[test]
fn a_home_fetches_the_barley_before_it_kills_its_cow() {
    let rules = grain();
    for (bushels, lives) in [(10, true), (0, false)] {
        let mut place = brewers(&rules, 1, bushels, [0; 2]);
        place.buildings[0].herds = vec![0; rules.herd_species.len()];
        place.buildings[0].herds[0] = 1;
        place.pops[0].consumption.food_part_pm = 0;
        let night = sit(
            &rules,
            &mut place,
            &ContractBook::default(),
            [BURN, 0],
            100,
            &[0],
        );
        if lives {
            assert_eq!(night.ate[0], [0, 6_760]);
            assert_eq!((night.pantry[0].0, night.farm), (60_840, 9));
        }
        assert_eq!(place.buildings[0].herds[0], u64::from(lives));
    }
}

/// Two equal owners and two bushels a third gone: the first home lacks 1,000 calories of its day, and the second has all of it, but no iron.
fn two_owners(rules: &Rules, pantries: [u64; 2], bushels: u64) -> PlaceState {
    let mut place = brewers(rules, 2, bushels, pantries);
    let key = u32::try_from(good(rules, "barley")).unwrap();
    let ages = &mut place.buildings[0].recipe_state.stock_spoilage;
    ages.set(key, 600_000);
    place
}

#[test]
fn a_hungry_owner_opens_a_bushel_and_a_fed_one_none() {
    let rules = grain();
    let book = ContractBook::default();
    let start = two_owners(&rules, [BURN - 1_000, 400_000], 2);
    let mut nights = Vec::new();
    for order in [[0, 1], [1, 0], [0, 1]] {
        let mut place = start.clone();
        let night = sit(&rules, &mut place, &book, [BURN; 2], 1, &order);
        assert_eq!(night.ate[0], [BURN - 1_000, 1_000]);
        assert_eq!(night.ate[1][1], 0, "iron alone opens nothing");
        assert!(night.ate[1][0] >= BURN);
        assert_eq!(night.pantry[0].0, BUSHEL - 1_000);
        assert!(night.pantry[0].1 > 0, "it keeps its age");
        assert_eq!(night.pantry[1], (0, 0));
        assert_eq!((night.home, night.farm, night.opened), ([0; 2], 1, 1));
        let key = u32::try_from(good(&rules, "barley")).unwrap();
        let left = place.buildings[0].recipe_state.stock_spoilage.get(key);
        assert_eq!(left, 300_000);
        nights.push(night);
    }
    assert_eq!(nights[0], nights[1]);
    assert_eq!(nights[0], nights[2]);
}

#[test]
fn a_hungry_owner_leaves_the_other_owners_bushel() {
    let rules = grain();
    let book = ContractBook::default();
    let burns = [140_000, BURN];
    let start = two_owners(&rules, [0, 40_000_000], 2);
    let mut nights = Vec::new();
    for order in [[0, 1], [1, 0]] {
        let mut place = start.clone();
        let night = sit(&rules, &mut place, &book, burns, 1_000, &order);
        // It asks for 70,000. Its bushel comes home before the meal, and the draw after it finds no more that is its own.
        assert_eq!(night.ate[0], [0, BUSHEL]);
        assert_eq!(night.pantry, [(0, 0); 2]);
        assert_eq!((night.home, night.farm, night.opened), ([0; 2], 1, 1));
        assert_eq!(night.ate[1][1], 0);
        nights.push(night);
    }
    assert_eq!(nights[0], nights[1]);
    // With twice the barley the same home has its 70,000.
    let mut place = two_owners(&rules, [0, 40_000_000], 4);
    let night = sit(&rules, &mut place, &book, burns, 1_000, &[0, 1]);
    assert_eq!(night.ate[0], [0, 70_000]);
    assert_eq!((night.farm, night.opened), (2, 2));
}

#[test]
fn what_an_estate_holds_is_not_the_brewers_to_give() {
    let rules = grain();
    let mut place = brewers(&rules, 1, 2, [BURN - 1_000, 0]);
    let barley = u32::try_from(good(&rules, "barley")).unwrap();
    for (held, eats) in [(1, 1_000), (2, 0)] {
        let hold = EstateHold {
            pop: place.pops[0].id,
            place: place.id.clone(),
            buildings: BTreeMap::from([(0, BTreeMap::from([(Resource::Good(barley), held)]))]),
            ..Default::default()
        };
        let mut book = ContractBook::default();
        book.estates.insert(7, hold);
        let mut night = place.clone();
        let night = sit(&rules, &mut night, &book, [BURN, 0], 1, &[0]);
        assert_eq!(night.ate[0], [BURN - 1_000, eats], "{held} held");
        assert_eq!(night.farm, 2 - u64::from(eats > 0));
    }
    // Salt for the curer is no food.
    let salt = good(&rules, "sea_salt");
    place.buildings[0].stock[salt] = 5;
    sit(
        &rules,
        &mut place,
        &ContractBook::default(),
        [BURN, 0],
        1,
        &[0],
    );
    assert_eq!(place.buildings[0].stock[salt], 5);
}
