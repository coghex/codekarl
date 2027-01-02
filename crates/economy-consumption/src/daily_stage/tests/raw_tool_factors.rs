//! Exact raw output factors for tools, health, and crew strength.

use crate::daily_stage::morning_planning::plan_place_morning;
use crate::daily_stage::raw_place::{RawBuildingDay, RawPlaceDay};
use ck_economy::upkeep;
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness compares material output, its debit and water eligibility in one fixture."
)]
fn ck519_material_tools_use_today_ore_factor_and_water_has_no_nominal_supply() {
    let mut rules = ck_economy::fixtures::shipped();
    let ore = ck_economy::fixtures::good(&rules, "bog_ore");
    let shellfish = ck_economy::fixtures::good(&rules, "shellfish");
    for good in [ore, shellfish] {
        rules.goods[good].tags.push("tools".into());
        rules.goods[good].supplies.insert("tools".into(), 1000);
    }
    let kind = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    let ore_method = rules.buildings[kind]
        .methods
        .iter()
        .position(|item| item.id == "bog_ore_digging")
        .unwrap();
    let water_method = rules.buildings[kind]
        .methods
        .iter()
        .position(|item| item.id == "shore_gathering")
        .unwrap();
    rules.buildings[kind].methods[ore_method]
        .annual_output
        .insert("bog_ore".into(), 100_000);
    rules.seasons.insert("bog_ore".into(), vec![1000; 12]);
    let definition = &rules.buildings[kind];
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 5);
    place.buildings[farm].method_levels[ore_method] = 1;
    place.buildings[farm].method_levels[water_method] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    for record in &mut place.buildings[farm].level_records {
        record.paydays = 13;
    }
    let pools =
        ck_economy::level_job_pools(definition, &place.buildings[farm].method_levels).unwrap();
    let staffed = pools
        .iter()
        .map(|pool| pool.places * 1_000_000)
        .collect::<Vec<_>>();
    let zero = vec![0; rules.goods.len()];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let waters = crate::PlaceWaters::default();
    let today = BTreeMap::new();
    let locks = vec![ck_economy::daily_production::HoldSplit::default(); rules.goods.len()];
    let stage = RawBuildingDay {
        rules: &rules,
        definition,
        waters: &waters,
        seed: 42,
        place: "fixture",
        building_index: farm,
        date: ck_sim::Date {
            year: 768,
            month: 7,
            day: 1,
            hour: 0,
        },
        quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        scales: &[],
        reserved_stock: &zero,
        reserved_pantry_milli: &zero,
        locks: &locks,
    };
    let mut building = place.buildings[farm].clone();
    let index = building
        .level_records
        .iter()
        .position(|record| record.method as usize == ore_method)
        .unwrap();
    let whole = stage
        .nominal_wood(&building, &pools, &staffed, 1000, None)
        .unwrap();
    assert!(whole[index][ore] > 0);
    assert!(whole.iter().all(|row| row[shellfish] == 0));
    building.level_records[index].ore_factor_pm = 400;
    let reduced = stage
        .nominal_wood(&building, &pools, &staffed, 1000, None)
        .unwrap();
    assert!((reduced[index][ore] * 5).abs_diff(whole[index][ore] * 2) <= 5);
    let mut needs = [upkeep::DailyNeed {
        level: index,
        class: "tools".into(),
        milli: 5,
        own_supply_micro: 0,
    }];
    let used = upkeep::forestry_own_wood_daily(&rules, definition, &building, &reduced, &mut needs)
        .unwrap();
    assert!(used[index][ore] > 0);
    assert!(needs[0].own_supply_micro > 0);
    let mut unspent = building.clone();
    let mut spent = building.clone();
    let mut worn = building.clone();
    let mut repaired_work = building.clone();
    worn.condition.value = 30_000;
    let factors = vec![1000; building.level_records.len()];
    let full = ck_economy::internal::consumption::daily_production::accrue_raw_pooled(
        &rules,
        definition,
        &mut unspent,
        ore_method,
        ore,
        100_000,
        false,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        stage.date,
        (&pools, &staffed, 1000),
        &factors,
        0,
        prices[ore],
        None,
    )
    .unwrap();
    let net = ck_economy::internal::consumption::daily_production::accrue_raw_pooled(
        &rules,
        definition,
        &mut spent,
        ore_method,
        ore,
        100_000,
        false,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        stage.date,
        (&pools, &staffed, 1000),
        &factors,
        u128::from(used[index][ore]) * 1000,
        prices[ore],
        None,
    )
    .unwrap();
    let half = ck_economy::internal::consumption::daily_production::accrue_raw_pooled(
        &rules,
        definition,
        &mut worn,
        ore_method,
        ore,
        100_000,
        false,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        stage.date,
        (&pools, &staffed, 1000),
        &factors,
        0,
        prices[ore],
        None,
    )
    .unwrap();
    let share = ck_sim::exact_ratio::ExactRatio::from_signed(27, 50);
    let reduced = ck_economy::internal::consumption::daily_production::accrue_raw_pooled(
        &rules,
        definition,
        &mut repaired_work,
        ore_method,
        ore,
        100_000,
        false,
        &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        stage.date,
        (&pools, &staffed, 1000),
        &factors,
        0,
        prices[ore],
        Some(&share),
    )
    .unwrap();
    let full_ticks = u128::from(full) * ck_economy::daily_production::TICKS_PER_UNIT
        + unspent.production_carries[ore_method][ore];
    let half_ticks = u128::from(half) * ck_economy::daily_production::TICKS_PER_UNIT
        + worn.production_carries[ore_method][ore];
    assert!(full_ticks.abs_diff(half_ticks * 2) <= 1);
    let reduced_ticks = u128::from(reduced) * ck_economy::daily_production::TICKS_PER_UNIT
        + repaired_work.production_carries[ore_method][ore];
    assert!((full_ticks * 27).abs_diff(reduced_ticks * 50) < 50);
    assert_eq!(
        repaired_work.condition.production_value.current_milli,
        &unspent.condition.production_value.current_milli * share
    );
    assert_eq!(
        unspent.condition.production_value.current_milli,
        worn.condition.production_value.current_milli
    );
    assert!(net <= full);
    assert!(
        spent.production_carries[ore_method][ore] < unspent.production_carries[ore_method][ore]
            || net < full
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness compares both tool allocations on the same raw stage."
)]
fn ck499_raw_stage_applies_exact_tools_and_preserves_full_condition_value() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = ck_economy::fixtures::shipped();
    let farm_kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|m| m.id == "mixed_farming")
        .unwrap();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    rules.buildings[farm_kind].methods[method]
        .annual_output
        .insert("oats".into(), 120_000);
    rules.buildings[farm_kind].methods[method].resource = "none".into();
    rules.buildings[farm_kind].methods[method]
        .byproducts
        .clear();
    rules.buildings[farm_kind].methods[method]
        .weight_byproducts
        .clear();
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let definition = &rules.buildings[farm_kind];
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let index = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 5);
    place.buildings[index].method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[index]);
    place.buildings[index].level_records[0].paydays = 13;
    let pools =
        ck_economy::level_job_pools(definition, &place.buildings[index].method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(index).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let zero = vec![0; rules.goods.len()];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let waters = crate::PlaceWaters::default();
    let locks = vec![ck_economy::daily_production::HoldSplit::default(); rules.goods.len()];
    let stage = RawBuildingDay {
        scales: &[],
        rules: &rules,
        definition,
        waters: &waters,
        seed: 42,
        place: "fixture",
        building_index: index,
        date: ck_sim::Date {
            year: 768,
            month: 7,
            day: 2,
            hour: 0,
        },
        quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        reserved_stock: &zero,
        reserved_pantry_milli: &zero,
        locks: &locks,
    };
    let mut full = place.buildings[index].clone();
    let mut missing = full.clone();
    let need = ExactRatio::ONE;
    let zero_amount = ExactRatio::default();
    let full_tools = ck_economy::building_condition::allocate_production_tools(
        &need,
        &need,
        false,
        ck_economy::building_condition::PreferredTool::Iron,
    )
    .unwrap();
    let no_tools = ck_economy::building_condition::allocate_production_tools(
        &need,
        &zero_amount,
        false,
        ck_economy::building_condition::PreferredTool::Iron,
    )
    .unwrap();
    let full_result = stage
        .settle_with_tools(&mut full, None, Some(&[full_tools]))
        .unwrap();
    let missing_result = stage
        .settle_with_tools(&mut missing, None, Some(std::slice::from_ref(&no_tools)))
        .unwrap();
    assert!(full_result.output[oats] > 0);
    assert!(full_result.output[oats].abs_diff(2 * missing_result.output[oats]) <= 1);
    assert_eq!(
        missing_result.exact_level_factors.unwrap()[0],
        ck_economy::fractions::Fraction::ratio(1, 2)
    );
    assert_eq!(
        missing.condition.production_value.current_milli * num_bigint::BigInt::from(2),
        full.condition.production_value.current_milli
    );
    let book = ck_economy::contracts::ContractBook::default();
    let reserves = vec![zero.clone(); place.buildings.len()];
    let place_stage = RawPlaceDay {
        crews: &ck_economy::internal::consumption::daily_production::PresentCrews::new(),
        rules: &rules,
        contracts: &book,
        waters: &waters,
        seed: 42,
        date: stage.date,
        quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        reserved_stock: &reserves,
        reserved_pantry_milli: &reserves,
    };
    let mut debit_place = place.clone();
    let iron = ck_economy::fixtures::good(&rules, "iron_tools");
    debit_place.buildings[index].stock[iron] = 1;
    let stock_before = crate::total_stored_goods(&rules, &debit_place).unwrap();
    let mut tool_draw = zero.clone();
    tool_draw[iron] = 10;
    let tool_opened = upkeep::commit_production_tool_draws(
        &rules,
        &mut debit_place.buildings[index],
        &zero,
        &zero,
        &locks,
        &tool_draw,
    )
    .unwrap();
    let small_need = ExactRatio::from_signed(1, 100);
    let paid = ck_economy::building_condition::allocate_production_tools(
        &small_need,
        &small_need,
        false,
        ck_economy::building_condition::PreferredTool::Iron,
    )
    .unwrap();
    let paid_result = place_stage
        .settle_after_tool_debits(
            &mut debit_place,
            None,
            Some(&[vec![paid]]),
            Some(&tool_opened),
        )
        .unwrap();
    assert_eq!(paid_result.ledger.stock_before, stock_before);
    assert_eq!(paid_result.ledger.recipe_inputs_opened[iron], 1);
    assert!(
        ck_economy::daily_ledger::production_segment(
            ck_economy::daily_ledger::Phase::Raw,
            &paid_result.ledger
        )
        .is_some()
    );
    let place_result = place_stage
        .settle_with_tools(&mut place, None, Some(&[vec![no_tools]]))
        .unwrap();
    assert_eq!(
        place_result.ledger.produced[oats],
        missing_result.output[oats]
    );
    assert_eq!(
        place_result.exact_level_factors.unwrap()[index][0],
        ck_economy::fractions::Fraction::ratio(1, 2)
    );
    let mut invalid = place.buildings[index].clone();
    let original = invalid.clone();
    let bad = ck_economy::building_condition::ProductionTools {
        iron: ExactRatio::default(),
        pairs: ExactRatio::default(),
        missing: ExactRatio::default(),
        factor: ExactRatio::from_signed(1, 2),
    };
    assert!(
        stage
            .settle_with_tools(&mut invalid, None, Some(&[bad]))
            .is_err()
    );
    assert_eq!(invalid, original);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_raw_stage_fixes_short_tools_before_making_output() {
    let mut rules = ck_economy::fixtures::shipped();
    ck_economy::fixtures::flatten_pasture(&mut rules);
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let farm_type = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[farm_type]
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    rules.buildings[farm_type].methods[method].annual_output =
        BTreeMap::from([("oats".into(), 310)]);
    rules.buildings[farm_type].methods[method]
        .byproducts
        .clear();
    rules.buildings[farm_type].methods[method]
        .weight_byproducts
        .clear();
    let definition = &rules.buildings[farm_type];
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    ck_economy::fixtures::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, building);
    let wood = ck_economy::fixtures::good(&rules, "hardwood");
    building.stock[wood] = 1;
    building
        .monthly_make
        .insert(u32::try_from(wood).unwrap(), 1);
    let pools = ck_economy::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(farm).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let zeros = vec![0; rules.goods.len()];
    let mut reserved = zeros.clone();
    reserved[wood] = 1;
    let reserved_stock = vec![reserved];
    let reserved_pantry = vec![zeros];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let waters = crate::PlaceWaters::default();
    let contracts = ck_economy::contracts::ContractBook::default();
    let stage = RawPlaceDay {
        rules: &rules,
        contracts: &contracts,
        waters: &waters,
        seed: 42,
        date: ck_sim::Date {
            year: 768,
            month: 3,
            day: 1,
            hour: 0,
        },
        quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        crews: &ck_economy::internal::consumption::daily_production::PresentCrews::new(),
        reserved_stock: &reserved_stock,
        reserved_pantry_milli: &reserved_pantry,
    };
    let noon_locks = stage.noon_locks(&place).unwrap();
    let before = place.pops[0].consumption.food_history.expected_kcal();
    let result = stage.settle(&mut place).unwrap();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    assert_eq!(result.level_factors_pm, vec![vec![800]]);
    assert_eq!(result.ledger.produced[oats], 8);
    assert_eq!(result.ledger.recipe_inputs_opened.iter().sum::<u64>(), 0);
    assert_eq!(
        result.ledger.stock_after[oats],
        result.ledger.stock_before[oats] + 8
    );
    assert_eq!(place.buildings[farm].stock[wood], 1);
    let wood_id = u32::try_from(wood).unwrap();
    assert_eq!(
        noon_locks.building_good_split(farm, wood_id).unwrap().made,
        1
    );
    assert_eq!(
        noon_locks.building_available(farm, ck_economy::contracts::Resource::Good(wood_id), 1),
        Some(0)
    );
    // A later old-stock receipt does not replace the reserved make.
    assert_eq!(
        noon_locks.building_available(farm, ck_economy::contracts::Resource::Good(wood_id), 2),
        Some(1)
    );
    assert_eq!(
        noon_locks.building_good_split(farm, wood_id).unwrap().made,
        1
    );

    assert_eq!(
        place.buildings[farm].monthly_make[&u32::try_from(oats).unwrap()],
        8
    );
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal() - before,
        u128::from(rules.goods[oats].kcal) * 8
    );
    // The later receipt stays old when processing opens the bound make.
    place.buildings[farm].stock[wood] += 1;
    let held = noon_locks.building_good_split(farm, wood_id).unwrap();
    assert_eq!(
        ck_economy::daily_production::debit_reserved_building(
            &mut place.buildings[farm],
            wood,
            1,
            ck_economy::daily_production::HoldSplit::default(),
            held,
        ),
        Some(ck_economy::daily_production::HoldSplit::default())
    );
    assert_eq!(place.buildings[farm].stock[wood], 1);
    assert!(!place.buildings[farm].monthly_make.contains_key(&wood_id));
    let mut recipe_output = vec![0; rules.goods.len()];
    recipe_output[oats] = 2;
    let mut rates = vec![None; rules.goods.len()];
    rates[oats] = Some(ck_economy::fractions::Fraction::ratio(3, 2));
    let before_recipe = place.pops[0].consumption.food_history.expected_kcal();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    crate::route_daily_recipe(
        &rules,
        &mut place,
        farm,
        &recipe_output,
        &rates,
        ck_economy::fixtures::noon(768, 3, 1),
        &mut ledger,
    )
    .unwrap();
    assert_eq!(
        place.pops[0].consumption.food_history.expected_kcal() - before_recipe,
        3
    );
    assert_eq!(
        place.buildings[farm].monthly_make[&u32::try_from(oats).unwrap()],
        10
    );
}

