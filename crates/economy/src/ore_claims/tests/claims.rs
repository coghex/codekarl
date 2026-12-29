//! Ore cell selection, reservations, contention and saved claims.

use super::*;

#[test]
fn exact_cap_is_checked_before_whole_metre_flooring() {
    assert!(outside_cell(1, 7, 14, 37_430, 2_500, 447, true).is_none());
    assert!(outside_cell(2, 4, 8, 65_536, 2_500, 447, true).is_none());
    let inside = outside_cell(3, 5, 7, 65_536, 2_500, 447, true).unwrap();
    assert_eq!(inside.carry_metres, 4_717);
    assert!(outside_cell(4, 5, 7, 65_536, 2_500, 443, true).is_none());
    assert!(outside_cell(5, 5, 7, 65_536, 2_500, 1_000, false).is_none());
}

#[test]
fn local_first_then_distance_value_and_index_with_whole_cells() {
    let cells = [
        OutsideCell {
            index: 7,
            ore_pm: 1_000,
            carry_metres: 800,
        },
        OutsideCell {
            index: 3,
            ore_pm: 900,
            carry_metres: 300,
        },
        OutsideCell {
            index: 5,
            ore_pm: 1_000,
            carry_metres: 300,
        },
    ];
    let claim = choose_claim(2_500, &cells, &BTreeSet::new()).unwrap();
    assert_eq!(claim.local_pm, 2_500);
    assert_eq!(
        claim.cells.iter().map(|c| c.index).collect::<Vec<_>>(),
        [3, 5]
    );
    assert!(choose_claim(1_000, &cells[..2], &BTreeSet::new()).is_none());
    let held = BTreeSet::from([3, 5]);
    assert!(choose_claim(2_500, &cells, &held).is_none());
}

#[test]
fn factor_weights_each_part_after_its_own_floor() {
    let claim = OreClaim {
        local_pm: 2_000,
        cells: vec![
            OutsideCell {
                index: 1,
                ore_pm: 1_000,
                carry_metres: 1_000,
            },
            OutsideCell {
                index: 2,
                ore_pm: 1_000,
                carry_metres: 3_000,
            },
        ],
    };
    assert_eq!(claim.carry_factor_pm(), 766);
    assert_eq!(
        choose_claim(4_000, &[], &BTreeSet::new())
            .unwrap()
            .carry_factor_pm(),
        1_000
    );
}

#[test]
fn pending_claims_allow_contested_cells_but_reject_short_or_repeated_claims() {
    let eligible = [OutsideCell {
        index: 7,
        ore_pm: 1_000,
        carry_metres: 1_000,
    }];
    let claim = SavedOreClaim {
        local_pm: 3_000,
        cells: vec![7],
    };
    assert!(valid_pending_claims(
        std::slice::from_ref(&claim),
        1,
        &eligible
    ));
    // Independent plans may name the same cell; neither is a holder yet.
    assert!(valid_pending_claims(
        std::slice::from_ref(&claim),
        1,
        &eligible
    ));
    assert!(!valid_pending_claims(
        std::slice::from_ref(&claim),
        2,
        &eligible
    ));
    assert!(!valid_pending_claims(
        &[claim.clone(), claim.clone()],
        2,
        &eligible
    ));
    assert!(!valid_pending_claims(
        &[SavedOreClaim {
            local_pm: 0,
            cells: vec![7]
        }],
        1,
        &eligible
    ));
    assert!(!valid_pending_claims(
        &[SavedOreClaim {
            local_pm: 4_000,
            cells: vec![8]
        }],
        1,
        &eligible
    ));
    let mut bytes = Vec::new();
    claim.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    assert_eq!(SavedOreClaim::decode(&mut reader).unwrap(), claim);
    reader.finish().unwrap();
}

#[test]
fn holders_atomically_resolve_contested_plans_and_release_cells() {
    let candidates = [OutsideCell {
        index: 7,
        ore_pm: 1000,
        carry_metres: 1000,
    }];
    let claim = SavedOreClaim {
        local_pm: 3000,
        cells: vec![7],
    };
    let a = OreHolder {
        place: 0,
        building: 0,
        level: 1,
    };
    let b = OreHolder {
        place: 1,
        building: 0,
        level: 1,
    };
    let mut holders = OreHolders::default();
    assert!(holders.reserve(a, &claim, 3000, &candidates));
    let unchanged = holders.clone();
    assert!(!holders.reserve(b, &claim, 3000, &candidates));
    assert_eq!(holders, unchanged);
    assert!(!holders.release(b, &claim));
    assert_eq!(holders, unchanged);
    assert!(holders.release(a, &claim));
    assert!(holders.reserve(b, &claim, 3000, &candidates));
    let second = SavedOreClaim {
        local_pm: 4000,
        cells: vec![],
    };
    assert!(!holders.reserve(b, &second, 3000, &candidates));
}

