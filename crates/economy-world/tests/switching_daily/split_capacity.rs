//! A level that splits, merges and opens again.

use super::*;
use ck_economy_consumption::internal::testing::fill_local_hiring;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One fixture follows split, capped demand, merge and opening through settlement."
)]
fn a_five_unit_level_splits_into_five_resource_free_levels() {
    let (mut rules, mut place, land, prices) = five_unit_farm(1);
    // Demand is capped once for all created levels: 50 oats against 15 wanted loses to 20 fish against 20 wanted.
    let mut demand_rules = rules.clone();
    crate::tests::homes_keep_none(&mut demand_rules, &["oats", "white_fish"]);
    // The jobs supply oats and fish; household food demand uses barley.
    for profile in demand_rules.diet_profiles.values_mut() {
        *profile = BTreeMap::from([("barley".into(), 1000)]);
    }
    for good in &mut demand_rules.goods {
        // Fish is counted by the year, as oats are.
        good.spoil_ppm = 0;
        good.hunger_centi = 0;
        good.niceties_centi = 0;
        good.luxuries_centi = 0;
    }
    for kind in &mut demand_rules.pop_types {
        kind.fuel_need_milli_day = 0;
    }
    let def = demand_rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods[0].jobs[0].places = 5;
    def.methods[0].annual_output.insert("oats".into(), 0);
    def.methods[1].annual_output.insert("oats".into(), 10);
    let mut third = def.methods[1].clone();
    third.id = "fish_processor".into();
    third.size_units = 5;
    third.jobs[0].places = 5;
    third.annual_output = BTreeMap::from([("white_fish".into(), 20)]);
    third.made_by = BTreeMap::from([("white_fish".into(), "maker".into())]);
    def.methods.push(third);
    let mut demand_place = place.clone();
    demand_place.buildings.truncate(1);
    for pop in &mut demand_place.pops {
        pop.employment.truncate(1);
    }
    demand_place.pops[0].workers = 5;
    demand_place.pops[0].employment[0].workers = 5;
    demand_place.pops[0].employment[0]
        .jobs
        .insert("maker".into(), 5);
    let farm = &mut demand_place.buildings[0];
    farm.employment[0] = demand_place.pops[0].employment[0].clone();
    farm.method_levels = vec![1, 0, 0];
    farm.production_carries
        .push(vec![0; demand_rules.goods.len()]);
    farm.method_suitability
        .push(vec![0; demand_rules.goods.len()]);
    farm.level_records[0].unpaid_work.clear();
    let one_prices = vec![1; demand_rules.goods.len()];
    let demand = test_look_in_year(
        &demand_rules,
        &demand_place,
        &land,
        0,
        5,
        Some(768),
        &one_prices,
        &BTreeMap::from([("oats".into(), 15), ("white_fish".into(), 20)]),
    )
    .unwrap();
    let b = demand.moves.iter().rfind(|item| item.method == 1).unwrap();
    let c = demand.moves.iter().rfind(|item| item.method == 2).unwrap();
    assert_eq!(b.switching, Fraction::integer(15));
    assert_eq!(c.switching, Fraction::integer(20));
    assert_eq!(demand.moves[demand.answer.unwrap()].method, 2);
    demand_place.buildings[0].units = 6;
    let tied = test_look_in_year(
        &demand_rules,
        &demand_place,
        &land,
        0,
        5,
        Some(768),
        &one_prices,
        &BTreeMap::from([("oats".into(), 5), ("white_fish".into(), 5)]),
    )
    .unwrap();
    let best = &tied.moves[tied.answer.unwrap()];
    assert_eq!(best.method, 1);
    assert!(
        best.plan.as_ref().unwrap().sources.is_empty(),
        "an opening wins the equal-surplus tie"
    );

    let mut leftover_rules = rules.clone();
    leftover_rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap()
        .methods[1]
        .size_units = 2;
    let mut leftover_place = place.clone();
    let leftover = test_look_in_year(
        &leftover_rules,
        &leftover_place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 1_000_000)]),
    )
    .unwrap();
    let chosen = &leftover.moves[leftover.answer.unwrap()];
    // The second level adds nothing the one worker can staff, so the smaller count wins the tie (CK-541 §1.1).
    assert_eq!(chosen.plan.as_ref().unwrap().grounds.len(), 1);
    let mut ledger = crate::PlaceProductionLedger::new(
        &leftover_place.id,
        leftover_rules.goods.len(),
        leftover_rules.herd_species.len(),
    );
    test_make_move(
        &leftover_rules,
        &mut leftover_place,
        0,
        chosen,
        768,
        5,
        1000,
        &mut ledger,
    )
    .unwrap();
    assert_eq!(
        free_capacity(
            definition(&leftover_rules, &leftover_place.buildings[0]).unwrap(),
            &leftover_place.buildings[0]
        )
        .unwrap(),
        3
    );

    let looked = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        5,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 1_000_000)]),
    )
    .unwrap();
    // One worker staffs any number of the small levels, so every count scores the same and the smallest wins (CK-541 §1.1).
    let best = &looked.moves[looked.answer.unwrap()];
    assert_eq!(best.plan.as_ref().unwrap().grounds.len(), 1);
    let chosen = looked
        .moves
        .iter()
        .rfind(|entry| entry.method == 1)
        .unwrap();
    let plan = chosen.plan.as_ref().unwrap();
    assert_eq!(plan.sources, vec![0]);
    assert_eq!(plan.grounds, vec![None; 5]);
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut place, 0, chosen, 768, 5, 1000, &mut ledger).unwrap();
    let building = &place.buildings[0];
    assert_eq!(building.units, 5);
    assert_eq!(building.method_levels, vec![0, 5]);
    assert_eq!(
        building
            .level_records
            .iter()
            .map(|record| record.number)
            .collect::<Vec<_>>(),
        vec![0, 1, 2, 3, 4]
    );
    assert!(
        building
            .level_records
            .iter()
            .all(|record| record.ground.is_none()
                && record.last_switch == Some((768, 5))
                && record.paydays == 13)
    );
    assert_eq!(building.employment[0].workers, 1);

    // The five small levels can merge into one field level in the following month.
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    def.methods[0].annual_output.insert("oats".into(), 50_000);
    def.methods[1].annual_output.insert("oats".into(), 1);
    rules.invalidate_derived_caches();
    let mut weighted = place.clone();
    weighted.buildings[0].units = 7;
    let ranked = test_look_in_year(
        &rules,
        &weighted,
        &land,
        0,
        6,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 1_000_000)]),
    )
    .unwrap();
    let chosen = &ranked.moves[ranked.answer.unwrap()];
    assert_eq!(chosen.plan.as_ref().unwrap().sources, vec![0, 1, 2]);
    let mut ledger = crate::PlaceProductionLedger::new(
        &weighted.id,
        rules.goods.len(),
        rules.herd_species.len(),
    );
    test_make_move(&rules, &mut weighted, 0, chosen, 768, 6, 1000, &mut ledger).unwrap();
    assert_eq!(weighted.buildings[0].method_levels, vec![1, 2]);
    assert_eq!(weighted.buildings[0].employment[0].workers, 1);

    let looked = test_look_in_year(
        &rules,
        &place,
        &land,
        0,
        6,
        Some(768),
        &prices,
        &BTreeMap::from([("oats".into(), 1_000_000)]),
    )
    .unwrap();
    let chosen = &looked.moves[looked.answer.unwrap()];
    assert_eq!(chosen.method, 0);
    assert_eq!(chosen.plan.as_ref().unwrap().sources, vec![0, 1, 2, 3, 4]);
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    test_make_move(&rules, &mut place, 0, chosen, 768, 6, 1000, &mut ledger).unwrap();
    assert_eq!(place.buildings[0].method_levels, vec![1, 0]);
    assert_eq!(place.buildings[0].units, 5);
    assert_eq!(
        place.buildings[0].level_records[0].ground.as_deref(),
        Some("pasture")
    );

    // An empty, one-method building applies a saved opening without land or sea.
    let def = rules
        .buildings
        .iter_mut()
        .find(|item| item.id == "farm")
        .unwrap();
    let mut processor = def.methods[1].clone();
    processor.size_units = 2;
    processor.jobs[0].places = 2;
    processor.annual_output.insert("oats".into(), 12_000);
    def.methods = vec![processor];
    rules.invalidate_derived_caches();
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment = vec![crate::Employment::default()];
        pop.stock.fill(0);
    }
    place.pops[0].workers = 2;
    let building = &mut place.buildings[0];
    building.levels = 0;
    building.units = 2;
    building.method_levels = vec![0];
    building.level_records.clear();
    building.planned_move = Some(crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: building.records_version,
        sources: Vec::new(),
        target: 0,
        grounds: vec![None],
        feeders: Vec::new(),
        downsize: None,
    });
    building.employment = vec![crate::Employment::default(); place.pops.len()];
    building.production_carries.truncate(1);
    building.method_suitability = vec![vec![0; rules.goods.len()]];
    let empty_land = LandCounts::default();
    let mut ledger =
        crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
    run_place_switches(
        &rules,
        &mut place,
        &empty_land,
        Date {
            year: 768,
            month: 6,
            day: 1,
            hour: 12,
        },
        &prices,
        &mut ledger,
        0,
    )
    .unwrap();
    assert_eq!(place.buildings[0].method_levels, vec![1]);
    assert_eq!(place.buildings[0].level_records[0].ground, None);
    assert_eq!(place.buildings[0].employment[0].workers, 0);
    fill_local_hiring(&rules, &mut place).unwrap();
    assert_eq!(place.buildings[0].employment[0].workers, 1);
    fill_local_hiring(&rules, &mut place).unwrap();
    assert_eq!(place.buildings[0].employment[0].workers, 2);
    rules.buildings.retain(|building| building.id != "other");
    rules.invalidate_derived_caches();
    let mut state = EconomyState {
        supper: crate::SupperState::default(),
        contracts: crate::contracts::ContractBook::default(),
        culture_goods: BTreeMap::new(),
        culture_samples: BTreeMap::new(),
        places: vec![place],
        trade: crate::TradeCounters::default(),
        waters: crate::Waters::default(),
        next_pop_serial: 1,
        provisional_opening: false,
        opening_peasant_reservations: crate::OpeningPeasantReservations::default(),
    };
    crate::tests::prepare_test_people(&mut state.places[0]);
    crate::rehydrate_market_prices(&rules, &mut state).unwrap();
    let daily = crate::run_daily_economy(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 9,
            day: 15,
            hour: 12,
        },
    )
    .unwrap();
    let oats = rules
        .goods
        .iter()
        .position(|good| good.id == "oats")
        .unwrap();
    assert!(daily.produced[oats] > 0);
    validate_level_records(&rules, &state).unwrap();
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = ck_sim::Reader::new(&bytes);
    let restored = EconomyState::decode(&mut reader).unwrap();
    assert_eq!(restored.to_bytes().unwrap(), bytes);
}
