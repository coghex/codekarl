//! Shared land, forest and sea capacity during switching.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness follows the material claim and owner through winter and reopening."
)]
fn winter_material_move_keeps_its_owner_and_claim_until_reopening() {
    let (mut rules, mut state, mut land) = march();
    let authored = level_rules();
    let mut clay = authored
        .buildings
        .iter()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods
        .iter()
        .find(|method| method.id == "clay_digging")
        .unwrap()
        .clone();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    // The game digs clay by the day (CK-680); the move of a whole level is kept for levels made by hand.
    clay.dug_by_the_day = None;
    def.methods[2] = clay;
    land.material_pm.insert("clay".into(), 2000);
    let place = &mut state.places[0];
    place.buildings[0].heir = None;
    place.buildings[0].abandoned = false;
    place.buildings[0].wage_offers.clear();
    let prices = vec![1; rules.goods.len()];
    let jobs = BTreeMap::from([("clay".to_owned(), 1_000_000)]);
    let look =
        look_in_year_with_test_offers(&rules, place, &land, 0, 12, Some(YEAR), &prices, &jobs)
            .unwrap();
    let chosen = &look.moves[look.answer.expect("the winter look chooses a move")];
    assert_eq!(chosen.method, 2);
    let fallback = MovePlan {
        ore_claims: Vec::new(),
        sources: vec![chosen.level],
        grounds: vec![chosen.ground.clone()],
        feeders: Vec::new(),
    };
    let selected = chosen.plan.as_ref().unwrap_or(&fallback);
    let building = &mut place.buildings[0];
    let sources = selected
        .sources
        .iter()
        .map(|number| {
            let record = building
                .level_records
                .iter()
                .find(|record| record.number == *number)
                .unwrap();
            crate::PlannedSource {
                number: record.number,
                method: record.method,
                ground: record.ground.clone(),
            }
        })
        .collect();
    building.planned_move = Some(crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: building.records_version,
        sources,
        target: 2,
        grounds: selected.grounds.clone(),
        feeders: Vec::new(),
        downsize: None,
    });
    let clay_good = good_at(&rules, "clay");
    let december = apply_plans(&rules, &mut state, &land, on(12, YEAR), 1);
    assert_eq!(december.produced[clay_good], 0);
    assert_eq!(methods(&state, 0), vec![2]);
    assert!(!state.places[0].buildings[0].level_records[0].paused);
    assert!(
        state.places[0].buildings[0]
            .employment
            .iter()
            .any(|entry| entry.workers > 0)
    );
    let january = apply_plans(&rules, &mut state, &land, on(1, YEAR + 1), 1);
    assert_eq!(january.produced[clay_good], 0);
    let place = &state.places[0];
    assert!(place.buildings[0].level_records[0].paused);
    assert!(!place.buildings[0].abandoned);
    assert!(!place.buildings[0].paused_owners.is_empty());
    let owners = place.buildings[0].paused_owners.clone();
    assert_eq!(Usage::new(&rules, place).unwrap().materials["clay"], 2000);
    let mut loaded = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(
        Usage::new(&rules, &loaded.places[0]).unwrap().materials["clay"],
        2000
    );
    assert_eq!(
        loaded.places[0].buildings[0].paused_owners,
        place.buildings[0].paused_owners
    );
    loaded.places[0].prices_milli[clay_good] = 1_000_000;
    apply_plans(&rules, &mut loaded, &land, on(5, YEAR + 1), 1);
    assert!(!loaded.places[0].buildings[0].level_records[0].paused);
    assert!(!loaded.places[0].buildings[0].abandoned);
    assert!(loaded.places[0].buildings[0].paused_owners.is_empty());
    let active = crate::resolve_owner_shares(&mut loaded.places[0], 0).unwrap();
    for (index, share) in active.iter().enumerate() {
        assert_eq!(
            *share,
            owners
                .get(&u32::try_from(index).unwrap())
                .copied()
                .unwrap_or(0)
        );
    }
}

