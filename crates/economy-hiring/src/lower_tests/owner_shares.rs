//! Owners whose last person dies or moves away, and who owns their buildings then.

use super::*;
use crate::fixtures::indebted_monastery::{FARM, MONASTERY};
use crate::{
    Employment, ForgottenOwner, PlaceState, PopState, building_condition, craft_workshop,
    derive_level_sums,
    fixtures::{prepare_test_people, sync_levels},
    level_job_pools, place_deaths, place_movement, population, swap_tests,
};
use ck_economy_production::fixtures::indebted_monastery::{
    assert_labourers_inherited, indebted_monastery, saved,
};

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

/// One man of a pop dies as an unnamed person, and his estate is captured if he was the last.
fn unnamed_death(rules: &Rules, state: &mut EconomyState, pop: usize) {
    place_deaths::remove_with_estates(
        rules,
        &mut state.places[0],
        pop,
        &Population::default(),
        Sex::Man,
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
    ck_economy::internal::hiring_tests::restore_forgotten_owner(&forgotten, &mut emptied, 0);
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
        state.contracts.credit.insert(id, Credit::new(500).unwrap());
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
    static NOBODY: std::sync::LazyLock<Population> = std::sync::LazyLock::new(Population::default);
    place_movement::LocalMove {
        source_pop,
        destination_pop,
        destination_building: FARM,
        destination_job: "peasant_labour",
        named: &NOBODY,
        primaries: &[place_movement::Primary {
            sex: Sex::Man,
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
    let named = [vec![Population::default(); 3]];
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
        let named = [(); 2].map(|()| vec![Population::default(); 3]);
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
