//! Cultural taste demand calculations. All quantities here are integer and deterministic.

pub use crate::ledger_ops::comfort::exact_group_targets;
pub use crate::ledger_ops::comfort::known_shares;
pub use crate::ledger_ops::comfort::profile_rows;
use crate::ledger_ops::comfort::split;
pub use crate::state_records::culture::Arrival;
pub use crate::state_records::culture::ArrivalSource;
pub use crate::state_records::culture::ArrivalTime;
pub use crate::state_records::culture::Comparison;
pub use crate::state_records::culture::CultureGood;
pub use crate::state_records::culture::CultureSample;
pub use crate::state_records::culture::Defaults;
pub use crate::state_records::culture::Outcome;
pub use crate::state_records::culture::Parameters;
pub use crate::state_records::culture::ProfileRow;
use rayon::prelude::*;

/// Convert a nominal group target into thousandths of a good unit, rounding down once.
#[must_use]
pub fn wanted_thousandths(group_total: u128, share_ppm: u128, unit_value: u64) -> Option<u128> {
    if share_ppm > 1_000_000 || unit_value == 0 {
        return None;
    }
    group_total
        .checked_mul(share_ppm)?
        .checked_mul(1000)?
        .checked_div(1_000_000_u128.checked_mul(u128::from(unit_value))?)
}

/// Convert realised kcal of one good, including pantry draws, to thousandths of its unit.
#[must_use]
pub fn food_used_thousandths(kcal: u128, unit_kcal: u64) -> Option<u128> {
    kcal.checked_mul(1000)?.checked_div(u128::from(unit_kcal))
}

/// Trial carve-outs and known allocations in whole kcal or whole comfort points.
#[must_use]
pub fn targets(
    total: u128,
    rows: &[ProfileRow],
    trial_pm: u16,
    wealth_pm: u16,
) -> Option<Vec<u128>> {
    if trial_pm > 1000 || wealth_pm > 1000 {
        return None;
    }
    let weights: Vec<u128> = rows
        .iter()
        .map(|row| {
            if row.known {
                u128::from(row.share_pm) * u128::from(row.factor_pm)
            } else if row.present {
                u128::from(row.share_pm) * 1000
            } else {
                0
            }
        })
        .collect();
    let denominator = weights.iter().try_fold(0_u128, |a, b| a.checked_add(*b))?;
    let mut result = vec![0; rows.len()];
    if denominator == 0 {
        return Some(result);
    }
    let mut trials = 0_u128;
    for (index, row) in rows.iter().enumerate() {
        if !row.known && row.present {
            let numerator = total
                .checked_mul(weights[index])?
                .checked_mul(u128::from(trial_pm))?
                .checked_mul(u128::from(wealth_pm))?;
            result[index] = numerator / denominator.checked_mul(1_000_000)?;
            trials = trials.checked_add(result[index])?;
        }
    }
    let shares = known_shares(rows)?;
    let allocated = split(total.checked_sub(trials)?, &shares)?;
    for (value, known) in result.iter_mut().zip(allocated) {
        *value = value.checked_add(known)?;
    }
    Some(result)
}

/// Accrue one group's daily nominal known-good targets, in thousandths of good units.
/// Trials are floored to group units first; known targets retain their fractional share
/// until the one conversion to thousandths of a good unit.
#[must_use]
pub fn daily_known_wanted(
    total: u128,
    rows: &[ProfileRow],
    unit_values: &[u64],
    trial_pm: u16,
    wealth_pm: u16,
) -> Option<Vec<u128>> {
    daily_known_wanted_exact(
        &ck_sim::exact_ratio::ExactRatio::from(total),
        rows,
        unit_values,
        trial_pm,
        wealth_pm,
    )
}

