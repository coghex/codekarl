//! A raw day credits straw and unpaid work by the ground of each field (CK-706).

use crate::daily_stage::raw_place::RawBuildingDay;
use ck_economy::fixtures::{pasture_and_bog, two_fields};
use ck_economy_production::daily_production;
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

#[test]
fn straw_and_unpaid_work_follow_the_ground_of_each_field() {
    let (mut rules, state) = two_fields(5_500);
    let kind = rules.buildings.iter().position(|b| b.id == "farm").unwrap();
    rules.buildings[kind].methods[0].weight_byproducts = vec![ck_economy::WeightByproduct {
        good: "straw".into(),
        from: vec!["oats".into()],
        ratio_pm: 1000,
    }];
    let definition = &rules.buildings[kind];
    let [oats, straw] = ["oats", "straw"].map(|id| ck_economy::fixtures::good(&rules, id));
    let pools = ck_economy::level_job_pools(
        definition,
        &crate::working_method_levels(&state.places[0].buildings[0]).unwrap(),
    )
    .unwrap();
    let worked = pools
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1_000_000))
        .collect::<BTreeMap<_, _>>();
    let quality = crate::FarmlandQuality::of(&pasture_and_bog()).unwrap();
    let zero = vec![0; rules.goods.len()];
    let place_waters = crate::PlaceWaters::default();
    let locks = vec![daily_production::HoldSplit::default(); rules.goods.len()];
    let run = |month| {
        let mut building = state.places[0].buildings[0].clone();
        // Tools for the whole day, so nothing is lost to their want.
        building.stock[ck_economy::fixtures::good(&rules, "iron_tools")] = 100;
        let raw = RawBuildingDay {
            rules: &rules,
            definition,
            waters: &place_waters,
            seed: 42,
            place: "fixture",
            building_index: 0,
            date: ck_sim::Date {
                year: 768,
                month,
                day: 1,
                hour: 0,
            },
            quality_pm: &quality,
            prices: &vec![1000; rules.goods.len()],
            today: &worked,
            scales: &[],
            reserved_stock: &zero,
            reserved_pantry_milli: &zero,
            locks: &locks,
        };
        let made = raw.settle(&mut building).unwrap().output;
        (building, made)
    };
    // October reaps the whole year: 5,700 units over 31 days, and their weight again in straw, field by field.
    let (building, made) = run(10);
    assert_eq!(made[oats], 5_700 / 31);
    let weights = [oats, straw].map(|index| rules.goods[index].weight_g);
    let carried =
        building
            .level_records
            .iter()
            .fold(ExactRatio::from(made[straw]), |sum, record| {
                sum + ck_economy::internal::testing::fraction_value(
                    record.byproduct_carries.get("straw"),
                )
                .unwrap()
            });
    let expected =
        ExactRatio::from_unsigned(5_700 * u128::from(weights[0]), 31 * u128::from(weights[1]));
    assert_eq!(carried, expected);
    // July only grows the crop: the work credited to the two fields stands as their yields do.
    let (building, made) = run(7);
    assert_eq!(made[oats], 0);
    let credit = |index: usize| {
        building.level_records[index].unpaid_work["oats"]
            .to_u128()
            .unwrap()
    };
    // A twelfth of 4,200 and of 1,500 over 31 days, in 144,000ths.
    assert_eq!([credit(0), credit(1), credit(2)], [1_625_806, 580_645, 0]);
}
