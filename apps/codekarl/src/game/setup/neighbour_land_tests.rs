//! Tests for land-join and river neighbour rules (CK-492).

use ck_map::Cell;

/// A fixture map for the rule of CK-492: rows of text, `.` land, `~` water (sea or lake alike to the rule), at the Ireland latitude
/// where a cell is about 555 m on the ground; a place's cell is the `A` or `B`, and its authored point the middle of that cell.
struct Grid(Vec<Vec<u8>>);

impl Grid {
    fn new(rows: &[&str]) -> Self {
        Self(rows.iter().map(|row| row.bytes().collect()).collect())
    }

    fn cell(&self, mark: u8) -> Cell {
        for (y, row) in self.0.iter().enumerate() {
            if let Some(x) = row.iter().position(|byte| *byte == mark) {
                return Cell {
                    x: 22_000 + i32::try_from(x).unwrap(),
                    y: 15_000 + i32::try_from(y).unwrap(),
                };
            }
        }
        panic!("no {mark}");
    }

    fn land(&self, cell: Cell) -> bool {
        let (x, y) = (cell.x - 22_000, cell.y - 15_000);
        usize::try_from(y)
            .ok()
            .and_then(|y| self.0.get(y))
            .and_then(|row| usize::try_from(x).ok().and_then(|x| row.get(x)))
            .is_some_and(|byte| *byte != b'~')
    }

    fn point(&self, mark: u8) -> (Cell, ck_map::FixedPoint) {
        let cell = self.cell(mark);
        let at = |value: i32| value * 32_768 + 16_384;
        (
            cell,
            ck_map::FixedPoint {
                x: at(cell.x),
                y: at(cell.y),
            },
        )
    }

    fn joined(&self, radius_m: u64) -> bool {
        let (a, b) = (self.point(b'A'), self.point(b'B'));
        let forward = super::land_joins(a, b, radius_m, |cell| self.land(cell));
        assert_eq!(
            forward,
            super::land_joins(b, a, radius_m, |cell| self.land(cell)),
            "the relation is symmetric"
        );
        forward
    }
}

const BAND: &str = ".............";

/// two places six cells apart (3.3 km) with plain land between them: neighbours.
#[test]
fn two_places_three_kilometres_apart_with_land_between_inside_the_radii_are_neighbours() {
    let grid = Grid::new(&[BAND, BAND, "...A......B..", BAND, BAND]);
    let (a, b) = (grid.point(b'A'), grid.point(b'B'));
    let metres = ck_map::great_circle_metres(a.1, b.1).unwrap();
    assert!((3_000..3_500).contains(&metres), "{metres} m");
    assert!(grid.joined(2_000));
}

/// A lake that fills the gap inside the radii, with land beyond them that joins the two only by a way round: not neighbours.
#[test]
fn a_lake_filling_the_gap_inside_the_radii_leaves_a_way_round_outside_them_no_join() {
    // The lake column is as tall as the two circles are at the middle (a radius of 2 km is about four cells; seven rows hold it);
    // the land above and below it lies outside both circles.
    let mut rows = vec![BAND.to_owned(); 13];
    rows[6] = "...A......B..".to_owned();
    for row in &mut rows[2..11] {
        row.replace_range(5..8, "~~~");
    }
    rows[6].replace_range(5..8, "~~~");
    let grid = Grid::new(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    assert!(!grid.joined(2_000), "the way round lies outside the radii");
    // The same map with a wider reach has the way round inside the circles: joined.
    assert!(grid.joined(20_000));
    // And a gap in the lake inside the radii joins them.
    let mut open = rows.clone();
    open[6].replace_range(5..8, "...");
    assert!(Grid::new(&open.iter().map(String::as_str).collect::<Vec<_>>()).joined(2_000));
}

/// Land that touches only at a cell's corner is not a chain: cells must share a side.
#[test]
fn a_chain_that_touches_only_at_a_corner_does_not_join() {
    let grid = Grid::new(&[
        "~~~~~~~~~~~~~",
        "~A~~~~~~~~~~~",
        "~~.~~~~~~~~~~",
        "~~~.~~~~~~~~~",
        "~~~~.~~~~~~~~",
        "~~~~~.~~~~~~~",
        "~~~~~~.~~~~~~",
        "~~~~~~~B~~~~~",
    ]);
    assert!(!grid.joined(5_000));
    let sided = Grid::new(&[
        "~~~~~~~~~~~~~",
        "~A~~~~~~~~~~~",
        "~..~~~~~~~~~~",
        "~~..~~~~~~~~~",
        "~~~..~~~~~~~~",
        "~~~~..~~~~~~~",
        "~~~~~..~~~~~~",
        "~~~~~~.B~~~~~",
    ]);
    assert!(sided.joined(5_000));
}

/// A river is a line on the map and not a water cell, so it does not break a chain: rivers drawn across the straight way between
/// each shipped pair change nothing, and the fixture's land stays joined.
#[test]
fn a_river_between_two_places_does_not_stop_them_being_neighbours() {
    let grid = Grid::new(&[BAND, "...A......B..", BAND]);
    assert!(grid.joined(2_000));
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768");
    let mut scenario = ck_map::load_scenario(&directory).expect("Ireland scenario loads");
    let before = super::trade_neighbours(&scenario, 2_000);
    let across = scenario
        .locations
        .iter()
        .flat_map(|a| {
            scenario
                .locations
                .iter()
                .filter(move |b| a.id < b.id)
                .map(move |b| {
                    let mid = |p: i32, q: i32| {
                        i32::try_from(i64::from(p).midpoint(i64::from(q))).unwrap()
                    };
                    let (x, y) = (
                        mid(a.position.x, b.position.x),
                        mid(a.position.y, b.position.y),
                    );
                    let reach = 8 * 32_768;
                    ck_map::RiverLine {
                        points: vec![
                            ck_map::FixedPoint {
                                x: x - reach,
                                y: y + reach,
                            },
                            ck_map::FixedPoint {
                                x: x + reach,
                                y: y - reach,
                            },
                        ],
                    }
                })
        })
        .collect::<Vec<_>>();
    assert!(!across.is_empty());
    scenario.map.rivers.extend(across);
    assert_eq!(super::trade_neighbours(&scenario, 2_000), before);
}
