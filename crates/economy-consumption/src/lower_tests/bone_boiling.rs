//! Tallow boiled out of old bones, on fuel the homes can spare (CK-809).

use crate::fixtures::bone_boiling::boil;
use crate::fixtures::bone_boiling::morning;
use crate::fixtures::bone_boiling::noon;
use crate::fixtures::bone_boiling::whole;
use crate::{Employment, PlaceState};
use ck_economy::fixtures as swap_tests;
use ck_economy::fixtures::bone_boiling::{BOILER, farm, good, method, month_of_heat};
use ck_economy::fixtures::rules_without_farm_upkeep;

fn opened(place: &PlaceState, id: &str) -> u64 {
    let pantry = &place.buildings[0].recipe_state.pantry_milli;
    pantry.get(id).copied().unwrap_or(0)
}

#[test]
fn ck809_twenty_pounds_of_bone_make_a_pound_of_tallow() {
    let rules = rules_without_farm_upkeep();
    for (fuel, left) in [("hardwood", 728), ("peat", 611)] {
        let mut place = farm(&rules, &BOILER, &[("bone", 20), (fuel, 1)]);
        assert_eq!(boil(&rules, &mut place), 1, "{fuel}");
        assert_eq!(
            (whole(&rules, &place, "bone"), whole(&rules, &place, fuel)),
            (0, 0)
        );
        assert_eq!(opened(&place, fuel), left, "{fuel}");
        assert!(place.buildings[0].recipe_state.spare_fuel.is_none());
    }
}

#[test]
fn ck809_the_boiler_waits_for_every_owners_month_of_heat() {
    let rules = rules_without_farm_upkeep();
    let store = [("bone", 20), ("hardwood", 1)];
    let mut two = farm(&rules, &BOILER, &store);
    let mut other = two.pops[0].clone();
    other.kind = "labourer".into();
    two.pops.push(other);
    two.buildings[0].employment.push(Employment::default());
    swap_tests::own(&mut two, 0, 1, 1);
    two.pops[1].consumption.hearth_milli = month_of_heat(&rules, &two, 1);

    let mut short = two.clone();
    short.pops[1].consumption.hearth_milli -= 1;
    let before = short.buildings[0].clone();
    assert_eq!(boil(&rules, &mut short), 0);
    assert_eq!(short.buildings[0].stock, before.stock);
    assert_eq!(short.buildings[0].recipe_state, before.recipe_state);

    // What a home has set aside for comfort is no part of it.
    let mut comfort = two.clone();
    comfort.pops[1].consumption.comfort_milli = 1;
    assert_eq!(boil(&rules, &mut comfort), 0);

    assert_eq!(boil(&rules, &mut two.clone()), 1);
    // A home without a share has no say.
    swap_tests::own(&mut two, 0, 1, 0);
    two.pops[1].consumption.hearth_milli = 0;
    assert_eq!(boil(&rules, &mut two), 1);
}

#[test]
fn ck809_heat_that_comes_after_the_morning_does_not_light_the_boiler() {
    let rules = rules_without_farm_upkeep();
    let mut place = farm(&rules, &BOILER, &[("bone", 20), ("hardwood", 1)]);
    let line = place.pops[0].consumption.hearth_milli;
    place.pops[0].consumption.hearth_milli = 0;
    let mut plan = morning(&rules, &place);
    place.pops[0].consumption.hearth_milli = line;
    noon(&rules, &mut place, &mut plan);
    assert_eq!(
        (
            whole(&rules, &place, "bone"),
            whole(&rules, &place, "hardwood")
        ),
        (20, 1)
    );
}

#[test]
fn ck809_tallow_never_boils_bones() {
    let rules = rules_without_farm_upkeep();
    let tallow = good(&rules, "tallow");
    let soap = good(&rules, "soap");
    let mut alone = farm(&rules, &BOILER, &[("bone", 20), ("tallow", 50)]);
    // Cheaper than any wood, so that the ordinary ranking would take it first.
    alone.prices_milli[tallow] = 1;
    let mut beside = alone.clone();
    beside.buildings[0].stock[good(&rules, "hardwood")] = 1;
    // Price soap out here so the bone recipe alone is weighed against cheap tallow.
    beside.prices_milli[soap] = 0;
    assert_eq!(boil(&rules, &mut alone), 0);
    assert_eq!(alone.buildings[0].stock[soap], 0);
    assert_eq!(boil(&rules, &mut beside), 1);
    assert_eq!(opened(&beside, "hardwood"), 728);

    // Nor does tallow that an earlier recipe of the building opened.
    let mut open = farm(&rules, &BOILER, &[("bone", 20)]);
    open.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("tallow".into(), 900);
    assert_eq!(boil(&rules, &mut open), 0);
    assert_eq!(opened(&open, "tallow"), 900);
}

#[test]
fn ck809_fuel_that_comes_at_noon_waits_for_the_next_day() {
    let rules = rules_without_farm_upkeep();
    let wood = good(&rules, "hardwood");
    // A load boils three batches and two thirds: the bones of ten would take three loads.
    let mut place = farm(&rules, &BOILER, &[("bone", 200), ("hardwood", 1)]);
    let mut plan = morning(&rules, &place);
    place.buildings[0].stock[wood] += 5;
    noon(&rules, &mut place, &mut plan);
    assert_eq!(whole(&rules, &place, "hardwood"), 5);
    assert!(opened(&place, "hardwood") <= 1);
    assert_eq!(whole(&rules, &place, "bone"), 200 - 74);
}

#[test]
fn ck809_a_refusal_leaves_opened_and_prepaid_fuel_alone() {
    let rules = rules_without_farm_upkeep();
    let mut place = farm(&rules, &BOILER, &[("bone", 40), ("peat", 1)]);
    place.buildings[0].stock[good(&rules, "bone")] = 20;
    assert_eq!(boil(&rules, &mut place), 1);
    place.buildings[0].stock[good(&rules, "bone")] = 20;
    // The turf is open and paid a little ahead; then the home burns down its hearth.
    let before = place.buildings[0].clone();
    assert!(!before.recipe_state.monthly_inputs.is_empty());
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.hearth_milli = 0;
    assert_eq!(boil(&rules, &mut place), 0);
    assert_eq!(place.buildings[0].stock, before.stock);
    assert_eq!(place.buildings[0].recipe_state, before.recipe_state);
}

#[test]
fn ck809_a_farm_with_cattle_boils_no_more_than_its_spare_fuel() {
    let rules = rules_without_farm_upkeep();
    let wood = good(&rules, "hardwood");
    let store = [("bone", 200), ("hardwood", 1)];
    let mut place = farm(&rules, &["butchering", "bone_boiling"], &store);
    place.buildings[0].herds = vec![0; rules.herd_species.len()];
    let species = &rules.herd_species;
    let cattle = species.iter().position(|one| one.animal == "cattle");
    place.buildings[0].herds[cattle.unwrap()] = 25;
    for warm in [true, false] {
        let mut place = place.clone();
        if !warm {
            place.pops[0].consumption.hearth_milli = 0;
        }
        let mut plan = morning(&rules, &place);
        let boiler = method(&rules, "bone_boiling");
        let boils = plan.recipes.recipes.iter().any(|row| row.method == boiler);
        assert_eq!(boils, warm);
        place.buildings[0].stock[wood] += 5;
        noon(&rules, &mut place, &mut plan);
        assert_eq!(place.buildings[0].stock[wood], if warm { 5 } else { 6 });
    }
}
