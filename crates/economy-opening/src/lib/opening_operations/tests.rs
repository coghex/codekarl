use super::*;
use crate::{
    LandCounts, OPENING_STOCKS_RULE_VERSION, OpeningContract, StartDefaults, StartFuelClimate,
    StartOverride, build_structural_state,
    fixtures::{good, place, shipped, world},
    starting_state_at_seed_with_fuel_climate, starting_state_for_opening,
};
use crate::{fuel_daily_need_at, initial_cold_coverage};

fn fixture() -> (
    Rules,
    ScenarioEconomy,
    Vec<StartLocation>,
    Date,
    BTreeMap<String, StartFuelClimate>,
) {
    let mut rules = shipped();
    let oats = good(&rules, "oats");
    rules.goods[oats].volume_ml = 1;
    rules.goods[oats].pop_limit_milli = 100_000;
    let straw = good(&rules, "straw");
    rules.goods[straw].spoil_ppm = 0;
    let template = StartDefaults {
        peasants: 20,
        clergy: 0,
        labourers: 0,
        farm_levels: 1,
        monastery_levels: 0,
        storehouse_levels: 1,
        wright_levels: 0,
    };
    let empty = template.clone();
    let place_data = StartOverride {
        culture: Some("ulaid".into()),
        religion: Some("christianity".into()),
        clergy_religion: Some("christianity".into()),
        ..StartOverride::default()
    };
    let data = ScenarioEconomy {
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        building_forms: BTreeMap::new(),
        defaults: BTreeMap::from([(
            "ringfort".into(),
            BTreeMap::from([("1".into(), template), ("2".into(), empty)]),
        )]),
        places: BTreeMap::from([("a".into(), place_data.clone()), ("b".into(), place_data)]),
        nobles: BTreeMap::new(),
        opening_contracts: Vec::new(),
    };
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 300)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 300_000)]),
        fertile_cells: 300,
        ..LandCounts::default()
    };
    let locations = ["a", "b"]
        .into_iter()
        .enumerate()
        .map(|(i, id)| StartLocation {
            id: id.into(),
            kind: "ringfort".into(),
            size: u8::try_from(i + 1).unwrap(),
            latitude_e4: 530_000,
            land: land.clone(),
        })
        .collect();
    let start = Date {
        year: 1,
        month: 1,
        day: 1,
        hour: 0,
    };
    let climate = BTreeMap::from([(
        "a".into(),
        StartFuelClimate {
            months: [3100; 12],
            month_days: [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
            month_now: 0,
            days_now: 0,
            year_days: 365,
        },
    )]);
    (rules, data, locations, start, climate)
}

#[test]
fn structural_path_omits_stock_and_all_finalizers() {
    let (rules, data, starts, start, climate) = fixture();
    let (state, report) =
        build_structural_state(&rules, &data, &starts, start, 4, &climate).unwrap();
    let (legacy, legacy_report) =
        starting_state_at_seed_with_fuel_climate(&rules, &data, &starts, start, 4, &climate)
            .unwrap();
    assert_eq!(report, legacy_report);
    assert_eq!(state.next_pop_serial, legacy.next_pop_serial);
    assert_eq!(state.contracts.credit, legacy.contracts.credit);
    assert!(state.contracts.records.is_empty());
    assert!(state.culture_samples.is_empty());
    for (local, live) in state.places.iter().zip(&legacy.places) {
        assert!(local.market.0.is_empty());
        assert_eq!(
            local.security,
            security::PlaceRecord::for_month(start.year, start.month)
        );
        assert_eq!(local.dh_months, live.dh_months);
        assert_eq!(local.dh_month_days, live.dh_month_days);
        assert_eq!(local.dh_month_now, live.dh_month_now);
        assert_eq!(local.dh_days_now, live.dh_days_now);
        for (pop, live_pop) in local.pops.iter().zip(&live.pops) {
            assert!(pop.stock.iter().all(|&q| q == 0));
            assert_eq!(
                pop.consumption.stock_spoilage,
                crate::spoilage::Ages::default()
            );
            assert!(pop.consumption.status.is_none());
            assert!(pop.consumption.security.is_none());
            assert_eq!(pop.id, live_pop.id);
            // Before the replayed year the forecast stands by days; the year then says on which of them it falls (CK-786).
            assert_eq!(
                pop.consumption.food_history.expected_kcal(),
                live_pop.consumption.food_history.expected_kcal()
            );
            assert_eq!(pop.employment, live_pop.employment);
            assert_eq!(pop.cells, live_pop.cells);
        }
        for (building, live_building) in local.buildings.iter().zip(&live.buildings) {
            assert!(building.stock.iter().all(|&q| q == 0));
            assert_eq!(
                building.recipe_state.stock_spoilage,
                crate::spoilage::Ages::default()
            );
            assert!(building.wage_offers.is_empty());
            assert_eq!(building.herds, live_building.herds);
            assert_eq!(building.level_records, live_building.level_records);
            assert_eq!(
                building.recipe_state.fleece,
                live_building.recipe_state.fleece
            );
            if let Some(accounts) = &building.storehouse_accounts {
                assert!(
                    accounts
                        .communal
                        .iter()
                        .chain(accounts.pops.iter().flatten())
                        .all(|&q| q == 0)
                );
            }
        }
    }
}

