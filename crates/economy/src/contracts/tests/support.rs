//! The noon date fixture shared by contract tests.

use super::Date;

pub(super) fn date(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}
