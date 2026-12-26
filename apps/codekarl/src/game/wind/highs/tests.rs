//! The passing highs' worked numbers, as the approved spec and its reference print them.
use std::path::Path;

use ck_map::Backdrop;
use ck_sim::Canonical;

use super::super::{PictureField, pressure_wind, testing};
use super::*;

/// 3 January, 3 July and 15 August 769 of the game's calendar, as the weather reads them.
const JANUARY: Day = (769, 1, 7);
const JULY: Day = (769, 7, 7);
const AUGUST: Day = (769, 8, 19);
const WEST: [u32; 2] = [21228, 15559];
const SWEDEN: [u32; 2] = [25872, 13323];

type ListChange = fn(&mut Lows);
type TableChange = fn(&mut [i64]);

fn shipped() -> (Backdrop, WeatherRules) {
    let root = testing::shipped_root();
    let text = std::fs::read_to_string(root.join("game/weather.toml")).unwrap();
    (
        ck_map::load_backdrop(&root.join("map/backdrop")).unwrap(),
        WeatherRules::parse(&text).unwrap(),
    )
}

fn list(
    field: &WindField<'_>,
    lows: &[([u32; 2], i64, i64)],
    highs: &[([u32; 2], i64, i64, i64)],
) -> Lows {
    let mut list = Lows::default();
    for &([i, j], radius, depth) in lows {
        field.place(&mut list, i, j, radius, depth).unwrap();
    }
    for &(cell, radius, height, air) in highs {
        field
            .place_high(&mut list, cell, radius, height, air)
            .unwrap();
    }
    list
}

fn high(field: &WindField<'_>, cell: [u32; 2], radius: i64, height: i64, air: i64) -> High {
    list(field, &[], &[(cell, radius, height, air)])
        .highs
        .remove(0)
}

#[test]
fn a_highs_shape_and_drift() {
    for (d, radius, height, raised) in [
        (0, 800_000, 2000, 2000),
        (250_000, 500_000, 3000, 1688),
        (400_000, 800_000, 2000, 1125),
        (799_999, 800_000, 2000, 0),
        (800_000, 800_000, 2000, 0),
        (100_000, 300_000, 1, 1),
        (1_500_000, 3_000_000, 4000, 2250),
    ] {
        assert_eq!(shape(d * d, radius, height), raised, "{d} of {radius}");
    }
    let (_, rules) = shipped();
    for (radius, cosine, expected) in [
        (1_000_000, 1_000_000, 692),
        (1_000_000, 500_000, 346),
        (500_000, 500_000, 87),
        (800_499, 601_811, 267),
        (800_500, 601_811, 267),
        (3_000_000, 1_000_000, 6228),
        (50_000, 1_000_000, 2),
        (50_000, 100, 0),
    ] {
        assert_eq!(drift(&rules, radius, cosine), expected, "{radius} {cosine}");
    }
    assert_eq!(
        [divide(5, 2), divide(-5, 2), divide(1, 2), divide(-1, 2)],
        [3, -3, 1, -1]
    );
}

#[test]
fn cold_moves_the_air_and_the_height_together() {
    let (_, rules) = shipped();
    for (surface, air, height, expected) in [
        (11_006, 5000, 2000, (83, -17)),
        (5036, 5000, 2000, (1, 0)),
        (5035, 5000, 2000, (0, 0)),
        (-7573, 2000, 1000, (-60, 12)),
        (-7573, 5000, 3800, (-5, 1)),
        (-7573, 5000, 3990, (0, 0)),
        (-7573, 5000, 4000, (0, 0)),
        (4940, 5000, 1000, (-1, 0)),
        (5000, 5000, 1000, (0, 0)),
        (-40_000, 20_000, 400, (-450, 90)),
        (30_000, -30_000, 4000, (833, -167)),
    ] {
        assert_eq!(
            cold(&rules, surface, air, height),
            expected,
            "{surface} {air} {height}"
        );
    }
}