#[test]
fn deferred_month_only_start_finishes_after_replay_and_matches_completed_start() {
    let (rules, data, starts, start, climate) = fixture();
    let (structural, _) =
        build_structural_state(&rules, &data, &starts, start, 4, &climate).unwrap();
    let straw = good(&rules, "straw");
    let mut markets = vec![good_market::Market::default(); 2];
    good_market::advance_markets(&rules, &structural, &mut markets, 0).unwrap();
    let straw_key = u32::try_from(straw).unwrap();
    assert!(
        !markets[0]
            .0
            .get(&straw_key)
            .is_some_and(|entry| entry.present_today)
    );
    let (mut state, report, handoff) =
        starting_state_for_opening(&rules, &data, &starts, start, 4, &climate).unwrap();
    assert_eq!(handoff.rule_version, OPENING_STOCKS_RULE_VERSION);
    handoff.validate_for_state(&rules, &state).unwrap();
    let (again, again_report, again_handoff) =
        starting_state_for_opening(&rules, &data, &starts, start, 4, &climate).unwrap();
    assert_eq!(
        (state.clone(), report, handoff.clone()),
        (again, again_report, again_handoff)
    );
    let local = &state.places[0];
    assert!(
        local
            .market
            .0
            .get(&straw_key)
            .is_some_and(|entry| entry.present_today)
    );
    assert!(
        local.pops.iter().any(|pop| pop.stock[straw] > 0)
            || local
                .buildings
                .iter()
                .any(|building| building.stock[straw] > 0)
    );
    let (legacy, _) =
        starting_state_at_seed_with_fuel_climate(&rules, &data, &starts, start, 4, &climate)
            .unwrap();
    assert_finished_like_legacy(&state, &legacy);
    let mut replay_only = structural.clone();
    let inputs = starts
        .iter()
        .map(|location| StageAInput {
            place_id: &location.id,
            land: &location.land,
            latitude_e4: 530_000,
        })
        .collect::<Vec<_>>();
    replay_world(&rules, &mut replay_only, start, &inputs).unwrap();
    assert_eq!(
        state.places[1].pops[0].stock,
        replay_only.places[1].pops[0].stock
    );

    for (place, before) in state.places.iter().zip(&structural.places) {
        for (pop, original) in place.pops.iter().zip(&before.pops) {
            assert_eq!(
                pop.consumption.comfort_milli,
                original.consumption.comfort_milli
            );
            assert_eq!(pop.cold_state.cover_pm, original.cold_state.cover_pm);
        }
    }
    finalize_opening_cold(&rules, &mut state, None).unwrap();
    assert_eq!(state, legacy);
}

fn assert_finished_like_legacy(state: &EconomyState, legacy: &EconomyState) {
    assert_eq!(
        state.culture_samples.keys().collect::<Vec<_>>(),
        legacy.culture_samples.keys().collect::<Vec<_>>()
    );
    assert!(!state.culture_samples.is_empty());
    for (place, live) in state.places.iter().zip(&legacy.places) {
        assert_eq!(
            place.security.snapshot_people.is_some(),
            live.security.snapshot_people.is_some()
        );
        assert!(place.security.snapshot_people.is_some());
        for (pop, live_pop) in place.pops.iter().zip(&live.pops) {
            assert_eq!(
                pop.consumption.status.is_some(),
                live_pop.consumption.status.is_some()
            );
            assert_eq!(
                pop.consumption.security.is_some(),
                live_pop.consumption.security.is_some()
            );
        }
        for (building, live_building) in place.buildings.iter().zip(&live.buildings) {
            assert_eq!(
                building.wage_offers.is_empty(),
                live_building.wage_offers.is_empty()
            );
        }
        assert!(
            place
                .buildings
                .iter()
                .any(|building| !building.wage_offers.is_empty())
        );
    }
}

