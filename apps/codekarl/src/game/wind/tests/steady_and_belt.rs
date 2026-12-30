use super::super::*;
use crate::game::lows::{Low, Lows};
use ck_sim::weather::WeatherRules;

#[test]
fn empty_list_matches_steady_values_for_all_three_places_and_table_days() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let empty = Lows::default();
    // The designer's independent reference gives each (u, v, pressure) triple.
    for (year, month, date, values) in [
        (
            768,
            10,
            12,
            [(37, 74, 101_273), (82, 85, 101_216), (257, 111, 101_305)],
        ),
        (
            768,
            10,
            13,
            [(36, 74, 101_263), (82, 84, 101_206), (258, 109, 101_295)],
        ),
        (
            768,
            10,
            20,
            [(41, 74, 101_235), (77, 87, 101_180), (265, 121, 101_269)],
        ),
        (
            768,
            11,
            5,
            [(67, 82, 101_245), (67, 105, 101_188), (269, 196, 101_277)],
        ),
        (
            769,
            1,
            13,
            [(84, 202, 101_182), (93, 192, 101_113), (435, 401, 101_188)],
        ),
        (
            769,
            1,
            14,
            [(83, 204, 101_178), (92, 193, 101_110), (439, 405, 101_182)],
        ),
        (
            769,
            1,
            16,
            [(81, 208, 101_169), (91, 196, 101_104), (447, 412, 101_171)],
        ),
        (
            769,
            1,
            17,
            [(81, 204, 101_178), (91, 194, 101_113), (440, 406, 101_181)],
        ),
        (
            769,
            3,
            1,
            [(70, 69, 101_402), (84, 109, 101_342), (193, 164, 101_431)],
        ),
        (
            769,
            7,
            16,
            [(92, 40, 101_546), (94, 43, 101_471), (292, 7, 101_643)],
        ),
        (
            772,
            2,
            29,
            [(71, 70, 101_403), (84, 110, 101_343), (194, 167, 101_433)],
        ),
    ] {
        for ((i, j), expected) in [(22833, 15538), (22999, 15257), (22484, 15826)]
            .into_iter()
            .zip(values)
        {
            assert_eq!(field.at(&empty, i, j, year, month, date), Some(expected));
        }
    }
}

#[test]
fn shipped_blocks_edges_wrap_and_dates() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let f = WindField::new(&backdrop, &rules).unwrap();
    assert_eq!((f.count, f.gap(745)), (746, 86));
    for (row, c, s, rate) in [
        (242, 599_313, 800_514, 116_749),
        (373, 999_996, -2814, -410),
        (529, 500_354, -865_820, -126_273),
    ] {
        let r = row - i64::from(backdrop.first_row());
        let trig = f.trig(r);
        assert_eq!(trig, (c, s));
        assert_eq!(round(i128::from(145_842 * trig.1), 1_000_000), rate);
    }
    for (col, row, jan, jul) in [
        (348, 246, (443, 325), (309, 14)),
        (351, 246, (425, 437), (291, 12)),
        (357, 234, (349, 440), (209, 22)),
        (290, 339, (-592, -193), (-525, -263)),
        (559, 493, (785, -61), (708, -58)),
        (311, 373, (-414, -96), (-297, 201)),
        (207, 373, (-116, -57), (-167, -55)),
    ] {
        let r = row - i64::from(backdrop.first_row());
        assert_eq!(f.block(col, r, 0), jan);
        assert_eq!(f.block(col, r, 6), jul);
    }
    for (i, expected) in [
        (47700, (-137, -330)),
        (47744, (-140, -331)),
        (47765, (-142, -330)),
        (0, (-142, -330)),
        (31, (-145, -330)),
        (64, (-149, -330)),
    ] {
        let (u, v, _) = f.monthly(i, 23904, 0).unwrap();
        assert_eq!((u, v), expected);
    }
    assert_eq!(f.block(356, 0, 0), (-270, -295));
    assert_eq!(f.block(356, 1, 0), (-262, -306));
    assert_eq!(f.block(356, i64::from(backdrop.rows()) - 1, 0), (187, 36));
    assert_eq!(f.monthly(22816, 8448, 0), f.monthly(22816, 8479, 0));
    assert_eq!(f.monthly(22816, 33916, 0), f.monthly(22816, 33919, 0));
    assert!(f.monthly(22816, 8447, 0).is_none());
    assert!(f.monthly(22816, 33920, 0).is_none());
    let months = std::array::from_fn(|m| f.monthly(22833, 15538, m).unwrap());
    for (year, month, date, expected) in [
        (768, 10, 12, (37, 74, 101_273)),
        (768, 10, 13, (36, 74, 101_263)),
        (769, 1, 13, (84, 202, 101_182)),
        (769, 1, 14, (83, 204, 101_178)),
        (772, 2, 29, (71, 70, 101_403)),
    ] {
        assert_eq!(day(&months, year, month, date), expected);
    }
}

