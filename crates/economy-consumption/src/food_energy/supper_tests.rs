//! What each home takes at supper in each pass, and what the keeper finds between them (CK-793).

use super::*;
use crate::evening_keeping::{EveningWork, work_left, work_place};
use crate::food_energy::MealDiet;
use crate::fractions::Fraction;
use crate::{swap_tests, tests as support, total_stored_goods};
use ck_economy::fixtures;
use ck_sim::Date;

#[path = "last_helping_tests.rs"]
mod last_helping;
#[path = "recipe_food_tests.rs"]
mod recipe_food;

const NIGHT: Date = Date {
    year: 768,
    month: 6,
    day: 6,
    hour: 18,
};

fn good(rules: &Rules, id: &str) -> usize {
    fixtures::good(rules, id)
}

/// The shipped rules with these diets: the first home's, a peasant's, and the second's, a cleric's. Oats and barley hold plenty of every
/// nutrient, so that a home with either lacks none.
fn rules(diets: [&[(&str, u16)]; 2]) -> Rules {
    let mut rules = fixtures::shipped();
    support::flatten_pasture(&mut rules);
    for (kind, diet) in ["peasant", "clergy"].into_iter().zip(diets) {
        let diet = diet.iter().map(|&(id, share)| (id.to_owned(), share));
        rules.diet_profiles.insert(kind.into(), diet.collect());
    }
    for id in ["oats", "barley"] {
        fixtures::enrich(&mut rules, id);
    }
    rules
}

/// Two homes of ten men that own a farm half and half, with these levels and this stock in it. Each home holds `own`.
fn farm(rules: &Rules, levels: &[&str], stock: &[(&str, u64)], own: &[(&str, u64)]) -> PlaceState {
    let mut place = fixtures::place(rules, 2);
    for pop in &mut place.pops {
        (pop.workers, pop.dependents) = (10, 0);
    }
    let farm = swap_tests::add_building(rules, &mut place, "farm", 1);
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    for id in levels {
        building.method_levels[method(rules, id)] = 1;
    }
    support::sync_levels(rules, building);
    for &(id, units) in stock {
        building.stock[good(rules, id)] = units;
    }
    for pop in 0..2 {
        swap_tests::own(&mut place, farm, pop, 1);
        for &(id, units) in own {
            place.pops[pop].stock[good(rules, id)] = units;
        }
    }
    support::prepare_test_people(&mut place);
    place
}

fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

/// `days` of work for every level of the farm.
fn work(rules: &Rules, place: &PlaceState, days: u64) -> Vec<EveningWork> {
    let farm = &place.buildings[0];
    let kind = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut left = vec![Vec::new(); kind.unwrap().methods.len()];
    for level in &farm.level_records {
        left[level.method as usize].push((level.number, Fraction::integer(u128::from(days))));
    }
    let levels = farm.level_records.len();
    let tools = vec![Fraction::integer(1); levels];
    work_left(rules, farm, 0, &left, &vec![1000; levels], &tools).unwrap()
}

/// What a home did at one meal.
#[derive(Debug)]
struct Home {
    /// Its plate after the first pass, and as it ate it.
    first: Vec<u64>,
    eaten: Vec<u64>,
    /// The units of each good it took from the farm in the first pass, and in the third.
    takes: [Vec<u64>; 2],
    /// What it might still take from the farm as the third pass began.
    open: Vec<u64>,
}

struct Night {
    place: PlaceState,
    homes: Vec<Home>,
}

fn taken(before: &PlaceState, after: &PlaceState) -> Vec<u64> {
    let stocks = before.buildings[0]
        .stock
        .iter()
        .zip(&after.buildings[0].stock);
    stocks.map(|(before, after)| before - after).collect()
}

/// One supper, watched from pass to pass, with `keeper` at work between them. It returns what it put into each building's store.
fn supper(
    rules: &Rules,
    mut place: PlaceState,
    limit: impl FnOnce(&mut [Vec<u64>]),
    keeper: impl FnOnce(&mut PlaceState) -> Vec<Vec<u64>>,
) -> Night {
    let foods = Foods::new(&rules.goods).unwrap();
    let prices = place.prices_milli.clone();
    let goods = rules.goods.len();
    let (owners, mut allowances) = crate::daily_ownership(&mut place, goods).unwrap();
    limit(&mut allowances);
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
    let mut evening = table
        .lay(&place, PlaceEstateLocks::default(), allowances)
        .unwrap();
    let mut begun = Vec::new();
    for pop in 0..2 {
        let before = place.clone();
        let meal = table.begin(&mut place, &mut evening, pop, None, &mut ledger);
        begun.push((meal.unwrap().unwrap(), taken(&before, &place)));
    }
    let received = keeper(&mut place);
    table
        .after_keeper(&place, &mut evening, PlaceEstateLocks::default(), &received)
        .unwrap();
    let mut homes = Vec::new();
    for (pop, (mut meal, first)) in begun.into_iter().enumerate() {
        let before = place.clone();
        let open = (0..goods).map(|good| evening.rights.most(pop, 0, good, u64::MAX));
        let mut home = Home {
            open: open.collect(),
            first: meal.plate.kcal.clone(),
            eaten: Vec::new(),
            takes: [first, Vec::new()],
        };
        let eaten = table.finish(&mut place, &mut evening, pop, &mut meal, &mut ledger);
        eaten.unwrap();
        let eaten = table.settle(&mut place, &evening, pop, Some(meal), None, &mut ledger);
        let eaten = eaten.unwrap().eaten_by_good.into_iter();
        home.eaten = eaten.map(|kcal| u64::try_from(kcal).unwrap()).collect();
        home.takes[1] = taken(&before, &place);
        homes.push(home);
    }
    Night { place, homes }
}

