//! Hand querns: what a mill plans to order, and the room that it counts on (CK-877).

use ck_economy::internal::consumption::pop_store_accepts;
use ck_economy::internal::consumption_tests::ledger_ops::split_fraction;
use ck_economy::internal::consumption_tests::set_unfinished;
use ck_economy::{Employment, Order, PlaceState, RecipeInput, Rules};
use ck_economy_consumption::fixtures::mill_days::{Planned, after_the_market, made};
use ck_economy_production::daily_capacity::good_cap;
use ck_economy_production::daily_recipe::recipe_credit_rates;
use ck_economy_production::fixtures::querns::Mill;
use ck_economy_production::internal::consumption_tests::{book_orders, debits};
use ck_economy_production::internal::testing;
use ck_economy_world::fixtures::to_order::{BARLEY_BAGS, OAT_BAGS};
use ck_economy_world::fixtures::{good, prepare_test_people, shipped, sync_levels};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

/// The bags that two mills plan for the same home, which has room for three. The first has this much barley. With `cattle` both farms also
/// have a butcher, so that their morning is shared out between him and the miller.
fn bags_for_a_home_with_room_for_three(first_mills_barley: u64, cattle: bool) -> [u64; 2] {
    let mut mill = Mill::with(shipped(), &[("barley", 9), ("stone", 1)]);
    let (barley, key) = (good(&mill.rules, BARLEY_BAGS), mill.key(BARLEY_BAGS));
    mill.fill_store();
    let pop = &mut mill.place.pops[0];
    let people = pop.workers + pop.dependents;
    pop.stock.fill(0);
    pop.stock[barley] = mill.rules.goods[barley].pop_limit_milli * people / 1000 - 3;
    if cattle {
        let farm = mill.rules.building_def("farm").unwrap();
        let butchers = farm.methods.iter().position(|method| {
            let mut recipes = method.recipes.iter();
            recipes.any(|recipe| matches!(recipe.input, RecipeInput::Butcher(_)))
        });
        let building = &mut mill.place.buildings[0];
        building.method_levels[butchers.unwrap()] = 1;
        sync_levels(&mill.rules, building);
        building.herds = vec![5; mill.rules.herd_species.len()];
    }
    mill.wants(&[(BARLEY_BAGS, Some(0), 2)]);
    let mut second = mill.place.buildings[0].clone();
    second.recipe_state.to_order.orders[0].wanted = 5;
    mill.place.buildings.push(second);
    mill.place.buildings[0].stock[good(&mill.rules, "barley")] = first_mills_barley;
    let plans = mill.morning().plans;
    assert!(plans.iter().all(|plan| plan.has_herd == cattle));
    let definition = mill.rules.building_def("farm").unwrap();
    let mut made = [0; 2];
    for ((made, plan), building) in made.iter_mut().zip(&plans).zip(&mill.place.buildings) {
        let mut state = building.recipe_state.clone();
        let booked = book_orders(&plan.recipes, &mill.rules, definition, &mut state);
        booked.unwrap();
        *made = state.to_order.finished.get(&key).copied().unwrap_or(0);
    }
    made
}

/// Gives a building one worker of the first home in each of these jobs, and no others.
fn staff(place: &mut PlaceState, at: usize, jobs: &[&str]) {
    place.buildings[at].employment[0] = Employment {
        workers: jobs.len().try_into().unwrap(),
        jobs: jobs.iter().map(|job| ((*job).into(), 1)).collect(),
        ..Default::default()
    };
    prepare_test_people(place);
}

/// A farm that grinds and brews.
fn brewery(stock: &[(&str, u64)]) -> Mill {
    let mut mill = Mill::cramped(stock);
    let farm = mill.rules.building_def("farm").unwrap();
    let mut methods = farm.methods.iter();
    let brewing = methods.position(|item| item.id == "brewing").unwrap();
    let building = &mut mill.place.buildings[0];
    building.method_levels[brewing] = 1;
    sync_levels(&mill.rules, building);
    staff(&mut mill.place, 0, &["miller", "peasant_labour"]);
    mill
}

#[test]
fn two_mills_do_not_count_on_the_same_room_in_a_home() {
    for cattle in [false, true] {
        assert_eq!(bags_for_a_home_with_room_for_three(9, cattle), [2, 1]);
        // A mill without grain takes no room from the other.
        assert_eq!(bags_for_a_home_with_room_for_three(0, cattle), [0, 3]);
    }
}

