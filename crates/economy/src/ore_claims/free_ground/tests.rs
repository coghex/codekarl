//! Free forest and bog: eligibility, the claims written, their factor, and the checks on loading.

use std::collections::BTreeMap;
use std::sync::Arc;

use ck_sim::{Canonical, Reader};

use super::*;
use crate::ore_claims::{OreGrid, OreHolder, OreHolders, OreSite, validate_saved_claims};

const REACH: OutsideReach = OutsideReach {
    limit_m: 10_000,
    half_m: 10_000,
};

/// A map of one row at 100 metres a cell, around the place at `P`, whose own land ends at its cell: `f` free forest,
/// `b` free bog, `F` and `B` the same owned by another place, `.` other free land and `~` sea.
pub(crate) fn strip(row: &str) -> OreReach {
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
                        b'f' | b'F' => Some(CutGround::Forest),
                        b'b' | b'B' => Some(CutGround::Bog),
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

fn distances(place: &OreReach, ground: CutGround) -> Vec<(usize, u32)> {
    place
        .free_cells(ground, REACH)
        .iter()
        .map(|cell| (cell.index, cell.carry_metres))
        .collect()
}

#[test]
fn free_ground_is_unowned_of_its_kind_and_on_the_places_piece_of_land() {
    let place = strip("f~f.bPfF");
    assert_eq!(distances(&place, CutGround::Forest), [(6, 100), (2, 300)]);
    assert_eq!(distances(&place, CutGround::Bog), [(4, 100)]);
    for index in 0..9 {
        assert_eq!(
            place.free_cell(index, CutGround::Forest, REACH).is_some(),
            [2, 6].contains(&index),
            "cell {index}"
        );
    }
    let mut island = place;
    island.piece = None;
    assert!(distances(&island, CutGround::Forest).is_empty());
    assert!(island.free_cell(6, CutGround::Forest, REACH).is_none());
}

#[test]
fn the_limit_is_exact_before_the_distance_is_floored() {
    let mut place = strip("P");
    let (width, height) = (16_usize, 21_usize);
    let at = 20 * width + 15;
    let mut ground = vec![None; width * height];
    ground[at] = Some(CutGround::Forest);
    let mut unowned_land = vec![true; width * height];
    unowned_land[0] = false;
    place.grid = Arc::new(OreGrid {
        width: 16,
        height: 21,
        ore_pm: vec![0; width * height],
        unowned_land,
        cut: CutMap {
            ground,
            pieces: vec![1; width * height],
        },
    });
    place.site.catchment_metres = 2_500;
    place.site.row_scale = 39_056;
    assert_eq!(distances(&place, CutGround::Forest), [(at, 9_999)]);
    place.site.row_scale = 39_057;
    assert!(distances(&place, CutGround::Forest).is_empty());
    assert!(place.free_cell(at, CutGround::Forest, REACH).is_none());
}

#[test]
fn a_cells_weight_falls_to_half_at_the_half_distance() {
    for (metres, factor) in [(0, 1000), (2_000, 833), (5_000, 666), (10_000, 500)] {
        let claim = OreClaim {
            local_pm: 0,
            cells: vec![OutsideCell {
                index: 1,
                ore_pm: WHOLE_CELL_PM,
                carry_metres: metres,
            }],
        };
        assert_eq!(claim.factor_pm(REACH.half_m), factor, "{metres} m");
    }
}

#[test]
fn only_wood_and_turf_cutting_reach_beyond_the_places_land() {
    let rules = crate::fixtures::shipped();
    let mut reaching = Vec::new();
    for building in &rules.buildings {
        for method in &building.methods {
            if let Some((_, reach)) = rules.outside_ground.reach_of(method) {
                assert_eq!(reach, REACH);
                reaching.push(method.id.as_str());
            }
        }
    }
    assert_eq!(reaching, ["turf_cutting", "woodcutting"]);
}

#[test]
fn a_limit_or_half_of_nothing_is_refused() {
    let mut rules = crate::fixtures::shipped();
    rules.outside_ground.bog = Some(OutsideReach {
        limit_m: 10_000,
        half_m: 0,
    });
    let error = rules.validate("economy.toml").unwrap_err().to_string();
    assert!(error.contains("outside_ground.bog"), "{error}");
    rules.outside_ground.bog = None;
    rules.validate("economy.toml").unwrap();
}

fn claim(own: u64, cells: &[u32]) -> SavedOreClaim {
    SavedOreClaim {
        local_pm: own,
        cells: cells.to_vec(),
    }
}

/// The two ends of the row are 2,000 metres from the place: forest, bog and forest again, then plain land.
const ROW: &str = "fffbb...............P..................bb";

type Saved = (
    crate::Rules,
    crate::EconomyState,
    BTreeMap<String, crate::LandCounts>,
);

/// One place with a camp level and a turf level on free cells, and a farm that plans two turf levels: one on own bog and
/// one with a free cell.
fn saved() -> Saved {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    let turf = method_index(&rules, "farm", "turf_cutting");
    let camp = crate::swap_tests::add_building(&rules, place, "lumber_camp", 1);
    let reach = strip(ROW);
    let factor = |claim: &SavedOreClaim, need, ground| {
        check_cut(claim, need, &reach, ground, REACH)
            .unwrap()
            .factor_pm(REACH.half_m)
    };
    let mut wood = crate::tests::level(0, 0, Some("forest"), 13);
    wood.ore_claim = Some(claim(1000, &[0, 1, 2]));
    wood.ore_factor_pm = factor(&claim(1000, &[0, 1, 2]), 4, CutGround::Forest);
    wood.weight_pm = wood.ore_factor_pm;
    place.buildings[camp].level_records = vec![wood].into();
    let mut peat = crate::tests::level(0, turf, Some("bog"), 13);
    peat.ore_claim = Some(claim(1000, &[4]));
    peat.ore_factor_pm = factor(&claim(1000, &[4]), 2, CutGround::Bog);
    peat.weight_pm = peat.ore_factor_pm;
    place.buildings[0].level_records = vec![peat].into();
    place.buildings[0].planned_move = Some(crate::PlannedMove {
        records_version: 0,
        sources: vec![],
        target: turf,
        grounds: vec![Some("bog".into()), Some("bog".into())],
        ore_claims: vec![claim(2000, &[]), claim(1000, &[39])],
        feeders: Vec::new(),
        downsize: None,
    });
    let land = crate::LandCounts {
        land_cells: BTreeMap::from([("forest".into(), 1), ("bog".into(), 4)]),
        ore_reach: Some(reach),
        ..crate::LandCounts::default()
    };
    let lands = BTreeMap::from([(place.id.clone(), land)]);
    (rules, state, lands)
}

fn method_index(rules: &crate::Rules, building: &str, method: &str) -> u32 {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building)
        .unwrap();
    u32::try_from(
        definition
            .methods
            .iter()
            .position(|item| item.id == method)
            .unwrap(),
    )
    .unwrap()
}

