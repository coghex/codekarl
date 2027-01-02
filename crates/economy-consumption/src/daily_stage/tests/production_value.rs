//! Frozen chooser valuations and the daily production value ring.

use crate::daily_stage::raw_place::RawBuildingDay;
use ck_economy_production::daily_production;
use std::collections::BTreeMap;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness advances a month's raw output and reloads its saved ring."
)]
fn ck499_daily_value_ring_records_full_condition_at_each_opening_price() {
    use ck_sim::Canonical;
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = ck_economy::fixtures::shipped();
    let farm_kind = rules
        .buildings
        .iter()
        .position(|kind| kind.id == "farm")
        .unwrap();
    let method = rules.buildings[farm_kind]
        .methods
        .iter()
        .position(|m| m.id == "mixed_farming")
        .unwrap();
    let oats = ck_economy::fixtures::good(&rules, "oats");
    let farm_method = &mut rules.buildings[farm_kind].methods[method];
    farm_method.resource = "none".into();
    farm_method.annual_output = BTreeMap::from([("oats".into(), 248)]);
    farm_method.made_by.clear();
    farm_method.byproducts.clear();
    farm_method.weight_byproducts.clear();
    rules.seasons.insert("grain".into(), vec![1000; 12]);
    let definition = &rules.buildings[farm_kind];
    let mut place = ck_economy::fixtures::place(&rules, 1);
    let index = ck_economy::fixtures::add_building(&rules, &mut place, "farm", 5);
    place.buildings[index].method_levels[method] = 1;
    ck_economy::fixtures::sync_levels(&rules, &mut place.buildings[index]);
    let mut building = place.buildings[index].clone();
    building.condition.value = 30_000;
    let pools = ck_economy::level_job_pools(definition, &building.method_levels).unwrap();
    let today = pools
        .iter()
        .map(|pool| {
            (
                (u32::try_from(index).unwrap(), 0, pool.job.id.clone()),
                pool.places * 1_000_000,
            )
        })
        .collect();
    let zeros = vec![0; rules.goods.len()];
    let locks = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let waters = crate::PlaceWaters::default();
    let mut prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let one = ExactRatio::ONE;
    let tools = ck_economy_herds_upkeep::building_condition::allocate_production_tools(
        &one,
        &one,
        false,
        ck_economy_herds_upkeep::building_condition::PreferredTool::Iron,
    )
    .unwrap();
    let mut value = 0_u64;
    for day in 1..=31 {
        let date = ck_sim::Date {
            year: 768,
            month: 3,
            day,
            hour: 0,
        };
        building.condition.production_value.begin_day(date).unwrap();
        prices[oats] = 1000 + u64::from(day);
        value += 8 * prices[oats];
        let stage = RawBuildingDay {
            scales: &[],
            rules: &rules,
            definition,
            waters: &waters,
            seed: 42,
            place: "fixture",
            building_index: index,
            date,
            quality_pm: &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            prices: &prices,
            today: &today,
            reserved_stock: &zeros,
            reserved_pantry_milli: &zeros,
            locks: &locks,
        };
        let produced = stage
            .settle_with_tools(&mut building, None, Some(std::slice::from_ref(&tools)))
            .unwrap();
        assert_eq!(produced.output[oats], 4, "day {day}");
        if day == 20 {
            place.buildings[index] = building;
            let snapshot = ck_economy::fixtures::world(vec![place.clone()]);
            let loaded = crate::EconomyState::from_bytes(&snapshot.to_bytes().unwrap()).unwrap();
            building = loaded.places[0].buildings[index].clone();
        }
    }
    assert_eq!(
        building.condition.production_value.current_milli,
        ExactRatio::from(value)
    );
    building
        .condition
        .production_value
        .begin_day(ck_sim::Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 0,
        })
        .unwrap();
    assert_eq!(
        building.condition.production_value.months.last(),
        Some(&(value / 1000))
    );
    assert_eq!(
        building.condition.production_value.current_milli,
        ExactRatio::ZERO
    );
}
