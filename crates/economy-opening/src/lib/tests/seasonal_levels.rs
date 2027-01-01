//! Tests for seasonal levels.

use super::*;

#[test]
fn opening_uses_the_first_payday_at_or_after_the_actual_start() {
    let mut rules = tiny_rules();
    rules.fertility_reference_pm = 1000;
    rules.buildings[0].methods[0].grows = true;
    rules.buildings[0].methods[0]
        .annual_output
        .insert("food".into(), 120);
    let location = StartLocation {
        id: "fort".into(),
        kind: "ringfort".into(),
        size: 1,
        latitude_e4: 530_000,
        land: LandCounts {
            land_cells: BTreeMap::from([("pasture".into(), 8)]),
            fertility_pm: BTreeMap::from([("pasture".into(), 8000)]),
            fertile_cells: 8,
            fertile_cells_by_terrain: BTreeMap::new(),
            sea: 0,
            ..Default::default()
        },
    };
    for (month, day, hour, expected) in [
        (10, 9, 0, 10),
        (10, 1, 11, 0),
        (10, 1, 12, 0),
        (10, 1, 13, 10),
        (12, 31, 23, 30),
    ] {
        let (state, _) = starting_state_at(
            &rules,
            &tiny_start_data(),
            std::slice::from_ref(&location),
            Date {
                year: 768,
                month,
                day,
                hour,
            },
        )
        .unwrap();
        let mut expected_days = (1..=12)
            .map(|m| days_in_month(768, m).unwrap())
            .collect::<Vec<_>>();
        expected_days.rotate_left(usize::from(month - 1));
        assert_eq!(state.places[0].dh_month_days, expected_days);
        let account = &state.places[0].buildings[0].level_records[0].unpaid_work["food"];
        assert_eq!(
            account.to_u128(),
            Some(expected * 144_000),
            "{month}/{day} {hour}:00"
        );
    }
}
