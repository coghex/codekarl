//! Visiting traders, funded books and market positions.

use crate::TradeOrders as _;
use ck_sim::Canonical;

use std::collections::BTreeMap;

use super::*;

use crate::expedition_tests::{at, hours, the_plan, tick, two_places};

use crate::swap_tests::{PEASANT, good, herd_rules, spare};

// These tests isolate funding and ownership from structural-material rows.
fn no_structural_materials(rules: &mut Rules) {
    for cost in rules.building_costs.get_mut("farm").unwrap().values_mut() {
        *cost = crate::BuildingCost {
            work_days: 1,
            ..crate::BuildingCost::default()
        };
    }
}

#[test]
fn ck454_price_and_exchange_books_share_partly_funded_building_salt() {
    use crate::swap_tests::{add_building, own};
    let mut rules = herd_rules();
    no_structural_materials(&mut rules);
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    farm.methods[method].recipes[0].work_milli = 366_000;
    farm.methods[method].recipes[0].extra_inputs[0]
        .quantity
        .numerator = 2000;
    farm.methods[method].recipes[0].extra_inputs[0]
        .quantity
        .denominator = 1;
    let salt = good(&rules, "sea_salt");
    let hardwood = good(&rules, "hardwood");
    rules.goods[hardwood].base_price = 15;
    let mut place = crate::swap_tests::place(&rules, 1);
    let building = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, building, 0, 1);
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 7300;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].cells = crate::population::Population::default();
    place.buildings[building].units = 100;
    place.buildings[building].method_levels[method] = 1;
    place.buildings[building]
        .level_records
        .push(crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            None,
            13,
        ));
    place.buildings[building]
        .recipe_state
        .pantry_milli
        .insert("cow_milk".into(), 2500);
    place.buildings[building]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 1000);
    // Iron covers upkeep; one spare load funds one salt unit.
    place.buildings[building].stock[good(&rules, "iron_tools")] = 3;
    place.buildings[building].stock[hardwood] = 1;
    let orders = crate::daily_market_orders(&rules, &place).unwrap();
    let book = Book::new(&rules, &place, &place.prices_milli).unwrap();
    let row = book.funded.as_ref().unwrap()[0]
        .iter()
        .find(|row| {
            row.destination
                == crate::budget::Destination::BuildingInput {
                    building,
                    good: salt,
                }
        })
        .unwrap();
    assert_eq!(
        (row.units, row.funded, row.funded_value),
        (2, 1, 15_000),
        "rows: {:?}",
        book.funded
    );
    assert_eq!(orders.buy_units[salt], 1);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows funding, market routing, upkeep and reload."
)]
fn ck499_full_storehouse_buys_and_uses_communal_upkeep() {
    let mut rules = crate::fixtures::rules();
    let house_kind = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "storehouse")
        .unwrap();
    house_kind.market_capacity_ml_per_unit = 1_000_000_000;
    house_kind.market_capacity_g_per_unit = 1_000_000_000;
    let oats = good(&rules, "oats");
    let barley = good(&rules, "barley");
    let straw = good(&rules, "straw");
    let iron = good(&rules, "iron_tools");
    let mut place = crate::fixtures::place(&rules, 2);
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    place.buildings[house].method_levels = vec![1, 0, 0];
    place.buildings[house].units = 1;
    crate::swap_tests::own(&mut place, house, 0, 1);
    for good in [barley, straw, iron] {
        place.prices_milli[good] = 1000;
    }
    crate::fixtures::settle_the_rest(&rules, &mut place, &["barley", "straw", "iron_tools"]);
    spare(&rules, &mut place, 0, "barley", 10_000);
    spare(&rules, &mut place, 1, "straw", 1000);
    spare(&rules, &mut place, 1, "iron_tools", 1000);
    place.pops[1].stock[barley] = 0;
    let full_oats = 36_000_000_u64.div_ceil(rules.goods[oats].volume_ml);
    crate::swap_tests::account(&mut place, house, 0, oats, full_oats / 2);
    let communal = full_oats - full_oats / 2;
    place.buildings[house]
        .storehouse_accounts
        .as_mut()
        .unwrap()
        .communal[oats] = communal;
    place.buildings[house].stock[oats] += communal;
    assert!(volume_used(&rules, &place.buildings[house].stock, Some(0)).unwrap() >= 36_000_000);
    assert_eq!(&place.buildings[house].method_levels[1..], &[0, 0]);
    let before = place.buildings[house]
        .storehouse_accounts
        .as_ref()
        .unwrap()
        .pops
        .clone();
    let locks = crate::contracts::PlaceEstateLocks::default();
    let snapshot = PlaceMarketSnapshot::new(&rules, &place, None, &locks).unwrap();
    for good in [straw, iron] {
        let funded: u128 = snapshot.funded_orders()[0]
            .iter()
            .filter(|row| {
                row.destination
                    == crate::budget::Destination::BuildingInput {
                        building: house,
                        good,
                    }
            })
            .map(|row| row.funded)
            .sum();
        assert!(
            funded > 0,
            "unfunded building good {}",
            rules.goods[good].id
        );
    }
    let prices = place.prices_milli.clone();
    let mut state = crate::fixtures::world(vec![place]);
    let result = crate::market::run_noon_market_traced(
        &rules,
        &mut state,
        std::slice::from_ref(&prices),
        &BTreeMap::new(),
        0,
        None,
    )
    .unwrap();
    assert!(!result.trace.is_empty());
    let accounts = state.places[0].buildings[house]
        .storehouse_accounts
        .as_ref()
        .unwrap();
    assert!(accounts.communal[straw] > 0 && accounts.communal[iron] > 0);
    assert_eq!(accounts.communal[oats], communal);
    assert_eq!(accounts.pops, before);
    let paid = crate::building_condition::prepare_place_structural_upkeep(
        &rules,
        &mut state.places[0],
        &crate::contracts::ContractBook::default(),
        &prices,
    )
    .unwrap();
    assert!(paid.opened[straw] > 0 && paid.opened[iron] > 0);
    let restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let accounts = restored.places[0].buildings[house]
        .storehouse_accounts
        .as_ref()
        .unwrap();
    assert_eq!(accounts.pops, before);
    assert_eq!(accounts.communal[oats], communal);
    assert_eq!(
        accounts,
        state.places[0].buildings[house]
            .storehouse_accounts
            .as_ref()
            .unwrap()
    );
}

