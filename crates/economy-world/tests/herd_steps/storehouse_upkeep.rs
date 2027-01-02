//! Upkeep from a common store that buys or receives its goods.

use ck_economy::EconomyState;
use ck_economy::contracts::{ContractBook, PlaceEstateLocks};
use ck_economy::internal::market::market_data::Destination;
use ck_economy::internal::market::volume_used;
use ck_economy_consumption::fixtures::{settle_the_rest, spare};
use ck_economy_herds_upkeep::building_condition::{
    prepare_place_structural_upkeep, repair_economics_for_building,
};
use ck_economy_market::internal::market::run_noon_market_traced;
use ck_economy_market::internal::testing::market_snapshot;
use ck_economy_production::fixtures::mill_farms::Farm;
use ck_economy_production::fixtures::shipped;
use ck_economy_production::internal::market::receive_building;
use ck_economy_world::fixtures;
use ck_economy_world::fixtures::{account, good, own, storehouse, world};
use ck_sim::{Canonical, Date};
use std::collections::BTreeMap;

const MONTH: u8 = 9;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows funding, market routing, upkeep and reload."
)]
fn ck499_full_storehouse_buys_and_uses_communal_upkeep() {
    let mut rules = fixtures::rules();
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
    let mut place = fixtures::place(&rules, 2);
    let house = storehouse(&rules, &mut place);
    place.buildings[house].method_levels = vec![1, 0, 0];
    place.buildings[house].units = 1;
    own(&mut place, house, 0, 1);
    for good in [barley, straw, iron] {
        place.prices_milli[good] = 1000;
    }
    settle_the_rest(&rules, &mut place, &["barley", "straw", "iron_tools"]);
    spare(&rules, &mut place, 0, "barley", 10_000);
    spare(&rules, &mut place, 1, "straw", 1000);
    spare(&rules, &mut place, 1, "iron_tools", 1000);
    place.pops[1].stock[barley] = 0;
    let full_oats = 36_000_000_u64.div_ceil(rules.goods[oats].volume_ml);
    account(&mut place, house, 0, oats, full_oats / 2);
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
    let locks = PlaceEstateLocks::default();
    let snapshot = market_snapshot(&rules, &place, None, &locks).unwrap();
    for good in [straw, iron] {
        let funded: u128 = snapshot.funded_orders()[0]
            .iter()
            .filter(|row| {
                row.destination
                    == Destination::BuildingInput {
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
    let mut state = world(vec![place]);
    let result = run_noon_market_traced(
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
    let paid = prepare_place_structural_upkeep(
        &rules,
        &mut state.places[0],
        &ContractBook::default(),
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
fn ck499_storehouse_maintenance_receipts_use_communal_account_without_group_volume() {
    let rules = shipped();
    let mut place = ck_economy_production::fixtures::place(&rules, 1);
    let house = storehouse(&rules, &mut place);
    own(&mut place, house, 0, 1);
    let iron = good(&rules, "iron_tools");
    let straw = good(&rules, "straw");
    let oats = good(&rules, "oats");
    account(&mut place, house, 0, oats, 4);
    let before = place.buildings[house]
        .storehouse_accounts
        .as_ref()
        .unwrap()
        .pops
        .clone();
    assert_eq!(
        receive_building(&rules, &mut place.buildings[house], iron, 1).unwrap(),
        0
    );
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops, before);
    assert_eq!(accounts.communal[iron], 1);
    assert_eq!(place.buildings[house].stock[iron], 1);
    assert_eq!(
        receive_building(&rules, &mut place.buildings[house], straw, 10).unwrap(),
        0
    );
    let prices = place.prices_milli.clone();
    let upkeep =
        prepare_place_structural_upkeep(&rules, &mut place, &ContractBook::default(), &prices)
            .unwrap();
    assert!(upkeep.opened[iron] > 0);
    assert!(upkeep.opened[straw] > 0);
    let accounts = place.buildings[house].storehouse_accounts.as_ref().unwrap();
    assert_eq!(accounts.pops, before);
    let saved = world(vec![place]);
    let restored = EconomyState::from_bytes(&saved.to_bytes().unwrap()).unwrap();
    assert_eq!(
        restored.places[0].buildings[house].storehouse_accounts,
        saved.places[0].buildings[house].storehouse_accounts
    );
}

#[test]
fn a_repair_is_priced_without_the_miller() {
    let date = Date {
        year: 768,
        month: MONTH,
        day: 1,
        hour: 12,
    };
    let price = |farm: &Farm, miller: u64| {
        let mut building = farm.building().clone();
        building.condition.value = 30_000;
        building.condition.production_value.months = vec![10_000; 12];
        building.wage_offers.insert("miller".into(), miller);
        let prices = &farm.place.prices_milli;
        let value = repair_economics_for_building(&farm.rules, &building, prices, date);
        value
            .unwrap()
            .map(|value| (value.gain_milli, value.cost_milli))
    };
    let (mill, bare) = (Farm::with_mill(), Farm::with_closed_room());
    assert!(price(&mill, 1000).is_some());
    assert_eq!(price(&mill, 500_000), price(&bare, 1000));
    // Nobody but the miller works here, so no repair is begun.
    let alone = Farm::of(shipped(), &["hand_milling"]);
    assert_eq!(price(&alone, 1000), None);
}
