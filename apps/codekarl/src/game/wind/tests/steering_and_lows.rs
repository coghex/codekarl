use super::super::*;
use crate::game::lows::{EndKind, Lows};
use ck_sim::weather::WeatherRules;

#[test]
fn contrast_rounding_and_poleward_drift() {
    for (t, part) in [(-4, -1), (4, 1), (-12, -2)] {
        assert_eq!(contrast(t, 1250), part);
    }
    assert_eq!(contrast(-7400, 1225), -907);
    assert_eq!(carrying((163, 289), 0, 100, 200), (63, 489));
    assert_eq!(carrying((163, 289), 8, 100, 200), (63, 489));
    assert_eq!(carrying((163, 289), -67, 100, 200), (63, 89));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the backdrop table and travel examples share the loaded field"
)]
fn steering_reference_on_backdrop() {
    use ck_sim::Canonical;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let first = i64::from(backdrop.first_row());
    for (m, col, row, pressure) in [
        (0, 356, 242, 101_912),
        (0, 357, 243, 101_958),
        (0, 333, 246, 101_985),
        (0, 300, 300, 104_346),
        (0, 0, 242, 99_983),
        (0, 745, 242, 99_978),
        (0, 356, 132, 99_316),
        (0, 356, 529, 98_965),
        (0, 420, 135, 100_141),
        (6, 356, 242, 103_309),
        (6, 333, 246, 103_463),
        (6, 356, 529, 97_423),
    ] {
        assert_eq!(
            field.steering_pressure(col, row - first, m),
            pressure,
            "month {m}, block {col},{row}"
        );
    }
    let temperatures = field.steering_cache.get().unwrap();
    let cols = usize::try_from(field.count).unwrap();
    let rows = backdrop.rows() as usize;
    for (m, col, row, air, smoothed) in [
        (0, 356, 242, 35, 6184),
        (0, 357, 243, 39, 6120),
        (0, 333, 246, 95, 9394),
        (0, 300, 300, 182, 18_160),
        (0, 0, 242, 4, 427),
        (0, 745, 242, 4, 378),
        (0, 356, 132, -160, -14_939),
        (0, 356, 529, -10, -849),
        (0, 420, 135, -84, -7400),
        (6, 356, 242, 138, 14_422),
        (6, 333, 246, 149, 14_841),
        (6, 356, 529, -167, -15_750),
    ] {
        assert_eq!(
            field.sample(col, row - first, m).air_temperature_tenths,
            air
        );
        assert_eq!(
            temperatures[m * cols * rows
                + usize::try_from(row - first).unwrap() * cols
                + usize::try_from(col).unwrap()],
            smoothed
        );
    }
    for (i, j, latitude, steering, carried) in [
        (21_361, 15_777, 520_003, (1066, 376), (966, 576)),
        (22_833, 15_538, 530_954, (1028, -171), (928, 29)),
        (14_196, 18_756, 360_011, (1977, 729), (1877, 929)),
        (21_361, 23_882, 8, (163, 289), (63, 489)),
        (21_361, 23_883, -67, (163, 289), (63, 89)),
        (26_536, 31_565, -499_979, (1808, -58), (1708, -258)),
    ] {
        let actual_latitude = field.point_latitude(i64::from(j) * 1000 + 500);
        let actual_steering = field.steering(i, j, 769, 1, 7).unwrap();
        assert_eq!(actual_latitude, latitude, "cell {i},{j}");
        assert_eq!(actual_steering, steering, "cell {i},{j}");
        assert_eq!(
            carrying(
                actual_steering,
                actual_latitude,
                rules.steer_drift_west,
                rules.steer_drift_pole
            ),
            carried,
            "cell {i},{j}"
        );
    }
    let mut lows = Lows::default();
    field
        .place(&mut lows, 21_361, 15_777, 500_000, 3000)
        .unwrap();
    field.step(&mut lows, 769, 1, 7);
    assert_eq!(
        (lows.entries[0].x, lows.entries[0].y),
        (21_428_825, 15_737_356)
    );
    for _ in 1..6 {
        field.step(&mut lows, 769, 1, 7);
    }
    assert_eq!(
        (lows.entries[0].x, lows.entries[0].y),
        (21_769_841, 15_530_381)
    );
    let bytes = lows.to_bytes().unwrap();
    let mut restored = Lows::from_bytes(&bytes).unwrap();
    assert_eq!(restored, lows);
    assert_eq!(lows.entries[0].to_bytes().unwrap().len(), 6 * 8);
    field.step(&mut lows, 769, 1, 7);
    field.step(&mut restored, 769, 1, 7);
    assert_eq!(restored, lows);
    let mut half = Lows::default();
    field.place(&mut half, 26_912, 8800, 400_000, 1000).unwrap();
    field.step(&mut half, 769, 1, 7);
    assert_eq!(
        (half.entries[0].x, half.entries[0].y),
        (27_053_172, 8_721_501)
    );
    let mut long = Lows::default();
    field
        .place(&mut long, 14_196, 18_756, 600_000, 2000)
        .unwrap();
    for hour in 1..=144 {
        field.step(&mut long, 769, 1, 7 + (hour - 1) / 24);
        match hour {
            48 => assert_eq!(
                (long.entries[0].x, long.entries[0].y),
                (19_078_282, 16_870_254)
            ),
            96 => assert_eq!(
                (long.entries[0].x, long.entries[0].y),
                (22_439_323, 14_971_703)
            ),
            144 => assert_eq!(
                (long.entries[0].x, long.entries[0].y),
                (23_643_532, 13_755_732)
            ),
            _ => (),
        }
    }
}