#[test]
fn ck454_building_input_snapshots_do_not_pool_two_owners_budgets() {
    use crate::swap_tests::{add_building, own};
    let mut rules = herd_rules();
    no_structural_materials(&mut rules);
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    farm.methods[method].recipes[0].work_milli = 366_000;
    farm.methods[method].recipes[0].extra_inputs.clear();
    let feathers = good(&rules, "feathers");
    let hardwood = good(&rules, "iron_tools");
    rules.goods[hardwood].base_price = 10;
    rules.goods[feathers].base_price = 1;
    let mut place = crate::swap_tests::place(&rules, 2);
    let building = add_building(&rules, &mut place, "farm", 1);
    for owner in 0..2 {
        own(&mut place, building, owner, 1);
        let pop = &mut place.pops[owner];
        pop.stock.fill(0);
        pop.stock[feathers] = 5;
        pop.workers = 1;
        pop.dependents = 0;
        pop.cells = crate::population::Population::default();
        pop.consumption.hearth_milli = 7300;
    }
    place.buildings[building].units = 100;
    place.buildings[building].method_levels[method] = 1;
    place.buildings[building]
        .level_records
        .push(crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            None,
            13,
        ));
    place.buildings[building]
        .recipe_state
        .pantry_milli
        .insert("cow_milk".into(), 1_000_000);
    place.buildings[building]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 1_000_000);
    let snapshots = |place: &PlaceState| {
        let orders = crate::daily_market_orders(&rules, place).unwrap();
        let book = Book::new(&rules, place, &place.prices_milli).unwrap();
        let rows = book.funded.unwrap();
        let funded: Vec<_> = rows
            .iter()
            .map(|items| {
                items
                    .iter()
                    .filter(|row| {
                        row.destination
                            == crate::budget::Destination::BuildingInput {
                                building,
                                good: hardwood,
                            }
                    })
                    .map(|row| row.funded)
                    .sum::<u128>()
            })
            .collect();
        (orders.buy_units[hardwood], funded)
    };
    assert_eq!(snapshots(&place), (0, vec![0, 0]));
    place.pops[1].stock[feathers] = 12;
    assert_eq!(snapshots(&place), (1, vec![0, 1]));
}

