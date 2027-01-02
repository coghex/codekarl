//! Whole-day hand-quern tests (moved from `ck-economy` in CK-924).

use ck_economy_consumption::fixtures::{settle_the_rest, spare, want};
use std::collections::BTreeMap;

use ck_economy::internal::testing::{to_order_finished_is_empty, to_order_unfinished_eq};
use ck_economy_production::internal::testing::own_make_room;
use ck_sim::exact_ratio::ExactRatio;

use super::*;

const OAT_BAGS: &str = "oatmeal";
const BARLEY_BAGS: &str = "barley_flour";

/// A farm with one level of querns and nothing else.
struct Mill {
    rules: Rules,
    place: PlaceState,
    method: usize,
}

impl Mill {
    /// A mill and homes with room for all that is made, for the cases that count what is used and made.
    fn new(stock: &[(&str, u64)]) -> Self {
        let mut rules = shipped();
        for good in &mut rules.goods {
            good.stacked_outside = true;
            if [OAT_BAGS, BARLEY_BAGS, "husks"].contains(&good.id.as_str()) {
                good.pop_limit_milli = 1_000_000;
            }
        }
        Self::with(rules, stock)
    }

    /// A mill whose store is limited by its space alone, with two homes.
    fn cramped(stock: &[(&str, u64)]) -> Self {
        let mut rules = shipped();
        for id in [OAT_BAGS, BARLEY_BAGS, "husks", "straw", "oats", "barley"] {
            let good = good(&rules, id);
            rules.goods[good].stacked_outside = false;
            rules.goods[good].pop_limit_milli = 1_000_000;
        }
        // Straw in bundles as large as a bag of barley flour, to leave room for so many bags.
        let straw = good(&rules, "straw");
        rules.goods[straw].volume_ml = 7600;
        Self::of(rules, stock, 2)
    }

    fn with(rules: Rules, stock: &[(&str, u64)]) -> Self {
        Self::of(rules, stock, 1)
    }

    fn of(rules: Rules, stock: &[(&str, u64)], homes: usize) -> Self {
        let farm = rules.building_def("farm").unwrap();
        let mut methods = farm.methods.iter();
        let method = methods.position(|item| item.id == "hand_milling").unwrap();
        let mut place = place(&rules, homes);
        let at = add_building(&rules, &mut place, "farm", 1);
        assert_eq!(at, 0);
        own(&mut place, at, 0, 1);
        let building = &mut place.buildings[at];
        building.employment[0].jobs = BTreeMap::from([("miller".into(), 1)]);
        building.method_levels.fill(0);
        building.method_levels[method] = 1;
        sync_levels(&rules, building);
        building.stock.fill(0);
        for &(id, units) in stock {
            building.stock[good(&rules, id)] = units;
        }
        prepare_test_people(&mut place);
        Self {
            rules,
            place,
            method,
        }
    }

    /// Straw up to the roof, so that the store takes no flour.
    fn fill_store(&mut self) {
        let (straw, barley) = (good(&self.rules, "straw"), self.key(BARLEY_BAGS));
        self.rules.goods[straw].stacked_outside = false;
        let building = &self.place.buildings[0];
        let capacity = store_capacity_ml(&self.rules, building).unwrap();
        let units = capacity / u128::from(self.rules.goods[straw].volume_ml) + 1;
        self.place.buildings[0].stock[straw] = u64::try_from(units).unwrap();
        assert_eq!(self.room(barley), 0);
    }

    /// The units of a flour that the store takes now.
    fn room(&self, good: u32) -> u64 {
        let building = &self.place.buildings[0];
        own_make_room(&self.rules, building, good as usize).unwrap()
    }

    fn key(&self, id: &str) -> u32 {
        u32::try_from(good(&self.rules, id)).unwrap()
    }

    fn state(&mut self) -> &mut RecipeState {
        &mut self.place.buildings[0].recipe_state
    }

    /// Bags by good for one home or for sale, the first first.
    fn wants(&mut self, orders: &[(&str, Option<u32>, u64)]) {
        let orders = self.orders(orders);
        self.state().to_order.orders = orders;
    }