#[test]
fn multi_level_reservation_drops_the_whole_move_when_the_last_cell_is_held() {
    let candidates = [
        OutsideCell {
            index: 7,
            ore_pm: 1000,
            carry_metres: 1000,
        },
        OutsideCell {
            index: 8,
            ore_pm: 1000,
            carry_metres: 5000,
        },
    ];
    let a = OreHolder {
        place: 0,
        building: 0,
        level: 0,
    };
    let b0 = OreHolder {
        place: 1,
        building: 0,
        level: 0,
    };
    let b1 = OreHolder {
        place: 1,
        building: 0,
        level: 1,
    };
    let first = SavedOreClaim {
        local_pm: 3000,
        cells: vec![7],
    };
    let second = SavedOreClaim {
        local_pm: 3000,
        cells: vec![8],
    };
    let mut holders = OreHolders::default();
    assert!(holders.reserve(a, &first, 3000, &candidates));
    let before = holders.clone();
    assert!(!holders.reserve_all(&[(b0, second), (b1, first)], 6000, &candidates));
    assert_eq!(holders, before);
    assert!(!holders.cells.contains_key(&8));
}

#[test]
fn nearby_scan_excludes_owned_water_and_out_of_range_cells() {
    let mut grid = OreGrid {
        width: 20,
        height: 20,
        ore_pm: vec![0; 400],
        unowned_land: vec![false; 400],
        cut: free_ground::CutMap::default(),
    };
    let site = OreSite {
        x: 5,
        y: 5,
        row_scale: 65_536,
        catchment_metres: 2_500,
    };
    let inside = 12 * 20 + 10;
    let outside = 13 * 20 + 9;
    let owned = 5 * 20 + 6;
    grid.ore_pm[inside] = 447;
    grid.ore_pm[outside] = 1000;
    grid.ore_pm[owned] = 1000;
    grid.unowned_land[inside] = true;
    grid.unowned_land[outside] = true;
    let cells = grid.nearby(site).unwrap();
    assert_eq!(
        cells.iter().map(|cell| cell.index).collect::<Vec<_>>(),
        [inside]
    );
    assert_eq!(cells[0].carry_metres, 4717);
    grid.ore_pm.pop();
    assert!(grid.nearby(site).is_none());
}

fn load_fixture() -> (
    crate::Rules,
    crate::EconomyState,
    BTreeMap<String, crate::LandCounts>,
    usize,
) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml");
    let mut rules = crate::Rules::load(path).unwrap();
    crate::tests::flatten_pasture(&mut rules);
    let mut state = crate::tests::shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    let farm = &mut place.buildings[0];
    let def = rules
        .buildings
        .iter()
        .find(|def| def.id == farm.kind)
        .unwrap();
    let method = def
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    farm.level_records.truncate(1);
    farm.level_records[0].method = u32::try_from(method).unwrap();
    farm.level_records[0].ore_claim = Some(SavedOreClaim {
        local_pm: 3000,
        cells: vec![1],
    });
    let grid = std::sync::Arc::new(OreGrid {
        width: 3,
        height: 1,
        ore_pm: vec![0, 1000, 1000],
        unowned_land: vec![false, true, true],
        cut: free_ground::CutMap::default(),
    });
    let land = crate::LandCounts {
        material_pm: BTreeMap::from([("iron_ore".to_owned(), 3000)]),
        ore_reach: Some(OreReach {
            piece: None,
            across: None,
            grid,
            site: OreSite {
                x: 0,
                y: 0,
                row_scale: 65_536,
                catchment_metres: 2500,
            },
            place: 0,
            holders: std::sync::Arc::new(OreHolders::default()),
        }),
        ..crate::LandCounts::default()
    };
    let lands = BTreeMap::from([(place.id.clone(), land)]);
    (rules, state, lands, method)
}

