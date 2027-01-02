//! The upkeep of levels beside what they make.

use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::{BuildingState, level_job_pools};
use ck_economy_herds_upkeep::internal::upkeep::level_tool_needs;
use ck_economy_herds_upkeep::upkeep::{Period, schedule_daily, schedule_levels_exact};
use ck_economy_production::daily_production::{level_staffed_micro, weighted_suitability};
use ck_economy_production::fixtures;
use ck_economy_production::fixtures::camps::{claim, made_in_a_year};
use ck_economy_production::fixtures::querns::Mill;
use ck_economy_production::fixtures::{
    add_building, building_wants, flatten_pasture, level, sync_levels,
};
use ck_economy_world::fixtures::level_farms::staffed_farm as farm;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

#[test]
fn ck519_raw_levels_sum_before_the_single_tick_floor() {
    let mut rules = fixtures::rules();
    flatten_pasture(&mut rules);
    let mut place = fixtures::place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 2);
    let building = &mut place.buildings[farm];
    building.method_levels[0] = 2;
    sync_levels(&rules, building);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let pools = level_job_pools(definition, &building.method_levels).unwrap();
    let staffed = pools.iter().map(|_| 5_000_000).collect::<Vec<_>>();
    assert_eq!(
        level_staffed_micro(definition, building, &pools, &staffed).unwrap(),
        vec![2_500_000, 2_500_000]
    );
    let mut daily_building = building.clone();
    let mut reference_building = building.clone();
    let daily = schedule_daily(definition, &mut daily_building, &pools, &staffed, 365).unwrap();
    assert!(!daily.is_empty());
    let reference_staffed = staffed
        .iter()
        .map(|n| ExactRatio::from(*n))
        .collect::<Vec<_>>();
    let reference = schedule_levels_exact(
        definition,
        &mut reference_building,
        &pools,
        &reference_staffed,
        Period {
            day_scale: 1_000_000,
            month_days: 1,
            year_days: 365,
            closes_year: false,
        },
    )
    .unwrap();
    for expected in &daily {
        let found = reference
            .iter()
            .find(|need| need.level == expected.level && need.class == expected.class)
            .unwrap();
        assert_eq!(
            found.amount,
            ExactRatio::from_signed(i128::from(expected.milli), 1000)
        );
    }
    assert_eq!(
        weighted_suitability(
            &rules,
            definition,
            building,
            0,
            "oats",
            false,
            None,
            &[800, 1000]
        ),
        Some(1000 * 12 * 1800)
    );
    building.level_records[0].paused = true;
    assert_eq!(
        weighted_suitability(
            &rules,
            definition,
            building,
            0,
            "oats",
            false,
            None,
            &[800, 1000]
        ),
        Some(1000 * 12 * 1000)
    );
}

#[test]
fn a_camp_level_on_free_forest_makes_and_uses_its_factor_and_pays_whole_wages() {
    let (rules, mut place) = farm(5);
    let index = add_building(&rules, &mut place, "lumber_camp", 1);
    let camp = &mut place.buildings[index];
    camp.units = 5;
    camp.method_levels = vec![1];
    camp.level_records = vec![level(0, 0, Some("forest"), 13)].into();
    let own = camp.clone();
    camp.level_records[0].ore_claim = Some(claim(1000, &[0, 6, 11]));
    camp.level_records[0].ore_factor_pm = 966;
    let far = camp.clone();
    let mut both = far.clone();
    both.units = 10;
    both.levels = 2;
    both.method_levels = vec![2];
    both.level_records.push(level(1, 0, Some("forest"), 13));
    for (id, whole, part) in [("hardwood", 12_000, 11_592), ("brushwood", 3_000, 2_898)] {
        assert_eq!(made_in_a_year(&rules, &own, 0, id), whole);
        assert_eq!(made_in_a_year(&rules, &far, 0, id), part);
        assert_eq!(made_in_a_year(&rules, &both, 0, id), whole + part, "{id}");
    }

    let def = definition(&rules, &own).unwrap();
    let pools = level_job_pools(def, &own.method_levels).unwrap();
    let tools = |building: &BuildingState| {
        level_tool_needs(def, building, &pools, &[10], 1, 31, 365)
            .unwrap()
            .into_iter()
            .map(|need| need.amount)
            .collect::<Vec<_>>()
    };
    let expected: Vec<_> = tools(&own)
        .into_iter()
        .map(|need| need * ExactRatio::from_signed(966, 1000))
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(tools(&far), expected);

    let pay = |camp: &BuildingState| {
        level_job_pools(def, &camp.method_levels)
            .unwrap()
            .iter()
            .map(|pool| (pool.job.id.clone(), pool.places, pool.job.wage_weight_pm))
            .collect::<Vec<_>>()
    };
    assert_eq!(pay(&own), pay(&far));
}

#[test]
fn a_miller_wears_no_iron_and_the_weaver_beside_one_as_much_as_before() {
    // By method, the thousandths of a tool worn in a year, and what the farm wants to buy.
    let year = |methods: &[&str]| {
        let mut mill = Mill::new(&[]);
        let definition = mill.rules.building_def("farm").unwrap().clone();
        let building = &mut mill.place.buildings[0];
        building.levels = u32::try_from(methods.len()).unwrap();
        building.method_levels.fill(0);
        for id in methods {
            let mut all = definition.methods.iter();
            building.method_levels[all.position(|item| item.id == *id).unwrap()] = 1;
        }
        sync_levels(&mill.rules, building);
        let wants = building_wants(&mill.rules, &mill.place, 0).wants;
        let building = &mut mill.place.buildings[0];
        let pools = level_job_pools(&definition, &building.method_levels).unwrap();
        let staffed = pools.iter().map(|pool| pool.places * 1_000_000);
        let staffed = staffed.collect::<Vec<_>>();
        let mut worn = BTreeMap::<String, u64>::new();
        for _ in 0..366 {
            let needs = schedule_daily(&definition, building, &pools, &staffed, 366);
            for need in needs.unwrap() {
                let method = building.level_records[need.level].method as usize;
                let worn = worn
                    .entry(definition.methods[method].id.clone())
                    .or_default();
                *worn += need.milli;
            }
        }
        (worn, wants)
    };
    let (alone, wants) = year(&["weaving"]);
    assert_eq!(alone, BTreeMap::from([("weaving".into(), 100)]));
    assert_eq!(year(&["weaving", "hand_milling"]), (alone, wants));
}