#[test]
fn smoothing_reference_ring() {
    let input = vec![1000, 2000, 4000, 8000, 0, 0, 0, 0, -3000, 5000, -3000, 5000];
    assert_eq!(
        horizontal_mean(&input, 4, 3, 1),
        vec![3667, 2333, 4667, 4333, 0, 0, 0, 0, 2333, -333, 2333, -333]
    );
    assert_eq!(
        smooth(&input, 4, 3, 1, 1),
        vec![
            2445, 1555, 3111, 2889, 2000, 667, 2333, 1333, 1555, -222, 1555, -222
        ]
    );
    assert_eq!(
        smooth(&input, 4, 3, 1, 2),
        vec![
            1975, 2136, 2160, 2506, 1333, 1667, 1444, 1889, 691, 1198, 728, 1272
        ]
    );
    assert_eq!(smooth(&input, 4, 3, 0, 2), input);
    assert_eq!(smooth(&input, 4, 3, 1, 0), input);
}

#[test]
fn turning_balance_and_wind_worked_examples() {
    for (f, r, radius, depth, expected) in [
        (116_749, 288_675, 500_000, 3000, 3275),
        (116_749, 100_000, 500_000, 3000, 1441),
        (116_749, 499_000, 500_000, 3000, 66),
        (116_749, 577_350, 1_000_000, 4000, 2985),
        (49881, 288_675, 500_000, 3000, 4001),
        (-116_749, 288_675, 500_000, 3000, 3275),
        (0, 288_675, 500_000, 3000, 4665),
        (15493, 288_675, 500_000, 3000, 4447),
        (116_749, 1, 500_000, 3000, 0),
        (116_749, 28868, 50000, 15000, 10266),
    ] {
        assert_eq!(balance(depth, radius, r, f), expected);
    }
    let sea = (15000, 690);
    let land = (70000, 330);
    for (n, e, f, pair, want) in [
        (0, -100_565, 116_749, sea, (-126, 984)),
        (0, 100_565, 116_749, sea, (126, -984)),
        (-111_319, 0, 116_749, sea, (-1083, -139)),
        (111_319, 0, 116_749, sea, (1083, 139)),
        (0, -100_565, 116_749, land, (-211, 352)),
        (0, -100_565, -116_749, sea, (-126, -984)),
        (0, -100_565, 0, sea, (0, 0)),
        (0, 0, 116_749, sea, (0, 0)),
        (0, -500_000, 116_749, sea, (0, 0)),
        // The reference point 1,000 cells east, beyond the radius.
        (0, -502_824, 116_749, sea, (0, 0)),
    ] {
        assert_eq!(low_wind(n, e, 500_000, 3000, f, pair), want);
    }
    // The squared distance is inside, but its rounded root reaches the radius.
    assert_eq!(
        low_wind(148_055, -302_785, 337_045, 3000, 116_749, sea),
        (0, 0)
    );
}

