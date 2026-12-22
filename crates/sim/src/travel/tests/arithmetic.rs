//! Travel rules, land measures, exact costs and interpolation tests.

use super::*;

#[test]
fn corner_steps_keep_exact_time_when_the_course_is_cut() {
    let step = LandStep {
        length_mm: fraction(671_650, 1),
        rise_mm: 0,
        ground_from: 0,
        ground_to: 0,
    };
    let one = LandMeasure::from_steps(&[step.clone(), step.clone()], 20);
    let split = LandMeasure::from_steps(&[step], 20);
    let expected = fraction(13_433, 12_000);
    for level in 0..=5 {
        assert_eq!(one.hours(level, &fraction(1_200, 1)), expected);
        assert_eq!(
            split.hours(level, &fraction(1_200, 1)) * BigInt::from(2),
            expected
        );
    }
}

#[test]
fn ground_and_climb_multiply_per_step_and_cutting_preserves_time() {
    let flat_bog = LandStep {
        length_mm: fraction(500_000, 1),
        rise_mm: 0,
        ground_from: 600,
        ground_to: 600,
    };
    let uphill_pasture = LandStep {
        length_mm: fraction(500_000, 1),
        rise_mm: 25_000,
        ground_from: 0,
        ground_to: 0,
    };
    let whole = LandMeasure::from_steps(&[flat_bog.clone(), uphill_pasture.clone()], 20);
    for level in 0..=5 {
        let pieces = LandMeasure::from_steps(std::slice::from_ref(&flat_bog), 20)
            .hours(level, &fraction(1_000, 1))
            + LandMeasure::from_steps(std::slice::from_ref(&uphill_pasture), 20)
                .hours(level, &fraction(1_000, 1));
        assert_eq!(whole.hours(level, &fraction(1_000, 1)), pieces);
    }
    assert_eq!(whole.hours(0, &fraction(1_000, 1)), fraction(9, 5));
    assert_eq!(whole.hours(5, &fraction(1_000, 1)), fraction(3, 2));
}

#[test]
fn road_condition_interpolates_without_rounding() {
    assert_eq!(land_speed(600, 1_201, None), fraction(600, 1));
    assert_eq!(land_speed(600, 1_201, Some(0)), fraction(600, 1));
    assert_eq!(land_speed(600, 1_201, Some(500)), fraction(1_801, 2));
    assert_eq!(land_speed(600, 1_201, Some(1000)), fraction(1_201, 1));
}

#[test]
fn slowing_changes_travel_but_not_crossing_delays() {
    let travel = fraction(1, 2);
    let delays = fraction(1, 4) + fraction(1, 2) + fraction(3, 10);
    assert_eq!(leg_time(&travel, 1_500, &delays), fraction(9, 5));
}

#[test]
fn data_supplies_the_specified_sample_profiles_and_delays() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
    let rules = TravelRules::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        rules.profiles["cart"].path,
        Some([600, 1000, 1150, 1300, 1450, 1600])
    );
    assert_eq!(
        rules.profiles["currach"].water_class.as_deref(),
        Some("currach")
    );
    assert_eq!(rules.transfer_thousandths, 2000);
    assert_eq!(rules.climb_thousandths, 20);
    assert_eq!(rules.ford_per_metre_thousandths, 10);
}

#[test]
fn cell_lengths_are_exact_even_for_odd_sides() {
    assert_eq!(cell_step_mm(475_000, 475_000, true), fraction(671_650, 1));
    assert_eq!(cell_step_mm(1, 2, false), fraction(3, 2));
    assert_eq!(half_cell_mm(475_001), fraction(475_001, 2));
}

#[test]
fn land_crossings_add_each_fixed_delay_without_slowing_it() {
    let rules_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
    let rules = TravelRules::parse(&std::fs::read_to_string(rules_path).unwrap()).unwrap();
    let step = LandStep {
        length_mm: fraction(1_000_000, 1),
        rise_mm: 0,
        ground_from: 0,
        ground_to: 0,
    };
    let measure = LandMeasure::from_steps(&[step], 20);
    let result = land_leg_hours(
        &measure,
        0,
        &fraction(1_000, 1),
        1_500,
        1,
        &[100, 200],
        &rules,
    );
    // 1.5 h travel + 0.25 h wade + (0.5 + 0.1) + (0.5 + 0.2) h for the fords.
    assert_eq!(result, fraction(61, 20));
}

