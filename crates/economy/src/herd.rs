//! The monthly natural herd step, shared by payday and projections.

use num_bigint::BigInt;
use num_rational::BigRational;

use crate::{DataError, missing_data};

pub(crate) struct Step<'a> {
    pub heads: u64,
    pub room: u64,
    pub soft_limit: u64,
    pub births_pm_year: u64,
    pub deaths_pm_year: u64,
    pub grazing_pm: u64,
    pub birth_season_pm: u64,
    pub care: &'a BigRational,
    pub birth_carry: u64,
    pub death_carry: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ResultStep {
    pub heads: u64,
    pub births: u64,
    pub deaths: u64,
    pub natural_deaths: u64,
    pub cap_deaths: u64,
    pub birth_carry: u64,
    pub death_carry: u64,
}

pub(crate) fn step(input: &Step<'_>) -> Result<ResultStep, DataError> {
    let zero = BigRational::from_integer(0.into());
    if input.birth_carry >= 1_000_000_000_000 || input.death_carry >= 12_000 || input.care < &zero {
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
        * 1000;
    let birth_num = (BigRational::from_integer(birth_base) * input.care).to_integer()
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
    Ok(ResultStep {
        heads: after_natural - cap_deaths,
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
pub(crate) fn fleece_share(total: u64, heads: u64, leaving: u64) -> Result<u64, DataError> {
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

pub(crate) fn opening_fleece(heads: u64, start_month: u8, months: &[u8]) -> Result<u64, DataError> {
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
pub(crate) fn grow_fleece(
    total: u64,
    old_heads: u64,
    result: &ResultStep,
    room: u64,
    grazing_pm: u64,
    care: &BigRational,
) -> Result<u64, DataError> {
    let before_deaths = old_heads
        .checked_add(result.births)
        .ok_or_else(|| missing_data("herds.fleece".into(), "heads overflow"))?;
    let retained = total - fleece_share(total, before_deaths, result.deaths)?;
    if result.heads == 0 {
        return Ok(0);
    }
    let overstock = BigRational::new(
        BigInt::from(room.min(result.heads)),
        BigInt::from(result.heads),
    );
    let growth = (BigRational::from_integer(BigInt::from(result.heads) * BigInt::from(grazing_pm))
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
        let care = BigRational::from_integer(1.into());
        let input = Step {
            heads: 25,
            room: 25,
            soft_limit: 25,
            births_pm_year: 500,
            deaths_pm_year: 80,
            grazing_pm: 1000,
            birth_season_pm: 233,
            care: &care,
            birth_carry: 0,
            death_carry: 0,
        };
        let result = step(&input).unwrap();
        assert_eq!((result.births, result.heads), (2, 27));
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
        let care = BigRational::from_integer(1.into());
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
