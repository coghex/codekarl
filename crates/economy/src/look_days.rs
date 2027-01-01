//! The days on which a building's work is looked at.

use crate::{
    DataError, Date, LookCadence, PlaceState, Rules, missing_data, staffed_production::definition,
};

/// Whether a building of this cadence looks on this day. The days of a place's buildings are spread.
///
/// # Errors
/// Returns an error if the date is invalid.
pub fn look_on_day(
    cadence: LookCadence,
    place_id: &str,
    building_index: usize,
    date: Date,
) -> Result<bool, DataError> {
    let (first, last) = match cadence {
        LookCadence::Winter if date.month >= 11 => (11, 12),
        LookCadence::Winter if date.month == 1 => (1, 1),
        LookCadence::None | LookCadence::Winter => return Ok(false),
        LookCadence::Quarterly => {
            if !(1..=12).contains(&date.month) {
                return Err(missing_data("look.date".into(), "invalid month"));
            }
            let first = ((date.month - 1) / 3) * 3 + 1;
            (first, first + 2)
        }
    };
    let length = |year, month| {
        crate::days_in_month(year, month)
            .map(u64::from)
            .map_err(|error| missing_data("look.date".into(), &error.to_string()))
    };
    let month_length = length(date.year, date.month)?;
    if date.day == 0 || u64::from(date.day) > month_length {
        return Err(missing_data("look.date".into(), "invalid day"));
    }
    let (offset, total) = if cadence == LookCadence::Winter {
        let offset = match date.month {
            11 => 0,
            12 => 30,
            1 => 61,
            _ => unreachable!(),
        };
        (offset + u64::from(date.day - 1), 92)
    } else {
        let mut before = 0;
        let mut total = 0;
        for month in first..=last {
            let days = length(date.year, month)?;
            total += days;
            if month < date.month {
                before += days;
            }
        }
        (before + u64::from(date.day - 1), total)
    };
    let key = format!("{place_id}/{building_index}")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    Ok(key % total == offset)
}

/// A place id that no other test uses, whose first building looks on this day: a test that fixes wants names its place with it,
/// so only its own look sees them.
///
/// # Panics
/// Panics at an invalid date.
#[cfg(any(test, feature = "test-fixtures"))]
#[expect(clippy::unwrap_used, reason = "only tests call it, with a valid date")]
pub fn own_look_place_id(prefix: &str, date: Date) -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    loop {
        let id = format!(
            "{prefix}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        if look_on_day(LookCadence::Winter, &id, 0, date).unwrap() {
            return id;
        }
    }
}

/// Which buildings of a place have their work weighed on `date`: on their own look day, and all of them on the first of a month.
///
/// # Errors
/// Returns an error for an invalid date.
pub fn weighed_today(
    rules: &Rules,
    place: &PlaceState,
    date: Date,
) -> Result<Vec<bool>, DataError> {
    place
        .buildings
        .iter()
        .enumerate()
        .map(|(index, building)| {
            let look = definition(rules, building)?.look;
            Ok(date.day == 1 || look_on_day(look, &place.id, index, date)?)
        })
        .collect()
}

/// Whether a building of `place` has its own look on `date`.
pub(crate) fn looks_today(
    rules: &Rules,
    place: &PlaceState,
    index: usize,
    date: Date,
) -> Result<bool, DataError> {
    let building = &place.buildings[index];
    Ok(!building.abandoned
        && look_on_day(definition(rules, building)?.look, &place.id, index, date)?)
}