#[test]
fn ck454_herd_and_input_share_the_same_tier_at_both_snapshots() {
    use crate::swap_tests::{add_building, cattle_farm, own};
    let mut rules = herd_rules();
    no_structural_materials(&mut rules);
    let cattle = good(&rules, "cattle");
    let hardwood = good(&rules, "iron_tools");
    let feathers = good(&rules, "feathers");
    rules.goods[cattle].base_price = 10;
    rules.goods[hardwood].base_price = 10;
    rules.goods[feathers].base_price = 1;
    let farm = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap();
    let method = farm
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    farm.methods[method].recipes[0].work_milli = 366_000;
    farm.methods[method].recipes[0].extra_inputs.clear();
    let mut place = crate::swap_tests::place(&rules, 1);
    let herd = cattle_farm(&rules, &mut place, 6, &[(0, 1)]);
    // The herd's own annual tools are supplied; the other building is the bidder.
    place.buildings[herd].stock[hardwood] = 11;
    let building = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, building, 0, 1);
    place.pops[0].stock.fill(0);
    place.pops[0].stock[feathers] = 10;
    place.pops[0].workers = 1;
    place.pops[0].dependents = 0;
    place.pops[0].cells = crate::population::Population::default();
    place.pops[0].consumption.hearth_milli = 7300;
    place.buildings[building].units = 5;
    place.buildings[building].method_levels[method] = 1;
    place.buildings[building]
        .level_records
        .push(crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            None,
            13,
        ));
    place.buildings[building]
        .recipe_state
        .pantry_milli
        .insert("cow_milk".into(), 1_000_000);
    place.buildings[building]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 1_000_000);
    place.buildings[herd]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 1_000_000);
    let snapshots = |place: &PlaceState| {
        let orders = crate::daily_market_orders(&rules, place).unwrap();
        let book = Book::new(&rules, place, &place.prices_milli).unwrap();
        let rows = &book.funded.as_ref().unwrap()[0];
        let funded = |destination| {
            rows.iter()
                .filter(|row| row.destination == destination)
                .map(|row| row.funded)
                .sum::<u128>()
        };
        (
            orders.buy_units[cattle],
            orders.buy_units[hardwood],
            funded(crate::budget::Destination::Herd {
                building: herd,
                species: 0,
                good: cattle,
            }),
            funded(crate::budget::Destination::BuildingInput {
                building,
                good: hardwood,
            }),
        )
    };
    assert_eq!(snapshots(&place), (0, 0, 0, 0));
    place.pops[0].stock[feathers] = 20;
    assert_eq!(snapshots(&place), (1, 1, 1, 1));
}

#[test]
fn ck462_price_and_exchange_books_share_a_funded_trial() {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 1);
    let fish = good(&rules, "white_fish");
    let wool = good(&rules, "wool");
    place.pops[0].stock[wool] = 1_000_000;
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut culture = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    culture[fish].known = false;
    let cultures = BTreeMap::from([(place.pops[0].culture.clone(), culture)]);
    let mut present = vec![false; rules.goods.len()];
    present[fish] = true;
    let taste = crate::TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: None,
    };
    let price_orders = crate::daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
    let book =
        Book::new_with_taste(&rules, &place, &place.prices_milli, &[], Some(&taste)).unwrap();
    let funded = book.funded.as_ref().unwrap()[0].iter().filter(|row| matches!(row.destination, crate::budget::Destination::Household(good) if good == fish)).map(|row| row.funded).sum::<u128>();
    assert!(funded > 0);
    assert_eq!(price_orders.buy_units[fish], funded);
    assert_eq!(
        book.target[0][fish],
        crate::live_food_targets_cultured(
            &rules,
            &place,
            0,
            &cultures[&place.pops[0].culture],
            &present
        )
        .unwrap()[fish]
    );
}

