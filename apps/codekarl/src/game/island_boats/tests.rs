//! The ways over water of small maps, 500 metres a cell and 707 from corner to corner.

use super::*;
use ck_economy::ore_claims::OreGrid;
use ck_economy::ore_claims::free_ground::CutMap;

const SCALE: u32 = 39_057;

/// A map of one letter a cell: `P` the place's own cell, `.` other free land, `f` and `b` free forest and bog, `F` and `B` the same
/// owned by the place, `~` sea for every class, `=` sea only for the sea-going, `o` lake, and `x` sea that no boat uses.
struct Drawn {
    letters: Vec<u8>,
    width: usize,
    cells: Vec<Surface>,
    owners: Vec<Option<usize>>,
    glacier: Vec<bool>,
    pieces: Vec<u32>,
}

impl Drawn {
    /// `pieces` are the numbers of the land: those of the rows' letters in `numbered`, `1` the island's own.
    fn new(rows: &[&str], numbered: &[&str]) -> Self {
        let letters: Vec<u8> = rows.concat().into_bytes();
        let cells: Vec<_> = letters
            .iter()
            .map(|letter| match letter {
                b'~' | b'=' | b'x' => Surface::Sea { depth: 1 },
                b'o' => Surface::Lake,
                _ => Surface::Land {
                    terrain: 0,
                    usable: true,
                },
            })
            .collect();
        Self {
            owners: letters
                .iter()
                .map(|letter| b"PFB".contains(letter).then_some(0))
                .collect(),
            glacier: vec![false; letters.len()],
            pieces: numbered
                .concat()
                .bytes()
                .map(|digit| u32::from(digit.saturating_sub(b'0')))
                .collect(),
            width: rows[0].len(),
            letters,
            cells,
        }
    }

    fn map(&self, rules: &Rules) -> BoatMap<'_> {
        BoatMap {
            cells: &self.cells,
            width: self.width,
            owners: &self.owners,
            glacier: &self.glacier,
            first_row: 0,
            scale: &|_| SCALE,
            limit_m: u64::from(rules.outside_ground.water_limit_m),
            reaches: ByGround {
                forest: rules.outside_ground.forest,
                bog: rules.outside_ground.bog,
            },
        }
    }

    fn place(&self) -> OreReach {
        let at = self.at(b'P');
        let kind = |letter: &u8| match letter {
            b'f' | b'F' => Some(CutGround::Forest),
            b'b' | b'B' => Some(CutGround::Bog),
            _ => None,
        };
        OreReach {
            grid: Arc::new(OreGrid {
                width: u32::try_from(self.width).unwrap(),
                height: u32::try_from(self.letters.len() / self.width).unwrap(),
                ore_pm: vec![0; self.letters.len()],
                unowned_land: self
                    .letters
                    .iter()
                    .map(|letter| b".fb".contains(letter))
                    .collect(),
                cut: CutMap {
                    ground: self.letters.iter().map(kind).collect(),
                    pieces: self.pieces.clone(),
                },
            }),
            site: OreSite {
                x: u32::try_from(at % self.width).unwrap(),
                y: u32::try_from(at / self.width).unwrap(),
                row_scale: SCALE,
                catchment_metres: 0,
            },
            piece: Some(1),
            across: None,
            place: 0,
            holders: Arc::new(OreHolders::default()),
        }
    }

    fn at(&self, letter: u8) -> usize {
        self.letters.iter().position(|one| *one == letter).unwrap()
    }

    /// The steps of a boat that uses the water of these letters, as the network allows them.
    fn moves(&self, water: &'static [u8]) -> impl Fn(usize) -> Vec<usize> {
        move |cell| {
            let (x, y) = (cell % self.width, cell / self.width);
            let open = |x: usize, y: usize| {
                x < self.width
                    && self
                        .letters
                        .get(y * self.width + x)
                        .is_some_and(|letter| water.contains(letter))
            };
            let mut steps = Vec::new();
            for next_y in y.saturating_sub(1)..=y + 1 {
                for next_x in x.saturating_sub(1)..=x + 1 {
                    if (next_x, next_y) != (x, y)
                        && open(next_x, next_y)
                        && open(next_x, y)
                        && open(x, next_y)
                    {
                        steps.push(next_y * self.width + next_x);
                    }
                }
            }
            steps
        }
    }

    /// What the island of this map reaches from the cell of water beside it, by barge and by currach.
    fn across(&self, rules: &Rules) -> AcrossWater {
        let map = self.map(rules);
        let place = self.place();
        let start = self.at(b'P') + 1;
        let ways: Vec<_> = [("barge", &b"~o"[..]), ("currach", &b"~=o"[..])]
            .into_iter()
            .map(|(class, water)| {
                let starts: Vec<_> = water
                    .contains(&self.letters[start])
                    .then_some(start)
                    .into_iter()
                    .collect();
                (class, map.ways(&starts, self.moves(water)))
            })
            .collect();
        let island = Island {
            place: &place,
            home: Some(1),
            id: "island",
        };
        apart_by(&map, rules, &island, &ways)
    }
}

