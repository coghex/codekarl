//! Capacity rules, allowance, pool accounting and bounded search.

use super::*;

/// Copies a directory tree: the rules sit beside the files they name.
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn the_loss_limit_loads_from_0_to_1000_per_mille_and_a_larger_one_is_refused() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game");
    let directory = std::env::temp_dir().join(format!("ck-loss-limit-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    // The rules sit beside the files they name: copy the shipped data and edit the one number.
    copy_tree(&source, &directory);
    let text = fs::read_to_string(source.join("economy.toml")).unwrap();
    let load = |value: u32| {
        let edited = text.replacen(
            "swap_loss_limit_pm = 100",
            &format!("swap_loss_limit_pm = {value}"),
            1,
        );
        assert!(edited.contains(&format!("swap_loss_limit_pm = {value}")));
        fs::write(directory.join("economy.toml"), edited).unwrap();
        Rules::load(directory.join("economy.toml"))
    };
    assert_eq!(load(0).unwrap().swap_loss_limit_pm, 0);
    assert_eq!(load(1000).unwrap().swap_loss_limit_pm, 1000);
    let message = load(1001).unwrap_err().to_string();
    assert!(message.contains("swap_loss_limit_pm"), "{message}");
    fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_building_type_with_no_number_gives_none_and_the_shipped_numbers_are_the_proposal() {
    let rules = shipped();
    let numbers = |id: &str| {
        let def = rules.buildings.iter().find(|item| item.id == id).unwrap();
        (
            def.market_capacity_ml_per_unit,
            def.market_capacity_g_per_unit,
        )
    };
    assert_eq!(numbers("farm"), (60_000, 60_000));
    assert_eq!(numbers("monastery"), (120_000, 120_000));
    assert_eq!(numbers("nunnery"), (120_000, 120_000));
    assert_eq!(numbers("demesne"), (120_000, 120_000));
    assert_eq!(numbers("storehouse"), (0, 0));
    assert_eq!(rules.swap_loss_limit_pm, 100);
    let mut place = place(&rules, 2);
    let house = add_building(&rules, &mut place, "storehouse", 4);
    own(&mut place, house, PEASANT, 1);
    assert_eq!(
        PlacePool::for_place(&rules, &place),
        PlacePool {
            volume_ml: 0,
            weight_g: 0,
        }
    );
}

#[test]
fn yesterdays_unused_capacity_is_not_there_today() {
    let (mut rules, mut place) = example_a(PEASANT, 1_000_000);
    exchange(&rules, &mut place);
    // The pool is worked out afresh from the buildings each noon.
    assert_eq!(
        PlacePool::for_place(&rules, &place),
        PlacePool {
            volume_ml: 1_000_000,
            weight_g: 1_000_000,
        }
    );
    let farm = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    farm.market_capacity_ml_per_unit = 600;
    farm.market_capacity_g_per_unit = 600;
    assert_eq!(
        PlacePool::for_place(&rules, &place),
        PlacePool {
            volume_ml: 600,
            weight_g: 600,
        }
    );
}

#[test]
fn b1_equal_prices_ten_for_ten() {
    let mut rules = rules();
    let oats = good(&rules, "oats");
    let barley = good(&rules, "barley");
    rules.goods[barley].base_price = rules.goods[oats].base_price;
    let mut place = place(&rules, 2);
    set_price(&rules, &mut place, "oats", 50);
    set_price(&rules, &mut place, "barley", 50);
    spare(&rules, &mut place, PEASANT, "oats", 10);
    want(&rules, &mut place, PEASANT, "barley", 10);
    spare(&rules, &mut place, CLERGY, "barley", 10);
    want(&rules, &mut place, CLERGY, "oats", 10);
    settle_the_rest(&rules, &mut place, &["oats", "barley"]);
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    exchange(&rules, &mut place);
    assert_eq!(position(&rules, &place, PEASANT, "oats"), (0, 0));
    assert_eq!(position(&rules, &place, PEASANT, "barley"), (0, 0));
    assert_eq!(position(&rules, &place, CLERGY, "oats"), (0, 0));
    assert_eq!(position(&rules, &place, CLERGY, "barley"), (0, 0));
}

#[test]
fn b4_nobody_wants_it_no_swap() {
    let mut rules = rules();
    let mut place = place(&rules, 2);
    spare(&rules, &mut place, PEASANT, "honey", 10);
    want(&rules, &mut place, PEASANT, "oats", 4);
    spare(&rules, &mut place, CLERGY, "oats", 10);
    // Nobody wants honey: the monks are at their target for it.
    settle_the_rest(&rules, &mut place, &["oats", "honey"]);
    place.pops[CLERGY].stock[good(&rules, "honey")] = target(&rules, &place, CLERGY, "honey");
    capacity(&mut rules, &mut place, PEASANT, 10_000_000);
    let before = goods_everywhere(&place);
    exchange(&rules, &mut place);
    assert_eq!(goods_everywhere(&place), before);
}

#[test]
fn a_swap_not_the_peasants_alone_but_the_other_pop_starts_when_it_is_first_in_the_order() {
    // As A, with the monks first in the order: the monks start for oats. They receive 6 bushels (606) and give the fewest pounds
    // worth that, 21 (630): 21 lb for 6 bushels. The loss, 24, is the monks'.
    let (rules, mut place) = example_a(CLERGY, 1_000_000);
    exchange(&rules, &mut place);
    assert_eq!(position(&rules, &place, CLERGY, "oats"), (0, 0));
    assert_eq!(position(&rules, &place, CLERGY, "white_fish"), (4, 0));
    assert_eq!(position(&rules, &place, PEASANT, "oats"), (14, 0));
    assert_eq!(position(&rules, &place, PEASANT, "white_fish"), (0, 19));
}

#[test]
fn place_pool_serves_every_pop_and_zero_pool_stops_sales() {
    let (rules, mut place) = example_a(CLERGY, 1_000_000);
    let before_monks = place.pops[CLERGY].stock.clone();
    exchange(&rules, &mut place);
    assert_ne!(place.pops[CLERGY].stock, before_monks);
    // With no pool anywhere nothing moves.
    let (rules2, mut place2) = example_a(PEASANT, 0);
    let before = goods_everywhere(&place2);
    exchange(&rules2, &mut place2);
    assert_eq!(goods_everywhere(&place2), before);
}

#[test]
fn a_swap_never_makes_or_loses_a_unit() {
    for ml in [0, 50_000, 120_000, 230_000, 1_000_000] {
        let (rules, mut place) = example_a(PEASANT, ml);
        let before = total(&rules, &place);
        exchange(&rules, &mut place);
        assert_eq!(total(&rules, &place), before, "capacity {ml}");
    }
}

#[test]
fn the_allowance_of_a_valid_building_never_stops_the_day() {
    let mut rules = rules();
    let mut place = place(&rules, 2);
    let building = add_building(&rules, &mut place, "farm", 4);
    own(&mut place, building, PEASANT, 1);
    own(&mut place, building, CLERGY, 1);
    let farm = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    farm.market_capacity_ml_per_unit = 1 << 62;
    farm.market_capacity_g_per_unit = 1 << 62;
    assert_eq!(
        PlacePool::for_place(&rules, &place),
        PlacePool {
            volume_ml: 1 << 64,
            weight_g: 1 << 64,
        }
    );
    let building = &mut place.buildings[building];
    building.levels = u32::MAX;
    building.units = u32::MAX;
    let farm = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    farm.market_capacity_ml_per_unit = u64::MAX;
    farm.market_capacity_g_per_unit = u64::MAX;
    let whole = u128::from(u32::MAX) * u128::from(u64::MAX);
    assert_eq!(
        PlacePool::for_place(&rules, &place),
        PlacePool {
            volume_ml: whole,
            weight_g: whole,
        }
    );
}

#[test]
fn the_wide_shares_are_the_narrow_ones_where_both_fit() {
    for (total, weights) in [
        (7_u64, vec![1_u64, 1, 1]),
        (0, vec![1, 2]),
        (1_000_003, vec![3, 0, 5, 9]),
        (u64::MAX, vec![u64::MAX, 1]),
        (12, vec![0, 0]),
    ] {
        let narrow = largest_remainder(total, &weights).unwrap();
        let wide = ownership_shares::wide_shares(u128::from(total), &weights).unwrap();
        assert_eq!(
            wide,
            narrow.iter().map(|&v| u128::from(v)).collect::<Vec<_>>()
        );
    }
}

// ---------------------------------------------------------------- the search is bounded; the allowance is spent

#[test]
fn a_huge_want_and_spare_with_a_small_allowance_is_one_for_one_at_once() {
    // Equal prices, one bushel of oats to pay with, and fish wanted and spared by the billion, with the 50 litres of a farm level: a
    // pound of fish takes a litre, a bushel 35, so the only pair is one bushel for one pound. The search starts from what can be
    // carried, not from the whole of the want.
    let mut rules = rules();
    // Keep the billion-unit deficit that this bounded-search fixture measures.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    let mut place = place(&rules, 2);
    for pop in &mut place.pops {
        pop.workers = 100_000_000;
        pop.dependents = 0;
        pop.cells = population::Population::opening(pop.workers, 0, false);
    }
    set_price(&rules, &mut place, "oats", 100);
    set_price(&rules, &mut place, "white_fish", 100);
    spare(&rules, &mut place, PEASANT, "oats", 1);
    want(&rules, &mut place, PEASANT, "white_fish", 8_000_000_000);
    spare(&rules, &mut place, CLERGY, "white_fish", 8_000_000_000);
    want(&rules, &mut place, CLERGY, "oats", 1);
    settle_the_rest(&rules, &mut place, &["oats", "white_fish"]);
    capacity(&mut rules, &mut place, PEASANT, 50_000);
    exchange(&rules, &mut place);
    assert_eq!(position(&rules, &place, PEASANT, "oats"), (0, 0));
    assert_eq!(
        position(&rules, &place, PEASANT, "white_fish"),
        (0, 7_999_999_999)
    );
    assert_eq!(position(&rules, &place, CLERGY, "oats"), (0, 0));
    assert_eq!(
        position(&rules, &place, CLERGY, "white_fish"),
        (7_999_999_999, 0)
    );
}

#[test]
fn a_partner_is_not_charged_and_keeps_its_own_allowance_for_its_own_turn() {
    // The first pop's swap with the second uses the first's 216 litres and none of the second's 36, which the second then spends
    // in its own turn on a swap of one bushel of barley for one pound of fish (35 + 1).
    let mut rules = rules();
    let base = rules.goods[good(&rules, "oats")].base_price;
    let index = good(&rules, "white_fish");
    rules.goods[index].base_price = base;
    let index = good(&rules, "barley");
    rules.goods[index].base_price = base;
    let mut place = place(&rules, 3);
    for id in ["oats", "barley", "white_fish"] {
        set_price(&rules, &mut place, id, 100);
    }
    spare(&rules, &mut place, PEASANT, "oats", 6);
    want(&rules, &mut place, PEASANT, "white_fish", 6);
    spare(&rules, &mut place, CLERGY, "white_fish", 7);
    want(&rules, &mut place, CLERGY, "oats", 6);
    want(&rules, &mut place, CLERGY, "barley", 1);
    spare(&rules, &mut place, THIRD, "barley", 1);
    want(&rules, &mut place, THIRD, "white_fish", 1);
    settle_the_rest(&rules, &mut place, &["oats", "barley", "white_fish"]);
    place.pops[PEASANT].stock[good(&rules, "barley")] = target(&rules, &place, PEASANT, "barley");
    place.pops[THIRD].stock[good(&rules, "oats")] = target(&rules, &place, THIRD, "oats");
    capacity(&mut rules, &mut place, PEASANT, 216_000);
    capacity(&mut rules, &mut place, CLERGY, 36_000);
    exchange(&rules, &mut place);
    assert_eq!(position(&rules, &place, PEASANT, "white_fish"), (0, 0));
    assert_eq!(position(&rules, &place, CLERGY, "oats"), (0, 0));
    assert_eq!(position(&rules, &place, CLERGY, "barley"), (0, 0));
    assert_eq!(position(&rules, &place, THIRD, "white_fish"), (0, 0));
    assert_eq!(position(&rules, &place, THIRD, "barley"), (0, 0));
    assert_eq!(position(&rules, &place, CLERGY, "white_fish"), (0, 0));
}

#[test]
fn the_noon_step_runs_with_the_largest_building_allowance_the_rules_accept() {
    // Two to the sixty-second ml a level is a valid number (a TOML integer): it must not stop the day at noon, whatever the levels.
    let mut rules = hunger_rules();
    for item in &mut rules.buildings {
        item.market_capacity_ml_per_unit = 1 << 62;
    }
    rules.validate("rules").unwrap();
    let mut state = fort(&rules);
    for building in &mut state.places[0].buildings {
        building.levels = 4;
    }
    let day = on(1, 2);
    let ledger = run_daily_economy_with_context(
        &rules,
        &mut state,
        day,
        &BTreeMap::new(),
        &BTreeMap::from([("fort".to_owned(), 30)]),
        &BTreeMap::new(),
    );
    assert!(ledger.is_ok(), "{:?}", ledger.err());
}
