//! Morning milk, butter, and containers in the daily ledger.

use crate::daily_stage::morning_planning::plan_place_morning;
use crate::daily_stage::raw_place::RawBuildingDay;
use ck_economy_production::daily_production;
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_raw_stage_milks_daily_using_the_fixed_tools_factor() {
    let mut rules = ck_economy::fixtures::shipped();
    rules.seasons.insert("cow_milk".into(), vec![1000; 12]);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let milk = ck_economy::fixtures::good(&rules, "cow_milk");
    let mut place = ck_economy::fixtures::place(&rules, 1);
    place.pops[0].culture = "connachta".into();
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    ck_economy::fixtures::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, building);
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 100;
    building.recipe_state.culture = Some("connachta".into());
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
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let zero = vec![0; rules.goods.len()];
    let locks = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let waters = crate::PlaceWaters::default();
    let stage = RawBuildingDay {
        rules: &rules,
        definition,
        waters: &waters,
        seed: 42,
        place: "test",
        building_index: farm,
        date: ck_sim::Date {
            year: 768,
            month: 4,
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
    let mut morning = plan_place_morning(
        &rules,
        &place,
        &ck_economy::contracts::ContractBook::default(),
        &prices,
        4,
        &today,
    )
    .unwrap();
    assert_eq!(
        morning[farm]
            .herd_preview
            .as_ref()
            .unwrap()
            .recipe_state
            .culture
            .as_deref(),
        Some("connachta")
    );
    assert!(!morning[farm].milk_nominal[method].is_empty());
    let result = stage.settle(&mut place.buildings[farm]).unwrap();
    assert_eq!(result.level_factors_pm, vec![800]);
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let herd = morning[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut place,
            farm,
            &prices,
            4,
            &result.level_factors_pm,
            &vec![ck_economy::fractions::Fraction::integer(1); result.level_factors_pm.len()],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(herd.produced[milk], 80);
    assert_eq!(place.buildings[farm].herds[cattle], 100);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The full operation is kept together to preserve its ordered accounting."
)]
fn ck519_morning_milk_pays_containers_before_routing() {
    let mut rules = ck_economy::fixtures::shipped();
    rules.seasons.insert("cow_milk".into(), vec![1000; 12]);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "milking")
        .unwrap();
    let processor = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    rules.buildings[kind].methods[processor].recipes = vec![ck_economy::Recipe {
        input: crate::RecipeInput::Good("oats".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("mead".into(), 100_000)]),
        season: None,
    }];
    rules.buildings[kind].methods[processor]
        .containers_per_output
        .insert(
            "mead".into(),
            ck_economy::ProductionRatio {
                numerator: 1,
                denominator: 1000,
            },
        );
    rules.buildings[kind].methods[method]
        .containers_per_output
        .insert(
            "cow_milk".into(),
            ck_economy::ProductionRatio {
                numerator: 1,
                denominator: 1000,
            },
        );
    let definition = &rules.buildings[kind];
    let cattle = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "cattle")
        .unwrap();
    let milk = ck_economy::fixtures::good(&rules, "cow_milk");
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let mut place = ck_economy::fixtures::place(&rules, 1);
    place.pops[0].culture = "connachta".into();
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    ck_economy::fixtures::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    building.method_levels[processor] = 1;
    ck_economy::fixtures::sync_levels(&rules, building);
    building.stock[oats] = 1;
    building.herds = vec![0; rules.herd_species.len()];
    building.herds[cattle] = 25;
    building
        .recipe_state
        .pantry_milli
        .insert("hardwood".into(), 50);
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
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let mut morning = plan_place_morning(
        &rules,
        &place,
        &ck_economy::contracts::ContractBook::default(),
        &prices,
        4,
        &today,
    )
    .unwrap();
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let ledger = morning[farm]
        .process_morning_herd_with_exact_tools(
            &rules,
            &mut place,
            farm,
            &prices,
            4,
            &[1000, 1000],
            &[
                ck_economy::fractions::Fraction::integer(1),
                ck_economy::fractions::Fraction::integer(1),
            ],
            &rates,
        )
        .unwrap()
        .unwrap();
    assert_eq!(ledger.produced[milk], 80);
    assert_eq!(
        place.buildings[farm]
            .recipe_state
            .pantry_milli
            .get("hardwood"),
        None
    );
    assert!(
        ck_economy::daily_ledger::production_segment(ck_economy::daily_ledger::Phase::Raw, &ledger)
            .is_some()
    );
    let processing = morning[farm]
        .process_reserved(&rules, &mut place, farm, &prices, 4, &[1000, 1000], &rates)
        .unwrap();
    assert_eq!(processing.recipe_inputs_opened[oats], 1);
    assert_eq!(
        place.buildings[farm]
            .recipe_state
            .pantry_milli
            .get("hardwood"),
        None
    );
    assert_eq!(ledger.produced[milk], 80);
    assert_eq!(place.buildings[farm].current_made[milk], 80);
}
