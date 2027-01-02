//! Tests for herd work.

use super::*;

#[test]
fn herder_soft_cap_can_be_below_the_land_limit() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[0];
    building.kind = "demesne".into();
    building.levels = 4;
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == "demesne")
        .unwrap();
    let method = definition
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    building.method_levels = vec![0; definition.methods.len()];
    building.method_levels[method] = 4;
    building.level_records = (0..4)
        .map(|number| {
            level(
                number,
                u32::try_from(method).unwrap(),
                Some("pasture"),
                MATURE_PAYDAYS,
            )
        })
        .collect();
    building.employment[0].jobs.insert("herder".into(), 1);
    assert_eq!(herd_maximums(&rules, building).unwrap()[0], Some(40));
}

#[test]
fn butchering_forecast_includes_the_coming_months_births() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    rules.seasons.insert("herd_births".into(), vec![1000; 12]);
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].births_pm_year = 1000;
    let mut state = shipped_production_fixture(&rules);
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let herding = farm
        .methods
        .iter()
        .position(|m| m.herding.as_deref() == Some("cattle"))
        .unwrap();
    let butcher = farm
        .methods
        .iter()
        .position(|m| m.id == "butchering")
        .unwrap();
    let building = &mut state.places[0].buildings[0];
    building.level_records = vec![
        level(
            0,
            u32::try_from(herding).unwrap(),
            Some("pasture"),
            MATURE_PAYDAYS,
        ),
        level(1, u32::try_from(butcher).unwrap(), None, MATURE_PAYDAYS),
    ]
    .into();
    building.method_levels = vec![0; farm.methods.len()];
    building.method_levels[herding] = 1;
    building.method_levels[butcher] = 1;
    building.employment[0].jobs.insert("herder".into(), 1);
    let (suitability, grazing) = derive_level_sums(&rules, farm, &building.level_records).unwrap();
    building.method_suitability = suitability;
    building.herd_grazing_sums = grazing;
    building.herds.fill(0);
    let pools = level_job_pools(farm, &building.method_levels).unwrap();
    let staffed = pools
        .iter()
        .map(|p| ck_sim::exact_ratio::ExactRatio::from(p.places))
        .collect::<Vec<_>>();
    let limit = herding_soft_maximums_exact(&rules, farm, building, &pools, &staffed).unwrap()
        [cattle]
        .unwrap();
    assert!(limit > 0);
    building.herds[cattle] = herd_standard_level(&rules, limit);
    building.recipe_state.culture = Some("connachta".into());
    let mut prices = vec![0; rules.goods.len()];
    prices[good_at(&rules, "beef")] = 100;
    let without = {
        let mut no_births = rules.clone();
        no_births.herd_species[cattle].births_pm_year = 0;
        recipe::monthly_recipe_values(&no_births, farm, building, 1, 31, &prices).unwrap()
    };
    let with = recipe::monthly_recipe_values(&rules, farm, building, 1, 31, &prices).unwrap();
    assert_eq!(without[1], ck_sim::exact_ratio::ExactRatio::ZERO);
    assert!(with[1] > without[1]);
    let growing = recipe::yearly_recipe_value(&rules, farm, building, 768, 1, &prices).unwrap();
    let mut no_growth = rules.clone();
    no_growth.herd_species[cattle].births_pm_year = 0;
    no_growth.herd_species[cattle].deaths_pm_year = 0;
    let stable = recipe::yearly_recipe_value(&no_growth, farm, building, 768, 1, &prices).unwrap();
    assert!(growing > stable);
}

#[test]
fn butchering_ranks_species_by_value_and_shares_work() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|item| item.id == "butchering")
        .unwrap();
    let cattle = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    let pigs = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "pigs")
        .unwrap();
    let pork = good_at(&rules, "pork");
    let building = &mut state.places[0].buildings[0];
    building.level_records[0].method = u32::try_from(method).unwrap();
    building.level_records[0].ground = None;
    building.method_levels.fill(0);
    building.method_levels[method] = 1;
    building.herds.fill(0);
    building.herds[cattle] = 2;
    building.herds[pigs] = 2;
    building.recipe_state.culture = Some("connachta".into());
    let pools = level_job_pools(def, &building.method_levels).unwrap();
    let staff = vec![ck_sim::exact_ratio::ExactRatio::ONE];
    let mut prices = vec![0; rules.goods.len()];
    prices[pork] = 100_000;
    let mut output = vec![0; rules.goods.len()];
    let mut opened = output.clone();
    let mut slaughter = vec![0; rules.herd_species.len()];
    let mut head_months = vec![ck_sim::exact_ratio::ExactRatio::ZERO; rules.herd_species.len()];
    let soft = vec![Some(0); rules.herd_species.len()];
    recipe::settle_all_exact(
        &rules,
        def,
        building,
        &pools,
        &staff,
        1,
        1,
        1000,
        1,
        &prices,
        &mut output,
        &mut opened,
        &mut slaughter,
        &mut head_months,
        &soft,
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(slaughter[cattle], 0);
    assert_eq!(slaughter[pigs], 2);
    // CK-518 r27 §4.6 raises the fresh-pork yield to conserve kcal.
    assert_eq!(output[pork], 146);
    assert_eq!(building.herds[cattle], 2);
}