fn nobody(place: &mut PlaceState) -> Vec<Vec<u64>> {
    vec![vec![0; place.pops[0].stock.len()]; place.buildings.len()]
}

/// The farm's own keeping levels, with `days` of work each.
fn keeper(rules: &Rules, days: u64) -> impl FnOnce(&mut PlaceState) -> Vec<Vec<u64>> + '_ {
    move |place| {
        let rows = work(rules, place, days);
        let prices = place.prices_milli.clone();
        let opening = total_stored_goods(rules, place).unwrap();
        let book = crate::contracts::ContractBook::default();
        let kept = work_place(rules, place, &book, &prices, NIGHT, &rows, opening, 0);
        kept.unwrap().received
    }
}

fn free(_: &mut [Vec<u64>]) {}

const YEAR: &[(&str, u64)] = &[("oats", 400)];
const MATERIALS: [(&str, u64); 2] = [("sea_salt", 50), ("hardwood", 1)];

/// A home's helping of a food: what it ate of it beyond the plate of the first pass.
fn helping(home: &Home, good: usize) -> u64 {
    home.eaten[good] - home.first[good]
}

#[test]
fn homes_take_their_shares_the_curer_works_and_half_of_the_rest_is_a_helping() {
    let diet: &[(&str, u16)] = &[("oats", 900), ("fish", 100)];
    let mut rules = rules([diet; 2]);
    let fish = good(&rules, "white_fish");
    let of_pound = rules.goods[fish].kcal;
    // The catch lies outside, so that the store has room for what is cured of it.
    rules.goods[fish].stacked_outside = true;
    let mut stock = MATERIALS.to_vec();
    stock.push(("white_fish", 100));
    for salted in [true, false] {
        let mut place = farm(&rules, &["fish_curing"], &stock, YEAR);
        if !salted {
            place.buildings[0].stock[good(&rules, "sea_salt")] = 0;
        }
        let night = supper(&rules, place, free, keeper(&rules, 1));
        let cured = night.place.buildings[0].stock[good(&rules, "cured_fish")];
        assert_eq!(cured > 0, salted);
        let shares: u64 = night.homes.iter().map(|home| home.takes[0][fish]).sum();
        for home in &night.homes {
            let wanted: u64 = home.first.iter().sum();
            assert_eq!(home.first[fish], wanted / 10);
            assert_eq!(home.takes[0][fish], (wanted / 10).div_ceil(of_pound));
            // The rest of its last pound, and its right in what the curer left.
            let past =
                home.takes[0][fish] * of_pound - home.first[fish] + home.open[fish] * of_pound;
            assert_eq!(helping(home, fish), past / 2);
            assert_eq!(home.eaten.iter().sum::<u64>(), wanted);
        }
        let open: u64 = night.homes.iter().map(|home| home.open[fish]).sum();
        if salted {
            assert!(open < 100 - shares);
        } else {
            assert_eq!(open, 100 - shares);
        }
    }
}

#[test]
fn hungry_homes_fill_their_plates_from_the_fish_before_the_curer() {
    let diet: &[(&str, u16)] = &[("fish", 1000)];
    let rules = rules([diet; 2]);
    let fish = good(&rules, "white_fish");
    let mut stock = MATERIALS.to_vec();
    // More than the sixty days of food that each home first draws. The farm has no room to keep what is cured of it.
    stock.push(("white_fish", 10_000));
    let place = farm(&rules, &["fish_curing"], &stock, &[]);
    let night = supper(&rules, place, free, |place| {
        let before = place.buildings[0].stock[fish];
        let received = keeper(&rules, 1)(place);
        assert!(place.buildings[0].stock[fish] < before);
        received
    });
    for home in &night.homes {
        assert!(home.first[fish] > 0);
        assert_eq!(home.first.iter().sum::<u64>(), home.first[fish]);
        assert!(home.takes[0][fish] <= 5000);
        assert_eq!(helping(home, fish), 0, "no food that keeps gives way");
    }

    // Fish for one plate alone is halved, and none is left to cure.
    stock.last_mut().unwrap().1 = 9;
    let place = farm(&rules, &["fish_curing"], &stock, &[]);
    let night = supper(&rules, place, free, keeper(&rules, 1));
    let takes = night.homes.iter().map(|home| home.takes[0][fish]);
    assert_eq!(takes.collect::<Vec<_>>(), [5, 4]);
    assert_eq!(
        night.place.buildings[0].stock[good(&rules, "cured_fish")],
        0
    );
}

