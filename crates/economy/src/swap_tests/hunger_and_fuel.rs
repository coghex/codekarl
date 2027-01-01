//! Hunger thresholds, funded clothing and fuel exchange.

use super::*;

// ---------------------------------------------------------------- the exchange: order, turns and wants

// ---------------------------------------------------------------- hunger

/// Three pops of six people, priced alike at 10 so that a swap is one for one. The first is the swap's other side, the second
/// the pop whose hunger a case tests.
struct Hunger {
    rules: Rules,
    place: PlaceState,
    house: usize,
}

fn hunger_place() -> Hunger {
    let mut rules = hunger_rules();
    let wool = good(&rules, "wool");
    rules.goods[wool].stacked_outside = true;
    let mut place = place(&rules, 3);
    small(&mut place, 6);
    for id in ["white_fish", "herbs", "beeswax"] {
        set_price(&rules, &mut place, id, 10);
    }
    settle_the_rest(&rules, &mut place, &[]);
    // These cases isolate the visit-order rule, so all needs have sufficient budget.
    for pop in 0..place.pops.len() {
        spare(&rules, &mut place, pop, "wool", 100_000);
    }
    let house = storehouse(&rules, &mut place);
    // The cases give capacity to the pops that have turns.
    Hunger {
        rules,
        place,
        house,
    }
}

/// Six people eat 600 centi a day and a pound of fish gives 60: ten pounds a day.
fn days_of_fish(days: u64) -> u64 {
    days * 10
}

#[test]
fn a_pop_with_19_days_in_its_store_and_2_in_its_account_is_not_hungry_and_works_a_comfort_want() {
    let Hunger {
        mut rules,
        mut place,
        house,
    } = hunger_place();
    let fish = good(&rules, "white_fish");
    // The pop being tested is the second; the first has beeswax to spare and wants nothing; the third is the swap's partner.
    place.pops[CLERGY].stock[fish] = days_of_fish(19);
    account(&mut place, house, CLERGY, fish, days_of_fish(2));
    want(&rules, &mut place, CLERGY, "herbs", 20);
    spare(&rules, &mut place, CLERGY, "beeswax", 50);
    spare(&rules, &mut place, THIRD, "herbs", 20);
    want(&rules, &mut place, THIRD, "beeswax", 50);
    capacity(&mut rules, &mut place, CLERGY, 10_000_000);
    let mut place2 = place.clone();
    exchange(&rules, &mut place);
    assert_eq!(position(&rules, &place, CLERGY, "herbs"), (0, 0));
    // The same pop with 19 days in all is hungry (whereas 19 in store + 2 in account is not).
    place2.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[CLERGY][fish] = days_of_fish(0);
    place2.buildings[house].stock[fish] = 0;
    let hungry_day =
        market::PlaceDay::new_with(&rules, &place2, &place2.prices_milli, Vec::new()).unwrap();
    assert!(hungry_day.book.hungry[CLERGY]);
    assert_eq!(position(&rules, &place2, CLERGY, "herbs"), (0, 20));
}

#[test]
fn a_hungry_pop_that_a_first_swap_takes_past_twenty_days_still_leaves_its_comfort_wants_alone() {
    let Hunger {
        mut rules,
        mut place,
        ..
    } = hunger_place();
    let fish = good(&rules, "white_fish");
    place.pops[CLERGY].stock[fish] = days_of_fish(19);
    spare(&rules, &mut place, CLERGY, "beeswax", 50);
    want(&rules, &mut place, CLERGY, "herbs", 20);
    // The third pop has fish and herbs to spare and wants beeswax: a food swap first, then a comfort swap that is not made.
    spare(&rules, &mut place, THIRD, "white_fish", 30);
    spare(&rules, &mut place, THIRD, "herbs", 20);
    want(&rules, &mut place, THIRD, "beeswax", 50);
    // The hungry pop has no salt to give for herbs (CK-696).
    place.pops[CLERGY].stock[good(&rules, "sea_salt")] = 0;
    capacity(&mut rules, &mut place, CLERGY, 10_000_000);
    let before_fish = place.pops[CLERGY].stock[fish];
    exchange(&rules, &mut place);
    // Under Market M1, THIRD's beeswax bid is priced at market rates, so CLERGY receives fish
    // (taking it past 20 days) and still places no comfort bid on herbs.
    assert!(place.pops[CLERGY].stock[fish] > before_fish + 10);
    assert_eq!(position(&rules, &place, CLERGY, "herbs"), (0, 20));
    assert_eq!(position(&rules, &place, THIRD, "herbs"), (20, 0));
}

