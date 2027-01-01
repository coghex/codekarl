//! Tallow boiled out of old bones, on fuel the homes can spare (CK-809).

use super::*;
use crate::{
    contracts::ContractBook, daily_stage::BuildingMorning, fixtures, fuel::after_homes, supply,
    swap_tests,
};
use std::collections::BTreeMap;

fn method(rules: &Rules, id: &str) -> usize {
    let farm = rules.buildings.iter().find(|kind| kind.id == "farm");
    let mut methods = farm.unwrap().methods.iter();
    methods.position(|method| method.id == id).unwrap()
}

fn good(rules: &Rules, id: &str) -> usize {
    fixtures::good(rules, id)
}

/// The shipped rules with farms whose upkeep takes no wood, so that every load a test gives one is spare.
pub(crate) fn rules_without_farm_upkeep() -> Rules {
    let mut rules = shipped_rules();
    for cost in rules.building_costs.get_mut("farm").unwrap().values_mut() {
        (cost.timber, cost.wood) = (0, 0);
    }
    rules
}

/// A farm of one home with `levels` and `stock`, and the home warm for the year.
fn farm(rules: &Rules, levels: &[&str], stock: &[(&str, u64)]) -> PlaceState {
    let mut place = fixtures::place(rules, 1);
    let farm = swap_tests::add_building(rules, &mut place, "farm", 1);
    swap_tests::own(&mut place, farm, 0, 1);
    let building = &mut place.buildings[farm];
    building.method_levels.fill(0);
    for id in levels {
        building.method_levels[method(rules, id)] = 1;
    }
    sync_levels(rules, building);
    building.stock.fill(0);
    for &(id, units) in stock {
        building.stock[good(rules, id)] = units;
    }
    prepare_test_people(&mut place);
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.comfort_milli = 0;
    let line = month_of_heat(rules, &place, 0);
    place.pops[0].consumption.hearth_milli = line;
    place
}

/// The line of rule 2 for a home, in thousandths of heat.
fn month_of_heat(rules: &Rules, place: &PlaceState, pop: usize) -> u64 {
    let year = fuel::fuel_year_target(rules, place, &place.pops[pop]).unwrap();
    u64::try_from(year * u128::from(rules.fuel_near_pm) / 1000).unwrap()
}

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

const BOILER: [&str; 1] = ["bone_boiling"];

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
fn ck809_the_boiler_leaves_what_other_work_claims() {
    let rules = shipped_rules();
    let store = [("bone", 200), ("hardwood", 30), ("peat", 2)];
    let place = farm(&rules, &["bone_boiling", "fish_curing"], &store);
    let building = &place.buildings[0];
    let prices = &place.prices_milli;
    let spare = after_homes::spare_fuel(&rules, building, 768, prices).unwrap();
    let claims = supply::claimed_stock(&rules, building, 768, prices).unwrap();
    for id in ["hardwood", "peat"] {
        let index = good(&rules, id);
        let held = spare[&u32::try_from(index).unwrap()];
        assert_eq!(
            held.claimed + held.left,
            building.stock[index] * 1000,
            "{id}"
        );
        assert!(claims.whole[index] <= building.stock[index]);
    }
    let bare = farm(&rules, &BOILER, &store);
    let alone = after_homes::spare_fuel(&rules, &bare.buildings[0], 768, prices).unwrap();
    let left = |spare: &fuel::SpareFuel| spare.values().map(|held| held.left).sum::<u64>();
    assert!(left(&spare) < left(&alone));
}

#[test]
fn ck809_a_claim_is_used_before_the_spare_fuel() {
    let mut spare = BTreeMap::from([(
        3,
        after_homes::Spare {
            claimed: 700,
            left: 500,
            ..after_homes::Spare::default()
        },
    )]);
    after_homes::spend(&mut spare, 3, 600, false);
    assert_eq!(
        spare[&3],
        after_homes::Spare {
            claimed: 100,
            left: 500,
            ..after_homes::Spare::default()
        }
    );
    after_homes::spend(&mut spare, 3, 200, false);
    assert_eq!(
        spare[&3],
        after_homes::Spare {
            claimed: 0,
            left: 400,
            ..after_homes::Spare::default()
        }
    );
    after_homes::spend(&mut spare, 3, 150, true);
    assert_eq!(
        spare[&3],
        after_homes::Spare {
            claimed: 0,
            left: 250,
            ..after_homes::Spare::default()
        }
    );
}