#[test]
fn turning_rows_and_strength_rings() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let mut rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let first = i64::from(backdrop.first_row());
    for (row, expected) in [
        (242, 116_749),
        (330, 50243),
        (360, 15493),
        (361, 15493),
        (372, 15493),
        (373, -16303),
        (385, -16303),
        (386, -16303),
        (482, -105_898),
    ] {
        assert_eq!(field.low_turning(row - first), expected, "row {row}");
    }
    let f = 116_749;
    let root = nearest_root((15000_u128.pow(2)) + u128::try_from(f).unwrap().pow(2));
    let values: Vec<_> = (36..=42)
        .map(|j| {
            let r = round(500_000 * i128::from(j), 64);
            round(
                i128::from(balance(3000, 500_000, r, f)) * 690 * i128::from(f),
                1000 * i128::from(root),
            )
        })
        .collect();
    assert_eq!(values, [2221, 2243, 2260, 2274, 2284, 2290, 2291]);
    rules.wind_belt_latitude = 0;
    let field = WindField::new(&backdrop, &rules).unwrap();
    for row in [360, 372, 373, 386] {
        let r = row - first;
        assert_eq!(
            field.low_turning(r),
            round(i128::from(145_842 * field.trig(r).1), 1_000_000)
        );
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one reviewed fixture covers the cutoff and the resulting meeting"
)]
fn storm_cutoff_two_lows_and_reversal() {
    use crate::game::lows::{EndKind, Low, Lows};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let mut rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    rules.steer_contrast = 0;
    rules.steer_drift_west = 0;
    rules.steer_drift_pole = 0;
    let field = WindField::new(&backdrop, &rules).unwrap();
    let low = Low {
        number: 1,
        x: 22_272_508,
        y: 15_286_864,
        radius: 500_000,
        depth: 3000,
        strongest: 2302,
    };
    let mut list = Lows::from_entries(2, vec![low.clone()]);
    assert_eq!(
        field.at(&list, 23256, 15505, 769, 1, 7),
        Some((363, 437, 101_292))
    );
    assert_eq!(
        field.at(&list, 21173, 15050, 769, 1, 7),
        Some((416, 304, 100_470))
    );
    list.entries[0].radius = 337_045;
    assert_eq!(
        field.distance_squared(low.x, low.y, (357 * 64 + 32) * 1000, (243 * 64 + 32) * 1000),
        113_599_039_250
    );
    assert_eq!(
        field.low_block(357, 243 - i64::from(backdrop.first_row()), &list),
        (0, 0)
    );
    let mut first = Lows::default();
    field
        .place(&mut first, 22400, 15538, 500_000, 3000)
        .unwrap();
    let mut second = Lows::default();
    field
        .place(&mut second, 23600, 15538, 800_000, 2000)
        .unwrap();
    let part = |list: &Lows| {
        let (u, v, _) = field
            .interpolate(22833, 15538, 0, |f, c, r, _| {
                let (u, v) = f.low_block(c, r, list);
                (u, v, 0)
            })
            .unwrap();
        (u, v)
    };
    assert_eq!(part(&first), (-409, 682));
    assert_eq!(part(&second), (268, -446));
    assert_eq!(
        (
            field.strength(&first.entries[0]),
            field.strength(&second.entries[0])
        ),
        (2291, 1361)
    );
    let mut other = second.entries[0].clone();
    other.number = 2;
    first.entries.push(other);
    assert_eq!(part(&first), (-141, 236));
    let total = field.at(&first, 22833, 15538, 769, 1, 7).unwrap();
    assert_eq!((total.0, total.1), (-50, 426));
    let a = Low {
        number: 1,
        x: 22_833_499,
        y: 23_072_000,
        radius: 500_000,
        depth: 3000,
        strongest: 2322,
    };
    let b = Low {
        number: 2,
        x: 22_834_500,
        y: 23_008_000,
        radius: 500_000,
        depth: 3000,
        strongest: 2394,
    };
    let mut list = Lows::from_entries(3, vec![a, b]);
    assert_eq!(
        (
            field.strength(&list.entries[0]),
            field.strength(&list.entries[1])
        ),
        (2322, 2394)
    );
    let events = field.step(&mut list, 769, 1, 7).lows;
    assert_eq!(
        (
            events[0].number,
            &events[0].kind,
            events[0].cell,
            events[0].strongest
        ),
        (1, &EndKind::Merged(2), (22833, 23040), 2322)
    );
    let low = &list.entries[0];
    assert_eq!(
        (
            low.number,
            low.x,
            low.y,
            low.radius,
            low.depth,
            low.strongest
        ),
        (2, 22_840_173, 23_084_510, 500_000, 6000, 3393)
    );
    assert_eq!(field.steering(22833, 23040, 769, 1, 7), Some((143, -1031)));
    assert_eq!(field.at(&list, 22450, 22800, 769, 1, 7).unwrap().2, 100_204);
}

