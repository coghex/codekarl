use super::super::*;
use crate::game::lows::{EndKind, Low, Lows};
use ck_sim::weather::WeatherRules;

#[test]
fn three_lows_remain_ordered_across_a_save_and_reload() {
    use ck_sim::Canonical;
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
    for (i, depth) in [(19902, 1500), (20202, 2500), (20462, 2000)] {
        field
            .place(&mut original, i, 16199, 600_000, depth)
            .unwrap();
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
        let events = field.step(&mut list, 769, 1, 7).lows;
        assert_eq!(
            (
                events[0].number,
                &events[0].kind,
                events[0].cell,
                events[0].strongest
            ),
            (3, &EndKind::Merged(2), (20318, 16199), 1621)
        );
        assert_eq!(
            (
                list.entries[0].number,
                list.entries[0].x,
                list.entries[0].y,
                list.entries[0].radius,
                list.entries[0].depth,
                list.entries[0].strongest
            ),
            (1, 19_953_298, 16_183_146, 600_000, 1500, 1307)
        );
        assert_eq!(
            (
                list.entries[1].number,
                list.entries[1].x,
                list.entries[1].y,
                list.entries[1].depth,
                list.entries[1].radius,
                list.entries[1].strongest
            ),
            (2, 20_369_922, 16_179_608, 4500, 600_000, 2868)
        );
        list = Lows::from_bytes(&list.to_bytes().unwrap()).unwrap();
        let events = field.step(&mut list, 769, 1, 7).lows;
        assert_eq!(
            (
                events[0].number,
                &events[0].kind,
                events[0].cell,
                events[0].strongest
            ),
            (1, &EndKind::Merged(2), (20265, 16180), 1307)
        );
        assert_eq!(
            (
                list.entries[0].number,
                list.entries[0].x,
                list.entries[0].y,
                list.entries[0].depth,
                list.entries[0].radius,
                list.entries[0].strongest
            ),
            (2, 20_318_334, 16_161_165, 6000, 600_000, 3467)
        );
        field.step(&mut list, 769, 1, 7);
        assert_eq!(
            (
                list.entries[0].x,
                list.entries[0].y,
                list.entries[0].strongest
            ),
            (20_369_865, 16_140_526, 3467)
        );
    }
}

#[test]
fn wrap_pressure_wind_and_merge_match_worked_example() {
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
    field.place(&mut list, 47700, 15776, 500_000, 3000).unwrap();
    let picture = PictureField::new(&field, &list);
    for (i, pressure, u, v) in [
        (47200, 98958, 1709, -1784),
        (47600, 97756, 1814, -250),
        (47765, 97724, 1690, 545),
        (0, 97725, 1689, 550),
        (200, 98098, 1494, 1467),
        (600, 99632, 913, 2148),
    ] {
        assert_eq!(field.at(&list, i, 16076, 769, 1, 7), Some((u, v, pressure)));
        assert_eq!(picture.at(i, 16076, 769, 1, 7), Some((u, v, pressure)));
    }
    drop(picture);
    field.place(&mut list, 100, 15776, 800_000, 2000).unwrap();
    let events = field.step(&mut list, 769, 1, 7).lows;
    assert_eq!(events[0].cell, (39, 15776));
    assert_eq!(
        (
            list.entries[0].number,
            list.entries[0].x,
            list.entries[0].y,
            list.entries[0].radius,
            list.entries[0].depth,
            list.entries[0].strongest
        ),
        (1, 55_829, 15_776_221, 800_000, 3172, 2302)
    );
}

#[test]
fn shape_and_strength_match_the_reviewed_tables() {
    for (distance, expected) in [
        (0_i64, 3000),
        (100_000, 2765),
        (250_000, 1688),
        (288_675, 1333),
        (400_000, 389),
        (499_999, 0),
        (500_000, 0),
    ] {
        assert_eq!(shape(distance * distance, 500_000, 3000), expected);
    }
    assert_eq!(shape(440_000_i64.pow(2), 800_000, 1), 0);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let mut rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let mut low = Low {
        number: 1,
        x: 22_816_000,
        y: 15_520_000,
        radius: 500_000,
        depth: 3000,
        strongest: 0,
    };
    for (row, radius, depth, expected) in [
        (242, 500_000, 3000, 2291),
        (242, 1_200_000, 3000, 1465),
        (242, 800_000, 2000, 1360),
        (242, 1_000_000, 4000, 2063),
        (330, 500_000, 3000, 2746),
        (373, 500_000, 3000, 2305),
        (360, 500_000, 3000, 2322),
        (482, 500_000, 3000, 2365),
        (242, 3_000_000, 1, 0),
        (360, 50_000, 15000, 5472),
        (242, 50_000, 15000, 7434),
    ] {
        low.y = (row * 64 + 32) * 1000;
        low.radius = radius;
        low.depth = depth;
        assert_eq!(field.strength(&low), expected);
    }
    rules.wind_belt_latitude = 0;
    let field = WindField::new(&backdrop, &rules).unwrap();
    low.y = (373 * 64 + 32) * 1000;
    low.radius = 500_000;
    low.depth = 3000;
    assert_eq!(field.strength(&low), 93);
}

