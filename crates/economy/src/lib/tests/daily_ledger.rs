//! Tests for daily ledger.

use super::*;

#[test]
fn place_counter_rollover_values_goods_at_the_updated_local_price() {
    let mut counters = CounterBuckets::for_place(1);
    counters.current.produced[0] = 12;
    counters.current.used_by_pops[0] = 2;
    counters.current.lost[0] = 3;

    roll_counter_month(&mut counters, Some(&[96_500])).unwrap();

    assert!(counters.closed);
    assert_eq!(counters.last.produced, [12]);
    assert_eq!(counters.last.produced_value_milli, [1_158_000]);
    assert_eq!(counters.last.used_by_pops, [2]);
    assert_eq!(counters.last.used_by_pops_value_milli, [193_000]);
    assert_eq!(counters.last.lost, [3]);
    assert_eq!(counters.current, MonthlyCounters::for_goods(1));
}
