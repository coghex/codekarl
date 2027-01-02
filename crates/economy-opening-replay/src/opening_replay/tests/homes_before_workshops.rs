//! CK-760: in the year before the start the homes are kept on schedule for their year of fuel before the workshops take wood.

use super::calendar_production::{method_mut, only_output};
use super::*;
use crate::fixtures::home_fuel::flat_rules;
use crate::fixtures::owner_order::{owned, pop_room};
use crate::fuel::Schedule;
use ck_economy_production::fixtures::home_fuel::four_homes;

const START: (u16, u8, u8) = (770, 10, 9);

/// A home of 90 peasants, who own a camp without room for another load, and one of 10 labourers, with an empty wright's workshop.
/// Neither home holds fuel. Their years are 657 and 73 loads.
pub(super) fn camp_and_wright(rules: &Rules) -> (PlaceState, usize, usize) {
    let (mut place, camp) = four_homes(rules, "lumber_camp", "woodcutting");
    place.pops.remove(3);
    place.pops.remove(1);
    for pop in &mut place.pops {
        pop.stock.fill(0);
    }
    place.buildings[camp].employment.truncate(2);
    let mut wright = building_state(rules, "wright", 1, 2);
    wright.method_levels[0] = 1;
    sync_levels(rules, &mut wright);
    place.buildings.push(wright);
    for pop in &mut place.pops {
        pop.employment = vec![Employment::default(); place.buildings.len()];
    }
    let wright = place.buildings.len() - 1;
    (place, camp, wright)
}

fn on(rules: &Rules, place: &PlaceState, day: Date) -> HomeDay {
    let start = date(START.0, START.1, START.2, 12);
    HomeDay::new(rules, place, &land(1000), day, start).unwrap()
}

fn receipts(rules: &Rules, place: &PlaceState, day: Date) -> Receipts {
    Receipts::new(rules, place).covering_homes(on(rules, place, day))
}

/// What the homes and the wright are promised of a lot of the camp.
fn shared(
    rules: &Rules,
    place: &PlaceState,
    receipts: &mut Receipts,
    lot: (usize, u64),
) -> [u64; 3] {
    let camp = place.buildings.len() - 2;
    let promised = |receipts: &Receipts| {
        let wright = receipts
            .building_projection(rules, place, camp + 1)
            .unwrap();
        [
            receipts.pop_other[0][lot.0],
            receipts.pop_other[1][lot.0],
            wright.stock[lot.0],
        ]
    };
    let before = promised(receipts);
    receipts
        .route_alone(rules, place, camp, Origin::Raw, lot)
        .unwrap();
    let after = promised(receipts);
    [0, 1, 2].map(|taker| after[taker] - before[taker])
}

#[test]
fn the_homes_are_kept_on_schedule_before_the_wright() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let first = date(769, 11, 1, 0);
    // The homes may still lack 119 parts in 120 of 657 and 73 loads. Those that hold 10 and 2 are ahead. On the last day of the felling
    // they need 442.8 and 49.2 loads to 31 October, and may lack nothing.
    for (day, held, units, expected) in [
        (first, [0, 0], 10, [6, 1, 3]),
        (first, [10, 2], 10, [0, 0, 10]),
        (date(770, 2, 28, 0), [400, 49], 50, [43, 1, 6]),
    ] {
        let (mut place, _, _) = camp_and_wright(&rules);
        for (pop, held) in place.pops.iter_mut().zip(held) {
            pop.stock[wood] = held;
        }
        let mut receipts = receipts(&rules, &place, day);
        let lot = (wood, units);
        assert_eq!(shared(&rules, &place, &mut receipts, lot), expected);
        if held == [0, 0] {
            // The day's second lot finds the homes on schedule.
            assert_eq!(shared(&rules, &place, &mut receipts, lot), [0, 0, 10]);
        }
    }
}