/// Exact variant for fractional daily group totals such as cohort food burn.
#[must_use]
pub fn daily_known_wanted_exact(
    total: &ck_sim::exact_ratio::ExactRatio,
    rows: &[ProfileRow],
    unit_values: &[u64],
    trial_pm: u16,
    wealth_pm: u16,
) -> Option<Vec<u128>> {
    daily_known_wanted_quantized(total, rows, unit_values, trial_pm, wealth_pm, 1)
}

/// Exact daily targets with trial rounding to a whole group unit of `quantum` input units.
#[must_use]
pub fn daily_known_wanted_quantized(
    total: &ck_sim::exact_ratio::ExactRatio,
    rows: &[ProfileRow],
    unit_values: &[u64],
    trial_pm: u16,
    wealth_pm: u16,
    quantum: u64,
) -> Option<Vec<u128>> {
    use num_bigint::BigInt;
    if unit_values.len() != rows.len() {
        return None;
    }
    let values = exact_group_targets(total, rows, trial_pm, wealth_pm, quantum)?;
    rows.iter()
        .zip(values)
        .zip(unit_values)
        .map(|((row, value), &unit)| {
            if !row.known || value == ck_sim::exact_ratio::ExactRatio::ZERO {
                return Some(0);
            }
            if unit == 0 {
                return None;
            }
            u128::try_from(
                (value * BigInt::from(1000) / BigInt::from(unit))
                    .floor()
                    .to_integer(),
            )
            .ok()
        })
        .collect()
}

/// Accrue the nominal food and comfort targets of all resident pops for one day.
/// A failure leaves the saved history unchanged.
#[must_use]
pub fn accrue_daily_wanted(
    rules: &crate::Rules,
    state: &mut crate::EconomyState,
    now: u64,
) -> Option<()> {
    use std::collections::BTreeMap;
    // Every contribution is nonnegative and all failures in this pass are None.
    // Per-place sums can therefore be joined in place order without changing
    // success, overflow, or the transactional update of the cultural totals.
    let parts: Vec<_> = state
        .places
        .par_iter()
        .enumerate()
        .map(|(place_index, place)| daily_wanted_for_place(rules, state, place_index, place, now))
        .collect();
    let mut additions = BTreeMap::<(String, usize), u128>::new();
    for part in parts {
        for (key, amount) in part? {
            let total = additions.entry(key).or_default();
            *total = total.checked_add(amount)?;
        }
    }
    let mut next = state.culture_goods.clone();
    for ((culture, index), amount) in additions {
        next.get_mut(&culture)?.get_mut(index)?.add_wanted(amount)?;
    }
    state.culture_goods = next;
    Some(())
}

