//! CK-617: a checked pair update must be atomic even without a ledger clone.
use super::*;

#[test]
fn ck617_note_checks_both_increments_before_changing_pair() {
    let rules = crate::fixtures::herd_rules();
    let mut place = crate::fixtures::place(&rules, 2);
    place.id = "source".into();
    let economy = crate::EconomyState {
        places: vec![place],
        ..crate::EconomyState::default()
    };
    let mut ledger = StagedLedger::snapshot_world(&rules, &economy).unwrap();
    let source = (0, 0);
    let destination = (0, 1);
    ledger
        .stage_for(source, destination, &economy.places[0].pops[1])
        .unwrap();
    let key = (0, 1, 0, 0);
    let cell = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let pair = ledger.pairs.get_mut(&key).unwrap();
    pair.primaries[cell] = 2;
    pair.household_primaries = u64::MAX;
    pair.created = true;
    pair.degree_hours = 123;
    let before = format!("{ledger:?}");
    assert_eq!(
        ledger.note(source, destination, Sex::Man, false, false, true, 7),
        Err(fail())
    );
    assert_eq!(format!("{ledger:?}"), before);
    assert_eq!(
        ledger.note((2, 0), destination, Sex::Man, false, true, false, 0),
        Err(fail())
    );
    assert_eq!(format!("{ledger:?}"), before);
    assert_eq!(
        ledger.note(source, source, Sex::Man, false, true, false, 0),
        Err(fail())
    );
    assert_eq!(format!("{ledger:?}"), before);
    ledger
        .note(source, destination, Sex::Man, false, true, false, 0)
        .unwrap();
    assert_eq!(ledger.pairs[&key].primaries[cell], 3);
    assert_eq!(ledger.pairs[&key].household_primaries, u64::MAX);
    assert!(ledger.pairs[&key].created);
    assert_eq!(ledger.pairs[&key].degree_hours, 123);
    // Restoring just the adult cell proves all other fields and memberships
    // survived the successful lone-primary update too.
    ledger.pairs.get_mut(&key).unwrap().primaries[cell] = 2;
    assert_eq!(format!("{ledger:?}"), before);
}