#[test]
fn the_same_hungry_pop_as_a_partner_receives_a_good_without_a_hunger_value() {
    let Hunger {
        mut rules,
        mut place,
        ..
    } = hunger_place();
    let fish = good(&rules, "white_fish");
    // The peasants, not hungry, start for beeswax; the hungry monks (19 days) want herbs and have beeswax to spare.
    place.pops[CLERGY].stock[fish] = days_of_fish(19);
    spare(&rules, &mut place, CLERGY, "beeswax", 20);
    want(&rules, &mut place, CLERGY, "herbs", 20);
    want(&rules, &mut place, PEASANT, "beeswax", 20);
    spare(&rules, &mut place, PEASANT, "herbs", 20);
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    exchange(&rules, &mut place);
    // As seller of beeswax, the hungry pop still accepts herbs it wants in payment.
    assert!(position(&rules, &place, CLERGY, "herbs").1 < 20);
    assert_eq!(position(&rules, &place, PEASANT, "beeswax"), (0, 0));
}

#[test]
fn opened_kcal_in_the_pantry_counts_toward_the_hunger_threshold() {
    let Hunger {
        rules, mut place, ..
    } = hunger_place();
    let fish = good(&rules, "white_fish");
    place.pops[CLERGY].stock[fish] = 199;
    assert!(swap::trader_view(&rules, &place, CLERGY).unwrap().hungry);
    place.pops[CLERGY].consumption.pantry_kcal[fish] = rules.goods[fish].kcal;
    assert!(!swap::trader_view(&rules, &place, CLERGY).unwrap().hungry);
}

