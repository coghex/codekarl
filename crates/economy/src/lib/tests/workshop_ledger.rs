//! What the ledgers keep for the workshops: begun units, holds on a store, worked days and the workers' part.

use crate::RecipeFraction;
use crate::ledger_ops::{
    DrawSource, draw_unlocked, floor_fraction_sum, fraction_value, retain_locked, split_fraction,
    worked_pay,
};
use crate::state_records::work::{FoodPart, UNIT, WorkersPart};
use crate::state_records::{HoldSplit, debit_hold, split_hold};
use ck_sim::exact_ratio::ExactRatio;
use std::collections::BTreeMap;

fn q(n: i64, d: i64) -> ExactRatio {
    ExactRatio::from_signed(i128::from(n), i128::from(d))
}

#[test]
fn saved_fraction_requires_a_reduced_proper_value() {
    let (whole, fraction) = split_fraction(&q(10, 3)).unwrap();
    assert_eq!(whole, 3);
    assert_eq!(fraction_value(fraction.as_ref()).unwrap(), q(1, 3));
    for (numerator, denominator) in [
        (vec![], vec![1]),
        (vec![1], vec![]),
        (vec![2], vec![2]),
        (vec![2], vec![4]),
        (vec![1, 0], vec![2]),
    ] {
        assert!(
            fraction_value(Some(&RecipeFraction {
                numerator,
                denominator
            }))
            .is_err()
        );
    }
}

#[test]
fn ck519_level_attribution_floors_only_after_adding_job_shares() {
    assert_eq!(floor_fraction_sum(&[(1, 2), (1, 2)]), Some(1));
    assert_eq!(floor_fraction_sum(&[(1, 3), (1, 3)]), Some(0));
    assert_eq!(
        floor_fraction_sum(&[(u128::MAX - 1, u128::MAX), (u128::MAX - 2, u128::MAX - 1)]),
        Some(1)
    );
    assert_eq!(floor_fraction_sum(&[(1, 0)]), None);
}

#[test]
fn ck519_saved_worked_jobs_pay_each_pop_at_its_own_offer() {
    use ck_sim::Canonical;
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 2);
    place
        .trade
        .worked_days_millionths
        .insert((0, 0, "manager".into()), 10_000_000);
    place
        .trade
        .worked_days_millionths
        .insert((0, 1, "labourer".into()), 9_000_000);
    let offers = BTreeMap::from([("manager".into(), 155), ("labourer".into(), 62)]);
    let world = crate::fixtures::world(vec![place]);
    let restored = crate::EconomyState::from_bytes(&world.to_bytes().unwrap()).unwrap();
    for state in [&world, &restored] {
        let worked = &state.places[0].trade.worked_days_millionths;
        assert_eq!(worked_pay(worked, &offers, 0, 0, 31), Some(50));
        assert_eq!(worked_pay(worked, &offers, 0, 1, 31), Some(18));
    }
}

#[test]
fn estate_holds_keep_their_old_and_make_parts_through_debits_and_losses() {
    let first = split_hold(10, 6, 0, 0, 4).unwrap();
    assert_eq!(first, HoldSplit { old: 4, made: 0 });
    let second = split_hold(10, 6, 4, 0, 3).unwrap();
    assert_eq!(second, HoldSplit { old: 0, made: 3 });
    assert_eq!(
        debit_hold(first, 2),
        Some((HoldSplit { old: 2, made: 0 }, 0))
    );
    // After three old units arrive, a loss consumes unlocked stock before it reaches the holds.
    let mut holds = [first, second];
    retain_locked(&mut holds, 5).unwrap();
    assert_eq!(
        holds,
        [HoldSplit { old: 3, made: 0 }, HoldSplit { old: 0, made: 2 }]
    );
    let mut equal = [HoldSplit { old: 5, made: 0 }, HoldSplit { old: 0, made: 5 }];
    retain_locked(&mut equal, 9).unwrap();
    assert_eq!(
        equal,
        [HoldSplit { old: 5, made: 0 }, HoldSplit { old: 0, made: 4 }]
    );
    let before = equal;
    assert_eq!(retain_locked(&mut equal, 10), None);
    assert_eq!(equal, before);
}

#[test]
fn stock_draws_preserve_old_make_and_locked_sources() {
    // Forty old and thirty made: a creditor takes make first; an ordinary sale takes old first.
    assert_eq!(
        draw_unlocked(70, 30, 0, 0, 35, DrawSource::Creditor),
        Some((35, 0))
    );
    assert_eq!(
        draw_unlocked(70, 30, 0, 0, 20, DrawSource::Creditor),
        Some((50, 10))
    );
    assert_eq!(
        draw_unlocked(70, 30, 0, 0, 35, DrawSource::Ordinary),
        Some((35, 30))
    );
    // Four old locked and six made: a normal draw cannot take the locked old.
    assert_eq!(
        draw_unlocked(10, 6, 4, 0, 3, DrawSource::Ordinary),
        Some((7, 3))
    );
    assert_eq!(draw_unlocked(10, 6, 4, 0, 7, DrawSource::Ordinary), None);
    assert_eq!(draw_unlocked(10, 6, 0, 0, 7, DrawSource::Owner), None);
    assert_eq!(
        draw_unlocked(10, 6, 0, 2, 4, DrawSource::Owner),
        Some((6, 2))
    );
    assert_eq!(draw_unlocked(10, 6, 5, 0, 0, DrawSource::Ordinary), None);
}

#[test]
fn field_tools_do_not_create_a_building_fuel_reserve() {
    use crate::swap_tests::{add_building, good, own};
    let rules = crate::fixtures::rules();
    let mut place = crate::swap_tests::place(&rules, 1);
    let farm = add_building(&rules, &mut place, "farm", 1);
    own(&mut place, farm, 0, 1);
    let method = rules
        .buildings
        .iter()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods
        .iter()
        .position(|method| method.id == "mixed_farming")
        .unwrap();
    place.buildings[farm].units = 100;
    place.buildings[farm].method_levels[method] = 1;
    place.buildings[farm]
        .level_records
        .push(crate::tests::level(
            0,
            u32::try_from(method).unwrap(),
            Some("pasture"),
            13,
        ));
    let wood = good(&rules, "hardwood");
    place.buildings[farm].stock[wood] = 1;
    assert_eq!(
        crate::no_building_fuel_reserves(&rules, &place, &place.prices_milli)[farm][wood],
        0
    );
}

#[test]
fn a_part_that_does_not_fit_its_building_is_refused() {
    let part = |units, counts, carry, pop, worth| WorkersPart {
        foods: BTreeMap::from([(
            1,
            FoodPart {
                units,
                counts,
                carry,
            },
        )]),
        drawn: BTreeMap::from([(pop, worth)]),
        month_days: 30,
    };
    let store = [0, 5];
    assert!(part(5, 4, UNIT - 1, 1, 1).valid_for(&store, 2));
    for bad in [
        part(6, 4, 0, 1, 1),
        part(4, 5, 0, 1, 1),
        part(5, 4, UNIT, 1, 1),
        part(5, 4, 0, 2, 1),
        part(5, 4, 0, 1, 0),
    ] {
        assert!(!bad.valid_for(&store, 2), "{bad:?}");
    }
    assert!(!part(5, 4, 0, 1, 1).valid_for(&store[..1], 2));
    let mut no_month = part(5, 4, 0, 1, 1);
    no_month.month_days = 0;
    assert!(!no_month.valid_for(&store, 2));
    no_month.drawn.clear();
    assert!(no_month.valid_for(&store, 2));
    no_month.month_days = 27;
    assert!(!no_month.valid_for(&store, 2));
}