#[test]
fn complete_stage_a_refuses_dirty_or_mismatched_inputs_and_late_contract_error() {
    let (rules, mut data, starts, start, climate) = fixture();
    let (mut state, _) =
        build_structural_state(&rules, &data, &starts, start, 4, &climate).unwrap();
    let before = state.clone();
    let mut reversed = starts.clone();
    reversed.reverse();
    assert!(
        complete_stage_a(
            &rules,
            &data,
            &reversed,
            start,
            &OpeningPeople::unnamed(4),
            &mut state
        )
        .is_err()
    );
    assert_eq!(state, before);
    assert!(
        complete_stage_a(
            &rules,
            &data,
            &starts[..1],
            start,
            &OpeningPeople::unnamed(4),
            &mut state
        )
        .is_err()
    );
    assert_eq!(state, before);
    state.places[1].pops[0].stock[good(&rules, "oats")] = 1;
    let dirty = state.clone();
    assert!(
        complete_stage_a(
            &rules,
            &data,
            &starts,
            start,
            &OpeningPeople::unnamed(4),
            &mut state
        )
        .is_err()
    );
    assert_eq!(state, dirty);
    state = before.clone();
    data.opening_contracts.push(OpeningContract {
        place: "absent".into(),
        kind: "loan".into(),
        lord: "noble".into(),
        client: "peasant".into(),
        made: "0001-01-01".into(),
        good: Some("oats".into()),
        amount: Some(1),
    });
    let (still_structural, _) =
        build_structural_state(&rules, &data, &starts, start, 4, &climate).unwrap();
    assert_eq!(still_structural, before);
    let error = complete_stage_a(
        &rules,
        &data,
        &starts,
        start,
        &OpeningPeople::unnamed(4),
        &mut state,
    )
    .unwrap_err();
    assert!(
        error.problem.contains("opening place") && error.problem.contains("missing"),
        "{error}"
    );
    assert_eq!(state, before);
    // The peasants kept for workshops are still there after a failure, and gone after the start is done (CK-821).
    data.opening_contracts.clear();
    let kept = vec![vec![crate::HeldPeasant {
        building: 0,
        job: "smiths".into(),
        giver_slot: 0,
        sex: crate::population::Sex::Man,
    }]];
    state.opening_peasant_reservations.0.clone_from(&kept);
    let people = OpeningPeople::unnamed(4);
    let short = complete_stage_a(&rules, &data, &starts[..1], start, &people, &mut state);
    assert!(short.is_err());
    assert_eq!(state.opening_peasant_reservations.0, kept);
    complete_stage_a(&rules, &data, &starts, start, &people, &mut state).unwrap();
    assert!(state.opening_peasant_reservations.0.is_empty());
}