#[test]
fn the_salter_has_the_salt_when_the_homes_have_eaten_the_fish() {
    let diet: &[(&str, u16)] = &[("fish", 900), ("oats", 100)];
    let rules = rules([diet; 2]);
    let (fish, beef) = (good(&rules, "white_fish"), good(&rules, "beef"));
    let mut stock = MATERIALS.to_vec();
    // A fifth of a pound for a pound of meat: the salt is for ten pounds.
    stock[0].1 = 2;
    stock.extend([("white_fish", 20), ("beef", 100)]);
    let mut place = farm(&rules, &["fish_curing", "meat_salting"], &stock, YEAR);
    place.salted_meat_orders = 1000;
    let night = supper(&rules, place, free, keeper(&rules, 30));
    let farm = &night.place.buildings[0].stock;
    assert_eq!((farm[fish], farm[good(&rules, "cured_fish")]), (0, 0));
    assert!(farm[good(&rules, "salted_meat")] > 0);
    let open: u64 = night.homes.iter().map(|home| home.open[beef]).sum();
    assert!(open < 100);
    for home in &night.homes {
        // What the fish does not fill of its share comes from the oats at home, and no beef is opened for it before the salter's work.
        assert_eq!((home.takes[0][fish], home.takes[0][beef]), (10, 0));
        let past = (home.takes[0][beef] + home.open[beef]) * rules.goods[beef].kcal;
        let portion = (past - home.first[beef]) / 5;
        let oats = home.first[good(&rules, "oats")];
        assert_eq!(helping(home, beef), portion.min(oats));
        assert!(helping(home, beef) > 0);
    }
}

#[test]
fn a_home_short_of_a_nutrient_takes_its_helping_before_the_keeper() {
    let diet: &[(&str, u16)] = &[("oats", 1000)];
    let mut rules = rules([diet; 2]);
    let oats = good(&rules, "oats");
    rules.goods[oats].vitamin_c_mg = 0;
    for (id, helps) in [("cow_milk", true), ("beef", false)] {
        let fresh = good(&rules, id);
        let place = farm(&rules, &[], &[(id, 4)], YEAR);
        let night = supper(&rules, place, free, nobody);
        for home in &night.homes {
            let first = if helps { 2 } else { 0 };
            assert_eq!(home.takes[0][fresh], first, "{id}");
            assert_eq!(home.first[fresh], first * rules.goods[fresh].kcal);
        }
    }
}

/// A place whose first home wants a little less than two pounds of fish of its plate, and whose second wants nothing else.
fn two_pounds() -> (Rules, usize) {
    let mut rules = rules([&[("oats", 520), ("fish", 480)], &[("fish", 1000)]]);
    let fish = good(&rules, "white_fish");
    let place = farm(&rules, &[], &[], YEAR);
    let night = supper(&rules, place, free, nobody);
    rules.goods[fish].kcal = night.homes[0].first.iter().sum::<u64>() / 4;
    (rules, fish)
}

#[test]
fn a_homes_right_is_there_when_it_comes_again() {
    let (rules, fish) = two_pounds();
    let place = farm(&rules, &[], &[("white_fish", 6)], YEAR);
    let night = supper(&rules, place, free, nobody);
    let takes: Vec<_> = night
        .homes
        .iter()
        .map(|home| home.takes.each_ref().map(|taken| taken[fish]))
        .collect();
    assert_eq!(takes, [[2, 1], [3, 0]]);
}

#[test]
fn what_the_keeper_leaves_is_divided_by_the_open_rights() {
    let (mut rules, fish) = two_pounds();
    let peasant = rules.diet_profiles["peasant"].clone();
    rules.diet_profiles.insert("clergy".into(), peasant);
    let place = farm(&rules, &[], &[("white_fish", 10)], YEAR);
    let keeper = |place: &mut PlaceState| {
        assert_eq!(place.buildings[0].stock[fish], 6);
        place.buildings[0].stock[fish] = 3;
        nobody(place)
    };
    let night = supper(&rules, place, free, keeper);
    let open: Vec<_> = night.homes.iter().map(|home| home.open[fish]).collect();
    assert_eq!(open, [2, 1]);
}

#[test]
fn buttermilk_of_the_evening_is_drunk_by_the_owners_shares() {
    let diet: &[(&str, u16)] = &[("oats", 1000)];
    let mut rules = rules([diet; 2]);
    let buttermilk = good(&rules, "buttermilk");
    // A farm of one place would keep a single gallon.
    rules.goods[buttermilk].pop_limit_milli = 1_000_000;
    // The milk stands outside, so that the store has room for the butter.
    let milk = good(&rules, "cow_milk");
    rules.goods[milk].stacked_outside = true;
    let mut stock = MATERIALS.to_vec();
    stock.push(("cow_milk", 36));
    let place = farm(&rules, &["butter_making"], &stock, YEAR);
    let night = supper(&rules, place, free, |place| {
        let received = keeper(&rules, 1)(place);
        assert!(received[0][buttermilk] > 1);
        assert_eq!(
            received[0][buttermilk],
            place.buildings[0].stock[buttermilk]
        );
        received
    });
    let (first, second) = (&night.homes[0], &night.homes[1]);
    assert!(first.open[buttermilk].abs_diff(second.open[buttermilk]) <= 1);
    assert!(helping(first, buttermilk) > 0 && helping(second, buttermilk) > 0);

    // The same buttermilk where none of it came into the farm's store.
    let place = farm(&rules, &[], &[("cow_milk", 100)], YEAR);
    let night = supper(&rules, place, free, |place| {
        place.buildings[0].stock[buttermilk] = 10;
        nobody(place)
    });
    assert!(night.homes.iter().all(|home| home.eaten[buttermilk] == 0));
}

