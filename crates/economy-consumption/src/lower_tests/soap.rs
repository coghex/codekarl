//! Soap and the washing comfort class (CK-820, Part A tests 1–3).

use crate::comfort_groups::draw_with_locks;
use crate::daily_stage::morning_planning as daily_stage;
use crate::{OwnerTurn, PlaceState, RecipeInput, Rules, total_stored_goods};
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::fixtures::soap::rules_without_monastery_upkeep;
use ck_economy::fixtures::{
    flatten_pasture, good_at, prepare_test_people, shipped_production_fixture, shipped_rules,
    sync_levels,
};
use ck_economy::fractions::Fraction;
use ck_economy::internal::consumption::ledger_ops::comfort::{comfort_groups, group_of};
use ck_economy::internal::consumption_tests::church_light::month_lacks;
use ck_economy::{
    Recipe, contracts, daily_production, daily_recipe, fixtures, fixtures as bone_boiling,
    fixtures as swap_tests, level_job_pools,
};
use std::collections::BTreeMap;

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

fn monastery_with_boiler(rules: &Rules, clergy_people: u64, stock: &[(&str, u64)]) -> PlaceState {
    let mut place = fixtures::place(rules, 1);
    place.pops.truncate(1);
    place.pops[0].kind = "clergy".into();
    place.pops[0].workers = clergy_people;
    place.pops[0].dependents = 0;
    place.pops[0].employment.clear();
    place.pops[0].stock.fill(0);
    place.pops[0].consumption.comfort_milli = 0;
    let m = swap_tests::add_building(rules, &mut place, "monastery", 1);
    swap_tests::own(&mut place, m, 0, 1);
    let kind = rules
        .buildings
        .iter()
        .find(|k| k.id == "monastery")
        .unwrap();
    let boiler = kind
        .methods
        .iter()
        .position(|method| method.id == "bone_boiling")
        .unwrap();
    let building = &mut place.buildings[m];
    building.method_levels.fill(0);
    building.method_levels[boiler] = 1;
    sync_levels(rules, building);
    building.stock.fill(0);
    for &(id, units) in stock {
        building.stock[good_at(rules, id)] = units;
    }
    // The lamps have light opened for more than a month, so that no store is kept for them (CK-801).
    building.recipe_state.church_light = 1_000_000_000;
    prepare_test_people(&mut place);
    let heat = ck_economy::fuel::fuel_year_target(rules, &place, &place.pops[0]).unwrap();
    place.pops[0].consumption.hearth_milli =
        u64::try_from(heat * u128::from(rules.fuel_near_pm) / 1000).unwrap();
    place
}

fn clergy_light_near(rules: &Rules, place: &PlaceState, pop: usize) -> u128 {
    let groups = comfort_groups(rules, &place.pops[pop], None, &place.prices_milli).unwrap();
    let light = group_of(&groups, good_at(rules, "tallow")).unwrap();
    light
        .store
        .checked_mul(u128::from(rules.comfort_near_pm))
        .unwrap()
        .div_ceil(1000)
}

fn boil_day_morning(rules: &Rules, place: &PlaceState) -> daily_stage::BuildingMorning {
    let definition = rules
        .buildings
        .iter()
        .find(|k| k.id == place.buildings[0].kind)
        .unwrap();
    let pools = level_job_pools(definition, &place.buildings[0].method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1_000_000))
        .collect();
    let book = contracts::ContractBook::default();
    daily_stage::plan_place_morning(rules, place, &book, &place.prices_milli, 6, &today)
        .unwrap()
        .remove(0)
}

