//! Spare and want positions, source ordering and trade conservation.

use super::*;

#[test]
fn personal_source_is_followed_by_building_source() {
    let mut rules = rules();
    let base = rules.goods[good(&rules, "oats")].base_price;
    let other = good(&rules, "white_fish");
    rules.goods[other].base_price = base;
    let mut place = place(&rules, 2);
    set_price(&rules, &mut place, "oats", 1);
    set_price(&rules, &mut place, "white_fish", 1);
    spare(&rules, &mut place, PEASANT, "oats", 5);
    want(&rules, &mut place, PEASANT, "white_fish", 5);
    spare(&rules, &mut place, CLERGY, "white_fish", 2);
    want(&rules, &mut place, CLERGY, "oats", 5);
    settle_the_rest(&rules, &mut place, &["oats", "white_fish"]);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    let building = add_building(&rules, &mut place, "monastery", 1);
    own(&mut place, building, CLERGY, 1);
    let fish = good(&rules, "white_fish");
    let people = place.pops[CLERGY].workers + place.pops[CLERGY].dependents;
    let reserve = food_target_units(&rules, &place.pops[CLERGY].kind, people, fish, 60).unwrap();
    place.buildings[building].stock[fish] = u64::try_from(reserve).unwrap() + 10;
    spare(&rules, &mut place, CLERGY, "white_fish", 2);
    let before = total(&rules, &place);
    let monk_fish = stock(&rules, &place, CLERGY, "white_fish");
    let building_fish = place.buildings[building].stock[fish];
    let buyer_fish = stock(&rules, &place, PEASANT, "white_fish");
    exchange(&rules, &mut place);
    assert_eq!(stock(&rules, &place, PEASANT, "white_fish"), buyer_fish + 5);
    assert_eq!(stock(&rules, &place, CLERGY, "white_fish"), monk_fish - 2);
    assert_eq!(place.buildings[building].stock[fish], building_fish - 3);
    assert_eq!(total(&rules, &place), before);
}

#[test]
fn communal_stock_is_reserved_for_its_owners() {
    let mut rules = rules();
    let oats = good(&rules, "oats");
    let fish = good(&rules, "white_fish");
    rules.goods[fish].base_price = rules.goods[oats].base_price;
    let mut place = place(&rules, 3);
    set_price(&rules, &mut place, "oats", 1);
    set_price(&rules, &mut place, "white_fish", 1);
    for pop in [PEASANT, THIRD] {
        spare(&rules, &mut place, pop, "oats", 4);
        want(&rules, &mut place, pop, "white_fish", 4);
    }
    spare(&rules, &mut place, CLERGY, "white_fish", 4);
    want(&rules, &mut place, CLERGY, "oats", 4);
    settle_the_rest(&rules, &mut place, &["oats", "white_fish"]);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    let house = storehouse(&rules, &mut place);
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[fish] = 4;
    place.buildings[house].stock[fish] = 4;
    assert_eq!(
        daily_market_orders(&rules, &place).unwrap().sell_units[fish],
        4
    );
    let before = total(&rules, &place);
    let first = stock(&rules, &place, PEASANT, "white_fish");
    let third = stock(&rules, &place, THIRD, "white_fish");
    exchange(&rules, &mut place);
    let gained = (stock(&rules, &place, PEASANT, "white_fish") - first)
        + (stock(&rules, &place, THIRD, "white_fish") - third);
    assert_eq!(gained, 4);
    assert_eq!(place.buildings[house].stock[fish], 4);
    assert_eq!(total(&rules, &place), before);
}

#[test]
fn each_owner_can_only_give_its_part_of_a_building() {
    let mut rules = rules();
    let base = rules.goods[good(&rules, "oats")].base_price;
    let other = good(&rules, "white_fish");
    rules.goods[other].base_price = base;
    let mut place = place(&rules, 3);
    for id in ["oats", "white_fish"] {
        set_price(&rules, &mut place, id, 1);
    }
    settle_the_rest(&rules, &mut place, &[]);
    spare(&rules, &mut place, THIRD, "oats", 30);
    want(&rules, &mut place, THIRD, "white_fish", 30);
    want(&rules, &mut place, PEASANT, "oats", 20);
    capacity(&mut rules, &mut place, THIRD, 10_000_000);
    let building = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, building, PEASANT, 2);
    own(&mut place, building, CLERGY, 1);
    let fish = good(&rules, "white_fish");
    let reserve = [PEASANT, CLERGY]
        .into_iter()
        .map(|p| {
            let people = place.pops[p].workers + place.pops[p].dependents;
            food_target_units(&rules, &place.pops[p].kind, people, fish, 60).unwrap()
        })
        .sum::<u128>();
    place.buildings[building].stock[fish] = u64::try_from(reserve).unwrap() + 30;
    settle_the_rest(&rules, &mut place, &[]);
    spare(&rules, &mut place, THIRD, "oats", 30);
    want(&rules, &mut place, THIRD, "white_fish", 30);
    want(&rules, &mut place, PEASANT, "oats", 20);
    let before = total(&rules, &place);
    let buyer = stock(&rules, &place, THIRD, "white_fish");
    exchange(&rules, &mut place);
    assert_eq!(stock(&rules, &place, THIRD, "white_fish"), buyer + 20);
    assert_eq!(
        place.buildings[building].stock[fish],
        u64::try_from(reserve).unwrap() + 10
    );
    assert_eq!(total(&rules, &place), before);
}