#[test]
fn the_common_store_gives_no_more_than_the_right_and_the_days_allowance() {
    let (rules, fish) = two_pounds();
    let run = |allowed: Option<u64>| {
        let mut place = farm(&rules, &[], &[], YEAR);
        let house = swap_tests::storehouse(&rules, &mut place);
        let store = &mut place.buildings[house];
        store.stock[fish] = 8;
        store.storehouse_accounts.as_mut().unwrap().communal[fish] = 8;
        let limit = |allowances: &mut [Vec<u64>]| {
            if let Some(allowed) = allowed {
                allowances[1][fish] = allowed;
            }
        };
        let night = supper(&rules, place, limit, nobody);
        let kcal = rules.goods[fish].kcal;
        let took = night
            .homes
            .iter()
            .zip(&night.place.pops)
            .map(|(home, pop)| (home.eaten[fish] + pop.consumption.pantry_kcal[fish]) / kcal);
        (
            took.collect::<Vec<_>>(),
            night.place.buildings[house].stock[fish],
        )
    };
    // The second home's plate is all fish: it takes its right in the first pass, and has none left for the third.
    assert_eq!(run(None), (vec![3, 4], 1));
    assert_eq!(run(Some(1)), (vec![3, 1], 4));
    assert_eq!(run(Some(0)), (vec![3, 0], 5));
}

#[test]
fn a_home_with_ninety_days_of_food_draws_fresh_food_and_no_grain() {
    let diet: &[(&str, u16)] = &[("oats", 800), ("dairy", 200)];
    let rules = rules([diet; 2]);
    let (oats, barley) = (good(&rules, "oats"), good(&rules, "barley"));
    let milk = good(&rules, "cow_milk");
    let ninety = |id: &str| 90 * 25_000 / rules.goods[good(&rules, id)].kcal;
    for own in ["oats", "barley"] {
        let stock = [("cow_milk", 6), ("oats", 1000)];
        let place = farm(&rules, &[], &stock, &[(own, ninety(own))]);
        let night = supper(&rules, place, free, nobody);
        for home in &night.homes {
            assert_eq!(home.takes[0][oats] + home.takes[1][oats], 0);
            // Its whole right: its share, and helpings for what grain lacks.
            assert_eq!(home.takes[0][milk] + home.takes[1][milk], 3);
            assert!(home.eaten[milk] > home.eaten.iter().sum::<u64>() / 5);
            assert_eq!(home.eaten[barley] > 0, own == "barley");
            assert_eq!(home.eaten[oats] > 0, own == "oats");
        }
    }
}

#[test]
fn a_place_without_fresh_food_eats_as_in_one_pass() {
    let rules = rules([
        &[("oats", 600), ("barley", 400)],
        &[("barley", 700), ("peas_beans", 300)],
    ]);
    let own = [
        ("oats", 100),
        ("barley", 40),
        ("peas_beans", 3),
        ("sea_salt", 2),
    ];
    let place = farm(&rules, &[], &[("oats", 60), ("barley", 7)], &own);
    let night = supper(&rules, place.clone(), free, nobody);

    let mut once = place;
    let (owners, mut allowances) = crate::daily_ownership(&mut once, rules.goods.len()).unwrap();
    let mut ledger = DailyConsumptionLedger::place_totals(&rules);
    let prices = once.prices_milli.clone();
    for pop in 0..2 {
        let ahead = FoodAhead::of(&rules, &once, pop).unwrap();
        super::super::meals_and_nutrients::feed_at_prices_in_place(
            &rules,
            &mut once,
            pop,
            &owners,
            &mut allowances,
            &ahead,
            530_000,
            NIGHT.month,
            &mut ledger,
            &prices,
            None,
            &PlaceEstateLocks::default(),
            &mut OwnerTurn::of(pop, &[]),
            None,
            false,
        )
        .unwrap();
    }
    assert!(
        night
            .homes
            .iter()
            .all(|home| home.eaten.iter().sum::<u64>() > 0)
    );
    assert!(night.place == once);
}

#[test]
fn a_whole_supper_is_the_three_passes() {
    let diet: &[(&str, u16)] = &[("oats", 900), ("fish", 100)];
    let rules = rules([diet; 2]);
    let mut stock = MATERIALS.to_vec();
    stock.push(("white_fish", 100));
    let mut place = farm(&rules, &["fish_curing"], &stock, YEAR);
    let night = supper(&rules, place.clone(), free, keeper(&rules, 1));

    let foods = Foods::new(&rules.goods).unwrap();
    let prices = place.prices_milli.clone();
    let rights = crate::daily_ownership(&mut place, rules.goods.len()).unwrap();
    let table = Table {
        rules: &rules,
        foods: &foods,
        prices: &prices,
        owners: &rights.0,
        no_supper: &[false; 2],
        latitude: 530_000,
        date: NIGHT,
    };
    let rows = work(&rules, &place, 1);
    let mut ledger = DailyConsumptionLedger::place_totals(&rules);
    let served = crate::evening_meal::serve(
        &rules,
        &mut place,
        &crate::contracts::ContractBook::default(),
        NIGHT,
        &table,
        &rows,
        (PlaceEstateLocks::default(), rights.1),
        |_| None,
        &mut ledger,
    )
    .unwrap();
    assert!(place == night.place);
    assert_eq!(served.intake.len(), 2);
}

/// A plate by itself, of `intake` calories: with this at home, in calories, of which each entry has claimed no more than `claim`, and this in
/// reach, in units. Returns the calories of each food on it, and those on a plate by the rule of the meals that are not the home's own.
fn plates(
    rules: &Rules,
    needs: &Needs,
    intake: u128,
    claim: u128,
    home: &[(&str, u64)],
    reach: &[(&str, u64)],
) -> [Vec<(String, u64)>; 2] {
    let place = farm(rules, &[], &[], &[]);
    let diet = meal_diet(rules, &place, 0, &place.prices_milli, None).unwrap();
    plates_of(rules, &diet, needs, (intake, claim), home, reach)
}

