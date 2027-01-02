//! Hand querns and mills at work: what they grind, and the room and the stone that they ask for (CK-877).

use crate::fixtures::building_wants;
use crate::fixtures::querns::Mill;
use crate::fixtures::to_order::{BARLEY_BAGS, OAT_BAGS};
use crate::fixtures::{good, shipped, sync_levels};
use crate::internal::consumption_tests::room::hold;
use crate::internal::consumption_tests::to_order::valid;
use crate::internal::consumption_tests::yearly_projection::yearly_recipe_value;
use crate::internal::testing;
use crate::internal::testing::{begun, own_make_room};
use crate::recipe::monthly_projection::monthly_recipe_projection;
use crate::to_order::room::{note_rooms, release};
use ck_economy::fractions::Fraction;
use ck_economy::internal::consumption::pop_store_accepts;
use ck_economy::internal::consumption_tests::ledger_ops::split_fraction;
use ck_economy::internal::consumption_tests::{set_unfinished, unfinished};
use ck_economy::internal::testing::fraction_value;
use ck_economy::internal::to_order::judging;
use ck_economy::{FoodPart, Rules, ToOrder};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

fn days(numerator: u128, denominator: u128) -> Fraction {
    Fraction::ratio(numerator, denominator)
}

/// Half a bag of barley flour begun for each of two homes. The first has room for one bag, the second for none and the store for one.
fn one_bag_for_a_home_and_one_for_the_store() -> Mill {
    let mut mill = Mill::cramped(&[]);
    let (barley, straw) = (mill.key(BARLEY_BAGS), good(&mill.rules, "straw"));
    for id in ["barley", "oats", "stone"] {
        mill.state().pantry_milli.insert(id.into(), 1000);
    }
    // A bag takes as much room as eight bundles of straw.
    for flour in [BARLEY_BAGS, OAT_BAGS] {
        let flour = good(&mill.rules, flour);
        mill.rules.goods[flour].volume_ml = 8000;
    }
    mill.rules.goods[straw].volume_ml = 1000;
    mill.rules.goods[straw].pop_limit_milli = 1_000_000_000;
    for (pop, room) in mill.place.pops.iter_mut().zip([1, 0]) {
        pop.stock.fill(0);
        let people = pop.workers + pop.dependents;
        let takes = |stock: &[u64], good: usize| {
            pop_store_accepts(&mill.rules, people, stock, good, u64::MAX)
        };
        pop.stock[straw] = takes(&pop.stock, straw).unwrap() - 8 * room;
        assert_eq!(takes(&pop.stock, barley as usize).unwrap(), room);
    }
    mill.fill_store();
    while mill.room(barley) == 0 {
        mill.place.buildings[0].stock[straw] -= 1;
    }
    assert_eq!(mill.room(barley), 1);
    let half = split_fraction(&ExactRatio::from_unsigned(1, 2)).unwrap().1;
    let begun = [0, 1].map(|home| (Some(home), half.clone().unwrap()));
    set_unfinished(
        &mut mill.state().to_order,
        BTreeMap::from([(barley, begun.into())]),
    );
    mill
}

/// The bags of barley flour that the mill's own store takes when it has none.
fn own_cap(mill: &Mill) -> u64 {
    let mut empty = mill.place.buildings[0].clone();
    let good = mill.key(BARLEY_BAGS) as usize;
    empty.stock[good] = 0;
    own_make_room(&mill.rules, &empty, good).unwrap()
}

#[test]
fn ten_bushels_of_barley_give_fifty_bags_and_seven_sacks_whatever_the_days() {
    let mut mill = Mill::new(&[("barley", 10), ("stone", 1)]);
    let (flour, husks) = (mill.key(BARLEY_BAGS), mill.key("husks"));
    let mut made = BTreeMap::<u32, u64>::new();
    for day in 0..12 {
        let left = 50 - made.get(&flour).copied().unwrap_or(0);
        mill.wants(&[(BARLEY_BAGS, None, left)]);
        for (good, units) in mill.grinds(Fraction::integer(1)) {
            *made.entry(good).or_default() += units;
        }
        // The month ends in the middle of a bushel, a bag and a sack, and the game is saved and read again.
        if day == 4 {
            mill.payday();
            mill.reload();
        }
    }
    assert_eq!(made, BTreeMap::from([(flour, 50), (husks, 7)]));
    assert_eq!(mill.stock("barley"), 0);
    assert_eq!(unfinished(&mill.state().to_order), &BTreeMap::new());
    // 10.9 days of work have worn 10.9 thousandths of the load.
    let worn = ExactRatio::from(1000_u64) - mill.stone_open();
    assert_eq!(worn, ExactRatio::from_unsigned(109, 10));
}

