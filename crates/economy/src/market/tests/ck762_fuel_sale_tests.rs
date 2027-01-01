//! CK-762: a home that holds more fuel than its place's bar sells what is above it to homes that hold less than the bar.

use super::*;
use crate::TradeOrders as _;
use crate::budget::Destination;
use crate::fixtures::{place, rules, settle_the_rest};
use crate::market::opening_and_dispatch::connected_groups;
use crate::swap_tests::{add_building, cattle_farm, small};

/// People and hardwood of each home; a home needs 100 loads a year for each of its people.
pub(super) type Homes<'a> = &'a [(u64, u64)];

/// The common rules, with a month of 83 thousandths, room and carrying power for everything, and a load of fuel a day for each person.
/// Oats are a small coin that a seller wants thousands of.
pub(super) fn fuel_rules() -> Rules {
    let mut rules = rules();
    rules.fuel_near_pm = 83;
    for item in &mut rules.goods {
        (item.volume_ml, item.weight_g) = (0, 1);
    }
    let [oats, peat] = ["oats", "peat"].map(|id| good(&rules, id));
    rules.goods[oats].kcal /= 1000;
    // Hardwood is the cheapest heat, so an order of fuel pays for all it lacks in hardwood.
    rules.goods[peat].base_price = 8;
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 1000;
    }
    let farm = rules.buildings.iter_mut().find(|item| item.id == "farm");
    let farm = farm.unwrap();
    (
        farm.market_capacity_ml_per_unit,
        farm.market_capacity_g_per_unit,
    ) = (1_000_000_000, 1_000_000_000);
    rules
}

/// A place of these homes. The first wants oats and has wool to pay with; the others have oats to pay with.
pub(super) fn homes(rules: &Rules, homes: Homes<'_>) -> PlaceState {
    let mut place = place(rules, 1);
    // A hundred days make a home's year a round number.
    place.dh_month_days = vec![9, 9, 9, 9, 8, 8, 8, 8, 8, 8, 8, 8];
    place.pops = vec![place.pops[0].clone(); homes.len()];
    for (pop, &(people, _)) in homes.iter().enumerate() {
        let mut one = place.clone();
        small(&mut one, people);
        place.pops[pop] = one.pops.swap_remove(pop);
    }
    settle_the_rest(rules, &mut place, &["hardwood"]);
    for (pop, &(_, hardwood)) in homes.iter().enumerate() {
        for item in 0..rules.goods.len() {
            if rules.goods[item].category_supplied("fuel", 1) > 0 {
                place.pops[pop].stock[item] = 0;
            }
        }
        place.pops[pop].consumption.hearth_milli = 0;
        place.pops[pop].stock[good(rules, "hardwood")] = hardwood;
        if pop > 0 {
            place.pops[pop].stock[good(rules, "oats")] += 1_000_000;
        }
    }
    let oats = &mut place.pops[0].stock[good(rules, "oats")];
    *oats /= 2;
    // Its wool is worth little here, so that it puts its wood on sale first.
    let wool = good(rules, "wool");
    place.pops[0].stock[wool] += 90_000;
    place.prices_milli[wool] = 1;
    for (id, price) in [("hardwood", 10), ("oats", 1)] {
        crate::fixtures::set_price(rules, &mut place, id, price);
    }
    let pool = add_building(rules, &mut place, "farm", 1);
    place.buildings[pool].levels = 0;
    place
}

/// The market of a group of places, or an opening's, with visitors at the first place. Where no day is given a home counts on nothing
/// and keeps nothing for the days ahead.
pub(super) fn market(
    rules: &Rules,
    places: Vec<PlaceState>,
    local_adj: Vec<Vec<bool>>,
    visitors: Vec<Visit>,
    opening: bool,
    noon: Option<&NoonDay<'_>>,
) -> GroupOutcome {
    let count = places.len();
    let mut visits = vec![Vec::new(); count];
    visits[0] = visitors;
    let beside = local_adj
        .iter()
        .map(|row| (0..count).filter(|&other| row[other]).collect())
        .collect();
    let input = GroupInput {
        place_indices: (0..count).collect(),
        opening_prices: places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect(),
        locks: vec![PlaceEstateLocks::default(); count],
        presence: Vec::new(),
        places,
        visits,
        local_adj,
        beside,
    };
    run_group_market(rules, &BTreeMap::new(), input, noon, opening).unwrap()
}