#[test]
fn a_low_wears_a_high_through_its_core_and_builds_it_round_it() {
    let (_, rules) = shipped();
    let wide = (800_000, 2000);
    let low = (500_000, 3000);
    for (distance, high, low, expected) in [
        (0, wide, low, (30, 0, 0)),
        (200_000, wide, low, (8, 0, 0)),
        (399_999, wide, low, (0, 0, 0)),
        (400_000, wide, low, (0, 0, 0)),
        (600_000, wide, low, (0, 15, 75)),
        (800_000, wide, low, (0, 30, 150)),
        (800_001, wide, low, (0, 30, 150)),
        (1_050_000, wide, low, (0, 15, 75)),
        (1_299_999, wide, low, (0, 0, 0)),
        (1_300_000, wide, low, (0, 0, 0)),
        (800_000, (800_000, 3900), low, (0, 2, 10)),
        (800_000, (800_000, 3999), low, (0, 0, 0)),
        (0, (600_000, 1500), (300_000, 6000), (60, 0, 0)),
        (0, (3_000_000, 4000), (3_000_000, 15_000), (150, 0, 0)),
        (
            3_000_000,
            (3_000_000, 1),
            (3_000_000, 15_000),
            (0, 300, 1500),
        ),
        (25_000, (50_001, 1000), (50_000, 15_000), (0, 0, 0)),
    ] {
        let Touch {
            worn,
            built,
            colder,
        } = touch(&rules, distance, high, low);
        assert_eq!(
            (worn, built, colder),
            expected,
            "{distance} {high:?} {low:?}"
        );
    }
}

#[test]
fn highs_that_meet_join_by_their_amounts() {
    let (backdrop, rules) = shipped();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let high = |number, x, y, radius, height, air, greatest, worn, fed| High {
        number,
        x,
        y,
        radius,
        height,
        air,
        greatest,
        worn,
        fed,
    };
    for (pair, one, (gone, cell, greatest)) in [
        (
            [
                high(1, 21_228_500, 15_559_500, 800_000, 2000, 5000, 2100, 7, -40),
                high(2, 21_759_500, 15_336_500, 500_000, 1200, 3000, 1300, 1, 3),
            ],
            high(1, 21_329_323, 15_517_158, 800_000, 2469, 4620, 2469, 7, -40),
            (2, (21329, 15517), 1300),
        ),
        (
            [
                high(1, 47_700_000, 15_559_500, 400_000, 3000, -2000, 3000, 0, 0),
                high(2, 100_000, 15_559_600, 900_000, 3900, -9001, 3900, 0, 0),
            ],
            high(2, 78_104, 15_559_587, 900_000, 4000, -8078, 4000, 0, 0),
            (1, (78, 15559), 3000),
        ),
        (
            [
                high(3, 21_228_700, 15_559_500, 600_000, 1000, 2001, 1800, 0, 0),
                high(5, 21_228_500, 15_559_500, 600_000, 1000, 1000, 1000, 0, 0),
            ],
            high(3, 21_228_600, 15_559_500, 600_000, 2000, 1501, 2000, 0, 0),
            (5, (21228, 15559), 1000),
        ),
    ] {
        let mut highs = pair.to_vec();
        let ended = field.meet_highs(&mut highs);
        assert_eq!(
            ended,
            [HighEnding {
                number: gone,
                kind: HighEnd::Merged(one.number),
                cell,
                greatest
            }]
        );
        assert_eq!(highs, [one]);
    }
}

