//! Tests for owner shares.

use super::*;
use crate::fixtures::indebted_monastery::{
    FARM, MAN, MONASTERY, assert_labourers_inherited, indebted_monastery,
};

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
fn heir_persists_until_its_pop_dies_then_the_next_worker_inherits() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[1].kind = "demesne".into();
    place.buildings[1].employment[1].workers = 3;
    place.buildings[1].employment[2].workers = 2;
    assert_eq!(resolve_owner_shares(place, 1).unwrap(), [0, 1000, 0]);
    place.buildings[1].employment[1].workers = 1;
    place.buildings[1].employment[2].workers = 5;
    let bytes = state.to_bytes().unwrap();
    let mut restored = EconomyState::from_bytes(&bytes).unwrap();
    assert_eq!(
        resolve_owner_shares(&mut restored.places[0], 1).unwrap(),
        [0, 1000, 0]
    );
    restored.places[0].pops[1].workers = 0;
    restored.places[0].pops[1].dependents = 0;
    assert_eq!(
        resolve_owner_shares(&mut restored.places[0], 1).unwrap(),
        [0, 0, 1000]
    );
    assert_eq!(restored.places[0].buildings[1].heir, Some(2));
}

#[test]
fn saved_paused_owners_require_live_unstaffed_farm_and_valid_shares() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings[0].employment.fill(Employment::default());
    for pop in &mut place.pops {
        pop.employment[0] = Employment::default();
    }
    place.buildings[0].paused_owners = BTreeMap::from([(0, 1000)]);
    validate_level_records(&rules, &state).unwrap();
    state.places[0].buildings[0].employment[0].workers = 1;
    state.places[0].buildings[0].employment[0]
        .jobs
        .insert("peasant_labour".into(), 1);
    state.places[0].pops[0].employment[0] = state.places[0].buildings[0].employment[0].clone();
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert!(
        validate_level_records(&rules, &loaded)
            .unwrap_err()
            .contains("paused owner")
    );
    state.places[0].buildings[0].employment[0] = Employment::default();
    state.places[0].pops[0].employment[0] = Employment::default();
    state.places[0].buildings[0].paused_owners.insert(1, 1);
    assert!(
        validate_level_records(&rules, &state)
            .unwrap_err()
            .contains("paused owner shares")
    );
    state.places[0].buildings[0].paused_owners = BTreeMap::from([(0, 1000)]);
    state.places[0].pops[0].workers = 0;
    state.places[0].pops[0].dependents = 0;
    assert!(
        validate_level_records(&rules, &state)
            .unwrap_err()
            .contains("paused owner shares")
    );
}

#[test]
fn paused_farm_owners_survive_save_and_unfilled_reopening_until_hiring() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = &mut state.places[0].buildings[0];
    farm.employment.fill(Employment::default());
    farm.paused_owners = BTreeMap::from([(0, 600), (1, 400)]);
    let bytes = state.to_bytes().unwrap();
    let mut restored = EconomyState::from_bytes(&bytes).unwrap();
    let place = &mut restored.places[0];
    assert_eq!(resolve_owner_shares(place, 0).unwrap(), [600, 400, 0]);
    assert!(!place.buildings[0].abandoned);
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    assert_eq!(resolve_owner_shares(place, 0).unwrap(), [1000, 0, 0]);
    assert_eq!(
        place.buildings[0].paused_owners,
        BTreeMap::from([(0, 1000)])
    );
    place.buildings[0].employment[0].workers = 1;
    assert_eq!(resolve_owner_shares(place, 0).unwrap(), [1000, 0, 0]);
    assert!(place.buildings[0].paused_owners.is_empty());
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
fn recipe_culture_starts_with_largest_owner_type_and_follows_owner_shares() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    let mut second = place.pops[0].clone();
    second.culture = "other".into();
    second.workers = place.pops[0].workers + 1;
    place.pops.push(second);
    assert_eq!(
        opening_recipe_culture(&place.pops, "farm").as_deref(),
        Some("other")
    );
    let building = &mut place.buildings[0];
    building.recipe_state.culture = Some("other".into());
    update_recipe_culture(&place.pops, building, &[600, 0, 0, 400]);
    assert_eq!(building.recipe_state.culture.as_deref(), Some("connachta"));
    building.abandoned = true;
    update_recipe_culture(&place.pops, building, &[0, 0, 0, 0]);
    assert_eq!(building.recipe_state.culture.as_deref(), Some("connachta"));
}