#[test]
fn ck462_chooser_books_use_saved_day_presence_for_trials() {
    let rules = crate::fixtures::rules();
    let fish = good(&rules, "white_fish");
    let wool = good(&rules, "wool");
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.stock[fish] = 0;
        pop.stock[wool] = 1_000_000;
    }
    let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut entries = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    entries[fish].known = false;
    let cultures = BTreeMap::from([(place.pops[0].culture.clone(), entries)]);
    let mut present = vec![false; rules.goods.len()];
    let wanted = vec![true; rules.goods.len()];
    let base = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    place
        .market
        .snapshot(&present, &wanted, &base, 365)
        .unwrap();
    let day = place.market.day_presence(rules.goods.len()).unwrap();
    let taste = crate::TasteSnapshot {
        cultures: &cultures,
        present: &day,
        latitude_e4: None,
    };
    assert_eq!(
        place_totals_with_taste(&rules, &place, Some(&taste))
            .unwrap()
            .0[fish],
        0
    );
    assert_eq!(
        trader_view_with_taste(&rules, &place, 0, Some(&taste))
            .unwrap()
            .deficit[fish],
        0
    );
    assert_eq!(
        market_claims_of_others_with_taste(&rules, &place, 0, Some(&taste)).unwrap()[fish],
        0
    );
    present[fish] = true;
    place.market.enter_present(&present, &base).unwrap();
    let saved = place.market.to_bytes().unwrap();
    place.market = crate::good_market::Market::from_bytes(&saved).unwrap();
    assert!(!place.market.day_presence(rules.goods.len()).unwrap()[fish]);
    place
        .market
        .snapshot(&present, &wanted, &base, 365)
        .unwrap();
    let day = place.market.day_presence(rules.goods.len()).unwrap();
    let taste = crate::TasteSnapshot {
        cultures: &cultures,
        present: &day,
        latitude_e4: None,
    };
    assert!(
        place_totals_with_taste(&rules, &place, Some(&taste))
            .unwrap()
            .0[fish]
            > 0
    );
    assert!(
        trader_view_with_taste(&rules, &place, 0, Some(&taste))
            .unwrap()
            .deficit[fish]
            > 0
    );
    assert!(market_claims_of_others_with_taste(&rules, &place, 0, Some(&taste)).unwrap()[fish] > 0);
}

#[test]
fn ck462_whole_food_trials_agree_at_both_market_snapshots() {
    let mut rules = crate::fixtures::rules();
    let oats = good(&rules, "oats");
    let fish = good(&rules, "white_fish");
    let wool = good(&rules, "wool");
    rules.goods[oats].kcal = 100;
    rules.goods[fish].kcal = 100;
    rules.food_energy.weaned_kcal = 1000;
    rules.food_energy.nursing_kcal = 1000;
    rules.food_energy.forecast_days = 1;
    rules.food_energy.target_min_days = 1;
    rules.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([("oats".into(), 600), ("white_fish".into(), 400)]),
    );
    let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut entries = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    entries[fish].known = false;
    for (held, expected_oats) in [(0, 9), (3, 6)] {
        let mut place = crate::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        pop.workers = 0;
        pop.dependents = 1;
        pop.cells = crate::population::Population::default();
        pop.cells.women.infants = 1;
        pop.consumption.luxuries_pm = 1000;
        pop.stock.fill(0);
        pop.stock[oats] = held;
        pop.stock[wool] = 1_000_000;
        let cultures = BTreeMap::from([(pop.culture.clone(), entries.clone())]);
        let mut present = vec![false; rules.goods.len()];
        present[fish] = true;
        let taste = crate::TasteSnapshot {
            cultures: &cultures,
            present: &present,
            latitude_e4: None,
        };
        let orders = crate::daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
        let book =
            Book::new_with_taste(&rules, &place, &place.prices_milli, &[], Some(&taste)).unwrap();
        assert_eq!(
            (orders.buy_units[oats], orders.buy_units[fish]),
            (expected_oats, 1)
        );
        assert_eq!(
            (book.position(0, oats).want, book.position(0, fish).want),
            (expected_oats, 1)
        );
    }
}

#[test]
fn class_food_and_trial_share_one_room_at_both_market_snapshots() {
    let mut rules = crate::fixtures::rules();
    let dairy = good(&rules, "buttermilk");
    let fish = good(&rules, "white_fish");
    let wool = good(&rules, "wool");
    rules.goods[dairy].kcal = 100;
    rules.goods[fish].kcal = 100;
    rules.food_energy.weaned_kcal = 1000;
    rules.food_energy.nursing_kcal = 1000;
    rules.food_energy.forecast_days = 1;
    rules.food_energy.target_min_days = 1;
    rules.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([("dairy".into(), 600), ("white_fish".into(), 400)]),
    );
    let mut place = crate::fixtures::place(&rules, 1);
    let pop = &mut place.pops[0];
    pop.workers = 0;
    pop.dependents = 1;
    pop.cells = crate::population::Population::default();
    pop.cells.women.infants = 1;
    pop.consumption.luxuries_pm = 1000;
    pop.stock.fill(0);
    pop.stock[wool] = 1_000_000;
    let ids = rules
        .goods
        .iter()
        .map(|good| good.id.clone())
        .collect::<Vec<_>>();
    let mut entries = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    for (index, good) in rules.goods.iter().enumerate() {
        if good.category_supplied("dairy", 1) > 0 {
            entries[index].known = index == dairy;
        }
    }
    entries[fish].known = false;
    let cultures = BTreeMap::from([(pop.culture.clone(), entries)]);
    let mut present = vec![false; rules.goods.len()];
    present[fish] = true;
    let taste = crate::TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: None,
    };
    let orders = crate::daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
    let book =
        Book::new_with_taste(&rules, &place, &place.prices_milli, &[], Some(&taste)).unwrap();
    assert_eq!((orders.buy_units[dairy], orders.buy_units[fish]), (9, 1));
    assert_eq!(
        (book.position(0, dairy).want, book.position(0, fish).want),
        (9, 1)
    );
}

