//! Demesne management, output and storehouse behaviour.

use super::*;

// ---------------------------------------------------------------- jobs, management and a monthly pass

fn september_first() -> Date {
    Date {
        year: 768,
        month: 9,
        day: 1,
        hour: 12,
    }
}

/// One in-season daily production step, followed by the live closing payday.
fn oats_produced(rules: &Rules, state: &mut EconomyState) -> (u64, ProductionLedger) {
    tests::prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(rules, state).unwrap();
    let ledger = run_daily_economy(
        rules,
        state,
        Date {
            day: 15,
            ..september_first()
        },
    )
    .unwrap();
    tests::seed_test_worked_days(&mut state.places[0], 30);
    run_closing_payday(
        rules,
        state,
        Date {
            month: 10,
            ..september_first()
        },
    )
    .unwrap();
    (ledger.produced[good(rules, "oats")], ledger)
}

#[test]
fn empty_steward_positions_reduce_output_while_field_hands_still_earn_pay() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 40, 2)), 0, 0, 0);
    let (state, _) = start(&rules, &data, pasture(40, 600)).unwrap();
    let place = &state.places[0];
    let demesne_index = building_index(place, "demesne");
    let nobles = kind_index(place, "noble");
    let labourers = kind_index(place, "labourer");
    let oats = good(&rules, "oats");

    let mut full = state.clone();
    let (full_oats, _) = oats_produced(&rules, &mut full);
    assert!(full_oats > 0);

    // The same pass with steward positions empty: the manager factor applies the 500‰ penalty.
    let mut without = state.clone();
    let place = &mut without.places[0];
    place.buildings[demesne_index].employment[nobles]
        .jobs
        .remove("steward");
    place.buildings[demesne_index].employment[nobles].workers = 0;
    place.pops[nobles].employment[demesne_index] =
        place.buildings[demesne_index].employment[nobles].clone();
    let efficiency = manager_factor(
        building(&rules, "demesne"),
        &place.buildings[demesne_index],
        &vec![0; place.pops.len()],
        1,
    );
    assert_eq!(efficiency, Ok(500));
    let before = place.pops[labourers].stock[oats];
    let (scaled_oats, _) = oats_produced(&rules, &mut without);
    assert!(
        (scaled_oats * 2..=scaled_oats * 2 + 1).contains(&full_oats),
        "500‰ penalty without stewards: {scaled_oats} against {full_oats}"
    );
    // The labourers earn their committed wage even when the manager penalty cuts output.
    let paid = without.places[0].pops[labourers].stock[oats] - before;
    assert!(paid > 0, "the labourers' pay arrives without stewards");
    let mut full_paid_state = state.clone();
    let before = full_paid_state.places[0].pops[labourers].stock[oats];
    oats_produced(&rules, &mut full_paid_state);
    assert!(full_paid_state.places[0].pops[labourers].stock[oats] > before);
}

#[test]
fn monthly_hiring_prefers_available_nobles_for_steward_places() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 80, 4)), 0, 0, 0);
    let (mut state, _) = start(&rules, &data, pasture(60, 600)).unwrap();
    let place = &mut state.places[0];
    let demesne_index = building_index(place, "demesne");
    let nobles = kind_index(place, "noble");
    let labourers = kind_index(place, "labourer");
    let steward_places = u64::from(place.buildings[demesne_index].method_levels[0]);
    let worker_places = ordinary_positions(&rules, &place.buildings[demesne_index]);
    assert_eq!(
        place.buildings[demesne_index].employment[nobles]
            .jobs
            .get("steward")
            .copied()
            .unwrap_or(0),
        steward_places
    );

    // Release the stewards; the monthly hiring cap fills from available nobles first.
    place.buildings[demesne_index].employment[nobles]
        .jobs
        .remove("steward");
    place.buildings[demesne_index].employment[nobles].workers = 0;
    place.pops[nobles].employment[demesne_index] =
        place.buildings[demesne_index].employment[nobles].clone();
    place.buildings[demesne_index]
        .wage_offers
        .insert("steward".into(), u64::MAX);
    fill_local_hiring(&rules, place).unwrap();
    assert_eq!(
        place.buildings[demesne_index].employment[nobles]
            .jobs
            .get("steward")
            .copied()
            .unwrap_or(0),
        1
    );
    assert_eq!(
        place.buildings[demesne_index].employment[labourers]
            .jobs
            .get("steward")
            .copied()
            .unwrap_or(0),
        0
    );
    assert_eq!(
        place.pops[labourers].employment[demesne_index]
            .jobs
            .get("steward")
            .copied()
            .unwrap_or(0),
        0
    );
    for _ in 0..40 {
        fill_local_hiring(&rules, place).unwrap();
    }
    assert_eq!(
        place.buildings[demesne_index].employment[nobles]
            .jobs
            .get("steward")
            .copied()
            .unwrap_or(0),
        steward_places,
        "one per managed farming level"
    );
    assert_eq!(
        place.buildings[demesne_index].employment[labourers].workers,
        worker_places
    );
}