pub(super) fn alone(rules: &Rules, place: PlaceState) -> GroupOutcome {
    market(
        rules,
        vec![place],
        vec![vec![false]],
        Vec::new(),
        false,
        None,
    )
}

pub(super) fn held(rules: &Rules, place: &PlaceState, id: &str) -> Vec<u64> {
    let item = good(rules, id);
    place.pops.iter().map(|pop| pop.stock[item]).collect()
}

/// The hardwood of a lone place's homes after the noon, and the prices paid for it.
fn noon(list: Homes<'_>) -> (Vec<u64>, Vec<u128>) {
    let rules = fuel_rules();
    let done = alone(&rules, homes(&rules, list));
    let wood = good(&rules, "hardwood");
    let prices = done.trace.iter().filter(|fill| fill.good == wood);
    let prices = prices.map(|fill| fill.price_milli).collect();
    (held(&rules, &done.places[0], "hardwood"), prices)
}

/// A merchant with oats who wants ten loads of hardwood and has five.
pub(super) fn merchant(rules: &Rules) -> Visit {
    let mut travel = herd_rules();
    let mut state = two_places(&mut travel);
    state
        .order_trade(
            &travel,
            0,
            PEASANT,
            the_plan(&travel, 6, 5),
            hours(at(10, 5)),
        )
        .unwrap();
    for hour in 5..=11 {
        tick(&travel, &mut state, at(10, hour));
    }
    let trip = state.places[0].trade.expeditions[0].clone();
    let mut visit = Visit::new(rules, &state.places[0], 0, trip).unwrap();
    visit.cargo.fill(0);
    visit.cargo[good(rules, "oats")] = 1000;
    visit.expedition.plan.wanted.fill(0);
    visit.expedition.plan.wanted[good(rules, "hardwood")] = 10;
    visit.expedition.received[good(rules, "hardwood")] = 5;
    visit
}

#[test]
fn ck762_a_home_sells_down_to_the_bar_to_homes_under_it() {
    let month = [(10, 130), (2, 0), (1, 0)];
    assert_eq!(noon(&month).0, [106, 16, 8], "down to a month");
    assert_eq!(
        noon(&[(10, 60), (2, 0)]),
        (vec![50, 10], vec![10_000]),
        "a short place shares, at the day's price"
    );
    let warm = noon(&[(10, 500), (2, 80), (1, 50)]);
    assert_eq!(warm, (vec![500, 80, 50], vec![]), "nobody under the bar");
    let spare = noon(&[(10, 1100), (2, 150)]);
    assert_eq!(spare, (vec![1050, 200], vec![9_500]), "above the year");

    // What a home still wants of fuel is all it lacks of its year.
    let rules = fuel_rules();
    let after = alone(&rules, homes(&rules, &month)).places.remove(0);
    let day = PlaceDay::new_with(&rules, &after, &after.prices_milli, Vec::new()).unwrap();
    let want = day.book.raw_position(0, good(&rules, "hardwood")).want;
    assert_eq!(want, 1000 - 106);
}

