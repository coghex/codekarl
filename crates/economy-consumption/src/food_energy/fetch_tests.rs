//! What a home fetches ahead for its own table (CK-797).

use super::*;
use crate::contracts::{ContractBook, EstateHold};
use crate::culture_goods::CultureGood;
use crate::food_energy::draws_intake_and_targets::draw_kcal_in_turn_cached;
use crate::food_energy::meals_and_nutrients::{OwnTable, prepare_meal};
use crate::food_energy::recipe_food::RecipeFood;
use crate::food_energy::{FoodAhead, meal_diet};
use crate::{DailyConsumptionLedger, FreshRights, swap_tests, tests as support};
use ck_economy::fixtures;
use std::collections::BTreeMap;

/// What the homes of these cases burn in a day, and sixty days of it.
const BURN: u64 = 12_000;
const TARGET: u128 = 720_000;

/// Homes of five grown people that own a farm without work, in equal shares.
struct Case {
    rules: Rules,
    place: PlaceState,
    locks: PlaceEstateLocks,
    allowances: Vec<Vec<u64>>,
}

impl Case {
    fn new(homes: usize) -> Self {
        let mut rules = fixtures::shipped();
        support::flatten_pasture(&mut rules);
        Self::of(rules, homes)
    }

    fn of(rules: Rules, homes: usize) -> Self {
        let mut place = fixtures::place(&rules, homes);
        for pop in &mut place.pops {
            (pop.workers, pop.dependents) = (5, 0);
            pop.stock.fill(0);
            pop.consumption.pantry_kcal = vec![0; rules.goods.len()];
        }
        let farm = swap_tests::add_building(&rules, &mut place, "farm", 1);
        place.buildings[farm].method_levels.fill(0);
        support::sync_levels(&rules, &mut place.buildings[farm]);
        for pop in 0..homes {
            swap_tests::own(&mut place, farm, pop, 1);
        }
        support::prepare_test_people(&mut place);
        let allowances = vec![vec![0; rules.goods.len()]; homes];
        Self {
            rules,
            place,
            locks: PlaceEstateLocks::default(),
            allowances,
        }
    }

    fn good(&self, id: &str) -> usize {
        fixtures::good(&self.rules, id)
    }

    /// Puts food into the first home, in calories, and into the farm, in units.
    fn with(mut self, home: &[(&str, u64)], farm: &[(&str, u64)]) -> Self {
        for &(id, kcal) in home {
            let good = self.good(id);
            self.place.pops[0].consumption.pantry_kcal[good] = kcal;
        }
        for &(id, units) in farm {
            let good = self.good(id);
            self.place.buildings[0].stock[good] = units;
        }
        self
    }

    fn diet(&self, culture: Option<&[CultureGood]>) -> MealDiet {
        meal_diet(
            &self.rules,
            &self.place,
            0,
            &self.place.prices_milli,
            culture,
        )
        .unwrap()
    }

    fn owners(&self) -> Vec<Vec<u64>> {
        let mut place = self.place.clone();
        crate::daily_ownership(&mut place, self.rules.goods.len())
            .unwrap()
            .0
    }

    /// Fetches for the first home, up to `target`. Returns the units it brought, by good.
    fn fetch(&mut self, target: u128) -> BTreeMap<String, u64> {
        let foods = Foods::new(&self.rules.goods).unwrap();
        let diet = self.diet(None);
        let owners = self.owners();
        let prices = self.place.prices_milli.clone();
        let before = self.place.pops[0].stock.clone();
        let errand = Errand {
            rules: &self.rules,
            pop: 0,
            owners: &owners,
            prices: &prices,
            locks: &self.locks,
        };
        let homes = vec![false; self.place.pops.len()];
        let mut rights = FreshRights::new(&foods);
        let mut turn = OwnerTurn::of(0, &homes).with_rights(&mut rights);
        let moved = errand.fetch(
            &mut self.place,
            &mut self.allowances,
            &mut turn,
            &mut MealPlaceCache::at_supper(),
            Wants {
                foods: &foods,
                diet: &diet,
            },
            (target, BURN),
        );
        let after = self.place.pops[0].stock.iter().zip(&before).enumerate();
        let fetched: BTreeMap<_, _> = after
            .filter(|(_, (after, before))| after > before)
            .map(|(good, (after, before))| (self.rules.goods[good].id.clone(), after - before))
            .collect();
        assert_eq!(moved.unwrap(), !fetched.is_empty());
        fetched
    }

