//! Whole-unit conversion of diet entries sharing one kcal room.

use num_bigint::{BigInt, BigUint};
use num_rational::BigRational;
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
pub fn profile_order(
    rules: &crate::Rules,
    profile: &BTreeMap<String, u16>,
) -> Option<Vec<ProfileEntry>> {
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

/// A culture's knowledge and local availability of one good.
#[derive(Clone, Copy, Debug)]
pub struct Knowledge {
    /// Whether the good is known to the culture.
    pub known: bool,
    /// Whether an unknown good is present for trial.
    pub present: bool,
    /// The known good's taste factor in per-mille.
    pub factor_pm: u16,
}

/// Ordered profile rows and the nominal targets used for market and history.
#[derive(Clone, Debug)]
pub struct PreparedDiet {
    /// Entries and their membership, before rank is applied.
    pub weights: Vec<WeightEntry>,
    /// Known entry and unknown-good targets.
    pub targets: GroupTargets,
    /// Known entries in profile order, with members in effective-price order.
    pub entries: Vec<Entry>,
}

/// Mark known members and unknown present members under trial as wanted.
#[must_use]
pub fn wanted_members(
    entries: &[WeightEntry],
    goods: &[Knowledge],
    trial_pm: u16,
) -> Option<Vec<bool>> {
    if trial_pm > 1000 {
        return None;
    }
    let mut wanted = vec![false; goods.len()];
    for entry in entries {
        if entry.share_pm == 0 {
            continue;
        }
        for &index in &entry.members {
            let good = goods.get(index)?;
            wanted[index] |= good.known || (trial_pm > 0 && good.present);
        }
    }
    Some(wanted)
}

/// Expand a diet profile into ordered direct and class membership rows.
#[must_use]
pub fn profile_weights(
    rules: &crate::Rules,
    profile: &BTreeMap<String, u16>,
) -> Option<Vec<WeightEntry>> {
    let mut weights = Vec::new();
    for entry in profile_order(rules, profile)? {
        let members = rules
            .goods
            .iter()
            .enumerate()
            .filter_map(|(index, good)| {
                let belongs = if entry.class {
                    good.category_supplied(&entry.id, 1) > 0
                } else {
                    good.id == entry.id
                };
                (belongs && good.kcal > 0).then_some(index)
            })
            .collect::<Vec<_>>();
        weights.push(WeightEntry {
            share_pm: entry.share_pm,
            class: entry.class,
            members,
        });
    }
    Some(weights)
}

/// Build one ordered class-aware diet for a market snapshot or daily history.
#[must_use]
pub fn prepare_diet(
    rules: &crate::Rules,
    profile: &BTreeMap<String, u16>,
    goods: &[Knowledge],
    prices: &[u64],
    total: &BigRational,
    trial_pm: u16,
    wealth_pm: u16,
) -> Option<PreparedDiet> {
    if goods.len() != rules.goods.len() || prices.len() != goods.len() {
        return None;
    }
    let weights = profile_weights(rules, profile)?;
    let targets = group_targets(total, &weights, goods, trial_pm, wealth_pm)?;
    let mut entries = Vec::with_capacity(weights.len());
    for (index, entry) in weights.iter().enumerate() {
        let members = entry
            .members
            .iter()
            .map(|&good| Member {
                good,
                price: prices[good],
                kcal: rules.goods[good].kcal,
                factor_pm: goods[good].factor_pm,
                known: goods[good].known,
            })
            .collect::<Vec<_>>();
        entries.push(Entry {
            shortfall: targets.entries[index].clone(),
            share_ppm: targets.shares_ppm[index],
            members: rank_members(&members)?,
        });
    }
    Some(PreparedDiet {
        weights,
        targets,
        entries,
    })
}

/// Exact known-entry targets and one trial target per unknown good.
#[derive(Clone, Debug)]
pub struct GroupTargets {
    /// Target kcal for each profile entry, in entry order.
    pub entries: Vec<BigRational>,
    /// Known-entry shares in parts per million, in entry order.
    pub shares_ppm: Vec<u32>,
    /// Trial targets in canonical good order, before held stock is assigned.
    pub trials: Vec<Trial>,
}

/// Carve out unknown-good trials once, then allocate the remainder to known entries.
///
/// Class trial weights are shared over all members and summed with any direct
/// or overlapping-class weights for the same good. Known class entries retain
/// their authored weight, while direct goods use their culture's taste factor.
#[must_use]
pub fn group_targets(
    total: &BigRational,
    entries: &[WeightEntry],
    goods: &[Knowledge],
    trial_pm: u16,
    wealth_pm: u16,
) -> Option<GroupTargets> {
    let zero = BigRational::from_integer(0.into());
    if total < &zero || trial_pm > 1000 || wealth_pm > 1000 {
        return None;
    }
    let mut known_weights = vec![0_u128; entries.len()];
    let mut unknown_weights = vec![zero.clone(); goods.len()];
    for (index, entry) in entries.iter().enumerate() {
        if entry.members.is_empty()
            || (!entry.class && entry.members.len() != 1)
            || entry.members.iter().any(|&good| good >= goods.len())
        {
            return None;
        }
        if entry.class {
            if entry.members.iter().any(|&good| goods[good].known) {
                known_weights[index] = u128::from(entry.share_pm) * 1000;
            }
            let weight = BigRational::new(
                (u128::from(entry.share_pm) * 1000).into(),
                entry.members.len().into(),
            );
            for &good in &entry.members {
                if !goods[good].known && goods[good].present {
                    unknown_weights[good] += &weight;
                }
            }
        } else {
            let good = entry.members[0];
            if goods[good].known {
                if goods[good].factor_pm == 0 {
                    return None;
                }
                known_weights[index] =
                    u128::from(entry.share_pm) * u128::from(goods[good].factor_pm);
            } else if goods[good].present {
                unknown_weights[good] += BigInt::from(entry.share_pm) * BigInt::from(1000);
            }
        }
    }
    let known_total = known_weights
        .iter()
        .try_fold(0_u128, |sum, value| sum.checked_add(*value))?;
    let denominator = unknown_weights.iter().fold(
        BigRational::from_integer(known_total.into()),
        |sum, weight| sum + weight,
    );
    let mut shares = vec![0_u32; entries.len()];
    if known_total > 0 {
        let mut remainders = Vec::with_capacity(entries.len());
        let mut assigned = 0_u32;
        for (index, weight) in known_weights.iter().enumerate() {
            let scaled = weight.checked_mul(1_000_000)?;
            shares[index] = u32::try_from(scaled / known_total).ok()?;
            assigned = assigned.checked_add(shares[index])?;
            remainders.push((index, scaled % known_total));
        }
        remainders.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
        for &(index, _) in remainders
            .iter()
            .take(usize::try_from(1_000_000_u32.checked_sub(assigned)?).ok()?)
        {
            shares[index] += 1;
        }
    }
    let mut trials = Vec::new();
    let mut trial_sum = zero.clone();
    if denominator > zero && trial_pm > 0 {
        for (good, weight) in unknown_weights.iter().enumerate() {
            if weight == &zero {
                continue;
            }
            let target = (total * weight * BigInt::from(trial_pm) * BigInt::from(wealth_pm)
                / &denominator
                / BigInt::from(1_000_000))
            .floor();
            trial_sum += &target;
            trials.push(Trial {
                good,
                shortfall: target,
            });
        }
    }
    let remaining = total - trial_sum;
    if remaining < zero {
        return None;
    }
    let targets = shares
        .iter()
        .map(|&share| &remaining * BigInt::from(share) / BigInt::from(1_000_000))
        .collect();
    Some(GroupTargets {
        entries: targets,
        shares_ppm: shares,
        trials,
    })
}

/// Add each known entry's target equally over its known members in good units.
#[must_use]
pub fn known_wanted_milli(
    entries: &[WeightEntry],
    goods: &[Knowledge],
    kcal: &[u64],
    targets: &GroupTargets,
) -> Option<Vec<u128>> {
    if entries.len() != targets.entries.len() || goods.len() != kcal.len() {
        return None;
    }
    let mut wanted = vec![BigRational::from_integer(0.into()); goods.len()];
    for (entry, target) in entries.iter().zip(&targets.entries) {
        let known = entry
            .members
            .iter()
            .copied()
            .filter(|&good| goods.get(good).is_some_and(|item| item.known))
            .collect::<Vec<_>>();
        if known.is_empty() {
            continue;
        }
        let per_good = target / BigInt::from(known.len());
        for good in known {
            if kcal[good] == 0 {
                return None;
            }
            wanted[good] += &per_good * BigInt::from(1000) / BigInt::from(kcal[good]);
        }
    }
    wanted
        .into_iter()
        .map(|value| u128::try_from(value.floor().to_integer()).ok())
        .collect()
}

/// An unknown present good's trial shortfall.
#[derive(Clone, Debug)]
pub struct Trial {
    /// Index in goods order.
    pub good: usize,
    /// Nominal trial target, or its remainder after held kcal is subtracted.
    pub shortfall: BigRational,
}

/// Reduce each unknown good's single trial by its held energy once.
#[must_use]
pub fn trial_shortfalls(trials: &[Trial], held_kcal: &[BigRational]) -> Option<Vec<Trial>> {
    let zero = BigRational::from_integer(0.into());
    let mut seen = vec![false; held_kcal.len()];
    trials
        .iter()
        .map(|trial| {
            let held = held_kcal.get(trial.good)?;
            if *held < zero || trial.shortfall < zero || seen[trial.good] {
                return None;
            }
            seen[trial.good] = true;
            Some(Trial {
                good: trial.good,
                shortfall: (&trial.shortfall - held).max(zero.clone()),
            })
        })
        .collect()
}

/// A known direct or class entry, after assigning held stock.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Remaining kcal target.
    pub shortfall: BigRational,
    /// Share among known entries, in parts per million.
    pub share_ppm: u32,
    /// Eligible known goods, in effective-price order.
    pub members: Vec<usize>,
}

