//! Whole-unit conversion of diet entries sharing one kcal room.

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

impl PreparedDiet {
    /// How each entry is bought for at these prices. The entries' own order goes by taste too, and is for the food that the home has.
    #[must_use]
    pub fn to_buy(&self, kcal: &[u64], rates: &[u32], prices: &[u64]) -> Option<Vec<Purchase>> {
        let entries = self.entries.iter().zip(&self.weights);
        entries
            .map(|(entry, weight)| {
                Some(Purchase {
                    class: weight.class,
                    members: buying_order(kcal, rates, prices, &entry.members)?,
                })
            })
            .collect()
    }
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

/// Build one ordered class-aware diet for a market snapshot or daily history.
#[must_use]
pub fn prepare_diet(
    rules: &crate::Rules,
    profile: &BTreeMap<String, u16>,
    goods: &[Knowledge],
    prices: &[u64],
    total: u128,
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
            shortfall: targets.entries[index],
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
    /// Target whole kcal for each profile entry, in entry order.
    pub entries: Vec<u128>,
    /// Known-entry shares in parts per million, in entry order.
    pub shares_ppm: Vec<u32>,
    /// Trial targets in canonical good order, before held stock is assigned.
    pub trials: Vec<Trial>,
}

/// The least common multiple of the member counts of the class entries, so that a class's weight, shared over its
/// members, is a whole number in units of one over this scale.
fn weight_scale(entries: &[WeightEntry]) -> Option<u128> {
    let mut scale = 1_u128;
    for entry in entries
        .iter()
        .filter(|entry| entry.class && !entry.members.is_empty())
    {
        let members = u128::try_from(entry.members.len()).ok()?;
        let mut a = scale;
        let mut b = members;
        while b != 0 {
            (a, b) = (b, a % b);
        }
        scale = scale.checked_mul(members / a)?;
    }
    Some(scale)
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

/// Carve out unknown-good trials once, then allocate the remainder to known entries (CK-538 rule 18).
///
/// Class trial weights are shared over all members and summed with any direct
/// or overlapping-class weights for the same good. Known class entries retain
/// their authored weight, while direct goods use their culture's taste factor. A trial's target is rounded down;
/// the kcal outside the trials are shared among the entries with a known share by their shares in millionths, by
/// the largest remainder, and add up to that total. With no known share they stay unassigned.
#[must_use]
pub fn group_targets(
    total: u128,
    entries: &[WeightEntry],
    goods: &[Knowledge],
    trial_pm: u16,
    wealth_pm: u16,
) -> Option<GroupTargets> {
    if trial_pm > 1000 || wealth_pm > 1000 {
        return None;
    }
    let scale = weight_scale(entries)?;
    let mut known_weights = vec![0_u128; entries.len()];
    let mut unknown_weights = vec![0_u128; goods.len()];
    for (index, entry) in entries.iter().enumerate() {
        if entry.members.is_empty()
            || (!entry.class && entry.members.len() != 1)
            || entry.members.iter().any(|&good| good >= goods.len())
        {
            return None;
        }
        if entry.class {
            if entry.members.iter().any(|&good| goods[good].known) {
                known_weights[index] = u128::from(entry.share_pm).checked_mul(1000)?;
            }
            let weight = u128::from(entry.share_pm)
                .checked_mul(1000)?
                .checked_mul(scale)?
                / u128::try_from(entry.members.len()).ok()?;
            for &good in &entry.members {
                if !goods[good].known && goods[good].present {
                    unknown_weights[good] = unknown_weights[good].checked_add(weight)?;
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
                unknown_weights[good] = unknown_weights[good].checked_add(
                    u128::from(entry.share_pm)
                        .checked_mul(1000)?
                        .checked_mul(scale)?,
                )?;
            }
        }
    }
    let known_total = known_weights
        .iter()
        .try_fold(0_u128, |sum, value| sum.checked_add(*value))?;
    // Everything is over the one scale: the known weights are scaled up to match the unknown ones.
    let denominator = unknown_weights
        .iter()
        .try_fold(known_total.checked_mul(scale)?, |sum, weight| {
            sum.checked_add(*weight)
        })?;
    let mut shares = vec![0_u32; entries.len()];
    if known_total > 0 {
        let parts = share_out(1_000_000, &known_weights)?;
        for (share, part) in shares.iter_mut().zip(parts) {
            *share = u32::try_from(part).ok()?;
        }
    }
    let mut trials = Vec::new();
    let mut trial_sum = 0_u128;
    if denominator > 0 && trial_pm > 0 {
        for (good, weight) in unknown_weights.iter().enumerate() {
            if *weight == 0 {
                continue;
            }
            let target = total
                .checked_mul(*weight)?
                .checked_mul(u128::from(trial_pm))?
                .checked_mul(u128::from(wealth_pm))?
                / denominator
                / 1_000_000;
            trial_sum = trial_sum.checked_add(target)?;
            trials.push(Trial {
                good,
                shortfall: target,
            });
        }
    }
    let remaining = total.checked_sub(trial_sum)?;
    let weights = shares
        .iter()
        .map(|&share| u128::from(share))
        .collect::<Vec<_>>();
    let targets = share_out(remaining, &weights)?;
    Some(GroupTargets {
        entries: targets,
        shares_ppm: shares,
        trials,
    })
}

/// Split a whole trial row across contributing entries by their whole hypothetical weights, by the largest
/// remainder.
#[must_use]
pub fn split_trial_units(units: u128, weights: &[u128]) -> Option<Vec<u128>> {
    if weights.iter().all(|&weight| weight == 0) {
        return (units == 0).then(|| vec![0; weights.len()]);
    }
    share_out(units, weights)
}

/// The hypothetical trial weight of a good in each profile entry, as whole numbers over the scale of the class entries'
/// member counts.
#[must_use]
pub fn trial_weights(entries: &[WeightEntry], good: usize) -> Vec<u128> {
    let scale = weight_scale(entries).unwrap_or(1);
    entries
        .iter()
        .map(|entry| {
            if !entry.members.contains(&good) || entry.share_pm == 0 {
                0
            } else if entry.class {
                u128::from(entry.share_pm) * scale / entry.members.len() as u128
            } else {
                u128::from(entry.share_pm) * scale
            }
        })
        .collect()
}

/// Split a group's expected daily burn across known entries and their own trial shares: the parts of the entries'
/// targets plus each trial's kcal shared among the entries by their trial weights (CK-538 rule 18). With no known
/// entry it is the trials' kcal alone.
#[must_use]
pub fn daily_entry_use(
    burn: u128,
    entries: &[WeightEntry],
    goods: &[Knowledge],
    trial_pm: u16,
    wealth_pm: u16,
) -> Option<Vec<u128>> {
    let targets = group_targets(burn, entries, goods, trial_pm, wealth_pm)?;
    let mut result = targets.entries;
    for trial in targets.trials {
        let weights = trial_weights(entries, trial.good);
        if weights.iter().all(|&weight| weight == 0) {
            return None;
        }
        for (result, part) in result.iter_mut().zip(share_out(trial.shortfall, &weights)?) {
            *result = result.checked_add(part)?;
        }
    }
    Some(result)
}

/// Add each known entry's target equally over its known members in thousandths of a good's unit, rounded down once
/// (CK-538 rule 19).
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
    // Each good's wanted amount is a sum of fractions `target x 1000 / (known members x kcal)`: over the one
    // denominator `lcm of the known counts x kcal` they add as whole numbers.
    let mut lcm = 1_u128;
    for entry in entries {
        let known = entry
            .members
            .iter()
            .filter(|&&good| goods.get(good).is_some_and(|item| item.known))
            .count();
        if known > 0 {
            let known = u128::try_from(known).ok()?;
            let mut a = lcm;
            let mut b = known;
            while b != 0 {
                (a, b) = (b, a % b);
            }
            lcm = lcm.checked_mul(known / a)?;
        }
    }
    let mut wanted = vec![0_u128; goods.len()];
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
        let each = lcm / u128::try_from(known.len()).ok()?;
        for good in known {
            if kcal[good] == 0 {
                return None;
            }
            wanted[good] =
                wanted[good].checked_add(target.checked_mul(1000)?.checked_mul(each)?)?;
        }
    }
    wanted
        .into_iter()
        .zip(kcal)
        .map(|(value, &kcal)| {
            if value == 0 {
                Some(0)
            } else {
                value.checked_div(lcm.checked_mul(u128::from(kcal))?)
            }
        })
        .collect()
}

/// An unknown present good's trial shortfall.
#[derive(Clone, Debug)]
pub struct Trial {
    /// Index in goods order.
    pub good: usize,
    /// Nominal trial target in whole kcal, or its remainder after held kcal is subtracted.
    pub shortfall: u128,
}

/// Reduce each unknown good's single trial by its held energy once.
#[must_use]
pub fn trial_shortfalls(trials: &[Trial], held_kcal: &[u128]) -> Option<Vec<Trial>> {
    let mut seen = vec![false; held_kcal.len()];
    trials
        .iter()
        .map(|trial| {
            let held = held_kcal.get(trial.good)?;
            if seen[trial.good] {
                return None;
            }
            seen[trial.good] = true;
            Some(Trial {
                good: trial.good,
                shortfall: trial.shortfall.saturating_sub(*held),
            })
        })
        .collect()
}

/// A known direct or class entry, after assigning held stock.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Remaining kcal target.
    pub shortfall: u128,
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
    /// Each entry's assigned pantry and owned-stock energy in whole kcal, indexed by good.
    pub assigned_other: Vec<Vec<u128>>,
    /// The kcal each entry counts of them, indexed by good: of food that spoils no more than it eats while the food keeps, though the
    /// last whole unit it holds back has more.
    pub counted: Vec<Vec<u128>>,
    /// Entries with their remaining targets, ready for order conversion.
    pub entries: Vec<Entry>,
    /// Each good's person limit after all its held units, assigned or not.
    pub limits: Vec<u128>,
}