fn boil_day_noon(
    rules: &Rules,
    place: &mut PlaceState,
    plan: &mut daily_stage::BuildingMorning,
) -> Vec<u64> {
    let definition = rules
        .buildings
        .iter()
        .find(|k| k.id == place.buildings[0].kind)
        .unwrap();
    let rates = daily_recipe::recipe_credit_rates(rules, definition).unwrap();
    let factors = vec![1000; place.buildings[0].level_records.len()];
    let prices = place.prices_milli.clone();
    plan.process_reserved(rules, place, 0, &prices, 6, &factors, &rates)
        .unwrap();
    total_stored_goods(rules, place).unwrap()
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
fn ck820_light_first_allowance_wax_vs_tallow_and_protection() {
    let mut rules = rules_without_monastery_upkeep();
    let soap = good_at(&rules, "soap");
    let tallow = good_at(&rules, "tallow");
    let beeswax = good_at(&rules, "beeswax");

    // 5a: Owning homes (400 clergy -> 30-day light > 70 lb) lack 44 lb -> allowance 6 lb from 50 lb free tallow, boils 6.
    let mut short44 = monastery_with_boiler(&rules, 400, &[("tallow", 50), ("hardwood", 10)]);
    let near = clergy_light_near(&rules, &short44, 0);
    let mut tallow_units_for_gap = |gap: u128| {
        let deficit = near - gap * 1000;
        let whole = deficit / 1000;
        short44.pops[0].stock[tallow] = u64::try_from(whole).unwrap();
    };
    tallow_units_for_gap(44);
    let before44 = total_stored_goods(&rules, &short44).unwrap();
    let mut plan = boil_day_morning(&rules, &short44);
    let after44 = boil_day_noon(&rules, &mut short44, &mut plan);
    assert_eq!(after44[soap] - before44[soap], 6);

    // When beeswax wins the light price ranking and home has 5,000-unit light gap (1 wax via lack()),
    // rule 9c still reserves 5 lb tallow (not 1). With 8 lb free tallow -> allowance 3 lb, boils 3.
    let mut wax_rules = rules.clone();
    wax_rules.goods[beeswax].base_price = 10;
    wax_rules.goods[beeswax]
        .supplies
        .insert("light".into(), 5_000);
    wax_rules.validate("fixture").unwrap();
    let mut wax_case = monastery_with_boiler(&wax_rules, 400, &[("tallow", 8), ("hardwood", 10)]);
    wax_case.prices_milli[beeswax] = 1000;
    wax_case.prices_milli[tallow] = 1000;
    let gap_units = near - 5_000;
    assert_eq!(gap_units % 1000, 0);
    wax_case.pops[0].stock[tallow] = u64::try_from(gap_units / 1000).unwrap();
    let groups =
        comfort_groups(&wax_rules, &wax_case.pops[0], None, &wax_case.prices_milli).unwrap();
    let light = group_of(&groups, tallow).unwrap();
    assert_eq!(
        light
            .lack(light.held(&wax_case, 0).unwrap(), wax_rules.comfort_near_pm)
            .unwrap()
            .0,
        1
    );
    let before_wax = total_stored_goods(&wax_rules, &wax_case).unwrap();
    let mut wax_plan = boil_day_morning(&wax_rules, &wax_case);
    let after_wax = boil_day_noon(&wax_rules, &mut wax_case, &mut wax_plan);
    assert_eq!(after_wax[soap] - before_wax[soap], 3);

    // At the 30-day line -> boils 10 (the day's work); with 200 lb free -> still 10.
    for store in [50_u64, 200] {
        let mut at_line =
            monastery_with_boiler(&rules, 400, &[("tallow", store), ("hardwood", 10)]);
        at_line.pops[0].stock[tallow] = u64::try_from(near.div_ceil(1000)).unwrap();
        let before_line = total_stored_goods(&rules, &at_line).unwrap();
        let mut line_plan = boil_day_morning(&rules, &at_line);
        let after_line = boil_day_noon(&rules, &mut at_line, &mut line_plan);
        assert_eq!(after_line[soap] - before_line[soap], 10);
    }

    // 5c: 20 of 50 lb protected for another purpose -> excluded from allowance.
    // Give the monastery a synthetic recipe claiming 20 lb/year tallow in StockPlan so claimed_stock = 20.
    let monastery_kind = rules
        .buildings
        .iter_mut()
        .find(|k| k.id == "monastery")
        .unwrap();
    let mut claim_method = monastery_kind.methods[0].clone();
    claim_method.id = "tallow_candle_claim".into();
    claim_method.producer = claim_method.jobs.first().map(|job| job.id.clone());
    claim_method.fuel_after_homes = false;
    claim_method.recipes = vec![Recipe {
        input: RecipeInput::Good("tallow".into()),
        input_units: 20,
        input_denominator: 366,
        season: None,
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("beeswax".into(), 1000)]),
        physical_byproducts: Vec::new(),
        extra_inputs: Vec::new(),
    }];
    // Append a custom level in method_levels; only annual_targets/claimed_stock runs on it before pause/non-work.
    monastery_kind.methods.push(claim_method);
    let custom_idx = monastery_kind.methods.len() - 1;
    let mut protected = monastery_with_boiler(&rules, 400, &[("tallow", 50), ("hardwood", 10)]);
    protected.buildings[0].method_levels[custom_idx] = 1;
    sync_levels(&rules, &mut protected.buildings[0]);
    protected.buildings[0]
        .level_records
        .last_mut()
        .unwrap()
        .paused = true;
    protected.pops[0].stock[tallow] = u64::try_from((near - 25_000) / 1000).unwrap();
    let spare = spare_tallow(&rules, &protected);
    // 50 free physical -> 20 claimed -> 30 free -> minus 25 personal light reserve -> allowance 5 lb!
    assert_eq!(spare.claimed, 20_000);
    assert_eq!(spare.reserve, 25_000);
    assert_eq!(spare.left, 5_000);
    // Lamps short of 3 lb take 3 of the 30 free. Short of far more they keep the 30, not the 20 that are claimed already.
    leave_the_lamps_short(&mut protected, 3);
    assert_eq!(tallow_for_soap(&rules, &protected), (28_000, 2_000));
    protected.buildings[0].recipe_state.church_light = 0;
    protected.pops[0].workers = 1000;
    protected.pops[0].consumption.hearth_milli = 1_000_000_000;
    let clergy_near = clergy_light_near(&rules, &protected, 0);
    protected.pops[0].stock[tallow] = u64::try_from(clergy_near.div_ceil(1000)).unwrap();
    assert_eq!(tallow_for_soap(&rules, &protected), (30_000, 0));
    // Half a pound opened for the other work takes nothing off the 30 whole ones.
    let pantry = &mut protected.buildings[0].recipe_state.pantry_milli;
    pantry.insert("tallow".into(), 500);
    assert_eq!(tallow_for_soap(&rules, &protected), (30_000, 0));
}

