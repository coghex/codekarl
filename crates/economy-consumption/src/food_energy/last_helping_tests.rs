//! The hungry eat at supper what would spoil in the buildings overnight (CK-832).

use super::*;
use crate::contracts::{ContractBook, EstateHold, Resource};
use crate::food_energy::last_helping::Shared;
use ck_economy::FoodPart;
use ck_economy::fixtures;
use std::collections::BTreeMap;

const HUNGRY: usize = 0;
const RATIONED: usize = 1;
const FED: usize = 2;

/// Of each home: what it burns, the oats in its pantry, and the days until it has food again.
const HOMES: [(u64, u64, u64); 3] = [
    (12_000, 3_000, 100),
    (8_000, 10_000, 10),
    (12_000, 12_000, 1),
];

/// Homes that eat three parts of fish to one of milk. Three tenths of the fish spoil in a night and half of the milk, in any building.
fn fresh() -> (Rules, usize, usize) {
    let diet: &[(&str, u16)] = &[("fish", 750), ("dairy", 250)];
    let mut rules = rules([diet; 2]);
    for kind in &mut rules.buildings {
        kind.spoil_pm = ck_economy::SpoilageModifiers {
            default_pm: 1000,
            ..kind.spoil_pm.clone()
        };
        kind.spoil_pm.goods.clear();
        kind.spoil_pm.classes.clear();
    }
    let (fish, milk) = (good(&rules, "white_fish"), good(&rules, "cow_milk"));
    for (good, kcal, rate) in [(fish, 370, 300_000), (milk, 3_000, 500_000)] {
        assert_eq!(rules.goods[good].kcal, kcal);
        assert_eq!(rules.goods[good].spoil_ppm, rate);
    }
    (rules, fish, milk)
}

/// Three homes, and a farm that belongs to none of them.
fn village(rules: &Rules, stock: &[(usize, u64)]) -> PlaceState {
    let mut place = fixtures::place(rules, 3);
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.kind = "peasant".into();
        pop.id = ck_sim::pop_id(index as u64 + 1);
        (pop.workers, pop.dependents) = (10, 0);
    }
    let farm = swap_tests::add_building(rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    support::sync_levels(rules, building);
    for &(good, units) in stock {
        building.stock[good] = units;
    }
    for (pop, (_, oats, _)) in place.pops.iter_mut().zip(HOMES) {
        pop.consumption.pantry_kcal = vec![0; rules.goods.len()];
        pop.consumption.pantry_kcal[good(rules, "oats")] = oats;
    }
    support::prepare_test_people(&mut place);
    let (owners, _) = crate::daily_ownership(&mut place, rules.goods.len()).unwrap();
    assert_eq!(owners[farm], [0; 3]);
    place
}

struct Evening {
    /// The place as the ordinary meal left it, and after the whole supper.
    meal: PlaceState,
    place: PlaceState,
    helpings: Helpings,
    meals: Vec<Option<NoonMeal>>,
    /// The units that were opened of each good in the last helping.
    opened: Vec<u64>,
    benefits: [u128; 3],
}

fn sit(rules: &Rules, place: PlaceState, book: &ContractBook) -> Evening {
    sit_without(rules, place, book, None)
}