/// Held whole units assigned to each entry and the resulting shared limits.
#[derive(Clone, Debug)]
pub struct HeldAssignment {
    /// Each entry's assigned whole units, indexed by good.
    pub assigned: Vec<Vec<u128>>,
    /// Each entry's assigned pantry and owned-stock energy, indexed by good.
    pub assigned_other: Vec<Vec<BigRational>>,
    /// Entries with their remaining targets, ready for order conversion.
    pub entries: Vec<Entry>,
    /// Each good's person limit after all its held units, assigned or not.
    pub limits: Vec<u128>,
}

/// Assign known holdings once, in entry order and each entry's member rank.
#[must_use]
pub fn assign_held(
    kcal: &[u64],
    held: &[u128],
    person_limits: &[u128],
    entries: &[Entry],
) -> Option<HeldAssignment> {
    let other = vec![BigRational::from_integer(0.into()); held.len()];
    assign_held_with_other(kcal, held, &other, person_limits, entries)
}

/// Assign whole stock and additional held energy once across ordered entries.
#[must_use]
pub fn assign_held_with_other(
    kcal: &[u64],
    held: &[u128],
    other_kcal: &[BigRational],
    person_limits: &[u128],
    entries: &[Entry],
) -> Option<HeldAssignment> {
    if kcal.len() != held.len()
        || held.len() != person_limits.len()
        || held.len() != other_kcal.len()
    {
        return None;
    }
    let zero = BigRational::from_integer(0.into());
    if other_kcal.iter().any(|amount| amount < &zero) {
        return None;
    }
    let mut available = held.to_vec();
    let mut available_other = other_kcal.to_vec();
    let mut assigned = Vec::with_capacity(entries.len());
    let mut assigned_other = Vec::with_capacity(entries.len());
    let mut remaining_entries = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.shortfall < zero {
            return None;
        }
        let mut shortfall = entry.shortfall.clone();
        let mut row = vec![0_u128; held.len()];
        let mut other_row = vec![zero.clone(); held.len()];
        for &good in &entry.members {
            if good >= kcal.len() || kcal[good] == 0 {
                return None;
            }
            let energy = shortfall.clone().min(available_other[good].clone());
            available_other[good] -= &energy;
            shortfall -= &energy;
            other_row[good] += energy;
            let units = u128::try_from((&shortfall / BigInt::from(kcal[good])).ceil().to_integer())
                .ok()?
                .min(available[good]);
            row[good] = row[good].checked_add(units)?;
            available[good] -= units;
            shortfall =
                (shortfall - BigInt::from(units) * BigInt::from(kcal[good])).max(zero.clone());
        }
        assigned.push(row);
        assigned_other.push(other_row);
        remaining_entries.push(Entry {
            shortfall,
            share_ppm: entry.share_ppm,
            members: entry.members.clone(),
        });
    }
    Some(HeldAssignment {
        assigned,
        assigned_other,
        entries: remaining_entries,
        limits: person_limits
            .iter()
            .zip(held)
            .map(|(limit, held)| limit.saturating_sub(*held))
            .collect(),
    })
}

