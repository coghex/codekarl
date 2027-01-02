//! Who owns the part of a herd that was paid for standing.

use crate::fixtures;
use crate::fixtures::{add_building, flatten_pasture, herd_rules, own, sync_levels};
use crate::internal::market::herd_wants_with_status;
use crate::internal::market::status::{funded_status_rows, herd_plan_with_locks};
use crate::internal::market_tests::status::{plan_increments, plan_room, plan_unmet};
use crate::status::Snapshot;
use ck_economy::contracts::PlaceEstateLocks;
use ck_economy::fractions::Fraction as F;
use ck_economy::{PlaceState, Rules, StatusOrder};

fn assert_no_room_above_the_ordinary_line(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
) {
    let mut saturated = place.clone();
    for pop in &mut saturated.pops {
        pop.consumption.status.as_mut().unwrap().targets[0] = Some(F::integer(20));
    }
    let mut full_rules = rules.clone();
    full_rules.herd_standard_pm = 1000;
    let full = herd_plan_with_locks(&full_rules, &saturated, locks, true).unwrap();
    assert!(plan_unmet(&full)[0][0]);
    assert!(
        !plan_room(&full)[0][0],
        "an ordinary line at its limit leaves no room for status"
    );
}

#[test]
fn funded_status_part_belongs_to_the_owner_that_raised_the_line() {
    use ck_economy::internal::market::market_data::{Destination, Want};
    let mut rules = herd_rules();
    flatten_pasture(&mut rules);
    rules.herd_standard_pm = 720;
    let kind = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    rules.buildings[kind]
        .herds
        .get_mut("cattle")
        .unwrap()
        .maximum = 25;
    let herding = rules.buildings[kind]
        .methods
        .iter()
        .position(|item| item.herding.as_deref() == Some("cattle"))
        .unwrap();
    let job = rules.buildings[kind].methods[herding]
        .producer
        .clone()
        .unwrap();
    let species = rules
        .herd_species
        .iter()
        .position(|item| item.animal == "cattle")
        .unwrap();
    rules.herd_species[species].head_per_herder = 13;
    let good = fixtures::good(&rules, "cattle");
    let mut place = fixtures::place(&rules, 2);
    let farm = add_building(&rules, &mut place, "farm", 1);
    for owner in 0..2 {
        own(&mut place, farm, owner, 1);
        place.buildings[farm].employment[owner]
            .jobs
            .insert(job.clone(), 1);
        place.buildings[farm].employment[owner].workers += 1;
        place.pops[owner].consumption.status = Some(Snapshot {
            status_pm: 0,
            wanted_pm: 900,
            culture: "ulaid".into(),
            components: Vec::new(),
            targets: [Some(F::integer(10)), None],
        });
    }
    place.buildings[farm].method_levels.fill(0);
    sync_levels(&rules, &mut place.buildings[farm]);
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.buildings[farm].herds[species] = 14;
    let locks = PlaceEstateLocks::default();
    let before = herd_plan_with_locks(&rules, &place, &locks, true).unwrap();
    assert_eq!(plan_increments(&before)[farm][0][species], 0);
    assert!(!plan_room(&before)[0][0]);
    place.buildings[farm].method_levels[herding] = 1;
    sync_levels(&rules, &mut place.buildings[farm]);
    let after = herd_plan_with_locks(&rules, &place, &locks, true).unwrap();
    assert!(plan_room(&after)[0][0]);
    assert_eq!(plan_increments(&after)[farm][0][species], 2);
    assert!(
        plan_unmet(&after)[0][0],
        "the owner who raised the line has an unfunded increment"
    );
    assert!(
        !plan_unmet(&after)[1][0],
        "the co-owner is already credited by the same line"
    );
    assert_no_room_above_the_ordinary_line(&rules, &place, &locks);
    let wants = herd_wants_with_status(&rules, &place, &locks).unwrap();
    assert_eq!([wants[farm][0][species], wants[farm][1][species]], [4, 2]);
    let row = |units, funded| Want {
        tier: 2,
        units,
        value: units * 1000,
        funded,
        funded_value: funded * 1000,
        destination: Destination::Herd {
            building: farm,
            species,
            good,
        },
    };
    let (rows, _, _) =
        funded_status_rows(&rules, &place, &locks, &[vec![row(4, 3)], vec![row(2, 2)]]).unwrap();
    assert_eq!(
        rows,
        [StatusOrder {
            pop: 0,
            building: farm,
            species,
            heads: 1
        }]
    );
}