/// The same where one of the homes eats elsewhere.
fn sit_without(
    rules: &Rules,
    mut place: PlaceState,
    book: &ContractBook,
    away: Option<usize>,
) -> Evening {
    let foods = Foods::new(&rules.goods).unwrap();
    let prices = place.prices_milli.clone();
    let (owners, allowances) = crate::daily_ownership(&mut place, rules.goods.len()).unwrap();
    let table = Table {
        rules,
        foods: &foods,
        prices: &prices,
        owners: &owners,
        no_supper: &[0, 1, 2].map(|pop| Some(pop) == away),
        latitude: 530_000,
        date: NIGHT,
    };
    let mut ledger = DailyConsumptionLedger::place_totals(rules);
    let locks = PlaceEstateLocks::snapshot(&place, book).unwrap();
    let mut evening = table.lay(&place, locks, allowances).unwrap();
    let mut meals = Vec::new();
    for (pop, (burn, _, days)) in HOMES.into_iter().enumerate() {
        if Some(pop) == away {
            meals.push(None);
            continue;
        }
        evening.households[pop].total = burn;
        let ahead = FoodAhead::by_day(days, 0);
        let place = &mut place;
        let meal = table.begin_ahead_of(&ahead, place, &mut evening, pop, None, &mut ledger);
        meals.push(Some(meal.unwrap()));
    }
    for (pop, meal) in meals.iter_mut().enumerate() {
        if let Some(meal) = meal {
            let eaten = table.finish(&mut place, &mut evening, pop, meal, &mut ledger);
            eaten.unwrap();
        }
    }
    for (meal, eats) in meals.iter().zip([3_000, 4_000, 12_000]) {
        let ate = meal.as_ref().map(|meal| meal.plate.kcal.iter().sum());
        assert_eq!(ate.unwrap_or(eats), eats);
    }
    let meal = place.clone();
    let (opened, benefits) = (ledger.opened.clone(), ledger.opened_benefits_centi);
    let mut helpings = table
        .last_helping(&mut place, &mut evening, &meals, &mut ledger)
        .unwrap();
    let opened: Vec<_> = ledger
        .opened
        .iter()
        .zip(&opened)
        .map(|(now, before)| now - before)
        .collect();
    assert!(helpings.balance(rules, &opened));
    let meals = meals.into_iter().enumerate().map(|(pop, meal)| {
        let early = helpings.plates.get(&pop).cloned();
        let place = &mut place;
        meal.map(|meal| {
            let settled = table.settle(place, &evening, pop, Some(meal), early, &mut ledger);
            settled.unwrap()
        })
    });
    let meals = meals.collect();
    helpings.opened.sort_unstable();
    assert_eq!(
        ledger.opened_benefits_centi, benefits,
        "it is no home's own opening"
    );
    Evening {
        meal,
        place,
        helpings,
        meals,
        opened,
        benefits,
    }
}

/// The calories of fish, of milk and of all food that a home ate.
fn ate(night: &Evening, pop: usize, fish: usize, milk: usize) -> [u64; 3] {
    let meal = night.meals[pop].as_ref().unwrap();
    let ate = |good: usize| u64::try_from(meal.eaten_by_good[good]).unwrap();
    [ate(fish), ate(milk), meal.realised]
}

#[test]
fn the_hungriest_eats_first_of_what_would_spoil_and_by_its_diet() {
    let (rules, fish, milk) = fresh();
    let book = ContractBook::default();
    // 19 pounds of the fish would spoil, and 5 gallons of the milk.
    let night = sit(&rules, village(&rules, &[(fish, 66), (milk, 10)]), &book);
    // The first home had a quarter of its need, and the other half. The first fills its gap of 9,000 by its diet. The other finds the
    // rest of the fish and its share of the milk, and more milk for what the fish lacks.
    assert_eq!(ate(&night, HUNGRY, fish, milk), [6_750, 2_250, 12_000]);
    assert_eq!(ate(&night, RATIONED, fish, milk), [280, 3_720, 8_000]);
    assert_eq!(night.helpings.opened, [(0, milk, 2), (0, fish, 19)]);
    assert_eq!((night.opened[fish], night.opened[milk]), (19, 2));
    let left = night.helpings.foods.values().copied().collect::<Vec<_>>();
    let shared = |eaten, left| Shared { eaten, left };
    assert!(left.contains(&shared(7_030, 0)) && left.contains(&shared(5_970, 30)));
    let farm = &night.place.buildings[0];
    assert_eq!((farm.stock[fish], farm.stock[milk]), (47, 8));
    for (pop, home) in night.place.pops.iter().enumerate() {
        let before = &night.meal.pops[pop];
        assert_eq!(home.stock, before.stock);
        assert_eq!(home.consumption.pantry_kcal, before.consumption.pantry_kcal);
        assert_eq!(home.consumption.food_part_pm, 1000);
        assert_eq!(home.consumption.last_food_eaten, HOMES[pop].0);
    }

    // The home that had its fill is as it was without that food.
    let bare = sit(&rules, village(&rules, &[]), &book);
    assert!(bare.helpings.plates.is_empty() && bare.helpings.opened.is_empty());
    assert!(night.place.pops[FED] == bare.place.pops[FED]);
    assert_eq!(bare.place.pops[HUNGRY].consumption.food_part_pm, 250);
    assert_eq!(night.benefits, bare.benefits);

    // A home that eats elsewhere has none of it.
    let stock = [(fish, 66), (milk, 10)];
    let night = sit_without(&rules, village(&rules, &stock), &book, Some(HUNGRY));
    assert!(night.meals[HUNGRY].is_none());
    assert_eq!(ate(&night, RATIONED, fish, milk), [3_000, 1_000, 8_000]);
    assert_eq!(night.helpings.opened, [(0, milk, 1), (0, fish, 9)]);
}

