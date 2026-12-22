//! Opening goods, nearest producers, distance limits and seed.

use super::*;

#[test]
fn the_shipped_opening_data_names_vehicles_that_exist_and_trade_is_on() {
    // A rules file may prune its vehicles (the cases do), so a fleet naming none gives none; the shipped one must name real kinds.
    let rules = fixtures::shipped();
    assert!(
        rules.expedition.looks,
        "CK-477 enables trade looks in the shipped game"
    );
    let fleets = &rules.expedition.opening.fleets;
    for id in [
        &fleets.noble_horses,
        &fleets.noble,
        &fleets.barge,
        &fleets.sea,
        &fleets.monastic,
        &fleets.monastic_island,
    ] {
        let id = id.as_ref().expect("every shipped fleet is named");
        assert!(rules.vehicles.iter().any(|v| v.id == *id), "{id}");
    }
}

#[test]
fn the_worked_amount_of_the_spec_is_38_and_a_producer_half_the_limit_away_or_more_gives_none() {
    let rules = rules_with(&[]);
    let opening = &rules.expedition.opening;
    // 11c.5 rule 17: T = 480, seeded share 750, the nearest fish-making place 12 hours away, limit 168.
    assert_eq!(opening_amount(opening, 480, 750, &whole(12), 168), 38);
    // 480 x 30 / 240 = 60; at the whole of the share and no distance, all of it.
    assert_eq!(opening_amount(opening, 480, 1000, &whole(0), 168), 60);
    // Nothing at half the limit, nothing beyond it, and a producer not yet half way gives something.
    assert_eq!(opening_amount(opening, 480, 750, &whole(84), 168), 0);
    assert_eq!(opening_amount(opening, 480, 750, &whole(100), 168), 0);
    assert!(opening_amount(opening, 480, 750, &whole(40), 168) > 0);
    // The nearness is a whole per-mille (rule 17 floors it, 857 here), then the units are rounded down: 5,600 x 30 / 240 = 700, and 700 x
    // 857 / 1000 is 599.9, so 599 (the fractional 857.14 would give 600).
    assert_eq!(opening_amount(opening, 5600, 1000, &whole(12), 168), 599);
    // The base is whole first (rule 22): a target of 15 is 15 x 30 / 240 = 1.875, so 1; one hour away is 988 per-mille, and 1 x 988 / 1000
    // is no whole unit (the fractional base would give 1).
    assert_eq!(opening_amount(opening, 15, 1000, &whole(1), 168), 0);
}