    /// The draw as it is everywhere else, without a cache.
    fn draw(&mut self, target: u128) {
        let owners = self.owners();
        let prices = self.place.prices_milli.clone();
        let homes = vec![false; self.place.pops.len()];
        draw_kcal_in_turn_cached(
            &self.rules,
            &mut self.place,
            0,
            &owners,
            &mut self.allowances,
            target,
            &prices,
            &self.locks,
            &mut OwnerTurn::of(0, &homes),
            None,
            None,
        )
        .unwrap();
    }

    /// Leaves the first home room for `millilitres`. Iron, which is no food, fills the rest.
    fn leaves(&mut self, millilitres: u64) {
        let iron = self.good("wrought_iron");
        let of_unit = self.rules.goods[iron].volume_ml;
        let held = self.place.pops[0].stock.iter().zip(&self.rules.goods);
        let held: u64 = held.map(|(units, good)| units * good.volume_ml).sum();
        let filler = 5 * 720_000 - held - millilitres;
        assert_eq!(filler % of_unit, 0);
        self.place.pops[0].stock[iron] += filler / of_unit;
    }

    /// A storehouse that nobody owns, with this in the first home's account and in the common store.
    fn storehouse(mut self, account: &[(&str, u64)], common: &[(&str, u64)]) -> Self {
        let house = swap_tests::storehouse(&self.rules, &mut self.place);
        for &(id, units) in account {
            let good = self.good(id);
            swap_tests::account(&mut self.place, house, 0, good, units);
        }
        for &(id, units) in common {
            let good = self.good(id);
            let building = &mut self.place.buildings[house];
            building.stock[good] += units;
            building.storehouse_accounts.as_mut().unwrap().communal[good] += units;
        }
        support::prepare_test_people(&mut self.place);
        self.allowances = crate::daily_ownership(&mut self.place, self.rules.goods.len())
            .unwrap()
            .1;
        self
    }
}

fn units(rows: &[(&str, u64)]) -> BTreeMap<String, u64> {
    rows.iter()
        .map(|&(id, units)| (id.to_owned(), units))
        .collect()
}

const GRAIN: [(&str, u64); 2] = [("oats", 480_000), ("barley", 120_000)];
const BARN: [(&str, u64); 3] = [("oats", 40), ("cow_cheese", 300), ("salted_meat", 100)];

#[test]
fn a_home_with_grain_fetches_the_cheese_and_the_meat_that_its_diet_lacks() {
    let mut case = Case::new(1).with(&GRAIN, &BARN);
    let expected = units(&[("cow_cheese", 31), ("salted_meat", 19), ("oats", 1)]);
    assert_eq!(case.fetch(TARGET), expected);
    // It holds 724,900 now, and is not under its target.
    assert_eq!(case.fetch(TARGET), units(&[]));

    // Where its limit for cheese does not bind.
    let mut case = Case::new(1).with(&GRAIN, &BARN);
    let cheese = case.good("cow_cheese");
    case.rules.goods[cheese].pop_limit_milli = 100_000;
    let expected = units(&[("cow_cheese", 34), ("salted_meat", 19), ("oats", 1)]);
    assert_eq!(case.fetch(TARGET), expected);
}

#[test]
fn one_food_is_fetched_as_it_is_drawn_elsewhere() {
    for held in [0, 1, 40_600, 480_000, 719_999, 720_000, 900_000] {
        for there in [0, 3, 40] {
            let case = || Case::new(1).with(&[("oats", held)], &[("oats", there)]);
            let (mut fetch, mut draw) = (case(), case());
            fetch.fetch(TARGET);
            draw.draw(TARGET);
            assert!(fetch.place == draw.place, "{held} held, {there} there");
        }
    }
}

#[test]
fn no_fresh_food_is_fetched_ahead() {
    let fresh = [("cow_milk", 40), ("white_fish", 40)];
    let mut case = Case::new(1).with(&[], &fresh).storehouse(&fresh, &fresh);
    let before = case.place.clone();
    assert_eq!(case.fetch(TARGET), units(&[]));
    assert!(case.place == before);
}

