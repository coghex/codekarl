//! Ore claims.

use super::*;

#[test]
fn ore_capacity_uses_local_then_free_outside_cells() {
    use crate::ore_claims::{OreGrid, OreHolder, OreHolders, OreReach, OreSite, SavedOreClaim};
    use std::sync::Arc;
    let (rules, place) = fixture(300, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let digs = |item: &&Method| item.id == "bog_ore_digging";
    let target = def.methods.iter().find(digs).unwrap();
    let grid = Arc::new(OreGrid {
        width: 2,
        height: 1,
        ore_pm: vec![0, 1000],
        unowned_land: vec![false, true],
        cut: crate::ore_claims::free_ground::CutMap::default(),
    });
    let site = OreSite {
        x: 0,
        y: 0,
        row_scale: 65_536,
        catchment_metres: 2500,
    };
    let mut land = LandCounts {
        material_pm: BTreeMap::from([("iron_ore".into(), 3000)]),
        ore_reach: Some(OreReach {
            piece: None,
            across: None,
            grid: Arc::clone(&grid),
            site,
            place: 0,
            holders: Arc::new(OreHolders::default()),
        }),
        ..LandCounts::default()
    };
    let usage = Usage::new(&rules, &place).unwrap();
    assert_eq!(
        capacity_grounds(
            &rules,
            def,
            &land,
            &crate::FarmlandQuality::of(&land).unwrap(),
            &usage,
            &[],
            target,
            1
        ),
        vec![None]
    );
    let claim = planned_ore_claims(&land, &usage, &[], 1).unwrap();
    assert_eq!(claim[0].local_pm, 3000);
    assert_eq!(claim[0].cells[0].index, 1);
    let saved = vec![claim[0].saved().unwrap()];
    assert!(saved_grounds_fit(&rules, &place, &land, def, &[], target, &[None], &saved).unwrap());
    let mut short = saved.clone();
    short[0].local_pm -= 1;
    assert!(!saved_grounds_fit(&rules, &place, &land, def, &[], target, &[None], &short).unwrap());
    assert!(
        !saved_grounds_fit(
            &rules,
            &place,
            &land,
            def,
            &[],
            target,
            &[None, None],
            &saved
        )
        .unwrap()
    );
    let mut holders = OreHolders::default();
    let holder = OreHolder {
        place: 1,
        building: 0,
        level: 0,
    };
    assert!(holders.reserve(
        holder,
        &SavedOreClaim {
            local_pm: 3000,
            cells: vec![1]
        },
        3000,
        &grid.nearby(site).unwrap()
    ));
    land.ore_reach.as_mut().unwrap().holders = Arc::new(holders);
    assert!(
        capacity_grounds(
            &rules,
            def,
            &land,
            &crate::FarmlandQuality::of(&land).unwrap(),
            &usage,
            &[],
            target,
            1
        )
        .is_empty()
    );
    assert!(!saved_grounds_fit(&rules, &place, &land, def, &[], target, &[None], &saved).unwrap());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same two places must retain, release, and reuse the contested cell."
)]
fn contested_saved_moves_apply_only_the_first_claim() {
    use crate::ore_claims::{OreGrid, OreHolders, OreReach, OreSite, SavedOreClaim};
    use ck_sim::{Canonical, Reader};
    use std::sync::Arc;
    let (rules, mut first) = fixture(300, "oats");
    first.buildings.truncate(1);
    first.pops[0].workers = 50;
    first.pops[0].dependents = 10;
    let farm = definition(&rules, &first.buildings[0]).unwrap();
    let target = farm
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    test_offers(farm, &mut first.buildings[0]);
    let source = first.buildings[0].level_records[0].clone();
    let plan = crate::PlannedMove {
        records_version: first.buildings[0].records_version,
        sources: vec![crate::PlannedSource {
            number: source.number,
            method: source.method,
            ground: source.ground.clone(),
        }],
        target: u32::try_from(target).unwrap(),
        grounds: vec![None],
        ore_claims: vec![SavedOreClaim {
            local_pm: 3000,
            cells: vec![1],
        }],
        feeders: Vec::new(),
        downsize: None,
    };
    first.buildings[0].planned_move = Some(plan.clone());
    let mut second = first.clone();
    second.id = "second".into();
    let grid = Arc::new(OreGrid {
        width: 2,
        height: 1,
        ore_pm: vec![0, 1000],
        unowned_land: vec![false, true],
        cut: crate::ore_claims::free_ground::CutMap::default(),
    });
    let site = OreSite {
        x: 0,
        y: 0,
        row_scale: 65_536,
        catchment_metres: 0,
    };
    let make_land = |place| LandCounts {
        material_pm: BTreeMap::from([("iron_ore".into(), 3000)]),
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        ore_reach: Some(OreReach {
            piece: None,
            across: None,
            grid: Arc::clone(&grid),
            site,
            place,
            holders: Arc::new(OreHolders::default()),
        }),
        ..LandCounts::default()
    };
    let mut saved = crate::tests::shipped_production_fixture(&rules);
    saved.places = vec![first.clone(), second.clone()];
    let mut bytes = Vec::new();
    saved.encode(&mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    let mut loaded = crate::EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    let lands = BTreeMap::from([
        (first.id.clone(), make_land(0)),
        (second.id.clone(), make_land(1)),
    ]);
    let mut holders = crate::ore_claims::validate_saved_claims(&rules, &lands, &loaded).unwrap();
    assert!(
        holders.cells.is_empty(),
        "pending plans do not reserve a cell"
    );
    assert_eq!(
        loaded.places[0].buildings[0].planned_move,
        first.buildings[0].planned_move
    );
    assert_eq!(
        loaded.places[1].buildings[0].planned_move,
        second.buildings[0].planned_move
    );
    second = loaded.places.pop().unwrap();
    first = loaded.places.pop().unwrap();
    let date = Date {
        year: 768,
        month: 2,
        day: 1,
        hour: 12,
    };
    for (index, place) in [&mut first, &mut second].into_iter().enumerate() {
        let prices = place.prices_milli.clone();
        let mut ledger = crate::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        run_place_switches_with_estates(
            &rules,
            place,
            &make_land(index),
            date,
            &prices,
            &mut ledger,
            0,
            None,
            Some(&mut holders),
        )
        .unwrap();
    }
    let won = &first.buildings[0].level_records[0];
    assert_eq!(won.method, u32::try_from(target).unwrap());
    assert_eq!(won.ore_claim.as_ref(), plan.ore_claims.first());
    assert!(won.ore_factor_pm < 1000);
    assert_eq!(holders.cells[&1].place, 0);
    assert_eq!(second.buildings[0].level_records[0].method, source.method);
    assert!(second.buildings[0].planned_move.is_none());
    first.buildings[0].level_records[0].paused = true;
    assert!(holders.refresh_place(0, &first));
    assert_eq!(holders.cells[&1].place, 0, "pausing keeps the claim");
    first.buildings[0].level_records[0].paused = false;

    let current = first.buildings[0].level_records[0].clone();
    first.buildings[0].planned_move = Some(crate::PlannedMove {
        records_version: first.buildings[0].records_version,
        sources: vec![crate::PlannedSource {
            number: current.number,
            method: current.method,
            ground: current.ground,
        }],
        target: source.method,
        grounds: vec![source.ground.clone()],
        ore_claims: Vec::new(),
        feeders: Vec::new(),
        downsize: None,
    });
    second.buildings[0].planned_move = Some(plan);
    let actual_source = &first.buildings[0].level_records[0];
    let actual_def = definition(&rules, &first.buildings[0]).unwrap();
    let actual_plan = first.buildings[0].planned_move.as_ref().unwrap();
    assert!(!first.buildings[0].abandoned);
    assert_eq!(
        actual_plan.records_version,
        first.buildings[0].records_version
    );
    assert!(
        actual_source
            .last_switch
            .is_none_or(|stamp| stamp < (768, 3)),
        "last switch {:?}",
        actual_source.last_switch
    );
    assert!(
        free_capacity(actual_def, &first.buildings[0]).unwrap()
            + u64::from(actual_def.methods[actual_source.method as usize].size_units)
            >= u64::from(actual_def.methods[source.method as usize].size_units)
    );
    assert!(
        saved_grounds_fit(
            &rules,
            &first,
            &make_land(0),
            actual_def,
            &[actual_source],
            &actual_def.methods[source.method as usize],
            std::slice::from_ref(&source.ground),
            &[]
        )
        .unwrap(),
        "switch away should fit"
    );
    let next_month = Date {
        year: 768,
        month: 3,
        day: 1,
        hour: 12,
    };
    for (index, place) in [&mut first, &mut second].into_iter().enumerate() {
        let prices = place.prices_milli.clone();
        let mut ledger = crate::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        run_place_switches_with_estates(
            &rules,
            place,
            &make_land(index),
            next_month,
            &prices,
            &mut ledger,
            0,
            None,
            Some(&mut holders),
        )
        .unwrap();
    }
    assert_eq!(first.buildings[0].level_records[0].method, source.method);
    assert_eq!(
        second.buildings[0].level_records[0].method,
        u32::try_from(target).unwrap()
    );
    assert_eq!(holders.cells[&1].place, 1);
}

#[test]
fn contested_multi_level_move_reserves_no_partial_claim() {
    use crate::ore_claims::{OreGrid, OreHolder, OreHolders, OreReach, OreSite, SavedOreClaim};
    use std::sync::Arc;
    let (rules, mut place) = fixture(300, "oats");
    place.buildings.truncate(1);
    place.pops[0].workers = 50;
    place.buildings[0].units = 10;
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let target = def
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    let source = place.buildings[0].level_records[0].clone();
    let grid = Arc::new(OreGrid {
        width: 3,
        height: 1,
        ore_pm: vec![0, 1000, 1000],
        unowned_land: vec![false, true, true],
        cut: crate::ore_claims::free_ground::CutMap::default(),
    });
    let site = OreSite {
        x: 0,
        y: 0,
        row_scale: 65_536,
        catchment_metres: 0,
    };
    let claim = |cell| SavedOreClaim {
        local_pm: 3000,
        cells: vec![cell],
    };
    let mut holders = OreHolders::default();
    assert!(holders.reserve(
        OreHolder {
            place: 1,
            building: 0,
            level: 0
        },
        &claim(1),
        3000,
        &grid.nearby(site).unwrap()
    ));
    let land = LandCounts {
        material_pm: BTreeMap::from([("iron_ore".into(), 6000)]),
        ore_reach: Some(OreReach {
            piece: None,
            across: None,
            grid,
            site,
            place: 0,
            holders: Arc::new(OreHolders::default()),
        }),
        ..LandCounts::default()
    };
    place.buildings[0].planned_move = Some(crate::PlannedMove {
        records_version: place.buildings[0].records_version,
        sources: vec![crate::PlannedSource {
            number: source.number,
            method: source.method,
            ground: source.ground.clone(),
        }],
        target: u32::try_from(target).unwrap(),
        grounds: vec![None, None],
        ore_claims: vec![claim(2), claim(1)],
        feeders: Vec::new(),
        downsize: None,
    });
    let prices = place.prices_milli.clone();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    let date = Date {
        year: 768,
        month: 2,
        day: 1,
        hour: 12,
    };
    run_place_switches_with_estates(
        &rules,
        &mut place,
        &land,
        date,
        &prices,
        &mut ledger,
        0,
        None,
        Some(&mut holders),
    )
    .unwrap();
    assert_eq!(place.buildings[0].level_records[0].method, source.method);
    assert!(place.buildings[0].planned_move.is_none());
    assert_eq!(holders.cells[&1].place, 1);
    assert!(
        !holders.cells.contains_key(&2),
        "the earlier free destination is not partially reserved"
    );
}

#[test]
fn ore_look_replans_the_far_cell_after_the_near_claim_is_taken() {
    use crate::ore_claims::{OreGrid, OreHolder, OreHolders, OreReach, OreSite};
    use std::sync::Arc;
    let (mut rules, mut place) = fixture(300, "oats");
    // The game digs ore by the day (CK-680); the look's claims are kept for levels made by hand.
    for method in rules
        .buildings
        .iter_mut()
        .flat_map(|item| &mut item.methods)
    {
        method.dug_by_the_day = None;
    }
    place.buildings.truncate(1);
    place.pops[0].workers = 50;
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let target = def
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    test_offers(def, &mut place.buildings[0]);
    let grid = Arc::new(OreGrid {
        width: 6,
        height: 1,
        ore_pm: vec![0, 1000, 0, 0, 0, 1000],
        unowned_land: vec![false, true, true, true, true, true],
        cut: crate::ore_claims::free_ground::CutMap::default(),
    });
    let site = OreSite {
        x: 0,
        y: 0,
        row_scale: 78_112,
        catchment_metres: 0,
    };
    let mut land = LandCounts {
        material_pm: BTreeMap::from([("iron_ore".into(), 3000)]),
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        ore_reach: Some(OreReach {
            piece: None,
            across: None,
            grid: Arc::clone(&grid),
            site,
            place: 0,
            holders: Arc::new(OreHolders::default()),
        }),
        ..LandCounts::default()
    };
    let look_claim = |land: &LandCounts| {
        let look = test_look_in_year(
            &rules,
            &place,
            land,
            0,
            5,
            Some(768),
            &place.prices_milli,
            &BTreeMap::new(),
        )
        .unwrap();
        look.moves
            .into_iter()
            .find(|entry| entry.method == target)
            .and_then(|entry| entry.plan)
            .map(|plan| plan.ore_claims[0].clone())
    };
    let near = look_claim(&land).expect("the nearby cell can supply a complete level");
    assert_eq!(near.cells, vec![1]);
    let eligible = grid.nearby(site).unwrap();
    let near_claim = crate::ore_claims::restore_claim(&near, &eligible).unwrap();
    assert_eq!(near_claim.carry_factor_pm(), 916);
    assert_eq!(
        10_950 * u32::from(near_claim.carry_factor_pm()) / 1000,
        10_030
    );
    let mut holders = OreHolders::default();
    assert!(holders.reserve(
        OreHolder {
            place: 1,
            building: 0,
            level: 0
        },
        &near,
        3000,
        &eligible
    ));
    land.ore_reach.as_mut().unwrap().holders = Arc::new(holders.clone());
    let far = look_claim(&land).expect("the far cell remains available");
    assert_eq!(far.cells, vec![5]);
    let far_claim = crate::ore_claims::restore_claim(&far, &eligible).unwrap();
    assert_eq!(far_claim.carry_factor_pm(), 821);
    assert_eq!(
        10_950 * u32::from(far_claim.carry_factor_pm()) / 1000,
        8_989
    );
    let mut near_only = (*grid).clone();
    near_only.ore_pm[5] = 0;
    land.ore_reach.as_mut().unwrap().grid = Arc::new(near_only);
    assert!(look_claim(&land).is_none());
}

#[test]
fn annual_ore_look_values_source_with_its_carry_factor() {
    let (rules, place) = fixture(300, "oats");
    let building = &place.buildings[0];
    let def = definition(&rules, building).unwrap();
    let method = def
        .methods
        .iter()
        .find(|method| method.id == "bog_ore_digging")
        .unwrap();
    let project = |factor| {
        let mut record = crate::tests::level(0, 0, Some("bog"), 1);
        record.ore_factor_pm = factor;
        record.weight_pm = factor;
        output(
            &rules,
            &place,
            building,
            def,
            method,
            None,
            13,
            1,
            &crate::FarmlandQuality::uniform(1000),
            true,
            None,
            Some(&record),
        )
        .unwrap()
    };
    let local = project(1000);
    let carried = project(766);
    for id in ["bog_ore", "brushwood"] {
        let good = crate::tests::good_at(&rules, id);
        assert!(local[good].cmp(&Fraction::integer(0)).is_gt());
        assert_eq!(carried[good], local[good].mul(&Fraction::ratio(766, 1000)));
    }
}

#[test]
fn carried_ore_look_scales_both_monthly_outputs() {
    let (rules, place) = fixture(300, "oats");
    let def = rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap();
    let index = def
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    let mut record = crate::tests::level(0, u32::try_from(index).unwrap(), None, 13);
    record.ore_factor_pm = 766;
    let mut levels = vec![0; def.methods.len()];
    levels[index] = 1;
    let pools = level_job_pools(def, &levels).unwrap();
    let staffed: Vec<_> = pools
        .iter()
        .map(|pool| ExactRatio::from(pool.places))
        .collect();
    let made = look_month_output(
        &rules,
        &place,
        def,
        &record,
        &pools,
        &staffed,
        1000,
        5,
        &crate::FarmlandQuality::uniform(1000),
        13,
    )
    .unwrap();
    assert_eq!(
        made[crate::tests::good_at(&rules, "bog_ore")],
        Fraction::ratio(83_877, 50)
    );
    assert_eq!(
        made[crate::tests::good_at(&rules, "brushwood")],
        Fraction::ratio(2681, 500)
    );
    let mut annual = vec![Fraction::integer(0); rules.goods.len()];
    for month in 1..=12 {
        let projected = look_month_output(
            &rules,
            &place,
            def,
            &record,
            &pools,
            &staffed,
            1000,
            month,
            &crate::FarmlandQuality::uniform(1000),
            13,
        )
        .unwrap();
        add_quantities(&mut annual, &projected);
    }
    // The payday witness carries these exact annual fractions to 8,387 and 26 whole loads.
    assert_eq!(
        annual[crate::tests::good_at(&rules, "bog_ore")],
        Fraction::ratio(83_877, 10)
    );
    assert_eq!(
        annual[crate::tests::good_at(&rules, "brushwood")],
        Fraction::ratio(2681, 100)
    );
}