#[test]
fn direction_and_month_boundaries() {
    for (u, v, expected) in [
        (100, 0, "W"),
        (-100, 0, "E"),
        (0, 100, "S"),
        (0, -100, "N"),
        (100, 100, "SW"),
        (100, -100, "NW"),
        (-100, 100, "SE"),
        (-100, -100, "NE"),
        (1_000_000, 414_214, "W"),
        (1_000_000, 414_215, "SW"),
        (414_214, 1_000_000, "S"),
    ] {
        assert_eq!(display(u, v).1, expected);
    }
    assert_eq!(display(257, 0).0, 5);
    assert_eq!(display(0, -26).0, 1);
    assert_eq!(display(300, 400).0, 10);
    assert_eq!(display(25, 0).0, 0);
    let mut m = [(0, 0, 0); 12];
    m[0] = (100, 100, 100);
    m[1] = (200, 200, 200);
    assert_eq!(day(&m, 769, 1, 16).0, 100);
    assert_eq!(day(&m, 769, 1, 31).0, 151);
    assert_eq!(day(&m, 769, 1, 1).0, 52);
}

#[test]
fn monthly_values_at_three_places() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let f = WindField::new(&backdrop, &rules).unwrap();
    for (i, j, expected) in [
        (
            22833,
            15538,
            [
                (81, 208),
                (82, 86),
                (58, 52),
                (-12, 35),
                (35, -2),
                (65, 28),
                (92, 40),
                (100, 44),
                (50, 91),
                (35, 72),
                (84, 87),
                (116, 146),
            ],
        ),
        (
            22999,
            15257,
            [
                (91, 196),
                (97, 138),
                (70, 79),
                (1, 49),
                (16, 10),
                (72, 25),
                (94, 43),
                (99, 61),
                (97, 103),
                (80, 82),
                (60, 117),
                (110, 150),
            ],
        ),
        (
            22484,
            15826,
            [
                (447, 412),
                (228, 226),
                (156, 99),
                (121, 78),
                (87, 21),
                (255, 18),
                (292, 7),
                (286, 17),
                (207, 170),
                (264, 102),
                (272, 246),
                (320, 298),
            ],
        ),
    ] {
        for (month, want) in expected.into_iter().enumerate() {
            let (u, v, _) = f.monthly(i, j, month).unwrap();
            assert_eq!((u, v), want, "{i},{j} month {month}");
        }
    }
    let pressures = [
        101_169, 101_422, 101_381, 101_464, 101_576, 101_593, 101_546, 101_513, 101_535, 101_233,
        101_251, 101_306,
    ];
    for (month, want) in pressures.into_iter().enumerate() {
        assert_eq!(f.monthly(22833, 15538, month).unwrap().2, want);
    }
}

#[test]
fn start_rejects_zero_or_negative_cosines_and_wide_slope() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let text = std::fs::read_to_string(root.join("game/weather.toml")).unwrap();
    for value in [0, -1] {
        let changed = text.replacen("600420, 599024", &format!("{value}, {value}"), 1);
        assert_ne!(changed, text);
        let rules = WeatherRules::parse(&changed).unwrap();
        let error = WindField::new(&backdrop, &rules).err().unwrap();
        assert!(error.contains("cosine") && error.contains("242"), "{error}");
    }
    let fixture =
        ck_map::load_backdrop(&root.join("../crates/map/tests/fixtures/backdrop")).unwrap();
    let mut rules = WeatherRules::parse(&text).unwrap();
    rules.wind_slope_blocks = 5;
    assert!(WindField::new(&fixture, &rules).is_ok());
    rules.steer_smooth_blocks = 6;
    assert!(
        WindField::new(&fixture, &rules)
            .err()
            .unwrap()
            .contains("steer_smooth_blocks")
    );
    rules.steer_smooth_blocks = 5;
    rules.wind_slope_blocks = 6;
    assert!(
        WindField::new(&fixture, &rules)
            .err()
            .unwrap()
            .contains("wind_slope_blocks")
    );
}

