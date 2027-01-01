//! Historical dates, including the private non-leap year zero.

use super::{DataError, Date, error};

pub(super) fn month_days(year: u16, month: u8) -> u8 {
    ck_sim::days_in_month(year.max(1), month).expect("valid replay month")
}

pub(super) fn year_days(year: u16) -> u64 {
    if year != 0 && ck_sim::is_leap_year(year) {
        366
    } else {
        365
    }
}

fn next(mut date: Date) -> Date {
    if date.day < month_days(date.year, date.month) {
        date.day += 1;
    } else {
        date.day = 1;
        if date.month == 12 {
            date.year += 1;
            date.month = 1;
        } else {
            date.month += 1;
        }
    }
    date
}

/// The days of the calendar year before `start`, in their order.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn window(start: Date) -> Result<Vec<Date>, DataError> {
    let days = ck_sim::days_in_month(start.year, start.month)
        .map_err(|_| error("invalid scenario start date"))?;
    if start.day == 0 || start.day > days || start.hour > 23 {
        return Err(error("invalid scenario start date"));
    }
    let mut first = Date {
        year: start.year - 1,
        month: start.month,
        day: start.day.min(month_days(start.year - 1, start.month)),
        hour: 0,
    };
    let mut end = Date { hour: 0, ..start };
    if start.hour > 12 {
        first = next(first);
        end = next(end);
    }
    let mut days = Vec::new();
    while first < end {
        days.push(first);
        first = next(first);
    }
    Ok(days)
}