/// How much food that spoils each entry may count on: what it eats in the days a good keeps (CK-810).
#[derive(Clone, Copy, Debug)]
pub struct KeepRoom<'a> {
    /// Each good's spoilage rate, in good order.
    pub rates: &'a [u32],
    /// Each entry's kcal a day.
    pub daily: &'a [u128],
}

impl KeepRoom<'_> {
    /// What an entry may still count on of a good, after `used` kcal of other food that spoils. Nothing where the good keeps a year.
    #[expect(
        clippy::option_option,
        reason = "The outer option rejects an invalid rate; the inner option means the good keeps a year."
    )]
    fn left(&self, entry: usize, good: usize, used: u128) -> Option<Option<u128>> {
        Some(match crate::spoilage::keep_days(*self.rates.get(good)?)? {
            Some(days) if days < 366 => Some(
                self.daily
                    .get(entry)?
                    .checked_mul(u128::from(days))?
                    .saturating_sub(used),
            ),
            _ => None,
        })
    }
}

/// Assign known holdings once, in entry order and each entry's member rank.
#[must_use]
pub fn assign_held(
    kcal: &[u64],
    held: &[u128],
    person_limits: &[u128],
    entries: &[Entry],
) -> Option<HeldAssignment> {
    let other = vec![0_u128; held.len()];
    assign_held_with_other(kcal, held, &other, person_limits, entries, None)
}