#[test]
fn ck519_half_sickness_halves_daily_work_raw_and_tools() {
    let mut rules = ck_economy::fixtures::shipped();
    ck_economy::fixtures::flatten_pasture(&mut rules);
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    let spec = &mut rules.buildings[kind].methods[method];
    spec.jobs.truncate(1);
    spec.jobs[0].places = 1;
    let job = spec.jobs[0].id.clone();
    spec.producer = Some(job.clone());
    spec.annual_output = BTreeMap::from([("oats".into(), 310)]);
    spec.byproducts.clear();
    spec.weight_byproducts.clear();
    spec.gear_annual_milli.insert("tools".into(), 729_900);
    spec.recipes = vec![ck_economy::Recipe {
        input: crate::RecipeInput::Good("mead".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("ale".into(), 1000)]),
        season: None,
    }];
    let mut initial = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut initial, "farm", 1);
    ck_economy::fixtures::own(&mut initial, farm, 0, 1);
    initial.buildings[farm].method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut initial.buildings[farm]);
    initial.buildings[farm].employment[0].jobs = BTreeMap::from([(job, 1)]);
    // CK-499 requires iron tools for a full-strength tool supply.
    initial.buildings[farm]
        .recipe_state
        .pantry_milli
        .insert("iron_tools".into(), 10_000);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let zeros = vec![vec![0; rules.goods.len()]];
    let contracts = ck_economy::contracts::ContractBook::default();
    let waters = crate::PlaceWaters::default();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let run = |sickness| {
        let mut place = initial.clone();
        place.pops[0].consumption.sick_share_millionths = sickness;
        let today = ck_economy::internal::testing::sample_attendance(&mut place, false).unwrap();
        let plan = plan_place_morning(&rules, &place, &contracts, &prices, 3, &today).unwrap();
        let work = plan[farm].level_work[method][0].1.clone();
        let stage = RawPlaceDay {
            rules: &rules,
            contracts: &contracts,
            waters: &waters,
            seed: 42,
            date: ck_sim::Date {
                year: 768,
                month: 3,
                day: 1,
                hour: 0,
            },
            quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            prices: &prices,
            today: &today,
            crews: &ck_economy::internal::consumption::daily_production::PresentCrews::new(),
            reserved_stock: &zeros,
            reserved_pantry_milli: &zeros,
        };
        let result = stage.settle(&mut place).unwrap();
        let remaining = place.buildings[farm]
            .recipe_state
            .pantry_milli
            .get("iron_tools")
            .copied()
            .unwrap_or(0);
        (work, result.ledger.produced[oats], 10_000 - remaining)
    };
    let full = run(0);
    let half = run(500_000);
    assert_eq!(full.0, ck_economy::fractions::Fraction::integer(1));
    assert_eq!(half.0, ck_economy::fractions::Fraction::ratio(1, 2));
    assert_eq!((full.1, half.1), (10, 5));
    assert!(half.2 > 0);
    // The yearly schedule rounds each posted debit to a whole milliunit.
    assert!(full.2.abs_diff(2 * half.2) <= 1);
}

