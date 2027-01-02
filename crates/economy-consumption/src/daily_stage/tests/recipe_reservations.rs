//! Recipe inputs, named stock debits, and protected reserves.

use crate::daily_stage::morning_planning::{has_process_input, plan_place_morning};
use crate::daily_stage::recipe_output::finish_recipe_output;
use ck_economy_production::daily_production;
use std::collections::BTreeMap;

#[test]
fn ck519_processing_skip_reads_saved_stock_and_pantry() {
    use ck_sim::Canonical;
    let mut rules = ck_economy::fixtures::shipped();
    // Milk that spoils waits for the evening (CK-792). Here it keeps, so that noon churns it.
    let fresh = rules.clone();
    let milk = ck_economy::fixtures::good(&rules, "cow_milk");
    rules.goods[milk].spoil_ppm = 0;
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    place.buildings[farm].method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    let mut work = vec![Vec::new(); definition.methods.len()];
    work[method].push((0, ck_economy::fractions::Fraction::integer(1)));
    assert!(!has_process_input(
        &rules,
        definition,
        &place.buildings[farm],
        &work
    ));
    place.buildings[farm].stock[milk] = 1;
    assert!(has_process_input(
        &rules,
        definition,
        &place.buildings[farm],
        &work
    ));
    let farm_kind = fresh.buildings.iter().find(|kind| kind.id == "farm");
    assert!(!has_process_input(
        &fresh,
        farm_kind.unwrap(),
        &place.buildings[farm],
        &work
    ));
    let state = ck_economy::fixtures::world(vec![place]);
    let restored = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert!(has_process_input(
        &rules,
        definition,
        &restored.places[0].buildings[farm],
        &work
    ));
    let mut pantry = restored.places[0].buildings[farm].clone();
    pantry.stock[milk] = 0;
    pantry
        .recipe_state
        .pantry_milli
        .insert("cow_milk".into(), 1);
    assert!(has_process_input(&rules, definition, &pantry, &work));
}

#[test]
fn ck519_noon_cheaper_fuel_does_not_replace_the_reserved_member() {
    let mut rules = ck_economy::fixtures::shipped();
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "butter_making")
        .unwrap();
    rules.buildings[kind].methods[method]
        .annual_output
        .insert("oats".into(), 310);
    rules.buildings[kind].methods[method].recipes = vec![ck_economy::Recipe {
        input: crate::RecipeInput::Class("fuel".into()),
        input_units: 1000,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("oats".into(), 1000)]),
        season: None,
    }];
    let definition = &rules.buildings[kind];
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    ck_economy::fixtures::own(&mut place, farm, 0, 10);
    let building = &mut place.buildings[farm];
    building.method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, building);
    let wood = ck_economy::fixtures::good(&rules, "hardwood");
    let peat = ck_economy::fixtures::good(&rules, "peat");
    building.stock[wood] = 1;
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
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    prices[wood] = 1000;
    prices[peat] = 1_000_000;
    let mut morning = plan_place_morning(
        &rules,
        &place,
        &ck_economy::contracts::ContractBook::default(),
        &prices,
        3,
        &today,
    )
    .unwrap();
    assert_eq!(morning[farm].recipes.reservation.stock[wood], 1);
    place.buildings[farm].stock[peat] = 1;
    prices[peat] = 1;
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    morning[farm]
        .process_reserved(&rules, &mut place, farm, &prices, 3, &[1000], &rates)
        .unwrap();
    assert_eq!(place.buildings[farm].stock[wood], 0);
    assert_eq!(place.buildings[farm].stock[peat], 1);
}

#[test]
fn ck499_processing_rejects_invalid_exact_tools_before_consuming() {
    use ck_economy::fractions::Fraction;
    let rules = ck_economy::fixtures::shipped();
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].units = 5;
    place.buildings[farm].method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let mut plans = plan_place_morning(
        &rules,
        &place,
        &ck_economy::contracts::ContractBook::default(),
        &prices,
        4,
        &BTreeMap::new(),
    )
    .unwrap();
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let before = place.clone();
    assert!(
        plans[farm]
            .process_reserved_with_exact_tools(
                &rules,
                &mut place,
                farm,
                &prices,
                4,
                &[800],
                &[Fraction::ratio(1, 4)],
                &rates
            )
            .is_err()
    );
    assert_eq!(place, before);
}

#[test]
fn ck499_processing_multiplies_exact_tools_with_other_shortages() {
    use ck_economy::fractions::Fraction;
    let rules = ck_economy::fixtures::shipped();
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let farm = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 1);
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].units = 5;
    place.buildings[farm].method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    ck_economy::fixtures::own(&mut place, farm, 0, 1);
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect::<Vec<_>>();
    let rates =
        ck_economy_production::daily_recipe::recipe_credit_rates(&rules, definition).unwrap();
    let zeros = vec![0; rules.goods.len()];
    let holds = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let nominal = BTreeMap::from([(
        0,
        BTreeMap::from([("straw".into(), Fraction::integer(100_100))]),
    )]);
    let ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let result = finish_recipe_output(
        &rules,
        &mut place,
        farm,
        &prices,
        &[800],
        Some(&[Fraction::ratio(3, 4)]),
        &rates,
        &holds,
        &zeros,
        &zeros,
        &nominal,
        &BTreeMap::new(),
        &[],
        &zeros,
        &ck_economy_production::internal::consumption::workers_part::Theirs::default(),
        ck_economy::fixtures::noon(768, 3, 1),
        ledger,
    )
    .unwrap();
    let straw = ck_economy::fixtures::good(&rules, "straw");
    assert_eq!(result.produced[straw], 60);
}