/// Assign whole stock and additional held energy once across ordered entries, each food that spoils within its `keep` room.
#[must_use]
pub fn assign_held_with_other(
    kcal: &[u64],
    held: &[u128],
    other_kcal: &[u128],
    person_limits: &[u128],
    entries: &[Entry],
    keep: Option<KeepRoom<'_>>,
) -> Option<HeldAssignment> {
    if kcal.len() != held.len()
        || held.len() != person_limits.len()
        || held.len() != other_kcal.len()
    {
        return None;
    }
    let mut available = held.to_vec();
    let mut available_other = other_kcal.to_vec();
    let mut assigned = Vec::with_capacity(entries.len());
    let mut assigned_other = Vec::with_capacity(entries.len());
    let mut counted_rows = Vec::with_capacity(entries.len());
    let mut remaining_entries = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let mut shortfall = entry.shortfall;
        let mut spoiling = 0_u128;
        let mut row = vec![0_u128; held.len()];
        let mut other_row = vec![0_u128; held.len()];
        let mut counted_row = vec![0_u128; held.len()];
        for &good in &entry.members {
            if good >= kcal.len() || kcal[good] == 0 {
                return None;
            }
            let limit = match keep {
                Some(keep) => keep.left(index, good, spoiling)?,
                None => None,
            };
            let room = shortfall.min(limit.unwrap_or(u128::MAX));
            let energy = room.min(available_other[good]);
            available_other[good] -= energy;
            other_row[good] += energy;
            let units = (room - energy)
                .div_ceil(u128::from(kcal[good]))
                .min(available[good]);
            row[good] = row[good].checked_add(units)?;
            available[good] -= units;
            let counted = units
                .checked_mul(u128::from(kcal[good]))?
                .checked_add(energy)?
                .min(limit.unwrap_or(u128::MAX));
            counted_row[good] = counted_row[good].checked_add(counted)?;
            shortfall = shortfall.saturating_sub(counted);
            if limit.is_some() {
                spoiling = spoiling.checked_add(counted)?;
            }
        }
        assigned.push(row);
        assigned_other.push(other_row);
        counted_rows.push(counted_row);
        remaining_entries.push(Entry {
            shortfall,
            share_ppm: entry.share_ppm,
            members: entry.members.clone(),
        });
    }
    Some(HeldAssignment {
        assigned,
        assigned_other,
        counted: counted_rows,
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
    pub total: u128,
    /// Kcal per unit in good order.
    pub kcal: &'a [u64],
    /// Whole held units in good order.
    pub held: &'a [u128],
    /// Pantry and other held energy in whole kcal, in good order.
    pub other_kcal: &'a [u128],
    /// Person limits in good order.
    pub person_limits: &'a [u128],
    /// Known entries, in profile order and member price rank.
    pub entries: &'a [Entry],
    /// Unknown-good trials, before deducting held energy.
    pub trials: &'a [Trial],
    /// How each entry is bought for, once the food at hand is assigned.
    pub buying: &'a [Purchase],
}

/// Convert assigned units and pantry energy to whole-kcal meal rows.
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
            rows[index][good] = whole[good]
                .checked_mul(u128::from(kcal[good]))?
                .checked_add(other[good])?;
        }
    }
    for good in 0..kcal.len() {
        let sum = assignment
            .assigned_other
            .iter()
            .try_fold(0_u128, |sum, row| sum.checked_add(row[good]))?;
        if sum > u128::from(pantry[good]) {
            return None;
        }
    }
    Some(rows)
}