/// The morning's answer for tallow at the first building.
fn spare_tallow(
    rules: &Rules,
    place: &PlaceState,
) -> ck_economy::internal::consumption::fuel::after_homes::SpareTallow {
    let book = contracts::ContractBook::default();
    let locks = PlaceEstateLocks::snapshot(place, &book).unwrap();
    let prices = &place.prices_milli;
    let answer = ck_economy::internal::consumption::fuel::after_homes::answer(
        rules, place, 0, &locks, 768, prices,
    )
    .unwrap();
    answer.unwrap().tallow.unwrap()
}

/// The reserve of tallow above which soap may take it, and what it may take, in thousandths.
fn tallow_for_soap(rules: &Rules, place: &PlaceState) -> (u64, u64) {
    let spare = spare_tallow(rules, place);
    (spare.reserve, spare.left)
}

/// Opens so much light that the lamps' month lacks `pounds` of tallow.
fn leave_the_lamps_short(place: &mut PlaceState, pounds: u128) {
    let lamps = 1 + place.pops[0].workers.div_ceil(25);
    let lacks = |light: u64| month_lacks(lamps, light, 768, 1000);
    let step = (0..10_000_u64).find(|step| lacks(step * 100) == pounds);
    place.buildings[0].recipe_state.church_light = step.unwrap() * 100;
}

#[test]
fn ck820_soap_leaves_the_church_its_month_of_light() {
    let rules = rules_without_monastery_upkeep();
    let [soap, tallow, beeswax] = ["soap", "tallow", "beeswax"].map(|id| good_at(&rules, id));
    let place = |pounds: u64| {
        let stock = [("tallow", pounds), ("hardwood", 10)];
        let mut place = monastery_with_boiler(&rules, 400, &stock);
        let near = clergy_light_near(&rules, &place, 0);
        place.pops[0].stock[tallow] = u64::try_from(near.div_ceil(1000)).unwrap();
        leave_the_lamps_short(&mut place, 3);
        place
    };
    // Below the church's line, at it and above it.
    assert_eq!(tallow_for_soap(&rules, &place(2)), (2_000, 0));
    assert_eq!(tallow_for_soap(&rules, &place(3)), (3_000, 0));
    let mut above = place(7);
    assert_eq!(tallow_for_soap(&rules, &above), (3_000, 4_000));
    let before = total_stored_goods(&rules, &above).unwrap();
    let mut plan = boil_day_morning(&rules, &above);
    let after = boil_day_noon(&rules, &mut above, &mut plan);
    assert_eq!(after[soap] - before[soap], 4);
    // Wax that burns before tallow covers the month, and so does light already opened.
    let mut wax = place(7);
    wax.buildings[0].stock[beeswax] = 50;
    wax.prices_milli[beeswax] = 1;
    assert_eq!(tallow_for_soap(&rules, &wax), (0, 7_000));
    let mut lit = place(7);
    lit.buildings[0].recipe_state.church_light = 1_000_000_000;
    assert_eq!(tallow_for_soap(&rules, &lit), (0, 7_000));
}

