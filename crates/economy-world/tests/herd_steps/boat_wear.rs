//! Boats that wear by the day, through a save (CK-733).

use ck_economy::contracts::PlaceEstateLocks;
use ck_economy_consumption::boat_wear::{BoatWay, set_ways, validate};
use ck_economy_consumption::fixtures::boat_camp::{Camp, part};
use ck_economy_consumption::internal::boat_wear::settle;
use ck_economy_world::fixtures::good_at;
use ck_economy_world::fixtures::islands::boat;
use ck_sim::Date;
use ck_sim::exact_ratio::ExactRatio;

fn days(whole: u128) -> ExactRatio {
    ExactRatio::from(whole)
}

fn at(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

#[test]
fn a_loaded_balance_is_no_more_than_the_months_noons_allow() {
    let mut camp = Camp::new("currach", 1, false);
    let evening = |day| Date {
        hour: 13,
        ..at(768, 12, day)
    };
    camp.level(0).boat_wear.days = days(4_300);
    assert!(camp.loaded(evening(15)).is_ok());
    assert!(camp.loaded(at(768, 12, 15)).is_err(), "before that noon");
    camp.work(9);
    assert_eq!(camp.balance(0), days(4_309));
    assert!(camp.loaded(evening(16)).is_ok());
    camp.level(0).boat_wear.days = days(4_301);
    let refused = camp.loaded(evening(15)).unwrap_err();
    assert!(refused.contains("more days than there were"), "{refused}");
    // A fraction that no game reaches, though small, would outgrow the save of the day after.
    let long = ExactRatio::new(1.into(), (num_bigint::BigInt::from(1) << 16_383) + 1);
    camp.level(0).boat_wear.days = long;
    let refused = camp.loaded(evening(15)).unwrap_err();
    assert!(refused.contains("whole millionths"), "{refused}");
    camp.level(0).boat_wear.days = part(4_300 * 7 + 1, 7);
    assert!(camp.loaded(evening(15)).is_ok());
    camp.level(0).boat_wear.days = part(4_300 * 3 + 1, 3);
    assert!(camp.loaded(evening(15)).is_err());
    // Before the noon of a 1st the month before has not been settled.
    camp.level(0).boat_wear.days = days(4_444);
    assert!(camp.loaded(at(769, 1, 1)).is_ok());
    assert!(
        camp.loaded(Date {
            hour: 13,
            ..at(769, 1, 1)
        })
        .is_err()
    );
    camp.level(0).boat_wear.days = days(5_820);
    for month in 1..=12 {
        assert!(camp.loaded(at(769, month, 28)).is_err());
    }
    camp.level(0).paused = true;
    camp.level(0).boat_wear.days = days(4_444);
    assert!(camp.loaded(evening(2)).is_ok());
    camp.level(0).boat_wear.days = days(4_445);
    assert!(camp.loaded(evening(2)).is_err());
}

#[test]
fn a_barge_takes_hardwood_and_a_way_without_metres_nothing() {
    let mut camp = Camp::new("barge", 1, false);
    let way = Some(BoatWay {
        under_way: 0,
        cycle: 20_000,
    });
    // It keeps no balance: not of a day's work, and a save with a millionth is refused.
    camp.level(0).boat_wear.way = way;
    camp.work(10);
    assert_eq!(camp.balance(0), ExactRatio::ZERO);
    let now = at(769, 1, 5);
    assert_eq!(validate(&camp.rules, &camp.state, now), Ok(()));
    camp.level(0).boat_wear.days = part(1, 1_000_000);
    assert!(validate(&camp.rules, &camp.state, now).is_err());
    let barge = boat(&camp.rules, "barge");
    assert_eq!(camp.level(0).boat, barge);
    camp.level(0).boat_wear.days = days(4_000);
    let locks = PlaceEstateLocks::snapshot(&camp.state.places[0], &camp.state.contracts).unwrap();
    let wood = good_at(&camp.rules, "hardwood");
    camp.stock("hardwood", 5);
    let mut taken = vec![0; camp.rules.goods.len()];
    settle(&camp.rules, &mut camp.state.places[0], &locks, &mut taken).unwrap();
    assert_eq!((camp.held("hardwood"), taken[wood]), (5, 0));
    set_ways(&camp.rules, &camp.lands, &mut camp.state).unwrap();
    // Four loads for 4,000 staffed days: each is due after 720 x 10 x 31,667 / (24 x 11,667).
    settle(&camp.rules, &mut camp.state.places[0], &locks, &mut taken).unwrap();
    let due = part(720 * 10 * 31_667, 24 * 11_667);
    let paid = (days(4_000) / &due).floor();
    assert_eq!(camp.balance(0), days(4_000) - &paid * &due);
    assert_eq!(days(taken[wood].into()), paid);
    assert_eq!(camp.held("hardwood") + taken[wood], 5);
}
