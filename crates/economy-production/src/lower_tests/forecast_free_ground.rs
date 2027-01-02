//! Levels on free ground, and what distance costs them (CK-740).

use crate::fixtures::camps::{camp, camp_without_tools, claim, made_in_a_year};
use crate::fixtures::level_farms::staffed_farm as farm;
use crate::fixtures::{add_building, level};
use crate::forecast::monthly_forecasts::monthly_forecast_values;
use crate::wage_offers::{commit_wage_offers, commit_wage_offers_for_days};
use ck_economy::internal::hiring::staffed_production::definition;
use ck_economy::internal::upkeep::level_tool_needs;
use ck_economy::{BuildingState, FarmlandQuality, level_job_pools};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

const HAND: usize = 2;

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
fn the_offer_does_not_read_the_distance() {
    let offers = |factor| {
        let (rules, mut place) = camp(HAND, factor);
        let quality = FarmlandQuality::uniform(1000);
        commit_wage_offers(&rules, &mut place, None, 11, &quality).unwrap();
        place.buildings[0].wage_offers.clone()
    };
    // Two fifths of the month at the place itself, for each of the ten.
    assert_eq!(offers(1000), BTreeMap::from([("fellers".into(), 40)]));
    assert_eq!(offers(500), offers(1000));
}

#[test]
fn the_offer_of_a_camp_without_tools_keeps_the_full_loss() {
    let quality = FarmlandQuality::uniform(1000);
    let payday = |factor, stands_paused| {
        let (rules, mut place) = camp_without_tools(HAND, factor);
        place.buildings[0].level_records[0].paused = stands_paused;
        let forecasts =
            commit_wage_offers_for_days(&rules, &mut place, None, 11, 30, &quality).unwrap();
        let def = definition(&rules, &place.buildings[0]).unwrap();
        // The pause decision reads the same from payday as when it reckons for itself.
        let own = monthly_forecast_values(&rules, &place, 0, def, 11, 30, &quality).unwrap();
        assert_eq!(forecasts[0], own);
        (place.buildings[0].wage_offers["fellers"], forecasts)
    };
    let half = |part: i128| vec![vec![ExactRatio::from_signed(-part, 1)]];
    for stands_paused in [false, true] {
        assert_eq!(payday(1000, stands_paused), (20, half(500)));
        assert_eq!(payday(400, stands_paused), (20, half(200)));
    }
}