/// Thirty days of a one-level farm gathering shellfish with its places fully staffed, the work made a heavy job, the
/// output scaled by `scale` when given (CK-459 §2.4); returns the shellfish gathered.
fn thirty_days_of_oats(scale: Option<ck_sim::exact_ratio::ExactRatio>) -> u64 {
    let mut rules = ck_economy::fixtures::shipped();
    let peat = ck_economy::fixtures::good(&rules, "shellfish");
    let kind = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let field = rules.buildings[kind]
        .methods
        .iter()
        .position(|m| m.id == "shore_gathering")
        .unwrap();
    rules.buildings[kind].methods[field].jobs[0].activity = 4;
    rules.buildings[kind].methods[field]
        .annual_output
        .insert("shellfish".into(), 800_000);
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    let definition = &rules.buildings[kind];
    place.buildings[farm].method_levels = vec![0; definition.methods.len()];
    place.buildings[farm].method_levels[field] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    for record in &mut place.buildings[farm].level_records {
        record.paydays = 13;
    }
    let zero = vec![0; rules.goods.len()];
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let waters = crate::PlaceWaters::default();
    let today = BTreeMap::from([(
        (u32::try_from(farm).unwrap(), 0, "peasant_labour".to_owned()),
        10_000_000,
    )]);
    let locks = vec![ck_economy::daily_production::HoldSplit::default(); rules.goods.len()];
    let scales = scale.into_iter().collect::<Vec<_>>();
    let mut building = place.buildings[farm].clone();
    let mut total = 0;
    for day in 1..=30 {
        let stage = RawBuildingDay {
            rules: &rules,
            definition,
            waters: &waters,
            seed: 42,
            place: "fixture",
            building_index: farm,
            date: ck_sim::Date {
                year: 768,
                month: 6,
                day,
                hour: 0,
            },
            quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            prices: &prices,
            today: &today,
            scales: &scales,
            reserved_stock: &zero,
            reserved_pantry_milli: &zero,
            locks: &locks,
        };
        total += stage.settle(&mut building).unwrap().output[peat];
    }
    total
}

#[test]
fn a_heavy_crews_factor_scales_the_raw_output_it_makes() {
    let base = thirty_days_of_oats(None);
    assert!(base > 100, "the fixture gathers shellfish: {base}");
    let neutral = thirty_days_of_oats(Some(ck_sim::exact_ratio::ExactRatio::ONE));
    assert_eq!(neutral, base, "a factor of one changes nothing");
    // A strong full crew makes up to a tenth more, a weak one down to 85 per cent.
    let strong = thirty_days_of_oats(Some(ck_sim::exact_ratio::ExactRatio::from_signed(11, 10)));
    let weak = thirty_days_of_oats(Some(ck_sim::exact_ratio::ExactRatio::from_signed(17, 20)));
    assert!(
        (base * 109 / 100..=base * 111 / 100).contains(&strong),
        "{strong} against a base of {base}"
    );
    assert!(
        (base * 84 / 100..=base * 86 / 100).contains(&weak),
        "{weak} against a base of {base}"
    );
}