#[test]
fn ck762_only_homes_in_reach_count_and_buy() {
    let rules = fuel_rules();
    let after = |distance_m| {
        let [mut near, mut other] = [
            homes(&rules, &[(10, 130)]),
            homes(&rules, &[(1, 0), (2, 0), (1, 0)]),
        ];
        near.id = "near".into();
        other.id = "other".into();
        // The first home of the second place has its year.
        other.pops[0].stock[good(&rules, "hardwood")] = 0;
        other.pops.remove(0);
        for building in &mut other.buildings {
            building.employment.remove(0);
        }
        let mut state = crate::fixtures::world(vec![near, other]);
        let prices: Vec<_> = state
            .places
            .iter()
            .map(|place| place.prices_milli.clone())
            .collect();
        let neighbour = NearbyPlace {
            id: "other".into(),
            distance_m,
        };
        let neighbours = BTreeMap::from([("near".to_owned(), vec![neighbour])]);
        run_noon_market_traced(&rules, &mut state, &prices, &neighbours, 0, None).unwrap();
        [0, 1].map(|place| held(&rules, &state.places[place], "hardwood"))
    };
    assert_eq!(after(3_999), [vec![106], vec![16, 8]]);
    assert_eq!(after(5_000), [vec![130], vec![0, 0]]);

    // Three places in a row: the first place's bar does not count the third, which cannot pay.
    let mut far = homes(&rules, &[(8, 0), (8, 0)]);
    far.pops.remove(0);
    for building in &mut far.buildings {
        building.employment.remove(0);
    }
    far.pops[0].stock[good(&rules, "oats")] -= 1_000_000;
    let mut middle = homes(&rules, &[(1, 0), (2, 0)]);
    middle.pops.remove(0);
    for building in &mut middle.buildings {
        building.employment.remove(0);
    }
    let row = [[0, 1, 0], [1, 0, 1], [0, 1, 0]].map(|row| row.map(|yes| yes == 1).to_vec());
    let places = vec![homes(&rules, &[(10, 60)]), middle, far];
    let done = market(&rules, places, row.to_vec(), Vec::new(), false, None);
    let wood: Vec<_> = done
        .places
        .iter()
        .map(|place| held(&rules, place, "hardwood")[0])
        .collect();
    assert_eq!(wood, [50, 10, 0]);
}

#[test]
fn ck762_a_merchant_gets_none_from_under_the_year() {
    let rules = fuel_rules();
    let wood = good(&rules, "hardwood");
    let run = |list: Homes<'_>, poor: Option<usize>, opening| {
        let mut place = homes(&rules, list);
        if let Some(poor) = poor {
            place.pops[poor].stock[good(&rules, "oats")] -= 1_000_000;
        }
        let visitors = vec![merchant(&rules)];
        let done = market(
            &rules,
            vec![place],
            vec![vec![false]],
            visitors,
            opening,
            None,
        );
        let visitor = &done.days[0].as_ref().unwrap().visitors[0];
        (
            held(&rules, &done.places[0], "hardwood"),
            visitor.received[wood],
        )
    };
    let month = [(10, 130), (2, 0), (1, 0)];
    assert_eq!(run(&month, Some(1), false), (vec![122, 0, 8], 0));
    assert_eq!(run(&month, Some(1), true), (vec![130, 0, 0], 0), "opening");
    // The home under the bar outbids the merchant for the surplus of five and takes eleven more.
    assert_eq!(run(&[(10, 1005), (2, 0)], None, false), (vec![989, 16], 0));
    // Where it cannot pay, the merchant has the surplus.
    let sold = run(&[(10, 1005), (2, 0)], Some(1), false);
    assert_eq!(sold, (vec![1000, 0], 5));
}