/// The first of those plates, for a home of five with room for `millilitres` more.
fn plate_with_room(
    rules: &Rules,
    intake: u128,
    home: &[(&str, u64)],
    reach: &[(&str, u64)],
    millilitres: u64,
) -> Vec<(String, u64)> {
    let place = farm(rules, &[], &[], &[]);
    let diet = meal_diet(rules, &place, 0, &place.prices_milli, None).unwrap();
    let mut kept = vec![0; rules.goods.len()];
    let filler = good(rules, "wool");
    kept[filler] = 5 * 720_000 - millilitres;
    let mut rules = rules.clone();
    rules.goods[filler].volume_ml = 1;
    let plates = plates_in(
        &rules,
        &diet,
        &nothing_needed(),
        (intake, ALL),
        home,
        reach,
        Room {
            home: 5.into(),
            kept: &kept,
        },
    );
    named(&rules, &plates[0])
}

fn plates_of(
    rules: &Rules,
    diet: &MealDiet,
    needs: &Needs,
    (intake, claim): (u128, u128),
    home: &[(&str, u64)],
    reach: &[(&str, u64)],
) -> [Vec<(String, u64)>; 2] {
    let kept = vec![0; rules.goods.len()];
    let room = Room {
        home: 1000.into(),
        kept: &kept,
    };
    plates_in(rules, diet, needs, (intake, claim), home, reach, room).map(|plate| {
        assert_eq!(
            plate.iter().map(|&kcal| u128::from(kcal)).sum::<u128>(),
            intake
        );
        named(rules, &plate)
    })
}

/// What is on a plate, by name.
fn named(rules: &Rules, plate: &[u64]) -> Vec<(String, u64)> {
    let eaten = plate.iter().enumerate().filter(|(_, kcal)| **kcal > 0);
    eaten
        .map(|(good, &kcal)| (rules.goods[good].id.clone(), kcal))
        .collect()
}

fn plates_in(
    rules: &Rules,
    diet: &MealDiet,
    needs: &Needs,
    (intake, claim): (u128, u128),
    home: &[(&str, u64)],
    reach: &[(&str, u64)],
    room: Room<'_>,
) -> [Vec<u64>; 2] {
    let foods = Foods::new(&rules.goods).unwrap();
    let mut entries = diet.plate_order(&foods);
    for entry in &mut entries {
        entry.shortfall = claim;
    }
    let mut units = vec![0; rules.goods.len()];
    let mut pantry = units.clone();
    for &(id, kcal) in home {
        pantry[good(rules, id)] = kcal;
    }
    for &(id, there) in reach {
        units[good(rules, id)] = there;
    }
    let ours = diet.supper(
        rules, &foods, needs, intake, &units, &pantry, &pantry, &entries, room,
    );
    let elsewhere = diet.mix(rules, intake, &units, &pantry, &entries).unwrap();
    let elsewhere = elsewhere
        .into_iter()
        .map(|kcal| u64::try_from(kcal).unwrap());
    [ours.unwrap(), elsewhere.collect()]
}

fn plate(rows: &[(&str, u64)]) -> Vec<(String, u64)> {
    let rows = rows.iter();
    rows.map(|&(id, kcal)| (id.to_owned(), kcal)).collect()
}

/// No end to what an entry claims.
const ALL: u128 = 1 << 60;

fn nothing_needed() -> Needs {
    Needs {
        amounts: [0; 6],
        sun: 0,
    }
}

#[test]
fn a_gap_on_the_plate_goes_to_the_cheese_that_has_what_it_lacks() {
    let rules = fixtures::shipped();
    // Of the five needs vitamin C is in neither food.
    let needs = Needs {
        amounts: [200, 3000, 50, 750, 50, 4000].map(|need| need * 1000),
        sun: 0,
    };
    let home = [("oats", 600_000), ("cow_cheese", 60_000)];
    let [ours, elsewhere] = plates(&rules, &needs, 12_000, ALL, &home, &[]);
    assert_eq!(ours, plate(&[("oats", 4800), ("cow_cheese", 7200)]));
    assert_eq!(elsewhere, plate(&[("oats", 9176), ("cow_cheese", 2824)]));
}

#[test]
fn a_plate_that_lacks_nothing_or_finds_nothing_is_filled_as_elsewhere() {
    let rules = fixtures::shipped();
    let lacking = Needs {
        amounts: [1_000_000_000, 0, 0, 0, 0, 0],
        sun: 0,
    };
    let home = [("oats", 60_000), ("barley", 9000), ("cow_cheese", 60_000)];
    for needs in [nothing_needed(), lacking] {
        for claim in [0, 5000, 50_000, ALL] {
            let [ours, elsewhere] = plates(&rules, &needs, 12_000, claim, &home, &[]);
            assert_eq!(ours, elsewhere, "{claim}");
        }
    }
}

