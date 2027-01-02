//! CK-659: households pay for repairs from their stores.

use super::*;
use crate::budget::{Destination, Want};
use crate::fixtures::set_price;
use crate::market::repair_orders::{Floors, Purse, extra_demand, repair_orders};
use crate::swap_tests::{add_building, capacity, own};
use ck_economy::fixtures::good;
use ck_economy_consumption::fixtures::settle_the_rest;
use ck_economy_consumption::fixtures::{spare, want};

const BEAM: &str = "hewn_timber_hard";

/// The shipped goods with small, even prices, so that whole units can pay for one another fairly.
pub(super) fn plain_rules() -> Rules {
    let mut rules = crate::fixtures::rules();
    for (id, price) in [("oats", 2), ("barley", 2), ("herbs", 1), ("straw", 10)] {
        let item = good(&rules, id);
        rules.goods[item].base_price = price;
    }
    let diet = [("oats".to_owned(), 600), ("barley".to_owned(), 400)];
    for profile in rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from(diet.clone());
    }
    rules
}

/// Gives a household `food` days of oats and no other food, and `fuel` and `clothing` days of a year's use.
pub(super) fn stores(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    food: u128,
    fuel: u128,
    clothing: u64,
) {
    let burn = u128::from(
        crate::food_energy::household_burn(rules, place, pop)
            .unwrap()
            .total,
    );
    let year = fuel::fuel_year_target(rules, place, &place.pops[pop]).unwrap();
    assert!(burn > 0 && year > 0);
    let need = crate::clothing::daily_need(&place.pops[pop].cells).unwrap();
    let household = &mut place.pops[pop];
    for (units, item) in household.stock.iter_mut().zip(&rules.goods) {
        if item.kcal > 0 || item.category_supplied("fuel", 1) > 0 {
            *units = 0;
        }
    }
    let oats = good(rules, "oats");
    household.stock[oats] =
        u64::try_from((burn * food).div_ceil(u128::from(rules.goods[oats].kcal))).unwrap();
    household.stock[good(rules, "hardwood")] =
        u64::try_from((year * fuel / 365).div_ceil(1000)).unwrap();
    household.consumption.hearth_milli = 0;
    household.clothing_state.balance_tenths = need * clothing;
}

/// Peasants with a farm that lacks beams, monks with five beams who want oats, and labourers with nothing to spare.
fn beams_for_sale(rules: &mut Rules, food: u128, fuel: u128, clothing: u64) -> PlaceState {
    let mut place = crate::fixtures::place(rules, 3);
    place.dh_months = vec![2000; 12];
    capacity(rules, &mut place, PEASANT, 1_000_000_000);
    place.buildings[0].units = 100;
    for id in ["oats", "barley", "herbs", "straw"] {
        let price = rules.goods[good(rules, id)].base_price;
        set_price(rules, &mut place, id, price);
    }
    settle_the_rest(rules, &mut place, &[]);
    spare(rules, &mut place, CLERGY, BEAM, 5);
    want(rules, &mut place, CLERGY, "oats", 500);
    stores(rules, &mut place, PEASANT, food, fuel, clothing);
    place
}

pub(super) fn group<'a>(rules: &'a Rules, place: &PlaceState) -> GroupMarket<'a> {
    let day = PlaceDay::new_with(rules, place, &place.prices_milli, Vec::new()).unwrap();
    let places = vec![place.clone()];
    GroupMarket::new(rules, 0, &[0], places, vec![day], vec![vec![false]])
}

/// What the household may pay with now, or nothing if it is short of food, fuel or clothing.
fn purse(rules: &Rules, group: &GroupMarket<'_>, pop: usize) -> Option<Purse> {
    let (place, day) = (&group.places[0], &group.days[0]);
    let floors = Floors::new(rules, place, pop).unwrap();
    Purse::new(rules, place, &day.estate_locks, &day.parts, pop, floors).unwrap()
}

fn lacks(rules: &Rules, group: &GroupMarket<'_>, building: usize, id: &str) -> u64 {
    let (place, day) = (&group.places[0], &group.days[0]);
    repair_orders(rules, place, &day.estate_locks, &day.parts, |_| true)
        .unwrap()
        .iter()
        .filter(|order| (order.building, order.good) == (building, good(rules, id)))
        .map(|order| order.units)
        .sum()
}

