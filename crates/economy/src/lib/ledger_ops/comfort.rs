//! The comfort that homes want, by groups of goods.

use crate::core_errors::DataError;
use crate::economy_state::PlaceState;
use crate::food_rules::class_burning_order;
use crate::household_rules::Good;
use crate::household_state::PopState;
use crate::market_data::{TasteSnapshot, pop_market_holding};
use crate::rules_data::{Rules, missing_data};
use crate::state_records::culture::{CultureGood, ProfileRow};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::collections::BTreeMap;

/// Assemble a profile in authored good order, using a culture's saved knowledge and local presence.
#[must_use]
pub fn profile_rows(
    rules: &Rules,
    profile: &BTreeMap<String, u16>,
    culture: &[CultureGood],
    present: &[bool],
) -> Option<Vec<ProfileRow>> {
    if culture.len() != rules.goods.len() || present.len() != rules.goods.len() {
        return None;
    }
    if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        return None;
    }
    Some(
        rules
            .goods
            .iter()
            .enumerate()
            .map(|(index, good)| ProfileRow {
                share_pm: profile.get(&good.id).copied().unwrap_or(0),
                factor_pm: culture[index].factor_pm,
                known: culture[index].known,
                present: present[index],
            })
            .collect(),
    )
}

/// Split an integer total by weights, distributing remainder in input order on ties.
#[must_use]
pub fn split(total: u128, weights: &[u128]) -> Option<Vec<u128>> {
    let sum = weights.iter().try_fold(0_u128, |a, b| a.checked_add(*b))?;
    let mut result = vec![0; weights.len()];
    if sum == 0 {
        return Some(result);
    }
    let mut remainders = Vec::with_capacity(weights.len());
    let mut used = 0_u128;
    for (index, weight) in weights.iter().enumerate() {
        let scaled = total.checked_mul(*weight)?;
        result[index] = scaled / sum;
        used = used.checked_add(result[index])?;
        remainders.push((index, scaled % sum));
    }
    remainders.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for &(index, _) in remainders
        .iter()
        .take(usize::try_from(total.checked_sub(used)?).ok()?)
    {
        result[index] += 1;
    }
    Some(result)
}

/// Known shares in parts per million; unknown goods have zero share.
#[must_use]
pub fn known_shares(rows: &[ProfileRow]) -> Option<Vec<u128>> {
    let weights: Vec<u128> = rows
        .iter()
        .map(|row| {
            if row.known {
                u128::from(row.share_pm) * u128::from(row.factor_pm)
            } else {
                0
            }
        })
        .collect();
    split(1_000_000, &weights)
}