#[test]
fn fresh_food_in_the_stores_fills_a_gap_last() {
    let rules = rules([&[("oats", 1000)]; 2]);
    let ale = [("ale", 1)];
    let needs = nothing_needed();
    let run = |home: &[(&str, u64)], intake, reach: &[(&str, u64)]| {
        let [ours, _] = plates(&rules, &needs, intake, ALL, home, reach);
        ours
    };
    let short = [("oats", 900)];
    assert_eq!(
        run(&short, 1000, &ale),
        plate(&[("oats", 900), ("ale", 100)])
    );
    let barley = [("oats", 900), ("barley", 100)];
    assert_eq!(
        run(&barley, 1000, &ale),
        plate(&[("oats", 900), ("barley", 100)])
    );
    // Of two in reach, as much as there is of each.
    let two = [("ale", 1), ("cow_milk", 3)];
    assert_eq!(
        run(&short, 1500, &two),
        plate(&[("oats", 900), ("cow_milk", 500), ("ale", 100)])
    );
    // Beside a food at home that helps with what is lacking, and runs out.
    let needs = Needs {
        amounts: [1_000_000_000, 0, 0, 0, 0, 0],
        sun: 0,
    };
    let mut rules = rules.clone();
    for id in ["oats", "barley"] {
        let grain = good(&rules, id);
        rules.goods[grain].vitamin_c_mg = 0;
    }
    let peas = [("oats", 900), ("barley", 50), ("peas_beans", 40)];
    let [ours, _] = plates(&rules, &needs, 1000, ALL, &peas, &ale);
    let expected = [
        ("oats", 900),
        ("barley", 50),
        ("peas_beans", 40),
        ("ale", 10),
    ];
    assert_eq!(ours, plate(&expected));
}

#[test]
fn fresh_food_for_a_gap_shares_the_room_of_the_home() {
    // A gallon of milk has 3,000 calories and takes 4,600 millilitres, one of ale 1,800 and 5,000.
    let grain = rules([&[("oats", 1000)]; 2]);
    let oats = [("oats", 1000)];
    let both = [("cow_milk", 1), ("ale", 1)];
    let run = |intake, reach: &[(&str, u64)], room| {
        let mut plate = plate_with_room(&grain, intake, &oats, reach, room);
        assert_eq!(plate.remove(0), ("oats".to_owned(), 1000));
        plate
    };
    let shared = plate(&[("cow_milk", 300), ("ale", 180)]);
    assert_eq!(run(1480, &both, 9600), shared);
    // Each has room by itself, and the two do not: the milk, which keeps fewer days, goes first.
    let milk = plate(&[("cow_milk", 480)]);
    assert_eq!(run(1480, &both, 9599), milk);
    assert_eq!(run(1480, &both, 5000), milk);
    assert_eq!(run(1480, &both, 4600), milk);
    // Without room, or without enough, the meal is short.
    assert_eq!(run(1480, &both, 4599), []);
    assert_eq!(run(4100, &both, 5000), plate(&[("cow_milk", 3000)]));
    assert_eq!(run(1480, &[("ale", 1)], 5000), plate(&[("ale", 480)]));
    // Both of the milk's gallons and one of the ale's find room, and the meal is 200 short.
    let much = [("cow_milk", 2), ("ale", 9)];
    let most = plate(&[("cow_milk", 6000), ("ale", 1800)]);
    assert_eq!(run(9000, &much, 14_200), most);
    // With enough milk for all of it, none of the ale.
    let plenty = [("cow_milk", 9), ("ale", 9)];
    assert_eq!(run(6500, &plenty, 14_200), plate(&[("cow_milk", 5500)]));

    // The gallon that is open for the dairy of the plate pays without room.
    let dairy = rules([&[("oats", 500), ("dairy", 500)]; 2]);
    let few = [("oats", 100)];
    let opened = plate_with_room(&dairy, 1000, &few, &both, 0);
    assert_eq!(opened, plate(&[("oats", 100), ("cow_milk", 900)]));
}

#[test]
fn ale_for_a_gap_is_opened_before_the_keeper_and_charged_once() {
    let rules = rules([&[("oats", 1000)]; 2]);
    let (oats, ale) = (good(&rules, "oats"), good(&rules, "ale"));
    let of_gallon = rules.goods[ale].kcal;
    // Enough ale in the common store for a year. In hand each home has more than half a day's food, and less than a day's.
    let (in_store, in_hand) = (20_000, 14_100);
    let iron = good(&rules, "wrought_iron");
    let run = |allowed: bool, room: Option<u64>| {
        let mut place = farm(&rules, &[], &[], &[]);
        let house = swap_tests::storehouse(&rules, &mut place);
        let store = &mut place.buildings[house];
        store.stock[ale] = in_store;
        store.storehouse_accounts.as_mut().unwrap().communal[ale] = in_store;
        for pop in &mut place.pops {
            pop.consumption.pantry_kcal = vec![0; rules.goods.len()];
            pop.consumption.pantry_kcal[oats] = in_hand;
            if let Some(room) = room {
                let all = (pop.workers + pop.dependents) * 720_000;
                pop.stock[iron] = (all - room) / rules.goods[iron].volume_ml;
            }
        }
        let limit = |allowances: &mut [Vec<u64>]| {
            for row in allowances.iter_mut().filter(|_| !allowed) {
                row[ale] = 0;
            }
        };
        let mut opened = 0;
        let night = supper(&rules, place, limit, |place| {
            opened = in_store - place.buildings[house].stock[ale];
            nobody(place)
        });
        (night, opened)
    };
    let (night, opened) = run(true, None);
    let mut gallons = 0;
    for (home, pop) in night.homes.iter().zip(&night.place.pops) {
        assert_eq!(home.first[oats], in_hand);
        assert!(home.first[ale] > 0);
        gallons += home.first[ale].div_ceil(of_gallon);
        // What is opened and not drunk lies in the pantry.
        let left = pop.consumption.pantry_kcal[ale];
        assert_eq!((home.eaten[ale] + left) % of_gallon, 0);
        assert!(left < of_gallon);
    }
    assert_eq!(opened, gallons);
    // With room for one gallon, one in each home.
    let (night, few) = run(true, Some(5000));
    assert!(opened > 2);
    assert_eq!(few, 2);
    for home in night.homes {
        assert_eq!(home.first[ale], of_gallon);
    }
    let (night, opened) = run(false, None);
    assert_eq!(opened, 0);
    for home in night.homes {
        assert_eq!(home.eaten[ale], 0);
        assert_eq!(home.eaten.iter().sum::<u64>(), in_hand);
    }
}

