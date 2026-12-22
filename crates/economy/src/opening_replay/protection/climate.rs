//! Always-valid climate segments (design §7.1(2)): the degree-hours of every replayed day.

use super::super::{DataError, Date, PlaceState, error};

/// The degree-hours of every day of `window`, in tenths, from the place's four degree-hour fields.
///
/// The twelve completed months are oldest first, so the slot of a month is its distance from the scenario start's month.
/// A month replayed whole carries its slot's total when it has as many days as the slot, and a share of it otherwise. The
/// start's own month is built from the part already counted this month and the remainder of the slot. A run's total is
/// then spread over its days by a floor rule, so the days of a run always sum to the run's total.
///
/// # Errors
/// Returns a data error when the place does not hold twelve months, or a day of `window` lies outside the year before the
/// scenario start.
pub fn climate_degree_hours(
    place: &PlaceState,
    start: Date,
    window: &[Date],
) -> Result<Vec<u64>, DataError> {
    if place.dh_months.len() != 12 || place.dh_month_days.len() != 12 {
        return Err(error("climate needs twelve months"));
    }
    let mut days = Vec::with_capacity(window.len());
    let mut first = 0;
    while first < window.len() {
        let (year, month) = (window[first].year, window[first].month);
        let run = window[first..]
            .iter()
            .take_while(|day| day.year == year && day.month == month)
            .count();
        let total = run_total(place, start, year, month, run)?;
        let length = run as u128;
        for k in 0..length {
            let day = (k + 1) * total / length - k * total / length;
            days.push(u64::try_from(day).map_err(|_| error("climate overflow"))?);
        }
        first += run;
    }
    Ok(days)
}

/// The degree-hours of one run of `length` days of a month.
fn run_total(
    place: &PlaceState,
    start: Date,
    year: u16,
    month: u8,
    length: usize,
) -> Result<u128, DataError> {
    let slot = (usize::from(month) + 12 - usize::from(start.month)) % 12;
    let slot_heat = u128::from(place.dh_months[slot]);
    let slot_days = u128::from(place.dh_month_days[slot]);
    let length = length as u128;
    let now = u128::from(place.dh_month_now);
    let counted = u128::from(place.dh_days_now);
    if month != start.month {
        return Ok(if length == slot_days {
            slot_heat
        } else {
            slot_heat * length / slot_days.max(1)
        });
    }
    if year == start.year {
        return Ok(if length == counted {
            now
        } else {
            slot_heat.min(
                now + slot_heat.saturating_sub(now) * length.saturating_sub(counted)
                    / slot_days.saturating_sub(counted).max(1),
            )
        });
    }
    if year + 1 == start.year {
        return Ok(
            slot_heat.saturating_sub(now) * length / slot_days.saturating_sub(counted).max(1)
        );
    }
    Err(error("replay day outside the year before the start"))
}
