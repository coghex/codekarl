//! Historical pantry quantities and age retirement (design §5.3 and T2).

use super::{
    Holding, PlaceLedger, Protection, add,
    allocation::{Assignment, Inputs},
    error,
    make::MonthMake,
    workers_part::Worked,
};
use crate::{
    BuildingState, DataError, PlaceState, Rules, daily_recipe::keeping::is_fresh, spoilage,
};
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

    /// What a building has of each good for one of its methods alone, in units: opened, and kept in its store.
    pub(super) fn kept_for(
        &self,
        protection: &Protection,
        (building, method): (usize, usize),
        goods: usize,
    ) -> Vec<Q> {
        let row = protection.reserved_recipe.get(&(building, method));
        (0..goods)
            .map(|good| {
                let free = self.free.get(&(building, good));
                let reserved = self.reserved.get(&(building, method, good));
                let opened = free.into_iter().chain(reserved).map(Bucket::total);
                let opened = opened.fold(Q::ZERO, |all, part| all + part);
                opened / Q::from(1000_u64) + Q::from(row.map_or(0, |row| row[good]))
            })
            .collect()
    }

    /// What a recipe of the building may use of each good, free and reserved for it. One that `keeps` food finds its fresh food in its own
    /// building alone, as in play. It opens its own store first, so what it opens never comes from another either.
    pub(super) fn availability(
        &self,
        place: &PlaceState,
        protection: &Protection,
        make: &MonthMake,
        (building, method): (usize, usize),
        rules: &Rules,
        keeps: bool,
    ) -> (Vec<Q>, Vec<Q>) {
        let goods = rules.goods.len();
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
                if keeps && donor != building && is_fresh(&rules.goods[good]) {
                    continue;
                }
                *available += Q::from(open_to(place, protection, make, building, donor, good));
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

/// What a building's recipe may open of a good in `source`. In another building it takes only what lies past the workers' part.
fn open_to(
    place: &PlaceState,
    protection: &Protection,
    make: &MonthMake,
    building: usize,
    source: usize,
    good: usize,
) -> u64 {
    let open = protection.open(source, good);
    if source == building {
        return open;
    }
    let stock = place.buildings[source].stock[good];
    open.min(stock.saturating_sub(make.part.held(source, good)))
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
            let open = open_to(
                self.place,
                self.protection,
                self.monthly_make,
                building,
                source,
                good,
            );
            if let Some(row) = self.protection.free.get_mut(&Holding::Building(source)) {
                let taken = units.min(open);
                let kept = self.monthly_make.kept[source][good];
                let store = &mut self.place.buildings[source];
                bucket.open(store, good, taken)?;
                self.monthly_make.left(source, good, store.stock[good])?;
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

    /// Open the wood that lies in the building for its pans' fires, up to `most` units, and return how many. It was in nobody's free stock
    /// and is nobody's make (CK-836).
    fn open_firewood(
        &mut self,
        bucket: &mut Bucket,
        building: usize,
        good: usize,
        most: u64,
    ) -> Result<u64, DataError> {
        let taken = most.min(self.monthly_make.firewood.of(building, good));
        self.monthly_make.firewood.take(building, taken)?;
        bucket.open(&mut self.place.buildings[building], good, taken)?;
        add(&mut self.ledger.recipe_opened[good], taken)?;
        Ok(taken)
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
        let store = &mut self.place.buildings[building];
        bucket.open(store, good, taken)?;
        self.monthly_make.left(building, good, store.stock[good])?;
        self.monthly_make.used(building, good, kept)?;
        row[good] -= taken;
        add(&mut self.ledger.recipe_opened[good], taken)?;
        Ok(taken)
    }

    /// How many of the units that a recipe opens come from its building's own store, which it opens first.
    fn own_store_part(&self, (building, method): (usize, usize), good: usize, units: u64) -> u64 {
        let reserved = self.protection.reserved_recipe.get(&(building, method));
        let reserved = reserved.map_or(0, |row| row[good]).min(units);
        reserved + self.protection.open(building, good).min(units - reserved)
    }

    /// The whole units of fresh food that a recipe would open in its building's own store, by good. Fresh food is never a container.
    pub(super) fn fresh_to_open(
        &self,
        rules: &Rules,
        pantries: &Pantries,
        (building, method): (usize, usize),
        inputs: &Inputs,
        assignment: &Assignment,
    ) -> Result<Vec<u64>, DataError> {
        let mut opened = vec![0; rules.goods.len()];
        for (good, item) in rules.goods.iter().enumerate() {
            if !is_fresh(item) {
                continue;
            }
            let rows = &assignment.physical[..inputs.non_container];
            let need = rows.iter().fold(Q::ZERO, |total, row| total + &row[good]);
            let buckets = [
                pantries.free.get(&(building, good)),
                pantries.reserved.get(&(building, method, good)),
            ];
            let held = buckets
                .into_iter()
                .flatten()
                .fold(Q::ZERO, |held, bucket| held + bucket.total());
            let units = whole_to_open(&(need * Q::from(1000_u64) - held).max(Q::ZERO))?;
            opened[good] = self.own_store_part((building, method), good, units);
        }
        Ok(opened)
    }

    /// Take what the workers' part gives of the units that a recipe is about to open, off its homes' portions. The part and the rest give as
    /// they stand to each other in what no other work of the building holds. Returns how many come from the building's own store, and what
    /// each home's portion gave of them: nothing for a good that the building does not make.
    fn open_part(
        &mut self,
        (building, method): (usize, usize),
        good: usize,
        units: u64,
    ) -> Result<(u64, Option<Vec<u64>>), DataError> {
        let own = self.own_store_part((building, method), good, units);
        if !self.monthly_make.part.covers(building, good) {
            return Ok((own, None));
        }
        let others = self.protection.for_other_work(building, method, good);
        let open = self.place.buildings[building].stock[good]
            .checked_sub(others)
            .ok_or_else(|| error("reservation exceeds stock"))?;
        let gave = self.monthly_make.part.work(building, good, own, open)?;
        Ok((own, gave))
    }

    /// Debit in container-first order, including the separate successive age retirements. Returns whose the main input was, by good.
    pub(super) fn commit(
        &mut self,
        pantries: &mut Pantries,
        building: usize,
        method: usize,
        inputs: &Inputs,
        assignment: &Assignment,
    ) -> Result<Vec<(usize, Worked)>, DataError> {
        let mut main = Vec::new();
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
            let from_firewood = if inputs.boils {
                self.open_firewood(free, building, g, container_openings)?
            } else {
                0
            };
            self.open_free(free, building, g, container_openings - from_firewood)?;
            free.debit(&container)?;
            let from_reserved_pantry = other.clone().min(reserved.total());
            reserved.debit(&from_reserved_pantry)?;
            let mut worked = Worked {
                whole: assignment.physical[0][g].clone(),
                nobodys: assignment.physical[0][g].clone(),
                homes: Vec::new(),
            };
            let mut remaining = &other - from_reserved_pantry;
            let from_free_pantry = remaining.clone().min(free.total());
            free.debit(&from_free_pantry)?;
            remaining -= from_free_pantry;
            if inputs.boils {
                self.open_firewood(free, building, g, whole_to_open(&remaining)?)?;
                let burnt = remaining.clone().min(free.total());
                free.debit(&burnt)?;
                remaining -= burnt;
            }
            if !remaining.is_zero() {
                let remaining_openings = whole_to_open(&remaining)?;
                let (own, gave) = self.open_part((building, method), g, remaining_openings)?;
                // The opened pantry has no part, and of what is opened now each home has what its portion gave. What comes out of another
                // building's store is always the owners': it lay past the part there.
                let each = &worked.whole * (&remaining / &other) / Q::from(remaining_openings);
                let followed = if gave.is_some() {
                    remaining_openings
                } else {
                    remaining_openings - own
                };
                worked.nobodys -= Q::from(followed) * &each;
                let gave = gave.unwrap_or_default().into_iter();
                worked.homes = gave.map(|units| Q::from(units) * &each).collect();
                let taken =
                    self.open_reserved(reserved, building, method, g, remaining_openings)?;
                let debit_res = remaining.clone().min(Q::from(taken) * Q::from(1000_u64));
                reserved.debit(&debit_res)?;
                let taken_free = remaining_openings - taken;
                self.open_free(free, building, g, taken_free)?;
                free.debit(&(remaining - debit_res))?;
            }
            self.ledger.pantry_consumed_milli[g] += container + other;
            if !worked.whole.is_zero() {
                main.push((g, worked));
            }
        }
        Ok(main)
    }
}