/// Split an exact group total, rounding trials to the specified group-unit quantum.
/// Known-good targets and any fractional remainder stay exact.
#[must_use]
pub fn exact_group_targets(
    total: &ExactRatio,
    rows: &[ProfileRow],
    trial_pm: u16,
    wealth_pm: u16,
    quantum: u64,
) -> Option<Vec<ExactRatio>> {
    use ck_sim::exact_ratio::ExactRatio;
    use num_bigint::BigInt;
    let zero = ExactRatio::ZERO;
    if total < &zero || trial_pm > 1000 || wealth_pm > 1000 || quantum == 0 {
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
    let denominator = weights
        .iter()
        .try_fold(0_u128, |sum, weight| sum.checked_add(*weight))?;
    if denominator == 0 {
        return Some(vec![zero; rows.len()]);
    }
    let mut trial_sum = BigInt::from(0);
    let mut result = vec![zero.clone(); rows.len()];
    for (index, (row, weight)) in rows.iter().zip(weights).enumerate() {
        if !row.known && row.present {
            let scaled =
                total * BigInt::from(weight) * BigInt::from(trial_pm) * BigInt::from(wealth_pm)
                    / BigInt::from(denominator.checked_mul(1_000_000)?);
            let trial =
                (scaled / BigInt::from(quantum)).floor().to_integer() * BigInt::from(quantum);
            trial_sum += &trial;
            result[index] = ExactRatio::from_integer(trial);
        }
    }
    let remainder = total - trial_sum;
    if remainder < zero {
        return None;
    }
    let shares = known_shares(rows)?;
    for (index, (row, share)) in rows.iter().zip(shares).enumerate() {
        if row.known {
            result[index] = &remainder * BigInt::from(share) / BigInt::from(1_000_000);
        }
    }
    Some(result)
}

/// The days of its share of the comforts a household keeps of a class.
pub(crate) const STORE_DAYS: u64 = 240;

/// A tier's name with the worth of a unit of a good in it.
pub(crate) type Tier = (&'static str, fn(&Good) -> u32);

/// The two tiers of comforts with what a unit of a good is worth in each.
pub(crate) const TIERS: [Tier; 2] = [
    ("niceties", |good| good.niceties_centi),
    ("luxuries", |good| good.luxuries_centi),
];

/// The classes in a tier's list: its keys that are no goods.
pub fn classes<'a>(
    rules: &'a Rules,
    profile: &'a BTreeMap<String, u16>,
) -> impl Iterator<Item = (&'a String, u16)> {
    profile
        .iter()
        .filter(|(key, _)| !rules.goods.iter().any(|good| good.id == **key))
        .map(|(key, &share)| (key, share))
}

/// A tier's list for a culture: a row for each good in the rules' order, then one for each class. A class is known when a member is,
/// is never under trial, and has no taste of its own. The class rows stand in the order of [`classes`].
#[must_use]
pub fn comfort_rows(
    rules: &Rules,
    profile: &BTreeMap<String, u16>,
    culture: &[CultureGood],
    present: &[bool],
) -> Option<Vec<ProfileRow>> {
    let goods = profile
        .iter()
        .filter(|(key, _)| rules.goods.iter().any(|good| good.id == **key))
        .map(|(key, &share)| (key.clone(), share))
        .collect();
    let mut rows = profile_rows(rules, &goods, culture, present)?;
    for (class, share_pm) in classes(rules, profile) {
        rows.push(ProfileRow {
            share_pm,
            factor_pm: 1000,
            known: rules
                .goods
                .iter()
                .zip(culture)
                .any(|(good, entry)| entry.known && good.category_supplied(class, 1) > 0),
            present: false,
        });
    }
    Some(rows)
}

/// What a class in a household's list asks of it. Amounts of the class are in thousandths of its unit, as the goods' supplies are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComfortGroup {
    /// What the household keeps.
    pub store: u128,
    /// Every member with what a unit supplies, in the order they are burned at the day's prices.
    pub members: Vec<(usize, u128)>,
    /// The member that is ordered: the first its culture knows.
    pub chosen: Option<usize>,
}

impl ComfortGroup {
    /// What a unit of `good` supplies, if it is a member.
    #[must_use]
    pub fn supply(&self, good: usize) -> Option<u128> {
        self.members
            .iter()
            .find_map(|&(member, supply)| (member == good).then_some(supply))
    }

    /// The store in whole units of a member.
    #[must_use]
    #[inline]
    pub fn store_units(&self, good: usize) -> Option<u128> {
        self.supply(good).map(|supply| self.store.div_ceil(supply))
    }

    /// What the household holds of the class: its home and its own storehouse account, locked units included.
    ///
    /// # Errors
    /// Returns an error for an unknown home.
    pub fn held(&self, place: &PlaceState, pop: usize) -> Result<u128, DataError> {
        self.members
            .iter()
            .try_fold(0_u128, |sum, &(good, supply)| {
                pop_market_holding(place, pop, good)?
                    .checked_mul(supply)
                    .and_then(|value| sum.checked_add(value))
                    .ok_or_else(overflow)
            })
    }

    /// The first `near_pm` thousandths of the store.
    ///
    /// # Errors
    /// Returns an error for an unknown home.
    pub fn near(&self, near_pm: u16) -> Result<u128, DataError> {
        Ok(self
            .store
            .checked_mul(u128::from(near_pm))
            .ok_or_else(overflow)?
            .div_ceil(1000))
    }

    /// Whole units of the chosen member that fill the store's first `near_pm` thousandths, and those that fill the whole store.
    ///
    /// # Errors
    /// Returns an error when an amount is too large to count.
    pub fn lack(&self, held: u128, near_pm: u16) -> Result<(u128, u128), DataError> {
        let Some(supply) = self.chosen.and_then(|good| self.supply(good)) else {
            return Ok((0, 0));
        };
        let near = self.near(near_pm)?;
        let units = |target: u128| target.saturating_sub(held).div_ceil(supply);
        Ok((units(near), units(self.store)))
    }

