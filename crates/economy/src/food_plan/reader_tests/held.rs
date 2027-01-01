//! What estates hold of a home's food counts for nobody, in its own store, in an account and in a building, but it loses with the rest.

use super::*;
use crate::contracts::{EstateHold, Resource};
use crate::food_plan::{renew, tell};
use crate::spoilage::SCALE;

fn key(index: usize) -> u32 {
    u32::try_from(index).unwrap()
}

/// An estate of the first home that holds so many units of a good in a place.
fn estate(case: &Case, at: GrainPlace, good: usize, units: u64) -> ContractBook {
    let mut hold = EstateHold {
        pop: case.place.pops[0].id,
        place: case.place.id.clone(),
        ..Default::default()
    };
    let goods = BTreeMap::from([(key(good), units)]);
    match at {
        GrainPlace::Store => hold.personal = goods,
        GrainPlace::Account(house) => hold.accounts = BTreeMap::from([(key(house), goods)]),
        GrainPlace::Share(building) => {
            let goods = BTreeMap::from([(Resource::Good(key(good)), units)]);
            hold.buildings = BTreeMap::from([(key(building), goods)]);
        }
    }
    let mut book = ContractBook::default();
    book.estates.insert(hold.pop, hold);
    book
}

/// The same place once it knows these holds, and the view of it without them.
fn both(case: &Case, book: &ContractBook) -> [PlaceState; 2] {
    let locks = PlaceEstateLocks::snapshot(&case.place, book).unwrap();
    let mut told = case.place.clone();
    tell(&case.rules, &mut told, &locks);
    let view = locks.supply_view(&case.place, &case.rules).unwrap();
    [told, view]
}

fn plan(rules: &Rules, place: &PlaceState) -> std::sync::Arc<HomePlan> {
    HomePlan::of(rules, place, 0, None, None).unwrap().unwrap()
}

fn lay(case: &mut Case, at: GrainPlace, good: usize, units: u64, age: u128) {
    let ages = if let GrainPlace::Account(house) = at {
        account(&mut case.place, house, 0, good, units);
        let ages = &mut case.place.buildings[house].recipe_state.account_spoilage;
        ages.entry(0).or_default()
    } else {
        case.place.pops[0].stock[good] += units;
        &mut case.place.pops[0].consumption.stock_spoilage
    };
    ages.set(key(good), age);
}

#[test]
fn ck894_a_bushel_that_an_estate_holds_backs_no_bag() {
    for in_account in [false, true] {
        let mut case = case(1, 9, 21);
        let house = storehouse(&case.rules, &mut case.place);
        let at = if in_account {
            GrainPlace::Account(house)
        } else {
            STORE
        };
        let oats = case.oats;
        lay(&mut case, at, oats, 1, 0);
        let bags = case.bags(0, &[(at, 5)]);
        let book = estate(&case, at, oats, 1);
        let locks = PlaceEstateLocks::snapshot(&case.place, &book).unwrap();
        // The estate is there already.
        let mut held = case.place.clone();
        let new = [bags.clone()];
        assert!(
            accept(&case.rules, &mut held, &locks, &new, &[])
                .unwrap()
                .is_empty()
        );
        // It opens once the bags have been promised, and the stock itself does not change.
        let none = PlaceEstateLocks::default();
        let mut later = case.place.clone();
        let taken = accept(&case.rules, &mut later, &none, &new, &[]).unwrap();
        assert_eq!(taken[0].bags, 5);
        assert!(plan(&case.rules, &later).gaps(5).unwrap().is_empty());
        renew(&case.rules, &mut later, &book).unwrap();
        // So it is when the game is loaded and the work is told again.
        let mut loaded = reload(&later);
        accept(&case.rules, &mut loaded, &locks, &new, &[]).unwrap();
        for place in [held, later, loaded] {
            let view = locks.supply_view(&place, &case.rules).unwrap();
            for place in [place, view] {
                let plan = plan(&case.rules, &place);
                assert!(plan.work().deliveries.is_empty(), "{at:?}");
                assert_eq!(plan.gaps(5).unwrap()[0].from, 0);
                assert!(
                    plan.grain()
                        .unwrap()
                        .iter()
                        .all(|row| row.free == 0 && row.own_food_only == 0)
                );
            }
        }
        // Once the estate lets it go the bags can come.
        let mut free = case.place.clone();
        renew(&case.rules, &mut free, &ContractBook::default()).unwrap();
        assert_eq!(
            accept(&case.rules, &mut free, &none, &new, &[])
                .unwrap()
                .len(),
            1
        );
    }
}

