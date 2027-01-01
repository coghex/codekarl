//! Tests for owner shares.

use super::*;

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
fn typed_jobs_inheritance_abandonment_and_surplus_herds_replay_after_save() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut uninterrupted = shipped_production_fixture(&rules);
    let place = &mut uninterrupted.places[0];
    place.buildings[0].herds[0] = 20;
    place.buildings[1].heir = Some(0);
    place.buildings[1].wage_history.fill(480);
    place.buildings[2].abandoned = true;
    validate_level_records(&rules, &uninterrupted).unwrap();
    rehydrate_market_prices(&rules, &mut uninterrupted).unwrap();
    let mut restored = EconomyState::from_bytes(&uninterrupted.to_bytes().unwrap()).unwrap();
    rehydrate_market_prices(&rules, &mut restored).unwrap();
    assert_eq!(restored, uninterrupted);
    for month in 1..=3 {
        let date = Date {
            year: 768,
            month,
            day: 1,
            hour: 12,
        };
        assert_eq!(
            run_closing_payday(&rules, &mut restored, date).unwrap(),
            run_closing_payday(&rules, &mut uninterrupted, date).unwrap()
        );
        assert_eq!(restored, uninterrupted);
    }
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

/// Buildings of [`owned_place`]: a wright nobody was hired to, a farm whose every level is paused, an inherited farm, a
/// farm that has free places, a farm in ruins and another whose only recorded owner is the first pop.
const WRIGHT: usize = 0;
const PAUSED: usize = 1;
const INHERITED: usize = 2;
const WORKING: usize = 3;
const RUIN: usize = 4;
const SOLE_RUIN: usize = 5;

/// A place with `people` unemployed men in each pop, whose first pop is the heir and opening owner, and `owners` of the paused
/// farm and of the first ruin (CK-675).
fn owned_place(rules: &Rules, people: &[u64], owners: &[u64]) -> PlaceState {
    let mut place = fixtures::place(rules, 1);
    let first = place.pops[0].clone();
    place.pops = (1..)
        .zip(people)
        .map(|(id, &workers)| PopState {
            id,
            workers,
            dependents: 0,
            culture: if id == 1 {
                first.culture.clone()
            } else {
                format!("culture {id}")
            },
            ..first.clone()
        })
        .collect();
    place
        .buildings
        .push(craft_workshop(rules, people.len(), "wright", 1, Some("isles".into())).unwrap());
    for pop in &mut place.pops {
        pop.employment.push(Employment::default());
    }
    for _ in [PAUSED, INHERITED, WORKING, RUIN, SOLE_RUIN] {
        let farm = swap_tests::add_building(rules, &mut place, "farm", 1);
        let farm = &mut place.buildings[farm];
        farm.method_levels[0] = 1;
        farm.units = 5;
        sync_levels(rules, farm);
    }
    for building in &mut place.buildings {
        let kind = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        building.wage_offers = level_job_pools(kind, &vec![1; kind.methods.len()])
            .unwrap()
            .into_iter()
            .map(|pool| (pool.job.id, 0))
            .collect();
    }
    place.buildings[WRIGHT].opening_owner = Some(0);
    place.buildings[INHERITED].heir = Some(0);
    let paused = &mut place.buildings[PAUSED];
    let level = &mut paused.level_records[0];
    level.paused = true;
    level.paydays_at_pause = Some(level.paydays);
    level.paused_month = Some((768, 9));
    paused.paused_owners = (0..).zip(owners.iter().copied()).collect();
    let farm = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    for building in &mut place.buildings[PAUSED..] {
        (building.method_suitability, building.herd_grazing_sums) =
            derive_level_sums(rules, farm, &building.level_records).unwrap();
    }
    for (ruin, owners) in [(RUIN, owners), (SOLE_RUIN, &[1000][..])] {
        let farm = &mut place.buildings[ruin];
        farm.condition.value = 0;
        *farm = building_condition::prepare_collapse_geometry(rules, farm, 768, 9)
            .unwrap()
            .unwrap()
            .building;
        farm.condition.snapshot_ruin_owners(owners).unwrap();
    }
    prepare_test_people(&mut place);
    place
}

/// The state after a save and a load, which must be valid as it stands: nobody has worked out the owners again.
fn saved(rules: &Rules, state: &EconomyState) -> EconomyState {
    let loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    validate_level_records(rules, &loaded).unwrap();
    validate_wage_state(rules, &loaded).unwrap();
    loaded
}

/// One man of a pop dies as an unnamed person, and his estate is captured if he was the last.
fn unnamed_death(rules: &Rules, state: &mut EconomyState, pop: usize) {
    place_deaths::remove_with_estates(
        rules,
        &mut state.places[0],
        pop,
        &population::Population::default(),
        population::Sex::Man,
        population::Stage::Adult,
        None,
        &mut state.contracts,
    )
    .unwrap();
}