#[test]
fn the_fetch_is_planned_over_all_stores() {
    // Three bushels of oats would do for the calories, and lie nearer than the cheese.
    let home = [("oats", 700_000), ("barley", 0)];
    let mut case = Case::new(1)
        .with(&home, &[("cow_cheese", 60)])
        .storehouse(&[("oats", 3)], &[]);
    let diet = [("oats".into(), 800), ("dairy".into(), 200)];
    case.rules
        .diet_profiles
        .insert("peasant".into(), diet.into());
    let fetched = case.fetch(800_000);
    // A hundred thousand calories are missing, all of them dairy.
    assert_eq!(fetched, units(&[("cow_cheese", 56)]));

    // What lies in two stores is taken from the account first, then the farm, then the common store.
    let mut case = Case::new(1)
        .with(&[], &[("oats", 5)])
        .storehouse(&[("oats", 4)], &[("oats", 50)]);
    let oats = case.good("oats");
    assert_eq!(case.fetch(12 * 40_600)["oats"], 12);
    let store = |case: &Case| {
        let house = &case.place.buildings[1];
        let accounts = house.storehouse_accounts.as_ref().unwrap();
        [
            accounts.pops[0][oats],
            case.place.buildings[0].stock[oats],
            accounts.communal[oats],
        ]
    };
    assert_eq!(store(&case), [0, 0, 47]);
}

#[test]
fn a_food_of_two_entries_is_there_once() {
    let mut case = Case::new(1).with(&[], &[("oats", 100), ("cow_cheese", 100)]);
    let diet = [("oats", 500), ("cow_cheese", 250), ("dairy", 250)];
    let diet = diet.map(|(id, share)| (id.to_owned(), share));
    case.rules
        .diet_profiles
        .insert("peasant".into(), diet.into());
    // The cheese is as much as one of its two entries asks. The other's part is made up in oats.
    let expected = units(&[("cow_cheese", 100), ("oats", 14)]);
    assert_eq!(case.fetch(TARGET), expected);

    let foods = Foods::new(&case.rules.goods).unwrap();
    let mut held = vec![0; case.rules.goods.len()];
    let cheese = case.good("cow_cheese");
    held[cheese] = 50;
    let none = vec![0; held.len()];
    let diet = case.diet(None);
    let lacks = diet
        .lacks(&case.rules, &foods, TARGET, BURN.into(), &held, &none)
        .unwrap();
    let kcal: Vec<_> = lacks.iter().map(|lack| lack.kcal).collect();
    assert_eq!(kcal, [360_000, 90_000, 180_000]);
}

#[test]
fn a_food_under_trial_has_its_part_less_what_is_held() {
    let mut case = Case::new(1);
    let meat = case.good("salted_meat");
    let known = CultureGood {
        known: true,
        factor_pm: 1000,
        used_year: 0,
        wanted_year: 0,
        skipped_year: None,
        arrival: None,
        comparison: None,
    };
    let mut culture = vec![known; case.rules.goods.len()];
    culture[meat].known = false;
    case.place.market.0.insert(
        u32::try_from(meat).unwrap(),
        ck_economy::good_market::Entry {
            price_milli: 1000,
            month_opening_milli: 1000,
            drift_carry: 0,
            absent_days: 0,
            present_today: true,
        },
    );
    let foods = Foods::new(&case.rules.goods).unwrap();
    let diet = case.diet(Some(&culture));
    let trial = |held: u64| {
        let mut pantry = vec![0; case.rules.goods.len()];
        pantry[meat] = held;
        let none = vec![0; pantry.len()];
        let lacks = diet
            .lacks(&case.rules, &foods, TARGET, BURN.into(), &none, &pantry)
            .unwrap();
        let mut of_meat = lacks.iter().filter(|lack| lack.foods.contains(&meat));
        let trial = of_meat.next().unwrap().kcal;
        assert!(of_meat.next().is_none());
        trial
    };
    let all = trial(0);
    assert!(all > 100, "{all}");
    assert_eq!(trial(100), all - 100);
    assert_eq!(trial(u64::try_from(all).unwrap() + 5), 0);
}

