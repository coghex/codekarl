//! End-of-Stage-A checkpoint, authored replacements and world transaction.

use super::super::stage_a::{carry_goods, export_surplus, persist_balances, validate_holdings};
use super::*;
use crate::{fixtures::world, opening_replay::recipes::household_need};

fn small(rules: &Rules, people: u64) -> PlaceState {
    let mut local = place(rules, 1);
    let pop = &mut local.pops[0];
    pop.workers = people;
    pop.dependents = 0;
    pop.cells = crate::population::Population::default();
    pop.clothing_state.balance_tenths = 0;
    local
}

fn pop_rules() -> (Rules, usize, usize, usize) {
    let mut rules = shipped();
    let (a, b, c) = (
        good(&rules, "oats"),
        good(&rules, "barley"),
        good(&rules, "sea_salt"),
    );
    for g in [a, b, c] {
        rules.goods[g].pop_limit_milli = 100_000;
        rules.goods[g].volume_ml = 1;
        rules.goods[g].stacked_outside = false;
    }
    (rules, a, b, c)
}

#[test]
fn checkpoint_refuses_orphan_ages_and_mismatched_storehouse_physical_stock() {
    let rules = shipped();
    let mut local = small(&rules, 1);
    let g = good(&rules, "oats");
    local.pops[0]
        .consumption
        .stock_spoilage
        .set(u32::try_from(g).unwrap(), 1);
    assert!(validate_holdings(&rules, &local).is_err());
    local.pops[0]
        .consumption
        .stock_spoilage
        .set(u32::try_from(g).unwrap(), 0);
    let house = storehouse(&rules, &mut local);
    local.buildings[house].stock[g] = 1;
    assert!(validate_holdings(&rules, &local).is_err());
}

#[test]
fn persisted_balances_are_exact_and_offset_the_last_date_reserve() {
    let mut rules = shipped();
    let wood = good(&rules, "hardwood");
    let wear = rules
        .goods
        .iter()
        .find(|g| g.clothing_person_days > 0)
        .unwrap()
        .clothing_person_days;
    let mut local = small(&rules, 1);
    let t = rules
        .pop_types
        .iter_mut()
        .find(|p| p.id == "peasant")
        .unwrap();
    t.fuel_need_milli_day = 1;
    t.fuel_heat_micro_per_degree_day = 0;
    local.pops[0].stock[wood] = 100;
    let mut ledger = PlaceLedger::new(&rules, &local).unwrap();
    ledger.gross_produced[wood] = 100;
    let last = date(768, 10, 8, 0);
    let mut history = Households::new(&rules, &local).unwrap();
    history.pops[0].hearth = 30;
    history.pops[0].clothing = u128::from(wear);
    persist_balances(&rules, &mut local, &history).unwrap();
    assert_eq!(local.pops[0].consumption.hearth_milli, 30);
    assert_eq!(local.pops[0].clothing_state.balance_tenths, wear);
    let needs = |local: &PlaceState| {
        household_need(&rules, local, 0, |p| {
            (
                u128::from(local.pops[p].consumption.hearth_milli),
                u128::from(local.pops[p].clothing_state.balance_tenths),
            )
        })
        .unwrap()
    };
    let held = export_surplus(&rules, &local, &ledger, last, &needs(&local)).unwrap();
    assert_eq!(held[wood], 100);
    local.pops[0].consumption.hearth_milli = 0;
    let held = export_surplus(&rules, &local, &ledger, last, &needs(&local)).unwrap();
    assert!(held[wood] < 100);
}

#[test]
fn exports_reserve_only_unprotected_physical_holdings_and_require_production() {
    let (mut rules, g, other, _) = pop_rules();
    rules.goods[g].kcal = 30;
    rules.goods[other].kcal = 0;
    let mut local = small(&rules, 1);
    let mut ledger = PlaceLedger::new(&rules, &local).unwrap();
    local.pops[0].stock[g] = 100;
    local.pops[0].stock[other] = 10;
    ledger.gross_produced[g] = 100;
    ledger.gross_raw[g] = 100;
    ledger.start_stock[other] = 10;
    let last = date(768, 10, 8, 0);
    let mut household = Household {
        daily_kcal: 80,
        ..Household::default()
    };
    let free = export_surplus(&rules, &local, &ledger, last, &household).unwrap();
    assert_eq!(free[g], 20);
    assert_eq!(free[other], 0);
    let barn = add_building(&rules, &mut local, "barn", 1);
    local.buildings[barn].storage = Some(crate::StorageIdentity {
        owner_type: "peasant".into(),
    });
    local.buildings[barn].stock[g] = 50;
    ledger.gross_produced[g] += 50;
    ledger.gross_raw[g] += 50;
    ledger.finish(&rules, &local).unwrap();
    household.daily_kcal = 30;
    let held = local.pops[0].stock[g] + local.buildings[barn].stock[g];
    assert_eq!(held, 150);
    assert_eq!(ledger.gross_produced[g], 150);
    // Both holdings are physical replay stock: reserve the household's 30 units.
    let expected =
        held - u64::try_from(household.daily_kcal * 30 / u128::from(rules.goods[g].kcal)).unwrap();
    assert_eq!(expected, 120);
    let free = export_surplus(&rules, &local, &ledger, last, &household).unwrap()[g];
    assert_eq!(free, expected);
    assert!(free <= ledger.gross_produced[g]);
}

