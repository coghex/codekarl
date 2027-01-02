//! The monthly natural herd step, shared by payday and projections.

use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

use crate::{DataError, missing_data};

/// The parts of one birth and of one death that the monthly step carries on.
pub const BIRTH: u64 = 1_000_000_000_000;
/// The parts of one death that the monthly step carries on.
pub const DEATH: u64 = 12_000;

/// A month of one herd: its animals, their room and rates, the care they get, and what last month's birth and death left over.
pub struct Step<'a> {
    /// The animals at the start.
    pub heads: u64,
    /// The animals that the levels have room for.
    pub room: u64,
    /// The number of animals above which none is born.
    pub soft_limit: u64,
    /// Births in a year for each thousand animals.
    pub births_pm_year: u64,
    /// Deaths in a year for each thousand animals.
    pub deaths_pm_year: u64,
    /// What the grazing leaves of the births, in thousandths.
    pub grazing_pm: u64,
    /// The month's part of the year's births, in thousandths.
    pub birth_season_pm: u64,
    /// What the herders' care leaves of the births.
    pub care: &'a ExactRatio,
    /// What the animals' condition leaves of the births, in thousandths (CK-886).
    pub condition_pm: u64,
    /// The part of one birth left over from last month.
    pub birth_carry: u64,
    /// The part of one death left over from last month.
    pub death_carry: u64,
}

/// What a month leaves of a herd, and its births and deaths.
#[derive(Debug, PartialEq, Eq)]
pub struct ResultStep {
    /// The animals at the end.
    pub heads: u64,
    /// The animals born.
    pub births: u64,
    /// All that died.
    pub deaths: u64,
    /// Those that died at the yearly rate.
    pub natural_deaths: u64,
    /// Those that died because the herd had grown past twice its room.
    pub cap_deaths: u64,
    /// The part of one birth left over.
    pub birth_carry: u64,
    /// The part of one death left over.
    pub death_carry: u64,
}

/// Work out the births and the deaths of one month of a herd.
///
/// # Errors
/// Returns an error for invalid care or remainders, or on overflow.
pub fn step(input: &Step<'_>) -> Result<ResultStep, DataError> {
    let zero = ExactRatio::ZERO;
    if input.birth_carry >= BIRTH || input.death_carry >= DEATH || input.care < &zero {
        return Err(missing_data("herds.step".into(), "invalid carry or care"));
    }
    let birth_heads = if input.room == 0 || input.heads > input.soft_limit {
        0
    } else {
        input.heads
    };
    let birth_base = BigInt::from(birth_heads)
        * BigInt::from(input.births_pm_year)
        * BigInt::from(input.grazing_pm)
        * BigInt::from(input.birth_season_pm)
        * BigInt::from(input.condition_pm);
    let birth_num = (ExactRatio::from_integer(birth_base) * input.care).to_integer()
        + BigInt::from(input.birth_carry);
    let birth_num = u128::try_from(birth_num)
        .map_err(|_| missing_data("herds.births".into(), "birth numerator overflow"))?;
    let births = u64::try_from(birth_num / 1_000_000_000_000)
        .map_err(|_| missing_data("herds.births".into(), "birth count overflow"))?;
    let birth_carry = (birth_num % 1_000_000_000_000) as u64;
    let rate = u128::from(input.deaths_pm_year) + if input.room == 0 { 1000 } else { 0 };
    let death_num = u128::from(input.heads)
        .checked_mul(rate)
        .and_then(|value| value.checked_add(u128::from(input.death_carry)))
        .ok_or_else(|| missing_data("herds.deaths".into(), "death numerator overflow"))?;
    let natural_deaths = u64::try_from((death_num / 12_000).min(u128::from(input.heads)))
        .map_err(|_| missing_data("herds.deaths".into(), "death count overflow"))?;
    let death_carry = (death_num % 12_000) as u64;
    let after_natural = input
        .heads
        .checked_add(births)
        .ok_or_else(|| missing_data("herds.step".into(), "head count overflow"))?
        - natural_deaths;
    let cap_deaths = if input.room == 0 {
        0
    } else {
        after_natural.saturating_sub(
            input
                .room
                .checked_mul(2)
                .ok_or_else(|| missing_data("herds.step".into(), "hard cap overflow"))?,
        )
    };
    let heads = after_natural - cap_deaths;
    // A herd that is gone leaves nothing to the next one.
    let (birth_carry, death_carry) = if heads == 0 {
        (0, 0)
    } else {
        (birth_carry, death_carry)
    };
    Ok(ResultStep {
        heads,
        births,
        deaths: natural_deaths
            .checked_add(cap_deaths)
            .ok_or_else(|| missing_data("herds.step".into(), "death count overflow"))?,
        natural_deaths,
        cap_deaths,
        birth_carry,
        death_carry,
    })
}

