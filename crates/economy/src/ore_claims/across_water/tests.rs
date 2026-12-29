//! What a level across the water makes, which boat it holds, and the checks on loading. Boats: a barge carries 2 tonnes with
//! three hands, a currach 800 kilograms with four.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::CutGround::{Bog, Forest};
use super::*;
use crate::ore_claims::SavedOreClaim;
use crate::ore_claims::free_ground::{CutMap, tests::strip};
use crate::ore_claims::validate_saved_claims;
use crate::{EconomyState, LandCounts, LevelRecord};

/// The ground across the water that a class reaches: what it is, its index, metres over land and metres over sea.
pub(crate) type Reached = (CutGround, usize, u32, u64);

/// An island place whose own ground lies across the water or not, with for each class the sea to its own ground and what it
/// reaches. The map is one row of sixty cells of another piece of land.
pub(crate) fn island(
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
pub(crate) const SHORE: [Reached; 4] = [
    (Forest, 10, 1_000, 6_000),
    (Forest, 11, 1_000, 6_000),
    (Forest, 12, 1_118, 6_000),
    (Forest, 13, 1_118, 6_000),
];

/// An island with sea that only currachs use before that shore.
pub(crate) fn currach_island(rules: &Rules) -> OreReach {
    island(rules, ByGround::default(), &[("currach", None, &SHORE)])
}

/// An island beside the mainland, 500 metres off, with forest and bog 2,000 metres beyond its edge; a sea mark keeps barges away.
pub(crate) fn joined_island(rules: &Rules, marked: bool) -> OreReach {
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

pub(crate) fn boat(rules: &Rules, class: &str) -> Option<u32> {
    boat_of(rules, class).map(|kind| u32::try_from(kind).unwrap())
}

fn method<'a>(rules: &'a Rules, id: &str) -> &'a Method {
    rules
        .buildings
        .iter()
        .flat_map(|kind| &kind.methods)
        .find(|method| method.id == id)
        .unwrap()
}

/// The next level at a place with so many own cells left.
fn level(rules: &Rules, place: &OreReach, id: &str, own: u64) -> Option<CutLevel> {
    CutReach::of(rules, place, method(rules, id))
        .unwrap()
        .level(|cells| cells <= own)
}

/// A level of so many own cells and these free ones, with its weight and its factor.
fn cut(
    own_cells: u64,
    cells: &[u32],
    (weight_pm, factor_pm): (u16, u16),
    boat: Option<u32>,
) -> CutLevel {
    CutLevel {
        own_cells,
        claim: (!cells.is_empty()).then(|| SavedOreClaim {
            local_pm: own_cells * 1000,
            cells: cells.to_vec(),
        }),
        carriage: Carriage {
            weight_pm,
            factor_pm,
        },
        boat,
    }
}

#[test]
fn a_boats_way_counts_as_carrying_and_bounds_what_a_level_makes() {
    let rules = crate::fixtures::shipped();
    let haul = |id: &str, class: &str, sea| {
        let half_m = 10_000;
        let crossing = Crossing::over(&rules, class, sea, 0).unwrap();
        let haul = LevelYear::of(&rules, method(&rules, id), half_m)
            .haul(boat_of(&rules, class).unwrap(), 0, crossing)
            .unwrap();
        (crossing.trip, haul.metres, haul.ceiling_pm)
    };
    assert_eq!(haul("woodcutting", "currach", 6_000), (15_000, 9_940, 402));
    assert_eq!(haul("turf_cutting", "currach", 6_000).1, 12_336);
    assert_eq!(haul("turf_cutting", "currach", 6_000).2, 324);
    assert_eq!(haul("woodcutting", "barge", 6_000), (19_667, 3_497, 857));
    assert_eq!(haul("woodcutting", "currach", 8_000).1, 10_799);
    assert_eq!(haul("woodcutting", "currach", 8_000).2, 370);
    assert_eq!(haul("woodcutting", "barge", 500), (8_973, 2_316, 1000));
    assert_eq!(haul("woodcutting", "currach", 500), (8_584, 7_578, 527));
}