#[test]
fn standing_and_contested_plans_roundtrip_and_bad_loads_name_the_rule() {
    let (rules, mut state, lands, method) = load_fixture();
    let claim = SavedOreClaim {
        local_pm: 3000,
        cells: vec![1],
    };
    let building = &mut state.places[0].buildings[0];
    building.planned_move = Some(crate::PlannedMove {
        records_version: 0,
        sources: vec![],
        target: u32::try_from(method).unwrap(),
        grounds: vec![None],
        ore_claims: vec![claim.clone()],
        feeders: Vec::new(),
        downsize: None,
    });
    // A pending move is allowed to name a standing holder's cell.
    assert!(validate_saved_claims(&rules, &lands, &state).is_ok());
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let loaded = crate::EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    assert_eq!(
        loaded.places[0].buildings[0].planned_move,
        state.places[0].buildings[0].planned_move
    );
    assert_eq!(
        loaded.places[0].buildings[0].level_records[0].ore_claim,
        Some(claim.clone())
    );
    assert!(validate_saved_claims(&rules, &lands, &loaded).is_ok());
    let mut missing = loaded.clone();
    missing.places[0].buildings[0].level_records[0].ore_claim = None;
    assert!(
        validate_saved_claims(&rules, &lands, &missing)
            .unwrap_err()
            .contains("missing ore claim")
    );
    // CK-740 A8: a save edited to give the dig a boat is refused, though its claim and both factors stand; the boat would be freed with the level.
    let currach = rules.vehicles.iter().position(|kind| kind.id == "currach");
    let currach = u32::try_from(currach.unwrap()).unwrap();
    for (kind, paused) in [(currach, false), (currach, true), (u32::MAX, false)] {
        let mut boat = loaded.clone();
        let record = &mut boat.places[0].buildings[0].level_records[0];
        record.paused = paused;
        record.boat = Some(kind);
        assert!(
            validate_saved_claims(&rules, &lands, &boat)
                .unwrap_err()
                .contains("a boat on a level that digs ore")
        );
    }
    let mut short = loaded.clone();
    short.places[0].buildings[0].level_records[0].ore_claim = Some(SavedOreClaim {
        local_pm: 0,
        cells: vec![1],
    });
    assert!(
        validate_saved_claims(&rules, &lands, &short)
            .unwrap_err()
            .contains("short")
    );
    let mut duplicate = loaded.clone();
    let plan = duplicate.places[0].buildings[0]
        .planned_move
        .as_mut()
        .unwrap();
    plan.grounds.push(None);
    plan.ore_claims.push(claim);
    assert!(
        validate_saved_claims(&rules, &lands, &duplicate)
            .unwrap_err()
            .contains("repeated cell")
    );
}

/// CK-740 A8: a level that fetches nothing across the water has no boat, whatever it does and whether it works or is paused.
#[test]
fn a_boat_on_a_farm_or_herd_level_is_refused() {
    let (rules, state, lands, dig) = load_fixture();
    let farm = &state.places[0].buildings[0];
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == farm.kind)
        .unwrap();
    let (mut checked, mut herds) = (0, 0);
    for (index, method) in definition.methods.iter().enumerate() {
        if index == dig || rules.outside_ground.reach_of(method).is_some() {
            continue;
        }
        for paused in [false, true] {
            let mut edited = state.clone();
            let record = &mut edited.places[0].buildings[0].level_records[0];
            record.method = u32::try_from(index).unwrap();
            record.ore_claim = None;
            record.ore_factor_pm = 1000;
            record.weight_pm = 1000;
            record.paused = paused;
            assert!(
                validate_saved_claims(&rules, &lands, &edited).is_ok(),
                "{}",
                method.id
            );
            edited.places[0].buildings[0].level_records[0].boat = Some(0);
            let error = validate_saved_claims(&rules, &lands, &edited).unwrap_err();
            assert!(
                error.contains("a boat on a level that cuts nothing"),
                "{}: {error}",
                method.id
            );
        }
        checked += 1;
        herds += usize::from(method.herding.is_some());
    }
    assert!(
        checked > herds && herds > 0,
        "{checked} methods, {herds} herds"
    );
}

