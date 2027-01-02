//! Payment due dates, recurring periods, and fractional term carries.

use super::{Canonical, CanonicalError, Date, GameTime, Reader};

/// First monthly payment: the first 1st at least a month after the start.
/// Returns `None` for an invalid date or a date beyond the calendar.
#[must_use]
pub fn first_monthly_due(start: Date) -> Option<Date> {
    GameTime::from_date(start).ok()?;
    let months = u32::from(start.year).checked_mul(12)?
        + u32::from(start.month - 1)
        + if start.day == 1 { 1 } else { 2 };
    let year = u16::try_from(months / 12).ok()?;
    let month = u8::try_from(months % 12 + 1).ok()?;
    let due = Date {
        year,
        month,
        day: 1,
        hour: 12,
    };
    GameTime::from_date(due).ok()?;
    Some(due)
}

/// The next monthly payment after a valid due date on the first.
#[must_use]
pub fn next_monthly_due(due: Date) -> Option<Date> {
    if due.day != 1 {
        return None;
    }
    first_monthly_due(due)
}

/// The recurrence of a term payment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Period {
    /// Each first of the month, with the first date at least a month after signing.
    Monthly,
    /// A positive number of days between payments.
    Days(u16),
}

impl Canonical for Period {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        match self {
            Self::Monthly => 0_u8.encode(out),
            Self::Days(days) => {
                1_u8.encode(out)?;
                days.encode(out)
            }
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        match u8::decode(input)? {
            0 => Ok(Self::Monthly),
            1 => {
                let days = u16::decode(input)?;
                if days == 0 {
                    return Err(CanonicalError::BadTag {
                        ty: "contract period days",
                        tag: 0,
                    });
                }
                Ok(Self::Days(days))
            }
            tag => Err(CanonicalError::BadTag {
                ty: "contract period",
                tag,
            }),
        }
    }
}

/// A contract's persisted next due day and number of periods already paid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    period: Period,
    next: Option<u64>,
    pub(super) paid: u32,
    pub(super) duration: Option<u32>,
}

impl Schedule {
    /// Returns the number of scheduled periods already paid for tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub(crate) const fn test_paid(&self) -> u32 {
        self.paid
    }
}

fn next_period(period: Period, date: Date, first: bool) -> Option<Date> {
    match period {
        Period::Monthly if first => first_monthly_due(date),
        Period::Monthly => next_monthly_due(date),
        Period::Days(0) => None,
        Period::Days(days) => {
            let start = GameTime::from_date(Date { hour: 12, ..date }).ok()?.hours();
            GameTime::from_hours(start.checked_add(u64::from(days) * 24)?)
                .date()
                .ok()
        }
    }
}

impl Schedule {
    /// Start a schedule with a finite positive duration or no duration limit.
    #[must_use]
    pub fn new(start: Date, period: Period, duration: Option<u32>) -> Option<Self> {
        if duration == Some(0) {
            return None;
        }
        let next = GameTime::from_date(next_period(period, start, true)?)
            .ok()?
            .hours();
        Some(Self {
            period,
            next: Some(next),
            paid: 0,
            duration,
        })
    }

    /// Payment recurrence of this schedule.
    #[must_use]
    pub const fn period(&self) -> Period {
        self.period
    }

    /// Finite period count, or `None` when open-ended.
    #[must_use]
    pub const fn duration(&self) -> Option<u32> {
        self.duration
    }

    /// Last due date for a finite schedule started on `start`, or `None` when open-ended.
    #[must_use]
    pub fn end_date(&self, start: Date) -> Option<Date> {
        let duration = self.duration?;
        match self.period {
            Period::Monthly => {
                let first = first_monthly_due(start)?;
                let months = u32::from(first.year)
                    .checked_mul(12)?
                    .checked_add(u32::from(first.month - 1))?
                    .checked_add(duration - 1)?;
                let date = Date {
                    year: u16::try_from(months / 12).ok()?,
                    month: u8::try_from(months % 12 + 1).ok()?,
                    day: 1,
                    hour: 12,
                };
                GameTime::from_date(date).ok()?;
                Some(date)
            }
            Period::Days(0) => None,
            Period::Days(days) => {
                let start_hours = GameTime::from_date(Date { hour: 12, ..start })
                    .ok()?
                    .hours();
                let step = u64::from(days).checked_mul(24)?;
                let total = u64::from(duration).checked_mul(step)?;
                GameTime::from_hours(start_hours.checked_add(total)?)
                    .date()
                    .ok()
            }
        }
    }

