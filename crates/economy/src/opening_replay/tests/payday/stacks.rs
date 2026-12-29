//! CK-686 in the replayed year: wood and turf nobody has room for stay at their maker, outside the month's make.
use super::*;

fn turf(rules: &Rules) -> usize {
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let turf = farm.methods.iter().position(|m| m.id == "turf_cutting");
    turf.unwrap()
}

/// Homes hold a load a person, and the farm next to nothing.
fn small_stores() -> Rules {
    let mut rules = shipped();
    let peat = good(&rules, "peat");
    rules.goods[peat].pop_limit_milli = 1000;
    rules
}

#[test]
fn a_kept_unit_waits_for_the_day_to_end_and_never_joins_the_make() {
    let rules = small_stores();
    let peat = good(&rules, "peat");
    let mut place = fixture(&rules, "farm", turf(&rules), 1);
    let limit = crate::building_good_cap(&rules, &place.buildings[0], peat).unwrap();
    let mut make = MonthMake::new(&rules, &place).unwrap();
    let mut receipts = Receipts::new(&rules, &place);
    let lost = receipts
        .route_alone(&rules, &place, 0, Origin::Raw, (peat, 5000))
        .unwrap();
    assert_eq!(lost, 0);
    // Recipes draw from the stock, which holds nothing of today's turf yet. The room of the farm counts it.
    assert_eq!(place.buildings[0].stock[peat], 0);
    assert_eq!(receipts.source_room(&rules, &place, 0, peat).unwrap(), 0);
    receipts.commit(&rules, &mut place, &mut make).unwrap();
    let home = place.pops[0].stock[peat];
    assert!(home > 0);
    assert_eq!(place.buildings[0].stock[peat], 5000 - home);
    assert_eq!(make.kept[0][peat], limit);
    // What the cutters are owed a share of is all they cut (CK-689).
    assert_eq!(make.made[0][peat], 5000);

    // Brushwood has no such rate, so what nobody takes is lost.
    let brushwood = good(&rules, "brushwood");
    let mut receipts = Receipts::new(&rules, &place);
    let lost = receipts.route_alone(&rules, &place, 0, Origin::Raw, (brushwood, 5_000_000));
    assert!(lost.unwrap() > 0);
}

#[test]
fn a_stack_changes_nothing_in_what_a_payday_shares() {
    let rules = small_stores();
    let peat = good(&rules, "peat");
    let paid = |stack: u64| {
        let mut place = fixture(&rules, "farm", turf(&rules), 2);
        place.buildings[0].stock[peat] = stack;
        let mut payday = Payday::new(&rules, &place);
        make_and_pay(&rules, &mut place, &mut payday, peat, 100);
        (
            place.pops[0].stock[peat],
            place.pops[1].stock[peat],
            place.buildings[0].stock[peat],
        )
    };
    let (worker, owner, left) = paid(0);
    assert!(worker + owner > 0);
    assert_eq!(paid(2000), (worker, owner, left + 2000));
}

#[test]
fn a_farm_starts_the_game_with_the_turf_no_one_had_room_for() {
    let rules = small_stores();
    let peat = good(&rules, "peat");
    let mut place = empty_fixture(&rules, farm(&rules, &[("turf_cutting", 1)], "bog"));
    let land = LandCounts {
        land_cells: BTreeMap::from([("bog".into(), 100)]),
        fertility_pm: BTreeMap::from([("bog".into(), 100_000)]),
        fertile_cells: 100,
        ..LandCounts::default()
    };
    let ledger = replay_place(&rules, &mut place, &land, 530_000, date(769, 10, 9, 0)).unwrap();
    let cut = ledger.gross_produced[peat];
    let (home, stack) = (place.pops[0].stock[peat], place.buildings[0].stock[peat]);
    assert!(cut > 10_000);
    assert_eq!(ledger.overflow_loss[peat], 0);
    // Of what is not in the home, a part has spoiled at the rate of a stack.
    let spoiled = ledger.physical_loss[peat];
    assert_eq!(home + stack + spoiled + ledger.household_opened[peat], cut);
    assert!(stack > 10_000);
    assert!(
        (stack / 50..stack / 8).contains(&spoiled),
        "{spoiled} of {stack}"
    );
}