#[test]
fn the_homes_come_before_the_camps_own_store() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let day = date(769, 11, 1, 0);
    for (held, stored, expected) in [([0, 0], 3, [6, 1, 0]), ([10, 2], 10, [0, 0, 0])] {
        let (mut place, camp, _) = camp_and_wright(&rules);
        for (pop, held) in place.pops.iter_mut().zip(held) {
            pop.stock[wood] = held;
        }
        place.buildings[camp].stock[wood] -= 10;
        let before = place.buildings[camp].stock[wood];
        let mut receipts = receipts(&rules, &place, day);
        assert_eq!(
            receipts.source_room(&rules, &place, camp, wood).unwrap(),
            10
        );
        assert_eq!(shared(&rules, &place, &mut receipts, (wood, 10)), expected);
        // The whole lot is the camp's make, and only what it stores is its own.
        assert_eq!(receipts.today_made[camp][wood], 10);
        assert_eq!(receipts.today_own_make[camp][wood], stored);
        let camp = receipts.building_projection(&rules, &place, camp).unwrap();
        assert_eq!(camp.stock[wood] - before, stored);
    }
}

#[test]
fn what_the_wright_has_no_room_for_goes_to_the_homes() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let (mut place, _, wright) = camp_and_wright(&rules);
    let day = date(769, 11, 1, 0);
    let all = shared(
        &rules,
        &place,
        &mut receipts(&rules, &place, day),
        (wood, 100_000),
    );
    place.buildings[wright].stock[wood] = all[2] - 2;
    let mut receipts = receipts(&rules, &place, day);
    let taken = shared(&rules, &place, &mut receipts, (wood, 10));
    assert_eq!(taken, [7, 1, 2]);
}

#[test]
fn fuel_of_another_season_is_counted_on() {
    let mut rules = flat_rules();
    let (wood, peat) = (good(&rules, "hardwood"), good(&rules, "peat"));
    rules.goods[peat].supplies.insert("fuel".into(), 1000);
    for (credited, expected) in [(365, [3, 1, 6]), (730, [0, 0, 10]), (900, [0, 0, 10])] {
        only_output(method_mut(&mut rules, "turf_cutting"), "peat", credited);
        let (mut place, _, _) = camp_and_wright(&rules);
        let mut turf = farm(&rules, &[("turf_cutting", 1)], "bog");
        turf.employment.push(Employment::default());
        // The farm has no room for wood, so that only the homes and the wright share the lot.
        turf.stock[wood] = crate::daily_capacity::good_cap(&rules, &turf, wood).unwrap();
        place.buildings.insert(0, turf);
        for pop in &mut place.pops {
            pop.employment.insert(0, Employment::default());
        }
        let mut receipts = receipts(&rules, &place, date(769, 11, 1, 0));
        let taken = shared(&rules, &place, &mut receipts, (wood, 10));
        assert_eq!(taken, expected, "{credited} loads of turf");
    }
}

#[test]
fn other_fuel_and_a_place_without_a_workshop_go_as_before() {
    let rules = flat_rules();
    let day = date(769, 11, 1, 0);
    for (id, has_wright) in [("brushwood", true), ("hardwood", false)] {
        let (mut place, camp, wright) = camp_and_wright(&rules);
        if !has_wright {
            place.buildings.remove(wright);
            for pop in &mut place.pops {
                pop.employment.pop();
            }
        }
        let item = good(&rules, id);
        place.buildings[camp].stock[item] =
            crate::daily_capacity::good_cap(&rules, &place.buildings[camp], item).unwrap();
        let mut now = receipts(&rules, &place, day);
        let mut before = Receipts::new(&rules, &place)
            .covering_homes(on(&rules, &place, day).with_schedule(Schedule::default()));
        for receipts in [&mut now, &mut before] {
            let lot = (item, 10);
            let left = receipts.route_alone(&rules, &place, camp, Origin::Raw, lot);
            assert_eq!(left.unwrap(), 0);
        }
        assert!(now == before, "{id}");
    }
}

