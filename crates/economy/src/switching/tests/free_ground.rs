//! Moves into wood and turf cutting on free ground beyond the place's land (CK-734).

use super::*;
use crate::ore_claims::SavedOreClaim;
use crate::ore_claims::free_ground::tests::strip;

/// Bog at 2,000 metres on both sides, one cell each, and forest nowhere.
const FAR_BOG: &str = "b...................P...................b";

fn method_at(rules: &Rules, kind: &str, id: &str) -> usize {
    rules
        .buildings
        .iter()
        .find(|item| item.id == kind)
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == id)
        .unwrap()
}

fn land(row: &str, forest: u32, bog: u32) -> LandCounts {
    LandCounts {
        land_cells: BTreeMap::from([
            ("pasture".into(), 10),
            ("forest".into(), forest),
            ("bog".into(), bog),
        ]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        ore_reach: Some(strip(row)),
        ..LandCounts::default()
    }
}

fn claim(own: u64, cells: &[u32]) -> SavedOreClaim {
    SavedOreClaim {
        local_pm: own,
        cells: cells.to_vec(),
    }
}

fn date(month: u8) -> Date {
    Date {
        year: 768,
        month,
        day: 1,
        hour: 12,
    }
}

fn settle(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    month: u8,
    holders: &mut crate::ore_claims::OreHolders,
) {
    let prices = place.prices_milli.clone();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    run_place_switches_with_estates(
        rules,
        place,
        land,
        date(month),
        &prices,
        &mut ledger,
        0,
        None,
        Some(holders),
    )
    .unwrap();
}

/// A farm of `units` with one level of oats, staffed by fifty peasants.
fn farm(units: u32) -> (Rules, PlaceState) {
    let (rules, mut place) = fixture(300, "oats");
    place.buildings.truncate(1);
    place.pops[0].workers = 50;
    place.pops[0].dependents = 10;
    place.buildings[0].units = units;
    let def = definition(&rules, &place.buildings[0]).unwrap().clone();
    test_offers(&def, &mut place.buildings[0]);
    (rules, place)
}

/// The farm of five units where people are cold and peat is dear.
fn cold_farm() -> (Rules, PlaceState) {
    let (mut rules, mut place) = farm(5);
    let peat = crate::tests::good_at(&rules, "peat");
    place.prices_milli[peat] = 1_000_000;
    place.month_opening_prices_milli = place.prices_milli.clone();
    rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap()
        .fuel_need_milli_day = 1000;
    (rules, place)
}

/// A plan of the farm's only level into turf cutting.
fn turf_plan(
    rules: &Rules,
    place: &PlaceState,
    levels: usize,
    claims: Vec<SavedOreClaim>,
) -> crate::PlannedMove {
    let source = &place.buildings[0].level_records[0];
    crate::PlannedMove {
        records_version: place.buildings[0].records_version,
        sources: vec![crate::PlannedSource {
            number: source.number,
            method: source.method,
            ground: source.ground.clone(),
        }],
        target: u32::try_from(method_at(rules, "farm", "turf_cutting")).unwrap(),
        grounds: vec![Some("bog".into()); levels],
        ore_claims: claims,
        feeders: Vec::new(),
        downsize: None,
    }
}

#[test]
fn a_camp_level_takes_its_own_cell_and_the_three_nearest_free_ones() {
    // Free forest at 300 metres on both sides, then at 800 and at 2,000.
    let row = "f..P..f....f...........f";
    let (rules, mut place) = farm(5);
    let camp_method = method_at(&rules, "lumber_camp", "woodcutting");
    let camp = rules
        .buildings
        .iter()
        .find(|item| item.id == "lumber_camp")
        .unwrap();
    let target = &camp.methods[camp_method];
    let ground = land(row, 1, 0);
    let usage = Usage::new(&rules, &place).unwrap();
    let claims = claims_after(&rules, camp, &ground, &usage, &[], target, 1).unwrap();
    assert_eq!(claims[0].saved().unwrap(), claim(1000, &[0, 6, 11]));
    assert_eq!(claims[0].factor_pm(10_000), 966);
    let quality = crate::FarmlandQuality::uniform(1000);
    let grounds = |row: &str| {
        let ground = land(row, 1, 0);
        let usage = Usage::new(&rules, &place).unwrap();
        capacity_grounds(&rules, camp, &ground, &quality, &usage, &[], target, 3)
    };
    assert_eq!(
        grounds(row),
        [Some("forest".to_owned())],
        "one own cell and four free ones fill one level"
    );
    assert!(grounds("f..P..f").is_empty(), "two free cells are too few");

    // Standing, the level uses one cell of the place's budget, paused or not, and gives it back.
    let index = crate::swap_tests::add_building(&rules, &mut place, "lumber_camp", 1);
    let mut record = crate::tests::level(0, 0, Some("forest"), 13);
    record.ore_claim = claims[0].saved();
    record.ore_factor_pm = 966;
    record.paused = true;
    place.buildings[index].level_records = vec![record].into();
    let mut usage = Usage::new(&rules, &place).unwrap();
    assert_eq!(usage.cells["forest"], 1);
    assert_eq!(overdrawn_ground(&rules, &place, &ground).unwrap(), None);
    let source = &place.buildings[index].level_records[0];
    release_saved_sources(camp, &[source], &mut usage);
    assert_eq!(usage.cells["forest"], 0);

    // Pig keeping, whose resource is forest too, reaches none of it.
    for building in &rules.buildings {
        for method in building.methods.iter().filter(|m| m.id == "pig_keeping") {
            assert!(cutting_reach(&rules, &ground, method).is_none());
        }
    }
}

/// What a level makes of a good in a whole year at full staffing, from the day's production.
fn made_in_a_year(rules: &Rules, building: &BuildingState, method: usize, id: &str) -> u64 {
    let def = definition(rules, building).unwrap();
    let good = crate::tests::good_at(rules, id);
    let (annual, fixed) = def.methods[method].annual_output.get(id).map_or_else(
        || (def.methods[method].byproducts[id], true),
        |annual| (*annual, false),
    );
    let days = level_job_pools(def, &building.method_levels)
        .unwrap()
        .iter()
        .map(|pool| ((0, 0, pool.job.id.clone()), pool.places * 1_000_000))
        .collect();
    let mut building = building.clone();
    let full = vec![1000; building.level_records.len()];
    let mut made = 0;
    let mut dates = 0_u128;
    for month in 1..=12 {
        for day in 1..=ck_sim::days_in_month(769, month).unwrap() {
            dates += 1;
            made += crate::daily_production::accrue_raw_good(
                rules,
                def,
                &mut building,
                0,
                method,
                good,
                annual,
                fixed,
                &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
                Date {
                    year: 769,
                    month,
                    day,
                    hour: 0,
                },
                &days,
                &full,
                0,
            )
            .unwrap();
        }
    }
    // Each day floors less than one tick.
    let carry = building.production_carries[method][good] + dates;
    made + u64::from(carry >= crate::daily_production::TICKS_PER_UNIT)
}

#[test]
fn a_camp_level_on_free_forest_makes_and_uses_its_factor_and_pays_whole_wages() {
    let (rules, mut place) = farm(5);
    let index = crate::swap_tests::add_building(&rules, &mut place, "lumber_camp", 1);
    let camp = &mut place.buildings[index];
    camp.units = 5;
    camp.method_levels = vec![1];
    camp.level_records = vec![crate::tests::level(0, 0, Some("forest"), 13)].into();
    let own = camp.clone();
    camp.level_records[0].ore_claim = Some(claim(1000, &[0, 6, 11]));
    camp.level_records[0].ore_factor_pm = 966;
    let far = camp.clone();
    let mut both = far.clone();
    both.units = 10;
    both.levels = 2;
    both.method_levels = vec![2];
    both.level_records
        .push(crate::tests::level(1, 0, Some("forest"), 13));
    for (id, whole, part) in [("hardwood", 12_000, 11_592), ("brushwood", 3_000, 2_898)] {
        assert_eq!(made_in_a_year(&rules, &own, 0, id), whole);
        assert_eq!(made_in_a_year(&rules, &far, 0, id), part);
        assert_eq!(made_in_a_year(&rules, &both, 0, id), whole + part, "{id}");
    }

    let def = definition(&rules, &own).unwrap();
    let pools = level_job_pools(def, &own.method_levels).unwrap();
    let tools = |building: &BuildingState| {
        crate::upkeep::level_tool_needs(def, building, &pools, &[10], 1, 31, 365)
            .unwrap()
            .into_iter()
            .map(|need| need.amount)
            .collect::<Vec<_>>()
    };
    let expected: Vec<_> = tools(&own)
        .into_iter()
        .map(|need| need * ExactRatio::from_signed(966, 1000))
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(tools(&far), expected);

    let pay = |camp: &BuildingState| {
        level_job_pools(def, &camp.method_levels)
            .unwrap()
            .iter()
            .map(|pool| (pool.job.id.clone(), pool.places, pool.job.wage_weight_pm))
            .collect::<Vec<_>>()
    };
    assert_eq!(pay(&own), pay(&far));
}

#[test]
fn a_farm_plans_turf_on_free_bog_and_makes_what_the_look_forecast() {
    let (rules, mut place) = cold_farm();
    let turf = method_at(&rules, "farm", "turf_cutting");
    let peat = crate::tests::good_at(&rules, "peat");
    let far = land(FAR_BOG, 0, 0);
    let near = land(FAR_BOG, 0, 2);
    let plan = |land: &LandCounts| {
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
        let answer = look.answer.expect("the peat pays");
        let entry = look.moves[answer].clone();
        assert_eq!(entry.method, turf);
        entry
    };
    let entry = plan(&far);
    let written = entry.plan.clone().unwrap();
    assert_eq!(written.ore_claims, [claim(0, &[0, 40])]);
    assert_eq!(written.grounds, [Some("bog".to_owned())]);
    let whole = plan(&near);
    assert!(
        whole.plan.is_none_or(|plan| plan.ore_claims.is_empty()),
        "a move onto own bog alone writes no claims"
    );

    // The look's forecast of the peat, for the same move onto free bog and onto own bog.
    let quality = crate::FarmlandQuality::uniform(1000);
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let forecast = |land: &LandCounts| {
        let usage = Usage::new(&rules, &place).unwrap();
        let source = &place.buildings[0].level_records[0];
        let group = LevelGroup {
            ore_claims: claims_after(&rules, def, land, &usage, &[source], &def.methods[turf], 1)
                .unwrap(),
            ..level_group(turf, &[Some("bog".into())])
        };
        let exact = candidate_for_move(
            &rules,
            &place,
            &place.buildings[0],
            def,
            0,
            &[source.number],
            &[group],
            768,
            5,
            &place.prices_milli,
            &quality,
            ck_sim::GameTime::from_date(date(5)).unwrap(),
            0,
        )
        .unwrap();
        let made = output(
            &rules,
            &place,
            &place.buildings[0],
            def,
            &def.methods[turf],
            Some("bog"),
            13,
            5,
            &quality,
            true,
            Some(&exact),
            None,
        )
        .unwrap();
        made[peat].clone()
    };
    assert_eq!(forecast(&near), Fraction::integer(16_000));
    assert_eq!(forecast(&far), Fraction::integer(13_328));

    let mut holders = crate::ore_claims::OreHolders::default();
    place.buildings[0].planned_move =
        Some(turf_plan(&rules, &place, 1, written.ore_claims.clone()));
    settle(&rules, &mut place, &far, 6, &mut holders);
    let level = &place.buildings[0].level_records[0];
    assert_eq!(level.method as usize, turf);
    assert_eq!(level.ore_claim, Some(claim(0, &[0, 40])));
    assert_eq!(level.ore_factor_pm, 833);
    assert_eq!(holders.cells.keys().copied().collect::<Vec<_>>(), [0, 40]);
    assert_eq!(
        made_in_a_year(&rules, &place.buildings[0], turf, "peat"),
        13_328
    );
    let mut own = place.buildings[0].clone();
    own.level_records[0].ore_claim = None;
    own.level_records[0].ore_factor_pm = 1000;
    assert_eq!(made_in_a_year(&rules, &own, turf, "peat"), 16_000);

    // Switched away, the level frees its cells.
    let mut back = turf_plan(&rules, &place, 1, Vec::new());
    back.target = 0;
    back.grounds = vec![Some("pasture".into())];
    place.buildings[0].planned_move = Some(back);
    settle(&rules, &mut place, &far, 7, &mut holders);
    assert_eq!(place.buildings[0].level_records[0].method, 0);
    assert!(holders.cells.is_empty());
}

#[test]
fn a_mixed_plan_is_made_as_written_or_not_at_all() {
    // Three own bog cells and free bog at 2,000 metres on the right only.
    let row = "P...................b";
    let (rules, place) = farm(10);
    let turf = method_at(&rules, "farm", "turf_cutting");
    let ground = land(row, 0, 3);
    let def = definition(&rules, &place.buildings[0]).unwrap();
    let source = &place.buildings[0].level_records[0];
    let usage = Usage::new(&rules, &place).unwrap();
    let written: Vec<_> = claims_after(
        &rules,
        def,
        &ground,
        &usage,
        &[source],
        &def.methods[turf],
        2,
    )
    .unwrap()
    .iter()
    .map(|claim| claim.saved().unwrap())
    .collect();
    assert_eq!(written, [claim(2000, &[]), claim(1000, &[20])]);

    let mut planned = place.clone();
    planned.buildings[0].planned_move = Some(turf_plan(&rules, &place, 2, written));
    let mut made = planned.clone();
    let mut holders = crate::ore_claims::OreHolders::default();
    settle(&rules, &mut made, &ground, 6, &mut holders);
    let levels: Vec<_> = made.buildings[0]
        .level_records
        .iter()
        .map(|record| {
            assert_eq!(record.method as usize, turf);
            (record.ore_claim.clone(), record.ore_factor_pm)
        })
        .collect();
    assert_eq!(levels, [(None, 1000), (Some(claim(1000, &[20])), 916)]);

    // A place earlier in the order took the cell first: neither level is made and the source stays.
    let mut taken = crate::ore_claims::OreHolders::default();
    let rival = crate::ore_claims::OreHolder {
        place: 1,
        building: 0,
        level: 0,
    };
    assert!(taken.hold_cells(rival, &[20]));
    let mut dropped = planned.clone();
    settle(&rules, &mut dropped, &ground, 6, &mut taken);
    assert!(dropped.buildings[0].planned_move.is_none());
    assert_eq!(
        dropped.buildings[0].level_records,
        place.buildings[0].level_records
    );
    assert_eq!(taken.cells.values().collect::<Vec<_>>(), [&rival]);

    // So is a move whose own cells no longer fit together, though each level's would alone.
    let mut dropped = planned.clone();
    settle(
        &rules,
        &mut dropped,
        &land(row, 0, 2),
        6,
        &mut crate::ore_claims::OreHolders::default(),
    );
    assert_eq!(
        dropped.buildings[0].level_records,
        place.buildings[0].level_records
    );

    // Loaded from a save, the 1st goes the same way.
    let mut state = crate::tests::shipped_production_fixture(&rules);
    state.places = vec![planned];
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = ck_sim::Reader::new(&bytes);
    let mut loaded = crate::EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    let mut again = loaded.places.remove(0);
    settle(
        &rules,
        &mut again,
        &ground,
        6,
        &mut crate::ore_claims::OreHolders::default(),
    );
    assert_eq!(again.buildings, made.buildings);
}

#[test]
fn turf_on_own_bog_alone_is_planned_and_made_as_without_a_reach() {
    let (rules, place) = cold_farm();
    let mut results = Vec::new();
    let with = land(FAR_BOG, 0, 2);
    let without = LandCounts {
        ore_reach: None,
        ..with.clone()
    };
    for ground in [&with, &without] {
        let mut place = place.clone();
        // A farm looks on one day of the winter.
        for (month, days) in [(11, 30), (12, 31)] {
            for day in 1..=days {
                let today = Date { day, ..date(month) };
                plan_place_switches(
                    &rules,
                    &mut place,
                    ground,
                    today,
                    0,
                    None,
                    &crate::contracts::ContractBook::default(),
                )
                .unwrap();
            }
        }
        let plan = place.buildings[0].planned_move.clone();
        let looked = place.buildings.clone();
        settle(
            &rules,
            &mut place,
            ground,
            1,
            &mut crate::ore_claims::OreHolders::default(),
        );
        results.push((plan, looked, place.buildings));
    }
    assert!(results[0].0.as_ref().is_some_and(|plan| {
        plan.ore_claims.is_empty() && plan.grounds == [Some("bog".to_owned())]
    }));
    assert!(results[0].2[0].level_records[0].ore_claim.is_none());
    assert_eq!(results[0], results[1]);
}

#[test]
fn plans_for_the_same_cells_load_and_the_first_place_gets_them() {
    let (rules, first) = cold_farm();
    let mut second = first.clone();
    second.id = format!("{}-second", first.id);
    let mut places = vec![first, second];
    let mut lands = Vec::new();
    for (index, place) in places.iter_mut().enumerate() {
        let plan = turf_plan(&rules, place, 1, vec![claim(0, &[0, 40])]);
        place.buildings[0].planned_move = Some(plan);
        let mut ground = land(FAR_BOG, 0, 0);
        ground.ore_reach.as_mut().unwrap().place = index;
        lands.push(ground);
    }
    let mut state = crate::tests::shipped_production_fixture(&rules);
    state.places = places;
    let by_place = state
        .places
        .iter()
        .zip(&lands)
        .map(|(place, land)| (place.id.clone(), land.clone()))
        .collect();
    let mut holders = crate::ore_claims::validate_saved_claims(&rules, &by_place, &state).unwrap();
    assert!(holders.cells.is_empty(), "a plan holds nothing");
    for (place, land) in state.places.iter_mut().zip(&lands) {
        settle(&rules, place, land, 6, &mut holders);
    }
    let levels: Vec<_> = state
        .places
        .iter()
        .map(|place| place.buildings[0].level_records[0].ore_claim.clone())
        .collect();
    assert_eq!(levels, [Some(claim(0, &[0, 40])), None]);
    assert_eq!(state.places[1].buildings[0].level_records[0].method, 0);
    assert!(holders.cells.values().all(|holder| holder.place == 0));
}

#[test]
fn no_look_and_no_saved_plan_founds_a_level_across_the_water() {
    use crate::ore_claims::across_water::ByGround;
    use crate::ore_claims::across_water::tests::{island, joined_island};
    let (rules, place) = cold_farm();
    let turf = u32::try_from(method_at(&rules, "farm", "turf_cutting")).unwrap();
    let ground = |reach: crate::ore_claims::OreReach, bog| {
        let mut land = land(FAR_BOG, 0, bog);
        land.ore_reach = Some(reach);
        land
    };
    let bog = [
        (
            crate::ore_claims::free_ground::CutGround::Bog,
            10,
            1_000,
            6_000,
        ),
        (
            crate::ore_claims::free_ground::CutGround::Bog,
            11,
            1_000,
            6_000,
        ),
    ];
    let apart = |own: u32| {
        ground(
            island(&rules, ByGround::default(), &[("currach", None, &bog)]),
            own,
        )
    };
    let joined = ground(joined_island(&rules, false), 2);
    let planned = |land: &LandCounts| {
        let mut place = place.clone();
        for (month, days) in [(11, 30), (12, 31)] {
            for day in 1..=days {
                let today = Date { day, ..date(month) };
                plan_place_switches(
                    &rules,
                    &mut place,
                    land,
                    today,
                    0,
                    None,
                    &crate::contracts::ContractBook::default(),
                )
                .unwrap();
            }
        }
        place.buildings[0]
            .planned_move
            .as_ref()
            .map(|plan| plan.target)
    };
    assert_ne!(planned(&apart(0)), Some(turf), "free bog across the water");
    assert_ne!(planned(&joined), Some(turf), "own bog across the water");
    assert_eq!(planned(&apart(2)), Some(turf), "own bog on the island");

    let load = |land: &LandCounts, claims| {
        let mut state = crate::tests::shipped_production_fixture(&rules);
        let mut place = place.clone();
        place.buildings[0].planned_move = Some(turf_plan(&rules, &place, 1, claims));
        let lands = BTreeMap::from([(place.id.clone(), land.clone())]);
        state.places = vec![place];
        crate::ore_claims::validate_saved_claims(&rules, &lands, &state).map(|_| state)
    };
    assert!(load(&joined, Vec::new()).is_err());
    assert!(load(&joined, vec![claim(0, &[24, 25])]).is_err());
    let mut dropped = place.clone();
    dropped.buildings[0].planned_move = Some(turf_plan(&rules, &place, 1, Vec::new()));
    let mut holders = crate::ore_claims::OreHolders::default();
    settle(&rules, &mut dropped, &joined, 6, &mut holders);
    assert!(dropped.buildings[0].planned_move.is_none());
    assert_eq!(dropped.buildings[0].level_records[0].method, 0);
    let mut place = load(&apart(2), Vec::new()).unwrap().places.remove(0);
    settle(&rules, &mut place, &apart(2), 6, &mut holders);
    let level = &place.buildings[0].level_records[0];
    assert_eq!(level.method, turf);
    assert_eq!((level.boat, level.ore_factor_pm), (None, 1000));
}

#[test]
fn the_boats_of_lost_levels_go_to_the_owners_kind_of_pop() {
    let (rules, mut place) = farm(5);
    let camp = crate::swap_tests::add_building(&rules, &mut place, "lumber_camp", 2);
    place.buildings[camp].owner_type = Some("peasant".into());
    let boat = rules
        .vehicles
        .iter()
        .position(|kind| kind.water.as_deref() == Some("barge"))
        .map(|kind| u32::try_from(kind).unwrap());
    let felling = method_at(&rules, "lumber_camp", "woodcutting");
    place.buildings[camp].method_levels = vec![0; felling + 1];
    place.buildings[camp].method_levels[felling] = 2;
    let size = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "lumber_camp")
        .unwrap()
        .methods[felling]
        .size_units;
    place.buildings[camp].units = 2 * size;
    let def = definition(&rules, &place.buildings[camp]).unwrap().clone();
    test_offers(&def, &mut place.buildings[camp]);
    crate::tests::sync_levels(&rules, &mut place.buildings[camp]);
    assert_eq!(place.buildings[camp].level_records.len(), 2);
    for (record, cell) in place.buildings[camp].level_records.iter_mut().zip([10, 20]) {
        record.ore_claim = Some(claim(0, &[cell, cell + 1, cell + 2, cell + 3]));
        record.ore_factor_pm = 686;
        record.boat = boat;
        // Each owes a wear many times over (CK-741).
        record.boat_wear.days = crate::boat_wear::tests::part(9_000 + u128::from(cell), 1);
    }
    let mut counters = crate::trade_data::TradeCounters {
        vehicles: 7,
        ..Default::default()
    };
    let before = place.trade.vehicles.len();
    // The first is given up as a downsize does, by its number, and the last falls with the building.
    let mut lose = |place: &mut PlaceState, order: Option<&[u32]>| {
        place.buildings[camp].condition.value = 0;
        let prices = place.prices_milli.clone();
        let mut ledger = crate::PlaceProductionLedger::new(
            &place.id,
            rules.goods.len(),
            rules.herd_species.len(),
        );
        settle_lost_units(
            &rules,
            place,
            camp,
            date(4),
            &prices,
            &crate::FarmlandQuality::uniform(rules.fertility_reference_pm),
            &mut ledger,
            42,
            &mut crate::contracts::ContractBook::default(),
            order,
        )
        .unwrap();
        assert!(ledger.boat_wear.iter().all(|&units| units == 0));
        crate::trade::lifecycle::give_freed_boats(
            &rules,
            std::slice::from_mut(place),
            &mut counters,
        )
        .unwrap();
    };
    // What it holds pays nothing when a level is lost.
    let wood = crate::tests::good_at(&rules, "hardwood");
    place.buildings[camp].stock[wood] = 7;
    lose(&mut place, Some(&[0]));
    let left = &place.buildings[camp].level_records;
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].number, left[0].boat), (0, boat));
    assert_eq!(
        left[0].boat_wear.days,
        crate::boat_wear::tests::part(9_020, 1)
    );
    assert!(place.buildings[camp].stock[wood] >= 7);
    let given = place.trade.vehicles[before..].to_vec();
    assert_eq!(given.len(), 1);
    assert!(given[0].free);
    assert_eq!(Some(given[0].kind), boat);
    assert_eq!(place.pops[given[0].pop as usize].kind, "peasant");
    lose(&mut place, None);
    assert!(place.buildings[camp].level_records.is_empty());
    let numbers: Vec<_> = place.trade.vehicles[before..]
        .iter()
        .map(|vehicle| vehicle.number)
        .collect();
    assert_eq!(numbers, [8, 9]);
    let mut holders = crate::ore_claims::OreHolders::default();
    assert!(holders.refresh_place(0, &place) && holders.cells.is_empty());
}

