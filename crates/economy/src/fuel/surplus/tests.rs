//! CK-757: a building's surplus fuel covers what the homes need until the fuel is made again.

use super::*;
use crate::fixtures::noon as date;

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
        runs_of(
            &SurplusDay {
                origin: Origin::Raw,
                date,
                anchor,
                degree_hours: &heat,
                days: &days,
            },
            left,
        )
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