#[test]
fn fuel_orders_are_unchanged_by_its_participation_in_exchange() {
    let mut rules = rules();
    let mut place = place(&rules, 2);
    small(&mut place, 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood", "peat"]);
    want(&rules, &mut place, PEASANT, "oats", 1);
    spare(&rules, &mut place, CLERGY, "oats", 1);
    place.pops[PEASANT].stock[good(&rules, "hardwood")] = 8;
    place.pops[PEASANT].consumption.hearth_milli = 300;
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    capacity(&mut rules, &mut place, CLERGY, 10_000_000);
    let wood = good(&rules, "hardwood");
    let peat = good(&rules, "peat");
    let orders = daily_market_orders(&rules, &place).unwrap();
    assert_eq!(
        (
            orders.buy_units[wood],
            orders.buy_units[peat],
            orders.sell_units[wood],
            orders.sell_units[peat]
        ),
        (0, 10, 1, 0)
    );
}

#[test]
fn funded_clothing_order_buys_cheapest_available_good_in_the_exchange() {
    let mut rules = rules();
    for good in &mut rules.goods {
        good.stacked_outside = true;
    }
    let mut place = place(&rules, 3);
    small(&mut place, 2);
    settle_the_rest(&rules, &mut place, &["oats", "woollen_cloth", "linen"]);
    place.pops[PEASANT].clothing_state.balance_tenths = 0;
    // Separate sellers for woollen cloth (cheaper ask) and linen (dearer ask); PEASANT turns after both
    // sellers and bids on the cheapest open sale for its funded clothing order.
    place.pops[CLERGY].consumption.status_pm = 0;
    place.pops[THIRD].consumption.status_pm = 0;
    place.pops[PEASANT].consumption.status_pm = 100;
    spare(&rules, &mut place, PEASANT, "oats", 1000);
    want(&rules, &mut place, CLERGY, "oats", 10);
    want(&rules, &mut place, THIRD, "oats", 10);
    spare(&rules, &mut place, CLERGY, "woollen_cloth", 5000);
    spare(&rules, &mut place, THIRD, "linen", 5000);
    let cloth = good(&rules, "woollen_cloth");
    let linen = good(&rules, "linen");
    rules.goods[cloth].base_price = 10;
    rules.goods[linen].base_price = 100;
    set_price(&rules, &mut place, "oats", 15);
    set_price(&rules, &mut place, "woollen_cloth", 40);
    set_price(&rules, &mut place, "linen", 1000);
    capacity(&mut rules, &mut place, PEASANT, 100_000_000);
    exchange(&rules, &mut place);
    assert!(place.pops[PEASANT].stock[cloth] > 0);
    assert_eq!(place.pops[PEASANT].stock[linen], 0);
}

#[test]
fn fuel_for_oats_moves_whole_loads_and_leaves_hearth_untouched() {
    let mut rules = rules();
    let mut place = place(&rules, 2);
    small(&mut place, 1);
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    let oats = good(&rules, "oats");
    let peat = good(&rules, "peat");
    let wood = good(&rules, "hardwood");
    for id in ["barley", "white_fish", "honey"] {
        spare(&rules, &mut place, PEASANT, id, 0);
        spare(&rules, &mut place, CLERGY, id, 0);
    }
    spare(&rules, &mut place, PEASANT, "oats", 10);
    want(&rules, &mut place, CLERGY, "oats", 3);
    let target = fuel::fuel_year_target(&rules, &place, &place.pops[PEASANT]).unwrap();
    place.pops[PEASANT].consumption.hearth_milli = u64::try_from(target - 2_000).unwrap();
    place.pops[CLERGY].consumption.hearth_milli = u64::try_from(target).unwrap();
    place.pops[CLERGY].stock[peat] = 3;
    let wool_index = good(&rules, "wool");
    rules.goods[wool_index].stacked_outside = true;
    spare(&rules, &mut place, CLERGY, "wool", 1000);
    set_price(&rules, &mut place, "oats", 100);
    set_price(&rules, &mut place, "peat", 75); // two loads are a fair payment for 3 oats
    set_price(&rules, &mut place, "hardwood", 100);
    let before_oats = place.pops[PEASANT].stock[oats];
    let before_total = total(&rules, &place);
    exchange(&rules, &mut place);
    assert_eq!(total(&rules, &place), before_total);
    assert!(place.pops[PEASANT].stock[oats] < before_oats);
    assert_eq!(place.pops[PEASANT].stock[peat], 2);
    assert_eq!(place.pops[CLERGY].stock[peat], 1);
    assert_eq!(place.pops[PEASANT].stock[wood], 0);
    assert_eq!(
        place.pops[PEASANT].consumption.hearth_milli,
        u64::try_from(target - 2_000).unwrap()
    );
    assert_eq!(
        place.pops[CLERGY].consumption.hearth_milli,
        u64::try_from(target).unwrap()
    );
}

/// Each pop has enough food, no fuel above its hearth target, and the starter has oats to exchange.
fn fuel_fixture(pops: usize) -> (Rules, PlaceState, u64) {
    let mut rules = rules();
    let wool_index = good(&rules, "wool");
    rules.goods[wool_index].stacked_outside = true;
    let mut place = place(&rules, pops);
    small(&mut place, 10);
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 2;
    }
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    for pop in 0..pops {
        for id in ["oats", "barley", "white_fish", "honey"] {
            spare(&rules, &mut place, pop, id, 0);
        }
        let target = fuel::fuel_year_target(&rules, &place, &place.pops[pop]).unwrap();
        place.pops[pop].consumption.hearth_milli = u64::try_from(target).unwrap();
    }
    spare(&rules, &mut place, PEASANT, "oats", 50);
    spare(&rules, &mut place, PEASANT, "wool", 1000);
    for pop in 1..pops {
        want(&rules, &mut place, pop, "oats", 30);
        // An offered fuel load funds a bounded order; extra stock isolates fuel routing from the order budget.
        spare(&rules, &mut place, pop, "wool", 1000);
    }
    set_price(&rules, &mut place, "oats", 10);
    set_price(&rules, &mut place, "peat", 60);
    set_price(&rules, &mut place, "hardwood", 100);
    let target = place.pops[PEASANT].consumption.hearth_milli;
    (rules, place, target)
}