#[test]
fn a_level_that_becomes_a_field_gives_its_boat_up() {
    let (rules, mut place) = farm(5);
    let turf = method_at(&rules, "farm", "turf_cutting");
    let ground = land("P", 0, 2);
    let mut holders = crate::ore_claims::OreHolders::default();
    place.buildings[0].planned_move = Some(turf_plan(&rules, &place, 1, Vec::new()));
    settle(&rules, &mut place, &ground, 6, &mut holders);
    let level = &mut place.buildings[0].level_records[0];
    assert_eq!(level.method as usize, turf);
    level.boat = Some(0);
    let mut back = turf_plan(&rules, &place, 1, Vec::new());
    back.target = 0;
    back.grounds = vec![Some("pasture".into())];
    place.buildings[0].planned_move = Some(back);
    settle(&rules, &mut place, &ground, 7, &mut holders);
    let level = &place.buildings[0].level_records[0];
    assert_eq!((level.method, level.boat), (0, None));
    let before = place.trade.vehicles.len();
    let mut counters = crate::trade_data::TradeCounters::default();
    crate::trade::lifecycle::give_freed_boats(
        &rules,
        std::slice::from_mut(&mut place),
        &mut counters,
    )
    .unwrap();
    assert_eq!(place.trade.vehicles.len(), before + 1);
    assert_eq!(place.trade.vehicles[before].kind, 0);
}