#[test]
fn cold_normal_map_coverage_comfort_and_late_error() {
    let mut rules = shipped();
    let mut local = place(&rules, 1);
    local.id = "one".into();
    let pop = &mut local.pops[0];
    pop.workers = 1;
    pop.dependents = 0;
    pop.stock[good(&rules, "hardwood")] = 10000;
    local.dh_months[0] = 3100;
    local.dh_month_now = 100;
    local.dh_days_now = 1;
    let kind = rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap();
    kind.fuel_need_milli_day = 1;
    kind.fuel_heat_micro_per_degree_day = 2_400_000;
    rules.comfort_heat_pm = 1000;
    let base = world(vec![local.clone()]);
    let mut explicit = base.clone();
    let hours = BTreeMap::from([("one".into(), 100)]);
    let cover = initial_cold_coverage(&rules, &local.pops[0], 100).unwrap();
    let held = fuel::fuel_holding(&rules, &local.pops[0].stock, 0).unwrap();
    let survival = fuel::fuel_year_target(&rules, &local, &local.pops[0]).unwrap();
    let comfort = fuel::comfort_target(&rules, &local, &local.pops[0]).unwrap();
    finalize_opening_cold(&rules, &mut explicit, Some(&hours)).unwrap();
    assert_eq!(explicit.places[0].pops[0].cold_state.cover_pm, cover);
    assert_eq!(
        u128::from(explicit.places[0].pops[0].consumption.comfort_milli),
        held.saturating_sub(survival).min(comfort)
    );
    let mut normal = base.clone();
    finalize_opening_cold(&rules, &mut normal, None).unwrap();
    assert_eq!(normal, explicit);
    finalize_opening_cold(&rules, &mut normal, None).unwrap();
    assert_eq!(normal, explicit);

    let mut zero = base.clone();
    finalize_opening_cold(&rules, &mut zero, Some(&BTreeMap::new())).unwrap();
    assert_ne!(zero.places[0].pops[0].cold_state.cover_pm, cover);
    let mut finished_month = base.clone();
    finished_month.places[0].dh_days_now = 31;
    finalize_opening_cold(&rules, &mut finished_month, None).unwrap();
    assert_eq!(
        finished_month.places[0].pops[0].cold_state.cover_pm,
        zero.places[0].pops[0].cold_state.cover_pm
    );
    let mut no_normals = base.clone();
    no_normals.places[0].dh_months.fill(0);
    finalize_opening_cold(&rules, &mut no_normals, None).unwrap();
    assert_eq!(
        no_normals.places[0].pops[0].cold_state.cover_pm,
        zero.places[0].pops[0].cold_state.cover_pm
    );

    let mut malformed = local;
    malformed.id = "two".into();
    malformed.pops[0].stock.pop();
    let mut two = base;
    two.places.push(malformed);
    let before = two.clone();
    assert!(finalize_opening_cold(&rules, &mut two, Some(&hours)).is_err());
    assert_eq!(two, before);
}

#[test]
fn completed_headless_start_uses_its_normal_day_instead_of_an_explicit_first_day() {
    let (mut rules, mut data, mut starts, start, mut climate) = fixture();
    starts.truncate(1);
    data.places.remove("b");
    let wood = good(&rules, "hardwood");
    rules.goods[wood].spoil_ppm = 0;
    // Ten loads at most for the twenty heads; the other month normals are warm.
    rules.goods[wood].pop_limit_milli = 500;
    rules.comfort_heat_pm = 0;
    let kind = rules
        .pop_types
        .iter_mut()
        .find(|kind| kind.id == "peasant")
        .unwrap();
    kind.fuel_need_milli_day = 0;
    kind.fuel_heat_micro_per_degree_day = 2_400_000;
    let mixed = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.id == "mixed_farming")
        .unwrap();
    mixed.byproducts = BTreeMap::from([("hardwood".into(), 20_000)]);
    mixed.made_by.remove("brushwood");
    mixed
        .made_by
        .insert("hardwood".into(), "peasant_labour".into());
    mixed.weight_byproducts.clear();
    let normal = climate.get_mut("a").unwrap();
    normal.months = [0; 12];
    normal.months[0] = 40 * 31;
    let (deferred, _, _) =
        starting_state_for_opening(&rules, &data, &starts, start, 4, &climate).unwrap();
    let pop = &deferred.places[0].pops[0];
    let held = fuel::fuel_holding(&rules, &pop.stock, pop.consumption.hearth_milli).unwrap();
    assert!(held > 0 && held < fuel_daily_need_at(&rules, pop, 100).unwrap());
    let at_40 = initial_cold_coverage(&rules, pop, 40).unwrap();
    let at_100 = initial_cold_coverage(&rules, pop, 100).unwrap();
    assert!(at_100 > 0 && at_100 < 1000);
    assert_ne!(at_40, at_100);
    let mut explicit = deferred;
    finalize_opening_cold(
        &rules,
        &mut explicit,
        Some(&BTreeMap::from([("a".into(), 100)])),
    )
    .unwrap();
    assert_eq!(explicit.places[0].pops[0].cold_state.cover_pm, at_100);
    let (completed, _) =
        starting_state_at_seed_with_fuel_climate(&rules, &data, &starts, start, 4, &climate)
            .unwrap();
    assert_eq!(completed.places[0].pops[0].cold_state.cover_pm, at_40);
    assert_ne!(completed, explicit);
}
