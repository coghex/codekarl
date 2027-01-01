//! Shared live-day production fixture.

use super::*;

pub(super) fn live_day_fixture() -> (Rules, crate::EconomyState) {
    let mut rules = crate::fixtures::rules();
    crate::tests::flatten_pasture(&mut rules);
    rules
        .seasons
        .insert("grain".into(), vec![0, 0, 1000, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let kind = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    let method = rules.buildings[kind]
        .methods
        .iter()
        .position(|item| item.id == "mixed_farming")
        .unwrap();
    let data = &mut rules.buildings[kind].methods[method];
    data.producer = Some("peasant_labour".into());
    data.annual_output = BTreeMap::from([("oats".into(), 310)]);
    data.made_by.clear();
    data.byproducts.clear();
    data.weight_byproducts.clear();
    let mut processor = data.clone();
    processor.id = "test_oat_processor".into();
    processor.annual_output.clear();
    processor.recipes = vec![crate::Recipe {
        input: crate::RecipeInput::Good("oats".into()),
        input_units: 1,
        input_denominator: 1,
        extra_inputs: vec![],
        physical_byproducts: vec![],
        work_milli: 1000,
        outputs_milli: BTreeMap::from([("mead".into(), 1000)]),
        season: None,
    }];
    let processing_method = rules.buildings[kind].methods.len();
    rules.buildings[kind].methods.push(processor);
    let mut place = crate::fixtures::place(&rules, 1);
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    crate::swap_tests::own(&mut place, farm, 0, 20);
    place.buildings[farm].method_levels[method] = 1;
    place.buildings[farm].method_levels[processing_method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    crate::tests::prepare_test_people(&mut place);
    let state = crate::fixtures::world(vec![place]);
    (rules, state)
}