#[test]
fn a_partner_can_spare_only_the_whole_load_that_preserves_its_fuel_target() {
    let (rules, mut place, target) = fuel_fixture(2);
    let wood = good(&rules, "hardwood");
    let peat = good(&rules, "peat");
    place.pops[PEASANT].consumption.hearth_milli = target - 700;
    place.pops[CLERGY].consumption.hearth_milli = 300;
    place.pops[CLERGY].stock[wood] = 7;
    place.pops[CLERGY].stock[peat] = 1;
    exchange(&rules, &mut place);
    assert_eq!(place.pops[PEASANT].stock[peat], 1);
    assert_eq!(place.pops[CLERGY].stock[peat], 0);
    assert_eq!(place.pops[CLERGY].stock[wood], 7);
    assert_eq!(place.pops[CLERGY].consumption.hearth_milli, 300);
}

#[test]
fn a_hungry_starter_seeks_food_even_when_fuel_is_offered() {
    let (mut rules, mut place, target) = fuel_fixture(3);
    let (_, original, original_target) = fuel_fixture(2);
    assert_eq!(place.pops[PEASANT].stock, original.pops[PEASANT].stock);
    assert_eq!(place.prices_milli, original.prices_milli);
    assert_eq!(target, original_target);
    let herbs = good(&rules, "herbs");
    rules.goods[herbs].stacked_outside = true;
    let wool = good(&rules, "wool");
    rules.goods[wool].stacked_outside = true;
    spare(&rules, &mut place, CLERGY, "wool", 1000);
    let fish = good(&rules, "white_fish");
    let peat = good(&rules, "peat");
    for id in ["oats", "barley", "white_fish", "honey"] {
        place.pops[PEASANT].stock[good(&rules, id)] = 0;
    }
    // Pay with a comfort good, while holding less than 20 days of food.
    spare(&rules, &mut place, PEASANT, "herbs", 1000);
    // Let a third pop accept herbs for food; the fuel seller has no unrelated
    // herb demand, so it cannot initiate a separate purchase paid with peat.
    want(&rules, &mut place, CLERGY, "herbs", 0);
    want(&rules, &mut place, THIRD, "herbs", 20);
    spare(&rules, &mut place, THIRD, "white_fish", 30);
    spare(&rules, &mut place, CLERGY, "white_fish", 30);
    place.pops[PEASANT].consumption.hearth_milli = target - 1_000;
    place.pops[CLERGY].stock[peat] = 3;
    let day = market::PlaceDay::new_with(&rules, &place, &place.prices_milli, Vec::new()).unwrap();
    assert!(day.book.hungry[PEASANT]);
    exchange(&rules, &mut place);
    assert!(place.pops[PEASANT].stock[fish] > 0);
    assert_eq!(place.pops[PEASANT].stock[peat], 0);
    assert_eq!(place.pops[CLERGY].stock[peat], 3);
}

