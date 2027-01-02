//! A building's surplus fuel covers what the homes need until the fuel is made again (CK-757).
//!
//! Play and the replayed year before the start share this one reckoning. A lot is shared in rounds: today's fire, then month by month
//! until the fuel is made again. In each round the owners come first, by their shares, then the home that holds the smallest part of
//! its need.

use ck_sim::{Date, exact_ratio::ExactRatio};

use crate::ledger_ops::{fuel_holding, fuel_year_need};
pub use crate::rules_data::is_home_fuel;
pub use crate::state_records::fuel::Homes;
pub use crate::state_records::fuel::Origin;
pub use crate::state_records::fuel::Rounds;
pub use crate::state_records::fuel::SurplusDay;
use crate::{
    BuildingState, DataError, HomeSize, PopState, Rules, missing_data, pop_store_accepts,
    production_season, split_with_caps, working_method_levels,
};

/// A year of any fuel that is made all the year round.
const FLAT_DAYS: u64 = 365;

fn fail(problem: &str) -> DataError {
    missing_data("fuel.surplus".into(), problem)
}

/// The days of a month. The replay's year nought has 365 days.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn month_days(year: u16, month: u8) -> Result<u64, DataError> {
    ck_sim::days_in_month(year.clamp(1, 9999), month)
        .map(u64::from)
        .map_err(|_| fail("invalid month"))
}

/// Goes on to the first month after this one.
pub fn next_month(year: &mut u16, month: &mut u8) {
    if *month == 12 {
        *year = year.saturating_add(1);
        *month = 1;
    } else {
        *month += 1;
    }
}

/// Days from `date`, that day included, to the eve of the first later month in which a season opens. None if it never closes.
fn days_to_opening(season: &[u16], date: Date) -> Result<Option<u64>, DataError> {
    if season.len() != 12 || !(1..=12).contains(&date.month) || date.day == 0 {
        return Err(fail("invalid season or date"));
    }
    let open = |month: u8| season[usize::from(month) - 1] > 0;
    let (mut year, mut month) = (date.year, date.month);
    let mut days = 0;
    for _ in 0..12 {
        days += month_days(year, month)?;
        let was_open = open(month);
        next_month(&mut year, &mut month);
        if open(month) && !was_open {
            return Ok(Some(days + 1 - u64::from(date.day)));
        }
    }
    Ok(None)
}

/// The season of `good` in each method that `building` works and that makes it. None where the method makes it all the year round.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn seasons_of<'a>(
    rules: &'a Rules,
    building: &BuildingState,
    good: usize,
) -> Result<Vec<Option<&'a [u16]>>, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|definition| definition.id == building.kind)
        .ok_or_else(|| fail("unknown building"))?;
    let id = &rules.goods[good].id;
    Ok(definition
        .methods
        .iter()
        .zip(working_method_levels(building)?)
        .filter(|(method, levels)| {
            *levels > 0
                && (method.annual_output.contains_key(id)
                    || method.byproducts.contains_key(id)
                    || method.weight_byproducts.iter().any(|made| made.good == *id))
        })
        .map(|(method, _)| {
            rules
                .seasons
                .get(production_season(method, id))
                .map(Vec::as_slice)
        })
        .collect())
}

/// For how many days, from `date` on, a surplus of `good` at `building` is to cover the homes.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn days_to_cover(
    rules: &Rules,
    building: &BuildingState,
    good: usize,
    origin: Origin,
    date: Date,
) -> Result<u64, DataError> {
    if origin == Origin::Recipe {
        return Ok(FLAT_DAYS);
    }
    let mut soonest = None;
    for season in seasons_of(rules, building, good)? {
        let days = match season {
            Some(season) => days_to_opening(season, date)?.unwrap_or(FLAT_DAYS),
            None => FLAT_DAYS,
        };
        soonest = Some(soonest.map_or(days, |least: u64| least.min(days)));
    }
    Ok(soonest.unwrap_or(FLAT_DAYS))
}

