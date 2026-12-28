//! Historical pantry quantities and age retirement (design §5.3 and T2).

use super::{
    Holding, PlaceLedger, Protection, add,
    allocation::{Assignment, Inputs},
    error,
    make::MonthMake,
};
use crate::{BuildingState, DataError, PlaceState, spoilage};
use ck_sim::exact_ratio::ExactRatio as Q;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Bucket {
    pub(super) milli: u64,
    pub(super) fraction: Q,
    pub(super) age: u128,
}

impl Bucket {
    pub(super) fn total(&self) -> Q {
        Q::from(self.milli) + &self.fraction
    }

    pub(super) fn debit(&mut self, used: &Q) -> Result<(), DataError> {
        let after = self.total() - used;
        let milli = u64::try_from(after.floor().to_integer())
            .map_err(|_| error("historical pantry debit exceeds balance"))?;
        let removed = self.milli - milli;
        self.age = if milli == 0 {
            0
        } else {
            self.age
                - spoilage::moved_remainder(self.milli, self.age, removed)
                    .ok_or_else(|| error("invalid historical pantry age"))?
        };
        self.milli = milli;
        self.fraction = after - Q::from(milli);
        Ok(())
    }

    pub(super) fn spoil(&mut self, rate: u32) -> Result<Q, DataError> {
        let (lost, age) = spoilage::daily_loss(self.milli, self.age, rate)
            .ok_or_else(|| error("invalid pantry spoilage"))?;
        self.age = age;
        if lost == 0 {
            return Ok(Q::ZERO);
        }
        self.milli -= lost;
        let mut spoiled = Q::from(lost);
        if self.milli == 0 {
            spoiled += std::mem::take(&mut self.fraction);
        }
        Ok(spoiled)
    }

    fn open(
        &mut self,
        source: &mut BuildingState,
        good: usize,
        make: &mut u64,
        units: u64,
    ) -> Result<(), DataError> {
        if units == 0 {
            return Ok(());
        }
        let key = u32::try_from(good).map_err(|_| error("good index exceeds u32"))?;
        let ages = &mut source.recipe_state.stock_spoilage;
        let (source_age, pantry_age) = spoilage::transfer_remainders(
            (source.stock[good], ages.get(key)),
            (self.milli, self.age),
            units,
            1000,
        )
        .ok_or_else(|| error("invalid historical pantry opening"))?;
        self.milli = self
            .milli
            .checked_add(
                units
                    .checked_mul(1000)
                    .ok_or_else(|| error("historical pantry overflow"))?,
            )
            .ok_or_else(|| error("historical pantry overflow"))?;
        self.age = pantry_age;
        source.stock[good] -= units;
        ages.set(key, source_age);
        *make = (*make).min(source.stock[good]);
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Pantries {
    pub(super) free: BTreeMap<(usize, usize), Bucket>,
    pub(super) reserved: BTreeMap<(usize, usize, usize), Bucket>,
}

impl Pantries {
    pub(super) fn spoil_building(
        &mut self,
        building: usize,
        rates: &[u32],
        spoiled: &mut [Q],
    ) -> Result<(), DataError> {
        for (&(b, g), bucket) in &mut self.free {
            if b == building {
                spoiled[g] += bucket.spoil(rates[g])?;
            }
        }
        for (&(b, _, g), bucket) in &mut self.reserved {
            if b == building {
                spoiled[g] += bucket.spoil(rates[g])?;
            }
        }
        Ok(())
    }

    pub(super) fn remaining(&self, goods: usize) -> Vec<Q> {
        let mut remaining = vec![Q::ZERO; goods];
        for (&(_, g), bucket) in &self.free {
            remaining[g] += bucket.total();
        }
        for (&(_, _, g), bucket) in &self.reserved {
            remaining[g] += bucket.total();
        }
        remaining
    }

    pub(super) fn availability(
        &self,
        place: &PlaceState,
        protection: &Protection,
        building: usize,
        method: usize,
        goods: usize,
    ) -> (Vec<Q>, Vec<Q>) {
        let mut free = vec![Q::ZERO; goods];
        let mut reserved = free.clone();
        for g in 0..goods {
            free[g] =
                self.free.get(&(building, g)).map_or(Q::ZERO, Bucket::total) / Q::from(1000_u64);
            reserved[g] = self
                .reserved
                .get(&(building, method, g))
                .map_or(Q::ZERO, Bucket::total)
                / Q::from(1000_u64);
            if let Some(row) = protection.reserved_recipe.get(&(building, method)) {
                reserved[g] += Q::from(row[g]);
            }
        }
        for donor in donors(place, building) {
            for (good, available) in free.iter_mut().enumerate() {
                *available += Q::from(protection.open(donor, good));
            }
        }
        (free, reserved)
    }
}

fn donors(place: &PlaceState, building: usize) -> impl Iterator<Item = usize> + '_ {
    std::iter::once(building).chain(place.buildings.iter().enumerate().filter_map(
        move |(index, state)| {
            (index != building
                && !state.abandoned
                && state.storehouse_accounts.is_none()
                && state.storage.is_none())
            .then_some(index)
        },
    ))
}

fn whole_to_open(need: &Q) -> Result<u64, DataError> {
    u64::try_from((need / Q::from(1000_u64)).ceil().to_integer())
        .map_err(|_| error("historical pantry opening exceeds u64"))
}

/// The mutable books that every physical opening must update together.
pub(super) struct Withdrawal<'a> {
    pub(super) place: &'a mut PlaceState,
    pub(super) monthly_make: &'a mut MonthMake,
    pub(super) protection: &'a mut Protection,
    pub(super) ledger: &'a mut PlaceLedger,
}