/// What a diet target makes of a household's food: what it counts on of what it has, and what it orders (CK-810).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoodUse {
    /// Whole units to order, in good order.
    pub orders: Vec<u128>,
    /// Whole held units it counts on.
    pub units: Vec<u128>,
    /// Kcal it counts on of its pantry and other held energy.
    pub other: Vec<u128>,
    /// The kcal that both together earn. Food beyond the targets, or beyond the days it keeps, earns nothing.
    pub counted: u128,
    /// The orders by their uses, in the order in which the uses are served.
    pub by_use: Vec<FoodOrder>,
    /// What the known entries had to order by.
    pub known: Option<KnownRoom>,
}

impl FoodUse {
    /// What the known entries count on, with nothing ordered.
    fn assigned(allocation: &HeldAssignment, goods: usize) -> Option<Self> {
        let sum = |rows: &[Vec<u128>]| {
            rows.iter().try_fold(vec![0_u128; goods], |mut sum, row| {
                for (sum, amount) in sum.iter_mut().zip(row) {
                    *sum = sum.checked_add(*amount)?;
                }
                Some(sum)
            })
        };
        Some(Self {
            orders: vec![0; goods],
            units: sum(&allocation.assigned)?,
            other: sum(&allocation.assigned_other)?,
            counted: allocation
                .counted
                .iter()
                .flatten()
                .try_fold(0_u128, |sum, counted| sum.checked_add(*counted))?,
            by_use: Vec::new(),
            known: None,
        })
    }

