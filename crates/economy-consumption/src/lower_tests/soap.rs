//! Soap and the washing comfort class (CK-820, Part A tests 1–3).

use crate::comfort_groups::draw_with_locks;
use crate::fixtures::soap_boilers::boil_day_morning;
use crate::fixtures::soap_boilers::boil_day_noon;
use crate::fixtures::soap_boilers::monastery_with_boiler;
use crate::{OwnerTurn, total_stored_goods};
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::fixtures::soap::rules_without_monastery_upkeep;
use ck_economy::fixtures::{flatten_pasture, good_at, shipped_production_fixture, shipped_rules};
use ck_economy::fractions::Fraction;
use ck_economy::{fixtures as bone_boiling, fixtures as swap_tests};
use ck_economy_production::daily_recipe;

#[test]
fn ck820_monks_fetch_soap_from_their_monastery_store_up_to_their_store() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let soap = good_at(&rules, "soap");
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.pops[0].kind = "clergy".into();
    place.pops[0].workers = 100;
    place.pops[0].dependents = 0;
    place.pops[0].stock.fill(0);
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();

    let monastery = swap_tests::add_building(&rules, place, "monastery", 1);
    swap_tests::own(place, monastery, 0, 1);
    place.buildings[monastery].stock[soap] = 200;

    let owners = vec![vec![0]; place.buildings.len()];
    let mut owners = owners;
    owners[monastery] = vec![1];
    let mut allowances = vec![vec![0; rules.goods.len()]; place.pops.len()];
    let locks = PlaceEstateLocks::default();
    let mut turn = OwnerTurn::default();
    let prices = place.prices_milli.clone();
    draw_with_locks(
        &rules,
        place,
        0,
        None,
        &prices,
        &owners,
        &mut allowances,
        &locks,
        &mut turn,
    )
    .unwrap();

    // 138,462 thousandths -> 139 whole pounds drawn home, leaving 61 in monastery store.
    assert_eq!(place.pops[0].stock[soap], 139);
    assert_eq!(place.buildings[monastery].stock[soap], 61);
}

#[test]
fn ck820_soap_recipe_and_tallow_fuel_exclusion() {
    let rules = rules_without_monastery_upkeep();
    let soap = good_at(&rules, "soap");
    let tallow = good_at(&rules, "tallow");
    let hardwood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    let monastery = rules
        .buildings
        .iter()
        .find(|k| k.id == "monastery")
        .unwrap();
    let boiler_idx = monastery
        .methods
        .iter()
        .position(|m| m.id == "bone_boiling")
        .unwrap();
    let method = &monastery.methods[boiler_idx];
    assert!(method.fuel_after_homes);
    assert_eq!(method.recipes.len(), 2);

    // 1 lb tallow + 27/1000 hardwood -> 1 lb soap (973 milli left).
    let mut place = monastery_with_boiler(&rules, 0, &[("tallow", 1), ("hardwood", 1)]);
    let mut plan = boil_day_morning(&rules, &place);
    boil_day_noon(&rules, &mut place, &mut plan);
    assert_eq!(place.buildings[0].stock[soap], 1);
    assert_eq!(place.buildings[0].stock[tallow], 0);
    assert_eq!(
        place.buildings[0].recipe_state.pantry_milli["hardwood"],
        973
    );

    // Equivalent peat (27 * 1000 / 700 = 39 milli ceil -> 961 left).
    let mut peat_place = monastery_with_boiler(&rules, 0, &[("tallow", 1), ("peat", 1)]);
    let mut peat_plan = boil_day_morning(&rules, &peat_place);
    boil_day_noon(&rules, &mut peat_place, &mut peat_plan);
    assert_eq!(peat_place.buildings[0].stock[soap], 1);
    assert_eq!(
        peat_place.buildings[0].recipe_state.pantry_milli["peat"],
        961
    );
    let _ = peat;

    // Abundant tallow (whole, opened, and prepaid in monthly_inputs) with 0 home fuel makes 0 soap.
    let mut no_wood = monastery_with_boiler(&rules, 0, &[("tallow", 50)]);
    no_wood.prices_milli[tallow] = 1;
    no_wood.buildings[0].stock[hardwood] = 0;
    no_wood.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("tallow".into(), 5_000);
    let mut prepaid_row = vec![Fraction::integer(0); rules.goods.len()];
    prepaid_row[tallow] = Fraction::ratio(1, 2);
    daily_recipe::Plan {
        batches: Fraction::integer(1),
        physical: vec![prepaid_row],
    }
    .post_debits(
        &mut no_wood.buildings[0].recipe_state,
        u32::try_from(boiler_idx).unwrap(),
    )
    .unwrap();
    let mut no_wood_plan = boil_day_morning(&rules, &no_wood);
    boil_day_noon(&rules, &mut no_wood, &mut no_wood_plan);
    assert_eq!(no_wood.buildings[0].stock[soap], 0);
    assert_eq!(no_wood.buildings[0].stock[tallow], 50);
}