#[test]
fn a_food_is_rounded_once_and_has_its_place_in_the_order() {
    let lack = |kcal, foods: &[usize]| Lack {
        kcal,
        foods: foods.to_vec(),
    };
    // Its units come where its calories reach them, and the one that rounding adds comes last.
    let lacks = [lack(150, &[0]), lack(60, &[1]), lack(170, &[0])];
    let fetch = plan(&[100, 30], &lacks, 420, &[10, 2]).unwrap();
    assert_eq!(fetch, [(0, 1), (1, 2), (0, 2), (0, 1)]);
    // Of two that lose as much the earlier is rounded up, and that is enough.
    let lacks = [lack(150, &[0]), lack(150, &[1])];
    let fetch = plan(&[100, 100], &lacks, 300, &[10, 10]).unwrap();
    assert_eq!(fetch, [(0, 1), (1, 1), (0, 1)]);
    // With less food than calories lacking, all of it.
    let fetch = plan(&[100, 30], &lacks, 5000, &[2, 3]).unwrap();
    let all = |good| -> u64 {
        let rows = fetch.iter().filter(|row| row.0 == good);
        rows.map(|row| row.1).sum()
    };
    assert_eq!([all(0), all(1)], [2, 3]);
}

#[test]
fn what_no_longer_fits_is_passed_over() {
    let mut case = Case::new(1).with(&[], &[("oats", 20), ("barley", 20), ("cow_cheese", 90)]);
    let diet = [("oats", 400), ("barley", 300), ("dairy", 300)];
    let diet = diet.map(|(id, share)| (id.to_owned(), share));
    case.rules
        .diet_profiles
        .insert("peasant".into(), diet.into());
    let mut roomy = Case::of(case.rules.clone(), 1);
    roomy.place = case.place.clone();
    // A bushel takes 35 litres and a pound of cheese half a litre.
    case.leaves(40_000);
    let expected = units(&[("oats", 1), ("cow_cheese", 10)]);
    assert_eq!(case.fetch(400_000), expected);

    let fetched = roomy.fetch(400_000);
    let kcal: u64 = fetched
        .iter()
        .map(|(id, units)| units * roomy.rules.goods[roomy.good(id)].kcal)
        .sum();
    assert!(fetched["barley"] > 0);
    assert!((400_000..400_000 + 67_600).contains(&kcal), "{kcal}");
}

#[test]
fn what_does_not_fit_at_the_start_is_not_planned() {
    // The diet asks for oats alone, and a bushel of them would be enough. There is room for a pound of cheese.
    let mut case = Case::new(1).with(&[], &[("oats", 1), ("cow_cheese", 1)]);
    let diet = [("oats".to_owned(), 1000)];
    case.rules
        .diet_profiles
        .insert("peasant".into(), diet.into());
    let mut roomy = Case::of(case.rules.clone(), 1);
    roomy.place = case.place.clone();
    case.leaves(1000);
    assert_eq!(case.fetch(1800), units(&[("cow_cheese", 1)]));
    assert_eq!(roomy.fetch(1800), units(&[("oats", 1)]));
}

/// An estate's hold on units in the farm.
fn locked(case: &Case, good: usize, units: u64) -> PlaceEstateLocks {
    let row = BTreeMap::from([(Resource::Good(u32::try_from(good).unwrap()), units)]);
    let hold = EstateHold {
        pop: case.place.pops[0].id,
        place: case.place.id.clone(),
        buildings: BTreeMap::from([(0, row)]),
        ..Default::default()
    };
    let mut book = ContractBook::default();
    book.estates.insert(7, hold);
    PlaceEstateLocks::snapshot(&case.place, &book).unwrap()
}

#[test]
fn a_take_stops_where_it_does_elsewhere() {
    let oats = |units| [("oats", units)];
    // Alone, by turns with another home, within the day's allowance at the common store, and with a part of the farm's oats bound.
    let plain = || Case::new(1).with(&[], &oats(9));
    let turns = || Case::new(2).with(&[], &oats(9));
    let common = || {
        let mut case = Case::new(2).with(&[], &oats(3)).storehouse(&[], &oats(12));
        let good = case.good("oats");
        assert_eq!(case.allowances[0][good], 6);
        case.allowances[0][good] = 4;
        case
    };
    let bound = || {
        let mut case = Case::new(1).with(&[], &oats(9));
        case.locks = locked(&case, case.good("oats"), 7);
        case
    };
    let cases: [(&dyn Fn() -> Case, u64); 4] =
        [(&plain, 9), (&turns, 5), (&common, 6), (&bound, 2)];
    for (case, taken) in cases {
        let (mut fetch, mut draw) = (case(), case());
        assert_eq!(fetch.fetch(TARGET)["oats"], taken);
        draw.draw(TARGET);
        assert!(fetch.place == draw.place);
        assert_eq!(fetch.allowances, draw.allowances);
    }
}