#[test]
fn emptied_pop_after_a_named_death_settles_owners_and_undo_restores_the_buildings() {
    let (rules, mut state) = indebted_monastery("clergy", 1, 0);
    let before = state.clone();
    let undo = state
        .remove_character_head_named("fixture", 1, MAN, "age")
        .unwrap();
    assert_labourers_inherited(&rules, &state);
    state.restore_character_head(&undo);
    assert_eq!(state.places[0].buildings, before.places[0].buildings);
    assert_eq!(state, before);
}

#[test]
fn emptied_pop_after_a_named_move_settles_owners_and_undo_restores_the_buildings() {
    let (rules, mut state) = indebted_monastery("clergy", 1, 0);
    let before = state.clone();
    let undo = state
        .move_character_head_named(("fixture", 1), ("fixture", 0), MAN)
        .unwrap();
    assert_eq!(state.places[0].pops[1].workers, 0);
    assert_labourers_inherited(&rules, &state);
    state.restore_character_move(&undo);
    assert_eq!(state.places[0].buildings, before.places[0].buildings);
    assert_eq!(state, before);
}

/// The step that takes the last monk is refused at the storehouse, whose owner type is unknown once its heir, the monk, is gone, and
/// leaves the state as it was. With a known owner type it succeeds and the labourers inherit the monastery, so the refusal came after
/// that change. The monk is owed for work on the farm and the monastery holds a repair reserve, so both have to be put back.
fn assert_late_refusal_rolls_back(
    step: impl Fn(&Rules, &mut EconomyState) -> Result<(), DataError>,
) {
    let (rules, mut state) = indebted_monastery("clergy", 1, 0);
    for id in [1, 2] {
        state
            .contracts
            .credit
            .insert(id, contracts::Credit::new(500).unwrap());
    }
    let place = &mut state.places[0];
    place.buildings[FARM].wage_arrears.insert(1, 42);
    place.buildings[FARM].wage_current.insert(1, 7);
    place.trade.worked_days_millionths = BTreeMap::from([
        ((0, 1, "peasant_labour".to_owned()), 12_000_000),
        ((1, 2, "fishers".to_owned()), 3_000_000),
    ]);
    place.buildings[MONASTERY].stock[0] = 4;
    place.buildings[MONASTERY].condition.repair_reserve = BTreeMap::from([(
        building_condition::RepairSource::Building,
        BTreeMap::from([(
            0,
            building_condition::RepairReserveLot::new(3400, 0, 4).unwrap(),
        )]),
    )]);
    let storehouse = MONASTERY + 1;
    place.buildings[storehouse].heir = Some(1);
    place.buildings[storehouse].storage = Some(StorageIdentity {
        owner_type: "nobody".into(),
    });
    let before = state.clone();
    assert_eq!(
        step(&rules, &mut state).unwrap_err(),
        missing_data("ownership.storage".into(), "unknown storage owner type")
    );
    assert_eq!(state, before);
    state.places[0].buildings[storehouse].storage = Some(StorageIdentity {
        owner_type: "peasant".into(),
    });
    step(&rules, &mut state).unwrap();
    let monastery = &state.places[0].buildings[MONASTERY];
    assert_eq!(monastery.heir, Some(2));
    assert!(monastery.wage_arrears.is_empty());
}

#[test]
fn emptied_pop_after_a_named_death_is_restored_when_a_later_building_is_refused() {
    assert_late_refusal_rolls_back(|_, state| {
        state
            .remove_character_head_named("fixture", 1, MAN, "age")
            .map(drop)
    });
}

#[test]
fn emptied_pop_after_a_named_move_is_restored_when_a_later_building_is_refused() {
    assert_late_refusal_rolls_back(|rules, state| {
        state
            .move_character_head_named_with_rules(("fixture", 1), ("fixture", 0), MAN, rules)
            .map(drop)
    });
}