#[test]
fn low_block_winds_and_rounding_witness() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let low = Low {
        number: 1,
        x: 22_816_000,
        y: 15_520_000,
        radius: 500_000,
        depth: 3000,
        strongest: 0,
    };
    let list = Lows::from_entries(2, vec![low]);
    for (col, row, expected) in [
        (356, 242, (0, 0)),
        (360, 242, (-265, 443)),
        (352, 242, (159, -1237)),
        (356, 238, (-439, -259)),
        (356, 246, (446, 272)),
        (362, 236, (-1705, 1325)),
        (348, 246, (1265, -1874)),
        (370, 242, (-298, 497)),
    ] {
        assert_eq!(
            field.low_block(col, row - i64::from(backdrop.first_row()), &list),
            expected
        );
    }
    let mut trial = Lows::default();
    field
        .place(&mut trial, 21361, 15777, 500_000, 3000)
        .unwrap();
    let row = 246 - i64::from(backdrop.first_row());
    assert_eq!(field.block(333, row, 0), (470, 258));
    assert_eq!(field.low_block(333, row, &trial), (4, -93));
    let steady = field.block(333, row, 0);
    let added = field.low_block(333, row, &trial);
    assert_eq!((steady.0 + added.0, steady.1 + added.1), (474, 165));
}

#[test]
fn equal_lows_choose_lower_number_and_clamp_depth() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let mut rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    rules.steer_contrast = 0;
    rules.steer_drift_west = 0;
    rules.steer_drift_pole = 0;
    let field = WindField::new(&backdrop, &rules).unwrap();
    for (depth, joined_depth, strongest) in [(2000, 4000, 2648), (9000, 15000, 6147)] {
        let mut list = Lows {
            next: 4,
            entries: vec![],
            highs: vec![],
        };
        field
            .place(&mut list, 19902, 16199, 600_000, depth)
            .unwrap();
        field
            .place(&mut list, 20002, 16199, 600_000, depth)
            .unwrap();
        let endings = field.step(&mut list, 769, 1, 7).lows;
        assert_eq!(
            (endings[0].number, &endings[0].kind, endings[0].cell),
            (5, &EndKind::Merged(4), (19952, 16199))
        );
        assert_eq!(
            (
                list.entries[0].number,
                list.entries[0].depth,
                list.entries[0].strongest
            ),
            (4, joined_depth, strongest)
        );
    }
}

#[test]
fn placement_validates_ranges_and_numbers_survive_a_departure() {
    use ck_sim::Canonical;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let mut rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    rules.steer_contrast = 0;
    rules.steer_drift_west = 0;
    rules.steer_drift_pole = 0;
    let field = WindField::new(&backdrop, &rules).unwrap();
    let mut list = Lows {
        next: 7,
        entries: vec![],
        highs: vec![],
    };
    for (i, j, radius, depth) in [
        (47766, 8608, 400_000, 1000),
        (1, 8447, 400_000, 1000),
        (1, 33920, 400_000, 1000),
        (1, 8608, 49_999, 1000),
        (1, 8608, 3_000_001, 1000),
        (1, 8608, 400_000, 0),
        (1, 8608, 400_000, 15_001),
    ] {
        assert!(field.place(&mut list, i, j, radius, depth).is_err());
        assert_eq!(list.next, 7);
    }
    field.place(&mut list, 17120, 8608, 400_000, 1000).unwrap();
    field.step(&mut list, 769, 1, 7);
    field.step(&mut list, 769, 1, 7);
    assert!(list.entries.is_empty());
    assert_eq!(list.next, 8);
    let mut loaded = Lows::from_bytes(&list.to_bytes().unwrap()).unwrap();
    field
        .place(&mut loaded, 17120, 8608, 400_000, 1000)
        .unwrap();
    assert_eq!(loaded.entries[0].number, 8);
    assert_eq!(loaded.next, 9);
}

#[test]
fn latitude_and_distance_tables() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let field = WindField::new(&backdrop, &rules).unwrap();
    for (y, latitude) in [
        (8_448_001, 749_780),
        (8_480_000, 749_780),
        (15_520_000, 531_793),
        (15_536_000, 531_068),
        (15_538_500, 530_954),
        (15_584_000, 528_892),
        (33_919_999, -599_766),
    ] {
        assert_eq!(field.point_latitude(y), latitude);
    }
    // Find a point at each table latitude without duplicating the distance equation.
    let at_latitude = |wanted: i64| {
        let (mut north, mut south) = (8_448_000, 33_919_999);
        while north < south {
            let mid = i64::midpoint(north, south);
            if field.point_latitude(mid) > wanted {
                north = mid + 1;
            } else {
                south = mid;
            }
        }
        assert_eq!(field.point_latitude(north), wanted);
        north
    };
    for (ax, ay, bx, by, square) in [
        (
            0,
            at_latitude(535_000),
            0,
            at_latitude(525_000),
            12_391_919_761,
        ),
        (1_000_000, 15_520_000, 0, 15_520_000, 252_831_974_976),
        (
            47_700_500,
            at_latitude(0),
            100_500,
            at_latitude(0),
            19_397_247_076,
        ),
        (
            23_883_000,
            at_latitude(600_000),
            0,
            at_latitude(600_000),
            100_378_737_928_561,
        ),
        (
            22_833_500,
            15_538_500,
            22_484_500,
            15_826_500,
            53_566_091_204,
        ),
    ] {
        assert_eq!(field.distance_squared(ax, ay, bx, by), square);
    }
}

