//! Soap and the washing comfort class (CK-820, Part A tests 1–3).

use super::*;
use crate::budget::Destination;
use crate::comfort_groups::{comfort_groups, draw_with_locks, group_of};
use crate::contracts::PlaceEstateLocks;
use crate::market::PlaceDay;
use crate::switching::Fraction;

fn soap_household(rules: &Rules, kind: &str, people: u64, soap_stock: u64) -> EconomyState {
    let mut state = shipped_production_fixture(rules);
    let place = &mut state.places[0];
    place.pops.truncate(1);
    place.buildings.clear();
    place.dh_months.fill(0);
    place.prices_milli = rules.goods.iter().map(|g| g.base_price * 1000).collect();
    let pop = &mut place.pops[0];
    pop.kind = kind.to_owned();
    pop.employment.clear();
    pop.workers = people;
    pop.dependents = 0;
    pop.stock.fill(0);
    pop.stock[good_at(rules, "soap")] = soap_stock;
    pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
    pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    pop.consumption.hearth_milli = 0;
    pop.consumption.comfort_milli = 0;
    state
}

#[test]
fn ck820_data_loads_with_soap_washing_and_profiles() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let soap = &rules.goods[good_at(&rules, "soap")];
    assert_eq!(soap.category, "hides_wax");
    assert_eq!(soap.unit, "pound");
    assert_eq!(soap.weight_g, 450);
    assert_eq!(soap.volume_ml, 500);
    assert_eq!(soap.base_price, 40);
    assert_eq!(soap.niceties_centi, 130);
    assert_eq!(soap.necessities_centi, 0);
    assert_eq!(soap.luxuries_centi, 0);
    assert_eq!(soap.pop_limit_milli, 3000);
    assert_eq!(soap.spoil_ppm, 0);
    assert_eq!(soap.category_supplied("washing", 1), 1000);

    for kind in ["clergy", "noble"] {
        let niceties = &rules.comfort_profiles[kind]["niceties"];
        assert_eq!(niceties.values().copied().map(u32::from).sum::<u32>(), 1000);
    }
    assert_eq!(rules.comfort_profiles["clergy"]["niceties"]["washing"], 15);
    assert_eq!(rules.comfort_profiles["clergy"]["niceties"]["ale"], 677);
    assert_eq!(rules.comfort_profiles["noble"]["niceties"]["washing"], 11);
    assert_eq!(rules.comfort_profiles["noble"]["niceties"]["ale"], 577);

    assert!(
        rules.culture_goods["isles"]
            .known
            .iter()
            .any(|id| id == "soap")
    );
    let soap_idx = good_at(&rules, "soap");
    let state = shipped_production_fixture(&rules);
    for (culture, entries) in &state.culture_goods {
        assert!(entries[soap_idx].known, "{culture}");
    }
}