/// How many of `units` of `good`, which `building` made and cannot keep, each home takes for its need in all the rounds: none of a
/// good that is not a home's fuel. Where there is an `allowance`, no home takes more than its part of it, and what it takes comes off.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn surplus_shares(
    lot_day: &SurplusDay<'_>,
    rules: &Rules,
    building: &BuildingState,
    homes: Homes<'_>,
    lot: (usize, u64),
    allowance: Option<&mut [u64]>,
) -> Result<Vec<u64>, DataError> {
    surplus_shares_in(lot_day, Rounds::All, rules, building, homes, lot, allowance)
}

/// The same in some of the rounds only.
///
/// # Errors
/// Returns an error when the needs of the homes or the shares cannot be worked out.
pub fn surplus_shares_in(
    lot_day: &SurplusDay<'_>,
    rounds: Rounds,
    rules: &Rules,
    building: &BuildingState,
    mut homes: Homes<'_>,
    (good, units): (usize, u64),
    mut allowance: Option<&mut [u64]>,
) -> Result<Vec<u64>, DataError> {
    let mut taken = vec![0; homes.pops.len()];
    if !is_home_fuel(&rules.goods[good]) {
        return Ok(taken);
    }
    let days = days_to_cover(rules, building, good, lot_day.origin, lot_day.date)?;
    let mut left = units;
    let (skipped, most) = match rounds {
        Rounds::All => (0, usize::MAX),
        Rounds::Today => (0, 1),
        Rounds::Later => (1, usize::MAX),
    };
    let all = rounds_of(lot_day, rules, homes.pops, days)?;
    for needs in all.into_iter().skip(skipped).take(most) {
        let lot = (good, left);
        let shares = share_round(rules, &mut homes, &needs, lot, allowance.as_deref())?;
        for (index, share) in shares.into_iter().enumerate() {
            taken[index] += share;
            left -= share;
            if let Some(allowance) = &mut allowance {
                allowance[index] -= share;
            }
        }
        if left == 0 {
            break;
        }
    }
    Ok(taken)
}

/// What each home needs to the end of the last round in which a surplus of `good` at `building` is shared.
///
/// # Errors
/// Returns an error when the needs of the homes cannot be worked out.
pub fn last_round_of(
    lot_day: &SurplusDay<'_>,
    rules: &Rules,
    building: &BuildingState,
    good: usize,
    pops: &[PopState],
) -> Result<Vec<u128>, DataError> {
    let days = days_to_cover(rules, building, good, lot_day.origin, lot_day.date)?;
    let last = rounds_of(lot_day, rules, pops, days)?.pop();
    Ok(last.unwrap_or_else(|| vec![0; pops.len()]))
}

/// What each home needs, in thousandths of a load of fuel, from this day to the end of each round: this day, this month, each
/// later month, and the last of the next `days`.
pub(crate) fn rounds_of(
    lot_day: &SurplusDay<'_>,
    rules: &Rules,
    pops: &[PopState],
    days: u64,
) -> Result<Vec<Vec<u128>>, DataError> {
    let mut needs = vec![0; pops.len()];
    let mut rounds = Vec::new();
    let runs = runs_of(lot_day, days)?;
    // On the last day of a month this day's round is the month's too.
    if runs.first().is_some_and(|run| run.0 > 1) {
        let mut today = needs.clone();
        for run in runs_of(lot_day, 1)? {
            add_needs(rules, pops, run, &mut today)?;
        }
        rounds.push(today);
    }
    for run in runs {
        add_needs(rules, pops, run, &mut needs)?;
        rounds.push(needs.clone());
    }
    Ok(rounds)
}