#[test]
fn pressure_and_wind_beside_a_high() {
    let (backdrop, rules) = shipped();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let highs = list(&field, &[], &[(WEST, 800_000, 2000, 5000)]);
    let none = Lows::default();
    let picture = PictureField::new(&field, &highs);
    for ([i, j], raised, steady, with) in [
        (WEST, 2000, None, None),
        ([22484, 15826], 211, Some((410, 379)), Some((226, -878))),
        ([22833, 15538], 0, Some((91, 190)), Some((120, 141))),
        ([22999, 15257], 0, Some((97, 183)), Some((97, 183))),
        ([21228, 16682], 380, Some((514, 275)), Some((-1126, 46))),
        ([21228, 14285], 379, Some((305, 346)), Some((1746, 520))),
    ] {
        let (year, month, date) = JANUARY;
        let before = field.at(&none, i, j, year, month, date).unwrap();
        let after = field.at(&highs, i, j, year, month, date).unwrap();
        assert_eq!(after.2 - before.2, raised, "{i} {j}");
        assert_eq!(steady.unwrap_or((before.0, before.1)), (before.0, before.1));
        assert_eq!(with.unwrap_or((after.0, after.1)), (after.0, after.1));
        assert_eq!(picture.at(i, j, year, month, date).unwrap(), after);
        assert_eq!(field.steady_pressure(i, j, JANUARY), Some(before.2));
    }
    let own = field.surface_pair(341, 111);
    assert_eq!(field.high_block(341, 111, &highs.highs, own), (89, -1592));
    let steering = (rules.steer_friction, rules.steer_factor);
    assert_eq!(
        field.high_block(341, 111, &highs.highs, steering),
        (-148, -2325)
    );
}

#[test]
fn a_high_turns_a_low_aside() {
    let (backdrop, rules) = shipped();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let low = ([19437, 15559], 500_000, 3000);
    let track = |mut list: Lows| {
        let mut found = Vec::new();
        for hour in 0..=60 {
            let day = (769, 1, 7 + hour / 24);
            let low = &list.entries[0];
            if hour % 12 == 0 || (hour % 6 == 0 && hour <= 36) {
                found.push((
                    (low.x / 1000, low.y / 1000),
                    field.carrying_low(low, &list.highs, day),
                ));
            }
            field.step(&mut list, day.0, day.1, day.2);
        }
        found
    };
    assert_eq!(
        track(list(&field, &[low], &[])),
        [
            ((19437, 15559), (1048, 678)),
            ((19867, 15258), (905, 797)),
            ((20283, 14907), (903, 809)),
            ((20692, 14536), (829, 704)),
            ((21046, 14185), (623, 767)),
            ((21370, 13827), (600, 666)),
            ((21682, 13423), (782, 840)),
            ((22536, 12287), (438, 835)),
            ((22740, 11328), (71, 763)),
        ]
    );
    assert_eq!(
        track(list(&field, &[low], &[(WEST, 800_000, 2000, 5000)])),
        [
            ((19437, 15559), (1048, 678)),
            ((19867, 15256), (904, 842)),
            ((20285, 14812), (952, 1316)),
            ((20736, 14174), (842, 1131)),
            ((21086, 13712), (615, 707)),
            ((21447, 13326), (901, 776)),
            ((22017, 12773), (895, 1352)),
            ((22378, 11509), (55, 759)),
            ((23159, 10003), (1023, 1437)),
        ]
    );
}

#[test]
fn a_low_passes_through_a_small_high() {
    let (backdrop, rules) = shipped();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let mut list = list(
        &field,
        &[([21318, 15507], 500_000, 3000)],
        &[(WEST, 50_000, 200, 5000)],
    );
    let pair = (rules.steer_friction, rules.steer_factor);
    for expected in [
        (52_344, 200, 57, (41, -378)),
        (45_915, 240, 47, (43, -537)),
        (39_578, 270, 33, (7, -671)),
        (37_376, 285, 28, (-16, -450)),
        (37_993, 295, 29, (-112, -307)),
        (35_121, 306, 22, (-78, -119)),
        (29_302, 310, 9, (-274, -114)),
        (20_857, 301, -1, (-95, -19)),
        (14_030, 282, -6, (-175, -25)),
    ] {
        let (low, high) = (&list.entries[0], &list.highs[0]);
        let square = field.distance_squared(low.x, low.y, high.x, high.y);
        let distance = nearest_root(u128::try_from(square).unwrap());
        let touch = touch(
            &rules,
            distance,
            (high.radius, high.height),
            (low.radius, low.depth),
        );
        let part = field
            .part(
                u32::try_from(low.x / 1000).unwrap(),
                u32::try_from(low.y / 1000).unwrap(),
                |k, r| field.high_block(k, r, &list.highs, pair),
            )
            .unwrap();
        assert_eq!(
            (distance, high.height, touch.built - touch.worn, part),
            expected
        );
        field.step(&mut list, 769, 1, 7);
    }
}