/// Inputs shared by both market snapshots when converting diet targets.
pub struct FoodConversion<'a> {
    /// Whole kcal room before deducting any held foods.
    pub total: &'a BigRational,
    /// Kcal per unit in good order.
    pub kcal: &'a [u64],
    /// Whole held units in good order.
    pub held: &'a [u128],
    /// Pantry and other held energy in good order.
    pub other_kcal: &'a [BigRational],
    /// Person limits in good order.
    pub person_limits: &'a [u128],
    /// Known entries, in profile order and member price rank.
    pub entries: &'a [Entry],
    /// Unknown-good trials, before deducting held energy.
    pub trials: &'a [Trial],
}

/// Convert assigned units and fractional pantry energy to whole-kcal meal rows.
#[must_use]
pub fn meal_rows(
    assignment: &HeldAssignment,
    kcal: &[u64],
    pantry: &[u64],
) -> Option<Vec<Vec<u128>>> {
    if kcal.len() != pantry.len() || assignment.assigned.len() != assignment.assigned_other.len() {
        return None;
    }
    let mut rows = vec![vec![0_u128; kcal.len()]; assignment.assigned.len()];
    for (index, (whole, other)) in assignment
        .assigned
        .iter()
        .zip(&assignment.assigned_other)
        .enumerate()
    {
        if whole.len() != kcal.len() || other.len() != kcal.len() {
            return None;
        }
        for good in 0..kcal.len() {
            rows[index][good] = whole[good].checked_mul(u128::from(kcal[good]))?;
        }
    }
    for good in 0..kcal.len() {
        let mut sum = BigRational::from_integer(0.into());
        let mut floor_sum = 0_u128;
        let mut remainders = Vec::new();
        for (index, row) in assignment.assigned_other.iter().enumerate() {
            let amount = &row[good];
            if amount < &BigRational::from_integer(0.into()) {
                return None;
            }
            sum += amount;
            let whole = u128::try_from(amount.floor().to_integer()).ok()?;
            floor_sum = floor_sum.checked_add(whole)?;
            rows[index][good] = rows[index][good].checked_add(whole)?;
            remainders.push((index, amount - BigInt::from(whole)));
        }
        if sum > BigRational::from_integer(pantry[good].into()) {
            return None;
        }
        let rounded = u128::try_from(sum.floor().to_integer()).ok()?;
        remainders.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for &(index, _) in remainders
            .iter()
            .take(usize::try_from(rounded.checked_sub(floor_sum)?).ok()?)
        {
            rows[index][good] = rows[index][good].checked_add(1)?;
        }
    }
    Some(rows)
}

/// Place whole-unit orders, sharing held stock, good limits and trial room.
#[must_use]
pub fn convert_food(input: &FoodConversion<'_>) -> Option<Vec<u128>> {
    if input.kcal.len() != input.held.len() || input.kcal.len() != input.other_kcal.len() {
        return None;
    }
    let held_energy = input
        .kcal
        .iter()
        .zip(input.held)
        .zip(input.other_kcal)
        .map(|((&kcal, &units), other)| other + BigInt::from(kcal) * BigInt::from(units))
        .collect::<Vec<_>>();
    let allocation = assign_held_with_other(
        input.kcal,
        input.held,
        input.other_kcal,
        input.person_limits,
        input.entries,
    )?;
    if input.trials.is_empty() {
        return orders_without_trials(input.kcal, &allocation.limits, &allocation.entries);
    }
    let zero = BigRational::from_integer(0.into());
    let held_total = held_energy
        .iter()
        .fold(zero.clone(), |sum, held| sum + held);
    let room = (input.total - held_total).max(zero).floor().to_integer();
    let room = u128::try_from(room).ok()?;
    let trials = trial_shortfalls(input.trials, &held_energy)?;
    joint_orders(
        room,
        input.kcal,
        &allocation.limits,
        &trials,
        &allocation.entries,
    )
}