#[test]
fn ck820_warmth_first_stops_both_recipes() {
    let rules = bone_boiling::rules_without_farm_upkeep();
    let soap = good_at(&rules, "soap");
    let tallow = good_at(&rules, "tallow");
    let hardwood = good_at(&rules, "hardwood");
    let bone = good_at(&rules, "bone");

    // 1 unit below the 83-thousandth month line -> neither bone nor soap runs, even if extra fuel/tallow arrives later.
    let mut cold = monastery_with_boiler(
        &rules,
        10,
        &[("tallow", 10), ("bone", 200), ("hardwood", 5)],
    );
    cold.pops[0].consumption.hearth_milli -= 1;
    let mut plan = boil_day_morning(&rules, &cold);
    cold.buildings[0].stock[hardwood] += 5;
    cold.buildings[0].stock[tallow] += 5;
    boil_day_noon(&rules, &mut cold, &mut plan);
    assert_eq!(cold.buildings[0].stock[soap], 0);
    assert_eq!(cold.buildings[0].stock[tallow], 15);
    assert_eq!(cold.buildings[0].stock[bone], 200);
    assert_eq!(cold.buildings[0].stock[hardwood], 10);

    // At exact equality -> passes.
    let mut eq_place = monastery_with_boiler(
        &rules,
        10,
        &[("tallow", 50), ("bone", 200), ("hardwood", 5)],
    );
    // Warm up light stock so reserve doesn't zero allowance:
    eq_place.pops[0].stock[tallow] = 50;
    let mut ep = boil_day_morning(&rules, &eq_place);
    boil_day_noon(&rules, &mut eq_place, &mut ep);
    assert!(eq_place.buildings[0].stock[soap] > 0);
}

#[test]
fn ck820_one_worker_two_recipes_shared_opening_fuel_cap() {
    let rules = rules_without_monastery_upkeep();
    let soap = good_at(&rules, "soap");
    let tallow = good_at(&rules, "tallow");
    let bone = good_at(&rules, "bone");
    let mut place = monastery_with_boiler(&rules, 0, &[("tallow", 1), ("bone", 100)]);
    place.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 299);
    let mut plan = boil_day_morning(&rules, &place);
    boil_day_noon(&rules, &mut place, &mut plan);
    // 299 heat = 27 heat (1 lb soap) + 272 heat (1 bone batch -> 1 lb tallow), total work 0.2 <= 1 day.
    assert_eq!(place.buildings[0].stock[soap], 1);
    assert_eq!(place.buildings[0].stock[tallow], 1);
    assert_eq!(place.buildings[0].stock[bone], 80);
    assert_eq!(
        place.buildings[0]
            .recipe_state
            .pantry_milli
            .get("hardwood")
            .copied()
            .unwrap_or(0),
        0
    );
}

#[test]
fn ck820_pay_in_play_debit_preserves_old_made_split() {
    let rules = rules_without_monastery_upkeep();
    let soap = good_at(&rules, "soap");
    let tallow = good_at(&rules, "tallow");
    let mut place = monastery_with_boiler(&rules, 100, &[("tallow", 10), ("hardwood", 1)]);
    place.pops[0].stock[good_at(&rules, "beeswax")] = 100;
    // Run full morning+noon day before payday:
    let before = total_stored_goods(&rules, &place).unwrap();
    let mut plan = boil_day_morning(&rules, &place);
    let after = boil_day_noon(&rules, &mut place, &mut plan);
    assert_eq!(after[soap] - before[soap], 10);
    assert_eq!(place.buildings[0].stock[tallow], 0);
    assert!(place.buildings[0].recipe_state.spare_tallow.is_none());
}
