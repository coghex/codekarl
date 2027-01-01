//! What a diet's known entries order, and order again at noon by what is on offer (CK-874).

use super::Entry;
use crate::supply::fill;

/// What a home orders a food for, the use that is served first at the front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FoodUseKind {
    /// An entry that names the good.
    Direct,
    /// A trial of a good that the culture does not know.
    Trial,
    /// An entry that names a class, by its place in the diet.
    Class(usize),
}

/// Whole units of a food ordered for one use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoodOrder {
    /// The use.
    pub kind: FoodUseKind,
    /// Index in good order.
    pub good: usize,
    /// Units, never none.
    pub units: u128,
}

/// How an entry is bought for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Purchase {
    /// Whether the entry names a class.
    pub class: bool,
    /// Its known goods in the order to buy them.
    pub members: Vec<usize>,
}

/// The known goods of an entry in the order to buy them: by price per calorie, without regard to taste. Of two at one price the one
/// that keeps the shorter time comes first, and then the earlier good.
#[must_use]
pub fn buying_order(
    kcal: &[u64],
    rates: &[u32],
    prices: &[u64],
    known: &[usize],
) -> Option<Vec<usize>> {
    let mut rows = Vec::with_capacity(known.len());
    for &good in known {
        let keeps = crate::spoilage::keep_days(*rates.get(good)?)?.unwrap_or(u16::MAX);
        let kcal = *kcal.get(good)?;
        if kcal == 0 {
            return None;
        }
        rows.push((
            good,
            u128::from(*prices.get(good)?),
            u128::from(kcal),
            keeps,
        ));
    }
    // Both factors are 64 bits wide.
    rows.sort_by(|a, b| {
        let price = (a.1 * b.2).cmp(&(b.1 * a.2));
        price.then(a.3.cmp(&b.3)).then(a.0.cmp(&b.0))
    });
    Some(rows.into_iter().map(|(good, ..)| good).collect())
}

/// What is left of a diet's targets and limits for its known entries, after the food at hand and the trials.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownRoom {
    entries: Vec<KnownEntry>,
    /// Units of each good that the people may still take, none of one that no entry buys.
    limits: Vec<u128>,
    beside_trials: Option<BesideTrials>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct KnownEntry {
    lacks: u128,
    share_ppm: u32,
    /// Its kcal a day.
    daily: u128,
    /// The kcal of food that spoils it counts on already.
    spoiling: u128,
    buy: Purchase,
}

/// The kcal that all known orders share where a good is on trial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BesideTrials {
    kcal: u128,
    /// Whether an entry's share is rounded up to a whole unit at first, and not down.
    rounds_up: bool,
}

/// The offers for a noon's second order.
#[derive(Debug)]
pub struct OnOffer<'a> {
    /// Units of each good, less those for earlier uses. What the classes order is taken off.
    pub units: &'a mut [u128],
    /// The first orders. Those for named goods stand.
    pub first: &'a [FoodOrder],
}

/// What a noon's second order comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderedAgain {
    /// The orders of the known entries, those for a named good first.
    pub orders: Vec<FoodOrder>,
    /// The first wishes of the classes that find nothing on offer which their people may still take.
    pub unfilled: Vec<FoodOrder>,
}

