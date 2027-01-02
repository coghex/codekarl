//! Tests for owner shares.

use crate::food_energy::draws_intake_and_targets as food_energy;
use crate::moved_workers::fill_local_hiring;
use crate::{Employment, PlaceState, daily_ownership, resolve_owner_shares};
use ck_economy::fixtures::indebted_monastery::MAN;
use ck_economy::fixtures::{flatten_pasture, shipped_production_fixture, shipped_rules};
use ck_economy_production::fixtures::owner_shares::assert_late_refusal_rolls_back;

#[test]
fn storehouse_private_accounts_remain_private_from_owners() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[1].abandoned = true;
    place.pops[0].workers = 11;
    let mut nonowner = place.pops[0].clone();
    nonowner.employment = vec![Employment::default(); 3];
    place.pops.push(nonowner);
    for building in &mut place.buildings {
        building.employment.push(Employment::default());
    }
    let goods = rules.goods.len();
    for pop in &mut place.pops {
        pop.stock.fill(0);
        pop.consumption.pantry_hunger_centi = vec![0; goods];
        pop.consumption.ticking_carries = vec![0; goods];
    }
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let house = &mut place.buildings[2];
    let accounts = house.storehouse_accounts.as_mut().unwrap();
    accounts.pops.push(vec![0; goods]);
    accounts.pops[3][oats] = 30;
    accounts.communal[oats] = 12;
    house.stock[oats] = 42;
    let (owners, mut allowances) = daily_ownership(place, goods).unwrap();
    assert_eq!(owners[2], [1000, 0, 0, 0]);
    let assert_balanced = |place: &PlaceState| {
        let house = &place.buildings[2];
        let accounts = house.storehouse_accounts.as_ref().unwrap();
        assert_eq!(
            house.stock[oats],
            accounts.communal[oats] + accounts.pops.iter().map(|p| p[oats]).sum::<u64>()
        );
    };
    assert_balanced(place);
    food_energy::draw_kcal(&rules, place, 0, &owners, &mut allowances, u128::MAX).unwrap();
    let accounts = place.buildings[2].storehouse_accounts.as_ref().unwrap();
    assert_eq!(
        (
            place.pops[0].stock[oats],
            accounts.pops[0][oats],
            accounts.pops[3][oats],
            accounts.communal[oats],
            place.buildings[2].stock[oats]
        ),
        (12, 0, 30, 0, 30)
    );
    assert_balanced(place);
    food_energy::draw_kcal(&rules, place, 3, &owners, &mut allowances, u128::MAX).unwrap();
    assert_eq!(place.pops[3].stock[oats], 30);
    assert_balanced(place);
    fill_local_hiring(&rules, place).unwrap();
    assert_eq!(
        place.buildings[2].employment[0].jobs.get("keepers"),
        Some(&1)
    );
    assert_eq!(place.buildings[2].employment[3].jobs.get("keepers"), None);
}

#[test]
fn communal_draw_uses_a_snapshot_for_two_equal_owners() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[0].abandoned = true;
    let second = place.pops[1].clone();
    place.pops.push(second);
    for building in &mut place.buildings {
        building.employment.push(Employment::default());
    }
    let goods = rules.goods.len();
    for pop in &mut place.pops {
        pop.stock.fill(0);
        pop.consumption.pantry_hunger_centi = vec![0; goods];
        pop.consumption.ticking_carries = vec![0; goods];
    }
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    let storehouse = &mut place.buildings[2];
    let accounts = storehouse.storehouse_accounts.as_mut().unwrap();
    accounts.pops.push(vec![0; goods]);
    accounts.communal[oats] = 12;
    storehouse.stock[oats] = 12;
    let mut partial = place.clone();
    let (owners, mut allowances) = daily_ownership(&mut partial, goods).unwrap();
    food_energy::draw_kcal(
        &rules,
        &mut partial,
        1,
        &owners,
        &mut allowances,
        u128::from(rules.goods[oats].kcal) * 2,
    )
    .unwrap();
    food_energy::draw_kcal(&rules, &mut partial, 3, &owners, &mut allowances, u128::MAX).unwrap();
    assert_eq!(
        (partial.pops[1].stock[oats], partial.pops[3].stock[oats]),
        (2, 6)
    );
    assert_eq!(partial.buildings[2].stock[oats], 4);
    let (owners, mut allowances) = daily_ownership(place, goods).unwrap();
    assert_eq!((allowances[1][oats], allowances[3][oats]), (6, 6));
    food_energy::draw_kcal(&rules, place, 1, &owners, &mut allowances, u128::MAX).unwrap();
    food_energy::draw_kcal(&rules, place, 3, &owners, &mut allowances, u128::MAX).unwrap();
    assert_eq!(place.pops[1].stock[oats], 6);
    assert_eq!(place.pops[3].stock[oats], 6);
    assert_eq!(place.buildings[2].stock[oats], 0);
}

#[test]
fn ownerless_farm_is_abandoned_and_can_be_reclaimed() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[0].employment[0] = Employment::default();
    place.pops[0].employment[0] = Employment::default();
    assert_eq!(resolve_owner_shares(place, 0).unwrap(), [0, 0, 0]);
    assert!(place.buildings[0].abandoned);
    fill_local_hiring(&rules, place).unwrap();
    assert!(!place.buildings[0].abandoned);
    assert!(place.buildings[0].employment[0].workers > 0);
    assert_eq!(resolve_owner_shares(place, 0).unwrap(), [1000, 0, 0]);
}

#[test]
fn emptied_pop_after_a_named_move_is_restored_when_a_later_building_is_refused() {
    assert_late_refusal_rolls_back(|rules, state| {
        state
            .move_character_head_named_with_rules(
                ("fixture", 1),
                ("fixture", 0),
                MAN,
                rules,
                &crate::CarriedAssets,
            )
            .map(drop)
    });
}