#[test]
fn a_save_with_cut_levels_and_a_mixed_plan_loads_with_the_same_holders() {
    let (rules, state, lands) = saved();
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let loaded = crate::EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    let holders = validate_saved_claims(&rules, &lands, &loaded).unwrap();
    assert_eq!(
        holders.cells.keys().copied().collect::<Vec<_>>(),
        [0, 1, 2, 4]
    );
    assert!(
        holders.local_used.is_empty(),
        "own forest and bog are counted in the land budget"
    );
    assert_eq!(
        Some(holders),
        crate::ore_claims::standing_holders(&state.places, &lands)
    );
    for (before, after) in state.places[0]
        .buildings
        .iter()
        .zip(&loaded.places[0].buildings)
    {
        assert_eq!(before.planned_move, after.planned_move);
        for (before, after) in before.level_records.iter().zip(&after.level_records) {
            assert_eq!(before.ore_claim, after.ore_claim);
            assert_eq!(before.ore_factor_pm, after.ore_factor_pm);
        }
    }
}

/// The save with this edit does not load, and the error names the place and this rule.
fn assert_refused(saved: &Saved, edit: &dyn Fn(&mut crate::PlaceState), rule: &str) {
    let (rules, state, lands) = saved;
    let mut edited = state.clone();
    edit(&mut edited.places[0]);
    let error = validate_saved_claims(rules, lands, &edited).unwrap_err();
    assert!(
        error.contains(rule) && error.contains(&state.places[0].id),
        "{rule}: {error}"
    );
}

