//! What a home fetches ahead from its stores (CK-797): the food that keeps which its diet calls for, planned once over all its stores.
//!
//! When it fetches, and how many calories, is the draw's own rule. Only the home's own supper fetches this way.

use super::{
    draws_intake_and_targets::{MealDiet, MealPlaceCache, Store, take},
    plate::Foods,
};
use crate::{
    OwnerTurn, PlaceState, Rules, TurnPool,
    contracts::{PlaceEstateLocks, Resource},
    diet_classes::share_out,
    pop_store_accepts,
};
use std::cmp::Reverse;

#[cfg(test)]
#[path = "fetch_tests.rs"]
mod tests;

/// What an entry of the diet, or a food under trial, still lacks for the days ahead, and its foods in the order in which they fill it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Lack {
    pub(super) kcal: u128,
    pub(super) foods: Vec<usize>,
}

/// What a home goes by when it fetches for its own table.
#[derive(Clone, Copy)]
pub(super) struct Wants<'a> {
    pub(super) foods: &'a Foods,
    pub(super) diet: &'a MealDiet,
}

/// The units that a home may take of each good, store by store, in the order in which it draws on them.
type Open = Vec<(Store, Vec<u64>)>;

/// A home on its way to its stores.
#[derive(Clone, Copy)]
pub(crate) struct Errand<'a> {
    pub(crate) rules: &'a Rules,
    pub(crate) pop: usize,
    pub(crate) owners: &'a [Vec<u64>],
    pub(crate) prices: &'a [u64],
    pub(crate) locks: &'a PlaceEstateLocks,
}