#[test]
fn ck659_a_household_pays_for_repairs_only_above_its_needs() {
    let mut rules = plain_rules();
    let (beam, oats) = (good(&rules, BEAM), good(&rules, "oats"));
    // Days of food, fuel and clothing, and whether it buys. A full harvest ahead gives the least food target, none the greatest.
    for harvest in [true, false] {
        for (food, fuel, clothing, buys) in [
            (40, 60, 60, true),
            (15, 60, 60, false),
            (40, 20, 60, false),
            (40, 60, 20, false),
        ] {
            let mut place = beams_for_sale(&mut rules, food, fuel, clothing);
            let burn = crate::food_energy::household_burn(&rules, &place, PEASANT)
                .unwrap()
                .total;
            let year = if harvest { burn * 500 } else { 0 };
            place.pops[PEASANT].consumption.food_history =
                crate::food_energy::FoodHistory::seeded(year);
            let (target, _) = crate::food_total(&rules, &place, PEASANT).unwrap();
            assert_eq!(target, u128::from(burn) * if harvest { 60 } else { 365 });

            let mut market = group(&rules, &place);
            market.run().unwrap();
            assert!(market.trace.is_empty(), "today's budget pays for nothing");
            market.run_repair_step().unwrap();
            let bought = market.places[0].buildings[0].stock[beam];
            assert_eq!(bought > 0, buys, "{food} {fuel} {clothing} {harvest}");
            assert_eq!(purse(&rules, &market, PEASANT).is_some(), buys);
            // Five beams at 20 for oats at 2.
            for fill in &market.trace {
                assert_eq!((fill.quantity, &fill.payment), (5, &vec![(oats, 50)]));
            }
        }
    }

    // The ordinary market brings the food it is short of, and then it buys.
    let herbs = good(&rules, "herbs");
    rules.goods[herbs].base_price = 4;
    let mut place = beams_for_sale(&mut rules, 19, 60, 60);
    set_price(&rules, &mut place, "herbs", 4);
    let need = purse(&rules, &group(&rules, &place), PEASANT);
    assert!(need.is_none());
    spare(&rules, &mut place, PEASANT, "herbs", 900);
    want(&rules, &mut place, THIRD, "herbs", 100);
    spare(&rules, &mut place, THIRD, "oats", 2000);
    let mut market = group(&rules, &place);
    market.run().unwrap();
    assert_eq!(market.places[0].buildings[0].stock[beam], 0);
    assert!(purse(&rules, &market, PEASANT).is_some());
    market.run_repair_step().unwrap();
    assert!(market.places[0].buildings[0].stock[beam] > 0);
    assert!(purse(&rules, &market, PEASANT).is_some());
}

/// One measure of dear oats is worth more than five beams cost and less than the peasants bid for them (CK-720).
#[test]
fn ck720_a_repair_order_pays_up_to_its_own_bid() {
    let mut rules = plain_rules();
    let (beam, oats) = (good(&rules, BEAM), good(&rules, "oats"));
    for (food, buys) in [(40, true), (15, false)] {
        let mut place = beams_for_sale(&mut rules, food, 60, 60);
        set_price(&rules, &mut place, "oats", 120);
        let mut market = group(&rules, &place);
        market.run().unwrap();
        assert!(market.trace.is_empty(), "today's budget pays for nothing");
        market.run_repair_step().unwrap();
        assert_eq!(market.places[0].buildings[0].stock[beam] > 0, buys);
        if let Some(fill) = market.trace.first() {
            assert_eq!((fill.quantity, &fill.payment), (5, &vec![(oats, 1)]));
            let cost = fill.price_milli * 5;
            assert!((fill.value_milli - cost) * 10 > fill.value_milli);
        }
    }
}

/// Monks whose monastery lacks straw for repairs and barley for brewing, and labourers who sell both for oats.
/// The peasants are short of food, so they do not bid for straw.
fn straw_and_barley(rules: &mut Rules) -> PlaceState {
    let mut place = beams_for_sale(rules, 15, 60, 60);
    let straw = good(rules, "straw");
    place.pops[CLERGY].stock[good(rules, BEAM)] = 0;
    let monastery = add_building(rules, &mut place, "monastery", 20);
    own(&mut place, monastery, CLERGY, 1);
    let brewing = rules
        .buildings
        .iter()
        .find(|item| item.id == "monastery")
        .and_then(|item| {
            item.methods
                .iter()
                .position(|method| method.id == "brewing")
        })
        .unwrap();
    let building = &mut place.buildings[monastery];
    let brewing_level = crate::tests::level(0, u32::try_from(brewing).unwrap(), None, 13);
    building.level_records = vec![brewing_level].into();
    building.method_levels[brewing] = 1;
    // The monks hold a year of everything. Herbs nobody wants give them a budget that they cannot use.
    spare(rules, &mut place, CLERGY, "oats", 0);
    spare(rules, &mut place, CLERGY, "herbs", 2000);
    place.pops[THIRD].stock[straw] = 5000;
    spare(rules, &mut place, THIRD, "barley", 5000);
    want(rules, &mut place, THIRD, "oats", 500);
    place
}