fn daily_wanted_for_place(
    rules: &crate::Rules,
    state: &crate::EconomyState,
    place_index: usize,
    place: &crate::PlaceState,
    now: u64,
) -> Option<std::collections::BTreeMap<(String, usize), u128>> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    use std::collections::BTreeMap;
    let mut additions = BTreeMap::<(String, usize), u128>::new();
    let (mut present, mut wanted) = crate::market_data::resident_signals(rules, place)?;
    crate::market_data::visitor_signals(state, place_index, now, &mut present, &mut wanted)?;
    for (pop_index, pop) in place.pops.iter().enumerate() {
        let culture = state.culture_goods.get(&pop.culture)?;
        let wealth = 500_u16.checked_add(pop.consumption.luxuries_pm / 2)?;
        let profile = rules.diet_profiles.get(&pop.kind)?;
        let weights = crate::diet_classes::profile_weights(rules, profile)?;
        let knowledge = culture
            .iter()
            .zip(&present)
            .map(|(good, &present)| crate::diet_classes::Knowledge {
                known: good.known,
                present,
                factor_pm: good.factor_pm,
            })
            .collect::<Vec<_>>();
        let burn = crate::food_energy::household_burn(rules, place, pop_index)?.total;
        let food_units: Vec<u64> = rules.goods.iter().map(|good| good.kcal).collect();
        let targets = crate::diet_classes::group_targets(
            u128::from(burn),
            &weights,
            &knowledge,
            rules.goods_foundation.trial_pm,
            wealth,
        )?;
        let food =
            crate::diet_classes::known_wanted_milli(&weights, &knowledge, &food_units, &targets)?;
        let kind = rules.pop_types.iter().find(|kind| kind.id == pop.kind)?;
        let people = u128::from(pop.workers.checked_add(pop.dependents)?);
        let profiles = rules.comfort_profiles.get(&pop.kind)?;
        let mut groups = vec![food];
        for (name, expectation, unit) in [
            ("niceties", kind.niceties_expectation_pm, 1_u8),
            ("luxuries", kind.luxuries_expectation_pm, 2_u8),
        ] {
            let profile = profiles.get(name)?;
            let rows = crate::comfort_groups::comfort_rows(rules, profile, culture, &present)?;
            let amount = ExactRatio::new(
                BigInt::from(people) * BigInt::from(100) * BigInt::from(expectation),
                BigInt::from(1000),
            );
            let mut unit_values: Vec<u64> = rules
                .goods
                .iter()
                .map(|good| {
                    u64::from(if unit == 1 {
                        good.niceties_centi
                    } else {
                        good.luxuries_centi
                    })
                })
                .collect();
            unit_values.resize(rows.len(), 1);
            let mut wanted = daily_known_wanted_quantized(
                &amount,
                &rows,
                &unit_values,
                rules.goods_foundation.trial_pm,
                wealth,
                100,
            )?;
            // The want of a class is counted to none of its members (CK-729).
            wanted.truncate(rules.goods.len());
            groups.push(wanted);
        }
        for group in groups {
            for (index, amount) in group.into_iter().enumerate() {
                if amount > 0 {
                    let value = additions.entry((pop.culture.clone(), index)).or_default();
                    *value = value.checked_add(amount)?;
                }
            }
        }
    }
    Some(additions)
}

/// Apply the superculture defaults, then the culture's additions and factor overrides.
#[must_use]
pub fn opening(goods: &[String], parent: &Defaults, local: &Defaults) -> Vec<CultureGood> {
    goods
        .iter()
        .map(|id| {
            let known = parent.known.contains(id) || local.known.contains(id);
            let dated = local.arrival.get(id).or_else(|| parent.arrival.get(id));
            CultureGood {
                known,
                factor_pm: local
                    .factor
                    .get(id)
                    .or_else(|| parent.factor.get(id))
                    .copied()
                    .unwrap_or(1000),
                used_year: 0,
                wanted_year: 0,
                // A good known at the start is prehistoric unless the data gives it an AD year (CK-463 section 1.5).
                arrival: known.then_some(match dated {
                    Some(year) => Arrival {
                        time: ArrivalTime::Year(*year),
                        source: ArrivalSource::StartByData,
                    },
                    None => Arrival {
                        time: ArrivalTime::Prehistoric,
                        source: ArrivalSource::Start,
                    },
                }),
                comparison: None,
                skipped_year: None,
            }
        })
        .collect()
}

/// The dateless form of [`advance`] the history tests use: the people given are the sample, in the year 0, and `january` picks the
/// month.
#[cfg(test)]
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The monthly update needs the culture, good data and habit limits together."
)]
pub fn advance_for_tests(
    entries: &mut [CultureGood],
    people: u64,
    learn_pm: &[u16],
    prices: &[u64],
    january: bool,
    drift_pm: u16,
    floor: u16,
    ceiling: u16,
) -> Option<()> {
    let mut sample = CultureSample::default();
    advance(
        entries,
        &mut sample,
        people,
        (0, if january { 1 } else { 2 }),
        learn_pm,
        prices,
        drift_pm,
        floor,
        ceiling,
    )
}