#[test]
fn a_home_with_nothing_but_milk_eats_and_leaves_the_rest() {
    let rules = rules([&[("oats", 800), ("dairy", 200)]; 2]);
    let milk = good(&rules, "cow_milk");
    let place = farm(&rules, &[], &[("cow_milk", 100)], &[]);
    let night = supper(&rules, place, free, |place| {
        // What the keeper finds is far more than the sixty days of food would leave.
        assert!(place.buildings[0].stock[milk] > 60);
        nobody(place)
    });
    for home in &night.homes {
        assert!(home.first[milk] > 0);
        assert_eq!(home.first[milk], home.eaten[milk]);
        let taken = home.takes[0][milk] * rules.goods[milk].kcal;
        assert!(taken < home.eaten[milk] + rules.goods[milk].kcal);
        assert!(home.open[milk] > 30);
    }
}

#[test]
fn a_home_whose_diet_cannot_be_made_has_no_supper() {
    let mut rules = rules([&[("oats", 1000)]; 2]);
    let mut place = farm(&rules, &[], &[], YEAR);
    rules.diet_profiles.remove("peasant");
    let foods = Foods::new(&rules.goods).unwrap();
    let prices = place.prices_milli.clone();
    let (owners, allowances) = crate::daily_ownership(&mut place, rules.goods.len()).unwrap();
    let table = Table {
        rules: &rules,
        foods: &foods,
        prices: &prices,
        owners: &owners,
        no_supper: &[false; 2],
        latitude: 530_000,
        date: NIGHT,
    };
    let mut evening = table
        .lay(&place, PlaceEstateLocks::default(), allowances)
        .unwrap();
    let mut ledger = DailyConsumptionLedger::place_totals(&rules);
    let mut begin = |pop| table.begin(&mut place, &mut evening, pop, None, &mut ledger);
    assert!(begin(0).is_none());
    assert!(begin(1).is_some());
}

#[test]
fn what_no_entry_has_claimed_fills_a_gap_before_what_the_entries_have_left() {
    let rules = rules([&[("fish", 500), ("dairy", 500)]; 2]);
    let home = [("oats", 100), ("cow_cheese", 200)];
    let run = |vitamin_a| {
        let needs = Needs {
            amounts: [0, vitamin_a, 0, 0, 0, 0],
            sun: 0,
        };
        let mut rules = rules.clone();
        let oats = good(&rules, "oats");
        rules.goods[oats].vitamin_a_ug = 0;
        let [ours, _] = plates(&rules, &needs, 200, ALL, &home, &[]);
        ours
    };
    assert_eq!(run(0), plate(&[("oats", 100), ("cow_cheese", 100)]));
    // What a hundred and thirty calories of cheese have of it.
    let of_cheese = 130 * 1180 * 1000 / 1800;
    assert_eq!(run(of_cheese), plate(&[("oats", 70), ("cow_cheese", 130)]));
}

#[test]
fn the_part_of_a_food_under_trial_is_filled_as_elsewhere() {
    let rules = fixtures::shipped();
    let meat = good(&rules, "salted_meat");
    let mut place = farm(&rules, &[], &[], &[]);
    let known = CultureGood {
        known: true,
        factor_pm: 1000,
        used_year: 0,
        wanted_year: 0,
        arrival: None,
        comparison: None,
        skipped_year: None,
    };
    let mut culture = vec![known; rules.goods.len()];
    culture[meat].known = false;
    let entry = ck_economy::good_market::Entry {
        price_milli: 1000,
        month_opening_milli: 1000,
        drift_carry: 0,
        absent_days: 0,
        present_today: true,
    };
    place.market.0.insert(u32::try_from(meat).unwrap(), entry);
    let diet = meal_diet(&rules, &place, 0, &place.prices_milli, Some(&culture)).unwrap();
    let home = [
        ("oats", 60_000),
        ("salted_meat", 9000),
        ("cow_cheese", 60_000),
    ];
    let run = |claim| {
        let needs = nothing_needed();
        plates_of(&rules, &diet, &needs, (12_000, claim), &home, &[])
    };
    for claim in [0, 5000, ALL] {
        let [ours, elsewhere] = run(claim);
        assert!(ours.iter().any(|row| row.0 == "salted_meat"));
        assert_eq!(ours, elsewhere, "{claim}");
    }
}