#[test]
fn ck894_held_food_feeds_nobody_and_every_reader_finds_the_same_with_or_without_it() {
    for (units, held) in [(5, 0), (5, 3), (5, 5), (70, 9)] {
        for at in 0..3 {
            let mut case = case(2, 10, 1);
            case.rules.goods[case.meal].spoil_ppm = 1_000;
            let house = storehouse(&case.rules, &mut case.place);
            let farm = crate::swap_tests::add_building(&case.rules, &mut case.place, "farm", 1);
            crate::swap_tests::own(&mut case.place, farm, 0, 1);
            let at = [STORE, GrainPlace::Account(house), GrainPlace::Share(farm)][at];
            let meal = case.meal;
            if at == GrainPlace::Share(farm) {
                case.place.buildings[farm].stock[meal] = units;
            } else {
                lay(&mut case, at, meal, units, 400_000);
            }
            case.feed(0, 1);
            let book = estate(&case, at, meal, held);
            let [told, view] = both(&case, &book);
            let [with, without] = [&told, &view].map(|place| plan(&case.rules, place));
            assert_eq!(with.gaps(365).unwrap(), without.gaps(365).unwrap());
            for days in [1, 5, 20, 60] {
                for given in 0..=units.min(8) {
                    let given = [(meal, given)];
                    let fed = [&with, &without].map(|plan| plan.feeds(days, &given).unwrap());
                    assert_eq!(fed[0], fed[1], "{held} of {units} in {at:?}");
                    // Nobody gives or eats what an estate holds.
                    assert!(!fed[0] || given[0].1 + days <= units - held + 1);
                }
            }
            // The place that still has the held food counts it on both sides of the line.
            let here = if at == GrainPlace::Share(farm) {
                0
            } else {
                held
            };
            let more = u128::from(here) * u128::from(case.burn);
            let lines = [&with, &without].map(|plan| plan.line(20).unwrap());
            assert_eq!(lines[0], if lines[1] == 0 { 0 } else { lines[1] + more });
            let short = crate::food_plan::short_of_food(&case.rules, &told, &view, 0).unwrap();
            assert_eq!(short, !with.gaps(20).unwrap().is_empty());
            assert_eq!(short, lines[1] > 0);
        }
    }
}

#[test]
fn ck894_held_food_keeps_no_alms_away_and_a_gift_counts_in_full() {
    let mut case = case(1, 10, 1);
    let meal = case.meal;
    lay(&mut case, STORE, meal, 50, 0);
    let burn = u128::from(case.burn);
    for held in [0, 9, 50] {
        let [told, view] = both(&case, &estate(&case, STORE, meal, held));
        let own = u128::from(50 - held);
        for (place, there) in [(&told, 50), (&view, own)] {
            let alms = AlmsDay::of(&case.rules, place).unwrap();
            let need = |food: u128| alms.in_need(0, food, burn).unwrap();
            // It lacks the days that its own food does not feed. A part of them leaves it short, and all of them do not.
            let lacks = (60 - own) * burn;
            assert!(need(there * burn) && need(there * burn + lacks - 1));
            assert!(!need(there * burn + lacks));
        }
    }
    // Who lacks nothing needs none, whatever else is held.
    lay(&mut case, STORE, meal, 20, 0);
    let [told, _] = both(&case, &estate(&case, STORE, meal, 10));
    let alms = AlmsDay::of(&case.rules, &told).unwrap();
    assert!(!alms.in_need(0, 0, burn).unwrap());
}

#[test]
fn ck894_orders_and_the_year_ahead_do_not_count_on_held_food() {
    for spoil in [0, 2_000] {
        let mut case = case(1, 10, 1);
        let meal = case.meal;
        case.rules.goods[meal].spoil_ppm = spoil;
        let house = storehouse(&case.rules, &mut case.place);
        lay(&mut case, STORE, meal, 40, 0);
        lay(&mut case, GrainPlace::Account(house), meal, 30, 900_000);
        let book = estate(&case, GrainPlace::Account(house), meal, 25);
        let [told, view] = both(&case, &book);
        let today = told.now.date().unwrap();
        let year = |place: &PlaceState| {
            crate::food_energy::year_projection(&case.rules, place, 0, today).unwrap()
        };
        assert_eq!(year(&told), year(&view));
        assert_ne!(year(&told), year(&case.place));
        // The entry that brings the holds along finds the same in a place that does not know them.
        let locks = PlaceEstateLocks::snapshot(&case.place, &book).unwrap();
        let context =
            crate::food_energy::PlaceFoodContext::with_locks(&case.rules, &case.place, &locks);
        let held = u128::from(40_u64 + 5) * u128::from(case.burn);
        let flow = (case.burn, case.burn);
        let found =
            context
                .unwrap()
                .year_projection_from(&case.rules, &case.place, 0, today, flow, held);
        let viewed = crate::food_energy::PlaceFoodContext::new(&case.rules, &view).unwrap();
        let viewed = viewed.year_projection_from(&case.rules, &view, 0, today, flow, held);
        assert_eq!(found, viewed);
        let order = |place| crate::food_targets::food_total(&case.rules, place, 0).unwrap();
        assert_eq!(order(&told), order(&view));
    }
}