#[test]
fn overlapping_diet_entries_place_one_trial_in_both_market_books() {
    let mut rules = crate::fixtures::rules();
    let cow = good(&rules, "cow_milk");
    let wool = good(&rules, "wool");
    rules.food_energy.weaned_kcal = 10_000;
    rules.food_energy.nursing_kcal = 10_000;
    rules.food_energy.forecast_days = 1;
    rules.food_energy.target_min_days = 1;
    rules.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([
            ("oats".into(), 600),
            ("cow_milk".into(), 100),
            ("milk".into(), 100),
            ("dairy".into(), 200),
        ]),
    );
    let ids = rules
        .goods
        .iter()
        .map(|good| good.id.clone())
        .collect::<Vec<_>>();
    let mut entries = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    entries[cow].known = false;
    for held in [0, 1] {
        let mut place = crate::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        pop.workers = 0;
        pop.dependents = 1;
        pop.cells = crate::population::Population::default();
        pop.cells.women.infants = 1;
        pop.consumption.luxuries_pm = 1000;
        pop.stock.fill(0);
        pop.stock[cow] = held;
        pop.stock[wool] = 1_000_000;
        let cultures = BTreeMap::from([(pop.culture.clone(), entries.clone())]);
        let mut present = vec![false; rules.goods.len()];
        present[cow] = true;
        let taste = crate::TasteSnapshot {
            cultures: &cultures,
            present: &present,
            latitude_e4: None,
        };
        let orders = crate::daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
        let book =
            Book::new_with_taste(&rules, &place, &place.prices_milli, &[], Some(&taste)).unwrap();
        let expected = u128::from(held == 0);
        assert_eq!(orders.buy_units[cow], expected);
        assert_eq!(book.position(0, cow).want, expected);
        let other_kcal: u128 = rules
            .goods
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != cow)
            .map(|(index, good)| orders.buy_units[index] * u128::from(good.kcal))
            .sum();
        assert!(other_kcal <= 7000);
    }
}