#[test]
fn terrain_and_uphill_multiply_and_level_five_removes_ground() {
    for ground in [0_u16, 200, 400, 500, 600] {
        let uphill = LandStep {
            length_mm: fraction(1_000_000, 1),
            rise_mm: 50_000,
            ground_from: ground,
            ground_to: ground,
        };
        let downhill = LandStep {
            rise_mm: 0,
            ..uphill.clone()
        };
        let up = LandMeasure::from_steps(&[uphill], 20);
        let down = LandMeasure::from_steps(&[downhill], 20);
        assert_eq!(
            up.hours(0, &fraction(1000, 1)),
            fraction(2 * (1000 + i64::from(ground)), 1000)
        );
        assert_eq!(
            down.hours(0, &fraction(1000, 1)),
            fraction(1000 + i64::from(ground), 1000)
        );
        assert_eq!(up.hours(5, &fraction(1000, 1)), fraction(2, 1));
        assert_eq!(down.hours(5, &fraction(1000, 1)), fraction(1, 1));
    }
}

#[test]
fn paths_and_each_road_condition_match_literals_on_every_terrain_and_direction() {
    for (ground, factor_numerator) in [(0, 10), (200, 12), (400, 14), (500, 15), (600, 16)] {
        for rise in [0, 50_000] {
            let measure = LandMeasure::from_steps(
                &[LandStep {
                    length_mm: fraction(1_000_000, 1),
                    rise_mm: rise,
                    ground_from: ground,
                    ground_to: ground,
                }],
                20,
            );
            for (level, path, road) in [(0, 600_u64, 1200), (5, 1600, 2200)] {
                let factor = if level == 0 { factor_numerator } else { 10 };
                let climb = if rise == 0 { 1 } else { 2 };
                for (condition, expected_speed) in [
                    (None, path),
                    (Some(1000), road),
                    (Some(500), path.midpoint(road)),
                    (Some(0), path),
                ] {
                    let speed = land_speed(path, road, condition);
                    let expected = fraction(
                        i64::from(factor * climb) * 100,
                        i64::try_from(expected_speed).unwrap(),
                    );
                    assert_eq!(measure.hours(level, &speed), expected);
                }
            }
        }
    }
}

#[test]
fn measured_course_reads_steps_in_direction_of_travel() {
    let samples = [
        LandCell {
            x: 0,
            y: 0,
            side_mm: 475_000,
            elevation_m: 10,
            ground: 600,
        },
        LandCell {
            x: 1,
            y: 1,
            side_mm: 475_000,
            elevation_m: 10,
            ground: 600,
        },
        LandCell {
            x: 2,
            y: 2,
            side_mm: 475_000,
            elevation_m: 20,
            ground: 0,
        },
    ];
    let forward = measure_course(&samples, false, 20).unwrap();
    let backward = measure_course(&samples, true, 20).unwrap();
    assert!(forward.hours(0, &fraction(1200, 1)) > backward.hours(0, &fraction(1200, 1)));
    let first = measure_course(&samples[..2], false, 20)
        .unwrap()
        .hours(0, &fraction(1200, 1));
    let second = measure_course(&samples[1..], false, 20)
        .unwrap()
        .hours(0, &fraction(1200, 1));
    assert_eq!(forward.hours(0, &fraction(1200, 1)), first + second);
}