    /// Adds the orders of the trials, by good.
    fn order_trials(&mut self, units: &[u128]) -> Option<()> {
        for (good, &units) in units.iter().enumerate().filter(|(_, units)| **units > 0) {
            self.orders[good] = self.orders[good].checked_add(units)?;
            let kind = FoodUseKind::Trial;
            self.by_use.push(FoodOrder { kind, good, units });
        }
        Some(())
    }

    /// Adds what the known entries order.
    fn order_known(&mut self, known: KnownRoom, kcal: &[u64], rates: &[u32]) -> Option<()> {
        for order in known.orders(kcal, rates)? {
            self.orders[order.good] = self.orders[order.good].checked_add(order.units)?;
            self.by_use.push(order);
        }
        self.by_use.sort_by_key(|order| order.kind);
        self.known = Some(known);
        Some(())
    }
}

/// The orders of a diet without trials, with what its entries count on of the food at hand.
#[must_use]
pub fn food_without_trials(input: &FoodConversion<'_>, keep: KeepRoom<'_>) -> Option<FoodUse> {
    let allocation = assign_held_with_other(
        input.kcal,
        input.held,
        input.other_kcal,
        input.person_limits,
        input.entries,
        Some(keep),
    )?;
    let mut food = FoodUse::assigned(&allocation, input.kcal.len())?;
    let known = room_with_keep_days(
        input.kcal,
        keep.rates,
        &allocation.limits,
        keep.daily,
        &allocation,
        input.buying,
    )?;
    food.order_known(known, input.kcal, keep.rates)?;
    Some(food)
}

/// Place whole-unit orders, sharing held stock, good limits and trial room.
#[must_use]
pub fn convert_food(input: &FoodConversion<'_>) -> Option<FoodUse> {
    let allocation = assign_held_with_other(
        input.kcal,
        input.held,
        input.other_kcal,
        input.person_limits,
        input.entries,
        None,
    )?;
    let mut food = FoodUse::assigned(&allocation, input.kcal.len())?;
    let rates = vec![0; input.kcal.len()];
    if input.trials.is_empty() {
        let none = vec![0; input.entries.len()];
        let limits = &allocation.limits;
        let known = KnownRoom::new(&allocation.entries, input.buying, &none, &none, limits)?;
        food.order_known(known, input.kcal, &rates)?;
        return Some(food);
    }
    let mut trials = input
        .trials
        .iter()
        .map(|trial| {
            let (trial, _) = food.count_on_trial(input, trial, trial.shortfall, None)?;
            Some(trial)
        })
        .collect::<Option<Vec<_>>>()?;
    trials.sort_by_key(|trial| trial.good);
    let (orders, known) = joint_room(
        input.total.saturating_sub(food.counted),
        input.kcal,
        &allocation.limits,
        &trials,
        &allocation.entries,
        input.buying,
    )?;
    food.order_trials(&orders)?;
    food.order_known(known, input.kcal, &rates)?;
    Some(food)
}

impl FoodUse {
    /// Sets a trial against the food at hand, as far as `room` goes, and returns what it still lacks with the kcal counted, never more
    /// than `cap`.
    fn count_on_trial(
        &mut self,
        input: &FoodConversion<'_>,
        trial: &Trial,
        room: u128,
        cap: Option<u128>,
    ) -> Option<(Trial, u128)> {
        let good = trial.good;
        let unit = u128::from(*input.kcal.get(good)?);
        // An unknown good is in no known entry, and has one trial.
        if unit == 0 || self.units[good] > 0 || self.other[good] > 0 {
            return None;
        }
        let other = room.min(input.other_kcal[good]);
        let units = (room - other).div_ceil(unit).min(input.held[good]);
        self.units[good] = units;
        self.other[good] = other;
        let full = units.checked_mul(unit)?.checked_add(other)?;
        let counted = full.min(cap.unwrap_or(u128::MAX));
        self.counted = self.counted.checked_add(counted)?;
        let shortfall = trial.shortfall.saturating_sub(counted);
        Some((Trial { good, shortfall }, counted))
    }
}