    /// Due dates passed up to and including `today` for a schedule started on `start`.
    #[must_use]
    pub fn elapsed_periods(&self, start: Date, today: Date) -> u32 {
        let count = match self.period {
            Period::Monthly => {
                let Some(first) = first_monthly_due(start) else {
                    return 0;
                };
                if (today.year, today.month, today.day) < (first.year, first.month, first.day) {
                    0
                } else {
                    let first_serial = u32::from(first.year) * 12 + u32::from(first.month - 1);
                    let today_serial = u32::from(today.year) * 12 + u32::from(today.month - 1);
                    today_serial.saturating_sub(first_serial).saturating_add(1)
                }
            }
            Period::Days(0) => return 0,
            Period::Days(days) => {
                let Ok(start_hours) =
                    GameTime::from_date(Date { hour: 12, ..start }).map(GameTime::hours)
                else {
                    return 0;
                };
                let Ok(today_hours) =
                    GameTime::from_date(Date { hour: 12, ..today }).map(GameTime::hours)
                else {
                    return 0;
                };
                let step = u64::from(days) * 24;
                let Some(first_hours) = start_hours.checked_add(step) else {
                    return 0;
                };
                if today_hours < first_hours {
                    0
                } else {
                    u32::try_from((today_hours - first_hours) / step + 1).unwrap_or(u32::MAX)
                }
            }
        };
        self.duration.map_or(count, |limit| count.min(limit))
    }

    /// Number of periods paid, including the last one if the schedule has ended.
    #[must_use]
    pub const fn periods_paid(&self) -> u32 {
        self.paid
    }

    /// Next due date, or `None` once the last period has fallen due.
    #[must_use]
    pub fn next_due_date(&self) -> Option<Date> {
        self.next
            .and_then(|hour| GameTime::from_hours(hour).date().ok())
    }

    /// Return whether this due payment is the last, advancing only on its due day.
    ///
    /// # Errors
    /// Refuses overflow or a next due date beyond the calendar without changing the schedule.
    pub fn take_due(&mut self, today: Date) -> Result<Option<bool>, &'static str> {
        let now = GameTime::from_date(Date { hour: 12, ..today })
            .map_err(|_| "invalid contract day")?
            .hours();
        if self.next != Some(now) {
            return Ok(None);
        }
        let paid = self.paid.checked_add(1).ok_or("contract period overflow")?;
        let last = self.duration == Some(paid);
        let next = if last {
            None
        } else {
            let date = next_period(self.period, today, false)
                .ok_or("contract due date outside calendar")?;
            Some(
                GameTime::from_date(date)
                    .map_err(|_| "contract due date outside calendar")?
                    .hours(),
            )
        };
        self.paid = paid;
        self.next = next;
        Ok(Some(last))
    }
}

impl Canonical for Schedule {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.period.encode(out)?;
        self.next.encode(out)?;
        self.paid.encode(out)?;
        self.duration.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let period = Period::decode(input)?;
        let next = Option::<u64>::decode(input)?;
        let paid = u32::decode(input)?;
        let duration = Option::<u32>::decode(input)?;
        let valid_due = next.is_none_or(|hour| {
            GameTime::from_hours(hour)
                .date()
                .is_ok_and(|day| day.hour == 12 && (period != Period::Monthly || day.day == 1))
        });
        let valid_term = match duration {
            Some(total) => total > 0 && paid <= total && (next.is_none() == (paid == total)),
            None => next.is_some(),
        };
        if !valid_due || !valid_term {
            return Err(CanonicalError::BadTag {
                ty: "contract schedule",
                tag: u8::MAX,
            });
        }
        Ok(Self {
            period,
            next,
            paid,
            duration,
        })
    }
}

/// Saved recurring-payment remainder in billionths of a good unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TermCarry {
    pub(super) remainder_billionths: u32,
}

impl TermCarry {
    /// Current fractional remainder in billionths of a good unit.
    #[must_use]
    pub const fn remainder_billionths(self) -> u32 {
        self.remainder_billionths
    }

    /// Accrue a base in millionths at a per-mille rate; return whole units, rounding the last period once, half up.
    /// Returns `None` on arithmetic overflow.
    pub fn accrue(&mut self, base_millionths: u128, rate_pm: u16, last: bool) -> Option<u64> {
        let small = base_millionths
            .checked_mul(u128::from(rate_pm))
            .and_then(|value| value.checked_add(u128::from(self.remainder_billionths)));
        let (whole, remainder) = if let Some(total) = small {
            (
                total / 1_000_000_000,
                u32::try_from(total % 1_000_000_000).ok()?,
            )
        } else {
            let total = num_bigint::BigUint::from(base_millionths)
                * num_bigint::BigUint::from(rate_pm)
                + num_bigint::BigUint::from(self.remainder_billionths);
            (
                u128::try_from(&total / 1_000_000_000_u32).ok()?,
                u32::try_from(total % 1_000_000_000_u32).ok()?,
            )
        };
        let payment =
            u64::try_from(whole.checked_add(u128::from(last && remainder >= 500_000_000))?).ok()?;
        self.remainder_billionths = if last { 0 } else { remainder };
        Some(payment)
    }
}

impl Canonical for TermCarry {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.remainder_billionths.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let remainder_billionths = u32::decode(input)?;
        if remainder_billionths >= 1_000_000_000 {
            return Err(CanonicalError::BadTag {
                ty: "contract term carry",
                tag: u8::MAX,
            });
        }
        Ok(Self {
            remainder_billionths,
        })
    }
}