fn assert_first_pop_owns_nothing(place: &PlaceState) {
    assert_eq!(place.buildings[INHERITED].heir, None);
    assert_eq!(place.buildings[WRIGHT].opening_owner, None);
    assert_eq!(
        place.buildings[PAUSED].paused_owners,
        BTreeMap::from([(1, 1000)])
    );
    assert_eq!(
        [RUIN, SOLE_RUIN].map(|ruin| &place.buildings[ruin].condition.ruin_owners),
        [&BTreeMap::from([(1, 1000)]), &BTreeMap::new()]
    );
}

#[test]
fn a_pop_that_dies_out_is_no_longer_named_as_an_owner() {
    let rules = fixtures::shipped();
    let mut state = fixtures::world(vec![owned_place(&rules, &[1, 5], &[600, 400])]);
    saved(&rules, &state);
    unnamed_death(&rules, &mut state, 0);
    let loaded = saved(&rules, &state);
    assert_first_pop_owns_nothing(&loaded.places[0]);
    let inherited = u32::try_from(INHERITED).unwrap();
    assert_eq!(loaded.contracts.estates[&1].owner_shares[&inherited], 1000);
}

#[test]
fn a_named_death_and_a_move_take_a_pop_off_a_paused_farms_record() {
    use population::{EmploymentChoice, Population, Sex};
    let rules = fixtures::shipped();
    let state = fixtures::world(vec![owned_place(&rules, &[1, 5], &[600, 400])]);

    let mut named = state.clone();
    let person = population::PersonCell {
        sex: Sex::Man,
        stage: population::Stage::Adult,
        childhood_mark: false,
    };
    let undo = named
        .remove_character_head_named("fixture", 0, person, "age")
        .unwrap();
    assert_first_pop_owns_nothing(&saved(&rules, &named).places[0]);
    named.restore_character_head(&undo);
    assert_eq!(named.places[0].buildings, state.places[0].buildings);

    let mut emptied = state.places[0].clone();
    emptied.pops[0].workers = 0;
    let forgotten = ForgottenOwner::clear(&mut emptied, 0);
    assert_first_pop_owns_nothing(&emptied);
    forgotten.restore(&mut emptied, 0);
    assert_eq!(emptied.buildings, state.places[0].buildings);

    let mut moved = state;
    let request = place_movement::LocalMove {
        source_pop: 0,
        destination_pop: 1,
        destination_building: WORKING,
        destination_job: "peasant_labour",
        named: &Population::default(),
        primaries: &[place_movement::Primary {
            sex: Sex::Man,
            employment: EmploymentChoice::Unemployed,
        }],
        alone: false,
    };
    place_movement::move_local(&rules, &mut moved.places[0], &request).unwrap();
    assert_eq!(moved.places[0].pops[0].workers, 0);
    assert_first_pop_owns_nothing(&saved(&rules, &moved).places[0]);
}

#[test]
fn owners_lost_in_turn_are_scaled_after_each() {
    let rules = fixtures::shipped();
    let place = owned_place(&rules, &[1, 1, 5, 5], &[100, 100, 54, 746]);
    let mut state = fixtures::world(vec![place]);
    // Scaling once after both would give 68 and 932.
    for (pop, left) in [
        (0, BTreeMap::from([(1, 111), (2, 60), (3, 829)])),
        (1, BTreeMap::from([(2, 67), (3, 933)])),
    ] {
        unnamed_death(&rules, &mut state, pop);
        let loaded = saved(&rules, &state);
        assert_eq!(loaded.places[0].buildings[PAUSED].paused_owners, left);
    }
}

