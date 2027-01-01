//! A hungry home eats of the barley that its farm keeps for ale (CK-795).

use super::*;
use crate::contracts::{ContractBook, EstateHold, Resource};
use crate::food_energy::last_helping::Helpings;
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
    let mut plates = [None, None];
    for (pop, mut meal) in meals {
        let eaten = table.finish(place, &mut evening, pop, &mut meal, &mut ledger);
        eaten.unwrap();
        plates[pop] = Some(meal);
    }
    let helpings = Helpings::default();
    table
        .last_resort(
            place,
            &mut evening,
            &mut plates,
            &helpings,
            |_| None,
            &mut ledger,
        )
        .unwrap();
    let mut ate = [[0; 2]; 2];
    for &pop in order {
        let meal = plates[pop].take();
        let eaten = table.settle(place, &evening, pop, meal, None, &mut ledger);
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

/// The same rules with barley that must be milled first. Homes ask for oats alone.
fn unmilled() -> Rules {
    let oats: &[(&str, u16)] = &[("oats", 1000)];
    let mut rules = rules([oats; 2]);
    let barley = good(&rules, "barley");
    crate::food_plan::tests::mark(&mut rules.goods[barley]);
    assert_eq!(rules.goods[barley].food_value(), BUSHEL);
    rules.clone()
}

/// A supper of the first home alone, with nothing coming for a hundred days.
fn alone(rules: &Rules, place: &mut PlaceState) -> Supper {
    sit(rules, place, &ContractBook::default(), [BURN, 0], 100, &[0])
}

#[test]
fn ck895_a_last_resort_ends_at_half_of_the_burn() {
    let rules = unmilled();
    // By the oats that it has ready: it eats the barley that is kept for the ale, and never for more than half a day's burn in all.
    for (ready, raw) in [(0, 6_000), (2_400, 3_600), (5_999, 1), (6_000, 0)] {
        let mut place = brewers(&rules, 1, 1, [ready, 0]);
        let night = alone(&rules, &mut place);
        assert_eq!(night.ate[0], [ready, raw]);
        let opened = u64::from(raw > 0);
        assert_eq!((night.farm, night.opened), (1 - opened, opened));
        assert_eq!(night.pantry[0].0, opened * BUSHEL - raw);
    }
}

#[test]
fn ck895_what_is_left_of_a_bushel_is_the_next_last_resort() {
    let rules = unmilled();
    let barley = good(&rules, "barley");
    let mut place = brewers(&rules, 1, 2, [0; 2]);
    let night = alone(&rules, &mut place);
    assert_eq!((night.pantry[0].0, night.farm), (61_600, 1));
    // No ordinary meal counts it as food, and no market has it. The next nights eat it before they open another, also after a reload.
    assert_eq!(rules.goods[barley].ready_part(61_600), 0);
    let mut again = crate::food_plan::reader_tests::reload(&place);
    let nights = [&mut place, &mut again].map(|place| alone(&rules, place));
    assert_eq!(nights[0], nights[1]);
    assert_eq!(nights[0].ate[0], [0, 6_000]);
    assert_eq!((nights[0].pantry[0].0, nights[0].farm), (55_600, 1));
    assert_eq!(nights[0].opened, 0);
}

#[test]
fn ck895_all_sources_together_give_one_allowance() {
    let rules = unmilled();
    let barley = good(&rules, "barley");
    // A bushel at home goes before the one in the farm, and both together give no more than one.
    let mut place = brewers(&rules, 1, 1, [0; 2]);
    place.pops[0].stock[barley] = 1;
    let night = alone(&rules, &mut place);
    assert_eq!(night.ate[0], [0, 6_000]);
    assert_eq!((night.home[0], night.farm, night.opened), (0, 1, 1));
    // The rest of a bushel and a new one give one allowance too.
    let mut place = brewers(&rules, 1, 1, [0; 2]);
    place.pops[0].consumption.pantry_kcal[barley] = 1_000;
    let night = alone(&rules, &mut place);
    assert_eq!((night.ate[0], night.opened), ([0, 6_000], 1));
    assert_eq!(night.pantry[0].0, BUSHEL - 5_000);
    // So do two grains. The one that loses more goes first.
    let mut two = rules.clone();
    let oats = good(&two, "oats");
    crate::food_plan::tests::mark(&mut two.goods[oats]);
    (two.goods[oats].spoil_ppm, two.goods[barley].spoil_ppm) = (2, 1);
    for diet in two.diet_profiles.values_mut() {
        *diet = BTreeMap::from([("butter".to_owned(), 1000)]);
    }
    let two = two.clone();
    let mut place = brewers(&rules, 1, 1, [0; 2]);
    place.pops[0].consumption.pantry_kcal[oats] = 1_500;
    let night = alone(&two, &mut place);
    assert_eq!(night.ate[0], [1_500, 4_500]);
}

#[test]
fn ck895_a_last_resort_leaves_what_is_not_the_homes() {
    let rules = unmilled();
    let barley = u32::try_from(good(&rules, "barley")).unwrap();
    // Two owners with a bushel each. Whoever comes first, each has its own, and the one that has eaten takes none.
    for (ready, ate, farm) in [([0, 0], [6_000, 6_000], 0), ([0, BURN], [6_000, 0], 1)] {
        let start = brewers(&rules, 2, 2, ready);
        let nights = [[0, 1], [1, 0]].map(|order| {
            let mut place = start.clone();
            let book = ContractBook::default();
            sit(&rules, &mut place, &book, [BURN; 2], 1, &order)
        });
        assert_eq!(nights[0], nights[1]);
        assert_eq!(nights[0].ate.map(|plate| plate[1]), ate);
        assert_eq!(nights[0].farm, farm);
    }
    // One bushel that an estate holds stays, and so does the second home's.
    let mut place = brewers(&rules, 1, 1, [0; 2]);
    let hold = EstateHold {
        pop: place.pops[0].id,
        place: place.id.clone(),
        buildings: BTreeMap::from([(0, BTreeMap::from([(Resource::Good(barley), 1)]))]),
        ..Default::default()
    };
    let mut book = ContractBook::default();
    book.estates.insert(7, hold);
    let night = sit(&rules, &mut place, &book, [BURN, 0], 1, &[0]);
    assert_eq!((night.ate[0], night.farm), ([0, 0], 1));
}

#[test]
fn ck895_what_others_gave_counts_against_the_last_resort() {
    // What a home had at a host's table or of food that would spoil is in what it has eaten.
    let allowance = last_resort::allowance;
    let all = [
        (100_000, 20_000),
        (100_000, 50_000),
        (100_000, 0),
        (12_001, 0),
    ];
    let all = all.map(|(burn, eaten)| allowance(burn, eaten));
    assert_eq!(all, [30_000, 0, 50_000, 6_000]);
}

#[test]
fn ck895_the_cow_dies_only_for_what_the_last_resort_leaves() {
    let rules = unmilled();
    for (bushels, lives) in [(1, true), (0, false)] {
        let mut place = brewers(&rules, 1, bushels, [0; 2]);
        place.buildings[0].herds = vec![0; rules.herd_species.len()];
        place.buildings[0].herds[0] = 1;
        let night = alone(&rules, &mut place);
        assert_eq!(night.ate[0], [0, bushels * 6_000]);
        assert_eq!(place.buildings[0].herds[0], u64::from(lives));
    }
    // Half of an odd burn is rounded down where grain must be milled, whatever the meal was made of, and up elsewhere.
    for (marked, bushels, ready, lives) in [
        (true, 0, 6_000, true),
        (true, 1, 0, true),
        (true, 1, 4_000, true),
        (true, 0, 5_999, false),
        (false, 0, 6_000, false),
        (false, 0, 6_001, true),
    ] {
        let rules = if marked { unmilled() } else { grain() };
        let mut place = brewers(&rules, 1, bushels, [ready, 0]);
        place.buildings[0].herds = vec![0; rules.herd_species.len()];
        place.buildings[0].herds[0] = 1;
        let book = ContractBook::default();
        let night = sit(&rules, &mut place, &book, [BURN + 1, 0], 100, &[0]);
        assert_eq!(night.ate[0][1], bushels * 6_000_u64.saturating_sub(ready));
        let lived = place.buildings[0].herds[0] == 1;
        assert_eq!(lived, lives, "{marked} {bushels} {ready}");
    }
}
