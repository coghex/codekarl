//! CK-757: a building's surplus fuel covers what the homes need until the fuel is made again.

use super::*;
use crate::{
    CounterBuckets, PlaceProductionLedger, PlaceState,
    fixtures::{good, noon as date, shipped},
    food_credit::CreditLot,
    population::Population,
    settle_overflow_credited, settle_own_output, swap_tests,
};

/// The shipped rules, with 20 thousandths of a load of fuel a person and day and no heating.
pub(crate) fn flat_rules() -> Rules {
    let mut rules = shipped();
    for kind in &mut rules.pop_types {
        kind.fuel_need_milli_day = 20;
        kind.fuel_heat_micro_per_degree_day = 0;
    }
    rules
}

/// Two peasant homes of 90 and 10 people, 10 labourers and 10 clergy, who hold 100, 0, 50 and 10 loads of hardwood. The first two own
/// a building of `kind` nine parts to one, which works the method `method` and has no room for another load.
pub(crate) fn four_homes(rules: &Rules, kind: &str, method: &str) -> (PlaceState, usize) {
    let mut place = crate::fixtures::place(rules, 3);
    place.pops.push(place.pops[0].clone());
    let wood = good(rules, "hardwood");
    for (pop, (kind, people, held)) in place.pops.iter_mut().zip([
        ("peasant", 90, 100),
        ("peasant", 10, 0),
        ("labourer", 10, 50),
        ("clergy", 10, 10),
    ]) {
        pop.kind = kind.into();
        pop.workers = people;
        pop.dependents = 0;
        pop.cells = Population::default();
        pop.stock.fill(0);
        pop.stock[wood] = held;
        pop.consumption.hearth_milli = 0;
    }
    let source = swap_tests::add_building(rules, &mut place, kind, 1);
    swap_tests::own(&mut place, source, 0, 9);
    swap_tests::own(&mut place, source, 1, 1);
    if kind == "lumber_camp" {
        // The peasants of the place own a camp by their numbers, which are nine to one too.
        place.buildings[source].owner_type = Some("peasant".into());
    }
    let shares = crate::owner_shares_readonly(&place, source).unwrap().0;
    assert_eq!(shares, [900, 100, 0, 0]);
    let definition = rules.buildings.iter().find(|item| item.id == kind).unwrap();
    let working = definition
        .methods
        .iter()
        .position(|item| item.id == method)
        .unwrap();
    let building = &mut place.buildings[source];
    building.method_levels = vec![0; definition.methods.len()];
    building.method_levels[working] = 1;
    crate::tests::sync_levels(rules, building);
    building.stock[wood] = crate::daily_capacity::good_cap(rules, building, wood).unwrap();
    (place, source)
}

fn holdings(place: &PlaceState, good: usize) -> Vec<u64> {
    place.pops.iter().map(|pop| pop.stock[good]).collect()
}

fn ledger(rules: &Rules, place: &PlaceState) -> PlaceProductionLedger {
    PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len())
}

/// The day's own output of `units` of a good, by the live route.
fn make(
    rules: &Rules,
    place: &mut PlaceState,
    source: usize,
    (good, units): (usize, u64),
    date: Date,
) {
    let mut ledger = ledger(rules, place);
    let mut output = vec![0; rules.goods.len()];
    output[good] = units;
    crate::route_daily_raw(rules, place, source, &output, date, &mut ledger).unwrap();
}

#[test]
fn owners_come_first_and_then_the_home_with_the_least() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    for (units, expected) in [
        // Every home is covered to 30 September. The owners divide the last 29 loads for October.
        (600, [574, 64, 61, 61]),
        // Every home is covered to 31 October. The 56 that are left are the owners' (CK-661).
        (700, [603 + 50, 67 + 6, 67, 67]),
    ] {
        let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
        make(&rules, &mut place, camp, (wood, units), date(769, 12, 1));
        assert_eq!(holdings(&place, wood), expected, "{units} loads");
    }
}

#[test]
fn a_camp_without_owners_serves_every_home_the_least_first() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
    place.buildings[camp].abandoned = true;
    make(&rules, &mut place, camp, (wood, 600), date(769, 12, 1));
    // To 30 September they need 548, 61, 61 and 61. Of the 603 and 67 to 31 October the 90 then hold the smallest part.
    assert_eq!(holdings(&place, wood), [548 + 29, 61, 61, 61]);
}