/// The free cells of a kind that a class reaches: index, metres over land and the hours' thousandths under way.
fn reached(class: &ClassAcross, ground: CutGround) -> Vec<(usize, u32, u64)> {
    class
        .cells
        .of(ground)
        .iter()
        .map(|cell| (cell.index, cell.land_metres, cell.crossing.under_way))
        .collect()
}

/// The island of the spec's tests 1 and 2: a channel of twelve steps to one shore cell, and four cells of forest behind it.
fn channel(water: char) -> Drawn {
    let sea = water.to_string().repeat(13);
    let shut = "x".repeat(14);
    Drawn::new(
        &[
            &format!("P{sea}..f"),
            &format!("{shut}..f"),
            &format!("{shut}ff."),
        ],
        &[
            &format!("1{}222", "0".repeat(13)),
            &format!("{}222", "0".repeat(14)),
            &format!("{}222", "0".repeat(14)),
        ],
    )
}

#[test]
fn each_class_reaches_the_forest_behind_the_shore_it_can_land_on() {
    let rules = ck_economy::fixtures::shipped();
    let forest = |under_way| {
        vec![
            (16, 1_000, under_way),
            (33, 1_118, under_way),
            (48, 1_000, under_way),
            (49, 1_118, under_way),
        ]
    };
    let across = channel('=').across(&rules);
    assert_eq!(across.own, ByGround::default());
    assert_eq!(across.classes[0].cells, ByGround::default());
    assert_eq!(
        reached(&across.classes[1], CutGround::Forest),
        forest(7_000)
    );
    assert_eq!(
        across.classes[1].cells.forest[0].crossing,
        Crossing {
            under_way: 7_000,
            trip: 15_000
        }
    );
    let across = channel('~').across(&rules);
    assert_eq!(
        reached(&across.classes[0], CutGround::Forest),
        forest(11_667)
    );
    assert_eq!(across.classes[0].cells.forest[0].crossing.trip, 19_667);
}

#[test]
fn the_water_ends_at_thirty_kilometres_and_the_land_at_ten() {
    let rules = ck_economy::fixtures::shipped();
    let strait = |steps: usize, land: usize| {
        let row = format!("fP{}{}f", "~".repeat(steps + 1), ".".repeat(land));
        let pieces = format!("11{}{}", "0".repeat(steps + 1), "2".repeat(land + 1));
        let drawn = Drawn::new(&[&row], &[&pieces]);
        reached(&drawn.across(&rules).classes[0], CutGround::Forest)
            .iter()
            .map(|(_, land, _)| *land)
            .collect::<Vec<_>>()
    };
    assert_eq!(strait(60, 1), [500]);
    assert!(strait(61, 1).is_empty());
    assert_eq!(strait(1, 19), [9_500]);
    assert!(strait(1, 20).is_empty());
}

