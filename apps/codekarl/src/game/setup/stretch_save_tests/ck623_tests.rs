//! The real noon, supper and load rebuilds against the accepted serial traversal.
use super::*;

fn assert_serial_places(core: &Core<GameState, GameCommand>, wiring: &ViewWiring) {
    let snapshot = core.snapshot();
    let state = core.state();
    let census = named_census_rows(state, GameTime::from_date(snapshot.date).unwrap()).unwrap();
    let mut expected = view::parallel_tests::serial_build(
        wiring.rules.as_deref(),
        &state.economy,
        &wiring.place_ids,
        &wiring.land_by_place,
        snapshot.date,
        Some(&census),
    );
    expected.mark_seeded_opening_month((wiring.start_year, wiring.start_month));
    if let Some(weather) = &wiring.weather {
        weather.add_to_view(&mut expected, snapshot.date);
    }
    let actual = snapshot.economy.as_ref().unwrap();
    assert_eq!(actual.places, expected.places);
    assert_eq!(actual.cultures, expected.cultures);
    assert_eq!(actual.stockpile_values(), expected.stockpile_values());
    assert_eq!(actual.yield_values(), expected.yield_values());
}

#[test]
fn ck623_real_noon_supper_history_and_loaded_serial_rows() {
    let dir = crate::testing::Dir::new();
    let prepared = shipped_start_on_payday_morning(&dir.0, None);
    let wiring = prepared.view_wiring();
    let scenario_start = prepared.scenario.start;
    let host = crate::game::history_view::Host::new(Arc::new(|| {}));
    let mut core = test_core_running(
        prepared,
        dir.0.join("saves"),
        Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        },
    )
    .with_history_host(host, scenario_start);
    let start = core.snapshot();
    assert_serial_places(&core, &wiring);
    assert!(core.history_months().is_empty());
    while core.date().hour < 13 {
        core.step_for_tests();
    }
    let noon = core.snapshot();
    assert_eq!(noon.economy_revision, start.economy_revision + 1);
    assert!(noon.history_revision > start.history_revision);
    assert_eq!(core.history_months().len(), 1);
    assert_eq!(
        (
            core.history_months()[0].year,
            core.history_months()[0].month
        ),
        (768, 10)
    );
    assert_serial_places(&core, &wiring);
    let noon_rows = noon.economy.as_ref().unwrap().places.clone();
    while core.date().hour < 19 {
        core.step_for_tests();
    }
    let supper = core.snapshot();
    assert_eq!(supper.economy_revision, noon.economy_revision + 1);
    assert_eq!(supper.history_revision, noon.history_revision);
    assert_eq!(core.history_months().len(), 1);
    assert_serial_places(&core, &wiring);
    let supper_rows = &supper.economy.as_ref().unwrap().places;
    let kcal = |rows: &[view::PlaceView]| {
        rows.iter()
            .flat_map(|p| &p.pops)
            .map(|p| u128::from(p.food_energy.eaten_kcal))
            .sum::<u128>()
    };
    assert_ne!(kcal(&noon_rows), kcal(supper_rows));
    assert!(kcal(supper_rows) > 0);
    assert_eq!(noon.economy.as_ref().unwrap().places, noon_rows);
    assert!(
        supper_rows
            .iter()
            .flat_map(|p| &p.prices)
            .any(|p| p.bought.is_some())
    );
    assert!(
        core.state()
            .economy
            .places
            .iter()
            .any(|p| p.last_market_orders.is_some())
    );
    core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
    core.step_for_tests();
    core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    let loaded = core.snapshot();
    assert_eq!(loaded.date, supper.date);
    assert_eq!(loaded.world, supper.world + 1);
    assert_eq!(loaded.economy_revision, supper.economy_revision + 1);
    assert!(loaded.history_revision > supper.history_revision);
    assert_serial_places(&core, &wiring);
    assert!(
        core.state()
            .economy
            .places
            .iter()
            .all(|p| p.last_market_orders.is_none())
    );
    assert!(
        loaded
            .economy
            .as_ref()
            .unwrap()
            .places
            .iter()
            .flat_map(|p| &p.pops)
            .filter_map(|p| p.status.as_ref())
            .all(|s| s.orders.is_none() && s.room.is_none() && s.unmet.is_none())
    );
    assert_eq!(core.history_months().len(), 1);
    assert_eq!(noon.economy.as_ref().unwrap().places, noon_rows);
}