#[test]
fn a_day_goes_from_one_grain_to_the_next_and_no_bag_is_finished_with_the_other() {
    let mut mill = Mill::new(&[("oats", 5), ("barley", 5), ("stone", 1)]);
    let (oats, barley) = (mill.key(OAT_BAGS), mill.key(BARLEY_BAGS));
    mill.wants(&[(OAT_BAGS, Some(0), 5), (BARLEY_BAGS, None, 50)]);
    // One bushel of oats takes 0.725 days, and 0.275 days are left for the barley.
    let made = mill.grinds(Fraction::integer(1));
    let husks = mill.key("husks");
    assert_eq!(made, BTreeMap::from([(oats, 5), (barley, 1), (husks, 1)]));
    let begun = ExactRatio::from_unsigned(275 * 5, 1090) - ExactRatio::ONE;
    assert_eq!(
        testing::begun(&mill.state().to_order, barley, None).unwrap(),
        begun
    );
    assert_eq!(mill.stone_open(), ExactRatio::from(999_u64));

    // Payday and a night on disk leave the bag as it is. The next day's oats do not fill it.
    mill.payday();
    mill.reload();
    mill.wants(&[(OAT_BAGS, None, 5)]);
    assert_eq!(mill.grinds(Fraction::integer(1))[&oats], 5);
    assert_eq!(
        testing::begun(&mill.state().to_order, barley, None).unwrap(),
        begun
    );
    // A home's bag of barley is not finished with what is begun for sale either.
    mill.wants(&[(BARLEY_BAGS, Some(0), 1)]);
    mill.grinds(days(1090, 5000 * 2));
    let state = &mill.state().to_order;
    assert_eq!(testing::begun(state, barley, None).unwrap(), begun);
    let half = ExactRatio::from_unsigned(1, 2);
    assert_eq!(testing::begun(state, barley, Some(0)).unwrap(), half);

    // The rest of the bag for sale takes only the rest of its work.
    mill.wants(&[(BARLEY_BAGS, None, 1)]);
    let before = mill.stone_open();
    assert_eq!(mill.grinds(Fraction::integer(1))[&barley], 1);
    let worn = (ExactRatio::ONE - begun) * ExactRatio::from_unsigned(109, 500);
    assert_eq!(before - mill.stone_open(), worn);
}

#[test]
fn nothing_is_ground_without_stone_or_an_order() {
    for (stone, wanted) in [(0, 50), (1, 0)] {
        let mut mill = Mill::new(&[("oats", 10), ("barley", 10), ("stone", stone)]);
        // Iron is no stone.
        mill.place.buildings[0].stock[good(&mill.rules, "iron_tools")] = 10;
        mill.wants(&[(OAT_BAGS, None, wanted), (BARLEY_BAGS, None, wanted)]);
        let before = mill.place.clone();
        assert_eq!(mill.grinds(Fraction::integer(1)), BTreeMap::new());
        assert_eq!(mill.place, before);
    }
}

#[test]
fn half_a_thousandth_of_a_load_grinds_ten_kilograms() {
    let mut mill = Mill::new(&[("oats", 10)]);
    mill.state().pantry_milli.insert("stone".into(), 1);
    mill.wants(&[(OAT_BAGS, None, 50)]);
    mill.grinds(days(1, 2));
    assert_eq!(mill.stone_open(), days(1, 2).to_exact_ratio());
    mill.payday();
    let bags = |mill: &mut Mill| {
        let oats = mill.key(OAT_BAGS);
        begun(&mill.state().to_order, oats, None).unwrap()
    };
    let begun = bags(&mut mill);
    let made = mill.grinds(Fraction::integer(1));
    assert_eq!(mill.stone_open(), ExactRatio::ZERO);
    let whole = made.get(&mill.key(OAT_BAGS)).copied().unwrap_or(0);
    let bushels = (ExactRatio::from(whole) + bags(&mut mill) - begun) / ExactRatio::from(5_u64);
    // At 14.5 kilograms a bushel.
    let kilograms = bushels * ExactRatio::from_unsigned(29, 2);
    assert_eq!(kilograms, ExactRatio::from(10_u64));
    let after = mill.place.clone();
    assert_eq!(mill.grinds(Fraction::integer(1)), BTreeMap::new());
    assert_eq!(mill.place, after);
}