#[test]
fn pressure_slope_worked_examples() {
    for (dx, dy, sx, sy, cosine, sine, pair, want) in [
        (8, 0, 256, 256, 600_000, 800_000, (15_000, 690), (-4, 29)),
        (8, 0, 256, 256, 600_000, -800_000, (15_000, 690), (-4, -29)),
        (8, 0, 256, 256, 600_000, 800_000, (70_000, 330), (-6, 11)),
        (8, 0, 256, 256, 1_000_000, 0, (15_000, 690), (-140, 0)),
        (0, 10, 256, 256, 600_000, 800_000, (15_000, 690), (-37, -5)),
        (8, 10, 256, 256, 600_000, 800_000, (15_000, 690), (-41, 25)),
        (8, 10, 256, 128, 600_000, 800_000, (15_000, 690), (-77, 20)),
        (8, 0, 278, 0, 600_000, 800_000, (15_000, 690), (-3, 27)),
        (-1, 0, 256, 256, 600_000, 800_000, (15_000, 690), (0, -4)),
        (0, 0, 256, 256, 600_000, 800_000, (15_000, 690), (0, 0)),
    ] {
        assert_eq!(pressure_wind(dx, dy, sx, sy, cosine, sine, pair), want);
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one fixture compares both belt pairs and a truncated backdrop"
)]
fn fixture_belt_uses_the_carried_blocks_pair_at_both_edges() {
    use std::{fs, io::BufWriter};
    fn write_image(
        path: &std::path::Path,
        width: u32,
        height: u32,
        depth: png::BitDepth,
        data: &[u8],
    ) {
        let file = BufWriter::new(fs::File::create(path).unwrap());
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(depth);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(data)
            .unwrap();
    }
    let dir = crate::testing::Dir::new();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let fixture = root.join("../crates/map/tests/fixtures/backdrop");
    fs::copy(fixture.join("backdrop.toml"), dir.0.join("backdrop.toml")).unwrap();
    let mut land = vec![0u8; 84];
    // Row 5 is the belt. Column 5 is land between sea edges; column 6 is sea between land edges.
    land[3 * 12 + 5] = 255;
    land[2 * 12 + 6] = 255;
    land[4 * 12 + 6] = 255;
    write_image(&dir.0.join("land.png"), 12, 7, png::BitDepth::Eight, &land);
    let words = |f: &dyn Fn(usize, usize) -> u16| {
        (0..12)
            .flat_map(|_| (0..7).flat_map(|r| (0..12).flat_map(move |c| f(r, c).to_be_bytes())))
            .collect::<Vec<_>>()
    };
    let pressure = words(&|r, c| 41000 + u16::try_from(80 * r + 150 * c).unwrap());
    let air = words(&|_, _| 1035);
    let sea = words(&|r, c| if land[r * 12 + c] == 255 { 0 } else { 1000 });
    for (name, data) in [
        ("pressure.png", pressure),
        ("air_temperature.png", air),
        ("sea_temperature.png", sea),
    ] {
        write_image(&dir.0.join(name), 12, 84, png::BitDepth::Sixteen, &data);
    }
    let backdrop = ck_map::load_backdrop(&dir.0).unwrap();
    let mut rules =
        WeatherRules::parse(&fs::read_to_string(root.join("game/weather.toml")).unwrap()).unwrap();
    rules.wind_belt_latitude = 150_000;
    let field = WindField::new(&backdrop, &rules).unwrap();
    for (col, pair) in [(5, (70_000, 330)), (6, (15_000, 690))] {
        let (north, south) = (field.rule(col, 2, 0, pair), field.rule(col, 4, 0, pair));
        let whole = field.latitude(2) - field.latitude(4);
        let part = field.latitude(2) - field.latitude(3);
        let interpolate =
            |a: i64, b: i64| round(i128::from(a * (whole - part) + b * part), i128::from(whole));
        let actual = field.block(col, 3, 0);
        assert_eq!(
            actual,
            (interpolate(north.0, south.0), interpolate(north.1, south.1))
        );
        let other = if col == 5 {
            (15_000, 690)
        } else {
            (70_000, 330)
        };
        let (a, b) = (field.rule(col, 2, 0, other), field.rule(col, 4, 0, other));
        assert_ne!(actual, (interpolate(a.0, b.0), interpolate(a.1, b.1)));
    }
    rules.wind_belt_latitude = 0;
    let field = WindField::new(&backdrop, &rules).unwrap();
    assert_eq!(field.block(5, 3, 0), field.rule(5, 3, 0, (70_000, 330)));
    // Truncating the backdrop removes the southern belt edge; rule 7 then applies directly.
    let manifest = fs::read_to_string(dir.0.join("backdrop.toml"))
        .unwrap()
        .replace("rows = 7", "rows = 5")
        .replace(
            "[711279, 582007, 379549, 101559, -202277, -457261, -632957]",
            "[711279, 582007, 379549, 101559, -202277]",
        );
    fs::write(dir.0.join("backdrop.toml"), manifest).unwrap();
    write_image(
        &dir.0.join("land.png"),
        12,
        5,
        png::BitDepth::Eight,
        &[0; 60],
    );
    let words5 = |value: u16| {
        (0..12 * 5 * 12)
            .flat_map(|_| value.to_be_bytes())
            .collect::<Vec<_>>()
    };
    let pressure5 = (0..12)
        .flat_map(|_| {
            (0..5).flat_map(|r| {
                (0..12).flat_map(move |c| {
                    (41000u16 + u16::try_from(80 * r + 150 * c).unwrap()).to_be_bytes()
                })
            })
        })
        .collect::<Vec<_>>();
    write_image(
        &dir.0.join("pressure.png"),
        12,
        60,
        png::BitDepth::Sixteen,
        &pressure5,
    );
    for (name, value) in [("air_temperature.png", 1035), ("sea_temperature.png", 1000)] {
        write_image(
            &dir.0.join(name),
            12,
            60,
            png::BitDepth::Sixteen,
            &words5(value),
        );
    }
    let short = ck_map::load_backdrop(&dir.0).unwrap();
    rules.wind_belt_latitude = 300_000;
    let field = WindField::new(&short, &rules).unwrap();
    assert_eq!(field.block(5, 3, 0), field.rule(5, 3, 0, (15_000, 690)));
    // The truncated backdrop has no southern edge; neither belt row borrows the northern edge's rate.
    let northern_edge = field.low_turning(2);
    for (row, expected) in [(3, 25716), (4, -50425)] {
        let own_rate = round(i128::from(145_842 * field.trig(row).1), 1_000_000);
        assert_eq!(field.low_turning(row), own_rate);
        assert_eq!(field.low_turning(row), expected);
        assert_ne!(field.low_turning(row), northern_edge);
    }
    let low = Low {
        number: 1,
        x: 10_000_000,
        y: 23_897_112,
        radius: 500_000,
        depth: 3000,
        strongest: 0,
    };
    assert_eq!(field.point_latitude(low.y), 0);
    assert_eq!(field.strength(&low), 0);
}