    /// The whole units of each member held beyond the store: the last to burn goes first.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    pub fn beyond(&self, place: &PlaceState, pop: usize) -> Result<Vec<(usize, u128)>, DataError> {
        let mut left = self.held(place, pop)?.saturating_sub(self.store);
        let mut rows = Vec::with_capacity(self.members.len());
        for &(good, supply) in self.members.iter().rev() {
            let units = pop_market_holding(place, pop, good)?.min(left / supply);
            left -= units * supply;
            rows.push((good, units));
        }
        Ok(rows)
    }
}

/// The group a good belongs to among a household's.
#[must_use]
#[inline]
pub fn group_of(groups: &[ComfortGroup], good: usize) -> Option<&ComfortGroup> {
    groups.iter().find(|group| group.supply(good).is_some())
}

/// The classes in a household's list with a store, at its culture's knowledge and taste and these prices, or with every
/// member known and the rules' prices where there is no culture.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn comfort_groups(
    rules: &Rules,
    pop: &PopState,
    taste: Option<&TasteSnapshot<'_>>,
    prices_milli: &[u64],
) -> Result<Vec<ComfortGroup>, DataError> {
    let prices_milli = if taste.is_some() { prices_milli } else { &[] };
    let fail = || missing_data("market.comfort".into(), "invalid class of comforts");
    let Some(profiles) = rules.comfort_profiles.get(&pop.kind) else {
        return Ok(Vec::new());
    };
    if TIERS.iter().all(|(tier, _)| {
        profiles
            .get(*tier)
            .is_none_or(|profile| classes(rules, profile).next().is_none())
    }) {
        return Ok(Vec::new());
    }
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .ok_or_else(fail)?;
    let culture = taste
        .map(|taste| {
            taste
                .cultures
                .get(&pop.culture)
                .map(|entries| (entries.as_slice(), taste.present))
                .ok_or_else(fail)
        })
        .transpose()?;
    let people = pop.workers.checked_add(pop.dependents).ok_or_else(fail)?;
    let wealth = 500_u16
        .checked_add(pop.consumption.luxuries_pm / 2)
        .ok_or_else(fail)?;
    let mut groups = Vec::new();
    for ((tier, value), expectation) in TIERS
        .into_iter()
        .zip([kind.niceties_expectation_pm, kind.luxuries_expectation_pm])
    {
        let Some(profile) = profiles.get(tier) else {
            continue;
        };
        let total = ExactRatio::new(
            BigInt::from(people)
                * BigInt::from(100)
                * BigInt::from(expectation)
                * BigInt::from(STORE_DAYS),
            BigInt::from(1000),
        );
        let targets = if let Some((entries, present)) = culture {
            exact_group_targets(
                &total,
                &comfort_rows(rules, profile, entries, present).ok_or_else(fail)?,
                rules.goods_foundation.trial_pm,
                wealth,
                100,
            )
            .ok_or_else(fail)?
            .split_off(rules.goods.len())
        } else {
            classes(rules, profile)
                .map(|(_, share)| &total * BigInt::from(share) / BigInt::from(1000))
                .collect()
        };
        for ((class, _), target) in classes(rules, profile).zip(targets) {
            let members = class_burning_order(rules, class, prices_milli);
            let &(first, supply) = members.first().ok_or_else(fail)?;
            let worth = value(&rules.goods[first]);
            if worth == 0 {
                return Err(fail());
            }
            let store = (target * BigInt::from(supply) / BigInt::from(worth)).ceil();
            let store = u128::try_from(store.to_integer()).map_err(|_| fail())?;
            if store == 0 {
                continue;
            }
            let chosen = members
                .iter()
                .map(|&(good, _)| good)
                .find(|&good| culture.is_none_or(|(entries, _)| entries[good].known));
            // A class in both tiers keeps the larger store, as a good does.
            if let Some(same) = groups
                .iter_mut()
                .find(|group: &&mut ComfortGroup| group.members == members)
            {
                same.store = same.store.max(store);
                continue;
            }
            groups.push(ComfortGroup {
                store,
                members,
                chosen,
            });
        }
    }
    Ok(groups)
}

/// The error of a comfort sum that does not fit.
#[must_use]
pub fn overflow() -> DataError {
    missing_data("market.comfort".into(), "arithmetic overflow")
}
