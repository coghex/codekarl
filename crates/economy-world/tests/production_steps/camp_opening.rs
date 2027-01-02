//! The owners of a lumber camp of the start, and the wages they pay.

use ck_economy::fractions::Fraction;
use ck_economy::internal::testing::assign_job;
use ck_economy::{Employment, resolve_owner_shares};
use ck_economy_consumption::internal::opening::{camp_building, paid_share};
use ck_economy_opening::fixtures::lumber_camps::{forest, place, shipped};
use ck_economy_opening::internal::StartDemand;
use ck_economy_world::fixtures::shipped_production_fixture;

fn switching_fraction(numerator: u128, denominator: u128) -> Fraction {
    Fraction::ratio(numerator, denominator)
}

/// A camp's owners are the place's pops of its owner type; with none left its fellers' pop inherits it, and with none employed either
/// it is abandoned and keeps hiring.
#[test]
fn a_camps_owners_are_its_owner_types_pops_and_it_passes_to_its_fellers_or_is_abandoned() {
    let rules = shipped();
    let mut state = shipped_production_fixture(&rules);
    let mut land = forest(4);
    let assignment = place(
        &rules,
        &mut land,
        1,
        &mut StartDemand::fixture(&rules, 0, 100_000_000),
        None,
    )
    .unwrap();
    // The fixture's pops: 0 peasant, 1 clergy, 2 labourer.
    assert_eq!(
        state.places[0]
            .pops
            .iter()
            .map(|pop| pop.kind.as_str())
            .collect::<Vec<_>>(),
        ["peasant", "clergy", "labourer"]
    );
    let camp = camp_building(&rules, 3, assignment, "religious").unwrap();
    state.places[0].buildings.push(camp);
    for pop in &mut state.places[0].pops {
        pop.employment.push(Employment::default());
    }
    let index = state.places[0].buildings.len() - 1;
    // A religious camp is its clergy pop's, though its fellers are hired from the labourers.
    let place = &mut state.places[0];
    assign_job(place, index, 2, "fellers", 8).unwrap();
    assert_eq!(resolve_owner_shares(place, index).unwrap(), [0, 1000, 0]);
    // The fellers' wages are paid by the owners (the monks) in full: no feller is an owner.
    let definition = rules
        .buildings
        .iter()
        .find(|b| b.id == "lumber_camp")
        .unwrap();
    let job = &definition.methods[0].jobs[0];
    assert_eq!(
        paid_share(&place.pops, &place.buildings[index], job, &[0, 1000, 0]),
        switching_fraction(1, 1)
    );
    // The clergy pop is gone: the pop with the most fellers employed there inherits.
    place.pops[1].workers = 0;
    place.pops[1].dependents = 0;
    assert_eq!(resolve_owner_shares(place, index).unwrap(), [0, 0, 1000]);
    assert_eq!(place.buildings[index].heir, Some(2));
    // Nobody employed either: the camp is abandoned and keeps its stock; its first hire clears it.
    let place = &mut state.places[0];
    place.buildings[index].heir = None;
    place.buildings[index].employment[2] = Employment::default();
    place.pops[2].employment[index] = Employment::default();
    place.pops[2].workers = place.pops[2].workers.min(5);
    assert_eq!(resolve_owner_shares(place, index).unwrap(), [0, 0, 0]);
    assert!(place.buildings[index].abandoned);
    // The first hire is of a peasant: with no live owner-type pop the hired pop is the heir.
    assign_job(place, index, 0, "fellers", 3).unwrap();
    assert!(!place.buildings[index].abandoned);
    assert_eq!(resolve_owner_shares(place, index).unwrap(), [1000, 0, 0]);
    assert_eq!(place.buildings[index].heir, Some(0));
}

/// A peasant camp's own fellers cost its owners no wages: the owners' pop works it.
#[test]
fn a_peasant_camps_own_fellers_cost_its_owners_no_wages() {
    let rules = shipped();
    let mut state = shipped_production_fixture(&rules);
    let mut land = forest(4);
    let assignment = place(
        &rules,
        &mut land,
        1,
        &mut StartDemand::fixture(&rules, 0, 100_000_000),
        None,
    )
    .unwrap();
    let camp = camp_building(&rules, 3, assignment, "peasant").unwrap();
    state.places[0].buildings.push(camp);
    for pop in &mut state.places[0].pops {
        pop.employment.push(Employment::default());
    }
    let index = state.places[0].buildings.len() - 1;
    let place = &mut state.places[0];
    assign_job(place, index, 0, "fellers", 10).unwrap();
    let owners = resolve_owner_shares(place, index).unwrap();
    assert_eq!(owners, [1000, 0, 0]);
    let definition = rules
        .buildings
        .iter()
        .find(|b| b.id == "lumber_camp")
        .unwrap();
    let job = &definition.methods[0].jobs[0];
    assert_eq!(
        paid_share(&place.pops, &place.buildings[index], job, &owners),
        switching_fraction(0, 1)
    );
}