#[test]
fn the_wind_that_carries_a_high() {
    let (backdrop, rules) = shipped();
    let field = WindField::new(&backdrop, &rules).unwrap();
    for (cell, radius, day, expected) in [
        (WEST, 800_000, JANUARY, (836, 501)),
        (WEST, 800_000, JULY, (529, 178)),
        (SWEDEN, 1_200_000, JANUARY, (553, 710)),
        ([17911, 17182], 500_000, JANUARY, (1609, 962)),
    ] {
        let high = high(&field, cell, radius, 2000, 5000);
        assert_eq!(
            field.carrying_high(&high, day),
            expected,
            "{cell:?} {day:?}"
        );
    }
}

#[test]
fn the_surface_under_a_high() {
    let (backdrop, rules) = shipped();
    let field = WindField::new(&backdrop, &rules).unwrap();
    for (k, r, day, expected) in [
        (331, 110, JANUARY, 10_900),
        (331, 110, JULY, 13_900),
        (404, 75, JANUARY, -11_833),
        (404, 75, JULY, 16_867),
        (237, 21, JANUARY, -31_800),
        (237, 21, AUGUST, 2100),
    ] {
        assert_eq!(field.block_surface(k, r, day), expected, "{k} {r} {day:?}");
    }
    for (cell, radius, day, blocks, expected) in [
        (WEST, 800_000, JANUARY, 486, 10_906),
        ([22821, 15493], 600_000, JANUARY, 277, 7508),
        ([22821, 15493], 600_000, JULY, 277, 14_732),
        ([22423, 15777], 50_000, JANUARY, 1, 10_800),
    ] {
        let high = high(&field, cell, radius, 2000, 5000);
        assert_eq!(field.blocks_under(&high).len(), blocks, "{cell:?}");
        assert_eq!(
            field.surface_under(&high, day),
            expected,
            "{cell:?} {day:?}"
        );
    }
    // Rows beyond 85 degrees have the day of 85 degrees.
    for (latitude, day, expected) in [
        (850_303, JANUARY, -31_000),
        (850_303, JULY, -19_000),
        (850_000, JANUARY, -31_000),
        (-850_303, JANUARY, -19_000),
        (-850_303, JULY, -31_000),
    ] {
        let surface = -25_000 + clear_sky(&rules, latitude, day.1, day.2);
        assert_eq!(surface, expected, "{latitude} {day:?}");
    }
    let (backdrop, mut narrow) = shipped();
    narrow.high_under_share = 1;
    let field = WindField::new(&backdrop, &narrow).unwrap();
    for (x, k) in [
        (21_248_000, 331),
        (21_248_001, 332),
        (47_755_000, 745),
        (47_755_001, 0),
    ] {
        let mut high = high(&field, WEST, 50_000, 2000, 5000);
        high.x = x;
        assert_eq!(field.blocks_under(&high), [(k, 111)], "{x}");
    }
}