#[test]
fn shipped_birr_months_and_display() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let field = WindField::new(&backdrop, &rules).unwrap();
    assert_eq!(
        field.block(356, 242 - i64::from(backdrop.first_row()), 0),
        (78, 211)
    );
    assert_eq!(field.monthly(22833, 15538, 0), Some((81, 208, 101_169)));
    assert_eq!(field.monthly(22833, 15538, 6), Some((92, 40, 101_546)));
    assert_eq!(display(257, 257), (7, "SW"));
    assert_eq!(display(25, 0), (0, ""));
}

#[test]
fn at_with_monthly_matches_at_with_empty_low_and_high_systems() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let backdrop = ck_map::load_backdrop(&root.join("map/backdrop")).unwrap();
    let rules =
        WeatherRules::parse(&std::fs::read_to_string(root.join("game/weather.toml")).unwrap())
            .unwrap();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let (i, j) = (22833_u32, 15538_u32);
    let months: [(i64, i64, i64); 12] = std::array::from_fn(|m| field.monthly(i, j, m).unwrap());
    let empty = Lows::default();
    assert_eq!(
        field.at_with_monthly(&empty, i, j, &months, 768, 10, 15),
        field.at(&empty, i, j, 768, 10, 15)
    );
    let with_low = Lows {
        next: 2,
        entries: vec![Low {
            number: 1,
            x: i64::from(i) * 1000 + 400_000,
            y: i64::from(j) * 1000 + 300_000,
            radius: 1_500_000,
            depth: 2500,
            strongest: 2500,
        }],
        highs: Vec::new(),
    };
    assert_eq!(
        field.at_with_monthly(&with_low, i, j, &months, 768, 10, 15),
        field.at(&with_low, i, j, 768, 10, 15)
    );
    let with_high = Lows {
        next: 2,
        entries: Vec::new(),
        highs: vec![High {
            number: 1,
            x: i64::from(i) * 1000 + 400_000,
            y: i64::from(j) * 1000 + 300_000,
            radius: 800_000,
            height: 2000,
            air: 5000,
            greatest: 2000,
            worn: 0,
            fed: 0,
        }],
    };
    assert_eq!(
        field.at_with_monthly(&with_high, i, j, &months, 768, 10, 15),
        field.at(&with_high, i, j, 768, 10, 15)
    );
}
