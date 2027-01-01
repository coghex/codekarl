//! Whole days: herd opening.

use super::*;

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