#[test]
fn ck762_all_fuels_of_a_home_are_one_heat() {
    let mut rules = fuel_rules();
    let brushwood = good(&rules, "brushwood");
    rules.goods[brushwood].supplies.insert("fuel".into(), 250);
    let heat = |place: &PlaceState| {
        let stocks = place.pops.iter().map(|pop| {
            fuel::fuel_holding(&rules, &pop.stock, pop.consumption.hearth_milli).unwrap()
        });
        stocks.collect::<Vec<_>>()
    };
    // Brushwood is the dearer heat at 3, hardwood at 2.
    for (price, sold) in [(3, vec!["brushwood", "hardwood"]), (2, vec!["hardwood"])] {
        let mut place = homes(&rules, &[(10, 60), (10, 30)]);
        place.pops[0].stock[brushwood] = 40;
        crate::fixtures::set_price(&rules, &mut place, "brushwood", price);
        let done = alone(&rules, place);
        assert_eq!(heat(&done.places[0]), [50_000, 50_000], "{price}");
        let mut goods: Vec<_> = done
            .trace
            .iter()
            .map(|fill| rules.goods[fill.good].id.as_str())
            .collect();
        goods.sort_unstable();
        assert_eq!(goods, sold);
    }

    // The room to the bar is 1.6 loads: one of hardwood, and then no whole unit of turf.
    let peat = good(&rules, "peat");
    let mut place = homes(&rules, &[(10, 100), (2, 15)]);
    place.pops[0].stock[peat] = 10;
    crate::fixtures::set_price(&rules, &mut place, "peat", 8);
    let done = alone(&rules, place);
    assert_eq!(held(&rules, &done.places[0], "hardwood"), [99, 16]);
    assert_eq!(held(&rules, &done.places[0], "peat"), [10, 0]);
}

#[test]
fn ck762_what_is_sold_or_paid_shrinks_the_offers_of_every_fuel() {
    let mut rules = fuel_rules();
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 10_007;
    }
    let [wood, peat] = ["hardwood", "peat"].map(|id| good(&rules, id));
    let mut place = homes(&rules, &[(1, 1000)]);
    place.pops[0].stock[peat] = 2;
    // Hardwood is the dearer heat to sell.
    crate::fixtures::set_price(&rules, &mut place, "peat", 6);
    let mut day = PlaceDay::new_with(&rules, &place, &place.prices_milli, Vec::new()).unwrap();
    let offers = |day: &PlaceDay| {
        let book = &day.book;
        [wood, peat].map(|item| (book.raw_position(0, item).spare, book.under_year(0, item)))
    };
    assert_eq!(offers(&day), [(0, 0), (1, 0)], "before the bar is set");
    day.book
        .set_fuel_bar(&rules, &place, (83, vec![0]), None)
        .unwrap();
    assert_eq!(offers(&day), [(0, 918), (1, 0)]);
    // With the turf gone, all the wood on offer before would leave the home under the bar.
    place.pops[0].stock[peat] = 1;
    day.book.refresh_fuel(&rules, &place, 0, None).unwrap();
    assert_eq!(offers(&day), [(0, 917), (0, 0)]);
    place.pops[0].stock[peat] = 2;
    place.pops[0].stock[wood] = 1000 - 918;
    day.book.refresh_fuel(&rules, &place, 0, None).unwrap();
    assert_eq!(offers(&day), [(0, 0), (0, 0)]);
}

#[test]
fn ck762_each_place_lists_those_directly_beside_it() {
    let rules = fuel_rules();
    let mut places = vec![homes(&rules, &[(1, 0)]); 4];
    for (place, id) in places.iter_mut().zip(["a", "b", "c", "d"]) {
        place.id = id.to_owned();
    }
    let near = |id: &str, distance_m| NearbyPlace {
        id: id.to_owned(),
        distance_m,
    };
    // Two places name each other, the next link is named from one side alone, and the last place is too far.
    let neighbours = BTreeMap::from([
        ("a".to_owned(), vec![near("b", 3000)]),
        ("b".to_owned(), vec![near("a", 3000)]),
        ("c".to_owned(), vec![near("b", 3999), near("d", 4000)]),
    ]);
    let (groups, _, links) = connected_groups(&places, &neighbours);
    assert_eq!(groups, [vec![0, 1, 2], vec![3]]);
    assert_eq!(links, [vec![1], vec![0, 2], vec![1], vec![]]);
}

