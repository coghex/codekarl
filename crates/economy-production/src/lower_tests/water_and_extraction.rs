//! Tests for water and extraction.

use crate::fixtures::{
    farm_with, flatten_pasture, level, shipped_production_fixture, shipped_rules,
};
use crate::{EconomyState, fixtures};
use ck_sim::{Canonical, days_in_month};

#[test]
fn every_seeded_shell_level_keeps_its_fish_draw_after_reload() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let method = rules
        .buildings
        .iter()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|item| item.id == "shore_gathering")
        .unwrap();
    let method = u32::try_from(method).unwrap();
    farm_with(
        &rules,
        &mut state,
        (0..3).map(|n| level(n, method, None, 13)).collect(),
    );
    let replay = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    for record in &replay.places[0].buildings[0].level_records {
        for month in 1..=12 {
            let days = u64::from(days_in_month(768, month).unwrap());
            let fish = fixtures::daily_water_factor_sum(
                1,
                "test",
                0,
                record.number,
                768,
                month,
                days,
                "shellfish",
                300,
                200,
                0,
            );
            let shells = fixtures::daily_water_factor_sum(
                1,
                "test",
                0,
                record.number,
                768,
                month,
                days,
                "shells",
                300,
                200,
                0,
            );
            assert_eq!(
                shells, fish,
                "level {}, month {month} after reload",
                record.number
            );
        }
    }
}