#[test]
fn ck659_the_step_buys_only_the_orders_it_is_for() {
    let mut rules = plain_rules();
    let (straw, barley) = (good(&rules, "straw"), good(&rules, "barley"));
    let place = straw_and_barley(&mut rules);
    let monastery = place.buildings.len() - 1;
    let funded = |market: &GroupMarket<'_>| {
        let rows = market.days[0].book.funded.as_ref().unwrap();
        let wanted = Destination::BuildingInput {
            building: monastery,
            good: barley,
        };
        rows[CLERGY]
            .iter()
            .filter(|row| row.destination == wanted)
            .copied()
            .collect::<Vec<Want>>()
    };

    let mut market = group(&rules, &place);
    market.run().unwrap();
    let order = lacks(&rules, &market, monastery, "straw");
    let before = (market.places[0].clone(), funded(&market));
    assert!(order > 0 && before.1[0].funded > 0);
    assert_eq!(lacks(&rules, &market, monastery, "barley"), 0);
    let on_sale = |id: usize| {
        let sales = market.sales.iter().filter(|sale| sale.good == id);
        sales.map(|sale| sale.amount).sum::<u128>()
    };
    assert!(on_sale(straw) > u128::from(order) && on_sale(barley) > 0);
    market.run_repair_step().unwrap();
    let after = &market.places[0];
    assert_eq!(
        after.buildings[monastery].stock[straw],
        before.0.buildings[monastery].stock[straw] + order
    );
    assert_eq!(
        after.buildings[monastery].stock[barley],
        before.0.buildings[monastery].stock[barley]
    );
    assert_eq!(
        after.pops[CLERGY].stock[straw],
        before.0.pops[CLERGY].stock[straw]
    );
    assert_eq!(funded(&market), before.1);

    // With a full store there is no order, no trade, and nothing goes anywhere else.
    let mut full = place;
    rules.goods[straw].stacked_outside = false;
    let honey = good(&rules, "honey");
    let capacity = crate::store_capacity_ml(&rules, &full.buildings[monastery]).unwrap();
    let units = capacity / u128::from(rules.goods[honey].volume_ml) + 1;
    full.buildings[monastery].stock[honey] = u64::try_from(units).unwrap();
    let mut market = group(&rules, &full);
    market.run().unwrap();
    let before = market.places[0].clone();
    let trades = market.trace.len();
    market.run_repair_step().unwrap();
    assert_eq!(market.trace.len(), trades);
    for (now, then) in market.places[0].pops.iter().zip(&before.pops) {
        assert_eq!(now.stock, then.stock);
    }
}

#[test]
fn ck659_one_purse_pays_for_the_ordinary_market_and_two_beams() {
    let mut rules = plain_rules();
    let mut place = beams_for_sale(&mut rules, 40, 60, 60);
    let (beam, oats, herbs) = (
        good(&rules, BEAM),
        good(&rules, "oats"),
        good(&rules, "herbs"),
    );
    // The monks give a beam for oats. The labourers sell barley for herbs, and then a beam for herbs that only the farm still has.
    spare(&rules, &mut place, CLERGY, BEAM, 1);
    spare(&rules, &mut place, THIRD, BEAM, 1);
    spare(&rules, &mut place, THIRD, "barley", 2000);
    want(&rules, &mut place, THIRD, "herbs", 150);
    spare(&rules, &mut place, PEASANT, "herbs", 20);
    place.buildings[0].stock[herbs] = 60;

    let mut market = group(&rules, &place);
    assert_eq!(market.days[0].parts.spare[0][PEASANT][herbs], 60);
    market.run().unwrap();
    let ordinary = market.trace.len();
    assert!(ordinary > 0);
    assert!(market.places[0].pops[PEASANT].stock[good(&rules, "barley")] > 0);
    assert_eq!(market.places[0].buildings[0].stock[beam], 0);
    market.run_repair_step().unwrap();

    let step = &market.trace[ordinary..];
    let mixes = step
        .iter()
        .map(|fill| {
            let goods = fill.payment.iter().map(|&(good, _)| good);
            (fill.good, fill.quantity, goods.collect::<Vec<_>>())
        })
        .collect::<Vec<_>>();
    assert_eq!(mixes.len(), 2);
    assert!(mixes.contains(&(beam, 1, vec![oats])) && mixes.contains(&(beam, 1, vec![herbs])));

    let total = |place: &PlaceState, good: usize| {
        i128::from(place.pops[PEASANT].stock[good]) + i128::from(place.buildings[0].stock[good])
    };
    let mut expected = (0..rules.goods.len())
        .map(|good| total(&place, good))
        .collect::<Vec<_>>();
    for fill in &market.trace {
        let sides = [(fill.buyer, 1), (fill.seller, -1)];
        for (_, sign) in sides
            .into_iter()
            .filter(|side| side.0 == ParticipantKind::Pop(PEASANT))
        {
            expected[fill.good] += sign * i128::from(fill.quantity);
            for &(good, units) in &fill.payment {
                expected[good] -= sign * i128::from(units);
            }
        }
    }
    let after = &market.places[0];
    let found = (0..rules.goods.len())
        .map(|good| total(after, good))
        .collect::<Vec<_>>();
    assert_eq!(found, expected);
    assert_eq!(
        market.days[0].parts.spare[0][PEASANT][herbs],
        u128::from(after.buildings[0].stock[herbs])
    );
}