#[test]
fn a_slot_filled_again_in_one_hiring_owns_nothing_of_the_old_pop() {
    use population::{EmploymentChoice, Population, Sex};
    let rules = fixtures::shipped();
    let home = owned_place(&rules, &[1, 5], &[600, 400]);
    let mut away = owned_place(&rules, &[3], &[1000]);
    away.id = "away".into();
    away.pops[0].id = 9;
    let mut state = fixtures::world(vec![home, away]);
    state.next_pop_serial = 100;
    for id in [1, 2, 9] {
        state
            .contracts
            .credit
            .insert(id, contracts::Credit::new(500).unwrap());
    }
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &state).unwrap();
    let nobody = Population::default();
    let hired = [place_movement::Primary {
        sex: Sex::Man,
        employment: EmploymentChoice::Unemployed,
    }];
    let leaving = place_movement::LocalMove {
        source_pop: 0,
        destination_pop: 1,
        destination_building: WORKING,
        destination_job: "peasant_labour",
        named: &nobody,
        primaries: &hired,
        alone: false,
    };
    place_movement::move_local_primary_deferred(
        &rules,
        &mut state.places[0],
        0,
        &leaving,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(state.places[0].pops[0].workers, 0);
    let kind = state.places[1].pops[0].kind.clone();
    let arriving = place_movement::RemoteMove {
        source_place: 1,
        source_pop: 0,
        destination_place: 0,
        destination_kind: &kind,
        destination_building: WORKING,
        destination_job: "peasant_labour",
        named: &nobody,
        primaries: &hired,
        alone: true,
        degree_hours: 0,
    };
    // One person comes into slot 0, which is not a new slot.
    assert_eq!(
        place_movement::move_remote_primary_deferred(&rules, &mut state, &arriving, &mut ledger)
            .unwrap(),
        (1, 0, false)
    );
    let named = [vec![Population::default(); 2], vec![Population::default()]];
    ledger.settle(&rules, &mut state, &named).unwrap();
    assert_eq!(state.places[0].pops[0].workers, 1);
    assert_first_pop_owns_nothing(&saved(&rules, &state).places[0]);
}

/// Buildings of [`indebted_monastery`]; its storehouse comes after them.
const FARM: usize = 0;
const MONASTERY: usize = 1;

const MAN: population::PersonCell = population::PersonCell {
    sex: population::Sex::Man,
    stage: population::Stage::Adult,
    childhood_mark: false,
};

/// A place with a farm worked by peasants (pop 0) and a monastery that is behind on the wages of its five labourers (pop 2). Pop 1,
/// with `men` and `elders`, owns the monastery and works nowhere: as its clergy, or as its heir if it is of another kind.
fn indebted_monastery(kind: &str, men: u64, elders: u64) -> (Rules, EconomyState) {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    state.next_pop_serial = 100;
    let place = &mut state.places[0];
    // Two peasants have no work, and the farm has two free places.
    let staff = &mut place.buildings[FARM].employment[0];
    staff.workers = 8;
    staff.jobs.insert("peasant_labour".into(), 8);
    place.pops[0].employment[FARM] = staff.clone();
    place.pops[1].kind = kind.into();
    place.pops[1].workers = men;
    place.pops[1].dependents = elders;
    for (id, pop) in (1..).zip(&mut place.pops) {
        pop.id = id;
        pop.consumption.pantry_kcal = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    for building in &mut place.buildings {
        let kind = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        if !kind.methods.is_empty() {
            building.wage_offers = level_job_pools(kind, &vec![1; kind.methods.len()])
                .unwrap()
                .into_iter()
                .map(|pool| (pool.job.id, 0))
                .collect();
        }
    }
    let monastery = &mut place.buildings[MONASTERY];
    monastery.heir = (kind != "clergy").then_some(1);
    monastery.wage_arrears = BTreeMap::from([(2, 4_000)]);
    monastery.wage_current = BTreeMap::from([(2, 3_000)]);
    prepare_test_people(place);
    saved(&rules, &state);
    (rules, state)
}

/// The state loads as it stands, and the labourers own the monastery, which owes them nothing.
fn assert_labourers_inherited(rules: &Rules, state: &EconomyState) {
    let loaded = saved(rules, state);
    let monastery = &loaded.places[0].buildings[MONASTERY];
    assert_eq!(monastery.heir, Some(2));
    assert!(!monastery.abandoned);
    assert!(monastery.wage_arrears.is_empty());
    assert!(monastery.wage_current.is_empty());
}

/// A place like the first, for people to leave to.
fn add_away_place(state: &mut EconomyState) {
    let mut away = state.places[0].clone();
    away.id = "away".into();
    for (id, pop) in (11..).zip(&mut away.pops) {
        pop.id = id;
    }
    state.places.push(away);
}

/// One man without work, and whoever goes with him unless he goes alone, moves to a pop of the first place and works on its farm.
fn to_farm(
    source_pop: usize,
    destination_pop: usize,
    alone: bool,
) -> place_movement::LocalMove<'static> {
    static NOBODY: std::sync::LazyLock<population::Population> =
        std::sync::LazyLock::new(population::Population::default);
    place_movement::LocalMove {
        source_pop,
        destination_pop,
        destination_building: FARM,
        destination_job: "peasant_labour",
        named: &NOBODY,
        primaries: &[place_movement::Primary {
            sex: population::Sex::Man,
            employment: population::EmploymentChoice::Unemployed,
        }],
        alone,
    }
}

