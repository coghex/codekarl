//! What the rules say of foods, of the goods of clothing and of what burns first.

use crate::rules_data::Rules;
use std::collections::BTreeMap;

/// A diet entry classified as a direct good or a functional class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileEntry {
    /// Authored good or class key.
    pub id: String,
    /// Diet share in per-mille.
    pub share_pm: u16,
    /// True for a class and false for a direct good.
    pub class: bool,
}

/// Visit direct goods in good order, followed by classes in canonical key order.
#[must_use]
pub fn profile_order(rules: &Rules, profile: &BTreeMap<String, u16>) -> Option<Vec<ProfileEntry>> {
    let mut direct = Vec::new();
    let mut classes = Vec::new();
    for (id, &share_pm) in profile {
        let is_good = rules.goods.iter().any(|good| good.id == *id);
        if !is_good
            && !rules
                .goods
                .iter()
                .any(|good| good.category_supplied(id, 1) > 0)
        {
            return None;
        }
        let entry = ProfileEntry {
            id: id.clone(),
            share_pm,
            class: !is_good,
        };
        if is_good {
            direct.push(entry);
        } else {
            classes.push(entry);
        }
    }
    direct.sort_by_key(|entry| {
        rules
            .goods
            .iter()
            .position(|good| good.id == entry.id)
            .unwrap_or(usize::MAX)
    });
    direct.extend(classes);
    Some(direct)
}

/// A profile entry and the good indices that can fulfil it.
#[derive(Clone, Debug)]
pub struct WeightEntry {
    /// Authored share in per-mille.
    pub share_pm: u16,
    /// A class has no taste factor of its own.
    pub class: bool,
    /// Direct entries have one member; class entries include every member.
    pub members: Vec<usize>,
}

/// Expand a diet profile into ordered direct and class membership rows.
#[must_use]
pub fn profile_weights(rules: &Rules, profile: &BTreeMap<String, u16>) -> Option<Vec<WeightEntry>> {
    let mut direct: Vec<(usize, WeightEntry)> = Vec::new();
    let mut classes: Vec<WeightEntry> = Vec::new();
    for (id, &share_pm) in profile {
        if let Some(index) = rules.goods.iter().position(|good| good.id == *id) {
            let members = rules.goods[index..]
                .iter()
                .enumerate()
                .filter_map(|(offset, good)| {
                    (good.id == *id && good.kcal > 0).then_some(index + offset)
                })
                .collect();
            direct.push((
                index,
                WeightEntry {
                    share_pm,
                    class: false,
                    members,
                },
            ));
        } else {
            let mut matched = false;
            let mut members = Vec::new();
            for (index, good) in rules.goods.iter().enumerate() {
                if good.category_supplied(id, 1) > 0 {
                    matched = true;
                    if good.kcal > 0 {
                        members.push(index);
                    }
                }
            }
            if !matched {
                return None;
            }
            classes.push(WeightEntry {
                share_pm,
                class: true,
                members,
            });
        }
    }
    direct.sort_by_key(|(index, _)| *index);
    let mut weights = Vec::with_capacity(direct.len() + classes.len());
    weights.extend(direct.into_iter().map(|(_, entry)| entry));
    weights.extend(classes);
    Some(weights)
}

/// Share a whole total in proportion to whole weights by the largest remainder: each part rounded down, the units
/// left over one each to the largest remainders, the earlier part first on a tie, so the parts add up to the total
/// (CK-538 rule 3). With no weight nothing is shared and every part is zero.
#[must_use]
pub fn share_out(total: u128, weights: &[u128]) -> Option<Vec<u128>> {
    let sum = weights
        .iter()
        .try_fold(0_u128, |sum, weight| sum.checked_add(*weight))?;
    if sum == 0 {
        return Some(vec![0; weights.len()]);
    }
    let mut parts = Vec::with_capacity(weights.len());
    let mut remainders = Vec::with_capacity(weights.len());
    let mut assigned = 0_u128;
    for (index, weight) in weights.iter().enumerate() {
        let scaled = total.checked_mul(*weight)?;
        parts.push(scaled / sum);
        assigned = assigned.checked_add(scaled / sum)?;
        remainders.push((index, scaled % sum));
    }
    remainders.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    for (index, _) in remainders
        .into_iter()
        .take(usize::try_from(total.checked_sub(assigned)?).ok()?)
    {
        parts[index] = parts[index].checked_add(1)?;
    }
    Some(parts)
}

/// Whether a good is divided and held as food, grain that must be milled first included.
#[must_use]
pub fn is_market_food(rules: &Rules, live: &[Option<usize>], good: usize) -> bool {
    let item = &rules.goods[good];
    item.food_value() > 0 && live[good].is_none() && rules.fuel_supply(good) == 0
}

/// One available clothing good, in stable rules order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClothingGood {
    /// Stock units available to open.
    pub units: u64,
    /// The opening price per unit.
    pub price_milli: u64,
    /// Person-days provided by one unit.
    pub person_days: u64,
}

/// Clothing need in tenths of a person-day, including both sexes.
#[must_use]
pub fn daily_need(population: &crate::population::Population) -> Option<u64> {
    let mut need = 0_u128;
    for sex in [crate::population::Sex::Man, crate::population::Sex::Woman] {
        for (stage, rate) in [
            (crate::population::Stage::Infant, 3_u128),
            (crate::population::Stage::Child, 6),
            (crate::population::Stage::Adult, 10),
            (crate::population::Stage::Disabled, 10),
            (crate::population::Stage::Elder, 10),
        ] {
            need = need.checked_add(u128::from(population.cell_count(sex, stage)) * rate)?;
        }
    }
    u64::try_from(need).ok()
}

/// The members of a class burned daily with what a unit supplies, in thousandths: the cheapest for its supply first, on a tie the one
/// that supplies less, then the rules' order (CK-728). A good without a price here has the rules' price.
#[must_use]
pub fn class_burning_order(rules: &Rules, class: &str, prices_milli: &[u64]) -> Vec<(usize, u128)> {
    let price = |index: usize| {
        prices_milli.get(index).map_or_else(
            || u128::from(rules.goods[index].base_price) * 1000,
            |&price| u128::from(price),
        )
    };
    let mut members = Vec::new();
    let _ = rules.for_each_category_member::<()>(class, |index, supply| {
        members.push((index, supply));
        Ok(())
    });
    members.sort_by(|&(a, a_supply), &(b, b_supply)| {
        (price(a) * b_supply)
            .cmp(&(price(b) * a_supply))
            .then(a_supply.cmp(&b_supply))
            .then(a.cmp(&b))
    });
    members
}