#[test]
fn a_store_that_would_lose_nothing_free_gives_nothing() {
    let (rules, fish, milk) = fresh();
    // Three pounds of fish do not lose one in a night.
    let place = village(&rules, &[(fish, 3), (milk, 1)]);
    let night = sit(&rules, place, &ContractBook::default());
    assert!(night.helpings.opened.is_empty());
    assert_eq!(night.place.buildings, night.meal.buildings);
    assert_eq!(ate(&night, HUNGRY, fish, milk), [0, 0, 3_000]);
}

#[test]
fn holds_and_all_of_the_workers_part_stay_backed() {
    let (rules, fish, _) = fresh();
    let key = u32::try_from(fish).unwrap();
    let hold = |place: &PlaceState, units: u64| {
        // It holds the eleven older pounds first.
        let made = units.saturating_sub(11);
        let made = BTreeMap::from([(0, BTreeMap::from([(key, made)]))]);
        let hold = EstateHold {
            building_made: made,
            pop: place.pops[0].id,
            place: place.id.clone(),
            buildings: BTreeMap::from([(0, BTreeMap::from([(Resource::Good(key), units)]))]),
            ..Default::default()
        };
        let mut book = ContractBook::default();
        book.estates.insert(7, hold);
        book
    };
    // Of 66 pounds 19 would spoil. An estate holds some of them, and some are the workers', though fewer count today.
    for (estate, units, counts, gives) in [
        (0, 0, 0, 19),
        (47, 0, 0, 19),
        (50, 0, 0, 16),
        (0, 50, 20, 16),
        (0, 50, 50, 16),
        (10, 50, 20, 6),
        (16, 50, 20, 0),
    ] {
        let mut place = village(&rules, &[(fish, 66)]);
        let book = if estate > 0 {
            hold(&place, estate)
        } else {
            ContractBook::default()
        };
        if units > 0 {
            let part = FoodPart {
                units,
                counts,
                carry: 0,
            };
            place.buildings[0].workers_part.foods.insert(key, part);
        }
        // All but eleven pounds are of this month. The older ones go first, and the workers hold of the new ones.
        place.buildings[0].monthly_make.insert(key, 55);
        let night = sit(&rules, place, &book);
        assert_eq!(night.opened[fish], gives, "{estate} {units} {counts}");
        let farm = &night.place.buildings[0];
        assert_eq!(farm.stock[fish], 66 - gives);
        let part = farm.workers_part.foods.get(&key).copied();
        let part = part.unwrap_or_default();
        assert_eq!((part.units, part.counts), (units, counts));
        assert!(farm.stock[fish] >= estate + units);
        let free_old = 11_u64.saturating_sub(estate);
        assert_eq!(farm.monthly_make[&key], 55 - gives.saturating_sub(free_old));
    }
}

#[test]
fn a_storehouse_gives_of_the_common_store_alone() {
    let (rules, fish, _) = fresh();
    let key = u32::try_from(fish).unwrap();
    let mut place = village(&rules, &[]);
    let house = swap_tests::storehouse(&rules, &mut place);
    swap_tests::account(&mut place, house, FED, fish, 1_000);
    let store = &mut place.buildings[house];
    store.stock[fish] += 66;
    store.storehouse_accounts.as_mut().unwrap().communal[fish] = 66;
    store.recipe_state.communal_spoilage.set(key, 660_000);
    // The home with an account there eats elsewhere, and its fish stays its own.
    let night = sit_without(&rules, place, &ContractBook::default(), Some(FED));
    // The age makes it a pound more, and goes with the units.
    assert_eq!(night.helpings.opened, [(house, fish, 20)]);
    let store = &night.place.buildings[house];
    let accounts = store.storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops[FED][fish], 1_000);
    assert_eq!((accounts.communal[fish], store.stock[fish]), (46, 1_046));
    assert_eq!(store.recipe_state.communal_spoilage.get(key), 460_000);
    let early = store.recipe_state.eaten_early.get(key);
    assert_eq!((early.units, early.age), (20, 200_000));
}