impl Errand<'_> {
    /// The ordinary draw, as far as the home holds less than `target` calories. Returns whether a store gave any.
    pub(super) fn fetch(
        &self,
        next: &mut PlaceState,
        allowances: &mut [Vec<u64>],
        turn: &mut OwnerTurn<'_>,
        cache: &mut MealPlaceCache,
        wants: Wants<'_>,
        (target, burn): (u128, u64),
    ) -> Option<bool> {
        let goods = &self.rules.goods;
        let home = next.pops.get(self.pop)?;
        let mut pantry = home.consumption.pantry_kcal.clone();
        for (opened, good) in pantry.iter_mut().zip(goods) {
            *opened = good.ready_part(*opened);
        }
        if pantry.is_empty() {
            pantry.resize(goods.len(), 0);
        }
        if home.stock.len() != goods.len() || pantry.len() != goods.len() {
            return None;
        }
        let units = self.at_home(next)?;
        let held = goods.iter().zip(&units).zip(&pantry).try_fold(
            0_u128,
            |sum, ((good, &units), &opened)| {
                sum.checked_add(u128::from(units) * u128::from(good.kcal))?
                    .checked_add(opened.into())
            },
        )?;
        let Some(lacking) = target.checked_sub(held).filter(|&kcal| kcal > 0) else {
            return Some(false);
        };
        let mut open = self.open(next, allowances, turn, cache)?;
        let people = home.workers.checked_add(home.dependents)?;
        let mut may = vec![0; goods.len()];
        for (good, may) in may.iter_mut().enumerate() {
            if goods[good].kcal > 0 && !wants.foods.are_fresh()[good] {
                let there = open
                    .iter()
                    .try_fold(0_u64, |sum, (_, units)| sum.checked_add(units[good]))?;
                if there > 0 {
                    *may = pop_store_accepts(self.rules, people, &home.stock, good, there).ok()?;
                }
            }
        }
        if may.iter().all(|&units| units == 0) {
            return Some(false);
        }
        let of_unit = goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
        let lacks = wants.diet.lacks(
            self.rules,
            wants.foods,
            target,
            burn.into(),
            &units,
            &pantry,
        )?;
        let mut moved = false;
        for (good, units) in plan(&of_unit, &lacks, lacking, &may)? {
            moved |= self.bring(next, allowances, turn, &mut open, good, units)? > 0;
        }
        if moved {
            cache.invalidate();
        }
        Some(moved)
    }

    /// Fresh food within the home's right, for a home that has too little in hand for the day: what spoils soonest first, until it has
    /// `lacking` calories more or finds no more. Returns the calories fetched.
    pub(super) fn fetch_fresh(
        &self,
        next: &mut PlaceState,
        allowances: &mut [Vec<u64>],
        turn: &mut OwnerTurn<'_>,
        cache: &mut MealPlaceCache,
        foods: &Foods,
        lacking: u128,
    ) -> Option<u128> {
        let mut open = self.open(next, allowances, turn, cache)?;
        let mut fresh = foods.fresh().collect::<Vec<_>>();
        foods.order(&mut fresh);
        let mut fetched = 0_u128;
        for good in fresh {
            let kcal = u128::from(self.rules.goods[good].kcal);
            let units = lacking.saturating_sub(fetched).div_ceil(kcal);
            let units = u64::try_from(units).unwrap_or(u64::MAX);
            let moved = self.bring(next, allowances, turn, &mut open, good, units)?;
            fetched = fetched.checked_add(kcal * u128::from(moved))?;
        }
        if fetched > 0 {
            cache.invalidate();
        }
        Some(fetched)
    }

    /// The units of each good that the home holds free.
    fn at_home(&self, next: &PlaceState) -> Option<Vec<u64>> {
        let stock = next.pops[self.pop].stock.iter().enumerate();
        stock
            .map(|(good, &units)| self.locks.personal_available(self.pop, good, units))
            .collect()
    }

    /// What the draw may take of each food in each store: its account, the buildings it has a share in, the common store.
    fn open(
        &self,
        next: &PlaceState,
        allowances: &[Vec<u64>],
        turn: &OwnerTurn<'_>,
        cache: &mut MealPlaceCache,
    ) -> Option<Open> {
        let Self {
            rules,
            pop,
            owners,
            prices,
            locks,
        } = *self;
        if owners.len() != next.buildings.len() || allowances.len() != next.pops.len() {
            return None;
        }
        #[cfg(debug_assertions)]
        if cache.homes_first {
            cache.protected(rules, next, prices, locks, pop)?;
            cache.check_all_unmoved(rules, next, locks);
        }
        let protected = cache.protected(rules, next, prices, locks, pop)?;
        let goods = rules.goods.len();
        let foods = || (0..goods).filter(|&good| rules.goods[good].kcal > 0);
        let free = |index: usize, good: usize, physical: u64| {
            let resource = Resource::Good(u32::try_from(good).ok()?);
            let unlocked = locks.building_available(index, resource, physical)?;
            Some(unlocked.saturating_sub(*protected.get(index)?.get(good)?))
        };
        let mut open = Vec::new();
        for index in crate::storehouses(&next.buildings) {
            let accounts = next.buildings[index].storehouse_accounts.as_ref()?;
            let mut units = vec![0; goods];
            for good in foods() {
                let physical = *accounts.pops.get(pop)?.get(good)?;
                units[good] = locks.account_available(index, pop, good, physical)?;
            }
            open.push((Store::Account(index), units));
        }
        for index in crate::needs_draw_order(&next.buildings) {
            let building = &next.buildings[index];
            if building.storehouse_accounts.is_some() || *owners.get(index)?.get(pop)? == 0 {
                continue;
            }
            let mut units = vec![0; goods];
            for good in foods() {
                let there = free(index, good, *building.stock.get(good)?)?;
                units[good] = turn.most(owners.get(index)?, index, TurnPool::Free(good), there);
            }
            open.push((Store::Building(index), units));
        }
        if let Some(index) = crate::storehouses(&next.buildings).next()
            && *owners.get(index)?.get(pop)? > 0
        {
            let accounts = next.buildings[index].storehouse_accounts.as_ref()?;
            let mut units = vec![0; goods];
            for good in foods() {
                let there = free(index, good, *accounts.communal.get(good)?)?
                    .min(*allowances.get(pop)?.get(good)?);
                units[good] = turn.right(index, good, there).unwrap_or(there);
            }
            open.push((Store::Common(index), units));
        }
        Some(open)
    }

    /// Brings units of a good home, store by store, as many as the home has room for. Returns how many it brought.
    fn bring(
        &self,
        next: &mut PlaceState,
        allowances: &mut [Vec<u64>],
        turn: &mut OwnerTurn<'_>,
        open: &mut Open,
        good: usize,
        units: u64,
    ) -> Option<u64> {
        let pop = self.pop;
        let mut lacks = units;
        for (store, there) in open {
            let asked = lacks.min(there[good]);
            if asked == 0 {
                continue;
            }
            let left = crate::receive_pop(self.rules, &mut next.pops[pop], good, asked).ok()?;
            let moved = asked.checked_sub(left)?;
            if moved > 0 {
                take(
                    self.rules,
                    next,
                    pop,
                    *store,
                    good,
                    moved,
                    self.prices,
                    self.locks,
                )?;
                if let Store::Building(index) | Store::Common(index) = *store {
                    turn.took(index, TurnPool::Free(good), moved);
                }
                if let Store::Common(_) = *store {
                    let allowance = &mut allowances[pop][good];
                    *allowance = allowance.checked_sub(moved)?;
                }
                there[good] -= moved;
                lacks -= moved;
            }
            if left > 0 {
                break;
            }
        }
        Some(units - lacks)
    }
}