#[test]
fn food_below_the_owners_reserve_has_no_tradable_part() {
    let mut rules = rules();
    let mut place = place(&rules, 2);
    for id in ["oats", "white_fish"] {
        set_price(&rules, &mut place, id, 1);
    }
    settle_the_rest(&rules, &mut place, &[]);
    spare(&rules, &mut place, PEASANT, "oats", 4);
    want(&rules, &mut place, PEASANT, "white_fish", 4);
    want(&rules, &mut place, CLERGY, "oats", 4);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    let building = add_building(&rules, &mut place, "monastery", 1);
    own(&mut place, building, CLERGY, 1);
    let fish = good(&rules, "white_fish");
    let people = place.pops[CLERGY].workers + place.pops[CLERGY].dependents;
    let reserve = food_target_units(&rules, &place.pops[CLERGY].kind, people, fish, 60).unwrap();
    place.buildings[building].stock[fish] = u64::try_from(reserve - 1).unwrap();
    spare(&rules, &mut place, CLERGY, "white_fish", 0);
    let before = goods_everywhere(&place);
    exchange(&rules, &mut place);
    assert_eq!(goods_everywhere(&place), before);
}

#[test]
fn a_storehouse_owner_trades_communal_stock_without_touching_pop_accounts() {
    let mut rules = rules();
    // This pre-spoilage account witness uses fish as a keeping trade good.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    let mut place = place(&rules, 2);
    for id in ["oats", "white_fish"] {
        set_price(&rules, &mut place, id, 1);
    }
    settle_the_rest(&rules, &mut place, &[]);
    spare(&rules, &mut place, PEASANT, "oats", 4);
    want(&rules, &mut place, PEASANT, "white_fish", 4);
    want(&rules, &mut place, CLERGY, "oats", 4);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    let house = storehouse(&rules, &mut place);
    own(&mut place, house, CLERGY, 1);
    let fish = good(&rules, "white_fish");
    let people = place.pops[CLERGY].workers + place.pops[CLERGY].dependents;
    let reserve = u64::try_from(
        food_target_units(&rules, &place.pops[CLERGY].kind, people, fish, 60).unwrap(),
    )
    .unwrap();
    // Shared food reduces the personal food target by its owned share.
    place.pops[CLERGY].stock[fish] -= reserve + 15;
    let accounts = place.buildings[house].storehouse_accounts.as_mut().unwrap();
    accounts.pops[CLERGY][fish] = 5;
    accounts.communal[fish] = reserve + 10;
    place.buildings[house].stock[fish] = reserve + 15;
    fill_grain_room_to(&mut rules, &mut place, house, 0);
    // Shared food changes the household's food targets; set the want against
    // the completed fixture so this still exercises the communal payment path.
    want(&rules, &mut place, CLERGY, "oats", 4);
    for room in [true, false] {
        let mut trial_rules = rules.clone();
        let mut trial = place.clone();
        if !room {
            at_its_limit(&mut trial_rules, &trial, CLERGY, "oats");
        }
        let before = total(&trial_rules, &trial);
        let everywhere = goods_everywhere(&trial);
        let oats = stock(&trial_rules, &trial, CLERGY, "oats");
        exchange(&trial_rules, &mut trial);
        let accounts = trial.buildings[house].storehouse_accounts.as_ref().unwrap();
        assert_eq!(accounts.pops[CLERGY][fish], 5);
        if room {
            assert_eq!(accounts.communal[fish], reserve + 6);
            assert_eq!(trial.buildings[house].stock[fish], reserve + 11);
            assert_eq!(stock(&trial_rules, &trial, CLERGY, "oats"), oats + 4);
        } else {
            assert_eq!(goods_everywhere(&trial), everywhere);
        }
        assert_eq!(total(&trial_rules, &trial), before);
    }
}