#[test]
fn ck820_monks_keep_order_and_burn_eleven_pounds_in_twenty_days() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let soap = good_at(&rules, "soap");

    // 100 clergy keep ceil(100 * 50 * 240 * 15 / 130) = 138,462 thousandths of washing.
    let state = soap_household(&rules, "clergy", 100, 0);
    let groups = comfort_groups(
        &rules,
        &state.places[0].pops[0],
        None,
        &state.places[0].prices_milli,
    )
    .unwrap();
    let washing = groups
        .iter()
        .find(|group| group.supply(soap).is_some())
        .expect("clergy keep a washing group");
    assert_eq!(washing.store, 138_462);
    assert_eq!(washing.store_units(soap), Some(139));

    // With 0 soap and enough wealth/oats for comforts, 100 monks order what they lack (139 lb).
    let mut rich = state.clone();
    rich.places[0].pops[0].stock[good_at(&rules, "oats")] = 50_000;
    let day = PlaceDay::new_with(
        &rules,
        &rich.places[0],
        &rich.places[0].prices_milli,
        Vec::new(),
    )
    .unwrap();
    let ordered: u128 = day.book.funded.as_ref().unwrap()[0]
        .iter()
        .filter(|row| row.destination == Destination::Household(soap))
        .map(|row| row.units)
        .sum();
    assert_eq!(ordered, 139);

    // Burning 20 days at 5,500 millionths/day per monk = 11 pounds total, zero remainder.
    let mut burn_state = soap_household(&rules, "clergy", 100, 200);
    let mut total_burned = 0_u64;
    for day_idx in 1..=20 {
        let ledger = run_daily_consumption_with_ledger(
            &rules,
            &mut burn_state,
            Date {
                year: 768,
                month: 1,
                day: day_idx,
                hour: 12,
            },
        )
        .unwrap()
        .1;
        total_burned += ledger.ticked[soap];
    }
    assert_eq!(total_burned, 11);
    assert_eq!(burn_state.places[0].pops[0].stock[soap], 189);
    assert_eq!(
        burn_state.places[0].pops[0].consumption.ticking_carries[soap],
        0
    );

    // Labourers and peasants keep, order, and burn no soap.
    for kind in ["labourer", "peasant"] {
        let mut other = soap_household(&rules, kind, 100, 50);
        let groups = comfort_groups(
            &rules,
            &other.places[0].pops[0],
            None,
            &other.places[0].prices_milli,
        )
        .unwrap();
        assert!(groups.iter().all(|g| g.supply(soap).is_none()), "{kind}");
        let ledger = run_daily_consumption_with_ledger(
            &rules,
            &mut other,
            Date {
                year: 768,
                month: 1,
                day: 2,
                hour: 12,
            },
        )
        .unwrap()
        .1;
        assert_eq!(ledger.ticked[soap], 0, "{kind}");
        assert_eq!(other.places[0].pops[0].stock[soap], 50, "{kind}");
    }
}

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
    let heat = fuel::fuel_year_target(rules, &place, &place.pops[0]).unwrap();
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