#[test]
fn a_level_takes_the_class_that_brings_the_most() {
    let rules = crate::fixtures::shipped();
    let (barge, currach) = (boat(&rules, "barge"), boat(&rules, "currach"));
    let wood = |place: &OreReach, own| level(&rules, place, "woodcutting", own);
    let shore = [10, 11, 12, 13];
    assert_eq!(
        wood(&currach_island(&rules), 0),
        Some(cut(0, &shore, (475, 402), currach))
    );
    let both = |barge: &[Reached], currach: &[Reached]| {
        island(
            &rules,
            ByGround::default(),
            &[("barge", None, barge), ("currach", None, currach)],
        )
    };
    assert_eq!(
        wood(&both(&SHORE, &SHORE), 0),
        Some(cut(0, &shore, (686, 686), barge))
    );

    // A cell on a farther shore makes the whole level slower.
    let mut farther = SHORE;
    farther[3] = (Forest, 13, 500, 8_000);
    let place = island(&rules, ByGround::default(), &[("currach", None, &farther)]);
    assert_eq!(wood(&place, 0), Some(cut(0, &shore, (474, 370), currach)));

    // Where the barge reaches three cells the currach brings all; with one more, farther off, the barge does, past the fourth.
    let three = &SHORE[..3];
    assert_eq!(
        wood(&both(three, &SHORE), 0),
        Some(cut(0, &shore, (475, 402), currach))
    );
    let fifth = (Forest, 14, 2_000, 6_000);
    let by_barge = [SHORE[0], SHORE[1], SHORE[2], fifth];
    let by_currach = [SHORE[0], SHORE[1], SHORE[2], SHORE[3], fifth];
    assert_eq!(
        wood(&both(&by_barge, &by_currach), 0),
        Some(cut(0, &[10, 11, 12, 14], (676, 676), barge))
    );
}

#[test]
fn own_ground_across_the_water_takes_a_boat_and_other_ground_none() {
    let rules = crate::fixtures::shipped();
    let (barge, currach) = (boat(&rules, "barge"), boat(&rules, "currach"));
    let joined = joined_island(&rules, false);
    let marked = joined_island(&rules, true);
    let free = [20, 21, 22, 23];
    let wood = |place: &OreReach, own| level(&rules, place, "woodcutting", own);
    assert_eq!(wood(&joined, 0), Some(cut(0, &free, (698, 698), barge)));
    assert_eq!(wood(&marked, 0), Some(cut(0, &free, (510, 510), currach)));
    assert_eq!(wood(&joined, 4), Some(cut(4, &[], (811, 811), barge)));
    assert_eq!(wood(&marked, 4), Some(cut(4, &[], (568, 527), currach)));
    assert_eq!(
        wood(&joined, 2),
        Some(cut(2, &free[..2], (754, 754), barge))
    );
    let turf = level(&rules, &joined, "turf_cutting", 2);
    assert_eq!(turf, Some(cut(2, &[], (776, 776), barge)));

    let own = |forest| {
        let own = ByGround { forest, bog: false };
        island(&rules, own, &[("currach", Some(6_000), &[])])
    };
    assert_eq!(wood(&own(true), 4), Some(cut(4, &[], (501, 402), currach)));
    assert_eq!(wood(&own(false), 4), Some(cut(4, &[], (1000, 1000), None)));

    // Own ground that no boat reaches is as good as none, and the free cells make the level.
    let own = ByGround {
        forest: true,
        bog: false,
    };
    let beyond = island(&rules, own, &[("currach", None, &SHORE)]);
    assert_eq!(
        wood(&beyond, 4),
        Some(cut(0, &[10, 11, 12, 13], (475, 402), currach))
    );
    assert_eq!(
        wood(&island(&rules, own, &[("currach", None, &[])]), 4),
        None
    );
}