#[test]
fn long_steps_use_endpoints_and_preserve_a_cut_course() {
    let cells = [
        LandCell {
            x: 100,
            y: 1,
            side_mm: 475_000,
            elevation_m: 0,
            ground: 0,
        },
        LandCell {
            x: 102,
            y: 2,
            side_mm: 475_000,
            elevation_m: 0,
            ground: 0,
        },
        LandCell {
            x: 103,
            y: 2,
            side_mm: 475_000,
            elevation_m: 0,
            ground: 0,
        },
    ];
    let whole = measure_course(&cells, false, 20)
        .unwrap()
        .hours(0, &fraction(1200, 1));
    let first = measure_course(&cells[..2], false, 20)
        .unwrap()
        .hours(0, &fraction(1200, 1));
    let second = measure_course(&cells[1..], false, 20)
        .unwrap()
        .hours(0, &fraction(1200, 1));
    assert_eq!(first, fraction(10621, 12000));
    assert_eq!(whole, fraction(15371, 12000));
    assert_eq!(whole, first + second);
    let changed = [
        LandCell {
            ground: 600,
            ..cells[0]
        },
        LandCell {
            elevation_m: 50,
            ..cells[1]
        },
    ];
    let expected = (fraction(1_062_100, 1) + fraction(1_000_000, 1)) * fraction(13, 10)
        / BigInt::from(1_200_000);
    assert_eq!(
        measure_course(&changed, false, 20)
            .unwrap()
            .hours(0, &fraction(1200, 1)),
        expected
    );
    let other_orientation = [
        cells[0],
        LandCell {
            x: 101,
            y: 3,
            ..cells[1]
        },
    ];
    assert_eq!(
        measure_course(&other_orientation, false, 20)
            .unwrap()
            .hours(0, &fraction(1200, 1)),
        fraction(10621, 12000)
    );
    let unequal = [
        cells[0],
        LandCell {
            side_mm: 475_001,
            ..cells[1]
        },
    ];
    let expected_mm = fraction(950_001, 2) * fraction(2236, 1000);
    assert_eq!(
        measure_course(&unequal, false, 20)
            .unwrap()
            .hours(0, &fraction(1200, 1)),
        expected_mm / BigInt::from(1_200_000)
    );
}

#[test]
fn transfer_allows_a_boat_only_when_no_walk_is_needed() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
    let rules = TravelRules::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(transfer_hours(0, None, 1500, &rules), Some(fraction(2, 1)));
    assert_eq!(transfer_hours(600, None, 1500, &rules), None);
    assert_eq!(
        transfer_hours(600, Some(600), 1500, &rules),
        Some(fraction(7, 2))
    );
}

#[test]
fn water_lengths_keep_exact_time() {
    assert_eq!(
        water_travel_hours(&fraction(1_062_100, 1), 1_700, 1_500),
        fraction(15_931_500, 17_000_000)
    );
    assert_eq!(
        water_travel_hours(&half_cell_mm(475_001), 1_200, 1_000),
        fraction(475_001, 2_400_000)
    );
}

#[test]
fn mixed_lake_sea_move_spends_half_at_each_speed() {
    let length = fraction(500_000, 1);
    assert_eq!(mixed_water_hours(&length, 1500, 1200, 1000), fraction(3, 8));
    assert_eq!(mixed_water_hours(&length, 1200, 1500, 1000), fraction(3, 8));
}

#[test]
fn strait_and_tide_add_delays_after_slowing() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
    let rules = TravelRules::parse(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(strait_hours(2_000, 2_000, 1_500, &rules), fraction(11, 2));
    assert_eq!(tidal_hours(600, 600, 1_500, 6), fraction(15, 2));
}

#[test]
fn invalid_profiles_are_rejected_before_routing() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/travel.toml");
    let source = std::fs::read_to_string(path).unwrap();
    assert!(TravelRules::parse(&source.replace("slowing = 1000", "slowing = 999")).is_err());
    assert!(TravelRules::parse(&source.replace("river = 1500", "river = 0")).is_err());
    assert!(TravelRules::parse(&source.replace("sea = 1200\n", "")).is_err());
}

#[test]
fn positions_on_a_join_and_approach_follow_the_line_both_ways() {
    let a = (fraction(1, 1), fraction(2, 1));
    let b = (fraction(3, 1), fraction(4, 1));
    assert_eq!(interpolate(&a, &b, &fraction(0, 1)), a);
    assert_eq!(
        interpolate(&a, &b, &fraction(1, 2)),
        (fraction(2, 1), fraction(3, 1))
    );
    assert_eq!(interpolate(&a, &b, &fraction(1, 1)), b);
    assert_eq!(
        interpolate(&b, &a, &fraction(1, 2)),
        (fraction(2, 1), fraction(3, 1))
    );
}
