//! Tallow boiled out of old bones, on fuel the homes can spare (CK-809).

use crate::daily_stage::morning_planning as daily_stage;
use crate::daily_stage::morning_planning::BuildingMorning;
use crate::{Employment, PlaceState, Rules, total_stored_goods};
use ck_economy::contracts::ContractBook;
use ck_economy::fixtures::bone_boiling::{
    BOILER, asked_in_the_morning, farm, for_the_look, good, method, month_of_heat,
};
use ck_economy::fixtures::{rules_without_farm_upkeep, shipped_rules};
use ck_economy::{daily_recipe, fixtures as swap_tests, level_job_pools};
use std::collections::BTreeMap;

/// The morning's plan with every job of the farm filled for the day.
fn morning(rules: &Rules, place: &PlaceState) -> BuildingMorning {
    let definition = rules.buildings.iter().find(|kind| kind.id == "farm");
    let levels = &place.buildings[0].method_levels;
    let pools = level_job_pools(definition.unwrap(), levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1_000_000))
        .collect();
    let (book, prices) = (ContractBook::default(), &place.prices_milli);
    let plans = daily_stage::plan_place_morning(rules, place, &book, prices, 6, &today);
    plans.unwrap().remove(0)
}

fn noon(rules: &Rules, place: &mut PlaceState, plan: &mut BuildingMorning) {
    let definition = rules.buildings.iter().find(|kind| kind.id == "farm");
    let rates = daily_recipe::recipe_credit_rates(rules, definition.unwrap()).unwrap();
    let factors = vec![1000; place.buildings[0].level_records.len()];
    let prices = place.prices_milli.clone();
    plan.process_reserved(rules, place, 0, &prices, 6, &factors, &rates)
        .unwrap();
}

/// A whole noon at the farm: what it made of tallow, for whoever has it now.
fn boil(rules: &Rules, place: &mut PlaceState) -> u64 {
    let tallow = good(rules, "tallow");
    let before = total_stored_goods(rules, place).unwrap()[tallow];
    let mut plan = morning(rules, place);
    noon(rules, place, &mut plan);
    total_stored_goods(rules, place).unwrap()[tallow] - before
}

fn opened(place: &PlaceState, id: &str) -> u64 {
    let pantry = &place.buildings[0].recipe_state.pantry_milli;
    pantry.get(id).copied().unwrap_or(0)
}

fn whole(rules: &Rules, place: &PlaceState, id: &str) -> u64 {
    place.buildings[0].stock[good(rules, id)]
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
fn ck809_the_boiler_spends_its_spare_once_over_the_day() {
    let rules = shipped_rules();
    let wood = good(&rules, "hardwood");
    let index = u32::try_from(wood).unwrap();
    let held = |place: &PlaceState| {
        let building = &place.buildings[0];
        ck_economy::internal::consumption_tests::after_homes::spare_fuel(
            &rules,
            building,
            768,
            &place.prices_milli,
        )
        .unwrap()[&index]
    };
    // The farm's own upkeep claims some wood; one load and a part of another are more than that.
    let mut place = farm(&rules, &BOILER, &[("bone", 200), ("hardwood", 1)]);
    while held(&place).left < 1000 {
        place.buildings[0].stock[wood] += 1;
    }
    let spare = held(&place);
    assert!(spare.claimed > 0 && spare.left < 2000, "{spare:?}");

    let mut plan = morning(&rules, &place);
    let left = plan.recipes.spare_fuel.as_ref().unwrap()[&index];
    assert_eq!(left.claimed, spare.claimed);
    // Upkeep uses the claimed wood, and fresh wood comes at noon.
    let account = plan.recipes.spare_fuel.as_mut();
    let before = BTreeMap::from([(wood, spare.claimed)]);
    ck_economy::internal::fuel::after_homes::spend_upkeep(
        account,
        &before,
        &BTreeMap::from([(wood, 0)]),
    );
    assert_eq!(plan.recipes.spare_fuel.as_ref().unwrap()[&index].claimed, 0);
    place.buildings[0].stock[wood] += 5;
    noon(&rules, &mut place, &mut plan);
    let burned = 200 - whole(&rules, &place, "bone");
    // Twenty pounds of bone to 272 thousandths of a load, whole pounds and thousandths rounded up.
    assert!(
        burned > 0 && burned * 272 <= (spare.left + 1) * 20 + 272,
        "{burned}"
    );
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

#[test]
fn ck809_the_days_boiling_leaves_the_look_the_rest() {
    let rules = rules_without_farm_upkeep();
    let book = ContractBook::default();
    let mut place = farm(&rules, &BOILER, &[("bone", 20), ("hardwood", 1)]);
    asked_in_the_morning(&rules, &mut place, &book);
    assert_eq!(boil(&rules, &mut place), 1);
    // New wood does not refill what the day has burnt.
    place.buildings[0].stock[good(&rules, "hardwood")] = 3;
    assert_eq!(for_the_look(&rules, &mut place, &book), [728]);
}