/// Allocate realised kcal among entry-assigned and then unassigned food.
/// Targets exclude trial carve-outs; rows use good indices and member rank.
#[must_use]
pub fn meal_distribution(
    realised: u128,
    targets: &[BigRational],
    assigned: &[Vec<u128>],
    members: &[Vec<usize>],
    unassigned: &[u128],
) -> Option<Vec<u128>> {
    let zero = BigRational::from_integer(0.into());
    if targets.len() != assigned.len()
        || targets.len() != members.len()
        || targets.iter().any(|target| target < &zero)
        || assigned.iter().any(|row| row.len() != unassigned.len())
        || members
            .iter()
            .flatten()
            .any(|&good| good >= unassigned.len())
    {
        return None;
    }
    let target_sum = targets.iter().fold(zero, |sum, value| sum + value);
    if target_sum > BigRational::from_integer(realised.into()) {
        return None;
    }
    let total_target = u128::try_from(target_sum.floor().to_integer()).ok()?;
    let mut deficits = Vec::with_capacity(targets.len());
    let mut fractions = Vec::with_capacity(targets.len());
    let mut allocated = 0_u128;
    for (index, target) in targets.iter().enumerate() {
        let whole = u128::try_from(target.floor().to_integer()).ok()?;
        allocated = allocated.checked_add(whole)?;
        deficits.push(whole);
        fractions.push((index, target - BigInt::from(whole)));
    }
    fractions.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for &(index, _) in fractions
        .iter()
        .take(usize::try_from(total_target.checked_sub(allocated)?).ok()?)
    {
        deficits[index] = deficits[index].checked_add(1)?;
    }
    let mut remaining = assigned.to_vec();
    let mut eaten = vec![0_u128; unassigned.len()];
    let mut left = realised;
    while left > 0 {
        let next = (0..deficits.len())
            .filter(|&index| {
                deficits[index] > 0
                    && members[index]
                        .iter()
                        .any(|&good| remaining[index][good] > 0)
            })
            .max_by(|&a, &b| deficits[a].cmp(&deficits[b]).then(b.cmp(&a)));
        let Some(index) = next else { break };
        for &good in &members[index] {
            let amount = remaining[index][good].min(deficits[index]).min(left);
            remaining[index][good] -= amount;
            deficits[index] -= amount;
            left -= amount;
            eaten[good] = eaten[good].checked_add(amount)?;
        }
    }
    for stock in [
        unassigned.to_vec(),
        remaining
            .into_iter()
            .try_fold(vec![0_u128; unassigned.len()], |mut sum, row| {
                for (slot, amount) in sum.iter_mut().zip(row) {
                    *slot = slot.checked_add(amount)?;
                }
                Some(sum)
            })?,
    ] {
        let available = stock
            .iter()
            .try_fold(0_u128, |sum, amount| sum.checked_add(*amount))?;
        let amount = left.min(available);
        let portions = crate::apportion_food(amount, &stock).ok()?;
        for (total, portion) in eaten.iter_mut().zip(portions) {
            *total = total.checked_add(portion)?;
        }
        left -= amount;
    }
    (left == 0).then_some(eaten)
}

/// A diet-class member's price, kcal and culture-specific knowledge and taste.
#[derive(Clone, Copy, Debug)]
pub struct Member {
    /// Index in canonical good order.
    pub good: usize,
    /// Opening price in any common integer unit.
    pub price: u64,
    /// Food energy in kcal per unit.
    pub kcal: u64,
    /// Culture's taste factor in per-mille.
    pub factor_pm: u16,
    /// Whether the culture knows this good.
    pub known: bool,
}

/// Rank known members by price per taste-weighted kcal, breaking ties by good order.
#[must_use]
pub fn rank_members(members: &[Member]) -> Option<Vec<usize>> {
    if members
        .iter()
        .any(|member| member.kcal == 0 || (member.known && member.factor_pm == 0))
    {
        return None;
    }
    let mut known: Vec<_> = members.iter().filter(|member| member.known).collect();
    known.sort_by(|a, b| {
        let left = u128::from(a.price)
            .checked_mul(u128::from(b.kcal))
            .and_then(|value| value.checked_mul(u128::from(b.factor_pm)));
        let right = u128::from(b.price)
            .checked_mul(u128::from(a.kcal))
            .and_then(|value| value.checked_mul(u128::from(a.factor_pm)));
        let order = match (left, right) {
            (Some(left), Some(right)) => left.cmp(&right),
            _ => (BigUint::from(a.price) * BigUint::from(b.kcal) * BigUint::from(b.factor_pm)).cmp(
                &(BigUint::from(b.price) * BigUint::from(a.kcal) * BigUint::from(a.factor_pm)),
            ),
        };
        order.then_with(|| a.good.cmp(&b.good))
    });
    Some(known.into_iter().map(|member| member.good).collect())
}

/// Convert entries without trials in entry order, sharing each good's limit.
#[must_use]
pub fn orders_without_trials(
    kcal: &[u64],
    limits: &[u128],
    entries: &[Entry],
) -> Option<Vec<u128>> {
    let zero = BigRational::from_integer(0.into());
    if kcal.len() != limits.len()
        || entries.iter().any(|entry| {
            entry.shortfall < zero
                || entry
                    .members
                    .iter()
                    .any(|&good| good >= kcal.len() || kcal[good] == 0)
        })
    {
        return None;
    }
    let mut remaining = limits.to_vec();
    let mut orders = vec![0_u128; kcal.len()];
    for entry in entries {
        let mut shortfall = entry.shortfall.clone();
        for &good in &entry.members {
            if shortfall == zero {
                break;
            }
            let unit = u128::from(kcal[good]);
            let wanted =
                u128::try_from((&shortfall / BigInt::from(unit)).ceil().to_integer()).ok()?;
            let units = wanted.min(remaining[good]);
            orders[good] = orders[good].checked_add(units)?;
            remaining[good] -= units;
            shortfall = (shortfall - BigInt::from(units) * BigInt::from(unit)).max(zero.clone());
        }
    }
    Some(orders)
}

