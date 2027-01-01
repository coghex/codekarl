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
fn herding_candidates_require_fertility_even_on_forest() {
    let mut rules = shipped_rules();
    let farm = &mut rules.buildings[0];
    let mut pigs = farm.methods[0].clone();
    pigs.id = "pig_keeping".into();
    pigs.resource = "forest".into();
    pigs.cells_per_level = None;
    pigs.herding = Some("pigs".into());
    pigs.herding_terrain = vec!["forest".into()];
    pigs.herding_land_size = Some(2);
    pigs.producer = Some("peasant_labour".into());
    pigs.annual_output.clear();
    pigs.score_share_pm.clear();
    pigs.size_units = 1;
    let pig_index = farm.methods.len();
    farm.methods.push(pigs);
    let land = LandCounts {
        land_cells: BTreeMap::from([("forest".into(), 2)]),
        fertility_pm: BTreeMap::from([("forest".into(), 0)]),
        fertile_cells: 0,
        fertile_cells_by_terrain: BTreeMap::new(),
        sea: 0,
        ..Default::default()
    };
    let budget = land_claims::LandBudget::new(&land);
    let candidates = level_candidates(
        &rules,
        &rules.buildings[0],
        &land,
        0,
        &FarmlandQuality::uniform(550),
        &vec![0; rules.buildings[0].methods.len()],
        Some(&budget),
        1,
        &[],
        None,
        (1, 1),
        None,
    )
    .unwrap();
    assert!(
        !candidates
            .iter()
            .any(|candidate| candidate.index == pig_index)
    );
    let mut fertile = land.clone();
    fertile.fertility_pm.insert("forest".into(), 2000);
    let budget = land_claims::LandBudget::new(&fertile);
    let candidates = level_candidates(
        &rules,
        &rules.buildings[0],
        &fertile,
        0,
        &FarmlandQuality::uniform(550),
        &vec![0; rules.buildings[0].methods.len()],
        Some(&budget),
        1,
        &[],
        None,
        (1, 1),
        None,
    )
    .unwrap();
    assert!(
        candidates
            .iter()
            .any(|candidate| candidate.index == pig_index
                && candidate.terrain.as_deref() == Some("forest"))
    );
    let excluded = std::collections::BTreeSet::from(["pigs".to_owned()]);
    let candidates = level_candidates(
        &rules,
        &rules.buildings[0],
        &fertile,
        0,
        &FarmlandQuality::uniform(550),
        &vec![0; rules.buildings[0].methods.len()],
        Some(&budget),
        1,
        &[],
        None,
        (1, 1),
        Some(&excluded),
    )
    .unwrap();
    assert!(
        !candidates
            .iter()
            .any(|candidate| candidate.index == pig_index)
    );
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

#[test]
fn payday_breeds_at_the_herder_limit_in_the_month_just_ended() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let farm = &mut rules.buildings[farm_index];
    farm.herds.get_mut("cattle").unwrap().maximum = 25;
    let mut herding = farm.methods[0].clone();
    herding.id = "test_cattle_herding".into();
    herding.grows = false;
    herding.size_units = 1;
    herding.annual_output.clear();
    herding.made_by.clear();
    herding.score_share_pm.clear();
    herding.herding = Some("cattle".into());
    herding.herding_terrain = vec!["pasture".into()];
    herding.herding_land_size = Some(2);
    herding.producer = Some("peasant_labour".into());
    herding.jobs[0].places = 2;
    let method_index = farm.methods.len();
    farm.methods.push(herding);
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    let building = &mut state.places[0].buildings[0];
    building.level_records[0].method = u32::try_from(method_index).unwrap();
    building.level_records[0].unpaid_work.clear();
    building.method_levels = vec![0; rules.buildings[farm_index].methods.len()];
    building.method_levels[method_index] = 1;
    building.production_carries.push(vec![0; rules.goods.len()]);
    let (suitability, grazing) = derive_level_sums(
        &rules,
        &rules.buildings[farm_index],
        &building.level_records,
    )
    .unwrap();
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    building.herds.fill(0);
    building.herds[cattle] = 25;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.employment[0]
        .jobs
        .insert("peasant_labour".into(), 2);
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 1,
            month: 4,
            day: 1,
            hour: 0,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].buildings[0].herds[cattle], 27);
}