/// Monthly learning and, on 1 January, the annual taste update followed by reset (CK-463 section 1.6 and 1.7).
///
/// On each 1st the culture's population is counted afresh and the new sample replaces the saved one first; the adoption check then
/// uses it, and on 1 January the taste update and the reset follow. `date` is the year and the month. The given prices and
/// learning rates are in the same good order as `entries`.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "The monthly update needs the culture, good data and habit limits together."
)]
pub fn advance(
    entries: &mut [CultureGood],
    sample: &mut CultureSample,
    people_now: u64,
    date: (u16, u8),
    learn_pm: &[u16],
    prices: &[u64],
    drift_pm: u16,
    floor: u16,
    ceiling: u16,
) -> Option<()> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    let (year, month) = date;
    let january = month == 1;
    if entries.len() != prices.len()
        || entries.len() != learn_pm.len()
        || learn_pm.contains(&0)
        || drift_pm > 1000
        || floor > ceiling
    {
        return None;
    }
    *sample = CultureSample {
        people: people_now,
        year,
        month,
    };
    let people = sample.people;
    let known_before: Vec<bool> = entries.iter().map(|entry| entry.known).collect();
    for (entry, rate) in entries.iter_mut().zip(learn_pm) {
        let target = (u128::from(people) * u128::from(*rate)).div_ceil(1000);
        if !entry.known
            && people > 0
            && entry.used_year > 0
            && entry.used_year >= target.checked_mul(1000)?
        {
            entry.known = true;
            // Adoption overwrites the introduction's date (owner r172).
            entry.arrival = Some(Arrival {
                time: ArrivalTime::Year(year),
                source: ArrivalSource::AdoptedByUse,
            });
        }
    }
    if !january {
        return Some(());
    }
    let mut used = BigInt::from(0);
    let mut wanted = BigInt::from(0);
    for ((entry, price), known) in entries.iter().zip(prices).zip(&known_before) {
        if *known && entry.wanted_year > 0 {
            used += BigInt::from(entry.used_year) * BigInt::from(*price);
            wanted += BigInt::from(entry.wanted_year) * BigInt::from(*price);
        }
    }
    let comparable = used != BigInt::from(0) && wanted != BigInt::from(0);
    for ((entry, price), known) in entries.iter_mut().zip(prices).zip(&known_before) {
        if !comparable || !*known || entry.wanted_year == 0 {
            // Not compared this year: its last comparison, if any, stays and the skipped year is saved (CK-463 section 1.7).
            entry.skipped_year = Some(year);
            continue;
        }
        let ratio = ExactRatio::new(
            BigInt::from(entry.used_year) * BigInt::from(*price) * &wanted,
            &used * BigInt::from(entry.wanted_year) * BigInt::from(*price),
        );
        let factor = ExactRatio::from(entry.factor_pm);
        let next = &factor
            + (&factor * ratio - &factor) * ExactRatio::from_signed(i128::from(drift_pm), 1000);
        let bounded = next
            .round()
            .to_integer()
            .clamp(BigInt::from(floor), BigInt::from(ceiling));
        let bounded = u16::try_from(bounded).ok()?;
        let share = |amount: u128, total: &BigInt| -> Option<u32> {
            let scaled = BigInt::from(amount) * BigInt::from(*price) * BigInt::from(1_000_000);
            u32::try_from((scaled * 2 + total) / (total * 2)).ok()
        };
        entry.comparison = Some(Comparison {
            use_ppm: share(entry.used_year, &used)?,
            want_ppm: share(entry.wanted_year, &wanted)?,
            year,
            outcome: match bounded.cmp(&entry.factor_pm) {
                std::cmp::Ordering::Greater => Outcome::Rose,
                std::cmp::Ordering::Less => Outcome::Fell,
                std::cmp::Ordering::Equal => Outcome::Unchanged,
            },
        });
        entry.skipped_year = None;
        entry.factor_pm = bounded;
    }
    for entry in entries {
        entry.used_year = 0;
        entry.wanted_year = 0;
    }
    Some(())
}

