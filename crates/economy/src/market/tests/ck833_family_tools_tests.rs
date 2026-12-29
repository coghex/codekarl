//! CK-833: after the day's shopping, a family buys a month's tools for a building of its own that has none left.

use super::ck659_repair_tests::{group, plain_rules, stores};
use super::ck801_service_light_tests::church;
use super::*;
use crate::fixtures::{set_price, settle_the_rest};
use crate::market::repair_orders::{Floors, Purse, RepairOrder, extra_demand, tool_orders};
use crate::swap_tests::{add_building, capacity, own};
use ck_sim::{Date, GameTime};

const TOOL: &str = "iron_tools";
const WOOD: &str = "hardwood";

/// The rules where a level of the farm wears out fifteen tools a year and a tool is worth ten of oats or two loads of wood.
fn tool_rules() -> Rules {
    let mut rules = plain_rules();
    for (id, price) in [(TOOL, 20), (WOOD, 10)] {
        let item = good(&rules, id);
        rules.goods[item].base_price = price;
    }
    fifteen_a_year(&mut rules, "farm");
    rules
}

/// A level of this kind has a hundred and fifty places at its first method, and nothing else there wears out tools.
fn fifteen_a_year(rules: &mut Rules, kind: &str) {
    let kind = rules.buildings.iter_mut().find(|item| item.id == kind);
    let method = &mut kind.unwrap().methods[0];
    method.gear_annual_milli.clear();
    for job in &mut method.jobs {
        job.places = 0;
    }
    method.jobs[0].places = 150;
}

/// Peasants with a farm of one level that has no tool, and with this many days of food. Monks sell five tools and want oats and wood.
fn farm(rules: &mut Rules, food: u128) -> PlaceState {
    let mut place = crate::fixtures::place(rules, 3);
    place.dh_months = vec![2000; 12];
    on(&mut place, 10, 9);
    capacity(rules, &mut place, PEASANT, 1_000_000_000);
    work(&mut place, 0);
    for id in ["oats", "barley", "herbs", "straw", TOOL, WOOD] {
        let price = rules.goods[good(rules, id)].base_price;
        set_price(rules, &mut place, id, price);
    }
    settle_the_rest(rules, &mut place, &[]);
    spare(rules, &mut place, CLERGY, TOOL, 5);
    want(rules, &mut place, CLERGY, "oats", 500);
    place.pops[CLERGY].stock[good(rules, WOOD)] = 0;
    stores(rules, &mut place, PEASANT, food, 60, 60);
    place
}

fn on(place: &mut PlaceState, month: u8, day: u8) {
    let date = Date {
        year: 768,
        month,
        day,
        hour: 12,
    };
    place.now = GameTime::from_date(date).unwrap();
}

fn work(place: &mut PlaceState, building: usize) {
    let farm = &mut place.buildings[building];
    farm.level_records = vec![crate::tests::level(0, 0, Some("pasture"), 13)].into();
    farm.method_levels[0] = 1;
}

/// The market after its noon and the last step.
fn noon<'a>(rules: &'a Rules, place: &PlaceState) -> GroupMarket<'a> {
    let mut market = group(rules, place);
    market.run().unwrap();
    assert!(market.trace.is_empty(), "today's budget pays for nothing");
    market.run_repair_step().unwrap();
    market
}

fn orders(rules: &Rules, place: &PlaceState) -> Vec<RepairOrder> {
    let market = group(rules, place);
    let day = &market.days[0];
    tool_orders(rules, place, &day.estate_locks, &day.parts, |_| true).unwrap()
}

fn asked(rules: &Rules, place: &PlaceState) -> u64 {
    orders(rules, place).iter().map(|order| order.units).sum()
}