#[test]
fn a_household_without_fuel_buys_turf_from_20_days_of_food_on_and_only_food_below() {
    for (days, buys_fuel) in [(40, true), (20, true), (19, false)] {
        let (mut rules, mut place, _) = fuel_fixture(3);
        let (fish, herbs) = (good(&rules, "white_fish"), good(&rules, "herbs"));
        let peat = good(&rules, "peat");
        rules.goods[herbs].stacked_outside = true;
        for id in ["oats", "barley", "honey"] {
            place.pops[PEASANT].stock[good(&rules, id)] = 0;
        }
        let burn = food_energy::household_burn(&rules, &place, PEASANT)
            .unwrap()
            .total;
        let held = (burn * days).div_ceil(rules.goods[fish].kcal);
        place.pops[PEASANT].stock[fish] = held;
        // Raise annual fuel need so one peat payment on herbs does not fill the whole year in Round 1;
        // a non-hungry household (>= 20 days food) still bids directly for turf, while a hungry one (< 20 days) bids only for food.
        for kind in &mut rules.pop_types {
            kind.fuel_need_milli_day = 10;
        }
        for pop in [CLERGY, THIRD] {
            let target = fuel::fuel_year_target(&rules, &place, &place.pops[pop]).unwrap();
            place.pops[pop].consumption.hearth_milli = u64::try_from(target).unwrap();
        }
        place.pops[PEASANT].consumption.hearth_milli = 0;
        for (id, price) in [("herbs", 1), ("wool", 1), ("peat", 5), ("oats", 1)] {
            set_price(&rules, &mut place, id, price);
        }
        spare(&rules, &mut place, PEASANT, "wool", 5000);
        spare(&rules, &mut place, PEASANT, "herbs", 200);
        want(&rules, &mut place, CLERGY, "herbs", 30);
        want(&rules, &mut place, THIRD, "herbs", 20);
        for pop in [CLERGY, THIRD] {
            spare(&rules, &mut place, pop, "wool", 20);
        }
        place.pops[CLERGY].stock[peat] = 20;
        spare(&rules, &mut place, CLERGY, "oats", 0);
        spare(&rules, &mut place, THIRD, "oats", 30);
        capacity(&mut rules, &mut place, PEASANT, 10_000_000);
        let prices = vec![place.prices_milli.clone()];
        let mut state = fixtures::world(vec![place]);
        let outcome =
            market::run_noon_market_traced(&rules, &mut state, &prices, &BTreeMap::new(), 0, None)
                .unwrap();
        // What it bids for itself. Turf that a neighbour pays it with is no purchase of its own.
        let bought: Vec<_> = outcome
            .trace
            .iter()
            .filter(|fill| matches!(fill.buyer, market::ParticipantKind::Pop(PEASANT)))
            .map(|fill| fill.good)
            .collect();
        if buys_fuel {
            assert!(bought.contains(&peat), "{days} days: {:?}", outcome.trace);
        } else {
            assert!(
                bought.contains(&good(&rules, "oats")),
                "{days} days: {:?}",
                outcome.trace
            );
            assert!(bought.iter().all(|&item| rules.goods[item].kcal > 0));
        }
    }
}

#[test]
fn a_buildings_spare_fuel_is_paid_from_it_into_the_buyers_store() {
    let (rules, mut place, target) = fuel_fixture(2);
    let wood = good(&rules, "hardwood");
    let oats = good(&rules, "oats");
    place.pops[CLERGY].workers = 30;
    for id in ["barley", "white_fish", "honey"] {
        spare(&rules, &mut place, CLERGY, id, 0);
    }
    let monk_target = fuel::fuel_year_target(&rules, &place, &place.pops[CLERGY]).unwrap();
    place.pops[CLERGY].consumption.hearth_milli = u64::try_from(monk_target).unwrap();
    want(&rules, &mut place, CLERGY, "oats", 30);
    let farm = add_building(&rules, &mut place, "monastery", 1);
    own(&mut place, farm, CLERGY, 1);
    place.buildings[farm].stock[wood] = 6;
    place.pops[PEASANT].consumption.hearth_milli = target - 2_000;
    let before = place.pops[PEASANT].stock[oats];
    let before_total = total(&rules, &place);
    exchange(&rules, &mut place);
    assert_eq!(total(&rules, &place), before_total);
    assert_eq!(place.pops[PEASANT].stock[wood], 1);
    assert_eq!(place.pops[CLERGY].stock[wood], 0);
    assert_eq!(place.buildings[farm].stock[wood], 5);
    assert!(place.pops[PEASANT].stock[oats] < before);
    assert_eq!(place.pops[PEASANT].consumption.hearth_milli, target - 2_000);
}