    fn orders(&self, orders: &[(&str, Option<u32>, u64)]) -> Vec<Order> {
        let orders = orders.iter().map(|&(id, recipient, wanted)| Order {
            good: self.key(id),
            recipient,
            wanted,
            made: 0,
        });
        orders.collect()
    }

    /// One pass over this many days of a miller's work. Returns the whole units it finished, by good.
    fn grinds(&mut self, work: fractions::Fraction) -> BTreeMap<u32, u64> {
        self.pass(work).0
    }

    /// As `grinds`, and with the workers' share of the barley flour, in billionths.
    fn pass(&mut self, work: fractions::Fraction) -> (BTreeMap<u32, u64>, u64) {
        let definition = self.rules.building_def("farm").unwrap().clone();
        let prices = self.place.prices_milli.clone();
        let none =
            vec![ck_economy::internal::testing::HoldSplit::default(); self.rules.goods.len()];
        let mut days = vec![fractions::Fraction::integer(0); definition.methods.len()];
        days[self.method] = work;
        let building = &mut self.place.buildings[0];
        let plan = ck_economy_production::internal::testing::plan_morning(
            &self.rules,
            &definition,
            building,
            &prices,
            6,
            &none,
            &days,
        )
        .unwrap();
        let split: Vec<_> = plan
            .reservation
            .stock
            .iter()
            .map(|&old| ck_economy::internal::testing::HoldSplit { old, made: 0 })
            .collect();
        let (_, theirs) = ck_economy_production::internal::testing::morning_plan_consume_shared(
            &plan,
            &self.rules,
            &definition,
            building,
            &split,
            &none,
        )
        .unwrap();
        let barley = good(&self.rules, BARLEY_BAGS);
        let mut bag = vec![0; self.rules.goods.len()];
        bag[barley] = 1000;
        let share = ck_economy_production::internal::testing::workers_part_growth(
            &self.rules,
            &definition,
            &bag,
            &theirs,
        )
        .unwrap();
        let finished = ck_economy::internal::testing::take_to_order_finished(building);
        (finished, share[&u32::try_from(barley).unwrap()])
    }
}

fn staff(place: &mut PlaceState, at: usize, jobs: &[&str]) {
    place.buildings[at].employment[0] = Employment {
        workers: jobs.len().try_into().unwrap(),
        jobs: jobs.iter().map(|job| ((*job).into(), 1)).collect(),
        ..Default::default()
    };
    prepare_test_people(place);
}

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

fn days(numerator: u128, denominator: u128) -> fractions::Fraction {
    fractions::Fraction::ratio(numerator, denominator)
}

#[test]
fn a_whole_day_puts_the_bags_and_sacks_in_the_store_and_a_poor_mill_is_slower() {
    // By the building's condition and its iron tools, the bushels ground.
    let ground = |condition: u32, iron: u64| {
        let mut mill = Mill::new(&[("barley", 40), ("stone", 1)]);
        // The people need no grain of the farm's.
        for id in ["oats", "white_fish", "butter"] {
            mill.place.pops[0].stock[good(&mill.rules, id)] = 100_000;
        }
        mill.place.buildings[0].condition.value = condition;
        mill.place.buildings[0].stock[good(&mill.rules, "iron_tools")] = iron;
        mill.wants(&[(BARLEY_BAGS, Some(0), 100)]);
        let (barley, husks) = (mill.key(BARLEY_BAGS), mill.key("husks"));
        let mut state = world(vec![mill.place.clone()]);
        let date = Date {
            year: 768,
            month: 6,
            day: 2,
            hour: 12,
        };
        let land = LandCounts::default();
        let ledger = run_day_on(&mill.rules, &mut state, date, &land).unwrap();
        let recipes = &state.places[0].buildings[0].recipe_state;
        // The day is over, and with it its orders. Only the bag that is begun is kept.
        assert!(
            to_order_finished_is_empty(&recipes.to_order) && recipes.to_order.orders.is_empty()
        );
        let bags = ledger.produced[barley as usize];
        let begun =
            ck_economy_production::internal::testing::begun(&recipes.to_order, barley, Some(0))
                .unwrap();
        let bushels = (ExactRatio::from(bags) + begun) / ExactRatio::from(5_u64);
        // Each bushel leaves 700 thousandths of a sack.
        let part = recipes.output_milli.get("husks").copied().unwrap_or(0);
        let part = ExactRatio::from(part)
            + ck_economy::internal::testing::fraction_value(recipes.output_fractions.get("husks"))
                .unwrap();
        let sacks = ExactRatio::from(ledger.produced[husks as usize] * 1000) + part;
        assert_eq!(sacks, &bushels * ExactRatio::from(700_u64));
        bushels
    };
    let good_mill = ground(100_000, 0);
    assert!(good_mill > ExactRatio::ZERO);
    // Iron makes the quern no faster.
    assert_eq!(ground(100_000, 10), good_mill);
    assert_eq!(ground(60_000, 0), good_mill);
    assert_eq!(ground(30_000, 0), good_mill / ExactRatio::from(2_u64));
}

