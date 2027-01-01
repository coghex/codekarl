//! Look calendars and round trips of saved move records.

use crate::switching::*;
use ck_sim::Canonical;

fn day(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

#[test]
fn winter_endpoints_and_no_other_season_are_deterministic() {
    assert!(look_on_day(LookCadence::Winter, "winter", 61, day(768, 11, 1)).unwrap());
    assert!(look_on_day(LookCadence::Winter, "winter", 152, day(769, 1, 31)).unwrap());
    for month in 2..=10 {
        for date in 1..=crate::days_in_month(769, month).unwrap() {
            assert!(
                !look_on_day(LookCadence::Winter, "winter", 61, day(769, month, date)).unwrap()
            );
        }
    }
    assert_eq!(
        look_on_day(LookCadence::Winter, "winter", 61, day(768, 11, 1)),
        look_on_day(LookCadence::Winter, "winter", 61, day(768, 11, 1))
    );
}

#[test]
fn default_quarters_have_one_day_and_none_never_looks() {
    for quarter in 0..4 {
        let mut looks = 0;
        for month in (quarter * 3 + 1)..=(quarter * 3 + 3) {
            for date in 1..=crate::days_in_month(768, month).unwrap() {
                let date = day(768, month, date);
                looks +=
                    u32::from(look_on_day(LookCadence::Quarterly, "fixture", 3, date).unwrap());
                assert!(!look_on_day(LookCadence::None, "fixture", 3, date).unwrap());
            }
        }
        assert_eq!(looks, 1);
    }
}

#[test]
fn saved_plan_preserves_sources_grounds_and_record_version() {
    let plan = crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: 42,
        sources: vec![crate::PlannedSource {
            number: 1,
            method: 2,
            ground: Some("pasture".into()),
        }],
        target: 3,
        grounds: vec![Some("bog".into()), None],
        feeders: Vec::new(),
        downsize: None,
    };
    let mut bytes = Vec::new();
    plan.encode(&mut bytes).unwrap();
    let mut reader = ck_sim::Reader::new(&bytes);
    assert_eq!(crate::PlannedMove::decode(&mut reader).unwrap(), plan);
    reader.finish().unwrap();
}