#[test]
fn ck462_partial_trial_and_heat_are_prorated_in_both_books() {
    let mut rules = crate::fixtures::rules();
    let oats = good(&rules, "oats");
    let fish = good(&rules, "white_fish");
    let wool = good(&rules, "wool");
    let (fuel_good, supply) = rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(i, good)| {
            let supply = good.category_supplied("fuel", 1);
            (supply > 0).then_some((i, supply))
        })
        .min_by(|(a, sa), (b, sb)| {
            (u128::from(rules.goods[*a].base_price) * *sb)
                .cmp(&(u128::from(rules.goods[*b].base_price) * *sa))
        })
        .unwrap();
    let fuel_base = rules.goods[fuel_good].base_price;
    rules.goods[oats].kcal = 100;
    rules.goods[fish].kcal = 100;
    rules.goods[fish].base_price = fuel_base * 10;
    rules.goods[wool].base_price = fuel_base;
    rules.food_energy.weaned_kcal = 1000;
    rules.food_energy.nursing_kcal = 1000;
    rules.food_energy.forecast_days = 1;
    rules.food_energy.target_min_days = 1;
    rules.food_near_pm = 1000;
    rules.fuel_near_pm = 1000;
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap()
        .fuel_need_milli_day = 1_000_000;
    rules.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([("oats".into(), 600), ("white_fish".into(), 400)]),
    );
    let mut place = crate::fixtures::place(&rules, 1);
    let pop = &mut place.pops[0];
    pop.workers = 0;
    pop.dependents = 1;
    pop.cells = crate::population::Population::default();
    pop.cells.women.infants = 1;
    pop.consumption.luxuries_pm = 1000;
    pop.stock.fill(0);
    pop.stock[oats] = 9;
    pop.stock[wool] = 10;
    let heat = fuel::fuel_year_target(&rules, &place, &place.pops[0]).unwrap();
    place.pops[0].consumption.hearth_milli = u64::try_from(heat - 10 * supply).unwrap();
    let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut entries = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    entries[fish].known = false;
    let cultures = BTreeMap::from([(place.pops[0].culture.clone(), entries)]);
    let mut present = vec![false; rules.goods.len()];
    present[fish] = true;
    let taste = crate::TasteSnapshot {
        cultures: &cultures,
        present: &present,
        latitude_e4: None,
    };
    let orders = crate::daily_market_orders_with_taste(&rules, &place, Some(&taste)).unwrap();
    let book =
        Book::new_with_taste(&rules, &place, &place.prices_milli, &[], Some(&taste)).unwrap();
    let rows = &book.funded.as_ref().unwrap()[0];
    let trial = rows
        .iter()
        .find(
            |row| matches!(row.destination, crate::budget::Destination::Household(g) if g == fish),
        )
        .unwrap();
    let heat = rows
        .iter()
        .find(|row| matches!(row.destination, crate::budget::Destination::Fuel))
        .unwrap();
    assert_eq!(
        (trial.funded, trial.funded_value),
        (0, u128::from(fuel_base) * 5_000)
    );
    assert_eq!(
        (heat.funded, heat.funded_value),
        (5 * supply, u128::from(fuel_base) * 5_000)
    );
    assert_eq!(orders.buy_units[fish], 0);
    assert_eq!(orders.buy_units[fuel_good], 5);
    assert_eq!(book.position(0, fish).want, 0);
    assert_eq!(book.position(0, fuel_good).want, 5);
}

#[test]
fn ck462_visitor_introduces_a_trial_comfort_good_to_the_price_step_and_exchange() {
    let mut rules = herd_rules();
    // The cultural-trial witness uses fish as a keeping payment good.
    let fish = good(&rules, "white_fish");
    rules.goods[fish].spoil_ppm = 0;
    rules.goods[fish].kcal = 1320;
    rules.goods[fish].base_price = 30;
    let mut state = two_places(&mut rules);
    let herbs = good(&rules, "herbs");
    let fish = good(&rules, "white_fish");
    state
        .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    state.places[1].buildings.clear();
    for pop in &mut state.places[1].pops {
        pop.employment.clear();
    }
    crate::swap_tests::capacity(&mut rules, &mut state.places[1], 1, 10_000_000);
    for pop in &mut state.places[1].pops {
        pop.stock[herbs] = 0;
        pop.consumption.pantry_kcal[herbs] = 0;
    }
    spare(&rules, &mut state.places[1], 1, "white_fish", 1000);
    let culture = state.places[1].pops[1].culture.clone();
    let ids: Vec<String> = rules.goods.iter().map(|good| good.id.clone()).collect();
    let mut entries = crate::culture_goods::opening(
        &ids,
        &rules.culture_goods["isles"],
        &crate::culture_goods::Defaults::default(),
    );
    entries[herbs].known = false;
    state.culture_goods.insert(culture.clone(), entries);
    let trip = &mut state.places[0].trade.expeditions[0];
    trip.cargo[herbs] = 1000;
    trip.plan.wanted[fish] = 1000;
    let now = hours(at(10, 12));
    let mut markets: Vec<_> = state
        .places
        .iter()
        .map(|place| place.market.clone())
        .collect();
    crate::good_market::advance_markets(&rules, &state, &mut markets, now).unwrap();
    for (place, market) in state.places.iter_mut().zip(markets) {
        place.market = market;
    }
    let base = rules.goods[herbs].base_price * 1000;
    assert_eq!(
        state.places[1].market.0[&u32::try_from(herbs).unwrap()].price_milli,
        base
    );
    let opening: Vec<_> = state
        .places
        .iter()
        .map(|place| place.prices_milli.clone())
        .collect();
    crate::update_daily_prices_at(&rules, &mut state, now, &std::collections::BTreeMap::new())
        .unwrap();
    let orders = state.places[1].last_market_orders.as_ref().unwrap();
    assert!(orders.buy_units[herbs] > 0);
    assert_eq!(
        orders.sell_units[herbs], 0,
        "visitors do not sell in the price step"
    );
    assert!(state.places[1].prices_milli[herbs] > base);
    run_noon_exchange(&rules, &mut state, &opening, &BTreeMap::new(), now).unwrap();
    assert_eq!(
        state.places[0].trade.expeditions[0].phase,
        crate::Phase::Waiting
    );
    assert!(
        state.places[0].trade.expeditions[0].received[fish] > 0,
        "the visitor was paid"
    );
    assert!(state.places[1].pops.iter().any(|pop| pop.stock[herbs] > 0));
    crate::run_daily_consumption(&rules, &mut state, at(10, 12)).unwrap();
    assert!(state.culture_goods[&culture][herbs].used_year > 0);
}