#[test]
fn ck820_only_what_pays_per_fuel_mid_run_mixed_fuels() {
    let rules = rules_without_monastery_upkeep();
    let soap = good_at(&rules, "soap");
    let tallow = good_at(&rules, "tallow");
    let hardwood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    let bone = good_at(&rules, "bone");

    // Soap 30 vs tallow 30 -> 0 boiled; exact break-even (57 vs 30, wood 1000 -> 27 == 27) -> 0 boiled;
    // above break-even (58) -> boils.
    for (soap_p, hw_p, want_soap) in [(30, 220, 0), (57, 1000, 0), (58, 1000, 1)] {
        let mut place = monastery_with_boiler(&rules, 0, &[("tallow", 1), ("hardwood", 1)]);
        place.prices_milli[soap] = soap_p;
        place.prices_milli[tallow] = 30;
        place.prices_milli[hardwood] = hw_p;
        let mut plan = boil_day_morning(&rules, &place);
        boil_day_noon(&rules, &mut place, &mut plan);
        assert_eq!(place.buildings[0].stock[soap], want_soap);
    }

    // When soap fails rule 10, bone gets the full worker-day and opening fuel cap.
    let mut bone_all = monastery_with_boiler(
        &rules,
        100,
        &[("tallow", 10), ("bone", 200), ("hardwood", 3)],
    );
    bone_all.pops[0].stock[good_at(&rules, "beeswax")] = 100;
    bone_all.prices_milli[soap] = 30;
    bone_all.prices_milli[tallow] = 30;
    let before_bone = total_stored_goods(&rules, &bone_all).unwrap();
    let mut bp = boil_day_morning(&rules, &bone_all);
    let after_bone = boil_day_noon(&rules, &mut bone_all, &mut bp);
    assert_eq!(after_bone[soap] - before_bone[soap], 0);
    assert_eq!(after_bone[tallow] - before_bone[tallow], 10); // +10 boiled from bone

    // Mixed-fuel mid-run case: soap 31, tallow 30, 10 lb tallow, 1 day work,
    // 135/1000 hardwood at 10 (0.27/lb < 1) + plentiful peat at 42 (1.62/lb >= 1)
    // -> boils 5 lb soap on hardwood alone, leaving peat and 0.5 day to bone boiling.
    let mut mixed =
        monastery_with_boiler(&rules, 100, &[("tallow", 10), ("bone", 200), ("peat", 100)]);
    mixed.pops[0].stock[good_at(&rules, "beeswax")] = 100;
    mixed.prices_milli[soap] = 31;
    mixed.prices_milli[tallow] = 30;
    mixed.prices_milli[hardwood] = 10;
    mixed.prices_milli[peat] = 42;
    mixed.buildings[0]
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 135);
    // Pass 1 (morning)
    let before_mix = total_stored_goods(&rules, &mixed).unwrap();
    let mut mp1 = boil_day_morning(&rules, &mixed.clone());
    let mut m1 = mixed.clone();
    let after_mix = boil_day_noon(&rules, &mut m1, &mut mp1);
    assert_eq!(after_mix[soap] - before_mix[soap], 5);
    assert_eq!(m1.buildings[0].stock[bone], 100); // 0.5 day = 5 batches = 100 bone -> +5 tallow

    // Pass 2 (plan_after on fresh morning with 0 morning reservations by simulating plan_after direct)
    let mut m2 = mixed.clone();
    let book = contracts::ContractBook::default();
    let locks = PlaceEstateLocks::snapshot(&m2, &book).unwrap();
    let spare = ck_economy::internal::consumption::fuel::after_homes::answer(
        &rules,
        &m2,
        0,
        &locks,
        768,
        &m2.prices_milli,
    )
    .unwrap()
    .unwrap();
    m2.buildings[0].recipe_state.spare_fuel = Some(spare.fuels);
    m2.buildings[0].recipe_state.spare_tallow = spare.tallow;
    let def = rules
        .buildings
        .iter()
        .find(|k| k.id == "monastery")
        .unwrap();
    let mut work = vec![Fraction::integer(0); def.methods.len()];
    let bb = def
        .methods
        .iter()
        .position(|m| m.id == "bone_boiling")
        .unwrap();
    work[bb] = Fraction::integer(1);
    let estate = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let plan2 = daily_recipe::plan_morning(
        &rules,
        def,
        &m2.buildings[0],
        &m2.prices_milli,
        6,
        &estate,
        &work,
    )
    .unwrap();
    let soap_batches: Fraction = plan2
        .recipes
        .iter()
        .filter(|r| r.method == bb && r.recipe == 1)
        .map(|r| r.plan.batches.clone())
        .fold(Fraction::integer(0), |a, b| a.add(&b));
    assert_eq!(soap_batches, Fraction::integer(5));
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