#[test]
fn of_two_ways_of_the_same_length_the_lower_neighbour_counts() {
    // Two ways of two corners and two edges round the land, over the lake above and over the sea below.
    let drawn = Drawn::new(&["xooox", "P~.~.", "x~~~x"], &["00000", "10203", "00000"]);
    let rules = ck_economy::fixtures::shipped();
    let map = drawn.map(&rules);
    let ways = map.ways(&[6], drawn.moves(b"~o"));
    assert_eq!(
        ways[&8],
        Water {
            sea: 500,
            lake: 1_500
        }
    );
    assert_eq!(
        ways[&13],
        Water {
            sea: 1_500,
            lake: 0
        }
    );
}

#[test]
fn own_ground_lies_across_the_water_where_most_of_it_is_off_the_island() {
    let rules = ck_economy::fixtures::shipped();
    let across = |island: &str, shore: &str| {
        let row = format!("{island}P~{shore}");
        let pieces = format!("{}10{}", "1".repeat(island.len()), "2".repeat(shore.len()));
        Drawn::new(&[&row], &[&pieces]).across(&rules)
    };
    let most_off = across("F", "FFF");
    assert_eq!((most_off.own.forest, most_off.own.bog), (true, false));
    let trip = |across: &AcrossWater, class: usize| across.classes[class].own.forest.unwrap().trip;
    assert_eq!((trip(&most_off, 0), trip(&most_off, 1)), (8_000, 8_000));
    assert!(!across("FFF", "F").own.forest);
    assert!(!across("FF", "FF").own.forest, "as much on it as off it");
}

/// A network of one strait between an island place and the mainland.
fn network(length_m: u64, marked: bool) -> LandNetwork {
    let class = |id: &str, going: bool| {
        format!("[[water_class]]\nid = \"{id}\"\nreach_m = 1000\nsea_going = {going}\nbodies = 0\n")
    };
    let classes = if marked {
        "\"currach\""
    } else {
        "\"barge\", \"currach\""
    };
    toml::from_str(&format!(
        "format = 3\nhand_list_sha256 = \"\"\nbaseline_sha256 = \"\"\nnext_node_id = 2\nnext_stretch_id = 0\n\
         river_width_mm = 0\nterrain_sha256 = \"\"\nrivers_sha256 = \"\"\nsea_distance = \"\"\n\
         sea_distance_sha256 = \"\"\nnext_landing_id = 0\n{}{}\
         [[strait]]\nplace = \"island\"\nfrom = 0\nto = 1\nlength_m = {length_m}\nclasses = [{classes}]\n",
        class("barge", false),
        class("currach", true),
    ))
    .unwrap()
}

#[test]
fn a_joined_island_crosses_by_its_strait_and_cuts_from_the_edge_of_its_land() {
    let rules = ck_economy::fixtures::shipped();
    let drawn = Drawn::new(&["P...f"], &["11111"]);
    let map = drawn.map(&rules);
    let mut place = drawn.place();
    place.piece = None;
    let island = Island {
        place: &place,
        home: Some(1),
        id: "island",
    };
    let by = |length_m, marked| joined(&map, &network(length_m, marked), &rules, &island);
    let across = by(500, false);
    assert_eq!(
        across.own,
        ByGround {
            forest: true,
            bog: true
        }
    );
    assert_eq!(
        reached(&across.classes[0], CutGround::Forest),
        [(4, 2_000, 973)]
    );
    assert_eq!(across.classes[0].own.bog.unwrap().trip, 8_973);
    let marked = by(500, true);
    assert_eq!(marked.classes[0].own, ByGround::default());
    assert!(marked.classes[0].cells.forest.is_empty());
    assert_eq!(
        reached(&marked.classes[1], CutGround::Forest),
        [(4, 2_000, 584)]
    );
    assert!(by(30_000, false).classes[0].own.forest.is_some());
    let too_far = by(30_001, false);
    assert!(too_far.own.forest);
    for class in &too_far.classes {
        assert_eq!(
            (class.own, &class.cells),
            (ByGround::default(), &ByGround::default())
        );
    }
}
