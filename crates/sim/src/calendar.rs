//! Game time and the Julian calendar, in exact integer arithmetic.

use std::{error::Error, fmt};

/// The first year the calendar represents.
pub const FIRST_YEAR: u16 = 1;

/// The last year the calendar represents.
pub const LAST_YEAR: u16 = 9999;

const HOURS_PER_DAY: u64 = 24;
const DAYS_PER_COMMON_YEAR: u64 = 365;
/// Three common years and one leap year: the Julian leap year is every fourth year, so the cycle repeats exactly.
const DAYS_PER_CYCLE: u64 = 4 * DAYS_PER_COMMON_YEAR + 1;
const COMMON_MONTH_LENGTHS: [u8; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const COMMON_MONTH_START: [u16; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];

#[expect(
    clippy::cast_possible_truncation,
    reason = "Month indices 1..=12 and day-of-year indices 0..=365 fit in u8 and usize."
)]
const fn build_month_day_table<const DAYS: usize>(leap: bool) -> [(u8, u8); DAYS] {
    let mut table = [(0_u8, 0_u8); DAYS];
    let mut doy = 0_usize;
    let mut month = 0_usize;
    while month < 12 {
        let len = COMMON_MONTH_LENGTHS[month] as usize + if leap && month == 1 { 1 } else { 0 };
        let mut day = 1_u8;
        while (day as usize) <= len {
            table[doy] = ((month + 1) as u8, day);
            doy += 1;
            day += 1;
        }
        month += 1;
    }
    table
}

const COMMON_MONTH_DAY: [(u8, u8); 365] = build_month_day_table(false);
const LEAP_MONTH_DAY: [(u8, u8); 366] = build_month_day_table(true);
const END_OF_CALENDAR: u64 =
    ((LAST_YEAR as u64) * DAYS_PER_COMMON_YEAR + (LAST_YEAR as u64) / 4) * HOURS_PER_DAY;

/// A count of hours since 0001-01-01 00:00 in the Julian calendar; tick `n` is the hour starting at `GameTime(n)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GameTime(u64);

/// A calendar date and hour. Years run from 1 to 9999, months from 1 to 12 and hours from 0 to 23.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    /// The year, 1 to 9999.
    pub year: u16,
    /// The month, 1 to 12.
    pub month: u8,
    /// The day of the month, from 1 to the month's length.
    pub day: u8,
    /// The hour of the day, 0 to 23.
    pub hour: u8,
}

/// Why a date or a time cannot be converted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarError {
    /// The year is outside 1 to 9999.
    YearOutOfRange {
        /// The refused year.
        year: u16,
    },
    /// The month is outside 1 to 12.
    MonthOutOfRange {
        /// The refused month.
        month: u8,
    },
    /// The day does not exist in that month of that year, for example 769-02-29.
    DayOutOfRange {
        /// The year of the refused date.
        year: u16,
        /// The month of the refused date.
        month: u8,
        /// The refused day.
        day: u8,
    },
    /// The hour is outside 0 to 23.
    HourOutOfRange {
        /// The refused hour.
        hour: u8,
    },
    /// The hour count lies after the last representable hour, 9999-12-31 23:00.
    TimeOutOfRange {
        /// The refused count of hours.
        hours: u64,
    },
}

impl fmt::Display for CalendarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::YearOutOfRange { year } => {
                write!(f, "year {year} is outside {FIRST_YEAR} to {LAST_YEAR}")
            }
            Self::MonthOutOfRange { month } => write!(f, "month {month} is outside 1 to 12"),
            Self::DayOutOfRange { year, month, day } => {
                write!(f, "day {day} does not exist in {year:04}-{month:02}")
            }
            Self::HourOutOfRange { hour } => write!(f, "hour {hour} is outside 0 to 23"),
            Self::TimeOutOfRange { hours } => {
                write!(
                    f,
                    "{hours} hours is after the last calendar hour, 9999-12-31 23:00"
                )
            }
        }
    }
}

impl Error for CalendarError {}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02} {:02}:00",
            self.year, self.month, self.day, self.hour
        )
    }
}

/// Whether `year` is a Julian leap year: every year divisible by 4.
#[must_use]
pub const fn is_leap_year(year: u16) -> bool {
    year.is_multiple_of(4)
}