#[test]
fn full_store_takes_fuel_up_to_its_limit_and_capacity_counts_load_volume() {
    for (held, capacity_ml, expected) in [(2, 200_000, 2), (2, 300_000, 3), (5, 300_000, 0)] {
        let (mut rules, mut place, target) = fuel_fixture(2);
        let wood = good(&rules, "hardwood");
        let oats = good(&rules, "oats");
        rules.goods[wood].pop_limit_milli = 500;
        // A zero-volume payment keeps the receiving store over its volume throughout.
        rules.goods[oats].volume_ml = 0;
        place.pops[PEASANT].stock[good(&rules, "barley")] = 1_000;
        place.pops[PEASANT].stock[wood] = held;
        place.pops[PEASANT].consumption.hearth_milli = 0;
        place.pops[CLERGY].stock[wood] = 4;
        rules
            .buildings
            .iter_mut()
            .find(|b| b.id == "farm")
            .unwrap()
            .market_capacity_ml_per_unit = capacity_ml;
        let before = place.pops[PEASANT].stock[oats];
        let before_total = total(&rules, &place);
        set_price(&rules, &mut place, "oats", 10);
        exchange(&rules, &mut place);
        assert_eq!(total(&rules, &place), before_total);
        assert_eq!(place.pops[PEASANT].stock[wood], held + expected);
        assert_eq!(place.pops[CLERGY].stock[wood], 4 - expected);
        assert_eq!(place.pops[PEASANT].stock[oats] < before, expected > 0);
        assert_eq!(place.pops[PEASANT].consumption.hearth_milli, 0);
        assert_eq!(target, 7_300);
    }
}

#[test]
fn a_month_without_fuel_offers_preserves_the_nonfuel_day() {
    let (rules, mut place, _) = fuel_fixture(2);
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    for pop in &mut place.pops {
        pop.consumption.hearth_milli = 0;
    }
    let mut without_fuel_trade = rules.clone();
    let fuel_goods: Vec<_> = ["hardwood", "peat"]
        .into_iter()
        .map(|id| good(&rules, id))
        .collect();
    for &good in &fuel_goods {
        without_fuel_trade.goods[good]
            .tags
            .retain(|tag| tag != "fuel");
    }
    let mut actual = EconomyState {
        supper: SupperState::default(),
        contracts: contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        waters: Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: OpeningPeasantReservations::default(),
        places: vec![place],
        trade: TradeCounters::default(),
    };
    let mut reference = actual.clone();
    for day in 2..=31 {
        let date = on(1, day);
        for state in [&mut actual, &mut reference] {
            update_daily_prices(&rules, state).unwrap();
        }
        // Both see exactly the same orders and consumption; the reference exchange
        // treats the absent fuel goods as ordinary goods with no target or stock.
        swap::run_daily_swaps(&rules, &mut actual).unwrap();
        swap::run_daily_swaps(&without_fuel_trade, &mut reference).unwrap();
        for state in [&mut actual, &mut reference] {
            let prices: Vec<_> = state
                .places
                .iter()
                .map(|p| p.prices_milli.clone())
                .collect();
            run_daily_consumption_at_prices(
                &rules,
                state,
                date,
                &prices,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                None,
            )
            .unwrap();
        }
        let (a, b) = (&actual.places[0], &reference.places[0]);
        assert_eq!(a.pops, b.pops, "day {day}");
        assert_eq!(a.buildings, b.buildings, "day {day}");
        for i in 0..rules.goods.len() {
            if fuel_goods.contains(&i) {
                assert_eq!(
                    a.pops.iter().map(|p| p.stock[i]).sum::<u64>(),
                    0,
                    "day {day}"
                );
            } else {
                assert_eq!(a.prices_milli[i], b.prices_milli[i], "day {day}, good {i}");
            }
        }
    }
}

