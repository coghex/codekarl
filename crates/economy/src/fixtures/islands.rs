//! A place on a map of one row, and an island whose wood and bog lie across the water.

use std::sync::Arc;

use crate::Rules;
use crate::ore_claims::OreHolders;
use crate::ore_claims::across_water::{
    AcrossWater, ByGround, CellAcross, ClassAcross, Crossing, boat_of,
};
use crate::ore_claims::free_ground::CutGround::{self, Bog, Forest};
use crate::ore_claims::free_ground::CutMap;
use crate::ore_claims::{OreGrid, OreReach, OreSite};

/// A map of one row at 100 metres a cell, around the place at `P`, whose own land ends at its cell: `f` free forest,
/// `b` free bog, `F` and `B` the same owned by another place, `.` other free land and `~` sea.
pub fn strip(row: &str) -> OreReach {
    let mut piece = 1;
    let pieces: Vec<u32> = row
        .bytes()
        .map(|byte| {
            if byte == b'~' {
                piece += 1;
                0
            } else {
                piece
            }
        })
        .collect();
    let x = row.find('P').expect("the place stands on the map");
    OreReach {
        grid: Arc::new(OreGrid {
            width: u32::try_from(row.len()).unwrap(),
            height: 1,
            ore_pm: vec![0; row.len()],
            unowned_land: row
                .bytes()
                .map(|byte| matches!(byte, b'f' | b'b' | b'.'))
                .collect(),
            cut: CutMap {
                ground: row
                    .bytes()
                    .map(|byte| match byte {
                        b'f' | b'F' => Some(Forest),
                        b'b' | b'B' => Some(Bog),
                        _ => None,
                    })
                    .collect(),
                pieces: pieces.clone(),
            },
        }),
        site: OreSite {
            x: u32::try_from(x).unwrap(),
            y: 0,
            // 839 metres of the map are 100 metres of ground.
            row_scale: 7_812,
            catchment_metres: 0,
        },
        piece: Some(pieces[x]),
        across: None,
        place: 0,
        holders: Arc::new(OreHolders::default()),
    }
}

/// The ground across the water that a class reaches: what it is, its index, metres over land and metres over sea.
pub type Reached = (CutGround, usize, u32, u64);

/// An island place whose own ground lies across the water or not, with for each class the sea to its own ground and what it
/// reaches. The map is one row of sixty cells of another piece of land.
pub fn island(
    rules: &Rules,
    own: ByGround<bool>,
    classes: &[(&str, Option<u64>, &[Reached])],
) -> OreReach {
    const CELLS: usize = 60;
    let mut ground = vec![None; CELLS];
    let mut pieces = vec![2; CELLS];
    pieces[0] = 1;
    let classes = classes
        .iter()
        .map(|&(class, own, cells)| {
            let over = |sea| Crossing::over(rules, class, sea, 0);
            let mut found = ClassAcross {
                class: class.to_owned(),
                own: ByGround {
                    forest: own.and_then(over),
                    bog: own.and_then(over),
                },
                ..ClassAcross::default()
            };
            for &(kind, index, land_metres, sea) in cells {
                ground[index] = Some(kind);
                found.cells.of_mut(kind).push(CellAcross {
                    index,
                    land_metres,
                    crossing: over(sea).unwrap(),
                });
            }
            found
        })
        .collect();
    let mut place = strip(&format!("P{}", ".".repeat(CELLS - 1)));
    Arc::make_mut(&mut place.grid).cut = CutMap { ground, pieces };
    place.across = Some(Arc::new(AcrossWater { own, classes }));
    place
}

/// The four cells of forest behind a shore 6,000 metres away.
pub const SHORE: [Reached; 4] = [
    (Forest, 10, 1_000, 6_000),
    (Forest, 11, 1_000, 6_000),
    (Forest, 12, 1_118, 6_000),
    (Forest, 13, 1_118, 6_000),
];

/// An island with sea that only currachs use before that shore.
pub fn currach_island(rules: &Rules) -> OreReach {
    island(rules, ByGround::default(), &[("currach", None, &SHORE)])
}

/// An island beside the mainland, 500 metres off, with forest and bog 2,000 metres beyond its edge; a sea mark keeps barges away.
pub fn joined_island(rules: &Rules, marked: bool) -> OreReach {
    let across = ByGround {
        forest: true,
        bog: true,
    };
    let cells = [
        (Forest, 20, 2_000, 500),
        (Forest, 21, 2_000, 500),
        (Forest, 22, 2_000, 500),
        (Forest, 23, 2_000, 500),
        (Bog, 24, 2_000, 500),
        (Bog, 25, 2_000, 500),
    ];
    let classes: [(&str, Option<u64>, &[Reached]); 2] =
        [("barge", Some(500), &cells), ("currach", Some(500), &cells)];
    let mut place = island(rules, across, &classes[usize::from(marked)..]);
    place.piece = None;
    place
}

pub fn boat(rules: &Rules, class: &str) -> Option<u32> {
    boat_of(rules, class).map(|kind| u32::try_from(kind).unwrap())
}