#[test]
fn ck833_a_farm_without_a_tool_gets_a_month_of_them() {
    let mut rules = tool_rules();
    let (tool, oats) = (good(&rules, TOOL), good(&rules, "oats"));
    let place = farm(&mut rules, 360);
    // Fifteen a year are 450/366 in thirty days.
    let market = noon(&rules, &place);
    assert_eq!(market.places[0].buildings[0].stock[tool], 2);
    // The monks have no wood at all, so a load is worth two to them.
    let wood = good(&rules, WOOD);
    let gave = [oats, wood]
        .map(|good| place.pops[PEASANT].stock[good] - market.places[0].pops[PEASANT].stock[good]);
    assert_eq!(gave, [0, 2]);
    assert!(market.trace.iter().all(|fill| fill.good == tool));

    // A quarter of one that is open counts, and with a whole one it needs none.
    let mut opened = place.clone();
    let state = &mut opened.buildings[0].recipe_state;
    state.pantry_milli.insert(TOOL.to_owned(), 250);
    assert_eq!((asked(&rules, &place), asked(&rules, &opened)), (2, 1));
    let mut held = place.clone();
    held.buildings[0].stock[tool] = 1;
    assert_eq!(asked(&rules, &held), 0);
    // With room for one and a half it asks for one.
    let mut tight = rules.clone();
    let room = receipt_capacity_ml(&rules, &place.buildings[0]).unwrap();
    let used = volume_used(&rules, &place.buildings[0].stock, None).unwrap();
    tight.goods[tool].stacked_outside = false;
    tight.goods[tool].volume_ml = u64::try_from((room - used) * 2 / 3).unwrap();
    assert_eq!(asked(&tight, &place), 1);
    // A building where nobody works wants tools for its walls and gets none here.
    let mut idle = place.clone();
    idle.buildings[0].level_records = Vec::new().into();
    idle.buildings[0].method_levels[0] = 0;
    let prices = &idle.prices_milli;
    let plan = crate::budget::building_plan_readonly(&rules, &idle, &idle, 0, prices).unwrap();
    assert!(plan.unwrap().wants[tool] > 0);
    assert_eq!(asked(&rules, &idle), 0);

    // The morning's orders do not know of any of it.
    let day = PlaceDay::new_with(&rules, &place, &place.prices_milli, Vec::new()).unwrap();
    let locks = PlaceEstateLocks::default();
    let none = vec![Vec::new(); 3];
    let extra = extra_demand(&rules, &place, &locks, &day.parts, &none, &[0; 3]).unwrap();
    assert_eq!(extra[tool], 0);
}

#[test]
fn ck833_two_sellers_fill_one_order_and_the_ordinary_rows() {
    let mut rules = tool_rules();
    let tool = good(&rules, TOOL);
    let mut place = farm(&mut rules, 360);
    spare(&rules, &mut place, CLERGY, TOOL, 1);
    spare(&rules, &mut place, THIRD, TOOL, 1);
    want(&rules, &mut place, THIRD, "oats", 500);
    let mut market = group(&rules, &place);
    market.run().unwrap();
    let wanted = Destination::BuildingInput {
        building: 0,
        good: tool,
    };
    // Two of the year's tools that a budget had set money aside for are bought here.
    let row = Want {
        tier: 2,
        units: 15,
        value: 0,
        funded: 15,
        funded_value: 0,
        destination: wanted,
    };
    market.days[0].book.funded.as_mut().unwrap()[PEASANT].push(row);
    market.run_repair_step().unwrap();
    let after = &market.places[0];
    assert_eq!(after.buildings[0].stock[tool], 2);
    for seller in [CLERGY, THIRD] {
        assert_eq!(
            after.pops[seller].stock[tool] + 1,
            place.pops[seller].stock[tool]
        );
    }
    let rows = market.days[0].book.funded.as_ref().unwrap()[PEASANT].iter();
    let left = rows
        .filter(|row| row.destination == wanted)
        .map(|row| row.funded)
        .sum::<u128>();
    assert_eq!(left, 13);
}