// ---------------------------------------------------------------- the demesne's store

#[test]
fn an_employed_demesne_keeps_its_overhead_in_the_monastery_sized_store() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 60, 3)), 0, 0, 0);
    let (mut state, _) = start(&rules, &data, pasture(40, 600)).unwrap();
    let place = &mut state.places[0];
    let demesne_index = building_index(place, "demesne");
    let oats = good(&rules, "oats");

    // Capacity follows the actual standing job places of the mixed methods.
    let places = standing_places(&rules, &place.buildings[demesne_index]).unwrap();
    assert_eq!(
        store_capacity_ml(&rules, &place.buildings[demesne_index]),
        Ok(places * 1_170_000)
    );

    // An empty store has no ages; the replay leaves aged pay here (CK-709).
    place.buildings[demesne_index].stock.fill(0);
    place.buildings[demesne_index].recipe_state.stock_spoilage = spoilage::Ages::default();
    let before = place.buildings[demesne_index].stock[oats];
    tests::prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();
    run_daily_economy(
        &rules,
        &mut state,
        Date {
            day: 15,
            ..september_first()
        },
    )
    .unwrap();
    let after = state.places[0].buildings[demesne_index].stock[oats];
    assert!(
        after > before,
        "the 300‰ overhead stays in the demesne's own store"
    );
}

#[test]
fn with_the_demesne_store_full_the_excess_goes_on_by_the_overflow_route() {
    let rules = rules();
    let data = start_data(Some(house("ulaid", 60, 3)), 0, 0, 0);
    let (mut state, _) = start(&rules, &data, pasture(40, 600)).unwrap();
    let oats = good(&rules, "oats");
    let place = &mut state.places[0];
    let demesne_index = building_index(place, "demesne");
    let labourers = kind_index(place, "labourer");
    let cap = building_good_cap(&rules, &place.buildings[demesne_index], oats).unwrap();
    place.buildings[demesne_index].stock[oats] = cap;
    place.pops[labourers].stock[oats] = 0;
    let nobles = kind_index(place, "noble");
    let owner_before = place.pops[nobles].stock[oats];
    // Without the skins of the start (CK-802), with which they would buy oats of the nobles.
    let skins = good(&rules, "sheepskins");
    place.pops[labourers].stock[skins] = 0;
    let key = u32::try_from(skins).unwrap();
    place.pops[labourers].consumption.stock_spoilage.set(key, 0);
    let total_before = total_stored_goods(&rules, place).unwrap()[oats];
    tests::prepare_test_people(&mut state.places[0]);
    rehydrate_market_prices(&rules, &mut state).unwrap();

    let ledger = run_daily_economy(
        &rules,
        &mut state,
        Date {
            day: 15,
            ..september_first()
        },
    )
    .unwrap();
    assert!(ledger.produced[oats] > 0);
    let place = &state.places[0];
    // The labourers opened one unit of the full store for supper, as their part of its food (CK-796).
    let supper = ledger.supper_consumption.as_ref().unwrap();
    let meals = &supper.pantry_meals[&(place.id.clone(), place.pops[labourers].id)];
    assert_eq!(meals[0].opened_units[oats], 1);
    assert_eq!(
        place.buildings[demesne_index].stock[oats],
        cap - 1,
        "the store stays full"
    );
    // The overhead reached the demesne's owners, who have room, and not the labourers as alms (CK-661); nothing is lost on the way.
    assert!(place.pops[nobles].stock[oats] > owner_before);
    assert_eq!(place.pops[labourers].stock[oats], 0);
    let eaten = ledger.daily_consumption.as_ref().unwrap();
    assert_eq!(
        total_stored_goods(&rules, place).unwrap()[oats]
            + eaten.opened[oats]
            + eaten.ticked[oats]
            + ledger.supper_consumption.as_ref().unwrap().opened[oats],
        total_before + ledger.produced[oats] - ledger.lost[oats]
    );
}