impl KnownRoom {
    /// The room of entries that the food at hand left so, with the units left of each good's limit. `daily` has the kcal a day of each
    /// entry and `spoiling` what it counts on of food that spoils.
    pub(crate) fn new(
        entries: &[Entry],
        buying: &[Purchase],
        daily: &[u128],
        spoiling: &[u128],
        limits: &[u128],
    ) -> Option<Self> {
        let count = entries.len();
        if buying.len() != count || daily.len() != count || spoiling.len() != count {
            return None;
        }
        let mut bought = vec![0; limits.len()];
        for &good in buying.iter().flat_map(|buy| &buy.members) {
            *bought.get_mut(good)? = limits[good];
        }
        let entries = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| KnownEntry {
                lacks: entry.shortfall,
                share_ppm: entry.share_ppm,
                daily: daily[index],
                spoiling: spoiling[index],
                buy: buying[index].clone(),
            })
            .collect();
        Some(Self {
            entries,
            limits: bought,
            beside_trials: None,
        })
    }

    /// The same where all orders share these kcal beside a trial.
    pub(super) fn beside_trials(mut self, kcal: u128, rounds_up: bool) -> Self {
        self.beside_trials = Some(BesideTrials { kcal, rounds_up });
        self
    }

    /// The orders of the known entries, those for a named good first.
    #[must_use]
    pub fn orders(&self, kcal: &[u64], rates: &[u32]) -> Option<Vec<FoodOrder>> {
        Some(self.order(kcal, rates, None)?.orders)
    }

    /// The same by what is on offer. No class orders more than that.
    #[must_use]
    pub fn orders_again(
        &self,
        kcal: &[u64],
        rates: &[u32],
        offers: OnOffer<'_>,
    ) -> Option<OrderedAgain> {
        self.order(kcal, rates, Some(offers))
    }

    fn order(
        &self,
        kcal: &[u64],
        rates: &[u32],
        offers: Option<OnOffer<'_>>,
    ) -> Option<OrderedAgain> {
        let (units, first) = match offers {
            Some(offers) => (Some(offers.units), offers.first),
            None => (None, &[][..]),
        };
        let mut order = Ordering {
            room: self,
            kcal,
            rates,
            limits: self.limits.clone(),
            spoiling: self.entries.iter().map(|entry| entry.spoiling).collect(),
            left: self.beside_trials.map(|shared| shared.kcal),
            offers: units,
            orders: Vec::new(),
        };
        if kcal.len() != rates.len()
            || kcal.len() != self.limits.len()
            || (self.entries.iter())
                .flat_map(|entry| &entry.buy.members)
                .any(|&good| kcal.get(good).is_none_or(|&kcal| kcal == 0))
        {
            return None;
        }
        // The named goods keep their first orders, and only the classes are ordered again.
        let again = order.offers.is_some();
        if again {
            for given in first
                .iter()
                .filter(|given| given.kind == FoodUseKind::Direct)
            {
                let named =
                    |entry: &KnownEntry| !entry.buy.class && entry.buy.members == [given.good];
                order.take(
                    self.entries.iter().position(named)?,
                    given.good,
                    given.units,
                )?;
            }
        }
        let open: Vec<usize> = (0..self.entries.len())
            .filter(|&index| !again || self.entries[index].buy.class)
            .collect();
        match self.beside_trials {
            None => order.fill_each(&open)?,
            Some(shared) => order.share(&open, shared)?,
        }
        let unfilled = order.unfilled(first)?;
        let mut orders = order.orders;
        orders.sort_by_key(|order| order.kind);
        Some(OrderedAgain { orders, unfilled })
    }
}

/// The orders in the making, with what is left of each limit.
struct Ordering<'a> {
    room: &'a KnownRoom,
    kcal: &'a [u64],
    rates: &'a [u32],
    limits: Vec<u128>,
    spoiling: Vec<u128>,
    /// Kcal left beside the trials.
    left: Option<u128>,
    offers: Option<&'a mut [u128]>,
    orders: Vec<FoodOrder>,
}

