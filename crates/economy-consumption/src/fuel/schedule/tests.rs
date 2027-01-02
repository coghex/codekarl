//! CK-760: where a day lies in a season.

use super::*;
use ck_economy::fixtures::{noon as date, shipped};

#[test]
fn a_day_knows_when_its_season_opened_and_what_is_still_due() {
    let rules = shipped();
    let felling = &rules.seasons["hardwood"];
    let november = |year| date(year, 11, 1);
    for (day, opened, gone, (part, whole)) in [
        (date(769, 11, 1), november(769), 0, (119, 120)),
        // Half the year's wood is due in January and February, and 30 days of 31 in December.
        (date(769, 12, 1), november(769), 30, (92, 124)),
        (date(770, 2, 28), november(769), 119, (0, 1)),
        (date(768, 2, 28), november(767), 119, (1, 116)),
        (date(768, 2, 29), november(767), 120, (0, 1)),
    ] {
        let found = season_day(felling, day).unwrap().unwrap();
        assert_eq!((found.opened, found.gone), (opened, gone));
        assert_eq!(found.due.0 * whole, found.due.1 * part, "{day:?}");
    }
    assert_eq!(season_day(felling, date(769, 10, 31)).unwrap(), None);
    assert_eq!(season_day(&[83; 12], date(769, 12, 1)).unwrap(), None);
}