#[test]
fn ck833_the_food_is_kept_until_the_harvest() {
    let rules = crate::fixtures::shipped();
    let days = |year, month, day| {
        let date = Date {
            year,
            month,
            day,
            hour: 12,
        };
        crate::food_energy::days_to_harvest(&rules, date).unwrap()
    };
    assert_eq!(days(768, 10, 9), 357);
    assert_eq!((days(768, 10, 1), days(769, 1, 1)), (365, 273));
    // Never under half a year, and the harvest month itself is one of the twelve.
    assert_eq!((days(768, 9, 1), days(768, 9, 30)), (183, 183));
    assert_eq!((days(768, 4, 1), days(768, 3, 31)), (183, 184));
    // Without a harvest it is the whole year, with its leap day.
    let mut rules = rules.clone();
    rules.seasons.remove("grain");
    let whole = |year, month| {
        let date = Date {
            year,
            month,
            day: 9,
            hour: 12,
        };
        crate::food_energy::days_to_harvest(&rules, date).unwrap()
    };
    assert_eq!((whole(767, 3), whole(768, 3)), (366, 365));
    // The year after the last one has a leap day.
    assert_eq!(whole(ck_sim::LAST_YEAR, 12), 366);
}

/// Gives the household exactly this much food, in whole oats and the opened rest.
fn feed(rules: &Rules, place: &mut PlaceState, pop: usize, kcal: u128) {
    let oats = good(rules, "oats");
    let each = u128::from(rules.goods[oats].kcal);
    let household = &mut place.pops[pop];
    household.stock[oats] = u64::try_from(kcal / each).unwrap();
    household.consumption.pantry_kcal[oats] = u64::try_from(kcal % each).unwrap();
}

/// What the household may pay for a tool with, and what it keeps.
fn purse(rules: &Rules, place: &PlaceState, pop: usize) -> Option<Purse> {
    let date = place.now.date().unwrap();
    let days = crate::food_energy::days_to_harvest(rules, date).unwrap();
    let floors = Floors::for_tool(rules, place, pop, (good(rules, TOOL), days)).unwrap();
    let market = group(rules, place);
    let day = &market.days[0];
    Purse::new(rules, place, &day.estate_locks, &day.parts, pop, floors).unwrap()
}

#[test]
fn ck833_short_of_food_it_pays_with_other_goods_alone() {
    let mut rules = tool_rules();
    let [tool, oats, wood] = [TOOL, "oats", WOOD].map(|id| good(&rules, id));
    for (month, day, days) in [(10, 9, 357), (9, 9, 183)] {
        let mut place = farm(&mut rules, 0);
        on(&mut place, month, day);
        // Its farm has oats to spare too.
        place.buildings[0].stock[oats] = 60_000;
        let burn = crate::food_energy::household_burn(&rules, &place, PEASANT);
        let floor = u128::from(burn.unwrap().total) * days;
        let each = u128::from(rules.goods[oats].kcal);
        let foods = |place: &PlaceState| {
            let purse = purse(&rules, place, PEASANT).unwrap();
            assert!(purse.all[wood] > 0 && purse.all[tool] == 0);
            [purse.own[oats], purse.all[oats]]
        };
        feed(&rules, &mut place, PEASANT, floor - 1);
        assert_eq!(foods(&place), [0, 0]);
        feed(&rules, &mut place, PEASANT, floor + each);
        let [own, all] = foods(&place);
        assert!(own == 1 && all > 1, "{own} {all}");
        // The repairs still keep twenty days.
        let twenty = Floors::new(&rules, &place, PEASANT).unwrap().food_kcal;
        assert_eq!(twenty * days, floor * 20);
    }
}