#[test]
fn ck894_what_was_eaten_early_costs_only_what_its_loss_is_beyond_it() {
    // Ten units in a farm that lose a tenth a day, and two that were eaten in the evening: with or without old losses of their own.
    for (age, more) in [
        (0, 0),
        (1_700_000, 0),
        (1_800_000, 0),
        (1_800_001, 1),
        (1_999_999, 199_999),
    ] {
        let mut case = case(1, 10, 1);
        let meal = case.meal;
        case.rules.goods[meal].spoil_ppm = 100_000;
        let farm = crate::swap_tests::add_building(&case.rules, &mut case.place, "farm", 1);
        crate::swap_tests::own(&mut case.place, farm, 0, 1);
        case.place.buildings[farm].stock[meal] = 10;
        let lost = |case: &Case| plan(&case.rules, &case.place).lost(&[1]).unwrap()[0];
        let alone = lost(&case);
        let state = &mut case.place.buildings[farm].recipe_state;
        state.eaten_early.add(key(meal), 2, age).unwrap();
        let with = lost(&case);
        // The excess is charged once, and a part of a kcal as a whole one.
        let unit = u128::from(case.burn);
        let excess = more * unit;
        assert!((excess / SCALE..=excess.div_ceil(SCALE)).contains(&(with - alone)));
        let days = |case: &Case, day| plan(&case.rules, &case.place).lost(&[day]).unwrap()[0];
        assert!(days(&case, 2) >= with);
        // One of the ten is today's food.
        case.place.buildings[farm].stock[meal] = 9;
        let mut book = ContractBook::default();
        crate::spoilage::spoil_place(&case.rules, &mut case.place, &mut book).unwrap();
        let gone = 9 - case.place.buildings[farm].stock[meal];
        assert!(u128::from(gone) * unit <= with, "{gone} {with}");
    }
}

#[test]
fn ck894_a_share_keeps_enough_for_the_losses_of_the_whole_barn() {
    // A hundred bushels in a barn, ninety of them for an estate. They lose 200 millionths a day, and in 200 days all of it may fall on the ten.
    let mut case = case(2, 3, 14);
    case.rules.goods[case.oats].spoil_ppm = 200;
    let farm = crate::swap_tests::add_building(&case.rules, &mut case.place, "barn", 1);
    crate::swap_tests::own(&mut case.place, farm, 0, 1);
    case.place.buildings[farm].stock[case.oats] = 100;
    case.feed(0, 199);
    let mut hold = estate(&case, GrainPlace::Share(farm), case.oats, 90);
    hold.estates.values_mut().for_each(|hold| hold.pop = 2);
    let [told, view] = both(&case, &hold);
    let mut found = Vec::new();
    for place in [&told, &view] {
        let kept = plan(&case.rules, place).grain().unwrap();
        let kept = kept.iter().map(|row| row.own_food_only).sum::<u64>();
        // The rest of it leaves, and the noons go by.
        let (mut stock, mut age) = (90 + kept, 0);
        for _ in 0..200 {
            let (lost, rest) = crate::spoilage::daily_loss(stock, age, 200).unwrap();
            (stock, age) = (stock - lost, rest);
        }
        assert!(stock > 90, "{kept} {stock}");
        found.push(kept);
    }
    assert_eq!(found[0], found[1]);
}

#[test]
fn ck894_a_load_from_an_account_of_another_age_is_what_its_preview_said() {
    for held in [0, 4] {
        let mut case = case(1, 9, 1);
        case.rules.goods[case.oats].spoil_ppm = 3_000;
        let house = storehouse(&case.rules, &mut case.place);
        let oats = case.oats;
        lay(&mut case, STORE, oats, 40, 100_000);
        lay(&mut case, GrainPlace::Account(house), oats, 20, 15_000_000);
        let book = estate(&case, GrainPlace::Account(house), oats, held);
        let locks = PlaceEstateLocks::snapshot(&case.place, &book).unwrap();
        let [mut place, _] = both(&case, &book);
        let mut goods = vec![0; case.rules.goods.len()];
        goods[oats] = 60;
        let animals = vec![0; case.rules.herd_species.len()];
        let prices = place.prices_milli.clone();
        let view = locks.supply_view(&place, &case.rules).unwrap();
        let homes = PlaceFood::now(&case.rules, &view, &prices, None).unwrap();
        let before = place.clone();
        let (told, ages) = trade::stock::try_take(
            &case.rules,
            &place,
            &prices,
            0,
            &goods,
            &animals,
            &locks,
            false,
            &homes,
            None,
        )
        .unwrap();
        assert_eq!(place, before);
        let mut lots = FoodStore::plain(&case.rules, &place, &locks, &prices).unwrap();
        let mut age = crate::spoilage::Ages::default();
        let none = vec![0; goods.len()];
        let got = trade::take(
            &case.rules,
            &mut place,
            &prices,
            0,
            &goods,
            &animals,
            &locks,
            &none,
            &mut age,
            false,
            &mut lots,
        )
        .unwrap();
        assert_eq!((&told.goods, &ages), (&got.goods, &age));
        assert!(got.goods[oats] > 0);
        // What stays still is what the home keeps now, and nothing that is held has left.
        let kept = kept_at(&case.rules, &place, 0, &locks)
            .unwrap()
            .of(oats, false);
        let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert!(accounts.pops[0][oats] >= held);
        let stays = place.pops[0].stock[oats] + accounts.pops[0][oats] - held;
        assert!(stays >= kept, "{stays} {kept}");
        assert_eq!(stays + got.goods[oats], 60 - held);
    }
}
