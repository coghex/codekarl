//! Tests for seasonal levels.

use super::*;

#[test]
fn paused_level_state_round_trips() {
    let mut record = level(0, 0, Some("pasture"), 13);
    record.paused = true;
    let mut bytes = Vec::new();
    encode_level_records(&[record.clone()], &mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    assert_eq!(decode_level_records(&mut reader).unwrap(), vec![record]);
    reader.finish().unwrap();
}

#[test]
fn level_upkeep_year_round_trips_with_scheduled_baseline() {
    let mut record = level(0, 0, Some("pasture"), 13);
    record.upkeep_year.insert(
        "tools".into(),
        upkeep::YearToDate {
            worker_days_micro: 310_000_000,
            scheduled_milli: 85,
            ..Default::default()
        },
    );
    let mut bytes = Vec::new();
    encode_level_records(&[record.clone()], &mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    assert_eq!(decode_level_records(&mut reader).unwrap(), vec![record]);
    reader.finish().unwrap();
}

#[test]
fn unpaid_accounts_round_trip_without_a_fixed_integer_limit() {
    let mut record = level(0, 0, Some("pasture"), 13);
    let amount = bigint::Big::new(u128::MAX).add(&bigint::Big::new(1));
    record.unpaid_work.insert("oats".into(), amount);
    let mut bytes = Vec::new();
    encode_level_records(&[record.clone()], &mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    assert_eq!(decode_level_records(&mut reader).unwrap(), vec![record]);
    reader.finish().unwrap();
}