#[test]
fn spare_fuel_sale_preserves_the_survival_target_and_comfort_set_aside() {
    let (mut rules, mut place, _) = fuel_fixture(2);
    small(&mut place, 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood", "peat", "wool"]);
    capacity(&mut rules, &mut place, CLERGY, 10_000_000);
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 0;
        kind.fuel_heat_micro_per_degree_day = 1000;
    }
    rules.comfort_heat_pm = 700;
    place.dh_months = vec![20_000; 12];
    let peat = good(&rules, "peat");
    let seller = &mut place.pops[CLERGY];
    seller.stock[peat] = 3;
    seller.consumption.hearth_milli = 300;
    seller.consumption.comfort_milli = 700;
    assert_eq!(
        fuel::fuel_year_target(&rules, &place, &place.pops[CLERGY]).unwrap(),
        1000
    );
    assert_eq!(
        fuel::comfort_target(&rules, &place, &place.pops[CLERGY]).unwrap(),
        700
    );
    assert_eq!(position(&rules, &place, CLERGY, "peat").0, 1);
    place.pops[PEASANT].consumption.hearth_milli = 0;
    want(&rules, &mut place, CLERGY, "oats", 6);
    spare(&rules, &mut place, PEASANT, "oats", 50);
    set_price(&rules, &mut place, "oats", 17);
    exchange(&rules, &mut place);
    let seller = &place.pops[CLERGY];
    assert_eq!(seller.stock[peat], 2);
    assert_eq!(seller.consumption.comfort_milli, 700);
    assert_eq!(
        fuel::fuel_holding(&rules, &seller.stock, seller.consumption.hearth_milli).unwrap(),
        1700
    );
}

#[test]
fn mixed_fuel_orders_and_exchange_preserve_both_funded_budgets() {
    let (mut rules, mut place, _) = fuel_fixture(3);
    small(&mut place, 1);
    settle_the_rest(&rules, &mut place, &["oats", "hardwood", "peat", "wool"]);
    capacity(&mut rules, &mut place, CLERGY, 10_000_000);
    capacity(&mut rules, &mut place, THIRD, 10_000_000);
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 0;
        kind.fuel_heat_micro_per_degree_day = 3000;
    }
    rules.comfort_heat_pm = 700;
    rules.fuel_near_pm = 83;
    place.dh_months = vec![20_000; 12];
    let wood = good(&rules, "hardwood");
    let peat = good(&rules, "peat");
    for pop in &mut place.pops {
        pop.consumption.hearth_milli = 6000;
        pop.consumption.comfort_milli = 2100;
    }
    place.pops[PEASANT].consumption.hearth_milli = 300;
    place.pops[PEASANT].consumption.comfort_milli = 600;
    place.pops[PEASANT].stock[wood] = 1;
    place.pops[PEASANT].stock[peat] = 1;
    place.pops[CLERGY].stock[wood] = 1;
    place.pops[THIRD].stock[peat] = 1;
    want(&rules, &mut place, CLERGY, "oats", 6);
    want(&rules, &mut place, THIRD, "oats", 6);
    spare(&rules, &mut place, PEASANT, "oats", 50);
    // A load of either fuel is a fair payment for the oats its owner wants.
    set_price(&rules, &mut place, "oats", 30);
    set_price(&rules, &mut place, "hardwood", 80);
    set_price(&rules, &mut place, "peat", 72);
    let rows = budget::orders(&rules, &place, &place.prices_milli).unwrap();
    let buyer = &rows[PEASANT];
    let totals = |destination| {
        buyer
            .iter()
            .filter(|r| r.destination == destination)
            .fold((0, 0), |(h, v), r| (h + r.funded, v + r.funded_value))
    };
    let survival = totals(budget::Destination::Fuel);
    let comfort = totals(budget::Destination::ComfortFuel);
    assert_eq!(survival.0, 1600);
    assert_eq!(comfort.0, 1500);
    assert!(survival.1 >= u128::from(rules.goods[wood].base_price) * 1000);
    assert!(comfort.1 >= u128::from(rules.goods[peat].base_price) * 1000);
    assert!(
        buyer
            .iter()
            .filter(|r| r.destination == budget::Destination::Fuel)
            .all(|r| r.tier <= 1)
    );
    assert!(
        buyer
            .iter()
            .filter(|r| r.destination == budget::Destination::ComfortFuel)
            .all(|r| (4..=5).contains(&r.tier))
    );
    let posted = daily_market_orders(&rules, &place).unwrap();
    assert!(posted.buy_units[wood] >= 1);
    let mut reversed = place.prices_milli.clone();
    reversed[wood] = 1000;
    reversed[peat] = 1400;
    assert_eq!(
        budget::price_fuel_order(&rules, &reversed, budget::Destination::Fuel, 1050, 9000).unwrap(),
        Some((peat, 1))
    );
    exchange(&rules, &mut place);
    let pop = &place.pops[PEASANT];
    assert_eq!(pop.stock[wood], 2);
    assert_eq!(pop.stock[peat], 2);
    assert_eq!(pop.consumption.comfort_milli, 1300);
    assert!(1000 <= survival.0 && u128::from(rules.goods[wood].base_price) * 1000 <= survival.1);
    assert!(700 <= comfort.0 && u128::from(rules.goods[peat].base_price) * 1000 <= comfort.1);
}