fn a_day_with_a_nearly_whole_bag(home_is_full: bool, recipient: Option<u32>) -> (u64, bool) {
    let mut mill = Mill::with(shipped(), &[("barley", 1), ("stone", 1)]);
    let barley = mill.key(BARLEY_BAGS);
    mill.place.buildings[0].stock[barley as usize] = 0;
    // Something was ground before, so that grain and stone are open.
    mill.wants(&[(BARLEY_BAGS, recipient, 1)]);
    let mut roomy = Mill::new(&[("barley", 1), ("stone", 1)]);
    roomy.wants(&[(BARLEY_BAGS, recipient, 1)]);
    assert!(roomy.grinds(days(9 * 218, 10 * 1000)).is_empty());
    mill.place.buildings[0].clone_from(&roomy.place.buildings[0]);
    if home_is_full {
        let people = mill.place.pops[0].workers + mill.place.pops[0].dependents;
        let limit = mill.rules.goods[barley as usize].pop_limit_milli * people / 1000;
        // More than the limit, for some of it spoils before noon.
        mill.place.pops[0].stock[barley as usize] = limit * 2;
    }
    mill.wants(&[(BARLEY_BAGS, recipient, 1)]);
    let before = mill.place.buildings[0].recipe_state.clone();
    let store = mill.place.buildings[0].stock.clone();
    let mut state = world(vec![mill.place.clone()]);
    let date = Date {
        year: 768,
        month: 6,
        day: 2,
        hour: 12,
    };
    let land = LandCounts::default();
    let ledger = run_day_on(&mill.rules, &mut state, date, &land).unwrap();
    let building = &state.places[0].buildings[0];
    let after = &building.recipe_state;
    let untouched = after.monthly_inputs == before.monthly_inputs
        && after.pantry_milli == before.pantry_milli
        && to_order_unfinished_eq(&after.to_order, &before.to_order)
        && after.output_milli == before.output_milli
        && building.stock == store;
    (ledger.produced[barley as usize], untouched)
}

#[test]
fn a_nearly_whole_bag_is_finished_only_where_there_is_room_for_it() {
    // The home that ordered it has room, and then none.
    assert_eq!(a_day_with_a_nearly_whole_bag(false, Some(0)), (1, false));
    assert_eq!(a_day_with_a_nearly_whole_bag(true, Some(0)), (0, true));
    // What is for sale has to fit in the farm's own store.
    assert_eq!(a_day_with_a_nearly_whole_bag(false, None), (0, true));
}

