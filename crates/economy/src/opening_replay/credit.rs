//! What buildings owe the homes for the materials they took of them (CK-816). It is paid in kind, at base prices, and ends with the year.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Holding, Protection, Receipts, error, make::MonthMake, surplus::Lot,
    workers_part::stock as own_stock,
};
use crate::{DataError, PlaceState, Rules};

/// The debts, by the building that owes and the home that is owed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Credit {
    /// The paydays so far.
    paydays: u32,
    /// What is still due of each delivery, by the payday it was made on and the material. The oldest is paid first.
    due: BTreeMap<(usize, usize), BTreeMap<(u32, usize), u64>>,
    /// What the homes got of each good at today's settling. It is not fetched again today.
    settled: BTreeMap<(usize, usize), u64>,
}

/// The debts that a payment may go to.
#[derive(Clone, Copy)]
struct Open {
    /// Those of deliveries up to this payday.
    until: u32,
    /// Those for this material alone.
    material: Option<usize>,
}

impl Open {
    const ALL: Self = Self {
        until: u32::MAX,
        material: None,
    };

    fn covers(self, (payday, material): (u32, usize)) -> bool {
        payday <= self.until && self.material.is_none_or(|only| only == material)
    }
}

/// The store of a building that pays.
pub(super) struct Payer<'a> {
    pub(super) rules: &'a Rules,
    pub(super) place: &'a mut PlaceState,
    pub(super) make: &'a mut MonthMake,
    pub(super) receipts: &'a Receipts,
    pub(super) building: usize,
    /// The units of each good that the store does not pay with, beside the wood for its pans' fires.
    pub(super) kept: Vec<u64>,
}

impl Payer<'_> {
    pub(super) fn spare(&self, good: usize) -> u64 {
        own_stock(&self.place.buildings[self.building], good)
            .saturating_sub(self.make.firewood.of(self.building, good))
            .saturating_sub(self.kept[good])
    }

    /// Hand a home one unit, if it has room for it.
    fn give(&mut self, good: usize, pop: usize) -> Result<bool, DataError> {
        if !self
            .receipts
            .home_takes(self.rules, self.place, pop, good)?
        {
            return Ok(false);
        }
        let store = &mut self.place.buildings[self.building];
        let lot = Lot::withdraw(self.rules, store, good, 1)?;
        self.make
            .left(self.building, good, own_stock(store, good))?;
        lot.hand_to(self.rules, self.place, pop, self.receipts)?;
        Ok(true)
    }
}

/// The goods that a debt is paid in first, in the order of the rules.
fn clothes(rules: &Rules) -> impl Iterator<Item = usize> + '_ {
    let goods = rules.goods.iter().enumerate();
    goods.filter_map(|(good, item)| (item.clothing_person_days > 0).then_some(good))
}

impl Credit {
    /// Another payday has come.
    pub(super) fn begin_payday(&mut self) {
        self.paydays += 1;
        self.settled.clear();
    }

    /// The building took material worth this much of the home today.
    pub(super) fn owe(&mut self, building: usize, pop: usize, material: usize, value: u64) {
        let due = self.due.entry((building, pop)).or_default();
        *due.entry((self.paydays, material)).or_default() += value;
    }

    /// What a home got of a good at today's settling.
    pub(super) fn settled(&self, pop: usize, good: usize) -> u64 {
        self.settled.get(&(pop, good)).copied().unwrap_or(0)
    }

    /// The buildings that owe something.
    pub(super) fn payers(&self) -> BTreeSet<usize> {
        self.due.keys().map(|&(building, _)| building).collect()
    }

    /// Whether a building must settle today: a debt of it is of the last payday but one, or older.
    pub(super) fn settles(&self, building: usize) -> bool {
        self.expiring()
            .is_some_and(|open| self.owed(building, open).next().is_some())
    }

    fn expiring(&self) -> Option<Open> {
        let until = self.paydays.checked_sub(2)?;
        Some(Open {
            until,
            material: None,
        })
    }

