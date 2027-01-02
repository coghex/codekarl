//! Materials of a vehicle that is being built.

use ck_economy::daily_ledger::SpoilageHolding;
use ck_economy::{EconomyState, Rules};
use ck_economy_production::internal::spoilage::spoil_place;
use ck_economy_trade::{TradeOrders, run_trade_hour, validate_trade_state};
use ck_economy_world::fixtures::expeditions::{at, hours, state_of, wood};
use ck_economy_world::fixtures::{PEASANT, good, herd_rules, place, prepare_test_people};

/// A currach ordered by a pop that holds all of its materials, the four hides so old that the next noon's spoilage takes one of them.
fn currach_job_with_old_hides(rules: &Rules) -> EconomyState {
    let mut place = place(rules, 3);
    place.pops[PEASANT].culture = "ulaid".into();
    place.pops[PEASANT].stock[wood(rules)] = 4;
    let hides = good(rules, "hides");
    place.pops[PEASANT].stock[hides] = 4;
    place.pops[PEASANT]
        .consumption
        .stock_spoilage
        .set(u32::try_from(hides).unwrap(), 999_000);
    prepare_test_people(&mut place);
    let mut state = state_of(place);
    state
        .order_build(rules, 0, PEASANT, "currach", hours(at(10, 5)))
        .unwrap();
    let trade = &state.places[0].trade;
    assert!(trade.jobs[0].ready());
    assert_eq!(
        trade.job_spoilage[&trade.jobs[0].number].get(u32::try_from(hides).unwrap()),
        999_000,
        "the hides brought their age to the job"
    );
    state
}

/// The place's noon spoilage pass: what it reports lost from the job's stock, as `(good, units)`.
fn job_losses_at_noon(rules: &Rules, state: &mut EconomyState) -> Vec<(u32, u64)> {
    let number = state.places[0].trade.jobs[0].number;
    spoil_place(rules, &mut state.places[0], &mut state.contracts)
        .unwrap()
        .travelling
        .iter()
        .filter(|entry| entry.holding == SpoilageHolding::Job(number))
        .map(|entry| (entry.good, entry.amount))
        .collect()
}

#[test]
fn started_build_keeps_its_materials_and_their_ages_through_the_noon_spoilage() {
    let rules = herd_rules();
    let mut state = currach_job_with_old_hides(&rules);
    run_trade_hour(&rules, &mut state, at(10, 5)).unwrap();
    assert!(
        state.places[0].trade.jobs[0].hands.is_some(),
        "it has started"
    );
    validate_trade_state(&rules, &state).unwrap();
    let before = state.places[0].trade.clone();
    let lost = job_losses_at_noon(&rules, &mut state);
    let after = &state.places[0].trade;
    // Compared together, so a failure shows the loss and the refused save it causes.
    assert_eq!(
        (
            &after.jobs[0].stock,
            &after.job_spoilage,
            lost,
            validate_trade_state(&rules, &state).map_err(|error| error.to_string()),
        ),
        (
            &before.jobs[0].stock,
            &before.job_spoilage,
            Vec::new(),
            Ok(())
        )
    );
}

#[test]
fn started_build_rule_leaves_a_waiting_jobs_materials_spoiling() {
    let rules = herd_rules();
    let mut state = currach_job_with_old_hides(&rules);
    assert!(state.places[0].trade.jobs[0].hands.is_none());
    let hides = good(&rules, "hides");
    let key = u32::try_from(hides).unwrap();
    assert_eq!(job_losses_at_noon(&rules, &mut state), [(key, 1)]);
    let trade = &state.places[0].trade;
    assert_eq!(trade.jobs[0].stock[hides], 3);
    assert_eq!(
        trade.job_spoilage[&trade.jobs[0].number].get(key),
        340,
        "four hides at 335 a day on top of 999,000, less the unit lost"
    );
}