#[test]
fn free_unsold_food_follows_raw_need_without_spending_buy_orders() {
    let rules = crate::swap_tests::rules();
    let fish = good(&rules, "white_fish");
    let wool = good(&rules, "wool");
    for with_surplus in [false, true] {
        let mut place = crate::swap_tests::place(&rules, 1);
        place.pops[0].stock.fill(0);
        if with_surplus {
            place.pops[0].stock[wool] = 10_000;
        }
        let opening = place.prices_milli.clone();
        let mut day = crate::market::PlaceDay::new_with(&rules, &place, &opening, vec![]).unwrap();
        let funded = |book: &Book| {
            book.funded.as_ref().unwrap()[0]
                .iter()
                .map(|row| (row.destination, row.funded, row.funded_value))
                .collect::<Vec<_>>()
        };
        let before = funded(&day.book);
        if with_surplus {
            assert!(before.iter().any(|row| row.1 > 0));
        } else {
            assert!(before.iter().all(|row| row.1 == 0));
            assert_eq!(day.book.position(0, fish).want, 0);
        }
        assert!(day.book.raw_position(0, fish).want >= 3);
        let exchange = Exchange {
            estate_locks: None,
            rules: &rules,
            accounts: false,
            kept: crate::food_plan::Kept::default(),
        };
        let mut flow = MarketStockFlow::new(rules.goods.len());
        let mut age = crate::spoilage::Ages::default();
        age.set(u32::try_from(fish).unwrap(), 900_000);
        let nothing = crate::herd_condition::HerdTransfer::default();
        assert_eq!(
            crate::market::give_unsold(
                &exchange, &mut place, &mut day, &mut flow, fish, 3, nothing, &mut age
            )
            .unwrap(),
            0
        );
        assert_eq!(place.pops[0].stock[fish], 3);
        assert!(age.is_empty());
        assert_eq!(
            place.pops[0]
                .consumption
                .stock_spoilage
                .get(u32::try_from(fish).unwrap()),
            900_000
        );
        assert_eq!(funded(&day.book), before, "a gift spends no funded rows");
    }
}

#[test]
fn visitor_gives_unsold_food_to_a_resident_with_no_surplus() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let fish = good(&rules, "white_fish");
    state
        .order_trade(&rules, 0, PEASANT, the_plan(&rules, 6, 5), hours(at(10, 5)))
        .unwrap();
    for hour in 5..=11 {
        tick(&rules, &mut state, at(10, hour));
    }
    let mut visits = crate::market::stage_visits(&rules, &mut state, hours(at(10, 12))).unwrap();
    let place = &mut state.places[1];
    place.buildings.clear();
    for pop in &mut place.pops {
        pop.stock.fill(0);
    }
    assert_eq!(visits[1].len(), 1);
    visits[1][0].cargo.fill(0);
    visits[1][0].cargo[fish] = 1_000_000;
    let opening = place.prices_milli.clone();
    let mut day =
        crate::market::PlaceDay::new_with(&rules, place, &opening, std::mem::take(&mut visits[1]))
            .unwrap();
    assert_eq!(
        day.book.position(0, fish).want,
        0,
        "no surplus means no buy order"
    );
    assert!(day.book.raw_position(0, fish).want > 0);
    let mut flow = MarketStockFlow::new(rules.goods.len());
    let returned =
        crate::market::finish_place_visitors(&rules, place, &mut day, &mut flow, 12).unwrap();
    assert!(returned[0].expedition.cargo[fish] < 1_000_000);
    assert!(place.pops[0].stock[fish] > 0, "unsold food was given free");
}
