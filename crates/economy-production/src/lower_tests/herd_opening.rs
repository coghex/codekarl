//! Tests for herd opening.

use crate::fixtures::{flatten_pasture, shipped_production_fixture, shipped_rules};
use crate::{Recipe, RecipeInput, opening_recipes};
use std::collections::BTreeMap;

#[test]
fn opening_processor_projection_shares_milking_capacity_between_herds() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let state = shipped_production_fixture(&rules);
    rules.seasons.insert(
        "one_month".into(),
        vec![0, 0, 0, 0, 1000, 0, 0, 0, 0, 0, 0, 0],
    );
    let cow_milk = rules
        .goods
        .iter()
        .position(|good| good.id == "cow_milk")
        .unwrap();
    let wool = rules
        .goods
        .iter()
        .position(|good| good.id == "wool")
        .unwrap();
    rules.goods[cow_milk].base_price = 60;
    rules.goods[wool].base_price = 100;
    let farm = &mut rules.buildings[0];
    farm.herds.get_mut("cattle").unwrap().maximum = 25;
    farm.herds.get_mut("sheep").unwrap().maximum = 150;
    let mut herd = farm.methods[0].clone();
    herd.grows = false;
    herd.annual_output.clear();
    herd.score_share_pm.clear();
    herd.herding = Some("sheep".into());
    herd.herding_terrain = vec!["pasture".into()];
    herd.herding_land_size = Some(2);
    herd.producer = Some("peasant_labour".into());
    herd.jobs[0].places = 2;
    let mut cow = herd.clone();
    cow.herding = Some("cattle".into());
    let mut milk = herd.clone();
    milk.herding = None;
    milk.herding_terrain.clear();
    milk.herding_land_size = None;
    milk.recipes = vec![
        Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: RecipeInput::Milk("cattle".into()),
            work_milli: 2400,
            outputs_milli: BTreeMap::from([("cow_milk".into(), 120_000)]),
            season: Some("one_month".into()),
        },
        Recipe {
            input_units: 1,
            input_denominator: 1,
            extra_inputs: Vec::new(),
            physical_byproducts: Vec::new(),
            input: RecipeInput::Milk("sheep".into()),
            work_milli: 750,
            outputs_milli: BTreeMap::from([("wool".into(), 120_000)]),
            season: Some("one_month".into()),
        },
    ];
    let index = farm.methods.len();
    farm.methods.extend([herd, cow, milk]);
    let farm = &rules.buildings[0];
    let mut sheep_record = state.places[0].buildings[0].level_records[0].clone();
    sheep_record.method = u32::try_from(index).unwrap();
    let mut cow_record = sheep_record.clone();
    cow_record.method += 1;
    let mut milk_record = sheep_record.clone();
    milk_record.method += 2;
    milk_record.ground = None;
    let sheep_only = opening_recipes::project(
        &rules,
        farm,
        &[sheep_record.clone(), milk_record.clone()],
        "connachta",
        768,
        1,
    )
    .unwrap();
    let mixed = opening_recipes::project(
        &rules,
        farm,
        &[sheep_record, cow_record, milk_record],
        "connachta",
        768,
        1,
    )
    .unwrap();
    assert_eq!(
        sheep_only[wool],
        ck_sim::exact_ratio::ExactRatio::from(9920)
    );
    assert_eq!(mixed[wool], sheep_only[wool]);
    assert_eq!(mixed[cow_milk], ck_sim::exact_ratio::ExactRatio::ZERO);
}