#[test]
fn ck762_it_is_for_the_homes_own_fire_alone() {
    // A home above the bar buys wood for a workshop only from a surplus.
    let rules = fuel_rules();
    let wood = good(&rules, "hardwood");
    let shop = |seller| {
        let mut place = homes(&rules, &[(10, seller), (2, 0), (1, 0), (10, 500)]);
        let camp = add_building(&rules, &mut place, "lumber_camp", 1);
        let day = PlaceDay::new_with(&rules, &place, &place.prices_milli, Vec::new()).unwrap();
        let mut group =
            GroupMarket::new(&rules, 0, &[0], vec![place], vec![day], vec![vec![false]]);
        group.days[0].book.funded.as_mut().unwrap()[3] = vec![Want {
            tier: 0,
            units: 10,
            value: 100_000,
            funded: 10,
            funded_value: 100_000,
            destination: Destination::BuildingInput {
                building: camp,
                good: wood,
            },
        }];
        group.set_fuel_bars(None, vec![Vec::new()]).unwrap();
        group.run().unwrap();
        let bought = held(&rules, &group.places[0], "hardwood");
        (
            bought[1],
            bought[2],
            group.places[0].buildings[camp].stock[wood] > 0,
        )
    };
    assert_eq!(shop(130), (16, 8, false));
    assert_eq!(shop(1310), (200, 100, true));

    // Wood paid for with a building's animals goes into that building: only a surplus.
    let mut rules = herd_rules();
    let plain = fuel_rules();
    rules.fuel_near_pm = plain.fuel_near_pm;
    rules.pop_types.clone_from(&plain.pop_types);
    for (item, plain) in rules.goods.iter_mut().zip(&plain.goods) {
        (item.volume_ml, item.weight_g) = (plain.volume_ml, plain.weight_g);
        (item.kcal, item.base_price) = (plain.kcal, plain.base_price);
    }
    for (building, plain) in rules.buildings.iter_mut().zip(&plain.buildings) {
        building.market_capacity_ml_per_unit = plain.market_capacity_ml_per_unit;
        building.market_capacity_g_per_unit = plain.market_capacity_g_per_unit;
    }
    let mut place = homes(&rules, &[(10, 1016), (10, 130), (2, 0)]);
    for pop in [1, 2] {
        place.pops[pop].stock[good(&rules, "oats")] -= 1_000_000;
    }
    // The herd's owner may spend what its wool is worth, but nobody wants wool.
    place.pops[2].stock[good(&rules, "wool")] += 90_000;
    crate::fixtures::set_price(&rules, &mut place, "cattle", 150);
    cattle_farm(&rules, &mut place, 4, &[(0, 1)]);
    let herd = cattle_farm(&rules, &mut place, 10, &[(2, 1)]);
    let done = alone(&rules, place);
    let place = &done.places[0];
    assert_eq!(held(&rules, place, "hardwood"), [1000, 130, 0]);
    assert_eq!(place.buildings[herd].stock[wood], 16);
    assert!(place.buildings[herd].herds[0] > 7, "it could give another");
}

/// A buyer whose money lies in the second of two storehouses pays as one that has it at home (CK-831).
#[test]
fn a_sale_is_paid_out_of_a_second_account() {
    let rules = fuel_rules();
    let list = [(10, 130), (2, 0), (1, 0)];
    let oats = good(&rules, "oats");
    let mut place = homes(&rules, &list);
    let houses = [0, 1].map(|_| crate::swap_tests::storehouse(&rules, &mut place));
    let at_home = alone(&rules, place.clone());
    for pop in [1, 2] {
        let units = std::mem::take(&mut place.pops[pop].stock[oats]);
        crate::swap_tests::account(&mut place, houses[1], pop, oats, units);
    }
    let on_account = alone(&rules, place.clone());
    let wood = |done: &GroupOutcome| held(&rules, &done.places[0], "hardwood");
    assert_eq!(wood(&at_home), [106, 16, 8]);
    assert_eq!(wood(&on_account), wood(&at_home));
    let has = |place: &PlaceState, pop: usize| crate::pop_market_holding(place, pop, oats).unwrap();
    for pop in 0..3 {
        assert_eq!(
            has(&on_account.places[0], pop),
            has(&at_home.places[0], pop)
        );
    }
    assert!(has(&on_account.places[0], 1) < has(&place, 1));
}