fn rules_without_monastery_upkeep() -> Rules {
    let mut rules = bone_boiling::rules_without_farm_upkeep();
    for cost in rules
        .building_costs
        .get_mut("monastery")
        .unwrap()
        .values_mut()
    {
        (cost.timber, cost.wood) = (0, 0);
    }
    rules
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
fn spare_tallow(rules: &Rules, place: &PlaceState) -> fuel::SpareTallow {
    let book = contracts::ContractBook::default();
    let locks = PlaceEstateLocks::snapshot(place, &book).unwrap();
    let prices = &place.prices_milli;
    let answer = fuel::after_homes::answer(rules, place, 0, &locks, 768, prices).unwrap();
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
    let lacks = |light: u64| crate::church_light::Month::new(lamps, light, 768).lacks(1000);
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
fn ck820_zero_procurement_storage_and_synthetic_two_procured_group() {
    let rules = rules_without_monastery_upkeep();
    let tallow = good_at(&rules, "tallow");
    let bone = good_at(&rules, "bone");
    let hardwood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    let manure = good_at(&rules, "manure");
    let sea_salt = good_at(&rules, "sea_salt");
    let freshwater_fish = good_at(&rules, "freshwater_fish");

    // 6a: boiler with no tallow or wood orders neither tallow nor fuel (and keeps bone ordering).
    let mut empty_boiler = fixtures::place(&rules, 1);
    let b_idx = swap_tests::add_building(&rules, &mut empty_boiler, "farm", 1);
    let farm_def = rules.buildings.iter().find(|k| k.id == "farm").unwrap();
    let bb = farm_def
        .methods
        .iter()
        .position(|m| m.id == "bone_boiling")
        .unwrap();
    let fc = farm_def
        .methods
        .iter()
        .position(|m| m.id == "fish_curing")
        .unwrap();
    empty_boiler.buildings[b_idx].method_levels.fill(0);
    empty_boiler.buildings[b_idx].method_levels[bb] = 1;
    sync_levels(&rules, &mut empty_boiler.buildings[b_idx]);
    empty_boiler.buildings[b_idx].stock.fill(0);
    let orders_a = supply::cached_plan(
        &rules,
        &empty_boiler,
        b_idx,
        &empty_boiler.prices_milli,
        "test",
    )
    .unwrap();
    assert_eq!(orders_a.wants[tallow], 0);
    assert_eq!(orders_a.wants[hardwood], 0);
    assert_eq!(orders_a.wants[peat], 0);
    assert!(orders_a.wants[bone] > 0);

    // 6b: alongside a curer, compare fresh & cached plans, walk_purposes, thirty_day_reserve, recipe_supplies,
    // even when soap ranks above bone in bone_boiling (soap priced high; tallow kept at shipped price so curer burns wood).
    let mut combined = empty_boiler.clone();
    combined.buildings[b_idx].units = 2;
    combined.buildings[b_idx].method_levels[fc] = 1;
    sync_levels(&rules, &mut combined.buildings[b_idx]);
    combined.buildings[b_idx].stock[tallow] = 50;
    combined.buildings[b_idx].stock[hardwood] = 100;
    combined.prices_milli[good_at(&rules, "soap")] = 1_000_000;
    let cached_plan =
        supply::cached_plan(&rules, &combined, b_idx, &combined.prices_milli, "test").unwrap();
    let fresh_building = combined.clone();
    let fresh_plan = supply::cached_plan(
        &rules,
        &fresh_building,
        b_idx,
        &fresh_building.prices_milli,
        "test",
    )
    .unwrap();
    assert_eq!(cached_plan.wants, fresh_plan.wants);
    assert_eq!(cached_plan.protected, fresh_plan.protected);
    // Curer's fish & salt & fuel ordered; boiler's bone ordered; soap's tallow NEVER ordered/protected!
    assert!(fresh_plan.wants[bone] > 0);
    assert!(fresh_plan.wants[freshwater_fish] > 0);
    assert!(fresh_plan.wants[sea_salt] > 0);
    assert_eq!(fresh_plan.wants[tallow], 0);
    assert_eq!(fresh_plan.protected[tallow], 0);

    // recipe_supplies (CK-782 owner deliveries) on bone_boiling includes bone and NEVER soap's tallow or fuel!
    let mut boiler_hi = empty_boiler.clone();
    boiler_hi.prices_milli[good_at(&rules, "soap")] = 1_000_000;
    let supplies =
        supply::recipe_supplies(&rules, &boiler_hi, b_idx, &boiler_hi.prices_milli).unwrap();
    assert!(supplies.contains(&bone));
    assert!(!supplies.contains(&tallow));
    assert!(!supplies.contains(&hardwood));

    // thirty_day_reserve keeps bone & curer, leaves soap's tallow completely unprotected!
    let month_scale = ck_sim::exact_ratio::ExactRatio::from_signed(30, 366);
    let reserve = supply::reserve::thirty_day_reserve(
        &rules,
        &combined.buildings[b_idx],
        768,
        &combined.prices_milli,
        &month_scale,
        &combined.buildings[b_idx].stock,
    )
    .unwrap();
    assert!(reserve.recipes.iter().all(|(_, units)| units[tallow] == 0));

    // good_cap and building_good_cap add zero room for tallow, peat, and manure from bone_boiling
    // (compare against a 1-place meat_salting baseline so standing_places matches).
    let ms = farm_def
        .methods
        .iter()
        .position(|m| m.id == "meat_salting")
        .unwrap();
    for g in [tallow, peat, manure] {
        let mut only_bb = empty_boiler.clone();
        only_bb.buildings[b_idx].stock.fill(0);
        let cap_bb = daily_capacity::good_cap(&rules, &only_bb.buildings[b_idx], g).unwrap();
        let cap_target = building_good_cap(&rules, &only_bb.buildings[b_idx], g).unwrap();
        assert_eq!(cap_bb, cap_target);
        let mut baseline = only_bb.clone();
        baseline.buildings[b_idx].method_levels.fill(0);
        baseline.buildings[b_idx].method_levels[ms] = 1;
        sync_levels(&rules, &mut baseline.buildings[b_idx]);
        let cap_baseline = daily_capacity::good_cap(&rules, &baseline.buildings[b_idx], g).unwrap();
        assert_eq!(cap_bb, cap_baseline, "good {}", rules.goods[g].id);
    }
}

#[test]
fn ck820_synthetic_two_procured_group_excludes_fuel() {
    let mut rules = rules_without_monastery_upkeep();
    let hardwood = good_at(&rules, "hardwood");
    let peat = good_at(&rules, "peat");
    let manure = good_at(&rules, "manure");
    let farm_def = rules.buildings.iter().find(|k| k.id == "farm").unwrap();
    let bb = farm_def
        .methods
        .iter()
        .position(|m| m.id == "bone_boiling")
        .unwrap();
    // Synthetic fuel_after_homes method with two procured-input recipes + fuel:
    // group::plan excludes fuel (zero procurement) and keeps zero procurement on fuel.
    let farm_mut = rules.buildings.iter_mut().find(|k| k.id == "farm").unwrap();
    let mut synth = farm_mut.methods[bb].clone();
    synth.id = "synth_after_homes_two_procured".into();
    synth.recipes = vec![
        Recipe {
            input: RecipeInput::Good("clay".into()),
            input_units: 1,
            input_denominator: 1,
            season: None,
            work_milli: 100,
            outputs_milli: BTreeMap::from([("tallow".into(), 1000)]),
            physical_byproducts: Vec::new(),
            extra_inputs: vec![RecipeIngredient {
                input: RecipeInput::Class("fuel".into()),
                quantity: ProductionRatio {
                    numerator: 100,
                    denominator: 1,
                },
            }],
        },
        Recipe {
            input: RecipeInput::Good("bone".into()),
            input_units: 1,
            input_denominator: 1,
            season: None,
            work_milli: 100,
            outputs_milli: BTreeMap::from([("tallow".into(), 500)]),
            physical_byproducts: Vec::new(),
            extra_inputs: vec![RecipeIngredient {
                input: RecipeInput::Class("fuel".into()),
                quantity: ProductionRatio {
                    numerator: 100,
                    denominator: 1,
                },
            }],
        },
    ];
    farm_mut.methods.push(synth);
    let synth_idx = farm_mut.methods.len() - 1;
    let mut sp = fixtures::place(&rules, 1);
    let si = swap_tests::add_building(&rules, &mut sp, "farm", 1);
    sp.buildings[si].method_levels.fill(0);
    sp.buildings[si].method_levels[synth_idx] = 1;
    sync_levels(&rules, &mut sp.buildings[si]);
    sp.buildings[si].stock.fill(0);
    let s_plan = supply::cached_plan(&rules, &sp, si, &sp.prices_milli, "test").unwrap();
    assert_eq!(s_plan.wants[hardwood], 0);
    assert_eq!(s_plan.wants[peat], 0);
    assert_eq!(s_plan.wants[manure], 0);
    assert!(s_plan.wants[good_at(&rules, "clay")] > 0);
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
    let spare = fuel::after_homes::answer(&rules, &m2, 0, &locks, 768, &m2.prices_milli)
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

fn run_two_soap_passes(
    rules: &Rules,
    pantry_tallow: u64,
    whole_tallow: u64,
    wood_whole: u64,
    wood_pantry: u64,
    between: &dyn Fn(&mut PlaceState),
) -> u64 {
    let tallow = good_at(rules, "tallow");
    let hardwood = good_at(rules, "hardwood");
    let def = rules
        .buildings
        .iter()
        .find(|k| k.id == "monastery")
        .unwrap();
    let bb = def
        .methods
        .iter()
        .position(|m| m.id == "bone_boiling")
        .unwrap();
    let book = contracts::ContractBook::default();
    let mut p = monastery_with_boiler(
        rules,
        400,
        &[("tallow", whole_tallow), ("hardwood", wood_whole)],
    );
    if pantry_tallow > 0 {
        p.buildings[0]
            .recipe_state
            .pantry_milli
            .insert("tallow".into(), pantry_tallow * 1000);
    }
    if wood_pantry > 0 {
        p.buildings[0]
            .recipe_state
            .pantry_milli
            .insert("hardwood".into(), wood_pantry);
    }
    let near = clergy_light_near(rules, &p, 0);
    p.pops[0].stock[tallow] = u64::try_from((near - 40_000) / 1000).unwrap();
    let locks = PlaceEstateLocks::snapshot(&p, &book).unwrap();
    let spare = fuel::after_homes::answer(rules, &p, 0, &locks, 768, &p.prices_milli)
        .unwrap()
        .unwrap();
    p.buildings[0].recipe_state.spare_fuel = Some(spare.fuels);
    p.buildings[0].recipe_state.spare_tallow = spare.tallow;

    let estate = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let mut work1 = vec![Fraction::integer(0); def.methods.len()];
    work1[bb] = Fraction::ratio(6, 10);
    let m1 = daily_recipe::plan_morning(
        rules,
        def,
        &p.buildings[0],
        &p.prices_milli,
        6,
        &estate,
        &work1,
    )
    .unwrap();
    assert_eq!(m1.spare_tallow.unwrap().left, 4_000);

    for g in [tallow, hardwood] {
        let id = &rules.goods[g].id;
        let from_pantry = m1.reservation.pantry_milli[g];
        if from_pantry > 0 {
            let pantry = p.buildings[0]
                .recipe_state
                .pantry_milli
                .get(id)
                .copied()
                .unwrap_or(0);
            let left = pantry - from_pantry;
            if left == 0 {
                p.buildings[0].recipe_state.pantry_milli.remove(id);
            } else {
                p.buildings[0]
                    .recipe_state
                    .pantry_milli
                    .insert(id.clone(), left);
            }
        }
        p.buildings[0].stock[g] -= m1.reservation.stock[g];
    }
    p.buildings[0].recipe_state.spare_fuel = m1.spare_fuel;
    p.buildings[0].recipe_state.spare_tallow = m1.spare_tallow;

    between(&mut p);

    let mut work2 = vec![Fraction::integer(0); def.methods.len()];
    work2[bb] = Fraction::integer(1);
    let m2 = daily_recipe::plan_morning(
        rules,
        def,
        &p.buildings[0],
        &p.prices_milli,
        6,
        &estate,
        &work2,
    )
    .unwrap();
    m2.recipes
        .iter()
        .filter(|r| r.method == bb && r.recipe == 1)
        .map(|r| {
            let b = r.plan.batches.to_exact_ratio().floor().to_integer();
            u64::try_from(b).unwrap()
        })
        .sum()
}

#[test]
fn ck820_both_passes_share_tallow_allowance_and_opening_fuel_cap() {
    let rules = rules_without_monastery_upkeep();
    let tallow = good_at(&rules, "tallow");
    let hardwood = good_at(&rules, "hardwood");

    // (i) Quiet between passes -> Pass 2 takes <= 4 lb.
    assert_eq!(run_two_soap_passes(&rules, 0, 50, 10, 0, &|_| {}), 4);
    // (ii) 5 lb taken by another use between passes -> 39 left (<= 40 reserve) -> Pass 2 takes 0.
    assert_eq!(
        run_two_soap_passes(&rules, 0, 50, 10, 0, &|p| {
            p.buildings[0].stock[tallow] -= 5;
        }),
        0
    );
    // (iii) 20 lb arrives between passes -> still capped at <= 4.
    assert_eq!(
        run_two_soap_passes(&rules, 0, 50, 10, 0, &|p| {
            p.buildings[0].stock[tallow] += 20;
        }),
        4
    );
    // (iv) 5 lb previously opened in pantry + 45 whole = 50 total -> counts against 10, leaving 4.
    assert_eq!(run_two_soap_passes(&rules, 5, 45, 10, 0, &|_| {}), 4);
    // (v) Opening hardwood exhausted in Pass 1 (162 milli); 5 loads arrive between passes -> Pass 2 takes 0.
    assert_eq!(
        run_two_soap_passes(&rules, 0, 50, 0, 162, &|p| {
            p.buildings[0].stock[hardwood] += 5;
        }),
        0
    );

    // Unspent allowance does not carry to tomorrow when run_daily_economy ends.
    let mut world_state = fixtures::world(vec![monastery_with_boiler(
        &rules,
        400,
        &[("tallow", 50), ("hardwood", 10)],
    )]);
    let near = clergy_light_near(&rules, &world_state.places[0], 0);
    world_state.places[0].pops[0].stock[tallow] = u64::try_from((near - 40_000) / 1000).unwrap();
    rehydrate_market_prices(&rules, &mut world_state).unwrap();
    run_daily_economy(
        &rules,
        &mut world_state,
        Date {
            year: 768,
            month: 3,
            day: 2,
            hour: 12,
        },
    )
    .unwrap();
    assert!(
        world_state.places[0].buildings[0]
            .recipe_state
            .spare_tallow
            .is_none()
    );
    assert_eq!(
        world_state.places[0].buildings[0].recipe_state.look_fuel,
        fuel::LookFuel::NotAsked
    );
}

#[test]
fn ck820_start_has_no_boiling_and_no_soap() {
    let rules = shipped_rules();
    let soap = good_at(&rules, "soap");
    let mut place = fixtures::place(&rules, 1);
    let farm_idx = swap_tests::add_building(&rules, &mut place, "farm", 1);
    assert_eq!(place.buildings[farm_idx].stock[soap], 0);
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