#[test]
fn both_personal_sources_precede_both_communal_parts() {
    let mut rules = rules();
    let mut place = place(&rules, 2);
    for id in ["oats", "white_fish"] {
        set_price(&rules, &mut place, id, 1);
    }
    settle_the_rest(&rules, &mut place, &[]);
    spare(&rules, &mut place, PEASANT, "oats", 100);
    want(&rules, &mut place, PEASANT, "white_fish", 1);
    spare(&rules, &mut place, CLERGY, "white_fish", 100);
    want(&rules, &mut place, CLERGY, "oats", 1);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    let house = storehouse(&rules, &mut place);
    own(&mut place, house, PEASANT, 1);
    own(&mut place, house, CLERGY, 1);
    for id in ["oats", "white_fish"] {
        let good = good(&rules, id);
        place.buildings[house].stock[good] = 1;
        place.buildings[house]
            .storehouse_accounts
            .as_mut()
            .unwrap()
            .communal[good] = 1;
    }
    spare(&rules, &mut place, PEASANT, "oats", 100);
    want(&rules, &mut place, PEASANT, "white_fish", 1);
    spare(&rules, &mut place, CLERGY, "white_fish", 100);
    want(&rules, &mut place, CLERGY, "oats", 1);
    let before = goods_everywhere(&place);
    let total_before = total(&rules, &place);
    exchange(&rules, &mut place);
    assert_eq!(
        place.pops[PEASANT].stock[good(&rules, "oats")],
        before[PEASANT][good(&rules, "oats")] - 1
    );
    assert_eq!(
        place.pops[PEASANT].stock[good(&rules, "white_fish")],
        before[PEASANT][good(&rules, "white_fish")] + 1
    );
    assert_eq!(
        place.pops[CLERGY].stock[good(&rules, "oats")],
        before[CLERGY][good(&rules, "oats")] + 1
    );
    assert_eq!(
        place.pops[CLERGY].stock[good(&rules, "white_fish")],
        before[CLERGY][good(&rules, "white_fish")] - 1
    );
    assert_eq!(&goods_everywhere(&place)[2..], &before[2..]);
    assert_eq!(total(&rules, &place), total_before);
}

#[test]
fn a_receipt_does_not_spill_into_a_storehouse_or_building() {
    let mut rules = rules();
    // This pre-spoilage account witness uses fish as a keeping trade good.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    let mut place = place(&rules, 2);
    for id in ["oats", "white_fish"] {
        set_price(&rules, &mut place, id, 1);
    }
    settle_the_rest(&rules, &mut place, &[]);
    spare(&rules, &mut place, PEASANT, "oats", 2);
    want(&rules, &mut place, PEASANT, "white_fish", 2);
    want(&rules, &mut place, CLERGY, "oats", 2);
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    let house = storehouse(&rules, &mut place);
    own(&mut place, house, CLERGY, 1);
    let fish = good(&rules, "white_fish");
    let oats = good(&rules, "oats");
    let people = place.pops[CLERGY].workers + place.pops[CLERGY].dependents;
    let reserve = u64::try_from(
        food_target_units(&rules, &place.pops[CLERGY].kind, people, fish, 60).unwrap(),
    )
    .unwrap();
    place.pops[CLERGY].stock[fish] -= reserve + 10;
    place.buildings[house].stock[fish] = reserve + 10;
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[fish] = reserve + 10;
    want(&rules, &mut place, CLERGY, "oats", 2);
    rules.goods[oats].pop_limit_milli = (place.pops[CLERGY].stock[oats] + 1) * 1000 / people;
    let before = total(&rules, &place);
    let monk_oats = place.pops[CLERGY].stock[oats];
    exchange(&rules, &mut place);
    assert_eq!(place.pops[CLERGY].stock[oats], monk_oats + 1);
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.communal[fish], reserve + 9);
    assert_eq!(accounts.communal[oats], 0);
    assert_eq!(accounts.pops[CLERGY][oats], 0);
    assert_eq!(place.buildings[house].stock[oats], 0);
    assert_eq!(total(&rules, &place), before);
}

// ---------------------------------------------------------------- rules 1 to 3: spare, want and the orders

#[test]
fn spare_and_want_are_the_holding_above_the_target_and_the_target_less_the_holding() {
    let rules = rules();
    let mut place = place(&rules, 2);
    let oats_target = target(&rules, &place, PEASANT, "oats");
    assert!(oats_target > 20);
    spare(&rules, &mut place, PEASANT, "oats", 20);
    assert_eq!(position(&rules, &place, PEASANT, "oats"), (20, 0));
    want(&rules, &mut place, PEASANT, "oats", 7);
    assert_eq!(position(&rules, &place, PEASANT, "oats"), (0, 7));
    place.pops[PEASANT].stock[good(&rules, "oats")] = oats_target;
    assert_eq!(position(&rules, &place, PEASANT, "oats"), (0, 0));
}

