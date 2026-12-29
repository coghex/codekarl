//! Rank diet members and allocate food orders and keep-time limits.

use super::{
    Entry, FoodConversion, FoodUse, HeldAssignment, KeepRoom, PreparedDiet, Trial,
    assign_held_with_other, share_out, split_trial_units, trial_weights,
};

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
        let mut shortfall = entry.shortfall;
        for &good in &entry.members {
            if shortfall == 0 {
                break;
            }
            let unit = u128::from(kcal[good]);
            let wanted = shortfall.div_ceil(unit);
            let units = wanted.min(remaining[good]);
            orders[good] = orders[good].checked_add(units)?;
            remaining[good] -= units;
            shortfall = shortfall.saturating_sub(units.checked_mul(unit)?);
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
    let known_room = left;
    let mut unmet = Vec::with_capacity(allocation.entries.len());
    for (index, entry) in allocation.entries.iter().enumerate() {
        let budget = known_room.checked_mul(u128::from(entry.share_ppm))? / 1_000_000;
        let mut requested = entry.shortfall.min(budget);
        let mut earned = 0_u128;
        for &good in &entry.members {
            let unit = input.kcal[good];
            let allowed = u128::from(crate::spoilage::member_allowance_whole(
                requested,
                daily[index],
                used[index],
                u128::from(unit),
                rates[good],
            )?);
            let units = allowed.min(limits[good]).min(left / u128::from(unit));
            orders[good] = orders[good].checked_add(units)?;
            limits[good] -= units;
            left -= units * u128::from(unit);
            let energy = units.checked_mul(u128::from(unit))?;
            requested = requested.saturating_sub(energy);
            earned = earned.checked_add(energy)?;
            if matches!(crate::spoilage::keep_days(rates[good])?, Some(days) if days < 366) {
                used[index] = used[index].checked_add(energy)?;
            }
        }
        unmet.push(entry.shortfall.saturating_sub(earned));
    }
    loop {
        let mut candidates = Vec::new();
        for (index, entry) in allocation.entries.iter().enumerate() {
            if unmet[index] == 0 {
                continue;
            }
            for &good in &entry.members {
                let unit = input.kcal[good];
                if limits[good] == 0 || u128::from(unit) > left {
                    continue;
                }
                let allowed = crate::spoilage::member_allowance_whole(
                    unmet[index],
                    daily[index],
                    used[index],
                    u128::from(unit),
                    rates[good],
                )?;
                if allowed > 0 {
                    candidates.push((index, good, allowed));
                    break;
                }
            }
        }
        candidates.sort_by(|a, b| unmet[b.0].cmp(&unmet[a.0]).then(a.0.cmp(&b.0)));
        let Some(&(index, good, allowed)) = candidates.first() else {
            break;
        };
        let unit = u128::from(input.kcal[good]);
        let ceiling = if let Some((other, _, _)) = candidates.get(1) {
            unmet[index].saturating_sub(unmet[*other])
        } else {
            unmet[index]
        };
        let wanted = ceiling.div_ceil(unit).max(1);
        let units = wanted
            .min(u128::from(allowed))
            .min(limits[good])
            .min(left / unit);
        orders[good] = orders[good].checked_add(units)?;
        limits[good] -= units;
        left -= units * unit;
        let energy = units.checked_mul(unit)?;
        unmet[index] = unmet[index].saturating_sub(energy);
        if matches!(crate::spoilage::keep_days(rates[good])?, Some(days) if days < 366) {
            used[index] = used[index].checked_add(energy)?;
        }
    }
    food.orders = orders;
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
    if kcal.len() != rates.len()
        || kcal.len() != limits.len()
        || daily.len() != assignment.entries.len()
        || daily.len() != assignment.assigned.len()
        || daily.len() != assignment.assigned_other.len()
        || daily.len() != assignment.counted.len()
        || assignment
            .assigned
            .iter()
            .any(|row| row.len() != kcal.len())
        || assignment
            .assigned_other
            .iter()
            .chain(&assignment.counted)
            .any(|row| row.len() != kcal.len())
    {
        return None;
    }
    let mut remaining = limits.to_vec();
    let mut orders = vec![0_u128; kcal.len()];
    for (index, entry) in assignment.entries.iter().enumerate() {
        let mut shortfall = entry.shortfall;
        let mut perishable_held = 0_u128;
        for &good in &entry.members {
            if good >= kcal.len() || kcal[good] == 0 {
                return None;
            }
            if matches!(crate::spoilage::keep_days(rates[good])?, Some(days) if days < 366) {
                perishable_held = perishable_held.checked_add(assignment.counted[index][good])?;
            }
        }
        for &good in &entry.members {
            if shortfall == 0 {
                break;
            }
            let unit = u128::from(kcal[good]);
            let allowance = crate::spoilage::member_allowance_whole(
                shortfall,
                daily[index],
                perishable_held,
                unit,
                rates[good],
            )?;
            let units = u128::from(allowance).min(remaining[good]);
            orders[good] = orders[good].checked_add(units)?;
            remaining[good] -= units;
            let energy = units.checked_mul(unit)?;
            shortfall = shortfall.saturating_sub(energy);
            if matches!(crate::spoilage::keep_days(rates[good])?, Some(days) if days < 366) {
                perishable_held = perishable_held.checked_add(energy)?;
            }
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
    let mut left = room;
    let mut remaining = limits.to_vec();
    let mut orders = vec![0_u128; kcal.len()];
    let mut trials = trials.to_vec();
    trials.sort_by_key(|row| row.good);
    for trial in &trials {
        let unit = u128::from(kcal[trial.good]);
        let wanted = trial.shortfall.div_ceil(unit);
        let units = wanted.min(remaining[trial.good]).min(left / unit);
        orders[trial.good] = orders[trial.good].checked_add(units)?;
        remaining[trial.good] -= units;
        left -= units * unit;
    }
    let known_room = left;
    let mut unmet = Vec::with_capacity(entries.len());
    for entry in entries {
        let budget = known_room.checked_mul(u128::from(entry.share_ppm))? / 1_000_000;
        let mut allocation = entry.shortfall.min(budget);
        let mut earned = 0_u128;
        for &good in &entry.members {
            let unit = u128::from(kcal[good]);
            let wanted = allocation / unit;
            let units = wanted.min(remaining[good]).min(left / unit);
            orders[good] = orders[good].checked_add(units)?;
            remaining[good] -= units;
            left -= units * unit;
            let provided = units.checked_mul(unit)?;
            allocation = allocation.saturating_sub(provided);
            earned = earned.checked_add(provided)?;
        }
        unmet.push(entry.shortfall.saturating_sub(earned));
    }
    loop {
        let mut candidates = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            if unmet[index] == 0 {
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
            unmet[entry].saturating_sub(unmet[*other])
        } else {
            unmet[entry]
        };
        let run = ceiling.div_ceil(unit).max(1);
        let units = run.min(remaining[good]).min(left / unit);
        orders[good] = orders[good].checked_add(units)?;
        remaining[good] -= units;
        left -= units * unit;
        unmet[entry] = unmet[entry].saturating_sub(units.checked_mul(unit)?);
    }
    Some(orders)
}