/// Two farms in one place, the earlier first, each with one level at sea and fish nobody wants.
fn two_farms(rooms: u64) -> (Rules, EconomyState, LandCounts) {
    let (mut rules, mut state, mut land) = march();
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.methods[1].annual_output = BTreeMap::from([("white_fish".into(), 1)]);
    farm_with(&rules, &mut state, vec![level(0, 1, None, 13)]);
    let mut second = state.places[0].buildings[0].clone();
    second.employment[0].workers = 10;
    state.places[0].buildings.push(second);
    state.places[0].pops[0].workers = 200;
    // Rent room: each land level of a farm costs 2,000.
    land.fertility_pm = BTreeMap::from([("pasture".into(), rooms * 2000)]);
    land.land_cells.remove("forest");
    land.fertile_cells = 10;
    (rules, state, land)
}

#[test]
fn separately_planned_moves_use_the_shared_look_day_snapshot() {
    // Both decisions are staged before either is applied; neither can see the other's future output.
    let (mut rules, mut state, mut land) = march();
    crate::tests::stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    // This synthetic method grows, to exercise the slow-output forecast.
    def.methods[3].grows = true;
    def.methods[3].annual_output = BTreeMap::from([("peat".into(), 600)]);
    rules
        .pop_types
        .iter_mut()
        .find(|p| p.id == "peasant")
        .unwrap()
        .fuel_need_milli_day = 100;
    let mut second = state.places[0].buildings[0].clone();
    second.employment[0].workers = 2;
    second.employment[0].jobs.insert("peasant_labour".into(), 2);
    state.places[0].buildings.push(second);
    // Four people burn 146 of heat a year. A level that moves to turf at 1 March is paid 225 of peat in its first year (the
    // slow start), which gives 157 of heat: the first level's coming output is all the place wants.
    state.places[0].pops[0].workers = 4;
    state.places[0].buildings[0].employment[0].workers = 2;
    state.places[0].buildings[0].employment[0]
        .jobs
        .insert("peasant_labour".into(), 2);
    land.land_cells = BTreeMap::from([("pasture".into(), 10), ("bog".into(), 8)]);
    land.fertility_pm = BTreeMap::from([("pasture".into(), 10_000)]);
    let mut roomy = state.clone();
    step(&rules, &mut state, &land, on(3, YEAR));
    assert_eq!(
        (methods(&state, 0), methods(&state, 1)),
        (vec![3], vec![3]),
        "both earlier decisions remain valid when land is available"
    );
    // With the place wanting twice the heat both levels move: it is the want, not the room, that stopped the second.
    roomy.places[0].pops[0].workers = 8;
    step(&rules, &mut roomy, &land, on(3, YEAR));
    assert_eq!((methods(&roomy, 0), methods(&roomy, 1)), (vec![3], vec![3]));
}

#[test]
fn planned_moves_recheck_shared_land_in_building_order() {
    for (rooms, expected) in [
        (0, (vec![1], vec![1])),
        (1, (vec![0], vec![1])),
        (2, (vec![0], vec![0])),
    ] {
        let (rules, mut state, land) = two_farms(rooms);
        for building in &mut state.places[0].buildings {
            building.planned_move = Some(crate::PlannedMove {
                ore_claims: Vec::new(),
                records_version: building.records_version,
                sources: vec![crate::PlannedSource {
                    number: 0,
                    method: 1,
                    ground: None,
                }],
                target: 0,
                grounds: vec![Some("pasture".into())],
                feeders: Vec::new(),
                downsize: None,
            });
        }
        apply_plans(&rules, &mut state, &land, on(3, YEAR), 1);
        assert_eq!(
            (methods(&state, 0), methods(&state, 1)),
            expected,
            "rooms: {rooms}"
        );
        assert!(
            state.places[0]
                .buildings
                .iter()
                .all(|building| building.planned_move.is_none())
        );
    }
}