/// [`to_farm`] from pop 1 of the first place to the peasants of the second.
fn to_farm_away(alone: bool) -> place_movement::RemoteMove<'static> {
    let place_movement::LocalMove {
        source_pop,
        destination_building,
        destination_job,
        named,
        primaries,
        ..
    } = to_farm(1, 0, alone);
    place_movement::RemoteMove {
        source_place: 0,
        source_pop,
        destination_place: 1,
        destination_kind: "peasant",
        destination_building,
        destination_job,
        named,
        primaries,
        alone,
        degree_hours: 0,
    }
}

#[test]
fn emptied_pop_of_monks_leaves_the_monastery_to_its_unpaid_labourers() {
    let (rules, mut state) = indebted_monastery("clergy", 1, 0);
    unnamed_death(&rules, &mut state, 1);
    assert_labourers_inherited(&rules, &state);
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

/// The last monk leaves at once; the old man he keeps follows at the settlement, which is what empties the pop.
#[test]
fn emptied_pop_after_a_monthly_move_leaves_the_monastery_to_its_unpaid_labourers() {
    let (rules, mut state) = indebted_monastery("clergy", 1, 1);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &state).unwrap();
    let request = to_farm(1, 0, false);
    place_movement::move_local_primary_deferred(
        &rules,
        &mut state.places[0],
        0,
        &request,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(state.places[0].pops[1].dependents, 1);
    let named = [vec![population::Population::default(); 3]];
    ledger.settle(&rules, &mut state, &named).unwrap();
    assert_eq!(state.places[0].pops[1].dependents, 0);
    assert_labourers_inherited(&rules, &state);
}

/// The monastery's heir is one man, who leaves for either place, and a peasant takes his slot before the settlement. When a second man
/// stays behind the slot is never empty and the monastery is left as it was, with a recipe culture that working out its owners would
/// change. The day worked there ends with the pop, and stays when a second man does.
#[test]
fn emptied_pop_refilled_in_the_same_month_leaves_the_monastery_to_its_unpaid_labourers() {
    for (men, remote) in [(1, false), (1, true), (2, false)] {
        let (rules, mut state) = indebted_monastery("peasant", men, 0);
        add_away_place(&mut state);
        state.places[0].buildings[MONASTERY].recipe_state.culture = Some("other".into());
        let day = BTreeMap::from([((1, 1, "monks".to_owned()), 1_000_000)]);
        state.places[0].trade.worked_days_millionths = day.clone();
        let before = state.clone();
        let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &state).unwrap();
        if remote {
            place_movement::move_remote_primary_deferred(
                &rules,
                &mut state,
                &to_farm_away(true),
                &mut ledger,
            )
            .unwrap();
        } else {
            place_movement::move_local_primary_deferred(
                &rules,
                &mut state.places[0],
                0,
                &to_farm(1, 0, true),
                &mut ledger,
            )
            .unwrap();
        }
        assert_eq!(state.places[0].pops[1].workers, men - 1);
        place_movement::move_local_primary_deferred(
            &rules,
            &mut state.places[0],
            0,
            &to_farm(0, 1, true),
            &mut ledger,
        )
        .unwrap();
        let named = [(); 2].map(|()| vec![population::Population::default(); 3]);
        ledger.settle(&rules, &mut state, &named).unwrap();
        assert_eq!(state.places[0].pops[1].workers, men);
        let worked = if men == 1 { BTreeMap::new() } else { day };
        assert_eq!(state.places[0].trade.worked_days_millionths, worked);
        if men == 1 {
            assert_labourers_inherited(&rules, &state);
        } else {
            assert_eq!(
                state.places[0].buildings[MONASTERY],
                before.places[0].buildings[MONASTERY]
            );
        }
    }
}

#[test]
fn emptied_pop_after_a_group_move_leaves_the_monastery_to_its_unpaid_labourers() {
    let (rules, mut state) = indebted_monastery("clergy", 1, 1);
    add_away_place(&mut state);
    let place = &mut state.places[0];
    let worked = &mut place.trade.worked_days_millionths;
    worked.insert((0, 1, "peasant_labour".into()), 1_000_000);
    let farm = &mut place.buildings[FARM];
    farm.wage_offers.insert("peasant_labour".into(), 60);
    farm.workers_part.drawn.insert(1, 2);
    farm.workers_part.month_days = 30;
    let mut remote = state.clone();
    place_movement::move_local(&rules, &mut state.places[0], &to_farm(1, 0, false)).unwrap();
    assert_labourers_inherited(&rules, &state);
    place_movement::move_remote(&rules, &mut remote, &to_farm_away(false)).unwrap();
    assert_labourers_inherited(&rules, &remote);
    // Their day has ended, and with it all they had drawn.
    for state in [state, remote] {
        let place = &state.places[0];
        assert!(place.trade.worked_days_millionths.is_empty());
        assert!(place.buildings[FARM].workers_part.drawn.is_empty());
    }
}
