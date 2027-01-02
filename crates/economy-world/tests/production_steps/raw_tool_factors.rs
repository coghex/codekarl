//! Tools, ore and sickness in the raw day of a place.

use ck_economy::contracts::{ContractBook, Resource};
use ck_economy::fractions::Fraction;
use ck_economy::internal::consumption::daily_production::PresentCrews;
use ck_economy::{
    FarmlandQuality, PlaceProductionLedger, PlaceWaters, Recipe, RecipeInput, level_job_pools,
};
use ck_economy_consumption::daily_stage::RawPlaceDay;
use ck_economy_consumption::internal::testing::plan_place_morning;
use ck_economy_consumption::route_daily_recipe;
use ck_economy_production::daily_production::{HoldSplit, debit_reserved_building};
use ck_economy_production::internal::testing::sample_attendance;
use ck_economy_world::fixtures::{
    add_building, flatten_pasture, good, noon, own, place, shipped, sync_levels,
};
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_raw_stage_fixes_short_tools_before_making_output() {
    let mut rules = shipped();
    flatten_pasture(&mut rules);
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
    let mut place = place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    sync_levels(&rules, building);
    let wood = good(&rules, "hardwood");
    building.stock[wood] = 1;
    building
        .monthly_make
        .insert(u32::try_from(wood).unwrap(), 1);
    let pools = level_job_pools(definition, &building.method_levels).unwrap();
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
    let waters = PlaceWaters::default();
    let contracts = ContractBook::default();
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
        quality_pm: &FarmlandQuality::uniform(rules.fertility_reference_pm),
        prices: &prices,
        today: &today,
        crews: &PresentCrews::new(),
        reserved_stock: &reserved_stock,
        reserved_pantry_milli: &reserved_pantry,
    };
    let noon_locks = stage.noon_locks(&place).unwrap();
    let before = place.pops[0].consumption.food_history.expected_kcal();
    let result = stage.settle(&mut place).unwrap();
    let oats = good(&rules, "oats");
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
        noon_locks.building_available(farm, Resource::Good(wood_id), 1),
        Some(0)
    );
    // A later old-stock receipt does not replace the reserved make.
    assert_eq!(
        noon_locks.building_available(farm, Resource::Good(wood_id), 2),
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
        debit_reserved_building(
            &mut place.buildings[farm],
            wood,
            1,
            HoldSplit::default(),
            held,
        ),
        Some(HoldSplit::default())
    );
    assert_eq!(place.buildings[farm].stock[wood], 1);
    assert!(!place.buildings[farm].monthly_make.contains_key(&wood_id));
    let mut recipe_output = vec![0; rules.goods.len()];
    recipe_output[oats] = 2;
    let mut rates = vec![None; rules.goods.len()];
    rates[oats] = Some(Fraction::ratio(3, 2));
    let before_recipe = place.pops[0].consumption.food_history.expected_kcal();
    let mut ledger =
        PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    route_daily_recipe(
        &rules,
        &mut place,
        farm,
        &recipe_output,
        &rates,
        noon(768, 3, 1),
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
    let mut rules = shipped();
    flatten_pasture(&mut rules);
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
    spec.recipes = vec![Recipe {
        input: RecipeInput::Good("mead".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("ale".into(), 1000)]),
        season: None,
    }];
    let mut initial = place(&rules, 1);
    let farm = add_building(&rules, &mut initial, "farm", 1);
    own(&mut initial, farm, 0, 1);
    initial.buildings[farm].method_levels[method] = 1;
    sync_levels(&rules, &mut initial.buildings[farm]);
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
    let contracts = ContractBook::default();
    let waters = PlaceWaters::default();
    let oats = good(&rules, "oats");
    let run = |sickness| {
        let mut place = initial.clone();
        place.pops[0].consumption.sick_share_millionths = sickness;
        let today = sample_attendance(&mut place, false).unwrap();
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
            quality_pm: &FarmlandQuality::uniform(rules.fertility_reference_pm),
            prices: &prices,
            today: &today,
            crews: &PresentCrews::new(),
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
    assert_eq!(full.0, Fraction::integer(1));
    assert_eq!(half.0, Fraction::ratio(1, 2));
    assert_eq!((full.1, half.1), (10, 5));
    assert!(half.2 > 0);
    // The yearly schedule rounds each posted debit to a whole milliunit.
    assert!(full.2.abs_diff(2 * half.2) <= 1);
}