#[test]
fn two_wood_methods_of_different_names_share_the_forests_cells() {
    // A second building type that is the farm under another name, with its wood method under another name too: the two take
    // cells from the same forest, and the earlier building gets the last four.
    let (mut rules, mut state, mut land) = march();
    let mut other = rules
        .buildings
        .iter()
        .find(|b| b.id == "farm")
        .unwrap()
        .clone();
    other.id = "farm2".into();
    other.methods[2].id = "wood_focus2".into();
    rules
        .building_costs
        .insert("farm2".into(), rules.building_costs["farm"].clone());
    rules.buildings.push(other);
    rules
        .footprint_m2_per_unit
        .insert("farm2".into(), rules.footprint_m2_per_unit["farm"]);
    rules
        .housing_class
        .insert("farm2".into(), rules.housing_class["farm"].clone());
    rules
        .housing_milli_per_unit
        .insert("farm2".into(), rules.housing_milli_per_unit["farm"]);
    let mut second = state.places[0].buildings[0].clone();
    second.kind = "farm2".into();
    state.places[0].buildings.push(second);
    state.places[0].pops[0].workers = 200;
    land.land_cells.insert("forest".into(), 4);
    let mut roomy = state.clone();
    step(&rules, &mut state, &land, on(3, YEAR));
    assert_eq!(
        (methods(&state, 0), methods(&state, 1)),
        (vec![2], vec![0]),
        "four forest cells are one wood level, whatever its method is called"
    );
    // With eight cells both move.
    for building in &mut roomy.places[0].buildings {
        let record = &mut building.level_records[0];
        record.method = 0;
        record.ground = Some("pasture".into());
        record.last_switch = None;
        record.paydays = 13;
        building.method_levels = vec![1, 0, 0, 0];
        building.method_suitability = state.places[0].buildings[1].method_suitability.clone();
    }
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    for building in &mut roomy.places[0].buildings {
        (building.method_suitability, building.herd_grazing_sums) =
            derive_level_sums(&rules, def, &building.level_records).unwrap();
    }
    land.land_cells.insert("forest".into(), 8);
    step(&rules, &mut roomy, &land, on(3, YEAR));
    assert_eq!((methods(&roomy, 0), methods(&roomy, 1)), (vec![2], vec![2]));
}

/// The surplus the look finds for the level's move to wood on this state, as (negative, numerator, denominator).
fn wood_surplus(
    rules: &Rules,
    state: &EconomyState,
    land: &LandCounts,
    month: u8,
) -> (bool, u128, u128) {
    let looked = look_in_year_with_test_offers(
        rules,
        &state.places[0],
        land,
        0,
        month,
        Some(YEAR),
        &vec![1; rules.goods.len()],
        &BTreeMap::new(),
    )
    .unwrap();
    let item = looked.moves.iter().find(|m| m.method == 2).unwrap();
    (
        item.surplus.negative,
        item.surplus.magnitude.numerator.to_u128().unwrap(),
        item.surplus.magnitude.denominator.to_u128().unwrap(),
    )
}

#[test]
fn a_level_waits_for_the_harvest_is_paid_its_crop_and_then_moves() {
    // Wood is worth 500 from 1 August. The level has worked 13,200,000 144,000ths of oats (91 and two thirds) and not been
    // paid, and in September it is paid its whole crop.
    let (mut rules, mut state, land) = march();
    crate::tests::stock_fixture_upkeep(&rules, &mut state.places[0].buildings[0]);
    // A growing candidate keeps the slow-start cost in this harvest witness.
    let wood = &mut rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[2];
    wood.grows = true;
    wood.annual_output.insert("hardwood".into(), 500);
    let oats = good_at(&rules, "oats");
    // The month's production adds to the account, so what is seeded is what makes the account 13,200,000 afterwards.
    let mut probe = state.clone();
    apply_plans(&rules, &mut probe, &land, on(8, YEAR), 1);
    let worked = probe.places[0].buildings[0].level_records[0].unpaid_work["oats"]
        .to_u128()
        .unwrap();
    assert!(worked < 13_200_000);
    state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .insert("oats".into(), Big::new(13_200_000 - worked));
    step(&rules, &mut state, &land, on(8, YEAR));
    assert_eq!(methods(&state, 0), vec![0], "no move on 1 August");
    assert_eq!(
        state.places[0].buildings[0].level_records[0].unpaid_work["oats"],
        Big::new(13_200_000)
    );
    assert_eq!(
        wood_surplus(&rules, &state, &land, 8),
        (true, 719, 30),
        "the surplus and its margin include CK-499's forecast iron-tool cost"
    );
    // A single September day pays one day of the harvest, not a whole month.
    let mut paid = state.clone();
    let first = apply_plans(&rules, &mut paid, &land, on(9, YEAR), 1);
    let ledger = apply_plans(&rules, &mut state, &land, on(9, YEAR), 1);
    assert_eq!(
        ledger.produced[oats], first.produced[oats],
        "the crop is paid once"
    );
    assert!(ledger.produced[oats] > 0 && ledger.produced[oats] < 100);
    assert_eq!(
        methods(&state, 0),
        vec![0],
        "without an earlier plan it stays"
    );
    assert_eq!(held(&state, oats), held(&paid, oats));
    // Seed the last day's remaining one-thirtieth of the saved account.
    let record = &mut paid.places[0].buildings[0].level_records[0];
    record
        .unpaid_work
        .insert("oats".into(), Big::new(13_200_000 / 30));
    record.unpaid_month.clear();
    let last = apply_plans(
        &rules,
        &mut paid,
        &land,
        Date {
            day: 30,
            ..on(9, YEAR)
        },
        1,
    );
    assert!(last.produced[oats] > 0);
    assert_eq!(
        rules
            .buildings
            .iter()
            .find(|b| b.id == "farm")
            .unwrap()
            .methods[0]
            .annual_output["oats"],
        100
    );
    assert_eq!(
        paid.places[0].buildings[0].level_records[0].unpaid_work["oats"],
        Big::default()
    );
    assert!(
        !wood_surplus(&rules, &paid, &land, 9).0,
        "the look can move once the harvest is paid"
    );
}