#[test]
fn ck659_prices_count_each_missing_good_once() {
    let mut rules = plain_rules();
    let (beam, straw) = (good(&rules, BEAM), good(&rules, "straw"));
    let locks = PlaceEstateLocks::default();
    let funds = |building: usize, good: usize, funded: u128| {
        vec![Want {
            tier: 2,
            units: funded,
            value: 0,
            funded,
            funded_value: 0,
            destination: Destination::BuildingInput { building, good },
        }]
    };
    let extra = |rules: &Rules, place: &PlaceState, funded: &[Vec<Want>], budgets: &[u128]| {
        let day = PlaceDay::new_with(rules, place, &place.prices_milli, Vec::new()).unwrap();
        extra_demand(rules, place, &locks, &day.parts, funded, budgets).unwrap()
    };
    let lacking = |rules: &Rules, place: &mut PlaceState, building: usize, id: &str, units| {
        place.buildings[building].stock[good(rules, id)] = 0;
        let all = lacks(rules, &group(rules, place), building, id);
        place.buildings[building].stock[good(rules, id)] = all - units;
        assert_eq!(lacks(rules, &group(rules, place), building, id), units);
    };

    // A farm of the peasants and the labourers lacks ten beams. The peasants' list is worth most, and the labourers' budget pays.
    let mut place = beams_for_sale(&mut rules, 40, 60, 60);
    own(&mut place, 0, THIRD, 1);
    stores(&rules, &mut place, THIRD, 30, 60, 60);
    lacking(&rules, &mut place, 0, BEAM, 10);
    let nobody = [0; 3];
    for (paid, left) in [(10, 0), (4, 6), (0, 10)] {
        let funded = [vec![], vec![], funds(0, beam, paid)];
        assert_eq!(extra(&rules, &place, &funded, &nobody)[beam], left);
    }

    // Straw is for repairs and for work. What a budget pays for counts towards the repairs first.
    let mut both = place.clone();
    let shop = add_building(&rules, &mut both, "monastery", 20);
    own(&mut both, shop, CLERGY, 1);
    lacking(&rules, &mut both, shop, "straw", 10);
    let of = |paid| {
        let funded = [vec![], funds(shop, straw, paid), vec![]];
        extra(&rules, &both, &funded, &nobody)[straw]
    };
    assert_eq!(of(0) - of(12), 10);

    // Two farms of one payer share what its list is worth above its budget. A budget pays for all they lack but the beams.
    let second = add_building(&rules, &mut place, "farm", 100);
    own(&mut place, second, PEASANT, 1);
    lacking(&rules, &mut place, second, BEAM, 10);
    let market = group(&rules, &place);
    let orders = repair_orders(&rules, &place, &locks, &market.days[0].parts, |_| true).unwrap();
    let paid = orders
        .iter()
        .filter(|order| order.good != beam)
        .flat_map(|order| funds(order.building, order.good, order.units.into()))
        .collect();
    let funded = [vec![], vec![], paid];
    let worth = orders[0].worth;
    assert!(orders.iter().all(|order| order.payer == PEASANT));
    let price = u128::from(rules.goods[beam].base_price) * 1000;
    // Twenty beams are lacking. Each farm gets the same share, rounded down.
    for (afford, extra_beams) in [(0, 0), (5, 4), (10, 10), (20, 20), (30, 20)] {
        let budgets = [worth - afford * price, 0, 0];
        assert_eq!(extra(&rules, &place, &funded, &budgets)[beam], extra_beams);
    }
}

