//! End-of-Stage-A checkpoint, authored replacements and world transaction.

use super::*;
use crate::opening_tests::no_imports;

fn small(rules: &Rules, people: u64) -> PlaceState {
    let mut local = place(rules, 1);
    let pop = &mut local.pops[0];
    pop.workers = people;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.clothing_state.balance_tenths = 0;
    local
}

/// CK-588 A5: run the exact Stage A reserve calculation into the actual import pass,
/// once with historical production and once with an otherwise identical holding added by the test.
#[test]
fn checkpoint_provenance_limits_imports_to_twenty_or_nothing() {
    use crate::opening::imports::{import_goods, tests::common::Table};
    let mut rules = rules();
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
        let mut ledger = new_place_ledger(&rules, &maker).unwrap();
        ledger.gross_produced[oats] = produced;
        ledger.gross_raw[oats] = produced;
        let mut held = maker.clone();
        held.pops[0].stock[oats] = 100;
        let surplus = export_surplus(&rules, &held, &ledger, date(768, 10, 8, 0), &need).unwrap();
        assert_eq!(surplus[oats], expected);
        let mut state = world(vec![home.clone(), held]);
        let mut handoff = no_imports(&rules, &mut state);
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
    let mut rules = rules();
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
    let _ = no_imports(&rules, &mut state);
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
    let mut state = EconomyState {
        places: vec![local],
        ..EconomyState::default()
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