/// The next `left` days month by month: the days of each run, and the degree-hours the record gives them.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn runs_of(lot_day: &SurplusDay<'_>, mut left: u64) -> Result<Vec<(u64, u64)>, DataError> {
    if lot_day.degree_hours.len() != 12
        || lot_day.days.len() != 12
        || !(1..=12).contains(&lot_day.anchor)
    {
        return Err(fail("expected twelve months"));
    }
    let (mut year, mut month) = (lot_day.date.year, lot_day.date.month);
    let mut gone = u64::from(lot_day.date.day)
        .checked_sub(1)
        .ok_or_else(|| fail("invalid date"))?;
    let mut runs = Vec::new();
    while left > 0 {
        let run = month_days(year, month)?
            .checked_sub(gone)
            .ok_or_else(|| fail("invalid date"))?
            .min(left);
        let slot = (usize::from(month) + 12 - usize::from(lot_day.anchor)) % 12;
        let heat = u128::from(lot_day.degree_hours[slot]) * u128::from(run)
            / u128::from(lot_day.days[slot]).max(1);
        runs.push((
            run,
            u64::try_from(heat).map_err(|_| fail("degree-hours overflow"))?,
        ));
        left -= run;
        gone = 0;
        next_month(&mut year, &mut month);
    }
    Ok(runs)
}

/// Add to each home's need what it burns in a run of days with their degree-hours.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn add_needs(
    rules: &Rules,
    pops: &[PopState],
    (days, heat): (u64, u64),
    needs: &mut [u128],
) -> Result<(), DataError> {
    for (need, pop) in needs.iter_mut().zip(pops) {
        *need = need
            .checked_add(fuel_year_need(rules, pop, days, heat)?)
            .ok_or_else(|| fail("need overflow"))?;
    }
    Ok(())
}

/// How many of the `units` each home takes in one round, to the end of which it needs `needs`, and at most its `allowance` where there is
/// one. The units go into the homes' stocks.
pub(crate) fn share_round(
    rules: &Rules,
    homes: &mut Homes<'_>,
    needs: &[u128],
    (good, units): (usize, u64),
    allowance: Option<&[u64]>,
) -> Result<Vec<u64>, DataError> {
    let Homes {
        pops,
        stocks,
        owners,
    } = homes;
    let homes = pops.len();
    if [stocks.len(), owners.len(), needs.len()] != [homes; 3]
        || allowance.is_some_and(|allowance| allowance.len() != homes)
    {
        return Err(fail("home dimensions differ"));
    }
    let supply = rules.goods[good].category_supplied("fuel", 1);
    if supply == 0 {
        return Err(fail("the good gives no heat"));
    }
    // What a home still lacks, in whole units, as far as it has room for them and may take them, with `taken` in this round.
    let wants = |index: usize, stock: &[u64], taken: u64| -> Result<u64, DataError> {
        let lacks = needs[index].saturating_sub(fuel_holding(rules, stock, 0)?);
        if lacks == 0 {
            return Ok(0);
        }
        let home = HomeSize::of(rules, &pops[index])?;
        let most = allowance.map_or(u64::MAX, |allowance| allowance[index] - taken);
        let offer = u64::try_from(lacks.div_ceil(supply)).unwrap_or(u64::MAX);
        pop_store_accepts(rules, home, stock, good, offer.min(most))
    };
    let caps = stocks
        .iter()
        .enumerate()
        .map(|(index, stock)| wants(index, stock, 0))
        .collect::<Result<Vec<_>, _>>()?;
    let mut taken = split_with_caps(units, owners, &caps)
        .map_err(|problem| missing_data("fuel.surplus".into(), problem))?;
    let mut left = units - taken.iter().sum::<u64>();
    for (stock, &share) in stocks.iter_mut().zip(&taken) {
        stock[good] += share;
    }
    if left == 0 {
        return Ok(taken);
    }
    let mut order = Vec::new();
    for (index, stock) in stocks.iter().enumerate() {
        let held = fuel_holding(rules, stock, 0)?;
        if held < needs[index] {
            order.push((ExactRatio::from_unsigned(held, needs[index]), index));
        }
    }
    order.sort();
    for (_, index) in order {
        let share = wants(index, &stocks[index], taken[index])?.min(left);
        stocks[index][good] += share;
        taken[index] += share;
        left -= share;
    }
    Ok(taken)
}

#[cfg(test)]
#[path = "surplus/tests.rs"]
pub(crate) mod tests;