/// The loads that the homes and the wright receive, and what the homes hold on the last evening, when a day of the felling brings
/// `daily` loads and the homes burn their need.
fn felling(rules: &Rules, daily: u64) -> ([u64; 3], [u64; 2]) {
    let wood = good(rules, "hardwood");
    let (mut place, _, _) = camp_and_wright(rules);
    let mut make = MonthMake::new(rules, &place).unwrap();
    let mut hearths = [0, 0];
    let mut received = [0; 3];
    for (year, month, days) in [(769, 11, 30), (769, 12, 31), (770, 1, 31), (770, 2, 28)] {
        for day in 1..=days {
            let mut receipts = receipts(rules, &place, date(year, month, day, 0));
            let taken = shared(rules, &place, &mut receipts, (wood, daily));
            for (sum, taken) in received.iter_mut().zip(taken) {
                *sum += taken;
            }
            receipts.commit(rules, &mut place, &mut make).unwrap();
            for ((pop, hearth), need) in place.pops.iter_mut().zip(&mut hearths).zip([1800, 200]) {
                while *hearth < need && pop.stock[wood] > 0 {
                    pop.stock[wood] -= 1;
                    *hearth += 1000;
                }
                *hearth = u64::saturating_sub(*hearth, need);
            }
        }
    }
    (
        received,
        [0, 1].map(|home: usize| place.pops[home].stock[wood]),
    )
}

#[test]
fn over_a_felling_the_homes_get_their_year_and_the_wright_the_rest() {
    let rules = flat_rules();
    let (received, held) = felling(&rules, 10);
    let near = |found: &[u64], expected: &[u64]| {
        found
            .iter()
            .zip(expected)
            .all(|(found, expected)| found.abs_diff(*expected) <= 2)
    };
    assert_eq!(received.iter().sum::<u64>(), 1200);
    assert!(near(&received, &[657, 73, 470]), "{received:?}");
    assert!(near(&held, &[441, 49]), "{held:?}");
    let (received, _) = felling(&rules, 4);
    assert_eq!(received[2], 0);
}

#[test]
fn after_the_homes_need_the_rest_is_the_owners_and_then_the_stack() {
    let rules = crate::fixtures::owner_order::wood_rules();
    let wood = good(&rules, "hardwood");
    let day = date(769, 11, 1, 0);
    let (mut place, camp, wright) = camp_and_wright(&rules);
    let all = shared(
        &rules,
        &place,
        &mut receipts(&rules, &place, day),
        (wood, 100_000),
    );
    place.buildings[wright].stock[wood] = all[2] - 2;
    let barn = owned(&rules, &mut place, "barn", 0, 40);
    // Both homes need their year, 657 and 73 loads. The owners have room for five more, the labourers for none.
    pop_room(&rules, &mut place, 0, 657 + 5);
    pop_room(&rules, &mut place, 1, 73);
    // The camp's own store has room for three more.
    let capacity = crate::receipt_capacity_ml(&rules, &place.buildings[camp]).unwrap();
    let stock = u64::try_from(capacity).unwrap() - 3;
    place.buildings[camp].stock[wood] = stock;
    let mut receipts = receipts(&rules, &place, day);
    let lot = 3 + 2 + 657 + 73 + 5 + 40 + 9;
    let unplaced = receipts.route_alone(&rules, &place, camp, Origin::Raw, (wood, lot));
    assert_eq!(unplaced.unwrap(), 0);
    let mut make = MonthMake::new(&rules, &place).unwrap();
    receipts.commit(&rules, &mut place, &mut make).unwrap();
    assert_eq!(
        [0, 1].map(|pop: usize| place.pops[pop].stock[wood]),
        [662, 73]
    );
    assert_eq!(place.buildings[wright].stock[wood], all[2]);
    assert_eq!(place.buildings[barn].stock[wood], 40);
    assert_eq!(place.buildings[camp].stock[wood], stock + 3 + 9);
    // The camp holds three of the month's make. The nine on its stack are not among them, and it made the whole lot.
    assert_eq!((make.kept[camp][wood], make.made[camp][wood]), (3, lot));
}
