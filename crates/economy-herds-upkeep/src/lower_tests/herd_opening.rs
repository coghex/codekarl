//! Tests for herd opening.

use crate::fixtures::{flatten_pasture, shipped_production_fixture, shipped_rules};
use crate::herd_capacity::herding_care;
use crate::*;
use ck_economy::internal::pool_staffing;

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
