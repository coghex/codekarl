//! Wright workshops, ownership, staffing and reload tests.

use super::*;
use crate::fixtures::wrights::workshop_place;

/// The job and the method of the wright's workshop (CK-495 section 4): 4 places a level, men first and women at most a tenth (CK-456),
/// labourers and then clergy, a workshop of 100 m² a level that houses nobody and keeps no herd.
#[test]
fn the_wrights_workshop_is_a_footprint_and_a_job_and_a_recipe() {
    let rules = shipped();
    let wright = rules.buildings.iter().find(|b| b.id == "wright").unwrap();
    assert_eq!(wright.methods.len(), 1);
    let hewing = &wright.methods[0];
    assert_eq!((hewing.id.as_str(), hewing.size_units), ("hewing", 5));
    let job = &hewing.jobs[0];
    assert_eq!(
        (job.id.as_str(), job.places, job.manager),
        ("wrights", 4, false)
    );
    assert_eq!(job.pop_types, ["labourer", "clergy"]);
    assert_eq!(job.wage_weight_pm, 1000);
    let shares = |shares: &Option<SexShares>| shares.as_ref().map(|s| (s.women, s.men));
    assert_eq!(shares(&job.sex_target), Some((0, 1000)));
    assert_eq!(shares(&job.sex_max), Some((100, 1000)));
    assert_eq!(
        rules.footprint_m2_per_unit["wright"] * i64::from(hewing.size_units),
        100
    );
    assert_eq!(rules.housing_milli_per_unit["wright"], 0);
    assert!(wright.herds.is_empty() && wright.land_per_level == 0);
    assert_eq!(hewing.recipes.len(), 1);
    assert_eq!(
        hewing.recipes[0].input,
        RecipeInput::Class("roundwood".to_owned()),
        "CK-497 moves hewing to the roundwood class"
    );
}

/// A workshop's owners are the pops that work it, by their employed wrights (CK-495 section 4.3): wrights of two pops, 3 and 1, own it
/// in shares of 750 and 250 per mille.
#[test]
fn a_wright_workshop_is_owned_by_its_wrights_pops_in_the_shares_of_their_employed_wrights() {
    let rules = shipped();
    let (mut state, workshop) = workshop_place(&rules, 0);
    let place = &mut state.places[0];
    assert_eq!(
        resolve_owner_shares(place, workshop).unwrap(),
        [750, 0, 250]
    );
}