#[test]
fn centre_block_and_cell_worked_example_in_full() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let low = Low {
        number: 1,
        x: 22_816_000,
        y: 15_520_000,
        radius: 500_000,
        depth: 3000,
        strongest: 0,
    };
    let block_centre = |col: i64, row: i64| ((col * 64 + 32) * 1000, (row * 64 + 32) * 1000);
    for (col, row, expected) in [
        (362, 242, 2172),
        (358, 242, 2901),
        (360, 240, 2530),
        (360, 244, 2517),
    ] {
        let (x, y) = block_centre(col, row);
        assert_eq!(field.lowering(&low, x, y), expected);
    }
    let list = Lows::from_entries(2, vec![low]);
    let first = i64::from(backdrop.first_row());
    for (col, row, expected) in [
        (360, 242, (-265, 443)),
        (361, 242, (-194, 1507)),
        (360, 243, (-155, 509)),
        (361, 243, (108, 1547)),
    ] {
        assert_eq!(field.low_block(col, row - first, &list), expected);
    }
    let (du, dv, _) = field
        .interpolate(23080, 15538, 0, |f, c, r, _| {
            let (u, v) = f.low_block(c, r, &list);
            (u, v, 0)
        })
        .unwrap();
    assert_eq!((du, dv), (-216, 602));
    assert_eq!(
        field.at(&list, 23080, 15538, 769, 1, 7),
        Some((-77, 757, 98679))
    );
    assert_eq!(shape(0, 800_000, 1), 1);
}

#[test]
fn trial_a_first_steps_and_birr_at_hour_eighteen() {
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
    for (u, v, x, y) in [
        (728, 309, 21_412_238, 15_755_964),
        (738, 316, 21_463_788, 15_733_891),
        (755, 328, 21_516_646, 15_710_927),
    ] {
        let low = &list.entries[0];
        assert_eq!(
            field.steering(
                u32::try_from(low.x / 1000).unwrap(),
                u32::try_from(low.y / 1000).unwrap(),
                769,
                1,
                7
            ),
            Some((u, v))
        );
        field.step(&mut list, 769, 1, 7);
        assert_eq!((list.entries[0].x, list.entries[0].y), (x, y));
    }
    for _ in 3..18 {
        field.step(&mut list, 769, 1, 7);
    }
    let low = &list.entries[0];
    for (col, row, expected) in [
        (358, 242, 754),
        (354, 242, 1807),
        (356, 240, 1477),
        (356, 244, 989),
    ] {
        assert_eq!(
            field.lowering(low, (col * 64 + 32) * 1000, (row * 64 + 32) * 1000),
            expected
        );
    }
    // Rule 4's independent worked distances and balance at the four block centres.
    for (col, row, north, east, distance, f, speed) in [
        (356, 242, 115_761, -269_956, 293_729, 116_749, 3293),
        (357, 242, 115_761, -301_746, 323_189, 116_749, 3347),
        (356, 243, 148_055, -270_886, 308_706, 116_305, 3336),
        (357, 243, 148_055, -302_785, 337_045, 116_305, 3343),
    ] {
        let (n, e) =
            field.displacement(low.x, low.y, (col * 64 + 32) * 1000, (row * 64 + 32) * 1000);
        assert_eq!((n, e), (north, east));
        assert_eq!(
            nearest_root(u128::try_from(n * n + e * e).unwrap()),
            distance
        );
        assert_eq!(field.low_turning(row - i64::from(backdrop.first_row())), f);
        assert_eq!(balance(low.depth, low.radius, distance, f), speed);
    }
    let first = i64::from(backdrop.first_row());
    for (col, row, expected) in [
        (356, 242, (-125, 923)),
        (357, 242, (-164, 933)),
        (356, 243, (-39, 942)),
        (357, 243, (-82, 942)),
    ] {
        assert_eq!(field.low_block(col, row - first, &list), expected);
    }
    let (u, v, _) = field
        .interpolate(22833, 15538, 0, |f, c, r, _| {
            let (u, v) = f.low_block(c, r, &list);
            (u, v, 0)
        })
        .unwrap();
    assert_eq!((u, v), (-111, 930));
    assert_eq!(field.lowering(low, 22_833_500, 15_538_500), 1176);
    assert_eq!(
        field.at(&list, 22833, 15538, 769, 1, 7),
        Some((-20, 1120, 100_033))
    );
}
