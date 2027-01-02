//! Liquidation of a farm whose worker is away for trade.

use ck_economy::internal::testing::has_rosters;
use ck_economy_consumption::internal::testing::liquidate_insolvent;
use ck_economy_production::internal::testing::{commit_wage_offers, sample_attendance};

use crate::common::tick;
use crate::fixtures::sync_levels;
use crate::*;

/// Give the place a one-level farm of method 0 worked by a peasant man and woman, who own it.
fn worked_farm(rules: &Rules, place: &mut PlaceState) -> usize {
    use crate::{population::Sex, swap_tests::PEASANT};
    let farm = swap_tests::add_building(rules, place, "farm", 1);
    let definition = rules.buildings.iter().find(|def| def.id == "farm").unwrap();
    let building = &mut place.buildings[farm];
    building.units = definition.methods[0].size_units;
    building.method_levels[0] = 1;
    sync_levels(rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    for sex in [Sex::Man, Sex::Woman] {
        assert!(building.employment[PEASANT].add_sex_job("peasant_labour", sex, 1));
    }
    place.pops[PEASANT].employment[farm] = building.employment[PEASANT].clone();
    farm
}

/// Run payday's liquidation over every building and its wage offers, then what the next noon and a load read of the away
/// workers' places.
fn liquidate_and_read_held_places(rules: &Rules, state: &mut EconomyState, debtor: usize) {
    use crate::swap_tests::{PEASANT, THIRD};
    let place = &mut state.places[0];
    place.buildings[debtor]
        .wage_arrears
        .insert(u32::try_from(THIRD).unwrap(), u64::MAX);
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    for building in 0..place.buildings.len() {
        liquidate_insolvent(
            rules,
            place,
            building,
            &FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
        )
        .unwrap();
        assert_eq!(place.buildings[building].abandoned, building == debtor);
    }
    commit_wage_offers(
        rules,
        place,
        None,
        3,
        &FarmlandQuality::uniform(rules.fertility_reference_pm),
    )
    .unwrap();
    // The dead farm offers a peasant enough, so a worker who came back with a claim on it would be hired there again.
    let pop = &place.pops[PEASANT];
    let minimum = wages::pop_minimum_wage(rules, &place.prices_milli, pop, &pop.kind).unwrap();
    assert!(place.buildings[debtor].wage_offers["peasant_labour"] >= minimum);
    trade::accumulate_sick_days(rules, place).unwrap();
    sample_attendance(place, true).unwrap();
    assert!(has_rosters(rules, place, PEASANT));
    assert!(food_energy::household_staffing(rules, place, PEASANT).is_some());
    validate_trade_state(rules, state).unwrap();
    // The trip's destination has no wage offers in this fixture, so the building checks load the home place alone.
    let home = fixtures::world(vec![state.places[0].clone()]);
    validate_wage_state(rules, &home).unwrap();
    validate_level_records(rules, &home).unwrap();
}

/// The peasants' adults are all at home, and nobody works in the liquidated building.
fn assert_home_without_a_job(state: &EconomyState, debtor: usize) {
    use crate::swap_tests::PEASANT;
    let place = &state.places[0];
    let pop = &place.pops[PEASANT];
    assert_eq!(place.trade.held(PEASANT), 0);
    let home = pop.disease_state.home_adults().unwrap().unwrap();
    assert_eq!(
        (home.men, home.women),
        (pop.cells.men.adults, pop.cells.women.adults)
    );
    for (pop, entry) in place.pops.iter().zip(&place.buildings[debtor].employment) {
        assert_eq!(entry, &Employment::default());
        assert_eq!(&pop.employment[debtor], entry);
    }
}

#[test]
fn liquidation_releases_a_hand_away_on_a_trade_job() {
    use crate::expedition_tests::{at, hours};
    use crate::population::Sex;
    use crate::swap_tests::{PEASANT, good, herd_rules};
    use ck_economy_consumption::fixtures::expeditions::two_places;
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let farm = worked_farm(&rules, &mut state.places[0]);
    let slot = u32::try_from(farm).unwrap();
    state.places[0].pops[PEASANT].stock[good(&rules, "hardwood")] = 2;
    state
        .order_build(&rules, 0, PEASANT, "hand_cart", hours(at(10, 5)))
        .unwrap();
    run_trade_hour(&rules, &mut state, at(10, 5)).unwrap();
    // Departure picks the unemployed first, so the hand's row is given the farm place by hand.
    let hands = state.places[0].trade.jobs[0].hands.as_mut().unwrap();
    assert_eq!((hands.count, hands.rows[0].sex), (1, Sex::Man));
    let left_unemployed = hands.rows[0].clone();
    assert!(left_unemployed.building.is_none());
    hands.rows[0].building = Some(slot);
    hands.rows[0].job = Some("peasant_labour".into());
    hands.by_building = vec![(slot, 1)];
    validate_trade_state(&rules, &state).unwrap();

    liquidate_and_read_held_places(&rules, &mut state, farm);
    let hands = state.places[0].trade.jobs[0].hands.as_ref().unwrap();
    assert_eq!(hands.rows, [left_unemployed]);
    assert!(hands.by_building.is_empty());

    run_trade_hour(&rules, &mut state, at(10, 9)).unwrap();
    assert!(state.places[0].trade.jobs.is_empty());
    assert_home_without_a_job(&state, farm);
}

#[test]
fn liquidation_releases_a_worker_away_on_an_expedition() {
    use crate::expedition_tests::{at, hours, the_plan};
    use crate::population::Sex;
    use crate::swap_tests::{PEASANT, good, herd_rules};
    use ck_economy_consumption::fixtures::expeditions::two_places;
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let farm = worked_farm(&rules, &mut state.places[0]);
    let solvent = worked_farm(&rules, &mut state.places[0]);
    let slots = [farm, solvent].map(|slot| u32::try_from(slot).unwrap());
    // Four fish end the trade at its first noon, so the trip is home the same day.
    let mut plan = the_plan(&rules, 6, 5);
    plan.wanted[good(&rules, "white_fish")] = 4;
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    // The man holds a place in the farm that fails, the woman one in the farm that does not.
    let group = &mut state.places[0].trade.expeditions[0].groups[0];
    assert_eq!(group.rows.len(), 2);
    let left_unemployed = group.rows.clone();
    for row in &mut group.rows {
        assert_eq!(row.count, 1);
        row.building = Some(slots[usize::from(row.sex == Sex::Woman)]);
        row.job = Some("peasant_labour".into());
    }
    group.by_building = slots.map(|slot| (slot, 1)).to_vec();
    validate_trade_state(&rules, &state).unwrap();
    let held = state.places[0].trade.expeditions[0].groups[0].rows.clone();
    let kept = state.places[0].buildings[solvent].employment.clone();

    liquidate_and_read_held_places(&rules, &mut state, farm);
    let group = &state.places[0].trade.expeditions[0].groups[0];
    assert_eq!(group.by_building, [(slots[1], 1)]);
    for ((row, held), left) in group.rows.iter().zip(&held).zip(&left_unemployed) {
        assert_eq!(row, if row.sex == Sex::Man { left } else { held });
    }

    for hour in 6..24 {
        tick(&rules, &mut state, at(10, hour));
    }
    assert!(state.places[0].trade.expeditions.is_empty());
    assert_home_without_a_job(&state, farm);
    assert_eq!(state.places[0].buildings[solvent].employment, kept);
}
