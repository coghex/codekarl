//! Rank diet members and allocate food orders and keep-time limits.

use super::{
    Entry, FoodConversion, FoodOrder, FoodUse, HeldAssignment, KeepRoom, KnownRoom, PreparedDiet,
    Purchase, Trial, assign_held_with_other, share_out, split_trial_units, trial_weights,
};
use crate::supply::fill;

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

/// The exact 256-bit product of two machine words, as (high, low) halves so that tuples compare in numeric order.
fn wide_mul(a: u128, b: u128) -> (u128, u128) {
    let mask = u128::from(u64::MAX);
    let (a_high, a_low) = (a >> 64, a & mask);
    let (b_high, b_low) = (b >> 64, b & mask);
    let low_low = a_low * b_low;
    let cross_a = a_low * b_high;
    let cross_b = a_high * b_low;
    let high_high = a_high * b_high;
    // The middle column: the carry out of the low word and both cross products.
    let middle = (low_low >> 64) + (cross_a & mask) + (cross_b & mask);
    let low = (low_low & mask) | (middle << 64);
    let high = high_high + (cross_a >> 64) + (cross_b >> 64) + (middle >> 64);
    (high, low)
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
        // Price per taste-weighted kcal, compared by cross-multiplying exactly in 256 bits: `price_a x (kcal_b x factor_b)`
        // against `price_b x (kcal_a x factor_a)`, each factor a machine word.
        let left = wide_mul(
            u128::from(a.price),
            u128::from(b.kcal) * u128::from(b.factor_pm),
        );
        let right = wide_mul(
            u128::from(b.price),
            u128::from(a.kcal) * u128::from(a.factor_pm),
        );
        left.cmp(&right).then_with(|| a.good.cmp(&b.good))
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
    if kcal.len() != limits.len()
        || entries.iter().any(|entry| {
            entry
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
        let useful = entry.members.iter().map(|&good| u128::from(kcal[good]));
        let filled = fill(&entry.shortfall, useful, |at, asked| {
            let left = &mut remaining[entry.members[at]];
            let units = asked.min(*left);
            *left -= units;
            Ok(units)
        })
        .ok()?;
        for (&good, units) in entry.members.iter().zip(filled.units) {
            orders[good] = orders[good].checked_add(units)?;
        }
    }
    Some(orders)
}

/// Apply entry keep limits to a trial row, before the known member orders.
#[expect(
    clippy::too_many_lines,
    reason = "Held, trial and known orders share each entry's keep allowance."
)]
#[must_use]
pub fn trial_orders_with_keep_days(
    input: &FoodConversion<'_>,
    prepared: &PreparedDiet,
    keep: KeepRoom<'_>,
) -> Option<FoodUse> {
    let KeepRoom { rates, daily } = keep;
    if input.kcal.len() != rates.len() || daily.len() != prepared.weights.len() {
        return None;
    }
    let allocation = assign_held_with_other(
        input.kcal,
        input.held,
        input.other_kcal,
        input.person_limits,
        input.entries,
        Some(keep),
    )?;
    let mut food = FoodUse::assigned(&allocation, input.kcal.len())?;
    let mut limits = allocation.limits.clone();
    let mut used = vec![0_u128; daily.len()];
    for (index, entry_used) in used.iter_mut().enumerate() {
        for good in 0..rates.len() {
            if keep.left(index, good, 0)?.is_some() {
                *entry_used = entry_used.checked_add(allocation.counted[index][good])?;
            }
        }
    }
    let mut trials = input.trials.to_vec();
    trials.sort_by_key(|trial| trial.good);
    // What is at hand is set against the trials first, each food that spoils within the room its entries have left.
    for trial in &mut trials {
        let good = trial.good;
        let weights = trial_weights(&prepared.weights, good);
        if weights.iter().all(|&weight| weight == 0) {
            return None;
        }
        rates.get(good)?;
        if keep.left(0, good, 0)?.is_none() {
            (*trial, _) = food.count_on_trial(input, trial, trial.shortfall, None)?;
            continue;
        }
        let parts = share_out(trial.shortfall, &weights)?;
        let caps = weights
            .iter()
            .enumerate()
            .map(|(index, &weight)| {
                let left = keep.left(index, good, used[index])??;
                Some(if weight == 0 { 0 } else { left })
            })
            .collect::<Option<Vec<_>>>()?;
        let rooms = parts
            .into_iter()
            .zip(&caps)
            .map(|(part, &cap)| part.min(cap))
            .collect::<Vec<_>>();
        let sum = |rows: &[u128]| {
            rows.iter()
                .try_fold(0_u128, |sum, row| sum.checked_add(*row))
        };
        let (room, cap) = (sum(&rooms)?, sum(&caps)?);
        let counted;
        (*trial, counted) = food.count_on_trial(input, trial, room, Some(cap))?;
        // The last whole unit may have more than the trial wants; it uses up what the entries' other days have left.
        let within = counted.min(room);
        let slack = caps.iter().zip(&rooms).map(|(cap, room)| cap - room);
        for (kcal, rooms) in [
            (within, rooms.clone()),
            (counted - within, slack.collect::<Vec<_>>()),
        ] {
            if kcal > 0 {
                for (used, part) in used.iter_mut().zip(share_out(kcal, &rooms)?) {
                    *used = used.checked_add(part)?;
                }
            }
        }
    }
    let mut left = input.total.saturating_sub(food.counted);
    let mut orders = vec![0_u128; input.kcal.len()];
    for trial in &trials {
        let good = trial.good;
        let unit = input.kcal[good];
        let weights = trial_weights(&prepared.weights, good);
        let is_perishable = keep.left(0, good, 0)?.is_some();
        let wanted = trial.shortfall.div_ceil(u128::from(unit));
        let shares = split_trial_units(wanted, &weights)?;
        for (index, share) in shares.into_iter().enumerate() {
            if share == 0 {
                continue;
            }
            let request = share.checked_mul(u128::from(unit))?;
            let allowed = u128::from(crate::spoilage::member_allowance_whole(
                request,
                daily[index],
                used[index],
                u128::from(unit),
                rates[good],
            )?);
            let units = share
                .min(allowed)
                .min(limits[good])
                .min(left / u128::from(unit));
            orders[good] = orders[good].checked_add(units)?;
            limits[good] -= units;
            left -= units * u128::from(unit);
            if is_perishable {
                used[index] = used[index].checked_add(units.checked_mul(u128::from(unit))?)?;
            }
        }
    }
    food.order_trials(&orders)?;
    let known = KnownRoom::new(&allocation.entries, input.buying, daily, &used, &limits)?
        .beside_trials(left, true);
    food.order_known(known, input.kcal, rates)?;
    Some(food)
}