#[test]
fn a_nursing_mothers_iodine_is_among_what_the_plate_lacks() {
    let mut rules = rules([&[("oats", 500), ("fish", 500)]; 2]);
    let [oats, barley, cheese] = ["oats", "barley", "cow_cheese"].map(|id| good(&rules, id));
    // A calorie of cheese has a unit of iodine, and one of barley none. No food lacks anything else.
    for (food, iodine) in [(oats, 0), (barley, 0), (cheese, 1000)] {
        let food = &mut rules.goods[food];
        food.kcal = 1000;
        (food.vitamin_c_mg, food.vitamin_a_ug) = (10_000, 100_000);
        (food.iron_mg, food.calcium_mg, food.iodine_ug) = (10_000, 100_000, iodine);
    }
    let needs = |infants: u64| {
        let mut place = farm(&rules, &[], &[], &[]);
        let home = &mut place.pops[0];
        home.cells = crate::population::Population::default();
        home.cells.women.adults = 10;
        home.cells.women.infants = infants;
        (home.workers, home.dependents) = (10, infants);
        let burn = household_burn(&rules, &place, 0).unwrap();
        Needs {
            amounts: household_needs(&rules.food_energy, &burn).unwrap(),
            sun: 0,
        }
    };
    let (alone, nursing) = (needs(0), needs(9));
    // Half the plate is oats, which hold what the women need when none of them nurses.
    let of_oats = alone.amounts[3].div_ceil(12_000);
    rules.goods[oats].iodine_ug = of_oats;
    let home = [("oats", 12_000), ("barley", 24_000), ("cow_cheese", 24_000)];
    let run = |needs: &Needs| {
        let [ours, elsewhere] = plates(&rules, needs, 24_000, ALL, &home, &[]);
        let halves = [("oats", 12_000), ("barley", 6000), ("cow_cheese", 6000)];
        assert_eq!(elsewhere, plate(&halves));
        ours
    };
    assert_eq!(
        run(&alone),
        plates(&rules, &alone, 24_000, ALL, &home, &[])[1]
    );
    // The cheese that mends it comes first, and the rest in proportion to what is left of both.
    let lacking = nursing.amounts[3] - of_oats * 12_000;
    let first = lacking.div_ceil(1000);
    let left = u128::from(24_000 - first);
    let shares = crate::diet_classes::share_out((12_000 - first).into(), &[24_000, left]).unwrap();
    let [of_barley, of_cheese] = [0, 1].map(|food| u64::try_from(shares[food]).unwrap());
    assert!(first > 0 && of_cheese + first > 6000);
    let expected = [
        ("oats", 12_000),
        ("barley", of_barley),
        ("cow_cheese", first + of_cheese),
    ];
    assert_eq!(run(&nursing), plate(&expected));
}

/// Goods that find no room go to an owner's own storehouse before another's, although that has room (CK-661).
#[test]
fn a_hungry_owner_eats_what_was_laid_into_their_second_account() {
    use ck_economy::fixtures::owner_order::{
        account_units, full_pops, owned, owned_house, plain, pop_room, unit_rules,
    };
    use ck_economy_production::fixtures::owner_order::settle;
    let mut rules = unit_rules();
    for kind in ["peasant", "clergy"] {
        let diet = [("oats".to_owned(), 1000)];
        rules.diet_profiles.insert(kind.into(), diet.into());
    }
    let oats = good(&rules, "oats");
    let mut place = full_pops(&rules, &["peasant", "clergy"]);
    let farm = owned(&rules, &mut place, "farm", 0, 0);
    let other = owned_house(&rules, &mut place, 1, 100);
    let theirs = owned_house(&rules, &mut place, 0, 100);
    assert_eq!(settle(&rules, &mut place, farm, None, plain(100), false), 0);
    assert_eq!(account_units(&place, theirs, 0, oats), 100);
    assert_eq!(account_units(&place, other, 0, oats), 0);
    pop_room(&rules, &mut place, 0, 100);
    support::prepare_test_people(&mut place);
    let night = supper(&rules, place, free, nobody);
    let eaten = night.homes[0].eaten[oats];
    assert!(eaten > 0);
    // It eats, and brings home what sixty days take. The rest stays in the account.
    let home = &night.place.pops[0];
    let kcal = rules.goods[oats].kcal;
    let at_home = home.stock[oats] * kcal + home.consumption.pantry_kcal[oats];
    let fetched = 100 - account_units(&night.place, theirs, 0, oats);
    assert!(home.stock[oats] > 0);
    assert_eq!(at_home + eaten, fetched * kcal);
}

/// Fresh food is not fetched ahead: it is opened from the account at the meal.
#[test]
fn fresh_food_in_a_second_account_comes_to_the_table() {
    let diet: &[(&str, u16)] = &[("oats", 900), ("fish", 100)];
    let rules = rules([diet; 2]);
    let fish = good(&rules, "white_fish");
    let mut place = farm(&rules, &[], &[], YEAR);
    let [first, second] = [0, 1].map(|_| swap_tests::storehouse(&rules, &mut place));
    for (house, units) in [(first, 1), (second, 50)] {
        swap_tests::account(&mut place, house, 0, fish, units);
    }
    support::prepare_test_people(&mut place);
    let night = supper(&rules, place, free, nobody);
    let left = |house: usize| {
        let accounts = night.place.buildings[house].storehouse_accounts.as_ref();
        accounts.unwrap().pops[0][fish]
    };
    let [first, second] = [first, second].map(left);
    assert_eq!(first, 0);
    assert!(second < 50);
    // Every pound that left them was opened for this meal.
    let home = &night.homes[0];
    let kept = night.place.pops[0].consumption.pantry_kcal[fish];
    assert_eq!(
        home.eaten[fish] + kept,
        (51 - second) * rules.goods[fish].kcal
    );
}