#[test]
fn edited_saves_are_refused_by_the_rule_they_break() {
    let saved = saved();
    let (rules, state, _) = &saved;
    let camp = state.places[0].buildings.len() - 1;
    let refused = |edit: &dyn Fn(&mut crate::PlaceState), rule: &str| {
        assert_refused(&saved, edit, rule);
    };
    let on_turf = |claim: SavedOreClaim| {
        move |place: &mut crate::PlaceState| {
            place.buildings[0].level_records[0].ore_claim = Some(claim.clone());
        }
    };
    refused(
        &|place| {
            let mut twin = place.buildings[0].level_records[0].clone();
            twin.number = 1;
            place.buildings[0].level_records.push(twin);
        },
        "two holders",
    );
    let oats = method_index(rules, "farm", "turf_cutting") - 1;
    refused(
        &|place| place.buildings[0].level_records[0].method = oats,
        "claim on another method",
    );
    refused(&on_turf(claim(0, &[4])), "exactly the level's cells");
    refused(&on_turf(claim(500, &[4])), "whole cells");
    refused(&on_turf(claim(2000, &[])), "no free cell");
    refused(&on_turf(claim(0, &[4, 3])), "sorted");
    // A forest cell and the place's own cell are not free bog.
    refused(&on_turf(claim(1000, &[0])), "not free ground");
    refused(&on_turf(claim(1000, &[20])), "not free ground");
    refused(
        &|place| place.buildings[0].level_records[0].ore_factor_pm = 1000,
        "carry factor",
    );
    refused(
        &|place| {
            let record = &mut place.buildings[camp].level_records[0];
            record.ore_claim = None;
        },
        "carry factor of a level without a claim",
    );
    // One own forest cell is all the place has: a whole level on own ground beside the camp's part is too much.
    refused(
        &|place| {
            let mut own = crate::tests::level(1, 0, Some("forest"), 13);
            own.paused = true;
            place.buildings[camp].level_records.push(own);
        },
        " building lumber_camp: the levels' own cells exceed the place's forest",
    );
    // The farm's pigs feed in the forest whose one cell the camp cuts: both are named.
    let pigs = method_index(rules, "farm", "pig_keeping");
    refused(
        &|place| {
            let herd = crate::tests::level(1, pigs, Some("forest"), 13);
            place.buildings[0].level_records.push(herd);
        },
        " building farm, lumber_camp: the levels' own cells exceed the place's forest",
    );
}

#[test]
fn edited_plans_are_refused_by_the_rule_they_break() {
    let saved = saved();
    let refused = |edit: &dyn Fn(&mut crate::PlaceState), rule: &str| {
        assert_refused(&saved, edit, rule);
    };
    let plan = |claims: Vec<SavedOreClaim>| {
        move |place: &mut crate::PlaceState| {
            place.buildings[0]
                .planned_move
                .as_mut()
                .unwrap()
                .ore_claims
                .clone_from(&claims);
        }
    };
    refused(&plan(vec![claim(1000, &[39])]), "claim count");
    for ground in [Some("forest".to_owned()), None] {
        refused(
            &|place| {
                let plan = place.buildings[0].planned_move.as_mut().unwrap();
                plan.grounds[1].clone_from(&ground);
            },
            " building farm pending move: destination on another ground",
        );
        // The same without entries, as a plan on own bog alone is saved.
        refused(
            &|place| {
                let plan = place.buildings[0].planned_move.as_mut().unwrap();
                plan.ore_claims.clear();
                plan.grounds[1].clone_from(&ground);
            },
            " building farm pending move: destination on another ground",
        );
    }
    refused(
        &plan(vec![claim(1000, &[39]), claim(1000, &[39])]),
        "repeated cell",
    );
    refused(
        &plan(vec![claim(2000, &[]), claim(2000, &[])]),
        "takes a free cell",
    );
    refused(
        &plan(vec![claim(2000, &[]), claim(1000, &[19])]),
        "not free ground",
    );
}

#[test]
fn an_island_places_held_shore_is_refused_and_a_tidal_places_is_good() {
    let (rules, mut state, lands) = saved();
    state.places[0].buildings[0].planned_move = None;
    // The tidal place has the piece of land it is walked to; the island place on the same piece has none.
    validate_saved_claims(&rules, &lands, &state).unwrap();
    let mut island = lands;
    for land in island.values_mut() {
        land.ore_reach.as_mut().unwrap().piece = None;
    }
    let error = validate_saved_claims(&rules, &island, &state).unwrap_err();
    assert!(error.contains("not free ground"), "{error}");
}

#[test]
fn one_index_holds_the_cells_of_ore_wood_and_turf() {
    let (_, mut state, _) = saved();
    let place = &mut state.places[0];
    let camp = place.buildings.len() - 1;
    let mut holders = OreHolders::default();
    assert!(holders.refresh_place(0, place));
    let turf_level = OreHolder {
        place: 0,
        building: 0,
        level: 0,
    };
    assert_eq!(holders.cells[&4], turf_level);
    assert_eq!(holders.cells[&0].building, camp);
    // An ore level cannot take a cell that turf is cut on, nor turf one that ore is dug on.
    let ore = [OutsideCell {
        index: 4,
        ore_pm: 1000,
        carry_metres: 0,
    }];
    let other = OreHolder {
        place: 1,
        building: 0,
        level: 0,
    };
    assert!(!holders.reserve(other, &claim(3000, &[4]), 3000, &ore));
    assert!(!holders.clone().hold_cells(other, &[4]));
    place.buildings[0].level_records[0].paused = true;
    assert!(holders.refresh_place(0, place));
    assert_eq!(
        holders.cells[&4], turf_level,
        "a paused level keeps its cells"
    );
    place.buildings[0].level_records.clear();
    assert!(holders.refresh_place(0, place));
    assert!(holders.reserve(other, &claim(3000, &[4]), 3000, &ore));
}