/// CK-588 A5: run the exact Stage A reserve calculation into the actual import pass,
/// once with historical production and once with an otherwise identical holding added by the test.
#[test]
fn checkpoint_provenance_limits_imports_to_twenty_or_nothing() {
    use crate::opening::imports::{import_goods, tests::common::Table};
    let mut rules = crate::fixtures::rules();
    rules.expedition.looks = true;
    rules.expedition.opening.share_pm = [1000, 1000];
    rules.expedition.opening.goods_days = rules.expedition.opening.target_days;
    let oats = good(&rules, "oats");
    rules.goods[oats].kcal = 30;
    rules.goods[oats].volume_ml = 1;
    rules.goods[oats].spoil_ppm = 0;
    let mut maker = small(&rules, 1);
    maker.id = "maker".into();
    let mut home = place(&rules, 1);
    home.id = "home".into();
    let need = Household {
        daily_kcal: 80,
        ..Household::default()
    };
    for (produced, expected) in [(100, 20), (0, 0)] {
        let mut ledger = PlaceLedger::new(&rules, &maker).unwrap();
        ledger.gross_produced[oats] = produced;
        ledger.gross_raw[oats] = produced;
        let mut held = maker.clone();
        held.pops[0].stock[oats] = 100;
        let surplus = export_surplus(&rules, &held, &ledger, date(768, 10, 8, 0), &need).unwrap();
        assert_eq!(surplus[oats], expected);
        let mut state = world(vec![home.clone(), held]);
        let mut handoff = crate::fixtures::no_imports(&rules, &mut state);
        handoff.places[1].gross_produced = ledger.gross_produced;
        handoff.places[1].export_surplus = surplus;
        import_goods(
            &rules,
            &mut state,
            &handoff,
            &mut Table::new(&[("home", "maker", 0)]),
            42,
        )
        .unwrap();
        let received = state.places[0].pops[0].stock[oats];
        if produced > 0 {
            assert!(received > 0 && received <= expected);
        } else {
            assert_eq!(received, 0);
        }
        assert_eq!(state.places[1].pops[0].stock[oats], 100);
    }
}

/// A real replay handoff, with a food producer and an empty nearby receiver.
#[test]
fn replayed_food_surplus_can_be_imported_by_a_nearby_place() {
    use crate::opening::imports::{import_goods, tests::common::Table};
    let mut rules = crate::fixtures::rules();
    rules.expedition.looks = true;
    rules.expedition.opening.share_pm = [1000, 1000];
    rules.expedition.opening.goods_days = rules.expedition.opening.target_days;
    let oats = good(&rules, "oats");
    rules.goods[oats].kcal = 900;
    rules.goods[oats].volume_ml = 1;
    rules.goods[oats].spoil_ppm = 0;
    rules.seasons.remove("oats");
    let mixed = rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .iter_mut()
        .find(|method| method.id == "mixed_farming")
        .unwrap();
    mixed.annual_output = BTreeMap::from([("oats".into(), 10_000_000)]);
    mixed.byproducts.clear();
    mixed.weight_byproducts.clear();
    mixed.made_by.retain(|id, _| id == "oats");
    let mut maker = empty_fixture(&rules, farm(&rules, &[("mixed_farming", 1)], "pasture"));
    maker.id = "maker".into();
    let mut home = place(&rules, 1);
    home.id = "home".into();
    for pop in maker.pops.iter_mut().chain(&mut home.pops) {
        pop.clothing_state.balance_tenths = 0;
    }
    let mut state = world(vec![home, maker]);
    let _ = crate::fixtures::no_imports(&rules, &mut state);
    let land = land(rules.fertility_reference_pm);
    let (handoff, _) = replay_world(
        &rules,
        &mut state,
        date(768, 10, 9, 0),
        &[
            StageAInput {
                place_id: "home",
                land: &land,
                latitude_e4: 530_000,
            },
            StageAInput {
                place_id: "maker",
                land: &land,
                latitude_e4: 530_000,
            },
        ],
    )
    .unwrap();
    assert_eq!(handoff.places[0].gross_produced[oats], 0);
    assert!(handoff.places[1].gross_produced[oats] > 0);
    let surplus = handoff.places[1].export_surplus[oats];
    assert!(surplus > 0);
    assert_eq!(state.places[0].pops[0].stock[oats], 0);
    import_goods(
        &rules,
        &mut state,
        &handoff,
        &mut Table::new(&[("home", "maker", 0)]),
        42,
    )
    .unwrap();
    let received = state.places[0].pops[0].stock[oats];
    assert!(received > 0 && received <= surplus);
}

