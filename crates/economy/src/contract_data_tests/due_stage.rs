//! Payment dates, due order, transfers, and arrears.

use super::*;

#[test]
fn schedule_end_date_and_elapsed_periods_follow_due_dates() {
    let nov_nine = date(767, 11, 9);
    let finite = Schedule::new(nov_nine, Period::Monthly, Some(84)).unwrap();
    assert_eq!(finite.end_date(date(763, 3, 1)), Some(date(770, 3, 1)));
    assert_eq!(finite.elapsed_periods(nov_nine, date(767, 12, 10)), 0);
    assert_eq!(finite.elapsed_periods(nov_nine, date(768, 1, 1)), 1);
    assert_eq!(finite.elapsed_periods(nov_nine, date(768, 1, 31)), 1);
    assert_eq!(finite.elapsed_periods(nov_nine, date(768, 2, 1)), 2);
    let open_ended = Schedule::new(nov_nine, Period::Monthly, None).unwrap();
    assert_eq!(open_ended.end_date(nov_nine), None);
    assert_eq!(open_ended.elapsed_periods(nov_nine, date(768, 2, 1)), 2);
}