#[test]
fn ck809_no_fuel_is_ordered_for_the_boiler_and_bone_is() {
    let rules = shipped_rules();
    let place = farm(&rules, &BOILER, &[]);
    let definition = rules.buildings.iter().find(|kind| kind.id == "farm");
    let building = &place.buildings[0];
    let prices = &place.prices_milli;
    let targets =
        supply::annual_targets(&rules, definition.unwrap(), building, 768, prices).unwrap();
    let bone = good(&rules, "bone");
    let of = |wanted: &dyn Fn(&supply::Input) -> bool| {
        let mut found = targets.iter().filter(|purpose| wanted(&purpose.input));
        let target = found.next().unwrap().target.clone();
        assert!(found.next().is_none());
        target
    };
    // 366 days of ten batches, each of twenty pounds.
    assert_eq!(
        of(&|input| matches!(input, supply::Input::Good(good) if *good == bone)),
        73_200.into()
    );
    let fuels: Vec<_> = targets
        .iter()
        .filter(|purpose| matches!(&purpose.input, supply::Input::Class { id, .. } if id == "fuel"))
        .map(|purpose| purpose.target.clone())
        .collect();
    assert_eq!(fuels, vec![0.into(), 0.into()]);
    let soap_tallow = of(
        &|input| matches!(input, supply::Input::Good(good) if *good == crate::fixtures::good(&rules, "tallow")),
    );
    assert_eq!(soap_tallow, 0.into());
}

#[test]
fn ck809_the_boiler_makes_no_room_for_fuel() {
    let rules = shipped_rules();
    let cap = |level: &str, id: &str| {
        let place = farm(&rules, &[level], &[]);
        let building = &place.buildings[0];
        let cap = daily_capacity::good_cap(&rules, building, good(&rules, id)).unwrap();
        assert_eq!(
            cap,
            building_good_cap(&rules, building, good(&rules, id)).unwrap()
        );
        cap
    };
    for (id, units) in [("peat", 8), ("manure", 2)] {
        assert_eq!(cap("bone_boiling", id), units, "{id}");
        assert_eq!(cap("meat_salting", id), units, "{id}");
    }
}

#[test]
fn ck809_the_rules_take_the_mark_only_beside_a_fuel() {
    let shipped = shipped_rules();
    let marked = shipped.buildings.iter().flat_map(|kind| {
        let methods = kind.methods.iter().filter(|method| method.fuel_after_homes);
        methods.map(|method| (kind.id.as_str(), method.id.as_str()))
    });
    let four = ["farm", "monastery", "nunnery", "demesne"].map(|kind| (kind, "bone_boiling"));
    assert_eq!(marked.collect::<Vec<_>>(), four);

    let refused = |change: &dyn Fn(&mut Method)| {
        let mut rules = shipped_rules();
        let boiler = method(&rules, "bone_boiling");
        let farm = rules.buildings.iter_mut().find(|kind| kind.id == "farm");
        change(&mut farm.unwrap().methods[boiler]);
        let error = rules.validate("economy rules").unwrap_err();
        assert!(
            error.problem.contains("fuel_after_homes"),
            "{}",
            error.problem
        );
    };
    refused(&|method| method.recipes[0].extra_inputs.clear());
    refused(&|method| method.recipes[0].input = RecipeInput::Good("hardwood".into()));
    refused(&|method| {
        let twice = method.recipes[0].extra_inputs[0].clone();
        method.recipes[0].extra_inputs.push(twice);
    });
}

