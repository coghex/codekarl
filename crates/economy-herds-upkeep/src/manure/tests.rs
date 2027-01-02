//! Tests for manure: its rates, gathering, drying, burning and trade (CK-739).

use super::*;

#[test]
fn a_year_of_days_gives_the_whole_yearly_rate_in_either_year() {
    // A hundred cattle at full care.
    for days in [365, 366] {
        let mut drying = Drying::default();
        let mut bundles = 0;
        for day in 0..days + 14 {
            let parts = if day < days {
                day_parts(900_000, days).unwrap()
            } else {
                0
            };
            bundles += drying.advance(parts).unwrap();
        }
        assert_eq!(bundles, 900);
        assert!(drying.is_empty(), "nothing is left over");
    }
    assert!(day_parts(900_000, 360).is_err());
}