impl Ordering<'_> {
    fn unit(&self, good: usize) -> u128 {
        self.kcal[good].into()
    }

    /// The most units of a good that the limits still allow, whatever an entry wants.
    fn most(&self, good: usize) -> u128 {
        let offered = self.offers.as_ref().map_or(u128::MAX, |units| units[good]);
        let fits = self.left.map_or(u128::MAX, |left| left / self.unit(good));
        self.limits[good].min(offered).min(fits)
    }

    /// The units that hold `kcal`, no more than the entry eats while a food that spoils keeps.
    fn allowance(&self, index: usize, good: usize, kcal: u128) -> Option<u128> {
        let units = crate::spoilage::member_allowance_whole(
            kcal,
            self.room.entries[index].daily,
            self.spoiling[index],
            self.unit(good),
            self.rates[good],
        )?;
        Some(units.into())
    }

    /// Orders units for an entry and returns their kcal.
    fn take(&mut self, index: usize, good: usize, units: u128) -> Option<u128> {
        if units == 0 {
            return Some(0);
        }
        let class = self.room.entries[index].buy.class;
        let energy = units.checked_mul(self.unit(good))?;
        self.limits[good] = self.limits[good].checked_sub(units)?;
        if let Some(left) = &mut self.left {
            *left = left.checked_sub(energy)?;
        }
        if class && let Some(offers) = &mut self.offers {
            offers[good] = offers[good].checked_sub(units)?;
        }
        if matches!(crate::spoilage::keep_days(self.rates[good])?, Some(days) if days < 366) {
            self.spoiling[index] = self.spoiling[index].checked_add(energy)?;
        }
        let kind = if class {
            FoodUseKind::Class(index)
        } else {
            FoodUseKind::Direct
        };
        let mut orders = self.orders.iter_mut();
        match orders.find(|order| order.kind == kind && order.good == good) {
            Some(order) => order.units = order.units.checked_add(units)?,
            None => self.orders.push(FoodOrder { kind, good, units }),
        }
        Some(energy)
    }

    /// Of the `first` orders, those of the classes that have ordered nothing, as far as the limits still have room for them beside all
    /// orders that were made. What is on offer has no part in that.
    fn unfilled(&mut self, first: &[FoodOrder]) -> Option<Vec<FoodOrder>> {
        let mut wishes = Vec::new();
        for order in first {
            if !matches!(order.kind, FoodUseKind::Class(_))
                || self.orders.iter().any(|new| new.kind == order.kind)
            {
                continue;
            }
            let unit = self.unit(order.good);
            let fits = self.left.map_or(u128::MAX, |left| left / unit);
            let units = order.units.min(self.limits[order.good]).min(fits);
            if units > 0 {
                self.limits[order.good] -= units;
                if let Some(left) = &mut self.left {
                    *left -= units.checked_mul(unit)?;
                }
                wishes.push(FoodOrder { units, ..*order });
            }
        }
        Some(wishes)
    }

    /// Fills one entry after another, each good as far as the limits go and the last unit whole.
    fn fill_each(&mut self, open: &[usize]) -> Option<()> {
        let room = self.room;
        for &index in open {
            let entry = &room.entries[index];
            let useful: Vec<u128> = (entry.buy.members.iter())
                .map(|&good| self.unit(good))
                .collect();
            let overflow = || crate::missing_data("market.food".into(), "food order overflow");
            fill(&entry.lacks, useful, |at, asked| {
                let good = entry.buy.members[at];
                let units = asked
                    .checked_mul(self.unit(good))
                    .and_then(|kcal| self.allowance(index, good, kcal))
                    .ok_or_else(overflow)?
                    .min(self.most(good));
                self.take(index, good, units).ok_or_else(overflow)?;
                Ok(units)
            })
            .ok()?;
        }
        Some(())
    }

    /// Fills the entries within the kcal that a trial leaves: each up to its share, and then the one that lacks most.
    fn share(&mut self, open: &[usize], shared: BesideTrials) -> Option<()> {
        let room = self.room;
        let mut unmet = vec![0_u128; room.entries.len()];
        for &index in open {
            let entry = &room.entries[index];
            let budget = shared.kcal.checked_mul(entry.share_ppm.into())? / 1_000_000;
            let mut requested = entry.lacks.min(budget);
            let mut earned = 0_u128;
            for &good in &entry.buy.members {
                let units = if shared.rounds_up {
                    self.allowance(index, good, requested)?
                } else {
                    requested / self.unit(good)
                };
                let energy = self.take(index, good, units.min(self.most(good)))?;
                requested = requested.saturating_sub(energy);
                earned = earned.checked_add(energy)?;
            }
            unmet[index] = entry.lacks.saturating_sub(earned);
        }
        loop {
            let mut candidates = Vec::new();
            for &index in open {
                if unmet[index] == 0 {
                    continue;
                }
                for &good in &room.entries[index].buy.members {
                    if self.most(good) == 0 {
                        continue;
                    }
                    let allowed = self.allowance(index, good, unmet[index])?;
                    if allowed > 0 {
                        candidates.push((index, good, allowed));
                        break;
                    }
                }
            }
            candidates.sort_by(|a, b| unmet[b.0].cmp(&unmet[a.0]).then(a.0.cmp(&b.0)));
            let Some(&(index, good, allowed)) = candidates.first() else {
                return Some(());
            };
            let next = candidates.get(1).map_or(0, |(other, ..)| unmet[*other]);
            let wanted = (unmet[index] - next).div_ceil(self.unit(good)).max(1);
            let units = wanted.min(allowed).min(self.most(good));
            let energy = self.take(index, good, units)?;
            unmet[index] = unmet[index].saturating_sub(energy);
        }
    }
}