#[test]
fn a_high_held_in_place_fades_or_grows() {
    let (backdrop, rules) = shipped();
    let field = WindField::new(&backdrop, &rules).unwrap();
    for (cell, height, air, surface, hours, end) in [
        (
            WEST,
            1600,
            1500,
            10_906,
            &[
                (1, (1574, 1631)),
                (2, (1548, 1760)),
                (24, (1065, 4182)),
                (72, (407, 7472)),
            ][..],
            Some((97, 197, -1403)),
        ),
        (
            SWEDEN,
            1000,
            2000,
            -7655,
            &[
                (1, (1012, 1940)),
                (2, (1024, 1880)),
                (24, (1260, 706)),
                (72, (1638, -1185)),
            ][..],
            None,
        ),
        (
            SWEDEN,
            3800,
            5000,
            -7655,
            &[
                (1, (3801, 4995)),
                (2, (3802, 4990)),
                (24, (3824, 4880)),
                (72, (3872, 4692)),
            ][..],
            None,
        ),
    ] {
        let mut high = high(&field, cell, 800_000, height, air);
        assert_eq!(field.surface_under(&high, JANUARY), surface);
        let mut hours = hours.iter();
        let mut next = hours.next();
        let mut ended = None;
        for hour in 0..=240 {
            if let Some((at, expected)) = next
                && *at == hour
            {
                assert_eq!((high.height, high.air), *expected, "hour {hour}");
                next = hours.next();
            }
            if hour == 168 && height == 1000 {
                assert_eq!(high.height, 2084);
            }
            if hour == 240 && height == 1000 {
                assert_eq!(high.height, 2284);
            }
            let (after, end) = lived(&rules, &high, surface, []);
            high = after;
            if let Some(kind) = end {
                assert_eq!(kind, HighEnd::Faded);
                ended = Some((hour, high.height, high.fed));
                break;
            }
        }
        assert_eq!(ended, end);
        assert!(next.is_none());
    }
}

#[test]
fn an_hour_beside_lows() {
    let (backdrop, rules) = shipped();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let base = high(&field, WEST, 800_000, 2000, 5000);
    let cosine = field.cos(field.point_latitude(base.y).abs());
    let low = |number, east: i64, radius, depth| Low {
        number,
        x: base.x
            + round(
                i128::from(east) * 1_000_000_000_000,
                i128::from(839 * cosine),
            ),
        y: base.y,
        radius,
        depth,
        strongest: 0,
    };
    let hour = |high: &High, lows: &[Low]| {
        let (after, end) = field.life(high, lows, JANUARY);
        ((after.height, after.air), end)
    };
    for (east, expected) in [
        (0, (1954, 5082)),
        (200, (1976, 5082)),
        (400, (1984, 5082)),
        (600, (1999, 5007)),
        (800, (2014, 4932)),
        (1050, (1999, 5007)),
        (1299, (1984, 5082)),
        (1301, (1984, 5082)),
    ] {
        let after = hour(&base, &[low(1, east, 500_000, 3000)]);
        assert_eq!(after, (expected, None), "{east} km");
    }
    let rim = low(1, 800, 500_000, 3000);
    let of = |height, air| High {
        height,
        air,
        ..base.clone()
    };
    for (height, after) in [
        (200, 241),
        (1000, 1029),
        (3000, 2999),
        (3900, 3886),
        (4000, 3984),
    ] {
        assert_eq!(
            hour(&of(height, 5000), std::slice::from_ref(&rim)).0.0,
            after
        );
    }
    let inner = low(2, -100, 300_000, 6000);
    for lows in [[rim.clone(), inner.clone()], [inner.clone(), rim]] {
        assert_eq!(hour(&base, &lows), ((1980, 4932), None));
    }
    let worn = hour(&of(230, 9000), &[inner]);
    assert_eq!((worn.0.0, worn.1), (191, Some(HighEnd::Worn)));
    let faded = hour(&of(205, 2000), &[]);
    assert_eq!((faded.0.0, faded.1), (180, Some(HighEnd::Faded)));
}