/// Convert a group containing trials to whole-good orders inside its kcal room.
///
/// Trials use good order, then known entries use the same fixed post-trial
/// budget. Remaining room goes to the entry with the largest unmet target,
/// using its highest-ranked member that has room and fits. `limits` are each
/// good's person limit less its held units, shared by every row.
#[must_use]
pub fn joint_orders(
    room: u128,
    kcal: &[u64],
    limits: &[u128],
    trials: &[Trial],
    entries: &[Entry],
) -> Option<Vec<u128>> {
    let zero = BigRational::from_integer(0.into());
    if kcal.len() != limits.len()
        || trials
            .iter()
            .any(|row| row.good >= kcal.len() || row.shortfall < zero || kcal[row.good] == 0)
        || entries.iter().any(|row| {
            row.shortfall < zero
                || row.share_ppm > 1_000_000
                || row
                    .members
                    .iter()
                    .any(|&good| good >= kcal.len() || kcal[good] == 0)
        })
        || entries
            .iter()
            .try_fold(0_u32, |sum, entry| sum.checked_add(entry.share_ppm))?
            > 1_000_000
    {
        return None;
    }
    let mut left = room;
    let mut remaining = limits.to_vec();
    let mut orders = vec![0_u128; kcal.len()];
    let mut trials = trials.to_vec();
    trials.sort_by_key(|row| row.good);
    for trial in &trials {
        let unit = u128::from(kcal[trial.good]);
        let wanted =
            u128::try_from((&trial.shortfall / BigInt::from(unit)).ceil().to_integer()).ok()?;
        let units = wanted.min(remaining[trial.good]).min(left / unit);
        orders[trial.good] = orders[trial.good].checked_add(units)?;
        remaining[trial.good] -= units;
        left -= units * unit;
    }
    let known_room = left;
    let mut unmet = Vec::with_capacity(entries.len());
    for entry in entries {
        let budget = BigRational::new(
            BigInt::from(known_room) * BigInt::from(entry.share_ppm),
            1_000_000.into(),
        );
        let mut allocation = entry.shortfall.clone().min(budget);
        let mut earned = zero.clone();
        for &good in &entry.members {
            let unit = u128::from(kcal[good]);
            let wanted =
                u128::try_from((&allocation / BigInt::from(unit)).floor().to_integer()).ok()?;
            let units = wanted.min(remaining[good]).min(left / unit);
            orders[good] = orders[good].checked_add(units)?;
            remaining[good] -= units;
            left -= units * unit;
            let provided = BigRational::from_integer(BigInt::from(units) * BigInt::from(unit));
            allocation -= &provided;
            earned += provided;
        }
        unmet.push((&entry.shortfall - earned).max(zero.clone()));
    }
    loop {
        let mut candidates = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            if unmet[index] == zero {
                continue;
            }
            if let Some(&good) = entry
                .members
                .iter()
                .find(|&&good| remaining[good] > 0 && u128::from(kcal[good]) <= left)
            {
                candidates.push((index, good));
            }
        }
        candidates.sort_by(|a, b| unmet[b.0].cmp(&unmet[a.0]).then_with(|| a.0.cmp(&b.0)));
        let Some(&(entry, good)) = candidates.first() else {
            break;
        };
        let unit = u128::from(kcal[good]);
        let ceiling = if let Some((other, _)) = candidates.get(1) {
            (&unmet[entry] - &unmet[*other]).max(zero.clone())
        } else {
            unmet[entry].clone()
        };
        let run = u128::try_from((ceiling / BigInt::from(unit)).ceil().to_integer())
            .ok()?
            .max(1);
        let units = run.min(remaining[good]).min(left / unit);
        orders[good] = orders[good].checked_add(units)?;
        remaining[good] -= units;
        left -= units * unit;
        unmet[entry] = (&unmet[entry] - BigInt::from(units) * BigInt::from(unit)).max(zero.clone());
    }
    Some(orders)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn q(n: i64) -> BigRational {
        BigRational::from_integer(n.into())
    }

    #[test]
    fn held_direct_milk_is_not_reused_by_overlapping_classes() {
        let entries = vec![
            Entry {
                shortfall: q(3000),
                share_ppm: 333_334,
                members: vec![0],
            },
            Entry {
                shortfall: q(3000),
                share_ppm: 333_333,
                members: vec![0, 1],
            },
            Entry {
                shortfall: q(3000),
                share_ppm: 333_333,
                members: vec![0, 1],
            },
        ];
        let result = assign_held(&[3000, 1850], &[1, 0], &[10, 10], &entries).unwrap();
        assert_eq!(result.assigned, vec![vec![1, 0], vec![0, 0], vec![0, 0]]);
        assert_eq!(
            result
                .entries
                .iter()
                .map(|entry| entry.shortfall.clone())
                .collect::<Vec<_>>(),
            vec![q(0), q(3000), q(3000)]
        );
        assert_eq!(result.limits, vec![9, 10]);
        assert_eq!(
            orders_without_trials(&[3000, 1850], &result.limits, &result.entries),
            Some(vec![2, 0])
        );
    }

    #[test]
    fn pantry_energy_is_not_reused_across_overlapping_entries() {
        let entries = vec![
            Entry {
                shortfall: q(100),
                share_ppm: 500_000,
                members: vec![0],
            },
            Entry {
                shortfall: q(100),
                share_ppm: 500_000,
                members: vec![0],
            },
        ];
        let result = assign_held_with_other(&[100], &[0], &[q(150)], &[10], &entries).unwrap();
        assert_eq!(result.assigned_other, vec![vec![q(100)], vec![q(50)]]);
        assert_eq!(result.entries[0].shortfall, q(0));
        assert_eq!(result.entries[1].shortfall, q(50));
    }

    #[test]
    fn fractional_pantry_assignment_preserves_whole_kcal() {
        let half = BigRational::new(1.into(), 2.into());
        let entries = vec![
            Entry {
                shortfall: half.clone(),
                share_ppm: 500_000,
                members: vec![0],
            },
            Entry {
                shortfall: half,
                share_ppm: 500_000,
                members: vec![0],
            },
        ];
        let assignment = assign_held_with_other(&[100], &[0], &[q(1)], &[10], &entries).unwrap();
        assert_eq!(
            meal_rows(&assignment, &[100], &[1]),
            Some(vec![vec![1], vec![0]])
        );
    }

    #[test]
    fn conversion_shares_room_between_known_class_and_one_trial() {
        let total = q(1000);
        let kcal = [100, 100];
        let held = [0, 0];
        let other = [q(0), q(0)];
        let limits = [20, 20];
        let entries = [Entry {
            shortfall: q(960),
            share_ppm: 1_000_000,
            members: vec![0],
        }];
        let trials = [Trial {
            good: 1,
            shortfall: q(40),
        }];
        let input = FoodConversion {
            total: &total,
            kcal: &kcal,
            held: &held,
            other_kcal: &other,
            person_limits: &limits,
            entries: &entries,
            trials: &trials,
        };
        assert_eq!(convert_food(&input), Some(vec![9, 1]));
        let held_trial = [0, 1];
        let input_with_trial = FoodConversion {
            held: &held_trial,
            ..input
        };
        assert_eq!(convert_food(&input_with_trial), Some(vec![9, 0]));
    }

    #[test]
    fn all_unknown_group_leaves_the_nontrial_target_unassigned() {
        let entries = [WeightEntry {
            share_pm: 1000,
            class: true,
            members: vec![0, 1],
        }];
        let goods = [Knowledge {
            known: false,
            present: true,
            factor_pm: 0,
        }; 2];
        let result = group_targets(&q(1000), &entries, &goods, 100, 1000).unwrap();
        assert_eq!(result.entries, vec![q(0)]);
        assert_eq!(
            result
                .trials
                .iter()
                .map(|trial| trial.shortfall.clone())
                .collect::<Vec<_>>(),
            vec![q(50), q(50)]
        );
        assert_eq!(
            known_wanted_milli(&entries, &goods, &[100, 100], &result),
            Some(vec![0, 0])
        );
        let no_trials = group_targets(&q(1000), &entries, &goods, 0, 1000).unwrap();
        assert!(no_trials.trials.is_empty());
    }

    #[test]
    fn class_wanted_history_splits_kcal_equally_not_units() {
        let entries = [WeightEntry {
            share_pm: 1000,
            class: true,
            members: vec![0, 1],
        }];
        let goods = [Knowledge {
            known: true,
            present: true,
            factor_pm: 1000,
        }; 2];
        let targets = group_targets(&q(8000), &entries, &goods, 100, 1000).unwrap();
        assert_eq!(
            known_wanted_milli(&entries, &goods, &[1000, 2000], &targets),
            Some(vec![4000, 2000])
        );
    }

    #[test]
    fn meal_closes_largest_deficit_then_eats_unassigned_food() {
        let eaten = meal_distribution(
            100,
            &[q(60), q(40)],
            &[vec![100, 0, 0], vec![0, 20, 0]],
            &[vec![0], vec![1]],
            &[0, 0, 100],
        )
        .unwrap();
        assert_eq!(eaten, vec![60, 20, 20]);
    }

    #[test]
    fn unassigned_seaweed_and_two_equal_foods_feed_the_rest() {
        let eaten =
            meal_distribution(100, &[q(100)], &[vec![0, 0]], &[vec![0]], &[100, 100]).unwrap();
        assert_eq!(eaten, vec![50, 50]);
        let seaweed =
            meal_distribution(100, &[q(100)], &[vec![0, 0]], &[vec![0]], &[0, 100]).unwrap();
        assert_eq!(seaweed, vec![0, 100]);
    }

    #[test]
    fn meal_target_remainder_uses_entry_order_on_ties() {
        let half = BigRational::new(1.into(), 2.into());
        let eaten = meal_distribution(
            1,
            &[half.clone(), half],
            &[vec![1, 0], vec![0, 1]],
            &[vec![0], vec![1]],
            &[0, 0],
        )
        .unwrap();
        assert_eq!(eaten, vec![1, 0]);
    }

    #[test]
    fn meal_trial_portion_eats_unassigned_before_entry_surplus() {
        let eaten =
            meal_distribution(1000, &[q(900)], &[vec![1000, 0]], &[vec![0]], &[0, 100]).unwrap();
        assert_eq!(eaten, vec![900, 100]);
    }

    #[test]
    fn meal_uses_assigned_surplus_after_unassigned_food_is_exhausted() {
        let eaten = meal_distribution(
            100,
            &[q(50), q(50)],
            &[vec![90, 0, 0], vec![0, 0, 0]],
            &[vec![0], vec![1]],
            &[0, 0, 10],
        )
        .unwrap();
        assert_eq!(eaten, vec![90, 0, 10]);
    }

    #[test]
    fn unknown_class_trials_leave_the_remainder_to_known_entries() {
        let entries = [
            WeightEntry {
                share_pm: 500,
                class: false,
                members: vec![0],
            },
            WeightEntry {
                share_pm: 500,
                class: true,
                members: vec![1, 2],
            },
        ];
        let goods = [
            Knowledge {
                known: true,
                present: true,
                factor_pm: 1000,
            },
            Knowledge {
                known: false,
                present: true,
                factor_pm: 1000,
            },
            Knowledge {
                known: false,
                present: true,
                factor_pm: 1000,
            },
        ];
        let targets = group_targets(&q(1000), &entries, &goods, 100, 1000).unwrap();
        assert_eq!(targets.entries, [q(950), q(0)]);
        assert_eq!(targets.shares_ppm, [1_000_000, 0]);
        assert_eq!(
            targets
                .trials
                .iter()
                .map(|trial| (trial.good, trial.shortfall.clone()))
                .collect::<Vec<_>>(),
            [(1, q(25)), (2, q(25))]
        );
        assert_eq!(
            known_wanted_milli(&entries, &goods, &[100, 100, 100], &targets),
            Some(vec![9500, 0, 0])
        );
        let mut unknown = goods;
        unknown[0].known = false;
        unknown[0].present = false;
        let all_unknown = group_targets(&q(1000), &entries, &unknown, 100, 1000).unwrap();
        assert_eq!(all_unknown.entries, [q(0), q(0)]);
    }

    #[test]
    fn overlapping_entries_make_one_combined_trial() {
        let entries = [
            WeightEntry {
                share_pm: 600,
                class: false,
                members: vec![0],
            },
            WeightEntry {
                share_pm: 100,
                class: false,
                members: vec![1],
            },
            WeightEntry {
                share_pm: 100,
                class: true,
                members: vec![1, 2],
            },
            WeightEntry {
                share_pm: 200,
                class: true,
                members: vec![1, 2, 3, 4, 5, 6],
            },
        ];
        let mut goods = vec![
            Knowledge {
                known: true,
                present: true,
                factor_pm: 1000
            };
            7
        ];
        goods[1].known = false;
        let targets = group_targets(&q(10_000), &entries, &goods, 100, 1000).unwrap();
        assert_eq!(targets.trials.len(), 1);
        assert_eq!(
            (targets.trials[0].good, targets.trials[0].shortfall.clone()),
            (1, q(169))
        );
        let mut held = vec![q(0); 7];
        held[1] = q(3000);
        assert_eq!(
            trial_shortfalls(&targets.trials, &held).unwrap()[0].shortfall,
            q(0)
        );
        assert_eq!(
            targets
                .entries
                .iter()
                .cloned()
                .fold(q(0), |sum, target| sum + target),
            q(9831)
        );
    }
    #[test]
    fn diet_order_puts_direct_goods_before_canonical_class_keys() {
        let rules = crate::fixtures::shipped();
        let profile = BTreeMap::from([
            ("fish".into(), 10),
            ("oats".into(), 10),
            ("dairy".into(), 10),
            ("cow_milk".into(), 10),
        ]);
        let ordered = profile_order(&rules, &profile).unwrap();
        assert_eq!(
            ordered
                .iter()
                .map(|entry| entry.id.as_str())
                .collect::<Vec<_>>(),
            ["oats", "cow_milk", "dairy", "fish"]
        );
    }

    #[test]
    fn rules_accept_diet_food_classes_and_reject_unknown_entries() {
        let mut rules = crate::fixtures::shipped();
        let milk_share = rules.diet_profiles["peasant"]["dairy"];
        rules.validate("fixture").unwrap();
        let profile = rules.diet_profiles.get_mut("peasant").unwrap();
        profile.remove("dairy");
        profile.insert("missing_food".into(), milk_share);
        assert!(rules.validate("fixture").is_err());
    }

    #[test]
    fn prepared_diet_ranks_known_dairy_and_excludes_unknown_members() {
        let rules = crate::fixtures::shipped();
        let profile = BTreeMap::from([("dairy".into(), 1000)]);
        let mut knowledge = vec![
            Knowledge {
                known: true,
                present: true,
                factor_pm: 1000
            };
            rules.goods.len()
        ];
        let mut prices = vec![10_000; rules.goods.len()];
        let cow = rules
            .goods
            .iter()
            .position(|good| good.id == "cow_milk")
            .unwrap();
        let butter = rules
            .goods
            .iter()
            .position(|good| good.id == "butter")
            .unwrap();
        let buttermilk = rules
            .goods
            .iter()
            .position(|good| good.id == "buttermilk")
            .unwrap();
        prices[cow] = 60;
        prices[buttermilk] = 20;
        prices[butter] = 1;
        knowledge[butter].known = false;
        let prepared =
            prepare_diet(&rules, &profile, &knowledge, &prices, &q(9000), 100, 1000).unwrap();
        assert_eq!(prepared.entries[0].members[0], buttermilk);
        assert!(!prepared.entries[0].members.contains(&butter));
        assert_eq!(prepared.targets.trials.len(), 1);
        assert_eq!(prepared.targets.trials[0].good, butter);
        let wanted = wanted_members(&prepared.weights, &knowledge, 100).unwrap();
        assert!(wanted[cow] && wanted[buttermilk] && wanted[butter]);
        let no_trials = wanted_members(&prepared.weights, &knowledge, 0).unwrap();
        assert!(!no_trials[butter]);
    }

    #[test]
    fn dairy_orders_five_buttermilk_when_milk_is_dearer_per_kcal() {
        let rules = crate::fixtures::shipped();
        let profile = BTreeMap::from([("dairy".into(), 1000)]);
        let knowledge = vec![
            Knowledge {
                known: true,
                present: true,
                factor_pm: 1000
            };
            rules.goods.len()
        ];
        let prices = rules
            .goods
            .iter()
            .map(|good| good.base_price)
            .collect::<Vec<_>>();
        let total = q(9000);
        let prepared =
            prepare_diet(&rules, &profile, &knowledge, &prices, &total, 100, 1000).unwrap();
        let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
        let held = vec![0_u128; rules.goods.len()];
        let other = vec![q(0); rules.goods.len()];
        let limits = vec![10_u128; rules.goods.len()];
        let orders = convert_food(&FoodConversion {
            total: &total,
            kcal: &kcal,
            held: &held,
            other_kcal: &other,
            person_limits: &limits,
            entries: &prepared.entries,
            trials: &prepared.targets.trials,
        })
        .unwrap();
        let buttermilk = rules
            .goods
            .iter()
            .position(|good| good.id == "buttermilk")
            .unwrap();
        assert_eq!(orders[buttermilk], 5);
        assert_eq!(orders.iter().sum::<u128>(), 5);
    }

    #[test]
    fn prepared_overlapping_diet_orders_one_trial_and_counts_held_once() {
        let rules = crate::fixtures::shipped();
        let profile = BTreeMap::from([
            ("oats".into(), 600),
            ("cow_milk".into(), 100),
            ("milk".into(), 100),
            ("dairy".into(), 200),
        ]);
        let mut knowledge = vec![
            Knowledge {
                known: true,
                present: true,
                factor_pm: 1000
            };
            rules.goods.len()
        ];
        let cow = rules
            .goods
            .iter()
            .position(|good| good.id == "cow_milk")
            .unwrap();
        knowledge[cow].known = false;
        let prices = rules
            .goods
            .iter()
            .map(|good| good.base_price)
            .collect::<Vec<_>>();
        let total = q(10_000);
        let prepared =
            prepare_diet(&rules, &profile, &knowledge, &prices, &total, 100, 1000).unwrap();
        assert_eq!(prepared.targets.trials[0].shortfall, q(169));
        let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
        let mut held = vec![0_u128; rules.goods.len()];
        let other = vec![q(0); rules.goods.len()];
        let limits = vec![100_u128; rules.goods.len()];
        let make_orders = |held: &[u128]| {
            convert_food(&FoodConversion {
                total: &total,
                kcal: &kcal,
                held,
                other_kcal: &other,
                person_limits: &limits,
                entries: &prepared.entries,
                trials: &prepared.targets.trials,
            })
            .unwrap()
        };
        assert_eq!(make_orders(&held)[cow], 1);
        held[cow] = 1;
        assert_eq!(make_orders(&held)[cow], 0);
    }
    #[test]
    fn taste_can_reorder_known_dairy_without_ordering_unknowns() {
        let mut members = [
            Member {
                good: 0,
                price: 90,
                kcal: 1800,
                factor_pm: 1000,
                known: true,
            },
            Member {
                good: 1,
                price: 250,
                kcal: 3250,
                factor_pm: 1000,
                known: true,
            },
            Member {
                good: 2,
                price: 1,
                kcal: 1000,
                factor_pm: 1000,
                known: false,
            },
        ];
        assert_eq!(rank_members(&members), Some(vec![0, 1]));
        members[1].factor_pm = 2000;
        assert_eq!(rank_members(&members), Some(vec![1, 0]));
    }
    #[test]
    fn trial_and_known_class_share_the_same_room() {
        let trials = [Trial {
            good: 1,
            shortfall: q(40),
        }];
        let entries = [Entry {
            shortfall: q(960),
            share_ppm: 1_000_000,
            members: vec![0],
        }];
        assert_eq!(
            joint_orders(1000, &[100, 100], &[20, 20], &trials, &entries),
            Some(vec![9, 1])
        );
    }
    #[test]
    fn no_trials_round_each_entry_up_without_reusing_a_limit() {
        let entries = [
            Entry {
                shortfall: q(301),
                share_ppm: 0,
                members: vec![0],
            },
            Entry {
                shortfall: q(300),
                share_ppm: 0,
                members: vec![0, 1],
            },
        ];
        assert_eq!(
            orders_without_trials(&[300, 200], &[2, 3], &entries),
            Some(vec![2, 2])
        );
    }
    #[test]
    fn known_entries_use_a_fixed_budget_and_the_remainder_fits() {
        let entries = [
            Entry {
                shortfall: q(480),
                share_ppm: 500_000,
                members: vec![0],
            },
            Entry {
                shortfall: q(480),
                share_ppm: 500_000,
                members: vec![1],
            },
        ];
        assert_eq!(
            joint_orders(900, &[250, 150], &[20, 20], &[], &entries),
            Some(vec![1, 4])
        );
    }
    #[test]
    fn class_chooses_a_lower_ranked_member_that_fits_and_shares_limits() {
        let entries = [Entry {
            shortfall: q(200),
            share_ppm: 1_000_000,
            members: vec![0, 1],
        }];
        assert_eq!(
            joint_orders(100, &[200, 100], &[1, 1], &[], &entries),
            Some(vec![0, 1])
        );
        let entries = [
            Entry {
                shortfall: q(100),
                share_ppm: 500_000,
                members: vec![0],
            },
            Entry {
                shortfall: q(100),
                share_ppm: 500_000,
                members: vec![0],
            },
        ];
        assert_eq!(
            joint_orders(200, &[100], &[1], &[], &entries),
            Some(vec![1])
        );
    }
}