/// A meal whose entries are filled as far as their own foods go.
pub(crate) struct FilledEntries {
    /// The kcal of each good on the plate.
    pub(crate) eaten: Vec<u128>,
    /// What the entries have left of the food that is theirs, by good.
    pub(crate) spare: Vec<u128>,
    /// The kcal that the entries lack.
    pub(crate) lacking: u128,
}

/// Fill the entries of a meal of `realised` kcal from the food assigned to each, the one that lacks most first.
#[must_use]
pub(crate) fn fill_entries(
    realised: u128,
    targets: &[u128],
    assigned: &[Vec<u128>],
    members: &[Vec<usize>],
    goods: usize,
) -> Option<FilledEntries> {
    if targets.len() != assigned.len()
        || targets.len() != members.len()
        || assigned.iter().any(|row| row.len() != goods)
        || members.iter().flatten().any(|&good| good >= goods)
    {
        return None;
    }
    let sum = |amounts: &[u128]| {
        amounts
            .iter()
            .try_fold(0_u128, |sum, value| sum.checked_add(*value))
    };
    if sum(targets)? > realised {
        return None;
    }
    let mut deficits = targets.to_vec();
    let mut remaining = assigned.to_vec();
    let mut eaten = vec![0_u128; goods];
    loop {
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
            let amount = remaining[index][good].min(deficits[index]);
            remaining[index][good] -= amount;
            deficits[index] -= amount;
            eaten[good] = eaten[good].checked_add(amount)?;
        }
    }
    let spare = remaining
        .into_iter()
        .try_fold(vec![0_u128; goods], |mut sum, row| {
            for (slot, amount) in sum.iter_mut().zip(row) {
                *slot = slot.checked_add(amount)?;
            }
            Some(sum)
        })?;
    Some(FilledEntries {
        eaten,
        spare,
        lacking: sum(&deficits)?,
    })
}

/// Fill what a plate still lacks from each stock in turn, of every food in it the same part. Returns what is still lacking after them.
#[must_use]
pub(crate) fn fill_in_proportion(
    eaten: &mut [u128],
    mut left: u128,
    stocks: &[&[u128]],
) -> Option<u128> {
    for stock in stocks {
        let available = stock
            .iter()
            .try_fold(0_u128, |sum, amount| sum.checked_add(*amount))?;
        let amount = left.min(available);
        let portions = crate::apportion_food(amount, stock).ok()?;
        for (total, portion) in eaten.iter_mut().zip(portions) {
            *total = total.checked_add(portion)?;
        }
        left -= amount;
    }
    Some(left)
}

/// Allocate realised kcal among entry-assigned and then unassigned food.
/// Targets exclude trial carve-outs; rows use good indices and member rank.
#[must_use]
pub fn meal_distribution(
    realised: u128,
    targets: &[u128],
    assigned: &[Vec<u128>],
    members: &[Vec<usize>],
    unassigned: &[u128],
) -> Option<Vec<u128>> {
    let FilledEntries {
        mut eaten, spare, ..
    } = fill_entries(realised, targets, assigned, members, unassigned.len())?;
    let filled = eaten
        .iter()
        .try_fold(0_u128, |sum, amount| sum.checked_add(*amount))?;
    let left = fill_in_proportion(&mut eaten, realised - filled, &[unassigned, &spare])?;
    (left == 0).then_some(eaten)
}

mod known_room;
mod orders;
pub use known_room::{
    FoodOrder, FoodUseKind, KnownRoom, OnOffer, OrderedAgain, Purchase, buying_order,
};
pub use orders::{
    Member, joint_orders, orders_with_keep_days, orders_without_trials, rank_members,
    trial_orders_with_keep_days,
};
use orders::{joint_room, room_with_keep_days};

#[cfg(test)]
mod tests;
