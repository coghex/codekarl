//! What a pop's last person takes along at a marriage, and where the rest goes.

use super::*;

/// The farm hand marries into the pop `to`, which is undone and done again. Returns what [`oats_after_june`] does.
fn paid_after_marriage(oats: u64, to: (&str, usize)) -> ([u64; 4], u64, BTreeMap<u32, u64>) {
    let (rules, before) = one_farm_hand(oats);
    let mut state = before.clone();
    let marry = |state: &mut EconomyState| {
        state
            .move_character_head_named_with_rules(
                ("fixture", 1),
                to,
                MAN,
                &rules,
                &ck_economy_consumption::CarriedAssets,
            )
            .unwrap()
    };
    let undo = marry(&mut state);
    state.restore_character_move(&undo);
    assert_eq!(state, before);
    marry(&mut state);
    oats_after_june(&rules, &mut state)
}

/// The farm closes June. Returns the oats of the four slots, the oats left at the farm, and its debts.
fn oats_after_june(rules: &Rules, state: &mut EconomyState) -> ([u64; 4], u64, BTreeMap<u32, u64>) {
    let first = Date {
        year: 768,
        month: 7,
        day: 1,
        hour: 0,
    };
    run_closing_payday(rules, state, first).unwrap();
    let good = fixtures::good(rules, "oats");
    let place = &state.places[0];
    let farm = &place.buildings[0];
    assert!(!farm.abandoned);
    let homes = [0, 1, 2, 3].map(|pop| place.pops[pop].stock[good]);
    let paid = (homes, farm.stock[good], farm.wage_arrears.clone());
    if let Err(error) = validate_wage_state(rules, state) {
        panic!("{paid:?}: {error:?}");
    }
    paid
}

/// They get the twenty and the eighty, less the thirty that he had drawn.
#[test]
fn the_days_a_last_person_worked_are_paid_to_the_pop_they_marry_into() {
    let paid = paid_after_marriage(1_000, ("fixture", 2));
    assert_eq!(paid, ([0, 0, 70, 0], 930, BTreeMap::new()));
}

#[test]
fn what_the_farm_cannot_pay_for_a_last_persons_days_is_owed_to_the_pop_they_marry_into() {
    let paid = paid_after_marriage(50, ("fixture", 2));
    assert_eq!(paid, ([0, 0, 50, 0], 0, BTreeMap::from([(2, 20)])));
}

#[test]
fn the_days_a_last_person_worked_end_where_their_claims_do() {
    for to in [("away", 0), ("fixture", 3)] {
        let paid = paid_after_marriage(1_000, to);
        assert_eq!(paid, ([0; 4], 1_000, BTreeMap::new()), "{to:?}");
    }
}

/// Men move alone, one by one, between pops of the first place to work on its farm, and the month settles the moves. Returns what the
/// farm then holds for each slot, its worked days, saved claims and worth drawn, and what [`oats_after_june`] does.
fn hired_and_paid(moves: &[(usize, usize)]) -> ([(usize, u64, u64); 4], [u64; 4], u64) {
    let (rules, mut state) = one_farm_hand(1_000);
    let place = &mut state.places[0];
    // His one day has earned the eighty.
    place.buildings[0]
        .wage_offers
        .insert("peasant_labour".into(), 2_400);
    let worked = &mut place.trade.worked_days_millionths;
    worked.insert((0, 1, "peasant_labour".into()), 1_000_000);
    prepare_test_people(place);
    let mut ledger = place_movement::StagedLedger::snapshot_world(&rules, &state).unwrap();
    for &(source_pop, destination_pop) in moves {
        let request = place_movement::LocalMove {
            source_pop,
            destination_pop,
            destination_building: 0,
            destination_job: "peasant_labour",
            named: &population::Population::default(),
            primaries: &[place_movement::Primary {
                sex: population::Sex::Man,
                employment: population::EmploymentChoice::Unemployed,
            }],
            alone: true,
        };
        let place = &mut state.places[0];
        place_movement::move_local_primary_deferred(&rules, place, 0, &request, &mut ledger)
            .unwrap();
    }
    let named = [4, 1].map(|pops| vec![population::Population::default(); pops]);
    ledger.settle(&rules, &mut state, &named).unwrap();
    let place = &state.places[0];
    let farm = &place.buildings[0];
    let held = [0, 1, 2, 3].map(|slot| {
        let rows = place.trade.worked_days_millionths.keys();
        let of = |worth: &BTreeMap<u32, u64>| worth.get(&slot).copied().unwrap_or(0);
        (
            rows.filter(|row| row.1 == slot).count(),
            of(&farm.wage_current),
            of(&farm.workers_part.drawn),
        )
    });
    let (homes, farm, _) = oats_after_june(&rules, &mut state);
    (held, homes, farm)
}

/// Twenty of his hundred are saved, so six of the thirty he drew go with them, and the other twenty-four end with his day.
#[test]
fn the_day_of_a_man_who_is_hired_away_ends_and_his_claim_goes_with_him() {
    let (held, homes, farm) = hired_and_paid(&[(1, 2)]);
    assert_eq!(held, [(0, 0, 0), (0, 0, 0), (0, 20, 6), (0, 0, 0)]);
    assert_eq!((homes, farm), ([0, 0, 14, 0], 986));
}

#[test]
fn a_man_who_comes_into_the_slot_of_one_hired_away_gets_nothing_of_his_day() {
    let (held, homes, farm) = hired_and_paid(&[(1, 2), (0, 1)]);
    assert_eq!(held, [(0, 0, 0), (0, 0, 0), (0, 20, 6), (0, 0, 0)]);
    assert_eq!((homes, farm), ([0, 0, 14, 0], 986));
}