#[test]
fn payday_keeps_roomless_survivors_and_applies_the_extra_die_off() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm_index = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    let farm = &mut rules.buildings[farm_index];
    let mut herding = farm.methods[0].clone();
    herding.id = "test_cattle_herding".into();
    herding.grows = false;
    herding.annual_output.clear();
    herding.made_by.clear();
    herding.score_share_pm.clear();
    herding.herding = Some("cattle".into());
    herding.herding_terrain = vec!["pasture".into()];
    herding.herding_land_size = Some(2);
    herding.producer = Some("peasant_labour".into());
    farm.methods.push(herding);
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    let building = &mut state.places[0].buildings[0];
    building.levels = 0;
    building.units = 0;
    building.level_records.clear();
    building.method_levels = vec![0; rules.buildings[farm_index].methods.len()];
    building.production_carries.clear();
    building.method_suitability.clear();
    building.herd_grazing_sums.fill(0);
    building.herds.fill(0);
    building.herds[cattle] = 12;
    building.herd_birth_carries.fill(0);
    building.herd_death_carries.fill(0);
    building.employment.fill(Employment::default());
    let ledger = run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 1,
            month: 4,
            day: 1,
            hour: 0,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].buildings[0].herds[cattle], 11);
    assert_eq!(ledger.places[0].herd_slaughter[cattle], 0);
}

#[test]
fn opening_fleece_uses_the_month_before_the_first_payday() {
    for (month, hour, season, expected) in [
        (1, 0, &[6][..], 50_000),
        (7, 0, &[6][..], 110_000),
        (7, 0, &[5, 6][..], 110_000),
        (1, 13, &[6][..], 60_000),
    ] {
        let date = Date {
            year: 768,
            month,
            day: 1,
            hour,
        };
        assert_eq!(
            opening_fleece_for_payday(10, first_payday_for_start(date), season).unwrap(),
            expected
        );
    }
}

#[test]
fn seeded_fleece_and_first_payday_do_not_count_december_twice() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let farm = &mut state.places[0].buildings[0];
    farm.recipe_state.fleece.insert("sheep".into(), 50_000);
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 1,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert_eq!(
        state.places[0].buildings[0].recipe_state.fleece["sheep"],
        50_000
    );
}

/// The processors that would come with each herding level of a demesne of `ulaid` people with room for `units_left`
/// more units, when it holds `held` already.
fn herd_companions(held: &[&str], units_left: u32) -> BTreeMap<String, Vec<String>> {
    let rules = shipped_rules();
    let demesne = rules
        .buildings
        .iter()
        .find(|building| building.id == "demesne")
        .unwrap();
    let ground = ["pasture", "forest"];
    let land = LandCounts {
        land_cells: ground.map(|id| (id.to_owned(), 100)).into(),
        fertility_pm: ground.map(|id| (id.to_owned(), 100_000)).into(),
        fertile_cells: 200,
        fertile_cells_by_terrain: ground.map(|id| (id.to_owned(), 100)).into(),
        ..Default::default()
    };
    let mut assigned = vec![0; demesne.methods.len()];
    let records = held
        .iter()
        .zip(0..)
        .map(|(id, number)| {
            let method = demesne.methods.iter().position(|m| m.id == *id).unwrap();
            assigned[method] += 1;
            let ground = demesne.methods[method].herding.is_some();
            opening_level_selection::opening_level(
                number,
                method,
                ground.then(|| "pasture".to_owned()),
                BTreeMap::new(),
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    level_candidates(
        &rules,
        demesne,
        &land,
        0,
        &FarmlandQuality::uniform(1000),
        &assigned,
        Some(&land_claims::LandBudget::new(&land)),
        units_left,
        &records,
        Some("ulaid"),
        (768, 10),
        None,
    )
    .unwrap()
    .into_iter()
    .filter(|candidate| demesne.methods[candidate.index].herding.is_some())
    .map(|candidate| {
        let id = |method: &usize| demesne.methods[*method].id.clone();
        let companions = candidate.accompanies.iter().map(id).collect();
        (id(&candidate.index), companions)
    })
    .collect()
}

#[test]
fn a_butcher_comes_only_with_a_herd_worth_butchering() {
    // By the opening's own projection a cow or a sheep is worth no more dead than alive, and a pig is.
    let companions = herd_companions(&[], 5);
    assert_eq!(companions["cattle_herding"], ["milking"]);
    assert_eq!(companions["pig_keeping"], ["butchering"]);
}

#[test]
fn a_butcher_left_out_beside_cattle_comes_with_a_later_pig_herd() {
    let companions = herd_companions(&["cattle_herding", "milking"], 5);
    assert!(companions["cattle_herding"].is_empty());
    assert_eq!(companions["pig_keeping"], ["butchering"]);
}

#[test]
fn milking_takes_the_one_unit_an_idle_butcher_would_have_had() {
    let companions = herd_companions(&[], 2);
    assert_eq!(companions["cattle_herding"], ["milking"]);
}