/// A game of one place with a camp of one level of woodcutting.
fn game(rules: &Rules, level: CutLevel) -> EconomyState {
    let mut state = crate::tests::shipped_production_fixture(rules);
    let place = &mut state.places[0];
    let camp = crate::swap_tests::add_building(rules, place, "lumber_camp", 1);
    let mut record = crate::tests::level(0, 0, Some("forest"), 13);
    record.ore_claim = level.claim;
    record.ore_factor_pm = level.carriage.factor_pm;
    record.weight_pm = level.carriage.weight_pm;
    record.boat = level.boat;
    place.buildings[camp].level_records = vec![record].into();
    state
}

fn lands(state: &EconomyState, place: OreReach) -> BTreeMap<String, LandCounts> {
    let land = LandCounts {
        land_cells: BTreeMap::from([("forest".into(), 4), ("bog".into(), 4)]),
        ore_reach: Some(place),
        ..LandCounts::default()
    };
    BTreeMap::from([(state.places[0].id.clone(), land)])
}

#[test]
fn levels_across_the_water_load_with_their_boats_and_edited_ones_are_refused() {
    use ck_sim::Canonical;
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let (barge, currach) = (boat(&rules, "barge"), boat(&rules, "currach"));
    let shore = [10, 11, 12, 13];
    let one_shore = island(
        &rules,
        ByGround::default(),
        &[("barge", None, &SHORE[..3]), ("currach", None, &SHORE)],
    );
    let both = island(
        &rules,
        ByGround::default(),
        &[("barge", None, &SHORE), ("currach", None, &SHORE)],
    );
    let joined = joined_island(&rules, false);
    let marked = joined_island(&rules, true);
    let island_by_currach = currach_island(&rules);
    let ashore = ByGround {
        forest: true,
        bog: false,
    };
    let beyond = island(&rules, ashore, &[("currach", None, &SHORE)]);
    let check = |place: &OreReach, level: CutLevel| {
        let state = game(&rules, level);
        validate_saved_claims(&rules, &lands(&state, place.clone()), &state).map(|_| state)
    };
    for (place, own) in [
        (&both, 0),
        (&island_by_currach, 0),
        (&joined, 4),
        (&joined, 2),
    ] {
        let state = check(place, level(&rules, place, "woodcutting", own).unwrap()).unwrap();
        let mut bytes = Vec::new();
        state.encode(&mut bytes).unwrap();
        let loaded = EconomyState::decode(&mut ck_sim::Reader::new(&bytes)).unwrap();
        let records = |state: &EconomyState| -> Vec<LevelRecord> {
            state.places[0]
                .buildings
                .iter()
                .flat_map(|building| building.level_records.to_vec())
                .collect()
        };
        assert_eq!(records(&state), records(&loaded));
    }
    for (place, edited, rule) in [
        (
            &both,
            cut(4, &[], (1000, 1000), barge),
            "nothing across the water",
        ),
        (&both, cut(0, &shore, (686, 686), None), "and no boat"),
        (&both, cut(0, &shore, (686, 686), currach), "carry factor"),
        (&both, cut(0, &shore, (475, 475), currach), "carry factor"),
        (
            &one_shore,
            cut(0, &shore, (686, 686), barge),
            "not free ground",
        ),
        (&joined, cut(4, &[], (811, 811), None), "and no boat"),
        (&joined, cut(4, &[], (1000, 1000), barge), "carry factor"),
        (
            &island_by_currach,
            cut(0, &shore, (402, 402), currach),
            "weight does not match claim",
        ),
        (
            &marked,
            cut(4, &[], (527, 527), currach),
            "weight does not match own ground",
        ),
        (
            &beyond,
            cut(1, &shore[..3], (475, 402), currach),
            "does not reach",
        ),
    ] {
        let error = check(place, edited).map(|_| ()).unwrap_err();
        assert!(error.contains(rule), "{rule}: {error}");
    }
}