#[test]
fn a_field_on_forest_releases_its_share_but_wood_then_uses_the_joint_budget() {
    // The only ground is four forest cells. A field and a wood level each use the whole joint budget, so releasing the field
    // admits wood, but the later building cannot add another field after wood claims all four cells.
    let (mut rules, mut state, mut land) = march();
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[1]
        .annual_output = BTreeMap::from([("white_fish".into(), 1)]);
    farm_with(&rules, &mut state, vec![level(0, 0, Some("forest"), 13)]);
    let mut second = state.places[0].buildings[0].clone();
    second.employment[0].workers = 10;
    {
        let record = &mut second.level_records[0];
        record.method = 1;
        record.ground = None;
        record.unpaid_work = BTreeMap::new();
        second.method_levels = vec![0, 1, 0, 0];
    }
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    (second.method_suitability, second.herd_grazing_sums) =
        derive_level_sums(&rules, def, &second.level_records).unwrap();
    state.places[0].buildings.push(second);
    state.places[0].pops[0].workers = 200;
    land.land_cells = BTreeMap::from([("forest".into(), 4)]);
    land.fertility_pm = BTreeMap::from([("forest".into(), 2000)]);
    land.fertile_cells = 4;
    // Before the move the field holds the room: the second building cannot try the field.
    let blocked = look_in_year_with_test_offers(
        &rules,
        &state.places[0],
        &land,
        1,
        3,
        Some(YEAR),
        &vec![1; rules.goods.len()],
        &BTreeMap::new(),
    )
    .unwrap();
    assert!(blocked.moves.iter().all(|m| m.method != 0));
    step(&rules, &mut state, &land, on(3, YEAR));
    let first = &state.places[0].buildings[0];
    assert_eq!(first.level_records[0].method, 2);
    assert_eq!(first.level_records[0].ground.as_deref(), Some("forest"));
    assert_eq!(first.method_levels, vec![0, 0, 1, 0]);
    // The later building stays at sea: wood now owns the terrain's full share.
    let later = &state.places[0].buildings[1];
    assert_eq!(later.level_records[0].method, 1);
    assert_eq!(later.level_records[0].ground, None);
    assert_eq!(later.method_levels, vec![0, 1, 0, 0]);
}