/// The number of days in `month` of `year`.
///
/// # Errors
/// Returns [`CalendarError::YearOutOfRange`] or [`CalendarError::MonthOutOfRange`] for a year or month the calendar
/// does not have.
pub fn days_in_month(year: u16, month: u8) -> Result<u8, CalendarError> {
    check_year(year)?;
    let index = usize::from(month)
        .checked_sub(1)
        .ok_or(CalendarError::MonthOutOfRange { month })?;
    let common = *COMMON_MONTH_LENGTHS
        .get(index)
        .ok_or(CalendarError::MonthOutOfRange { month })?;
    Ok(if month == 2 && is_leap_year(year) {
        common + 1
    } else {
        common
    })
}

const fn check_year(year: u16) -> Result<(), CalendarError> {
    if year < FIRST_YEAR || year > LAST_YEAR {
        Err(CalendarError::YearOutOfRange { year })
    } else {
        Ok(())
    }
}

/// The days from 0001-01-01 to the first day of `year`.
#[inline]
const fn days_before_year(year: u16) -> u64 {
    let elapsed = (year as u64) - 1;
    elapsed * DAYS_PER_COMMON_YEAR + elapsed / 4
}

impl GameTime {
    /// The time `hours` hours after 0001-01-01 00:00.
    #[must_use]
    pub const fn from_hours(hours: u64) -> Self {
        Self(hours)
    }

    /// The hours since 0001-01-01 00:00.
    #[must_use]
    pub const fn hours(self) -> u64 {
        self.0
    }

    /// The time one hour later.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    /// The time of `date`.
    ///
    /// # Errors
    /// Refuses a date outside the calendar or one that does not exist, such as 769-02-29, with the part that is wrong.
    pub fn from_date(date: Date) -> Result<Self, CalendarError> {
        let Date {
            year,
            month,
            day,
            hour,
        } = date;
        let length = days_in_month(year, month)?;
        if day == 0 || day > length {
            return Err(CalendarError::DayOutOfRange { year, month, day });
        }
        if hour >= 24 {
            return Err(CalendarError::HourOutOfRange { hour });
        }
        let mut days =
            days_before_year(year) + u64::from(COMMON_MONTH_START[usize::from(month - 1)]);
        if month > 2 && is_leap_year(year) {
            days += 1;
        }
        days += u64::from(day) - 1;
        Ok(Self(days * HOURS_PER_DAY + u64::from(hour)))
    }

    /// The date and hour of this time.
    ///
    /// # Errors
    /// Returns [`CalendarError::TimeOutOfRange`] after 9999-12-31 23:00.
    #[inline]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Values are bounded by END_OF_CALENDAR: hour < 24, day_of_year < 366, year <= 9999."
    )]
    pub fn date(self) -> Result<Date, CalendarError> {
        if self.0 >= END_OF_CALENDAR {
            return Err(CalendarError::TimeOutOfRange { hours: self.0 });
        }
        let days = self.0 / HOURS_PER_DAY;
        let hour = (self.0 - days * HOURS_PER_DAY) as u8;
        // The leap day is the last day of each four-year cycle, so the fourth year of a cycle is the long one.
        let cycle = days / DAYS_PER_CYCLE;
        let in_cycle = days - cycle * DAYS_PER_CYCLE;
        let year_in_cycle = (in_cycle / DAYS_PER_COMMON_YEAR).min(3);
        let day_of_year = (in_cycle - year_in_cycle * DAYS_PER_COMMON_YEAR) as usize;
        let year = (1 + cycle * 4 + year_in_cycle) as u16;
        let (month, day) = if year_in_cycle == 3 {
            LEAP_MONTH_DAY[day_of_year]
        } else {
            COMMON_MONTH_DAY[day_of_year]
        };
        Ok(Date {
            year,
            month,
            day,
            hour,
        })
    }
}

#[cfg(test)]
mod lookup_tests {
    use super::{DAYS_PER_COMMON_YEAR, Date, GameTime, LAST_YEAR, days_in_month};

    #[test]
    fn date_lookup_tables_match_day_walk_across_leap_cycles_and_calendar_end() {
        for start_year in [1_u16, 768, 9996] {
            for year in start_year..=(start_year + 3).min(LAST_YEAR) {
                for month in 1..=12_u8 {
                    let len = days_in_month(year, month).expect("valid month");
                    for day in 1..=len {
                        let date = Date {
                            year,
                            month,
                            day,
                            hour: 13,
                        };
                        let time = GameTime::from_date(date).expect("valid date");
                        assert_eq!(time.date().expect("round-trip"), date);
                    }
                }
            }
        }
        let last = GameTime::from_date(Date {
            year: LAST_YEAR,
            month: 12,
            day: 31,
            hour: 23,
        })
        .expect("last valid hour");
        assert!(last.date().is_ok());
        assert!(last.next().date().is_err());
        assert_eq!(DAYS_PER_COMMON_YEAR, 365);
    }
}
