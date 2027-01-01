use super::*;
use ck_sim::CanonicalError;

#[path = "../../../economy-trade/src/choose/tests/market_rig.rs"]
mod market_rig;
use market_rig::{Roads, clergy_look, markets, rotation, set_look};

fn stored(rules: &Rules, state: &EconomyState) -> Vec<Vec<u64>> {
    let totals = |place| total_stored_goods(rules, place).unwrap();
    state.places.iter().map(totals).collect()
}

fn reports(state: &EconomyState) -> Vec<Vec<u64>> {
    let report = |place: &PlaceState| place.trade.market_report.clone().unwrap();
    state.places.iter().map(report).collect()
}

fn reload(rules: &Rules, state: &EconomyState, now: u64) -> EconomyState {
    let bytes = state.to_bytes().unwrap();
    let mut loaded = EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    rehydrate_market_prices(rules, &mut loaded).unwrap();
    validate_trade_state_at(rules, &loaded, now).unwrap();
    loaded
}

#[test]
fn reports_and_rotation_survive_supper_and_a_save_until_the_next_noon() {
    let rules = rules_with(&["ox_cart"]);
    let oats = good(&rules, "oats");
    let mut state = markets(&rules, 10);
    let house = storehouse(&rules, &mut state.places[3]);
    account(&mut state.places[3], house, PEASANT, oats, 11);
    for place in &mut state.places {
        place.trade.market_report = None;
    }
    save_fixture_prices(&mut state);
    let start = hours(at(10, 9));
    validate_trade_state_at(&rules, &state, start).unwrap();
    initialize_supper(&rules, &mut state, start).unwrap();
    assert_eq!(reports(&state), stored(&rules, &state));
    let held: u64 = state.places[3].pops.iter().map(|pop| pop.stock[oats]).sum();
    assert_eq!(reports(&state)[3][oats], held + 11, "the account once");

    let everywhere: Vec<usize> = (1..=10).collect();
    let mut ways = Roads::reaching(&everywhere, &everywhere);
    clergy_look(&rules, &mut state, &mut ways, start).unwrap();
    run_noon_economy(&rules, &mut state, at(10, 12)).unwrap();
    let noon = reports(&state);
    assert_eq!(noon, stored(&rules, &state));
    run_supper(&rules, &mut state, at(10, 18), &BTreeMap::new()).unwrap();
    state.places[1].pops[PEASANT].stock[oats] += 5;
    assert_eq!(reports(&state), noon);
    assert_ne!(noon, stored(&rules, &state), "the meal and the arrival");

    let evening = hours(at(10, 19));
    save_fixture_prices(&mut state);
    let mut loaded = reload(&rules, &state, evening);
    assert_eq!(loaded.to_bytes().unwrap(), state.to_bytes().unwrap());
    let mut seen = Vec::new();
    for game in [&mut state, &mut loaded] {
        set_look(game, 0, CLERGY, evening - 720, rotation(game));
        seen.push(clergy_look(&rules, game, &mut ways, evening).unwrap().1);
        run_noon_economy(&rules, game, at(11, 12)).unwrap();
        assert_eq!(reports(game), stored(&rules, game));
    }
    assert_eq!((seen[0].len(), &seen[0]), (8, &seen[1]));
    assert_eq!(loaded.to_bytes().unwrap(), state.to_bytes().unwrap());

    let now = hours(at(11, 13));
    let refused = |change: &dyn Fn(&mut EconomyState)| {
        let mut bad = state.clone();
        change(&mut bad);
        let loaded = EconomyState::from_bytes(&bad.to_bytes().unwrap()).unwrap();
        validate_trade_state_at(&rules, &loaded, now).is_err()
    };
    assert!(!refused(&|_| {}));
    assert!(refused(&|bad| {
        bad.places[2].trade.market_report.as_mut().unwrap().pop();
    }));
    assert!(refused(&|bad| bad.places[2].trade.market_report = None));
    assert!(refused(&|bad| {
        for place in &mut bad.places {
            place.trade.market_report = None;
        }
    }));
    for reached in [0, 11] {
        assert!(refused(&|bad| set_look(bad, 0, CLERGY, now, Some(reached))));
    }
    // The option's tag ends a place's trade state when the report is absent.
    let mut bytes = PlaceTrade::default().to_bytes().unwrap();
    *bytes.last_mut().unwrap() = 2;
    assert!(matches!(
        PlaceTrade::from_bytes(&bytes),
        Err(CanonicalError::BadTag { .. })
    ));
}