#[test]
fn placing_and_loading_refuse_what_the_list_may_not_hold() {
    let (backdrop, rules) = shipped();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let mut both = Lows::default();
    field.place(&mut both, 19106, 15559, 500_000, 3000).unwrap();
    field
        .place_high(&mut both, WEST, 800_000, 2000, 5000)
        .unwrap();
    field.place(&mut both, 23000, 12000, 400_000, 1000).unwrap();
    let numbers: Vec<_> = both.entries.iter().map(|low| low.number).collect();
    assert_eq!(
        (numbers, both.highs[0].number, both.next),
        (vec![1, 3], 2, 4)
    );
    let placed = both.clone();
    for (cell, radius, height, air, named) in [
        ([47766, 15559], 800_000, 2000, 5000, "centre"),
        ([21228, 8447], 800_000, 2000, 5000, "centre"),
        ([21228, 33920], 800_000, 2000, 5000, "centre"),
        (WEST, 49_999, 2000, 5000, "radius"),
        (WEST, 3_000_001, 2000, 5000, "radius"),
        (WEST, 800_000, 0, 5000, "height"),
        (WEST, 800_000, 4001, 5000, "height"),
        (WEST, 800_000, 2000, -100_001, "air"),
        (WEST, 800_000, 2000, 100_001, "air"),
    ] {
        let error = field
            .place_high(&mut both, cell, radius, height, air)
            .unwrap_err();
        assert!(
            error.contains("weather list") && error.contains(named),
            "{error}"
        );
        assert_eq!(both, placed);
    }
    field
        .place_high(&mut both, SWEDEN, 800_000, 4000, 5000)
        .unwrap();
    assert!(field.validate_list(&both).is_ok());
    let changes: [(&str, ListChange); 9] = [
        ("number", |list| list.highs.reverse()),
        ("number", |list| list.highs[0].number = 1),
        ("number", |list| list.highs[1].number = 5),
        ("height", |list| list.highs[1].height = 4001),
        ("greatest height", |list| list.highs[0].greatest = 1999),
        ("greatest height", |list| list.highs[0].greatest = 4001),
        ("worn total", |list| list.highs[0].worn = -1),
        ("fed total", |list| list.highs[0].fed = 1_000_000_001),
        ("centre", |list| list.highs[0].y = 8_447_999),
    ];
    for (named, change) in changes {
        let mut bad = both.clone();
        change(&mut bad);
        let error = field.validate_list(&bad).unwrap_err();
        assert!(
            error.contains("weather list") && error.contains(named),
            "{error}"
        );
    }
}

#[test]
fn a_saved_list_carries_on_as_the_whole_run() {
    let (backdrop, rules) = shipped();
    let field = WindField::new(&backdrop, &rules).unwrap();
    let mut whole = list(
        &field,
        &[([19106, 15559], 500_000, 3000)],
        &[(WEST, 800_000, 2000, 5000)],
    );
    let run = |list: &mut Lows, hours: std::ops::Range<i64>| {
        for hour in hours {
            field.step(list, 769, 1, 7 + hour / 24);
        }
    };
    run(&mut whole, 0..24);
    let mut loaded = Lows::from_bytes(&whole.to_bytes().unwrap()).unwrap();
    assert_eq!(loaded, whole);
    assert_eq!(
        loaded.highs,
        [High {
            number: 2,
            x: 22_374_870,
            y: 15_092_861,
            radius: 800_000,
            height: 2136,
            air: 4321,
            greatest: 2136,
            worn: 0,
            fed: -361,
        }]
    );
    field.validate_list(&loaded).unwrap();
    run(&mut whole, 24..96);
    run(&mut loaded, 24..96);
    assert_eq!(loaded, whole);
    let high = &loaded.highs[0];
    assert_eq!(
        (high.x, high.y, high.height),
        (23_961_252, 13_935_645, 2068)
    );
}