    /// The homes that a building owes, each with how much.
    fn owed(&self, building: usize, open: Open) -> impl Iterator<Item = (usize, u64)> + '_ {
        let homes = self.due.range((building, 0)..(building + 1, 0));
        homes.filter_map(move |(&(_, pop), due)| {
            let due = due.iter().filter(|&(&delivery, _)| open.covers(delivery));
            let owed = due.map(|(_, value)| value).sum();
            (owed > 0).then_some((pop, owed))
        })
    }

    #[cfg(test)]
    pub(super) fn owed_by(&self, building: usize) -> Vec<(usize, u64)> {
        self.owed(building, Open::ALL).collect()
    }

    /// Pay with up to `units` of a good, one after the other, each to the home that is owed the most of those that are owed its price and
    /// have room for it. Returns how many were paid.
    fn pay(
        &mut self,
        (building, open): (usize, Open),
        price: u64,
        units: u64,
        mut give: impl FnMut(usize) -> Result<bool, DataError>,
    ) -> Result<u64, DataError> {
        let mut full = BTreeSet::new();
        let mut paid = 0;
        while price > 0 && paid < units {
            let most = self
                .owed(building, open)
                .filter(|(pop, owed)| *owed >= price && !full.contains(pop))
                .max_by_key(|&(pop, owed)| (owed, std::cmp::Reverse(pop)));
            let Some((pop, _)) = most else {
                break;
            };
            if give(pop)? {
                self.debit((building, pop), open, price)?;
                paid += 1;
            } else {
                full.insert(pop);
            }
        }
        Ok(paid)
    }

    fn debit(&mut self, key: (usize, usize), open: Open, price: u64) -> Result<(), DataError> {
        let mut left = price;
        if let Some(due) = self.due.get_mut(&key) {
            for (_, value) in due.iter_mut().filter(|entry| open.covers(*entry.0)) {
                let part = left.min(*value);
                *value -= part;
                left -= part;
            }
            due.retain(|_, value| *value > 0);
            if due.is_empty() {
                self.due.remove(&key);
            }
        }
        if left > 0 {
            return Err(error("a home was paid more than it is owed"));
        }
        Ok(())
    }

    /// Of `units` that a building made of a good today, pay the homes. Returns what is left to route.
    pub(super) fn pay_new(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        receipts: &mut Receipts,
        (building, good): (usize, usize),
        units: u64,
    ) -> Result<u64, DataError> {
        let item = &rules.goods[good];
        if item.clothing_person_days == 0 {
            return Ok(units);
        }
        let paid = self.pay((building, Open::ALL), item.base_price, units, |pop| {
            receipts.pay_home(rules, place, (building, good), pop)
        })?;
        Ok(units - paid)
    }

    /// Offer the clothing that lies free in the stores of the buildings that owe something. What is paid out is free no more.
    pub(super) fn offer_clothes(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        make: &mut MonthMake,
        receipts: &Receipts,
        protection: &mut Protection,
    ) -> Result<(), DataError> {
        for building in self.payers() {
            let Some(free) = protection.free.get_mut(&Holding::Building(building)) else {
                continue;
            };
            let stock = &place.buildings[building].stock;
            let kept = stock.iter().zip(&*free).map(|(all, free)| all - free);
            let kept = kept.collect();
            let mut payer = Payer {
                rules,
                place,
                make,
                receipts,
                building,
                kept,
            };
            for good in clothes(rules) {
                free[good] -= self.pay_stored(&mut payer, Open::ALL, good)?;
            }
        }
        Ok(())
    }

    fn pay_stored(
        &mut self,
        payer: &mut Payer<'_>,
        open: Open,
        good: usize,
    ) -> Result<u64, DataError> {
        let (building, spare) = (payer.building, payer.spare(good));
        let price = payer.rules.goods[good].base_price;
        let mut homes = Vec::new();
        let paid = self.pay((building, open), price, spare, |pop| {
            let given = payer.give(good, pop)?;
            if given {
                homes.push(pop);
            }
            Ok(given)
        })?;
        for pop in homes {
            *self.settled.entry((pop, good)).or_default() += 1;
        }
        Ok(paid)
    }

    /// Settle a building's debts of the last payday but one, after its workers have their `wages`, the goods they were paid in today.
    /// Returns the value that lapses.
    pub(super) fn settle(
        &mut self,
        payer: &mut Payer<'_>,
        wages: &[usize],
    ) -> Result<u64, DataError> {
        self.expiring()
            .map_or(Ok(0), |open| self.settle_open(payer, open, wages))
    }

    /// The year is over: settle all of a building's debts.
    pub(super) fn close(
        &mut self,
        payer: &mut Payer<'_>,
        wages: &[usize],
    ) -> Result<u64, DataError> {
        self.settle_open(payer, Open::ALL, wages)
    }

    /// Clothing first, then the materials themselves, each against what is due for it, then what the workers are paid in.
    fn settle_open(
        &mut self,
        payer: &mut Payer<'_>,
        open: Open,
        wages: &[usize],
    ) -> Result<u64, DataError> {
        let rules = payer.rules;
        for good in clothes(rules) {
            self.pay_stored(payer, open, good)?;
        }
        for material in self.materials(payer.building, open) {
            let own = Open {
                material: Some(material),
                ..open
            };
            self.pay_stored(payer, own, material)?;
        }
        for &good in wages {
            self.pay_stored(payer, open, good)?;
        }
        let lapsed = self.owed(payer.building, open).map(|(_, value)| value);
        let lapsed = lapsed.sum();
        for (&(building, _), due) in &mut self.due {
            if building == payer.building {
                due.retain(|&delivery, _| !open.covers(delivery));
            }
        }
        self.due.retain(|_, due| !due.is_empty());
        Ok(lapsed)
    }

    fn materials(&self, building: usize, open: Open) -> BTreeSet<usize> {
        let homes = self.due.range((building, 0)..(building + 1, 0));
        homes
            .flat_map(|(_, due)| due.keys())
            .filter(|&&delivery| open.covers(delivery))
            .map(|&(_, material)| material)
            .collect()
    }
}