/// What the first home has after the ordinary draw and the check that follows it: the milk, oats and ale that came home, the milk that it
/// may still take, and whether a head was killed.
fn before_the_meal(mut case: Case) -> ([u64; 3], u64, bool) {
    let goods = ["cow_milk", "oats", "ale"].map(|id| case.good(id));
    let mut herds = vec![0; case.rules.herd_species.len()];
    herds[0] = 5;
    case.place.buildings[0].herds = herds;
    case.place.pops[0].consumption.food_part_pm = 0;
    let foods = Foods::new(&case.rules.goods).unwrap();
    let diet = case.diet(None);
    let owners = case.owners();
    let mut rights = FreshRights::new(&foods);
    for good in foods.fresh() {
        let there = case.place.buildings[0].stock[good];
        rights.divide(0, good, there, &owners[0]).unwrap();
    }
    let prices = case.place.prices_milli.clone();
    let pops = case.place.pops.len();
    let ahead = FoodAhead::of(&case.rules, &case.place, 0).unwrap();
    let mut ledger = DailyConsumptionLedger::place_totals(&case.rules);
    prepare_meal(
        &case.rules,
        &mut case.place,
        0,
        &owners,
        &mut case.allowances,
        &ahead,
        BURN,
        &mut ledger,
        &prices,
        &case.locks,
        &mut OwnerTurn::of(0, &[false]).with_rights(&mut rights),
        Some(&mut MealPlaceCache::at_supper()),
        Some(OwnTable {
            wants: Wants {
                foods: &foods,
                diet: &diet,
            },
            recipes: &mut RecipeFood::new(vec![true; pops]),
        }),
    )
    .unwrap();
    let home = &case.place.pops[0];
    (
        goods.map(|good| home.stock[good]),
        rights.most(0, 0, goods[0], u64::MAX),
        case.place.buildings[0].herds[0] < 5,
    )
}

#[test]
fn a_home_without_food_fetches_fresh_food_before_it_kills() {
    let case = |farm: &[(&str, u64)]| Case::new(1).with(&[], farm);
    // Two gallons are half a day's food.
    let four = case(&[("cow_milk", 4)]);
    assert_eq!(before_the_meal(four), ([2, 0, 0], 2, false));
    // One is not, and comes home all the same.
    let one = case(&[("cow_milk", 1)]);
    assert_eq!(before_the_meal(one), ([1, 0, 0], 0, true));
    // What spoils soonest comes first.
    let both = case(&[("cow_milk", 1), ("ale", 9)]);
    assert_eq!(before_the_meal(both), ([1, 0, 2], 0, false));
    // The last room goes to the oats, and the milk stays in the farm.
    let mut full = case(&[("cow_milk", 1), ("oats", 1)]);
    full.leaves(35_000);
    assert_eq!(before_the_meal(full), ([0, 1, 0], 1, false));
}

/// What a home owns in any storehouse is in its reach: in building order, for the errand and for the plain draw.
#[test]
fn every_account_of_a_home_is_drawn_on_in_building_order() {
    let new = || {
        Case::new(1)
            .storehouse(&[("oats", 3)], &[])
            .storehouse(&[("oats", 100)], &[])
    };
    let oats = new().good("oats");
    let left = |case: &Case| {
        let accounts = case.place.buildings[1..].iter();
        let accounts = accounts.map(|house| house.storehouse_accounts.as_ref().unwrap());
        accounts
            .map(|house| house.pops[0][oats])
            .collect::<Vec<_>>()
    };
    let kcal = u128::from(new().rules.goods[oats].kcal);
    let mut case = new();
    assert_eq!(case.fetch(2 * kcal), units(&[("oats", 2)]));
    assert_eq!(left(&case), [1, 100]);
    let mut case = new();
    assert_eq!(case.fetch(10 * kcal), units(&[("oats", 10)]));
    assert_eq!(left(&case), [0, 93]);
    let mut case = new();
    case.draw(10 * kcal);
    assert_eq!(case.place.pops[0].stock[oats], 10);
    assert_eq!(left(&case), [0, 93]);
}