#[test]
fn the_start_refuses_cosines_that_travel_cannot_divide_by() {
    let shipped = testing::shipped_root();
    let scenario = ck_map::load_scenario(shipped.join("scenarios/ireland-768")).unwrap();
    let tables: [(TableChange, Option<usize>); 4] = [
        (|cosine| cosine.fill(499), Some(0)),
        (|cosine| cosine[198..200].fill(0), Some(198)),
        (|cosine| cosine[750] = 499, Some(750)),
        (|cosine| cosine[751] = 0, None),
    ];
    for (change, entry) in tables {
        let dir = crate::testing::Dir::new();
        testing::root_with_cosines(&dir.0, change);
        let start = crate::game::setup::WeatherData::load(&dir.0, &scenario);
        match entry {
            None => assert!(start.is_ok()),
            Some(entry) => {
                let error = start.err().unwrap();
                assert!(
                    error.contains("weather.toml") && error.contains(&format!("entry {entry} ")),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn a_held_difference_keeps_the_wind_within_its_width() {
    for (raised, expected) in [
        (7_500_000, (-34_034, 2084)),
        (1_000_000, (-34_034, 2084)),
        (-7_500_000, (34_034, -2084)),
    ] {
        let held = i64::clamp(raised, -SLOPE_MOST, SLOPE_MOST);
        let pair = (1_000_000, 10_000);
        assert_eq!(
            pressure_wind(held, 0, 31_382, 32_768, 907_562, 419_916, pair),
            expected
        );
    }
}

/// Writes a backdrop of sea with the same pressure and temperature everywhere.
fn flat_backdrop(root: &Path, block: u32, first: u32, rows: u32) -> Backdrop {
    let columns = 47_766_u32.div_ceil(block);
    let latitudes: Vec<i64> = (first..first + rows)
        .map(|row| {
            let y = (f64::from(row) + 0.5) * f64::from(block) * 839.0;
            let angle = (std::f64::consts::PI - y / 6_378_137.0).sinh().atan();
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a latitude in ten-thousandths of a degree"
            )]
            let latitude = (angle.to_degrees() * 10_000.0).round() as i64;
            latitude
        })
        .collect();
    let layers = ["land", "pressure", "air_temperature", "sea_temperature"];
    let named = layers
        .map(|name| format!("{name} = \"{name}.png\""))
        .join("\n");
    std::fs::write(
        root.join("backdrop.toml"),
        format!(
            "format = 2\nprojection = \"spherical_mercator\"\ncell_metres = 839.0\nblock_cells = {block}\nfirst_row = {first}\nrows = {rows}\ncolumns = {columns}\nrow_latitude_e4 = {latitudes:?}\n[layers]\n{named}"
        ),
    )
    .unwrap();
    for (name, value) in layers
        .into_iter()
        .zip([None, Some(41_325_u16), Some(1100), Some(1100)])
    {
        let height = if value.is_some() { 12 * rows } else { rows };
        let blocks = (columns * height) as usize;
        let (depth, data) = match value {
            None => (png::BitDepth::Eight, vec![0; blocks]),
            Some(value) => (png::BitDepth::Sixteen, value.to_be_bytes().repeat(blocks)),
        };
        let file = std::fs::File::create(root.join(format!("{name}.png"))).unwrap();
        let mut encoder = png::Encoder::new(file, columns, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(depth);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&data).unwrap();
    }
    ck_map::load_backdrop(root).unwrap()
}

/// The review's witness: the quotient, the place and the cell of a departure all stay wide.
#[test]
fn a_departure_beyond_sixty_four_bits_keeps_its_cell() {
    let dir = crate::testing::Dir::new();
    let backdrop = flat_backdrop(&dir.0, 16, 1130, 12);
    let (_, mut rules) = shipped();
    rules.cosine.fill(0);
    rules.cosine[389..=400].fill(500);
    rules.wind_slope_blocks = 1;
    (rules.steer_friction, rules.steer_factor) = (1, 10_000);
    (rules.steer_drift_west, rules.steer_drift_pole) = (0, 0);
    rules.high_top = 15_000;
    let field = WindField::new(&backdrop, &rules).unwrap();
    let mut lows = list(&field, &[([1608, 18_080], 500_000, 3000)], &[]).entries;
    let highs = vec![high(&field, [1608, 18_120], 50_000, 15_000, 0); 500];
    let (_, north) = field.carrying_low(&lows[0], &highs, JANUARY);
    assert_eq!(north, 121_621_950_329_595_485);
    let mut ended = Vec::new();
    field.travel_lows(&mut lows, &highs, JANUARY, &mut ended);
    assert!(lows.is_empty());
    assert_eq!(ended[0].cell.1, -10_437_163_794_673_253_577);
}