#[test]
fn ck659_repair_goods_and_their_payment_share_one_buildings_room() {
    let mut rules = plain_rules();
    let (beam, oats, honey) = (
        good(&rules, BEAM),
        good(&rules, "oats"),
        good(&rules, "honey"),
    );
    for (item, volume) in [(beam, 1000), (oats, 100), (honey, 1)] {
        rules.goods[item].stacked_outside = false;
        rules.goods[item].volume_ml = volume;
    }
    // The honey only fills stores.
    rules.goods[honey].kcal = 0;
    // The labourers have a part of the peasants' farm. They sell it beams and want its seed in return: a beam for seven oats.
    // They are too short of food to pay for repairs themselves.
    let mut place = beams_for_sale(&mut rules, 40, 60, 60);
    own(&mut place, 0, THIRD, 1);
    spare(&rules, &mut place, CLERGY, BEAM, 0);
    want(&rules, &mut place, CLERGY, "oats", 0);
    spare(&rules, &mut place, THIRD, BEAM, 5);
    stores(&rules, &mut place, THIRD, 15, 60, 60);
    // Its indoor room comes with its levels of work.
    place.buildings[0].level_records = vec![crate::tests::level(0, 0, None, 13)].into();
    place.buildings[0].method_levels[0] = 1;
    // Five beams fill the farm, so the oats go home. With no room at home either, two beams and their oats fit the farm.
    // Then there is room for all of it.
    for (room, home_full, beams, seed) in [
        (5000, false, 5, 0),
        (5000, true, 2, 14),
        (10_000, true, 5, 35),
    ] {
        let mut place = place.clone();
        let farm = &mut place.buildings[0];
        let capacity = receipt_capacity_ml(&rules, farm).unwrap();
        let used = volume_used(&rules, &farm.stock, None).unwrap();
        farm.stock[honey] = u64::try_from(capacity - used - room).unwrap();
        if home_full {
            let people = Exchange::people(&place, THIRD).unwrap();
            let (_, capacity) = pop_store_limits(&rules, people, oats).unwrap();
            // The beams that leave the home make no room.
            place.pops[THIRD].stock[honey] = u64::try_from(capacity).unwrap() + 5000;
        }
        let mut market = group(&rules, &place);
        let rows = &mut market.days[0].book.funded.as_mut().unwrap()[THIRD];
        rows.retain(|row| matches!(row.destination, Destination::Household(item) if item == oats));
        assert!(rows[0].funded >= 35);
        rows[0].destination = Destination::BuildingInput {
            building: 0,
            good: oats,
        };
        market.run().unwrap();
        assert!(market.trace.is_empty());
        market.run_repair_step().unwrap();
        let after = &market.places[0];
        let farm = |item: usize| after.buildings[0].stock[item] - place.buildings[0].stock[item];
        assert_eq!((farm(beam), farm(oats)), (beams, seed));
        let [sold, home] = [(&place, after, beam), (after, &place, oats)]
            .map(|(more, less, item)| more.pops[THIRD].stock[item] - less.pops[THIRD].stock[item]);
        assert_eq!((sold, home), (beams, beams * 7 - seed));
        assert_eq!(
            after.pops[PEASANT].stock[oats] + beams * 7,
            place.pops[PEASANT].stock[oats]
        );
    }
}

#[test]
fn ck659_a_store_orders_repairs_only_as_far_as_its_keepers_can_take_them() {
    let mut rules = plain_rules();
    let beam = good(&rules, BEAM);
    rules.goods[beam].stacked_outside = false;
    let mut place = beams_for_sale(&mut rules, 40, 60, 60);
    let barn = add_building(&rules, &mut place, "barn", 20);
    place.buildings[barn].opening_owner = Some(u32::try_from(PEASANT).unwrap());
    let locks = PlaceEstateLocks::default();
    for keepers in [0, 20] {
        for job in [
            &mut place.buildings[barn].employment[THIRD],
            &mut place.pops[THIRD].employment[barn],
        ] {
            job.workers = keepers;
            job.jobs.insert("keepers".to_owned(), keepers);
        }
        let market = group(&rules, &place);
        let order = lacks(&rules, &market, barn, BEAM);
        assert_eq!(order > 0, keepers > 0);
        // The farm's beams are the rest of what prices count.
        let farm = lacks(&rules, &market, 0, BEAM);
        let extra = extra_demand(&rules, &place, &locks, &market.days[0].parts, &[], &[0; 3]);
        assert_eq!(extra.unwrap()[beam], u128::from(farm + order));
    }
}