/// The fleece carried by `leaving` heads from a herd or hold.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
///
/// # Panics
/// Never: a share is no more than the whole.
pub fn fleece_share(total: u64, heads: u64, leaving: u64) -> Result<u64, DataError> {
    if leaving > heads
        || (heads == 0 && total != 0)
        || u128::from(total) > u128::from(heads) * 12_000
    {
        return Err(missing_data(
            "herds.fleece".into(),
            "invalid fleece or head count",
        ));
    }
    if heads == 0 {
        return Ok(0);
    }
    Ok(
        u64::try_from(u128::from(total) * u128::from(leaving) / u128::from(heads))
            .expect("share fits"),
    )
}

/// The fleece that `heads` sheep carry at the start, grown since the end of the shearing season in `months`.
///
/// # Errors
/// Returns an error for a month outside the year or an overflow.
///
/// # Panics
/// Panics for an input that the rules do not allow.
pub fn opening_fleece(heads: u64, start_month: u8, months: &[u8]) -> Result<u64, DataError> {
    if months.is_empty() {
        return Ok(0);
    }
    if !(1..=12).contains(&start_month) || months.iter().any(|month| !(1..=12).contains(month)) {
        return Err(missing_data("herds.fleece".into(), "invalid month"));
    }
    let end = *months.last().expect("nonempty season");
    let elapsed = (u16::from(start_month) + 12 - u16::from(end) - 1) % 12;
    heads
        .checked_mul(u64::from(elapsed) * 1000)
        .ok_or_else(|| missing_data("herds.fleece".into(), "opening fleece overflow"))
}

/// Lose the fleece of dead heads and grow the surviving flock's fleece.
///
/// # Errors
/// Returns an error if the fleece does not fit the heads, or on overflow.
pub fn grow_fleece(
    total: u64,
    old_heads: u64,
    result: &ResultStep,
    room: u64,
    grazing_pm: u64,
    care: &ExactRatio,
) -> Result<u64, DataError> {
    let before_deaths = old_heads
        .checked_add(result.births)
        .ok_or_else(|| missing_data("herds.fleece".into(), "heads overflow"))?;
    let retained = total - fleece_share(total, before_deaths, result.deaths)?;
    if result.heads == 0 {
        return Ok(0);
    }
    let overstock =
        ExactRatio::from_signed(i128::from(room.min(result.heads)), i128::from(result.heads));
    let growth = (ExactRatio::from_integer(BigInt::from(result.heads) * BigInt::from(grazing_pm))
        * care
        * overstock)
        .to_integer();
    let growth = u128::try_from(growth)
        .map_err(|_| missing_data("herds.fleece".into(), "growth overflow"))?;
    let cap = u128::from(result.heads) * 12_000;
    u64::try_from((u128::from(retained) + growth).min(cap))
        .map_err(|_| missing_data("herds.fleece".into(), "fleece overflow"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_breeds_but_no_room_keeps_survivors_and_adds_die_off() {
        let care = ExactRatio::ONE;
        let input = Step {
            heads: 25,
            room: 25,
            soft_limit: 25,
            births_pm_year: 500,
            deaths_pm_year: 80,
            grazing_pm: 1000,
            birth_season_pm: 233,
            care: &care,
            condition_pm: 1000,
            birth_carry: 0,
            death_carry: 0,
        };
        let result = step(&input).unwrap();
        assert_eq!((result.births, result.heads), (2, 27));
        let weak = Step {
            heads: 100,
            room: 100,
            soft_limit: 100,
            condition_pm: 250,
            ..input
        };
        let result = step(&weak).unwrap();
        assert_eq!((result.births, result.birth_carry), (2, 912_500_000_000));
        let roomless = Step {
            heads: 12,
            room: 0,
            soft_limit: 0,
            ..input
        };
        let result = step(&roomless).unwrap();
        assert_eq!((result.births, result.deaths, result.heads), (0, 1, 11));
        assert_eq!(result.death_carry, 960);
    }

    #[test]
    fn fleece_grows_to_a_full_clip_and_leaving_heads_take_their_share() {
        let care = ExactRatio::ONE;
        let flock = ResultStep {
            heads: 100,
            births: 0,
            deaths: 0,
            natural_deaths: 0,
            cap_deaths: 0,
            birth_carry: 0,
            death_carry: 0,
        };
        let mut fleece = 0;
        for _ in 0..12 {
            fleece = grow_fleece(fleece, 100, &flock, 100, 1000, &care).unwrap();
        }
        assert_eq!(fleece, 1_200_000);
        assert_eq!(fleece_share(60_000, 10, 5).unwrap(), 30_000);
        assert_eq!(
            grow_fleece(0, 100, &flock, 50, 1000, &care).unwrap(),
            50_000
        );
    }

    #[test]
    fn opening_fleece_tracks_the_last_completed_shearing_season() {
        assert_eq!(opening_fleece(10, 12, &[6]).unwrap(), 50_000);
        assert_eq!(opening_fleece(10, 1, &[6]).unwrap(), 60_000);
        assert_eq!(opening_fleece(10, 6, &[6]).unwrap(), 110_000);
        assert_eq!(opening_fleece(10, 7, &[6]).unwrap(), 0);
    }
}