#[test]
fn the_sea_is_not_used_up_by_a_move_to_it_and_needs_one_sea_cell() {
    let (mut rules, mut state, mut land) = march();
    let fish = good_at(&rules, "white_fish");
    rules.goods[fish].hunger_centi = 36_500;
    rules.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([("white_fish".into(), 1000)]),
    );
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.methods[1].annual_output = BTreeMap::from([("white_fish".into(), 100)]);
    farm_with(&rules, &mut state, vec![level(0, 0, Some("pasture"), 13)]);
    let mut second = state.places[0].buildings[0].clone();
    second.employment[0].workers = 10;
    state.places[0].buildings.push(second);
    state.places[0].pops[0].workers = 200;
    land.land_cells.remove("forest");
    // With no sea cell in the catchment neither level is tried at sea and neither moves.
    step(&rules, &mut state.clone(), &land, on(3, YEAR));
    let mut dry = state.clone();
    step(&rules, &mut dry, &land, on(3, YEAR));
    assert_eq!((methods(&dry, 0), methods(&dry, 1)), (vec![0], vec![0]));
    // With one sea cell the earlier building's level moves, and the later building's look still finds the sea open.
    land.sea = 1;
    step(&rules, &mut state, &land, on(3, YEAR));
    assert_eq!((methods(&state, 0), methods(&state, 1)), (vec![1], vec![1]));
    for building in &state.places[0].buildings {
        assert_eq!(building.level_records[0].ground, None);
    }
    assert_eq!(land.sea, 1);
}

#[test]
fn a_bog_level_that_moves_to_turf_leaves_the_crop_suitability_to_the_pasture_level() {
    // A farm with one level on pasture and one field on bog ground, where the place wants fuel and peat is cut: the bog
    // level moves to turf, the pasture level (which has worked for more) does not, and the farm's sums follow the records.
    // Neither crop nor turf provides herd room, so the cattle have roomless mortality but no automatic cull.
    let (mut rules, mut state, mut land) = march();
    for species in &mut rules.herd_species {
        species.births_pm_year = 0;
        species.deaths_pm_year = 0;
    }
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.herds
        .insert("cattle".into(), crate::HerdCapacity { maximum: 12 });
    def.methods[3].annual_output = BTreeMap::from([("peat".into(), 600)]);
    let peat = good_at(&rules, "peat");
    rules
        .seasons
        .insert("peat".into(), vec![0, 0, 0, 0, 0, 0, 0, 500, 500, 0, 0, 0]);
    farm_with(
        &rules,
        &mut state,
        vec![
            level(0, 0, Some("pasture"), 13),
            level(1, 0, Some("bog"), 13),
        ],
    );
    state.places[0].buildings[0].herds[cattle] = 18;
    state.places[0].buildings[0].level_records[0]
        .unpaid_work
        .insert("oats".into(), Big::new(500 * 144_000));
    land.land_cells = BTreeMap::from([("pasture".into(), 10), ("bog".into(), 8)]);
    land.fertility_pm = BTreeMap::from([("pasture".into(), 10_000), ("bog".into(), 8_000)]);
    land.fertile_cells = 18;
    let oats = good_at(&rules, "oats");
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let pasture = u64::from(method_suitability_pm(
        &rules,
        def,
        &def.methods[0],
        "oats",
        Some("pasture"),
    ));
    let both = state.places[0].buildings[0].method_suitability[0][oats];
    assert!(
        both > pasture,
        "the bog level adds to the crop's suitability"
    );
    let ledger = step(&rules, &mut state, &land, on(3, YEAR));
    let farm = &state.places[0].buildings[0];
    assert_eq!(
        farm.level_records
            .iter()
            .map(|r| (r.method, r.ground.as_deref(), r.last_switch))
            .collect::<Vec<_>>(),
        vec![
            (0, Some("pasture"), None),
            (3, Some("bog"), Some((YEAR, 3)))
        ]
    );
    assert_eq!(farm.herds[cattle], 16);
    assert_eq!(ledger.herd_slaughter[cattle], 0);
    assert_eq!(
        ledger.supper_consumption.as_ref().unwrap().herd_slaughter[cattle],
        1
    );
    assert_eq!(ledger.herd_arrivals[cattle], 0);
    assert_eq!(farm.method_levels, vec![1, 0, 0, 1]);
    // The crop's suitability is the pasture level's alone, and neither record contributes grazing.
    assert_eq!(farm.method_suitability[0][oats], pasture);
    assert_eq!(
        farm.method_suitability[3][peat],
        u64::from(method_suitability_pm(
            &rules,
            def,
            &def.methods[3],
            "peat",
            Some("bog")
        ))
    );
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    assert_eq!(farm.herd_grazing_sums[cattle], 0);
    assert_eq!(
        farm.herd_grazing_sums,
        derive_level_sums(&rules, def, &farm.level_records)
            .unwrap()
            .1
    );
}