#[test]
fn load_rejects_duplicate_holders_excess_local_and_invalid_plans() {
    let (rules, state, lands, method) = load_fixture();
    let mut duplicate = state.clone();
    let original = duplicate.places[0].buildings[0].level_records[0].clone();
    let mut second = original.clone();
    second.number = 1;
    duplicate.places[0].buildings[0].level_records.push(second);
    let error = validate_saved_claims(&rules, &lands, &duplicate).unwrap_err();
    assert!(
        error.contains("place")
            && error.contains("building")
            && error.contains("level 1")
            && error.contains("two holders"),
        "{error}"
    );
    let mut over = state.clone();
    let mut second = original;
    second.number = 1;
    second.ore_claim = Some(SavedOreClaim {
        local_pm: 3000,
        cells: vec![2],
    });
    over.places[0].buildings[0].level_records.push(second);
    let error = validate_saved_claims(&rules, &lands, &over).unwrap_err();
    assert!(
        error.contains("level 1") && error.contains("local ore"),
        "{error}"
    );
    let mut plan = state;
    plan.places[0].buildings[0].planned_move = Some(crate::PlannedMove {
        records_version: 0,
        sources: vec![],
        target: u32::try_from(method).unwrap(),
        grounds: vec![None, None],
        ore_claims: vec![SavedOreClaim {
            local_pm: 3000,
            cells: vec![1],
        }],
        feeders: Vec::new(),
        downsize: None,
    });
    assert!(
        validate_saved_claims(&rules, &lands, &plan)
            .unwrap_err()
            .contains("claim count")
    );
    let pending = plan.places[0].buildings[0].planned_move.as_mut().unwrap();
    pending.grounds.pop();
    pending.ore_claims[0] = SavedOreClaim {
        local_pm: 0,
        cells: vec![1],
    };
    assert!(
        validate_saved_claims(&rules, &lands, &plan)
            .unwrap_err()
            .contains("short")
    );
    let pending = plan.places[0].buildings[0].planned_move.as_mut().unwrap();
    pending.ore_claims[0] = SavedOreClaim {
        local_pm: 4000,
        cells: vec![0],
    };
    assert!(
        validate_saved_claims(&rules, &lands, &plan)
            .unwrap_err()
            .contains("not eligible")
    );
    // A level that feeds the target is held to the same rules, and shares no cell with it.
    let pending = plan.places[0].buildings[0].planned_move.as_mut().unwrap();
    pending.ore_claims[0] = SavedOreClaim {
        local_pm: 3000,
        cells: vec![1],
    };
    pending.feeders = vec![crate::PlannedLevels {
        method: pending.target,
        grounds: vec![None],
        ore_claims: pending.ore_claims.clone(),
    }];
    let refused = |plan: &crate::EconomyState| validate_saved_claims(&rules, &lands, plan);
    assert!(refused(&plan).unwrap_err().contains("repeated cell"));
    let pending = plan.places[0].buildings[0].planned_move.as_mut().unwrap();
    pending.feeders[0].grounds.push(None);
    assert!(refused(&plan).unwrap_err().contains("claim count"));
}

#[test]
fn refreshing_a_place_preserves_its_claim_across_record_renumbering() {
    let (_, mut state, _, _) = load_fixture();
    let mut holders = OreHolders::default();
    assert!(holders.refresh_place(0, &state.places[0]));
    assert_eq!(holders.cells[&1].level, 0);
    state.places[0].buildings[0].level_records[0].number = 7;
    assert!(holders.refresh_place(0, &state.places[0]));
    assert_eq!(holders.cells[&1].level, 7);
    let before = holders.clone();
    let mut duplicate = state.places[0].buildings[0].level_records[0].clone();
    duplicate.number = 8;
    state.places[0].buildings[0].level_records.push(duplicate);
    assert!(!holders.refresh_place(0, &state.places[0]));
    assert_eq!(holders, before);
}

#[test]
fn two_contested_pending_plans_survive_roundtrip_without_holding_the_cell() {
    let (rules, mut state, mut lands, method) = load_fixture();
    let first = &mut state.places[0];
    first.buildings[0].level_records.clear();
    first.buildings[0].planned_move = Some(crate::PlannedMove {
        records_version: 0,
        sources: vec![],
        target: u32::try_from(method).unwrap(),
        grounds: vec![None],
        ore_claims: vec![SavedOreClaim {
            local_pm: 3000,
            cells: vec![1],
        }],
        feeders: Vec::new(),
        downsize: None,
    });
    let mut second = first.clone();
    second.id = "second".into();
    let mut second_land = lands[&first.id].clone();
    second_land.ore_reach.as_mut().unwrap().place = 1;
    lands.insert(second.id.clone(), second_land);
    state.places.push(second);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let loaded = crate::EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    assert!(
        loaded
            .places
            .iter()
            .all(|place| place.buildings[0].planned_move.is_some())
    );
    let holders = validate_saved_claims(&rules, &lands, &loaded).unwrap();
    assert!(holders.cells.is_empty());
    assert!(holders.local_used.is_empty());
}

#[test]
fn competing_plans_value_the_nearest_available_cells_and_replan_after_loss() {
    let cells = [
        OutsideCell {
            index: 1,
            ore_pm: 1000,
            carry_metres: 1000,
        },
        OutsideCell {
            index: 2,
            ore_pm: 1000,
            carry_metres: 5000,
        },
    ];
    let a = plan_claims(3000, &cells, &BTreeSet::new(), 1).unwrap();
    let b = plan_claims(3000, &cells, &BTreeSet::new(), 1).unwrap();
    assert_eq!(a[0].saved().unwrap(), b[0].saved().unwrap());
    assert_eq!(b[0].carry_factor_pm(), 916);
    let later = plan_claims(3000, &cells, &BTreeSet::from([1]), 1).unwrap();
    assert_eq!(later[0].carry_factor_pm(), 821);
    assert_eq!(later[0].saved().unwrap().cells, [2]);
    assert!(plan_claims(3000, &cells, &BTreeSet::from([1, 2]), 1).is_none());
    assert!(plan_claims(3000, &cells, &BTreeSet::new(), 2).is_none());
}
