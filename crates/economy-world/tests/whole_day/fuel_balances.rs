//! Whole days: fuel balances.

use super::*;
use ck_economy_opening::internal::StartDemand;
use ck_economy_opening::internal::testing::assign_building_levels;
use ck_economy_production::internal::opening::starting_method_output;

#[test]
fn fuel_output_and_estimates_ignore_field_quality() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    with_farm_wood(&mut rules);
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    for (method_index, terrain, good, monthly) in
        [(2, "forest", "hardwood", 3000), (3, "bog", "peat", 8000)]
    {
        let method = &farm.methods[method_index];
        assert_eq!(
            starting_method_output(
                &rules,
                farm,
                method,
                good,
                method.annual_output[good],
                Some(terrain),
                &FarmlandQuality::uniform(0)
            )
            .unwrap(),
            starting_method_output(
                &rules,
                farm,
                method,
                good,
                method.annual_output[good],
                Some(terrain),
                &FarmlandQuality::uniform(1000)
            )
            .unwrap()
        );
        let mut baseline = None;
        for quality in [0, 1000] {
            let mut produced = Vec::new();
            let mut land = LandCounts {
                land_cells: BTreeMap::from([(terrain.to_owned(), method.cells_per_level.unwrap())]),
                ..LandCounts::default()
            };
            let assignment = assign_building_levels(
                &rules,
                farm,
                1,
                &mut land,
                &mut 0,
                &mut StartDemand::fixture(&rules, 0, 100_000_000),
                &FarmlandQuality::uniform(quality),
            )
            .unwrap();
            assert_eq!(assignment.method_levels[method_index], 1);
            assert_eq!(assignment.output[good], method.annual_output[good]);
            let mut state = shipped_production_fixture(&rules);
            let building = &mut state.places[0].buildings[0];
            building.method_levels = assignment.method_levels;
            building.level_records = assignment.level_records.into();
            building.method_suitability = assignment.method_suitability;
            building.herd_grazing_sums = assignment.herd_grazing_sums;
            building.stock[good_at(&rules, "hardwood")] = 10;
            prepare_test_people(&mut state.places[0]);
            rehydrate_market_prices(&rules, &mut state).unwrap();
            let active_month = if method_index == 2 { 12 } else { 8 };
            let share = u64::from(rules.seasons[good][usize::from(active_month - 1)]);
            assert_eq!(method.annual_output[good] * share / 1000, monthly);
            for month in [active_month, 6] {
                let mut day_state = state.clone();
                let ledger = run_daily_economy_with_quality(
                    &rules,
                    &mut day_state,
                    Date {
                        year: 768,
                        month,
                        day: 15,
                        hour: 12,
                    },
                    &BTreeMap::from([("fixture".to_owned(), FarmlandQuality::uniform(quality))]),
                )
                .unwrap();
                let index = good_at(&rules, good);
                let amount = u128::from(ledger.produced[index]) * daily_production::TICKS_PER_UNIT
                    + day_state.places[0].buildings[0].production_carries[method_index][index];
                assert_eq!(amount > 0, month == active_month);
                produced.push(amount);
                assert_eq!(ledger.produced[good_at(&rules, "oats")], 0);
                assert_eq!(ledger.produced[good_at(&rules, "cow_milk")], 0);
            }
            if let Some(expected) = &baseline {
                assert_eq!(
                    &produced, expected,
                    "field quality must not change fuel output"
                );
            } else {
                baseline = Some(produced);
            }
        }
    }
}
