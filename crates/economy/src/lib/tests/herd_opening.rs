//! Tests for herd opening.

use super::*;

#[test]
fn herd_room_and_soft_limit_use_species_levels_and_shared_herders() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let farm = &mut rules.buildings[farm_index];
    farm.herds.get_mut("cattle").unwrap().maximum = 25;
    farm.herds.get_mut("sheep").unwrap().maximum = 150;
    let mut cattle = farm.methods[0].clone();
    cattle.annual_output.clear();
    cattle.score_share_pm.clear();
    cattle.herding = Some("cattle".into());
    cattle.herding_terrain = vec!["pasture".into()];
    cattle.herding_land_size = Some(2);
    cattle.producer = Some("peasant_labour".into());
    cattle.jobs[0].places = 2;
    let mut sheep = cattle.clone();
    sheep.herding = Some("sheep".into());
    sheep.herding_terrain = vec!["pasture".into(), "mountain".into()];
    sheep.herding_land_size = Some(2);
    let cattle_index = farm.methods.len();
    farm.methods.extend([cattle, sheep]);
    for species in &mut rules.herd_species {
        if species.animal == "cattle" || species.animal == "sheep" {
            species.head_per_herder = 10;
        }
    }
    let building = &mut state.places[0].buildings[0];
    let mut cattle_record = building.level_records[0].clone();
    cattle_record.method = u32::try_from(cattle_index).unwrap();
    let mut sheep_record = cattle_record.clone();
    sheep_record.number = 1;
    sheep_record.method += 1;
    sheep_record.ground = Some("mountain".into());
    building.level_records = vec![cattle_record, sheep_record].into();
    building.method_levels = vec![0; rules.buildings[farm_index].methods.len()];
    building.method_levels[cattle_index] = 1;
    building.method_levels[cattle_index + 1] = 1;
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 2);
    let cattle_index = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    let sheep_index = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "sheep")
        .unwrap();
    let rooms = herd_rooms(&rules, building).unwrap();
    assert_eq!(rooms[cattle_index], Some(25));
    assert_eq!(rooms[sheep_index], Some(75));
    let soft = herd_maximums(&rules, building).unwrap();
    assert_eq!(soft[cattle_index], Some(10));
    assert_eq!(soft[sheep_index], Some(10));
    let definition = &rules.buildings[farm_index];
    let pools = level_job_pools(definition, &working_method_levels(building).unwrap()).unwrap();
    let staffed = pool_staffing(&pools, &building.employment, &[20, 0, 0], 30).unwrap();
    let care = herding_care(definition, building, &pools, &staffed, "cattle", 30, 1000).unwrap();
    assert_eq!(care, ck_sim::exact_ratio::ExactRatio::from_signed(1, 3));
    building.level_records[1].paused = true;
    let soft = herd_maximums(&rules, building).unwrap();
    assert_eq!(soft[cattle_index], Some(20));
    assert_eq!(soft[sheep_index], Some(0));
    assert_eq!(herd_rooms(&rules, building).unwrap()[sheep_index], Some(75));
}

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
