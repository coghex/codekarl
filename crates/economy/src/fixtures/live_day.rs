//! The farm of a live day, and its butchers, which the tests of the day's stages share with those that run whole days.

use std::collections::BTreeMap;

use crate::Rules;

pub fn live_day_fixture() -> (Rules, crate::EconomyState) {
    let mut rules = crate::fixtures::rules();
    crate::fixtures::flatten_pasture(&mut rules);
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
    let farm = crate::fixtures::add_building(&rules, &mut place, "farm", 2);
    crate::fixtures::own(&mut place, farm, 0, 20);
    place.buildings[farm].method_levels[method] = 1;
    place.buildings[farm].method_levels[processing_method] = 1;
    crate::fixtures::sync_levels(&rules, &mut place.buildings[farm]);
    crate::fixtures::prepare_test_people(&mut place);
    let state = crate::fixtures::world(vec![place]);
    (rules, state)
}

/// The work of a whole pig in the data, and here with a level's ten days of work in place of four pigs' work.
pub const PIG: u64 = 800;
pub const DAYS: u64 = 10;
/// A pig's pork, in thousandths of a pound.
pub const PORK: u64 = 117_333;

/// What a farm has to work with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tools {
    Iron,
    /// A stone and a stick from the ground (CK-778).
    Local,
    Bare,
}

/// A farm with a butchers' level that has one man at work, so that `pigs` pigs are ten days' work with iron tools, and a
/// level that turns oats into mead.
pub fn butchers(tools: Tools, pigs: u64) -> (Rules, crate::EconomyState) {
    let (mut rules, mut state) = live_day_fixture();
    // Nobody is stronger or weaker than the data's worker, so a day's work is exactly a day.
    (rules.body.factor_min_pm, rules.body.factor_max_pm) = (1000, 1000);
    let kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let methods = &mut rules.buildings[kind].methods;
    let at = |methods: &[crate::Method], id: &str| {
        methods.iter().position(|item| item.id == id).unwrap()
    };
    let (butchering, processor) = (at(methods, "butchering"), at(methods, "test_oat_processor"));
    methods[butchering].jobs[0].places = 1;
    methods[processor].jobs[0].places = 1;
    let carcass = methods[butchering]
        .recipes
        .iter_mut()
        .find(|recipe| matches!(&recipe.input, crate::RecipeInput::Butcher(animal) if animal == "pigs"))
        .unwrap();
    assert_eq!(carcass.work_milli, PIG);
    assert_eq!(carcass.outputs_milli["pork"], PORK);
    carcass.work_milli = DAYS * 1000 / pigs;
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    let place = &mut state.places[0];
    // They eat every animal that is kept here.
    place.pops[0].culture = "connachta".into();
    let farm = &mut place.buildings[0];
    farm.method_levels.fill(0);
    farm.method_levels[butchering] = 1;
    farm.method_levels[processor] = 1;
    crate::fixtures::sync_levels(&rules, farm);
    farm.recipe_state.culture = Some("connachta".into());
    for heads in [
        &mut farm.herds,
        &mut farm.herd_birth_carries,
        &mut farm.herd_death_carries,
        &mut farm.herd_grazing_sums,
    ] {
        *heads = vec![0; rules.herd_species.len()];
    }
    let products = rules.herd_species.iter();
    farm.herd_product_carries = vec![0; products.map(|item| item.products.len()).sum()];
    farm.herds[pig(&rules)] = 40;
    let good = |id| crate::fixtures::good(&rules, id);
    farm.stock[good("oats")] = 1000;
    for id in ["iron_tools", "stone", "hardwood"] {
        farm.stock[good(id)] = 0;
        for pop in &mut place.pops {
            pop.stock[good(id)] = 0;
        }
    }
    match tools {
        Tools::Iron => farm.stock[good("iron_tools")] = 5,
        Tools::Local => farm.local_tools = crate::fixtures::BOTH,
        // Stone and hardwood in the store are no tools (CK-778).
        Tools::Bare => (farm.stock[good("stone")], farm.stock[good("hardwood")]) = (5, 5),
    }
    (rules, state)
}

pub fn pig(rules: &Rules) -> usize {
    rules
        .herd_species
        .iter()
        .position(|item| item.animal == "pigs")
        .unwrap()
}