#[test]
fn ck820_fuel_after_homes_allows_non_home_fuel_good_and_refuses_home_fuel() {
    let mut rules = shipped_rules();
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let boiler = farm
        .methods
        .iter()
        .find(|method| method.id == "bone_boiling")
        .unwrap();
    assert!(boiler.fuel_after_homes);
    assert_eq!(boiler.recipes.len(), 2);

    // Non-home-fuel good (tallow) as primary input passes validation.
    rules.validate("economy rules").unwrap();

    // Home-fuel good (peat) as primary input is refused.
    let farm = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let boiler = farm
        .methods
        .iter_mut()
        .find(|method| method.id == "bone_boiling")
        .unwrap();
    boiler.recipes[1].input = RecipeInput::Good("peat".into());
    let error = rules.validate("economy rules").unwrap_err();
    assert!(
        error.problem.contains("fuel_after_homes"),
        "{}",
        error.problem
    );
}

#[test]
fn ck809_the_boiler_spends_its_spare_once_over_the_day() {
    let rules = shipped_rules();
    let wood = good(&rules, "hardwood");
    let index = u32::try_from(wood).unwrap();
    let held = |place: &PlaceState| {
        let building = &place.buildings[0];
        after_homes::spare_fuel(&rules, building, 768, &place.prices_milli).unwrap()[&index]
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
    after_homes::spend_upkeep(account, &before, &BTreeMap::from([(wood, 0)]));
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
fn ck809_a_farm_nobody_owns_has_nobody_to_ask() {
    let rules = shipped_rules();
    let mut place = farm(&rules, &BOILER, &[]);
    place.pops[0].consumption.hearth_milli = 0;
    let asked = |place: &PlaceState| {
        let book = ContractBook::default();
        let locks = contracts::PlaceEstateLocks::snapshot(place, &book).unwrap();
        after_homes::homes_have_a_month(&rules, place, 0, &locks).unwrap()
    };
    assert!(!asked(&place));
    swap_tests::own(&mut place, 0, 0, 0);
    let (shares, _) = resolved_owner_shares_readonly(&place, 0).unwrap();
    assert!(shares.iter().all(|&share| share == 0), "{shares:?}");
    assert!(asked(&place));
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
fn ck809_a_months_reserve_beside_a_curer_keeps_bone_and_no_fuel_for_the_boiler() {
    let rules = shipped_rules();
    let store = [
        ("bone", 90_000),
        ("hardwood", 900),
        ("peat", 9000),
        ("white_fish", 90_000),
        ("sea_salt", 90_000),
    ];
    let reserve = |levels: &[&str]| {
        let place = farm(&rules, levels, &store);
        let building = &place.buildings[0];
        let month = ck_sim::exact_ratio::ExactRatio::from_signed(30, 366);
        let prices = &place.prices_milli;
        supply::reserve::thirty_day_reserve(&rules, building, 768, prices, &month, &building.stock)
            .unwrap()
    };
    let alone = reserve(&["fish_curing"]);
    let mut both = reserve(&["fish_curing", "bone_boiling"]);
    let boiler = method(&rules, "bone_boiling");
    let row = both.recipes.iter().position(|row| row.0 == boiler).unwrap();
    let (_, units) = both.recipes.remove(row);
    // A month of 73,200 pounds a year.
    assert_eq!(units[good(&rules, "bone")], 6000);
    assert_eq!(units.iter().sum::<u64>(), 6000);
    assert!(!alone.recipes.is_empty());
    assert_eq!(both.recipes, alone.recipes);
}

/// The morning's answer for the farm's work and look, with what the open estates of `book` lock.
fn asked_in_the_morning(rules: &Rules, place: &mut PlaceState, book: &ContractBook) {
    let locks = contracts::PlaceEstateLocks::snapshot(place, book).unwrap();
    let prices = place.prices_milli.clone();
    let asked = after_homes::to_ask(rules, place, &vec![true; place.buildings.len()]);
    after_homes::ask_in_the_morning(rules, place, &asked, &locks, 768, &prices).unwrap();
}

/// What the farm's look of the evening may burn, in thousandths by good.
fn for_the_look(rules: &Rules, place: &mut PlaceState, book: &ContractBook) -> Vec<u64> {
    let locks = contracts::PlaceEstateLocks::snapshot(place, book).unwrap();
    let prices = place.prices_milli.clone();
    after_homes::keep_for_the_looks(rules, place, &locks, 768, &prices).unwrap();
    let spare = after_homes::weighed(rules, place, 0, 768, &prices).unwrap();
    let left = spare
        .into_iter()
        .flat_map(|s| s.fuels)
        .map(|(_, held)| held.left);
    left.filter(|&left| left > 0).collect()
}

#[test]
fn ck809_a_look_burns_no_locked_wood_and_counts_no_locked_heat() {
    let rules = rules_without_farm_upkeep();
    let wood = good(&rules, "hardwood");
    let free = ContractBook::default();
    let mut place = farm(&rules, &[], &[("hardwood", 4)]);
    place.pops[0].id = 42;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    // The farm's four loads belong to the estate; one more comes free.
    let mut one_free = place.clone();
    one_free.buildings[0].stock[wood] += 1;
    asked_in_the_morning(&rules, &mut one_free, &book);
    assert_eq!(for_the_look(&rules, &mut one_free, &book), [1000]);
    let mut without = one_free.clone();
    asked_in_the_morning(&rules, &mut without, &free);
    assert_eq!(for_the_look(&rules, &mut without, &free), [5000]);

    // The home's month of heat is all in loads that the estate holds.
    let mut home = farm(&rules, &[], &[]);
    home.pops[0].id = 42;
    home.pops[0].consumption.hearth_milli = 0;
    home.pops[0].stock[wood] = month_of_heat(&rules, &home, 0).div_ceil(1000);
    let mut book = ContractBook::default();
    book.capture_estate(&home, 0).unwrap();
    home.buildings[0].stock[wood] = 5;
    asked_in_the_morning(&rules, &mut home, &free);
    assert_eq!(for_the_look(&rules, &mut home, &free), [5000]);
    asked_in_the_morning(&rules, &mut home, &book);
    assert_eq!(
        home.buildings[0].recipe_state.look_fuel,
        fuel::LookFuel::Refused
    );
    assert!(for_the_look(&rules, &mut home, &book).is_empty());
}

#[test]
fn ck809_the_evenings_look_keeps_the_mornings_answer() {
    let rules = rules_without_farm_upkeep();
    let wood = good(&rules, "hardwood");
    let book = ContractBook::default();
    // A home short in the morning and warm in the evening.
    let mut cold = farm(&rules, &[], &[("hardwood", 5)]);
    let line = cold.pops[0].consumption.hearth_milli;
    cold.pops[0].consumption.hearth_milli = line - 1;
    asked_in_the_morning(&rules, &mut cold, &book);
    cold.pops[0].consumption.hearth_milli = line;
    assert!(for_the_look(&rules, &mut cold, &book).is_empty());
    // The next morning has its own answer, and so has a look outside the day.
    after_homes::forget(&mut cold);
    assert_eq!(
        cold.buildings[0].recipe_state.look_fuel,
        fuel::LookFuel::NotAsked
    );
    assert_eq!(for_the_look(&rules, &mut cold, &book), [5000]);
    // Warm in the morning and short in the evening: the morning's yes holds.
    asked_in_the_morning(&rules, &mut cold, &book);
    cold.pops[0].consumption.hearth_milli = 0;
    assert_eq!(for_the_look(&rules, &mut cold, &book), [5000]);

    // Wood that comes during the day is not spare today; wood that goes is gone.
    let mut later = farm(&rules, &[], &[]);
    asked_in_the_morning(&rules, &mut later, &book);
    later.buildings[0].stock[wood] = 5;
    assert!(for_the_look(&rules, &mut later, &book).is_empty());
    let mut more = farm(&rules, &[], &[("hardwood", 2)]);
    asked_in_the_morning(&rules, &mut more, &book);
    more.buildings[0].stock[wood] = 7;
    assert_eq!(for_the_look(&rules, &mut more.clone(), &book), [2000]);
    more.buildings[0].stock[wood] = 1;
    assert_eq!(for_the_look(&rules, &mut more, &book), [1000]);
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

#[test]
fn ck809_a_look_pays_once_for_what_is_burnt() {
    let mut spare = BTreeMap::from([(3, after_homes::Spare::default())]);
    let mut take = |opened, milli, units, own| {
        let taken = after_homes::Taken {
            opened,
            milli,
            units,
            internal: 0,
        };
        after_homes::reckon(&mut spare, 3, taken, own).unwrap()
    };
    // The boiler pays for wood that lay open, and other work does not.
    assert_eq!(take(400, 272, 0, true), 272);
    assert_eq!(take(128, 28, 0, false), 0);
    // It opens a load and pays for its part; other work then pays for what it uses of the rest.
    assert_eq!(take(100, 300, 1, true), 300);
    assert_eq!(take(800, 500, 0, false), 500);
    // Other work opens a load, which it pays for whole; the boiler pays nothing for the rest of that one.
    assert_eq!(take(300, 400, 1, false), 300);
    assert_eq!(take(900, 272, 0, true), 0);
    // By use 272 + 300 + 500 + 300; of the two loads opened, the boiler's is not paid for as such.
    assert_eq!(after_homes::paid_by_use(Some(&spare), 3), (1372, 1));
}

/// A noon as the game runs it, with births, deaths and marriages after the day's work.
fn noon_of_the_game(rules: &Rules, state: &mut EconomyState, date: Date) {
    let place = &state.places[0];
    let id = || place.id.clone();
    let people = vec![population::Population::default(); place.pops.len()];
    let (named, shelter) = (
        BTreeMap::from([(id(), people)]),
        BTreeMap::from([(id(), 0)]),
    );
    let neighbours = BTreeMap::from([(id(), Vec::new())]);
    let land = BTreeMap::from([(id(), LandCounts::default())]);
    let inputs = JointDailyInputs {
        named: &named,
        quality: &BTreeMap::new(),
        shelter: &shelter,
        recruitment: &neighbours,
        disease_neighbours: &neighbours,
        disease_sea_neighbours: &neighbours,
        land: &land,
        trade: &neighbours,
        degree_hours: &shelter,
        seed: 0,
        latitudes: &BTreeMap::new(),
        marriage_law: false,
        grazing: grazing::GrazingAccess::all_open(),
    };
    run_joint_daily_economy(rules, state, date, &inputs).unwrap();
}

#[test]
fn ck809_nothing_of_the_mornings_answer_is_left_when_the_day_ends() {
    let rules = shipped_rules();
    let store = [("bone", 200), ("hardwood", 30)];
    for whole_game in [false, true] {
        let mut place = farm(&rules, &BOILER, &store);
        let cells: Vec<_> = place.pops.iter().map(|pop| pop.cells.clone()).collect();
        let start = ck_sim::GameTime::from_hours(0);
        let mut chance = ck_sim::Stream::new(0, "disease.place", start);
        let health = disease::seed_place(&rules.diseases.disease, &cells, &mut chance, false);
        for (pop, health) in place.pops.iter_mut().zip(health.unwrap()) {
            pop.disease_state = health;
        }
        let mut world = fixtures::world(vec![place]);
        rehydrate_market_prices(&rules, &mut world).unwrap();
        // The first of a month weighs every building's work, any other day what stands.
        for day in [1, 2] {
            let mut state = world.clone();
            let date = Date {
                year: 768,
                month: 3,
                day,
                hour: 12,
            };
            if whole_game {
                noon_of_the_game(&rules, &mut state, date);
            } else {
                run_daily_economy(&rules, &mut state, date).unwrap();
            }
            for building in &state.places[0].buildings {
                let recipes = &building.recipe_state;
                assert_eq!(recipes.look_fuel, fuel::LookFuel::NotAsked, "{whole_game}");
                assert!(recipes.spare_fuel.is_none());
                assert!(recipes.spare_tallow.is_none());
            }
            let saved = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
            assert_eq!(saved.places[0].buildings, state.places[0].buildings);
        }
    }
}