/// The units to fetch, in the order in which they are taken: `lacking` calories for the `lacks` of the diet, out of the `may` units that
/// the home may take of each food.
///
/// Each lack gets its part of the calories, planned in its own foods as far as they go. What that leaves over is planned in all the food,
/// in proportion to what may still be taken of each. A food is rounded to whole units once: down, and then one unit more of those that
/// lost most by it, until the calories are reached.
fn plan(of_unit: &[u64], lacks: &[Lack], lacking: u128, may: &[u64]) -> Option<Vec<(usize, u64)>> {
    let mut left = of_unit
        .iter()
        .zip(may)
        .map(|(&kcal, &units)| u128::from(kcal) * u128::from(units))
        .collect::<Vec<_>>();
    let sum = |amounts: &[u128]| {
        amounts
            .iter()
            .try_fold(0_u128, |sum, &kcal| sum.checked_add(kcal))
    };
    let weights = lacks.iter().map(|lack| lack.kcal).collect::<Vec<_>>();
    let parts = share_out(lacking.min(sum(&weights)?), &weights)?;
    let mut rest = lacking.checked_sub(sum(&parts)?)?;
    let mut order = Vec::new();
    for (lack, mut part) in lacks.iter().zip(parts) {
        for &good in &lack.foods {
            let kcal = part.min(left[good]);
            if kcal > 0 {
                order.push((good, kcal));
                left[good] -= kcal;
                part -= kcal;
            }
        }
        rest = rest.checked_add(part)?;
    }
    let others = share_out(rest.min(sum(&left)?), &left)?;
    order.extend(others.into_iter().enumerate().filter(|&(_, kcal)| kcal > 0));

    let mut planned = vec![0_u128; of_unit.len()];
    let mut fetch = Vec::new();
    let mut reached = 0_u128;
    for (good, kcal) in order {
        let unit = u128::from(of_unit[good]);
        let before = planned[good] / unit;
        planned[good] = planned[good].checked_add(kcal)?;
        let units = planned[good] / unit - before;
        if units > 0 {
            fetch.push((good, u64::try_from(units).ok()?));
            reached = reached.checked_add(units.checked_mul(unit)?)?;
        }
    }
    let lost = |good: usize| planned[good].checked_rem(of_unit[good].into()).unwrap_or(0);
    let mut rounded = (0..planned.len())
        .filter(|&good| lost(good) > 0)
        .collect::<Vec<_>>();
    rounded.sort_by_key(|&good| (Reverse(lost(good)), good));
    for good in rounded {
        if reached >= lacking {
            break;
        }
        fetch.push((good, 1));
        reached = reached.checked_add(of_unit[good].into())?;
    }
    Some(fetch)
}