#[test]
fn ck833_a_hungry_family_buys_with_wood_but_never_with_its_heat_or_clothing() {
    let mut rules = tool_rules();
    let [tool, oats, wood] = [TOOL, "oats", WOOD].map(|id| good(&rules, id));
    for (fuel, clothing, tools) in [(60, 60, 2), (20, 60, 0), (60, 20, 0)] {
        let mut place = farm(&mut rules, 0);
        stores(&rules, &mut place, PEASANT, 10, fuel, clothing);
        let market = noon(&rules, &place);
        let after = &market.places[0];
        let gave = |good: usize| place.pops[PEASANT].stock[good] - after.pops[PEASANT].stock[good];
        assert_eq!(after.buildings[0].stock[tool], tools, "{fuel} {clothing}");
        assert_eq!((gave(oats), gave(wood)), (0, tools));
        assert_eq!(purse(&rules, after, PEASANT).is_some(), tools > 0);
    }
    // The seller wants none of what the family may give, so the tools stay where they are.
    let mut place = farm(&mut rules, 10);
    settle_the_rest(&rules, &mut place, &[]);
    spare(&rules, &mut place, CLERGY, TOOL, 5);
    want(&rules, &mut place, CLERGY, "oats", 500);
    stores(&rules, &mut place, PEASANT, 10, 60, 60);
    assert_eq!(asked(&rules, &place), 2);
    let market = noon(&rules, &place);
    assert!(market.trace.is_empty());
}

#[test]
fn ck833_the_owner_with_goods_to_give_pays_and_one_basket_is_spent_once() {
    let mut rules = tool_rules();
    let [tool, wood] = [TOOL, WOOD].map(|id| good(&rules, id));
    let mut place = farm(&mut rules, 0);
    // The labourers have a part of the farm, and far more food than the peasants, but too little for the winter and nothing else.
    own(&mut place, 0, THIRD, 1);
    stores(&rules, &mut place, PEASANT, 10, 60, 60);
    stores(&rules, &mut place, THIRD, 300, 30, 60);
    spare(&rules, &mut place, THIRD, TOOL, 50);
    let order = orders(&rules, &place);
    assert_eq!(order.len(), 1);
    assert_eq!(order[0].payer, PEASANT);

    // A second farm of the peasants, and wood for three tools of the four.
    let mut place = farm(&mut rules, 10);
    let second = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, second, PEASANT, 1);
    work(&mut place, second);
    let free = purse(&rules, &place, PEASANT).unwrap().all[wood];
    place.pops[PEASANT].stock[wood] -= u64::try_from(free - 3).unwrap();
    assert_eq!(purse(&rules, &place, PEASANT).unwrap().all[wood], 3);
    assert_eq!(asked(&rules, &place), 4);
    let market = noon(&rules, &place);
    let after = &market.places[0];
    let got = [0, second].map(|building| after.buildings[building].stock[tool]);
    assert_eq!(got, [2, 1]);
    let gave = place.pops[PEASANT].stock[wood] - after.pops[PEASANT].stock[wood];
    let received = after.pops[CLERGY].stock[wood] - place.pops[CLERGY].stock[wood];
    assert_eq!((gave, received), (3, 3));
}