/// One food order target after the trial carve-out, in canonical good order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoodRow {
    /// Nominal target in kcal.
    pub target_kcal: u128,
    /// Kcal already held for this good.
    pub held_kcal: u128,
    /// Whole kcal in one unit of this good.
    pub unit_kcal: u64,
    /// Known-good share in parts per million; zero for trials.
    pub share_ppm: u32,
    /// Whether this is an unknown present good under trial.
    pub trial: bool,
}

/// Convert a food group: preserve the accepted per-good ceiling unless it has a trial row.
#[must_use]
pub fn food_orders(room: u128, rows: &[FoodRow]) -> Option<Vec<u128>> {
    if rows.iter().any(|row| row.trial) {
        return joint_food_orders(room, rows);
    }
    rows.iter()
        .map(|row| {
            let kcal = u128::from(row.unit_kcal);
            if kcal == 0 {
                return None;
            }
            Some(row.target_kcal.saturating_sub(row.held_kcal).div_ceil(kcal))
        })
        .collect()
}

/// Joint whole-unit conversion for a food group with at least one trial row.
#[must_use]
pub fn joint_food_orders(room: u128, rows: &[FoodRow]) -> Option<Vec<u128>> {
    if rows
        .iter()
        .any(|row| row.unit_kcal == 0 || row.share_ppm > 1_000_000)
    {
        return None;
    }
    let mut left = room;
    let mut orders = vec![0; rows.len()];
    for (index, row) in rows.iter().enumerate().filter(|(_, row)| row.trial) {
        let shortfall = row.target_kcal.saturating_sub(row.held_kcal);
        if shortfall == 0 {
            continue;
        }
        let kcal = u128::from(row.unit_kcal);
        let units = shortfall.div_ceil(kcal).min(left / kcal);
        orders[index] = units;
        left -= units * kcal;
    }
    let known_room = left;
    for (index, row) in rows.iter().enumerate().filter(|(_, row)| !row.trial) {
        let kcal = u128::from(row.unit_kcal);
        let shortfall = row.target_kcal.saturating_sub(row.held_kcal);
        let allocation = known_room.checked_mul(u128::from(row.share_ppm))? / 1_000_000;
        let units = shortfall.min(allocation) / kcal;
        orders[index] = units;
        left = left.checked_sub(units.checked_mul(kcal)?)?;
    }
    loop {
        let mut candidates = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.trial && u128::from(row.unit_kcal) <= left)
            .filter_map(|(index, row)| {
                let filled = orders[index].checked_mul(u128::from(row.unit_kcal))?;
                let unmet = row
                    .target_kcal
                    .saturating_sub(row.held_kcal)
                    .saturating_sub(filled);
                (unmet > 0).then_some((index, unmet))
            })
            .collect::<Vec<_>>();
        candidates.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let Some(&(index, unmet)) = candidates.first() else {
            break;
        };
        let unit = u128::from(rows[index].unit_kcal);
        let tied = candidates
            .iter()
            .take_while(|candidate| candidate.1 == unmet)
            .count();
        if tied > 1
            && candidates[..tied]
                .iter()
                .all(|(i, _)| u128::from(rows[*i].unit_kcal) == unit)
        {
            let lower = candidates.get(tied).map_or(0, |candidate| candidate.1);
            let rounds = ((unmet - lower) / unit).min(left / unit / u128::try_from(tied).ok()?);
            if rounds > 0 {
                for (i, _) in &candidates[..tied] {
                    orders[*i] = orders[*i].checked_add(rounds)?;
                }
                left -= rounds * unit * u128::try_from(tied).ok()?;
                continue;
            }
        }
        // A uniquely largest shortfall stays the winner until it reaches the next one.
        // Taking those consecutive units together gives the same order and tie behavior.
        let run = candidates.get(1).map_or(unmet.div_ceil(unit), |next| {
            unmet.saturating_sub(next.1).div_ceil(unit).max(1)
        });
        let units = run.min(left / unit);
        orders[index] = orders[index].checked_add(units)?;
        left -= units * unit;
    }
    Some(orders)
}

#[cfg(test)]
mod tests;