fn two_places(rules: &Rules) -> crate::EconomyState {
    let mut first = small(rules, 7);
    first.id = "first".into();
    first.pops[0].consumption.food_history = crate::food_energy::FoodHistory::seeded(1234);
    let mut second = small(rules, 1);
    second.id = "second".into();
    world(vec![first, second])
}

#[test]
fn world_transaction_preserves_live_bookkeeping_and_is_thread_independent() {
    let (rules, g, _, _) = pop_rules();
    let before = two_places(&rules);
    let land = LandCounts::default();
    let inputs = [
        StageAInput {
            place_id: "first",
            land: &land,
            latitude_e4: 530_000,
        },
        StageAInput {
            place_id: "second",
            land: &land,
            latitude_e4: 530_000,
        },
    ];
    let start = date(768, 10, 9, 0);
    let run = |threads| {
        let mut next = before.clone();
        let (handoff, ledgers) = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| replay_world(&rules, &mut next, start, &inputs))
            .unwrap();
        (next, handoff, ledgers)
    };
    let (next, handoff, ledgers) = run(1);
    assert_eq!((next.clone(), handoff.clone(), ledgers.clone()), run(3));
    assert_eq!(handoff.rule_version, OPENING_STOCKS_RULE_VERSION);
    assert_eq!(
        handoff
            .places
            .iter()
            .map(|p| p.place_id.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_eq!(next.places[0].pops[0].stock[g], 0);
    assert!(
        ledgers
            .iter()
            .all(|l| l.start_stock.iter().all(|&n| n == 0))
    );
    // The date moves to the start.
    let mut expected = before;
    for place in &mut expected.places {
        place.now = ck_sim::GameTime::from_date(start).unwrap();
    }
    // The first household's forecast is written by the months' days, since its buildings made no food.
    let forecast = &next.places[0].pops[0].consumption.food_history;
    assert_eq!(forecast.forecast_months().iter().sum::<u64>(), 1234);
    expected.places[0].pops[0].consumption.food_history = forecast.clone();
    assert_eq!(next, expected);
}

#[test]
fn world_refuses_invalid_inputs_and_rolls_back_all_places() {
    let (rules, g, _, _) = pop_rules();
    let before = two_places(&rules);
    let land = LandCounts::default();
    let inputs = [
        StageAInput {
            place_id: "first",
            land: &land,
            latitude_e4: 530_000,
        },
        StageAInput {
            place_id: "second",
            land: &land,
            latitude_e4: 530_000,
        },
    ];
    let start = date(768, 10, 9, 0);
    for mismatch in [
        vec![inputs[0].clone()],
        vec![inputs[1].clone(), inputs[0].clone()],
        vec![inputs[0].clone(), inputs[0].clone()],
        vec![
            inputs[0].clone(),
            StageAInput {
                place_id: "other",
                ..inputs[1].clone()
            },
        ],
        vec![inputs[0].clone(), inputs[1].clone(), inputs[1].clone()],
    ] {
        let mut failed = before.clone();
        assert!(replay_world(&rules, &mut failed, start, &mismatch).is_err());
        assert_eq!(failed, before);
    }
    let mut dirty = before.clone();
    dirty.places[0].pops[0].stock[g] = 1;
    let saved = dirty.clone();
    assert!(replay_world(&rules, &mut dirty, start, &inputs).is_err());
    assert_eq!(dirty, saved);
    let mut dirty = before.clone();
    let b = add_building(&rules, &mut dirty.places[0], "farm", 1);
    dirty.places[0].buildings[b]
        .recipe_state
        .stock_spoilage
        .set(u32::try_from(g).unwrap(), 1);
    let saved = dirty.clone();
    assert!(replay_world(&rules, &mut dirty, start, &inputs).is_err());
    assert_eq!(dirty, saved);
}

#[test]
fn checkpoint_discards_both_exact_pantry_remainders() {
    let rules = shipped();
    let local = small(&rules, 1);
    let g = good(&rules, "oats");
    let mut ledger = PlaceLedger::new(&rules, &local).unwrap();
    ledger.gross_raw[g] = 3;
    ledger.gross_produced[g] = 3;
    ledger.recipe_opened[g] = 2;
    ledger.household_opened[g] = 1;
    ledger.pantry_consumed_milli[g] = Ratio::from(1200_u64);
    ledger.pantry_spoiled_milli[g] = Ratio::from(100_u64);
    ledger.pantry_remaining_milli[g] = Ratio::from(700_u64);
    ledger.opened_food_kcal[g] = 540;
    ledger.food_consumed_kcal[g] = 300;
    // The hungry have left 40 of the last unit that was opened for them.
    ledger.food_pantry_discarded_kcal[g] = 40;
    ledger.food_pantry_spoiled_kcal[g] = 50;
    ledger.food_pantry_remaining_kcal[g] = 150;
    ledger
        .finish_checkpoint(&rules, &local, &vec![0; rules.goods.len()])
        .unwrap();
    assert_eq!(ledger.pantry_discarded_milli[g], Ratio::from(700_u64));
    assert_eq!(ledger.pantry_remaining_milli[g], Ratio::ZERO);
    assert_eq!(ledger.food_pantry_discarded_kcal[g], 190);
    assert_eq!(ledger.food_pantry_remaining_kcal[g], 0);
    assert_eq!(ledger.end_stock[g], 0);
}

#[test]
fn whole_checkpoint_preserves_replay_holdings_and_structural_live_fields() {
    let rules = shipped();
    let (mut local, land) = whole_window::shipped_place(&rules);
    for pop in &mut local.pops {
        // The current builder still grants fuel; Stage A receives the later clean structural state.
        pop.consumption.comfort_milli = 0;
    }
    let start = date(768, 10, 9, 0);
    let structural = local.clone();
    let common = common(&rules, &local, &land, start);
    let mut first = local.clone();
    replay_place_inner(&rules, &mut first, &land, 530_000, &common, start).unwrap();
    // The second year begins with the goods of the first (CK-788).
    let mut expected = local.clone();
    carry_goods(&rules, &first, &mut expected);
    let end = replay_place_inner(&rules, &mut expected, &land, 530_000, &common, start).unwrap();
    persist_balances(&rules, &mut expected, &end.households).unwrap();
    end.food_pay.write(&mut expected, &end.food_made).unwrap();
    expected.now = ck_sim::GameTime::from_date(start).unwrap();
    let mut state = crate::EconomyState {
        places: vec![local],
        ..crate::EconomyState::default()
    };
    let id = expected.id.clone();
    let inputs = [StageAInput {
        place_id: &id,
        land: &land,
        latitude_e4: 530_000,
    }];
    let (handoff, ledgers) = replay_world(&rules, &mut state, start, &inputs).unwrap();
    assert_eq!(state.places[0], expected);
    assert_eq!(handoff.places[0].gross_produced, end.ledger.gross_produced);
    let needs = household_need(&rules, &expected, end.degree_hours, |p| {
        let pop = &expected.pops[p];
        (
            u128::from(pop.consumption.hearth_milli),
            u128::from(pop.clothing_state.balance_tenths),
        )
    });
    let spare = export_surplus(&rules, &expected, &end.ledger, end.date, &needs.unwrap());
    assert_eq!(handoff.places[0].export_surplus, spare.unwrap());
    assert_eq!(
        ledgers[0].pantry_discarded_milli,
        end.ledger.pantry_remaining_milli
    );
    assert_eq!(
        ledgers[0].food_pantry_discarded_kcal,
        end.ledger.food_pantry_remaining_kcal
    );
    assert_eq!(ledgers[0].end_stock, end.ledger.end_stock);
    let replayed = &mut state.places[0];
    whole_window::clear_holdings(replayed);
    for (pop, before) in replayed.pops.iter_mut().zip(&structural.pops) {
        pop.consumption.hearth_milli = 0;
        pop.clothing_state.balance_tenths = 0;
        // Play goes on from the part of a load of night soil that the year leaves (CK-875).
        pop.consumption.night_soil_kcal = 0;
        // The year's pay and own make are written to these two records (CK-685, CK-717, CK-786).
        pop.consumption
            .food_history
            .clone_from(&before.consumption.food_history);
        pop.consumption
            .food_out_history
            .clone_from(&before.consumption.food_out_history);
    }
    replayed.now = structural.now;
    assert_eq!(*replayed, structural);
}
