//! CK-779: in the real placing a herd's milk and meat count in the months they come, as every other fresh food does.

use super::*;
use crate::{fixtures::good, fixtures::shipped_rules, make_pop};

fn method<'a>(rules: &'a Rules, id: &str) -> &'a Method {
    let farm = rules.buildings.iter().find(|item| item.id == "farm");
    let methods = &farm.unwrap().methods;
    methods.iter().find(|method| method.id == id).unwrap()
}

/// A thousand peasants, who need 876,000,000 kcal a year, once the herds are fixed.
fn thousand(rules: &Rules) -> StartDemand {
    let pops = [make_pop(rules, "peasant", "ulaid", "christianity", 1000).unwrap()];
    let mut demand = StartDemand::with_fuel_climate(rules, &pops, 365, 0, 530_000).unwrap();
    assert_eq!(demand.need[FOOD], 876_000_000);
    demand.count_herds_by_month();
    demand
}

fn food(demand: &StartDemand) -> &Nourishment {
    demand.nourishment.as_ref().unwrap()
}

fn counted(rules: &Rules, demand: &StartDemand) -> Counted {
    food(demand).count(rules, &food(demand).food)
}

/// Cattle whose milk is the people's whole dairy share of the year: 58,400 units of 3,000 kcal.
fn dairy_share(rules: &Rules) -> StartDemand {
    let mut demand = thousand(rules);
    let milk = vec![(good(rules, "cow_milk"), 58_400)];
    demand.provide_herd(rules, method(rules, "milking"), &milk, &Vec::new());
    demand
}

#[test]
fn a_herds_milk_counts_up_to_each_months_dairy_room() {
    let rules = shipped_rules();
    // The season in thousandths of the year, from January on.
    let season = [20, 20, 40, 80, 130, 150, 150, 130, 110, 80, 50, 40];
    assert_eq!(rules.seasons["cow_milk"], season);
    let demand = dairy_share(&rules);
    let nourishment = food(&demand);
    let milk = good(&rules, "cow_milk");
    let (_, room) = nourishment
        .fresh
        .iter()
        .find(|(good, _)| *good == milk)
        .unwrap();
    let mut year = 0;
    for (month, days) in MONTH_DAYS.iter().enumerate() {
        let made = 175_200 * u128::from(season[month]);
        let holds = 480_000 * u128::from(*days);
        let arriving = nourishment.arriving(&rules, &nourishment.food.fresh, *room, month);
        assert_eq!(
            (arriving.kcal, nourishment.rooms[*room][month]),
            (made, holds)
        );
        year += arriving.eaten(holds).kcal;
    }
    // A quarter of the whole 175,200,000 comes from May to September past the rooms.
    assert_eq!(year, 131_256_000);
    assert_eq!(counted(&rules, &demand).kcal, year);
    assert_eq!(demand.provided_goods[milk], 58_400);
}

#[test]
fn the_hungry_drink_a_part_of_the_milk_past_its_room() {
    let rules = shipped_rules();
    let mut demand = dairy_share(&rules);
    demand.nourishment.as_mut().unwrap().food.kcal = 692_040_000;
    let nourishment = food(&demand);
    assert_eq!(counted(&rules, &demand).kcal, 823_296_000);
    let (year, extra) =
        nourishment.eaten_by_the_hungry(&rules, &nourishment.food, demand.need[FOOD]);
    assert_eq!(extra.kcal, 3 * 4_476_230 + 2 * 4_331_835);
    assert_eq!(year, 692_040_000 + 175_200_000 - 21_851_640);
}

#[test]
fn a_raise_lifts_the_herds_food_only_while_the_herds_are_chosen() {
    let rules = shipped_rules();
    let from_herds =
        ["beef", "cow_milk", "mutton", "pork", "sheep_milk"].map(|id| good(&rules, id));
    let oats = good(&rules, "oats");
    for real in [false, true] {
        let pops = [make_pop(&rules, "peasant", "ulaid", "christianity", 10).unwrap()];
        let mut demand = StartDemand::with_fuel_climate(&rules, &pops, 365, 0, 530_000).unwrap();
        demand.order.fill(100);
        demand.target_order.fill(100);
        if real {
            demand.count_herds_by_month();
        }
        let before = demand.clone();
        let targets = demand.raise(&rules);
        assert_eq!(demand.target_order[oats], 200);
        for good in from_herds {
            assert_eq!(demand.target_order[good], if real { 100 } else { 200 });
        }
        for (good, _) in &food(&demand).fresh {
            assert!(from_herds.contains(good) || demand.target_order[*good] == 100);
        }
        assert_eq!(food(&demand).rooms, food(&before).rooms);
        demand.undo(&rules, targets);
        assert_eq!(demand, before);
    }
}

#[test]
fn all_meats_share_one_room() {
    let rules = shipped_rules();
    let [beef, pork, game] = ["beef", "pork", "bird_game"].map(|id| good(&rules, id));
    let butcher = method(&rules, "butchering");
    let mut demand = thousand(&rules);
    let hunt = method(&rules, "beekeeping");
    demand.provide_by_month(&rules, hunt, &vec![(game, 3650)], &Vec::new());
    // Beef alone and pork alone are within the year's 87,600,000 kcal of meat, and both together are past it.
    let meats = vec![(beef, 60_000), (pork, 40_000)];
    for &(good, units) in &meats {
        assert!(units * u128::from(rules.goods[good].kcal) < 87_600_000);
    }
    demand.provide_herd(&rules, butcher, &meats, &Vec::new());
    assert_eq!(counted(&rules, &demand).kcal, 87_600_000);
    let whole = demand.clone();
    // Another level displaces some of the beef, and what it took away comes back by the same months.
    let displaced = vec![(beef, 40_000)];
    demand.provide_herd(&rules, butcher, &Vec::new(), &displaced);
    let less = counted(&rules, &demand);
    assert!(less.kcal < 87_600_000);
    assert!(less.nutrients[2] < counted(&rules, &whole).nutrients[2]);
    assert_eq!(demand.provided_goods[beef], 20_000);
    demand.provide_herd(&rules, butcher, &displaced, &Vec::new());
    assert_eq!(demand, whole);
}