#[test]
fn a_home_that_has_room_for_less_at_noon_gets_so_many_whole_bags() {
    let mut mill = Mill::cramped(&[]);
    let barley = good(&mill.rules, BARLEY_BAGS);
    // So small that only the number of bags counts.
    mill.rules.goods[barley].volume_ml = 1;
    for pop in &mut mill.place.pops {
        pop.stock.fill(0);
    }
    for id in ["barley", "stone"] {
        mill.state().pantry_milli.insert(id.into(), 1000);
    }
    mill.fill_store();
    // Half a bag is begun for the first home, and the morning means to finish it and two more.
    let half = split_fraction(&ExactRatio::from_unsigned(1, 2)).unwrap().1;
    let begun = BTreeMap::from([(Some(0), half.unwrap())]);
    let key = mill.key(BARLEY_BAGS);
    set_unfinished(&mut mill.state().to_order, BTreeMap::from([(key, begun)]));
    mill.wants(&[(BARLEY_BAGS, Some(0), 3)]);
    let pop = &mill.place.pops[0];
    let people = pop.workers + pop.dependents;
    let limit = mill.rules.goods[barley].pop_limit_milli * people / 1000;
    let (ledgers, _) = after_the_market(&mut mill, |place| {
        place.pops[0].stock[barley] = limit - 1;
    });
    // The half that was missing takes a tenth of a bushel.
    assert_eq!(made(&ledgers, barley), 1);
    assert_eq!(mill.state().pantry_milli["barley"], 900);
    let order = &mill.place.buildings[0].recipe_state.to_order;
    assert_eq!(
        testing::begun(order, key, Some(0)).unwrap(),
        ExactRatio::ZERO
    );
}