#[test]
fn ck833_repairs_come_first_and_light_last() {
    // The labourers sell tallow, and straw or tools in some cases. The monks have a little over their year of oats.
    let bought = |straw: bool, tools: u64, poor: bool| {
        let (mut rules, mut place, monastery) = church(30, 0);
        let [tool, thatch, barley, wood, tallow] =
            [TOOL, "straw", "barley", WOOD, "tallow"].map(|id| good(&rules, id));
        rules.goods[tool].base_price = 20;
        set_price(&rules, &mut place, TOOL, 20);
        fifteen_a_year(&mut rules, "monastery");
        place.buildings[monastery].stock[thatch] = if straw { 0 } else { 1000 };
        place.pops[THIRD].stock[thatch] = if straw { 5000 } else { 0 };
        place.pops[THIRD].stock[tool] = tools;
        if poor {
            // Too little food for the winter, and 41 loads of wood that they need not keep.
            let free = purse(&rules, &place, CLERGY).unwrap().all[wood];
            place.pops[CLERGY].stock[wood] -= u64::try_from(free - 41).unwrap();
        } else {
            // Barley that nobody wants keeps them beyond the harvest, so that they may pay with any oats.
            place.pops[CLERGY].stock[barley] += 100_000;
        }
        let mut market = group(&rules, &place);
        // Their shopping has nothing to buy today.
        market.days[0].book.funded.as_mut().unwrap()[CLERGY].clear();
        market.run().unwrap();
        assert!(market.trace.is_empty());
        market.run_repair_step().unwrap();
        let mut turns = market
            .trace
            .iter()
            .map(|fill| fill.good)
            .collect::<Vec<_>>();
        turns.dedup();
        assert!(
            turns
                .is_sorted_by_key(|&good| [thatch, tool, tallow].iter().position(|&id| id == good))
        );
        let after = &market.places[0].buildings[monastery].stock;
        [thatch, tool, tallow].map(|good| after[good])
    };
    // Two of tools cost ten of oats and leave enough for one of the two of tallow.
    assert_eq!(bought(false, 0, false), [1000, 0, 2]);
    assert_eq!(bought(false, 5, false), [1000, 2, 1]);
    // The straw for the roof costs 41 loads of wood. The poor monks have none for a tool after that.
    assert_eq!(bought(true, 5, false)[..2], [82, 2]);
    assert_eq!(bought(true, 5, true)[..2], [82, 0]);
}

#[test]
fn ck833_the_spare_food_may_lie_in_a_second_storehouse() {
    let mut rules = tool_rules();
    let [tool, oats, wood] = [TOOL, "oats", WOOD].map(|id| good(&rules, id));
    let mut place = farm(&mut rules, 0);
    // The monks want oats alone, and so much that five are worth a tool to them.
    settle_the_rest(&rules, &mut place, &["oats", TOOL]);
    let floor = u128::from(
        crate::food_energy::household_burn(&rules, &place, PEASANT)
            .unwrap()
            .total,
    ) * 357;
    stores(&rules, &mut place, PEASANT, 0, 60, 60);
    for (spare, tools) in [(0, 0), (5, 1), (10, 2)] {
        let mut place = place.clone();
        let kcal = u128::from(rules.goods[oats].kcal);
        feed(&rules, &mut place, PEASANT, floor + spare * kcal);
        crate::swap_tests::storehouse(&rules, &mut place);
        let second = crate::swap_tests::storehouse(&rules, &mut place);
        let held = std::mem::take(&mut place.pops[PEASANT].stock[oats]);
        crate::swap_tests::account(&mut place, second, PEASANT, oats, held);
        // Half of the way to spoiling.
        let (owner, key) = (
            u32::try_from(PEASANT).unwrap(),
            u32::try_from(oats).unwrap(),
        );
        let ages = &mut place.buildings[second].recipe_state.account_spoilage;
        let age = ages.entry(owner).or_default();
        age.set(key, u128::from(held) * 500_000);
        let market = noon(&rules, &place);
        let after = &market.places[0];
        assert_eq!(after.buildings[0].stock[tool], tools, "{spare}");
        let account = |place: &PlaceState| {
            let accounts = place.buildings[second].storehouse_accounts.as_ref();
            accounts.unwrap().pops[PEASANT][oats]
        };
        assert_eq!(account(&place) - account(after), tools * 5);
        let ages = &after.buildings[second].recipe_state.account_spoilage;
        assert_eq!(ages[&owner].get(key), u128::from(account(after)) * 500_000);
        let sold = place.pops[CLERGY].stock[tool] - after.pops[CLERGY].stock[tool];
        assert_eq!(sold, tools);
        assert_eq!(
            place.pops[PEASANT].stock[wood],
            after.pops[PEASANT].stock[wood]
        );
    }
}