#[test]
fn placed_low_has_reviewed_strength_and_shape() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let mut list = Lows::default();
    field
        .place(&mut list, 21361, 15777, 500_000, 3_000)
        .unwrap();
    let low = &list.entries[0];
    assert_eq!(
        (low.number, low.x, low.y, low.strongest),
        (1, 21_361_500, 15_777_500, 2302)
    );
    assert_eq!(field.lowering(low, low.x, low.y), 3000);
    assert_eq!(field.distance_squared(low.x, low.y, low.x, low.y), 0);
    assert!(field.place(&mut list, 21361, 15777, 49_999, 3000).is_err());
    assert_eq!(list.next, 2);
    let mut invalid = list.clone();
    invalid.entries.push(invalid.entries[0].clone());
    assert!(field.validate_list(&invalid).is_err());
}

#[test]
fn trial_b_merges_and_travels() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let mut rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    rules.steer_contrast = 0;
    rules.steer_drift_west = 0;
    rules.steer_drift_pole = 0;
    let field = WindField::new(&backdrop, &rules).unwrap();
    let mut list = Lows::default();
    field.place(&mut list, 21361, 15777, 500_000, 3000).unwrap();
    field.place(&mut list, 21892, 15336, 800_000, 2000).unwrap();
    assert_eq!(
        field.distance_squared(
            list.entries[0].x,
            list.entries[0].y,
            list.entries[1].x,
            list.entries[1].y
        ),
        121_442_909_458
    );
    let offset = ck_sim::weather::julian_day(769, 1, 3) - ck_sim::weather::julian_day(1, 1, 1);
    let (y, m, d) = ck_sim::weather::gregorian(offset).unwrap();
    let ended = field
        .step(&mut list, y, usize::try_from(m).unwrap(), d)
        .lows;
    assert_eq!(ended[0].cell, (21696, 15499));
    let low = &list.entries[0];
    assert_eq!(
        (
            low.number,
            low.x,
            low.y,
            low.radius,
            low.depth,
            low.strongest
        ),
        (1, 21_746_472, 15_468_291, 800_000, 3172, 2302)
    );
}

#[test]
fn equal_distance_order_is_stable_for_every_input_permutation() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let mut rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    rules.steer_contrast = 0;
    rules.steer_drift_west = 0;
    rules.steer_drift_pole = 0;
    let field = WindField::new(&backdrop, &rules).unwrap();
    let mut original = Lows::default();
    for i in [20002, 19902, 20102] {
        field.place(&mut original, i, 16199, 600_000, 2000).unwrap();
    }
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let entries = order
            .into_iter()
            .map(|i| original.entries[i].clone())
            .collect();
        let mut list = Lows::from_entries(4, entries);
        assert_eq!(list, original);
        let events = field.step(&mut list, 769, 1, 7).lows;
        assert_eq!(
            (events[0].number, &events[0].kind, events[0].cell),
            (2, &EndKind::Merged(1), (19952, 16199))
        );
        let low = &list.entries[0];
        assert_eq!(
            (low.x, low.y, low.depth, low.strongest),
            (20_003_699, 16_182_679, 4000, 2648)
        );
        let other = &list.entries[1];
        assert_eq!(
            (
                other.number,
                other.x,
                other.y,
                other.radius,
                other.depth,
                other.strongest
            ),
            (3, 20_155_768, 16_182_211, 600_000, 2000, 1621)
        );
        let events = field.step(&mut list, 769, 1, 7).lows;
        assert_eq!(
            (events[0].number, &events[0].kind, events[0].cell),
            (3, &EndKind::Merged(1), (20054, 16182))
        );
        let low = &list.entries[0];
        assert_eq!(
            (low.x, low.y, low.depth, low.strongest),
            (20_106_478, 16_165_338, 6000, 3467)
        );
    }
}

#[test]
fn merged_low_leaving_in_same_hour_keeps_joined_strength() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let mut rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    rules.steer_contrast = 0;
    rules.steer_drift_west = 0;
    rules.steer_drift_pole = 0;
    let field = WindField::new(&backdrop, &rules).unwrap();
    let mut list = Lows::default();
    for _ in 0..2 {
        field.place(&mut list, 17120, 8480, 400_000, 1000).unwrap();
    }
    let endings = field.step(&mut list, 769, 1, 7).lows;
    assert_eq!(endings.len(), 2);
    assert_eq!((endings[0].number, endings[0].strongest), (2, 1054));
    assert_eq!(
        (endings[1].number, endings[1].cell, endings[1].strongest),
        (1, (17058, 8327), 1757)
    );
    assert!(list.entries.is_empty());
    assert_eq!(list.next, 3);
}