#[test]
fn a_mill_that_rests_keeps_what_it_has_begun_and_one_that_is_gone_loses_it() {
    let mut mill = Mill::new(&[("barley", 5), ("stone", 1)]);
    let barley = mill.key(BARLEY_BAGS);
    mill.wants(&[(BARLEY_BAGS, None, 50)]);
    let finished = mill.grinds(days(1, 4));
    // The bags that are finished have their husks too.
    let sack = ExactRatio::from(finished.values().sum::<u64>() * 140);
    let begun = begun(&mill.state().to_order, barley, None).unwrap();
    let open = mill.stone_open();
    assert!(begun > ExactRatio::ZERO);
    mill.place.buildings[0].level_records[0].paused = true;
    for _ in 0..3 {
        mill.payday();
        mill.reload();
    }
    assert_eq!(
        testing::begun(&mill.state().to_order, barley, None).unwrap(),
        begun
    );
    assert_eq!(mill.stone_open(), open);

    let building = &mut mill.place.buildings[0];
    building.method_levels[mill.method] = 0;
    sync_levels(&mill.rules, building);
    mill.payday();
    let state = mill.state().clone();
    assert_eq!(state.to_order, ToOrder::default());
    assert_eq!(state.monthly_inputs, BTreeMap::new());
    // The bag's part and the stone's paid part are counted as lost, and the open stone stays.
    let lost = |id: &str| {
        let whole = state.spoiled_milli.get(id).copied().unwrap_or(0);
        ExactRatio::from(whole) + fraction_value(state.spoiled_fractions.get(id)).unwrap()
    };
    assert_eq!(lost(BARLEY_BAGS), &begun * ExactRatio::from(1000_u64));
    // A fifth of a bushel to the bag, and 700 thousandths of a sack to the bushel.
    assert_eq!(lost("husks"), begun * ExactRatio::from(140_u64) + sack);
    assert!(state.output_milli.is_empty() && state.output_fractions.is_empty());
    let in_pantry = ExactRatio::from(state.pantry_milli["stone"]);
    assert_eq!(lost("stone") + in_pantry, open);
}

#[test]
fn an_order_without_grain_takes_no_room_from_the_next() {
    let mut mill = Mill::cramped(&[]);
    let barley = mill.key(BARLEY_BAGS);
    // The barley lies open, so that grinding it frees no room.
    for id in ["barley", "stone"] {
        mill.state().pantry_milli.insert(id.into(), 1000);
    }
    mill.fill_store();
    let straw = good(&mill.rules, "straw");
    while mill.room(barley) == 0 {
        mill.place.buildings[0].stock[straw] -= 1;
    }
    assert_eq!(mill.room(barley), 1);
    mill.wants(&[(OAT_BAGS, None, 1), (BARLEY_BAGS, None, 1)]);
    let made = mill.grinds(Fraction::integer(5));
    assert_eq!(made.get(&barley), Some(&1));
    assert!(!made.contains_key(&mill.key(OAT_BAGS)));
}

#[test]
fn two_flours_share_the_room_of_a_home() {
    let mut mill = Mill::with(shipped(), &[("oats", 9), ("barley", 9), ("stone", 2)]);
    let (oats, barley) = (mill.key(OAT_BAGS), mill.key(BARLEY_BAGS));
    for flour in [oats, barley] {
        mill.rules.goods[flour as usize].pop_limit_milli = 1_000_000;
    }
    mill.fill_store();
    let pop = &mut mill.place.pops[0];
    pop.stock.fill(0);
    let straw = good(&mill.rules, "straw");
    mill.rules.goods[straw].pop_limit_milli = 1_000_000_000;
    let people = pop.workers + pop.dependents;
    let takes = |rules: &Rules, stock: &[u64], good: usize| {
        pop_store_accepts(rules, people, stock, good, u64::MAX).unwrap()
    };
    pop.stock[straw] = takes(&mill.rules, &pop.stock, straw);
    while takes(&mill.rules, &pop.stock, barley as usize) < 2 {
        pop.stock[straw] -= 1;
    }
    let room = takes(&mill.rules, &pop.stock, barley as usize);
    let wanted = room - 1;
    mill.wants(&[(BARLEY_BAGS, Some(0), wanted), (OAT_BAGS, Some(0), 100)]);
    note_rooms(&mut mill.place).unwrap();
    let made = mill.grinds(Fraction::integer(20));
    let bags = |good| made.get(&good).copied().unwrap_or(0);
    assert_eq!(bags(barley), wanted);
    let mut stock = mill.place.pops[0].stock.clone();
    stock[barley as usize] += bags(barley);
    assert!(bags(oats) <= takes(&mill.rules, &stock, oats as usize));
}