#[test]
fn a_warm_home_takes_a_neighbours_wood_but_not_its_manure_for_an_extra_fire() {
    // The heat the home has of the 3,000 it needs against the cold, and what it takes: for a warm home the only want is a fire of 2,100.
    for (fuel_good, units, held, takes, comfort) in [
        ("hardwood", 1, 3000, true, 1000),
        ("manure", 10, 3000, false, 0),
        ("manure", 10, 0, true, 0),
    ] {
        let (mut rules, mut place, _) = fuel_fixture(2);
        small(&mut place, 1);
        settle_the_rest(&rules, &mut place, &["oats", "hardwood", "manure", "wool"]);
        capacity(&mut rules, &mut place, CLERGY, 10_000_000);
        for kind in &mut rules.pop_types {
            kind.fuel_need_milli_day = 0;
            kind.fuel_heat_micro_per_degree_day = 3000;
        }
        rules.comfort_heat_pm = 700;
        place.dh_months = vec![20_000; 12];
        let fuel_index = good(&rules, fuel_good);
        for pop in &mut place.pops {
            pop.stock[good(&rules, "hardwood")] = 0;
            pop.stock[good(&rules, "manure")] = 0;
            pop.consumption.hearth_milli = 5100;
            pop.consumption.comfort_milli = 2100;
        }
        place.pops[PEASANT].consumption.hearth_milli = held;
        place.pops[PEASANT].consumption.comfort_milli = 0;
        place.pops[CLERGY].stock[fuel_index] = units;
        want(&rules, &mut place, CLERGY, "oats", 6);
        spare(&rules, &mut place, PEASANT, "oats", 50);
        set_price(&rules, &mut place, "oats", 30);
        set_price(&rules, &mut place, "hardwood", 80);
        set_price(&rules, &mut place, "manure", 8);
        exchange(&rules, &mut place);
        let home = &place.pops[PEASANT];
        let taken = home.stock[fuel_index];
        assert_eq!(taken > 0, takes, "{fuel_good} at {held}: {taken}");
        assert_eq!(home.consumption.comfort_milli, comfort);
    }
}