#[test]
fn a_lot_covers_every_home_month_by_month() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let (place, _) = four_homes(&rules, "lumber_camp", "woodcutting");
    let day = SurplusDay {
        origin: Origin::Raw,
        date: date(769, 12, 1),
        anchor: 12,
        degree_hours: &[0; 12],
        days: &[31; 12],
    };
    let mut homes = Homes {
        pops: &place.pops,
        stocks: place.pops.iter().map(|pop| pop.stock.clone()).collect(),
        owners: &[9, 1, 0, 0],
    };
    let mut left = 600;
    let mut seen = Vec::new();
    for needs in day.rounds(&rules, &place.pops, 335).unwrap() {
        let taken = share_round(&rules, &mut homes, &needs, (wood, left), None).unwrap();
        left -= taken.iter().sum::<u64>();
        let held = [0, 1, 2, 3].map(|home: usize| homes.stocks[home][wood]);
        seen.push((held, left));
    }
    assert_eq!(
        seen,
        [
            ([100, 1, 50, 10], 599),
            ([100, 7, 50, 10], 593),
            ([112, 13, 50, 13], 572),
            ([162, 18, 50, 18], 512),
            ([218, 25, 50, 25], 442),
            ([272, 31, 50, 31], 376),
            ([328, 37, 50, 37], 308),
            ([382, 43, 50, 43], 242),
            ([438, 49, 50, 49], 174),
            ([494, 55, 55, 55], 101),
            ([548, 61, 61, 61], 29),
            ([574, 64, 61, 61], 0),
        ]
    );
}

#[test]
fn owners_share_a_round_by_their_shares_up_to_what_each_lacks() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    // On 31 October a lot of wood has one round, of one day.
    let share = |people: [u64; 3], owners: [u64; 3], units| {
        let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
        place.pops.truncate(3);
        for (pop, people) in place.pops.iter_mut().zip(people) {
            pop.workers = people;
        }
        let day = SurplusDay {
            origin: Origin::Raw,
            date: date(769, 10, 31),
            anchor: 10,
            degree_hours: &[0; 12],
            days: &[31; 12],
        };
        assert_eq!(day.rounds(&rules, &place.pops, 1).unwrap().len(), 1);
        let homes = Homes {
            pops: &place.pops,
            stocks: vec![vec![0; rules.goods.len()]; 3],
            owners: &owners,
        };
        let building = &place.buildings[camp];
        day.shares(&rules, building, homes, (wood, units), None)
            .unwrap()
    };
    // A person burns a fiftieth of a load, and a part of a load that is lacked is a whole load: 1, 10 and 10.
    assert_eq!(share([10, 500, 500], [50, 30, 20], 10), [1, 5, 4]);
    assert_eq!(share([500; 3], [40, 35, 25], 1), [1, 0, 0]);
    assert_eq!(share([500; 3], [1, 1, 1], 1), [1, 0, 0]);
}

#[test]
fn each_round_serves_the_home_with_the_least_of_that_rounds_need() {
    let rules = flat_rules();
    let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
    place.pops.truncate(2);
    for (pop, people) in place.pops.iter_mut().zip([30, 50]) {
        pop.workers = people;
    }
    let day = SurplusDay {
        origin: Origin::Raw,
        date: date(769, 10, 30),
        anchor: 10,
        degree_hours: &[0; 12],
        days: &[31; 12],
    };
    let homes = Homes {
        pops: &place.pops,
        stocks: vec![vec![0; rules.goods.len()]; 2],
        owners: &[0, 0],
    };
    let lot = (good(&rules, "hardwood"), 3);
    let taken = day.shares(&rules, &place.buildings[camp], homes, lot, None);
    // Today each takes one. To the next evening they then hold 1 of 1.2 and 1 of 2.
    assert_eq!(taken.unwrap(), [1, 2]);
}