impl Withdrawal<'_> {
    fn open_free(
        &mut self,
        bucket: &mut Bucket,
        building: usize,
        good: usize,
        mut units: u64,
    ) -> Result<(), DataError> {
        let sources = donors(self.place, building).collect::<Vec<_>>();
        for source in sources {
            if units == 0 {
                break;
            }
            let open = self.protection.open(source, good);
            if let Some(row) = self.protection.free.get_mut(&Holding::Building(source)) {
                let taken = units.min(open);
                let kept = self.monthly_make.kept[source][good];
                bucket.open(
                    &mut self.place.buildings[source],
                    good,
                    &mut self.monthly_make.kept[source][good],
                    taken,
                )?;
                // What another workplace takes stands in for a sale: the makers are paid for it.
                if source == building {
                    self.monthly_make.used(source, good, kept)?;
                }
                row[good] -= taken;
                units -= taken;
                let for_pan = self.protection.for_pan.as_mut();
                if let Some(row) = for_pan.and_then(|rows| rows.get_mut(&Holding::Building(source)))
                {
                    row[good] -= taken;
                }
                add(&mut self.ledger.recipe_opened[good], taken)?;
            }
        }
        if units != 0 {
            return Err(error("recipe exceeds free stock"));
        }
        Ok(())
    }

    fn open_reserved(
        &mut self,
        bucket: &mut Bucket,
        building: usize,
        method: usize,
        good: usize,
        want: u64,
    ) -> Result<u64, DataError> {
        let Some(row) = self.protection.reserved_recipe.get_mut(&(building, method)) else {
            return Ok(0);
        };
        let taken = want.min(row[good]);
        let kept = self.monthly_make.kept[building][good];
        bucket.open(
            &mut self.place.buildings[building],
            good,
            &mut self.monthly_make.kept[building][good],
            taken,
        )?;
        self.monthly_make.used(building, good, kept)?;
        row[good] -= taken;
        add(&mut self.ledger.recipe_opened[good], taken)?;
        Ok(taken)
    }

    /// Debit in container-first order, including the separate successive age retirements.
    pub(super) fn commit(
        &mut self,
        pantries: &mut Pantries,
        building: usize,
        method: usize,
        inputs: &Inputs,
        assignment: &Assignment,
    ) -> Result<(), DataError> {
        for g in 0..self.ledger.recipe_opened.len() {
            let need = |rows: &[Vec<Q>]| {
                rows.iter().fold(Q::ZERO, |total, row| total + &row[g]) * Q::from(1000_u64)
            };
            let container = need(&assignment.physical[inputs.non_container..]);
            let other = need(&assignment.physical[..inputs.non_container]);
            if container.is_zero() && other.is_zero() {
                continue;
            }
            let free = pantries.free.entry((building, g)).or_default();
            let reserved = pantries.reserved.entry((building, method, g)).or_default();
            let container_openings = whole_to_open(&(&container - free.total()).max(Q::ZERO))?;
            self.open_free(free, building, g, container_openings)?;
            free.debit(&container)?;
            let from_reserved_pantry = other.clone().min(reserved.total());
            reserved.debit(&from_reserved_pantry)?;
            let mut remaining = &other - from_reserved_pantry;
            let from_free_pantry = remaining.clone().min(free.total());
            free.debit(&from_free_pantry)?;
            remaining -= from_free_pantry;
            if !remaining.is_zero() {
                let remaining_openings = whole_to_open(&remaining)?;
                let taken =
                    self.open_reserved(reserved, building, method, g, remaining_openings)?;
                let debit_res = remaining.clone().min(Q::from(taken) * Q::from(1000_u64));
                reserved.debit(&debit_res)?;
                let taken_free = remaining_openings - taken;
                self.open_free(free, building, g, taken_free)?;
                free.debit(&(remaining - debit_res))?;
            }
            self.ledger.pantry_consumed_milli[g] += container + other;
        }
        Ok(())
    }
}
