//! Whole days: what a payday resets of the month's rounding.

use crate::daily_rounding::*;

#[test]
fn ck519_payday_resets_monthly_rounding_and_shearing_basis() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let (building_index, level_index, good) = state.places[0]
        .buildings
        .iter()
        .enumerate()
        .find_map(|(building_index, building)| {
            building
                .level_records
                .iter()
                .enumerate()
                .find_map(|(level_index, level)| {
                    level
                        .unpaid_work
                        .keys()
                        .next()
                        .map(|good| (building_index, level_index, good.clone()))
                })
        })
        .unwrap();
    let building = &mut state.places[0].buildings[building_index];
    let level_number = building.level_records[level_index].number;
    let good_index =
        u32::try_from(rules.goods.iter().position(|item| item.id == good).unwrap()).unwrap();
    assert_eq!(
        building.level_records[level_index]
            .unpaid_month
            .entry(good)
            .or_default()
            .add(1, 2, Direction::Down),
        Some(0)
    );
    building.level_records[level_index]
        .shear_month
        .add_day(10, 8000)
        .unwrap();
    assert_eq!(
        crate::daily_rounding::post_daily_output(
            &mut building.recipe_state,
            level_number,
            good_index,
            1,
            2
        ),
        Some(0)
    );
    crate::run_closing_payday(
        &rules,
        &mut state,
        ck_sim::Date {
            year: 768,
            month: 2,
            day: 1,
            hour: 0,
        },
    )
    .unwrap();
    let building = &state.places[0].buildings[building_index];
    assert!(building.recipe_state.monthly_outputs.is_empty());
    assert!(building.level_records[level_index].unpaid_month.is_empty());
    assert_eq!(
        building.level_records[level_index].shear_month.factor_pm(),
        Some(1000)
    );
}