#[test]
fn every_home_has_a_fire_on_the_first_day_of_a_season() {
    let rules = flat_rules();
    let wood = good(&rules, "hardwood");
    let (mut place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
    for pop in &mut place.pops {
        pop.stock[wood] = 0;
    }
    make(&rules, &mut place, camp, (wood, 10), date(769, 11, 1));
    // Today they need 2, 1, 1 and 1. The owners divide the other 5 nine to one, and the lower home has the odd one.
    assert_eq!(holdings(&place, wood), [7, 1, 1, 1]);
}

#[test]
fn food_wages_rent_and_salvage_go_as_before() {
    let rules = flat_rules();
    let (wood, oats) = (good(&rules, "hardwood"), good(&rules, "oats"));
    let own = |units| CreditLot {
        own_make: true,
        ..CreditLot::new(units, 0).unwrap()
    };
    for (what, item, payee, lot) in [
        ("oats", oats, None, own(5000)),
        // A wage or a rent has a household that it is paid to.
        ("a wage", wood, Some(2), CreditLot::new(700, 0).unwrap()),
        ("rent", wood, Some(0), CreditLot::new(5000, 0).unwrap()),
        ("salvage", wood, None, CreditLot::new(600, 0).unwrap()),
    ] {
        let (mut plain, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
        let mut with_day = plain.clone();
        let (heat, days) = (plain.dh_months.clone(), plain.dh_month_days.clone());
        let day = SurplusDay {
            origin: Origin::Raw,
            date: date(769, 12, 1),
            anchor: 12,
            degree_hours: &heat,
            days: &days,
        };
        let lots = [(payee, lot)];
        let mut books = [ledger(&rules, &plain), ledger(&rules, &plain)];
        let mut counters = [CounterBuckets::default(), CounterBuckets::default()];
        settle_overflow_credited(
            &rules,
            &crate::food_plan::AlmsDay::default(),
            &mut plain.pops,
            &mut plain.buildings,
            camp,
            item,
            &lots,
            &mut counters[0],
            &mut books[0],
            true,
        )
        .unwrap();
        settle_own_output(
            &rules,
            &crate::food_plan::AlmsDay::default(),
            &mut with_day.pops,
            &mut with_day.buildings,
            camp,
            item,
            &lots,
            &mut counters[1],
            &mut books[1],
            true,
            Some(&day),
        )
        .unwrap();
        assert!(with_day == plain, "{what}");
        assert_eq!(counters[1], counters[0], "{what}");
        assert_eq!(books[1].lost, books[0].lost, "{what}");
    }
}

#[test]
fn a_surplus_covers_the_days_until_its_season_opens() {
    let rules = flat_rules();
    let days = |kind: &str, method: &str, id: &str, date| {
        let (place, source) = four_homes(&rules, kind, method);
        let building = &place.buildings[source];
        days_to_cover(&rules, building, good(&rules, id), Origin::Raw, date).unwrap()
    };
    let wood = |date| days("lumber_camp", "woodcutting", "hardwood", date);
    assert_eq!(wood(date(767, 11, 1)), 366);
    assert_eq!(wood(date(768, 2, 28)), 247);
    assert_eq!(wood(date(768, 2, 29)), 246);
    assert_eq!(wood(date(770, 2, 28)), 246);
    assert_eq!(wood(date(769, 12, 1)), 335);
    let turf = days("farm", "turf_cutting", "peat", date(769, 8, 15));
    assert_eq!(turf, 351);
    let manure = days("farm", "mixed_farming", "manure", date(769, 10, 9));
    assert_eq!(manure, 365);
    let (place, camp) = four_homes(&rules, "lumber_camp", "woodcutting");
    let made = days_to_cover(
        &rules,
        &place.buildings[camp],
        good(&rules, "hardwood"),
        Origin::Recipe,
        date(767, 11, 1),
    );
    assert_eq!(made.unwrap(), 365);
}

#[test]
fn a_need_reads_the_completed_record_of_each_month() {
    let days = [31_u8, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut heat = [0_u64; 12];
    heat[1] = 5600;
    heat[9] = 6200;
    heat[10] = 9000;
    let runs = |date: Date, anchor: u8, left| {
        let (mut heat, mut days) = (heat, days);
        heat.rotate_left(usize::from(anchor) - 1);
        days.rotate_left(usize::from(anchor) - 1);
        SurplusDay {
            origin: Origin::Raw,
            date,
            anchor,
            degree_hours: &heat,
            days: &days,
        }
        .runs(left)
        .unwrap()
    };
    let year = runs(date(769, 10, 9), 10, 365);
    assert_eq!(year.len(), 13);
    assert_eq!(
        (year[0], year[1], year[12]),
        ((23, 4600), (30, 9000), (8, 1600))
    );
    assert_eq!(year.iter().map(|run| run.0).sum::<u64>(), 365);
    // A February of 29 days on the record of one of 28.
    assert_eq!(runs(date(768, 2, 1), 2, 29), [(29, 5800)]);
    // In play November's own record is the oldest. Before a start in October, October's is.
    for anchor in [11, 10] {
        let span = runs(date(769, 11, 15), anchor, 351);
        assert_eq!((span[0], *span.last().unwrap()), ((16, 4800), (31, 6200)));
    }
    // The private year nought before a start in the first year has 365 days.
    assert_eq!(runs(date(0, 2, 28), 2, 2), [(1, 200), (1, 0)]);
}