#[test]
fn the_store_keeps_the_room_for_the_days_bags_through_the_noon_market() {
    let mut mill = Mill::new(&[("barley", 9), ("stone", 1)]);
    let barley = mill.key(BARLEY_BAGS);
    let cap = own_cap(&mill);
    mill.place.buildings[0].stock[barley as usize] = cap - 2;
    mill.wants(&[(BARLEY_BAGS, None, 9)]);
    let held = BTreeMap::from([(barley, 9)]);
    let stock = mill.place.buildings[0].stock.clone();
    hold(&mill.rules, &mut mill.place.buildings[0], &held, &stock).unwrap();
    assert_eq!(
        mill.place.buildings[0].recipe_state.held_room,
        BTreeMap::from([(barley, 2)])
    );
    // It is theirs when they are ground. Only two more bags fit, whatever time there is.
    let farm = mill.rules.building_def("farm").unwrap();
    release(&mill.rules, farm, &mut mill.place.buildings[0]);
    let made = mill.grinds(Fraction::integer(30));
    assert_eq!(made[&barley], 2);
}

#[test]
fn each_home_has_the_room_for_its_own_bag() {
    // Half a bag of barley flour is begun for each of two homes with room for one, and the store is full.
    let day = |oatmeal_for: u32| {
        let mut mill = Mill::cramped(&[]);
        let (barley, oats) = (mill.key(BARLEY_BAGS), mill.key(OAT_BAGS));
        for flour in [barley, oats] {
            mill.rules.goods[flour as usize].volume_ml = 8000;
        }
        for id in ["barley", "oats", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        mill.fill_store();
        let straw = good(&mill.rules, "straw");
        mill.rules.goods[straw].pop_limit_milli = 1_000_000_000;
        mill.rules.goods[straw].volume_ml = 1000;
        mill.place.buildings[0].stock[straw] *= 8;
        let rules = &mill.rules;
        for pop in &mut mill.place.pops {
            pop.stock.fill(0);
            let people = pop.workers + pop.dependents;
            let takes = |stock: &[u64], good: usize| {
                pop_store_accepts(rules, people, stock, good, u64::MAX)
            };
            pop.stock[straw] = takes(&pop.stock, straw).unwrap() - 8;
            assert_eq!(takes(&pop.stock, barley as usize).unwrap(), 1);
        }
        let half = split_fraction(&ExactRatio::from_unsigned(1, 2)).unwrap().1;
        let begun = [0, 1].map(|home| (Some(home), half.clone().unwrap()));
        set_unfinished(
            &mut mill.state().to_order,
            BTreeMap::from([(barley, begun.into())]),
        );
        mill.wants(&[
            (BARLEY_BAGS, Some(0), 1),
            (BARLEY_BAGS, Some(1), 1),
            (OAT_BAGS, Some(oatmeal_for), 1),
        ]);
        note_rooms(&mut mill.place).unwrap();
        let made = mill.grinds(Fraction::integer(1));
        [barley, oats].map(|bags| made.get(&bags).copied().unwrap_or(0))
    };
    for home in [0, 1] {
        assert_eq!(day(home), [2, 0]);
    }
}

#[test]
fn a_bag_that_goes_to_the_store_finishes_what_is_begun_for_its_own_home() {
    let mut mill = one_bag_for_a_home_and_one_for_the_store();
    mill.wants(&[(BARLEY_BAGS, Some(0), 1), (BARLEY_BAGS, Some(1), 2)]);
    note_rooms(&mut mill.place).unwrap();
    let barley = mill.key(BARLEY_BAGS);
    // Half a bag of work for each. The store has no room for the second bag of the second home.
    let made = mill.grinds(Fraction::integer(1));
    assert_eq!(made[&barley], 2);
    assert_eq!(unfinished(&mill.state().to_order), &BTreeMap::new());
    assert_eq!(mill.state().pantry_milli["barley"], 800);
}

/// What no forecast can know yet: who will want flour. So a mill makes, uses and asks for nothing in one.
#[test]
fn a_mill_gives_nothing_in_a_forecast_and_asks_for_no_stone() {
    let mut mill = Mill::new(&[("barley", 30), ("oats", 30)]);
    mill.wants(&[(BARLEY_BAGS, None, 50), (OAT_BAGS, None, 50)]);
    note_rooms(&mut mill.place).unwrap();
    let stone = good(&mill.rules, "stone");
    assert_eq!(mill.orders_stone(), 0);
    mill.place.buildings[0].stock[stone] = 1;
    let (rules, building) = (judging(&mill.rules), &mill.place.buildings[0]);
    let definition = rules.building_def("farm").unwrap();
    let prices = &mill.place.prices_milli;
    let month = monthly_recipe_projection(rules, definition, building, 6, 30, prices, None);
    let month = month.unwrap();
    assert!(month.nominal.iter().all(BTreeMap::is_empty));
    assert!(month.values.iter().all(|value| *value == ExactRatio::ZERO));
    assert_eq!(month.projected.stock, building.stock);
    let year = yearly_recipe_value(rules, definition, building, 768, 6, prices);
    assert_eq!(year.unwrap(), ExactRatio::ZERO);
    // On the day itself it grinds.
    assert!(!mill.grinds(Fraction::integer(1)).is_empty());
}

#[test]
fn an_order_without_room_makes_way_for_the_next() {
    let mut mill = Mill::with(shipped(), &[("barley", 9), ("stone", 1)]);
    let barley = mill.key(BARLEY_BAGS);
    mill.place.pops[0].stock[barley as usize] = 1_000_000;
    mill.wants(&[(BARLEY_BAGS, Some(0), 3)]);
    let pop = mill.place.pops[0].clone();
    mill.place.pops.push(pop);
    mill.place.pops[1].stock.fill(0);
    let orders = [(BARLEY_BAGS, Some(0), 3), (BARLEY_BAGS, Some(1), 1)];
    mill.wants(&orders);
    note_rooms(&mut mill.place).unwrap();
    assert_eq!(
        mill.grinds(Fraction::integer(1)),
        BTreeMap::from([(barley, 1)])
    );
    let orders = &mill.state().to_order.orders;
    assert_eq!((orders[0].made, orders[1].made), (0, 1));
}

#[test]
fn a_full_store_takes_flour_where_the_grain_it_comes_from_lay() {
    let mut mill = Mill::new(&[("stone", 1)]);
    let (grain, barley) = (good(&mill.rules, "barley"), mill.key(BARLEY_BAGS));
    for id in [grain, barley as usize] {
        mill.rules.goods[id].stacked_outside = false;
    }
    // Barley up to the roof.
    let room =
        |mill: &Mill, good| own_make_room(&mill.rules, &mill.place.buildings[0], good).unwrap();
    mill.rules.goods[grain].pop_limit_milli = 1_000_000;
    mill.place.buildings[0].stock[grain] = room(&mill, grain);
    // Less than what a bushel gives.
    assert!(room(&mill, barley as usize) < 5);
    // One bag takes a fifth of a bushel, and the whole sack leaves its place in the store.
    let mut full = Mill {
        rules: mill.rules.clone(),
        place: mill.place.clone(),
        method: mill.method,
    };
    while room(&full, barley as usize) > 0 {
        full.place.buildings[0].stock[grain] += 1;
    }
    full.wants(&[(BARLEY_BAGS, None, 1)]);
    assert_eq!(
        full.grinds(Fraction::integer(1)),
        BTreeMap::from([(barley, 1)])
    );
    mill.wants(&[(BARLEY_BAGS, None, 100)]);
    // Work that ends while the last bushel is still open, at any point, leaves nothing that the store does not take.
    for work in 1..=12 {
        let mut mill = Mill {
            rules: mill.rules.clone(),
            place: mill.place.clone(),
            method: mill.method,
        };
        let made = mill.grinds(Fraction::ratio(work, 4));
        let bags = made.get(&barley).copied().unwrap_or(0);
        assert!(bags <= room(&mill, barley as usize), "{work} {bags}");
        assert!(work < 12 || bags > 5);
    }
}

#[test]
fn flour_is_the_workers_as_far_as_the_grain_was_when_it_was_opened() {
    let grind = |mill: &mut Mill, bags: u128| mill.pass(days(bags * 218, 1000)).1;
    let mut mill = Mill::new(&[("barley", 1), ("stone", 1)]);
    let grain = mill.key("barley");
    mill.wants(&[(BARLEY_BAGS, Some(0), 100)]);
    let part = |units| FoodPart {
        units,
        counts: units,
        carry: 0,
    };
    let foods = &mut mill.place.buildings[0].workers_part.foods;
    foods.insert(grain, part(1));
    // A bushel that is all the workers'.
    assert_eq!(grind(&mut mill, 1), 1_000_000_000);
    mill.payday();
    mill.reload();
    let farm = mill.rules.building_def("farm").unwrap();
    assert!(valid(&mill.rules, farm, &mill.place.buildings[0]));
    mill.wants(&[(BARLEY_BAGS, Some(0), 100)]);
    assert_eq!(grind(&mut mill, 3), 1_000_000_000);
    // The next one is all the owner's.
    let building = &mut mill.place.buildings[0];
    building.stock[grain as usize] = 1;
    building.workers_part.foods.insert(grain, part(0));
    assert_eq!(grind(&mut mill, 2), 500_000_000);
    assert_eq!(grind(&mut mill, 1), 0);
}

#[test]
fn grain_without_a_row_for_the_workers_is_none_of_theirs() {
    let owners = |row: bool| {
        let mut mill = Mill::new(&[("barley", 2), ("stone", 1)]);
        let grain = mill.key("barley");
        mill.wants(&[(BARLEY_BAGS, Some(0), 100)]);
        let foods = &mut mill.place.buildings[0].workers_part.foods;
        foods.clear();
        if row {
            foods.insert(grain, FoodPart::default());
        }
        // Part of the first bushel, and then the rest of it with a part of the second.
        [2, 4].map(|bags| mill.pass(days(bags * 218, 1000)).1)
    };
    assert_eq!(owners(true), [0, 0]);
    assert_eq!(owners(false), [0, 0]);
}

#[test]
fn a_miller_wears_no_iron_and_the_weaver_beside_one_as_much_as_before() {
    // By method, the thousandths of a tool worn in a year, and what the farm wants to buy.
    let year = |methods: &[&str]| {
        let mut mill = Mill::new(&[]);
        let definition = mill.rules.building_def("farm").unwrap().clone();
        let building = &mut mill.place.buildings[0];
        building.levels = u32::try_from(methods.len()).unwrap();
        building.method_levels.fill(0);
        for id in methods {
            let mut all = definition.methods.iter();
            building.method_levels[all.position(|item| item.id == *id).unwrap()] = 1;
        }
        sync_levels(&mill.rules, building);
        let wants = building_wants(&mill.rules, &mill.place, 0).wants;
        let building = &mut mill.place.buildings[0];
        let pools = ck_economy::level_job_pools(&definition, &building.method_levels).unwrap();
        let staffed = pools.iter().map(|pool| pool.places * 1_000_000);
        let staffed = staffed.collect::<Vec<_>>();
        let mut worn = BTreeMap::<String, u64>::new();
        for _ in 0..366 {
            let needs =
                ck_economy::upkeep::schedule_daily(&definition, building, &pools, &staffed, 366);
            for need in needs.unwrap() {
                let method = building.level_records[need.level].method as usize;
                let worn = worn
                    .entry(definition.methods[method].id.clone())
                    .or_default();
                *worn += need.milli;
            }
        }
        (worn, wants)
    };
    let (alone, wants) = year(&["weaving"]);
    assert_eq!(alone, BTreeMap::from([("weaving".into(), 100)]));
    assert_eq!(year(&["weaving", "hand_milling"]), (alone, wants));
}

#[test]
fn a_saved_part_of_a_bag_has_to_fit_the_rules() {
    let mut mill = Mill::new(&[]);
    let definition = mill.rules.building_def("farm").unwrap().clone();
    let (flour, oats) = (mill.key(BARLEY_BAGS), mill.key("oats"));
    let half = split_fraction(&ExactRatio::from_unsigned(1, 2)).unwrap().1;
    let half = half.unwrap();
    for (good, fits) in [(flour, true), (oats, false), (u32::MAX, false)] {
        let parts = BTreeMap::from([(None, half.clone())]);
        set_unfinished(&mut mill.state().to_order, BTreeMap::from([(good, parts)]));
        assert_eq!(
            valid(&mill.rules, &definition, &mill.place.buildings[0]),
            fits
        );
    }
    set_unfinished(
        &mut mill.state().to_order,
        BTreeMap::from([(flour, BTreeMap::new())]),
    );
    assert!(!valid(&mill.rules, &definition, &mill.place.buildings[0]));
}