#[test]
fn an_order_that_goes_at_noon_leaves_its_bushel_closed_and_no_room_for_the_next() {
    let meal = |filled: bool| {
        let mut mill = Mill::cramped(&[("barley", 1)]);
        let (oats, barley) = (good(&mill.rules, OAT_BAGS), good(&mill.rules, BARLEY_BAGS));
        for id in ["oats", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        // The store has as much barley flour as it may have, and no space left. Only an opened bushel makes room, for the oatmeal.
        mill.rules.goods[barley].volume_ml = 1;
        let straw = good(&mill.rules, "straw");
        mill.rules.goods[straw].volume_ml = 1000;
        let building = &mut mill.place.buildings[0];
        let cap = good_cap(&mill.rules, building, barley).unwrap();
        building.stock[barley] = cap;
        mill.fill_store();
        // The bushel stands in the store too.
        mill.place.buildings[0].stock[straw] -= 35;
        assert_eq!(mill.room(mill.key(OAT_BAGS)), 0);
        for pop in &mut mill.place.pops {
            pop.stock.fill(0);
        }
        mill.wants(&[(BARLEY_BAGS, Some(0), 1), (OAT_BAGS, None, 1)]);
        let (ledgers, _) = after_the_market(&mut mill, |place| {
            if filled {
                place.pops[0].stock[barley] = 1_000_000;
            }
        });
        (made(&ledgers, oats), mill.stock("barley"))
    };
    assert_eq!(meal(false), (1, 0));
    assert_eq!(meal(true), (0, 1));
}

#[test]
fn a_bushel_that_the_brewer_opens_later_makes_no_room_for_the_miller() {
    // The store is full in the morning, or the noon market fills it. Gives the bags made, and the bushels that are held for the ale.
    let meal = |noon: bool, full: bool| {
        let mut mill = brewery(&[("barley", 1)]);
        let (oats, barley) = (mill.key(OAT_BAGS), good(&mill.rules, "barley"));
        for id in ["oats", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        let straw = good(&mill.rules, "straw");
        mill.rules.goods[straw].volume_ml = 1000;
        mill.fill_store();
        mill.place.buildings[0].stock[straw] -= 35;
        assert_eq!(mill.room(oats), 0);
        let free = |place: &mut PlaceState| place.buildings[0].stock[straw] -= 30;
        let fill = |place: &mut PlaceState| place.buildings[0].stock[straw] += 30;
        if noon || !full {
            free(&mut mill.place);
        }
        mill.wants(&[(OAT_BAGS, None, 1)]);
        let (ledgers, plans) = after_the_market(&mut mill, |place| {
            if noon && full {
                fill(place);
            }
        });
        let held = plans[0].recipes.reservation.stock[barley];
        (made(&ledgers, oats as usize), held)
    };
    for noon in [false, true] {
        assert_eq!(meal(noon, false), (1, 1));
        assert_eq!(meal(noon, true), (0, 1));
    }
}

#[test]
fn the_miller_and_the_brewer_share_the_open_grain_and_open_no_bushel_twice() {
    let mut mill = brewery(&[("barley", 3)]);
    let flour = good(&mill.rules, BARLEY_BAGS);
    for id in ["barley", "stone"] {
        mill.state().pantry_milli.insert(id.into(), 1000);
    }
    mill.wants(&[(BARLEY_BAGS, None, 4)]);
    let barley = good(&mill.rules, "barley");
    let planned = mill.morning().plans.remove(0).recipes;
    let debit = debits(&planned, &mill.rules, &mill.place.buildings[0]);
    let debit = debit.unwrap()[barley];
    let (ledgers, mut plans) = after_the_market(&mut mill, |_| {});
    // Four bags take eight tenths of the open bushel, and none is opened for them.
    assert_eq!((made(&ledgers, flour), mill.stock("barley")), (4, 3));
    assert_eq!(mill.state().pantry_milli["barley"], 200);
    assert!(debit > 800);
    let prices = mill.place.prices_milli.clone();
    let farm = mill.rules.building_def("farm").unwrap();
    let rates = recipe_credit_rates(&mill.rules, farm).unwrap();
    let factors = vec![1000; mill.place.buildings[0].level_records.len()];
    // The brewer has used all his time, so he takes no more than he planned.
    let (rules, place) = (&mill.rules, &mut mill.place);
    for levels in &mut plans[0].level_work {
        levels.clear();
    }
    let ale = plans[0].process_reserved(rules, place, 0, &prices, 6, &factors, &rates);
    assert!(ale.unwrap().produced[good(&mill.rules, "ale")] > 0);
    let left = mill.stock("barley") * 1000 + mill.state().pantry_milli["barley"];
    assert_eq!(left, 4000 - debit);
}

#[test]
fn a_sack_of_husks_from_one_mill_takes_the_room_that_the_next_one_counted_on() {
    // The first mill grinds half a bag for the second home. Its husks make a whole sack if there were enough of them before, and with both
    // stores full it goes to its owner. That is the first home, which has room for one sack or one bag and has ordered a bag at the other mill.
    let bags = |sack: bool| {
        let mut mill = Mill::cramped(&[]);
        let (key, husks) = (mill.key(BARLEY_BAGS), good(&mill.rules, "husks"));
        for id in [key as usize, husks] {
            mill.rules.goods[id].volume_ml = 8000;
        }
        mill.state().pantry_milli.insert("stone".into(), 1000);
        mill.fill_store();
        for pop in &mut mill.place.pops {
            pop.stock.fill(0);
        }
        let mut second = mill.place.buildings[0].clone();
        let order = |recipient| Order {
            good: key,
            recipient: Some(recipient),
            wanted: 1,
            made: 0,
        };
        second.recipe_state.to_order.orders = vec![order(0)];
        let open = &mut second.recipe_state.pantry_milli;
        open.insert("barley".into(), 200);
        mill.place.buildings.push(second);
        mill.state().to_order.orders = vec![order(1)];
        mill.state().pantry_milli.insert("barley".into(), 100);
        if sack {
            mill.state().output_milli.insert("husks".into(), 990);
        }
        let straw = good(&mill.rules, "straw");
        mill.rules.goods[straw].pop_limit_milli = 1_000_000_000;
        mill.rules.goods[straw].volume_ml = 1000;
        let pop = &mut mill.place.pops[0];
        let people = pop.workers + pop.dependents;
        let takes = |rules: &Rules, stock: &[u64], good: usize| {
            pop_store_accepts(rules, people, stock, good, u64::MAX).unwrap()
        };
        pop.stock[straw] = takes(&mill.rules, &pop.stock, straw) - 8;
        assert_eq!(takes(&mill.rules, &pop.stock, key as usize), 1);
        // Both stores are full of straw in the larger bundles.
        for building in &mut mill.place.buildings {
            building.stock[straw] *= 8;
        }
        assert_eq!(mill.room(key), 0);
        let planned = mill.morning().plans;
        assert!(planned.iter().all(|plan| plan.recipes.recipes.len() == 1));
        let (ledgers, _) = after_the_market(&mut mill, |_| {});
        let second = &mill.place.buildings[1].recipe_state;
        (
            made(&ledgers, husks),
            made(&ledgers, key as usize),
            second.pantry_milli.get("barley").copied().unwrap_or(0),
        )
    };
    assert_eq!(bags(false), (0, 1, 0));
    assert_eq!(bags(true), (1, 0, 200));
}