#[test]
fn a_good_with_no_hunger_value_can_be_spare_and_one_with_no_target_is_all_spare() {
    let rules = rules();
    let mut place = place(&rules, 2);
    // Herbs have no hunger value and a comfort target; wool has no target at all.
    assert!(target(&rules, &place, PEASANT, "herbs") > 3);
    spare(&rules, &mut place, PEASANT, "herbs", 3);
    assert_eq!(position(&rules, &place, PEASANT, "herbs"), (3, 0));
    assert_eq!(target(&rules, &place, PEASANT, "wool"), 0);
    place.pops[PEASANT].stock[good(&rules, "wool")] = 9;
    assert_eq!(position(&rules, &place, PEASANT, "wool"), (9, 0));
}

#[test]
fn a_store_and_an_account_together_are_the_holding() {
    let rules = rules();
    let mut place = place(&rules, 2);
    let house = add_building(&rules, &mut place, "storehouse", 1);
    place.buildings[house].method_levels = vec![1, 1, 1];
    place.buildings[house].storehouse_accounts = Some(StorehouseAccounts {
        pops: vec![vec![0; rules.goods.len()]; 2],
        communal: vec![0; rules.goods.len()],
    });
    let oats = good(&rules, "oats");
    let goal = target(&rules, &place, PEASANT, "oats");
    place.pops[PEASANT].stock[oats] = goal - 5;
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .pops[PEASANT][oats] = 12;
    place.buildings[house].stock[oats] = 12;
    assert_eq!(position(&rules, &place, PEASANT, "oats"), (7, 0));
}

#[test]
fn a_spare_wool_sell_order_does_not_fund_another_pops_oats() {
    let rules = rules();
    let mut place = place(&rules, 2);
    settle_the_rest(&rules, &mut place, &["wool", "oats"]);
    place.pops[PEASANT].stock[good(&rules, "wool")] = 1;
    spare(&rules, &mut place, PEASANT, "oats", 8);
    want(&rules, &mut place, CLERGY, "oats", 5);
    let orders = daily_market_orders(&rules, &place).unwrap();
    let wool = good(&rules, "wool");
    let oats = good(&rules, "oats");
    assert_eq!(orders.sell_units[wool], 1);
    assert_eq!(orders.buy_units[wool], 0);
    // The monks have no surplus of their own, so their oats shortfall is unfunded.
    assert_eq!(orders.sell_units[oats], 8);
    assert_eq!(orders.buy_units[oats], 0);
    // Herbs, held at the target by both: no order either way.
    let herbs = good(&rules, "herbs");
    assert_eq!((orders.sell_units[herbs], orders.buy_units[herbs]), (0, 0));
}

// ---------------------------------------------------------------- rules 1 to 3: place pool

#[test]
fn place_pool_uses_units_even_when_method_count_changes() {
    let rules = shipped();
    let mut place = place(&rules, 2);
    let farm = add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].units = 7;
    own(&mut place, farm, PEASANT, 1);
    assert_eq!(
        PlacePool::for_place(&rules, &place),
        PlacePool {
            volume_ml: 420_000,
            weight_g: 420_000,
        }
    );
    place.buildings[farm].levels = 0;
    assert_eq!(
        PlacePool::for_place(&rules, &place),
        PlacePool {
            volume_ml: 420_000,
            weight_g: 420_000,
        }
    );
}

// ---------------------------------------------------------------- nothing else changes

#[test]
fn no_swap_no_goods_move_and_the_day_is_todays_day() {
    // One pop that holds a pound of wool above its target (none), where nobody wants wool: no stock moves.
    let mut rules = rules();
    let mut place = place(&rules, 1);
    place.pops[PEASANT].stock[good(&rules, "wool")] = 1;
    capacity(&mut rules, &mut place, PEASANT, 1_000_000);
    let before = place.clone();
    exchange(&rules, &mut place);
    assert_eq!(place, before);
}

#[test]
fn the_price_step_sees_a_pops_spare_wool_as_a_sell_order() {
    let rules = rules();
    let mut place = place(&rules, 1);
    let wool = good(&rules, "wool");
    place.pops[PEASANT].stock[wool] = 1;
    place.prices_milli[wool] = 40_000;
    let mut state = EconomyState {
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
    update_daily_prices(&rules, &mut state).unwrap();
    assert_eq!(
        state.places[0]
            .last_market_orders
            .as_ref()
            .unwrap()
            .sell_units[wool],
        1
    );
}

#[test]
fn the_position_type_is_plain_data() {
    let found = Position { spare: 3, want: 0 };
    assert_eq!(found, Position { spare: 3, want: 0 });
}