#[test]
fn a_brewer_before_the_mill_does_not_take_the_room_for_a_bag_after_its_grain_is_used() {
    // On a whole day. Both farms are the first home's, which has room for one bag. The brewer's store is full, so his ale goes there too.
    let day = |orders: bool| {
        let mut mill = brewery(&[]);
        let key = mill.key(BARLEY_BAGS);
        let [husks, ale] = ["husks", "ale"].map(|id| good(&mill.rules, id));
        for good in &mut mill.rules.goods {
            good.spoil_ppm = 0;
        }
        for (good, litres) in [(husks, 1), (key as usize, 8)] {
            mill.rules.goods[good].volume_ml = litres * 1000;
        }
        for id in ["barley", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        mill.fill_store();
        let (rules, place) = (&mill.rules, &mut mill.place);
        let at = add_building(rules, place, "farm", 1);
        own(place, at, 0, 1);
        place.buildings[at] = place.buildings[0].clone();
        staff(place, 0, &["peasant_labour"]);
        staff(place, at, &["miller"]);
        settle_the_rest(rules, place, &["ale", "husks", BARLEY_BAGS, OAT_BAGS]);
        let pop = &mut place.pops[0];
        pop.stock[ale] = 0;
        let people = pop.workers + pop.dependents;
        let takes = |stock: &[u64], id: usize| {
            ck_economy::internal::trade::pop_store_accepts(rules, people, stock, id, u64::MAX)
                .unwrap()
        };
        pop.stock[husks] = takes(&pop.stock, husks) - 8;
        assert_eq!(takes(&pop.stock, key as usize), 1);
        if orders {
            place.buildings[at].recipe_state.to_order.orders = vec![Order {
                good: key,
                recipient: Some(0),
                wanted: 1,
                made: 0,
            }];
        }
        let mut state = world(vec![place.clone()]);
        let date = noon(768, 6, 2);
        let land = LandCounts::default();
        let ledger = run_day_on(rules, &mut state, date, &land).unwrap();
        let home = &state.places[0].pops[0].stock;
        assert!(ledger.produced[ale] > 1);
        (ledger.produced[key as usize], home[key as usize], home[ale])
    };
    // His ale would fill the room, and the bag comes before it.
    assert_eq!(day(false), (0, 0, 1));
    assert_eq!(day(true), (1, 1, 0));
}

#[test]
fn two_mills_make_no_more_for_a_home_than_the_market_of_the_day_leaves_room_for() {
    // The bags that mills with orders for so many make on a whole day for the second home, which has room for four in the morning. With
    // `sale` the first home has cheese to sell, and the second buys some of it for oats. The mills are the first home's.
    let day = |wants: &[u64], sale: bool| {
        let mut mill = Mill::cramped(&[]);
        let key = mill.key(BARLEY_BAGS);
        let [oats, husks, cheese] = ["oats", "husks", "cow_cheese"].map(|id| good(&mill.rules, id));
        // Only what is made, bought and paid changes the room.
        for good in &mut mill.rules.goods {
            good.spoil_ppm = 0;
        }
        for (good, litres) in [(oats, 1), (husks, 1), (key as usize, 8)] {
            mill.rules.goods[good].volume_ml = litres * 1000;
        }
        for id in ["barley", "stone"] {
            mill.state().pantry_milli.insert(id.into(), 1000);
        }
        mill.fill_store();
        let (rules, place) = (&mill.rules, &mut mill.place);
        for _ in 1..wants.len() {
            let at = add_building(rules, place, "farm", 1);
            own(place, at, 0, 1);
            place.buildings[at] = place.buildings[0].clone();
        }
        let set = ["oats", "cow_cheese", "husks", BARLEY_BAGS, OAT_BAGS];
        settle_the_rest(rules, place, &set);
        want(rules, place, 0, "oats", 4000);
        let spare_cheese = if sale { 10_000 } else { 0 };
        spare(rules, place, 0, "cow_cheese", spare_cheese);
        spare(rules, place, 1, "oats", 10_000);
        place.prices_milli[cheese] = place.prices_milli[oats];
        let pop = &mut place.pops[1];
        pop.stock[cheese] = 0;
        let people = pop.workers + pop.dependents;
        let takes = |stock: &[u64], id: usize| {
            ck_economy::internal::trade::pop_store_accepts(rules, people, stock, id, u64::MAX)
                .unwrap()
        };
        pop.stock[husks] = takes(&pop.stock, husks) - 4 * 8;
        assert_eq!(takes(&pop.stock, key as usize), 4);
        for (building, &wanted) in place.buildings.iter_mut().zip(wants) {
            building.recipe_state.to_order.orders = vec![Order {
                good: key,
                recipient: Some(1),
                wanted,
                made: 0,
            }];
        }
        let mut state = world(vec![place.clone()]);
        let date = noon(768, 6, 2);
        let land = LandCounts::default();
        let ledger = run_day_on(rules, &mut state, date, &land).unwrap();
        ledger.produced[key as usize]
    };
    for wants in [&[4][..], &[2, 2], &[3, 4]] {
        assert_eq!((day(wants, false), day(wants, true)), (4, 3), "{wants:?}");
    }
}