/// Allocate known diet rows with each perishable member's cumulative keep-time limit.
#[must_use]
pub fn orders_with_keep_days(
    kcal: &[u64],
    rates: &[u32],
    limits: &[u128],
    daily: &[u128],
    assignment: &HeldAssignment,
) -> Option<Vec<u128>> {
    let buying = as_ranked(&assignment.entries);
    let known = room_with_keep_days(kcal, rates, limits, daily, assignment, &buying)?;
    units_by_good(&known.orders(kcal, rates)?, kcal.len())
}

/// Entries that are bought for in the order of their members.
pub(super) fn as_ranked(entries: &[Entry]) -> Vec<Purchase> {
    let ranked = entries.iter().map(|entry| Purchase {
        class: true,
        members: entry.members.clone(),
    });
    ranked.collect()
}

fn units_by_good(orders: &[FoodOrder], goods: usize) -> Option<Vec<u128>> {
    let mut units = vec![0_u128; goods];
    for order in orders {
        units[order.good] = units[order.good].checked_add(order.units)?;
    }
    Some(units)
}

/// The room of entries without a trial, each food that spoils within the days it keeps.
pub(super) fn room_with_keep_days(
    kcal: &[u64],
    rates: &[u32],
    limits: &[u128],
    daily: &[u128],
    assignment: &HeldAssignment,
    buying: &[Purchase],
) -> Option<KnownRoom> {
    if kcal.len() != rates.len()
        || kcal.len() != limits.len()
        || daily.len() != assignment.assigned.len()
        || daily.len() != assignment.assigned_other.len()
        || daily.len() != assignment.counted.len()
        || assignment
            .assigned
            .iter()
            .chain(&assignment.assigned_other)
            .chain(&assignment.counted)
            .any(|row| row.len() != kcal.len())
    {
        return None;
    }
    let mut spoiling = Vec::with_capacity(daily.len());
    for (entry, counted) in assignment.entries.iter().zip(&assignment.counted) {
        let mut held = 0_u128;
        for &good in &entry.members {
            if matches!(crate::spoilage::keep_days(*rates.get(good)?)?, Some(days) if days < 366) {
                held = held.checked_add(counted[good])?;
            }
        }
        spoiling.push(held);
    }
    KnownRoom::new(&assignment.entries, buying, daily, &spoiling, limits)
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
    if kcal.len() != limits.len()
        || trials
            .iter()
            .any(|row| row.good >= kcal.len() || kcal[row.good] == 0)
        || entries.iter().any(|row| {
            row.share_ppm > 1_000_000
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
    let mut trials = trials.to_vec();
    trials.sort_by_key(|row| row.good);
    let (mut orders, known) =
        joint_room(room, kcal, limits, &trials, entries, &as_ranked(entries))?;
    for order in known.orders(kcal, &vec![0; kcal.len()])? {
        orders[order.good] = orders[order.good].checked_add(order.units)?;
    }
    Some(orders)
}

/// The orders of the trials, and the room that they leave to the known entries, none of whose goods spoils.
pub(super) fn joint_room(
    room: u128,
    kcal: &[u64],
    limits: &[u128],
    trials: &[Trial],
    entries: &[Entry],
    buying: &[Purchase],
) -> Option<(Vec<u128>, KnownRoom)> {
    let mut left = room;
    let mut remaining = limits.to_vec();
    let mut orders = vec![0_u128; kcal.len()];
    for trial in trials {
        let unit = u128::from(kcal[trial.good]);
        let wanted = trial.shortfall.div_ceil(unit);
        let units = wanted.min(remaining[trial.good]).min(left / unit);
        orders[trial.good] = orders[trial.good].checked_add(units)?;
        remaining[trial.good] -= units;
        left -= units * unit;
    }
    let none = vec![0; entries.len()];
    let known = KnownRoom::new(entries, buying, &none, &none, &remaining)?;
    Some((orders, known.beside_trials(left, false)))
}
