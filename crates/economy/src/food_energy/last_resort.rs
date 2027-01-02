//! The last resort (CK-895): a home that has too little of everything else eats grain that should have been milled first, before it kills an
//! animal for want of food.
//!
//! It eats of it until it has had half of what it burns today. That is one allowance for the home and the day, whatever it has of each
//! grain and wherever it lies. What is left of the last bushel stays in its pantry, and the next last resort eats that first.

use super::{Errand, Store, count_opened, eat_kcal_with_locks, take};
use crate::{
    DailyConsumptionLedger, FreshRights, PlaceState, Rules,
    contracts::Resource,
    food_plan::{self, GrainPlace},
    spoilage,
};
use ck_sim::exact_ratio::ExactRatio;
use std::{cmp::Reverse, collections::BTreeMap};

/// The kcal of unmilled grain that a home may still eat today. `eaten` is all that it has eaten, such grain included.
#[must_use]
pub const fn allowance(burn: u64, eaten: u64) -> u64 {
    (burn / 2).saturating_sub(eaten)
}

/// The kcal a home must have eaten today for no animal to be killed for its food, and no vehicle taken apart for its team. Half of an odd burn is rounded down where grain must be
/// milled, as it is for the last resort, or a home would kill an animal for the one calorie that this leaves. Elsewhere it is rounded up.
#[must_use]
pub fn emergency_half(rules: &Rules, burn: u64) -> u64 {
    if food_plan::milling_active(rules) {
        burn / 2
    } else {
        burn.div_ceil(2)
    }
}

/// Whole units of a grain that a home may open, and where they lie.
#[derive(Clone, Copy, Debug)]
pub struct Bushels<S> {
    /// Where they lie.
    pub from: S,
    /// The good, by its place among the goods.
    pub good: usize,
    /// How many there are.
    pub units: u64,
    /// What they lose a day where they lie, in millionths.
    pub rate: u32,
    /// Whether they are promised to a mill.
    pub claimed: bool,
}

/// One step of a last resort: units to open, if it eats more than is open, and the kcal that it eats of the good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Serving<S> {
    /// The good, by its place among the goods.
    pub good: usize,
    /// Where units are opened, and how many.
    pub open: Option<(S, u64)>,
    /// The kcal eaten.
    pub kcal: u64,
}

/// What a home eats for its `allowance`: first of what is open, by good in kcal, and then of its bushels. Of each the good that loses most a
/// day goes first, and what is equal in the order of the goods and of the list. What is promised to a mill is opened when nothing else is left.
pub fn servings<S: Copy>(
    rules: &Rules,
    mut allowance: u64,
    pantry: impl Fn(usize) -> u64,
    mut bushels: Vec<Bushels<S>>,
) -> Option<Vec<Serving<S>>> {
    let mut servings = Vec::new();
    let marked = rules.goods.iter().enumerate();
    let mut open: Vec<_> = marked
        .filter(|(_, good)| good.is_unmilled())
        .map(|(good, item)| (Reverse(item.spoil_ppm), good, pantry(good)))
        .collect();
    open.sort_unstable();
    for (_, good, there) in open {
        let kcal = allowance.min(there);
        if kcal > 0 {
            servings.push(Serving {
                good,
                open: None,
                kcal,
            });
            allowance -= kcal;
        }
    }
    bushels.sort_by_key(|lot| (lot.claimed, Reverse(lot.rate), lot.good));
    for lot in bushels {
        let of_unit = rules.goods.get(lot.good)?.food_value();
        let units = allowance.div_ceil(of_unit).min(lot.units);
        if units > 0 {
            let kcal = allowance.min(units.checked_mul(of_unit)?);
            servings.push(Serving {
                good: lot.good,
                open: Some((lot.from, units)),
                kcal,
            });
            allowance -= kcal;
        }
    }
    Some(servings)
}

/// What the homes of a place may still take today of the unmilled grain in its buildings. It is divided when the first home asks for it, among
/// all the owners that have people, so that a lord who eats elsewhere finds his part untouched.
#[derive(Debug, Default)]
pub(crate) struct GrainRights(Option<FreshRights>);

/// What a home has had of its last resort: the kcal and the units opened of each good. Empty if it had nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Raw {
    pub(crate) kcal: BTreeMap<usize, u64>,
    pub(crate) opened: BTreeMap<usize, u64>,
}

impl Raw {
    /// All of its kcal.
    pub(crate) fn sum(&self) -> Option<u64> {
        let mut kcal = self.kcal.values();
        kcal.try_fold(0_u64, |sum, &kcal| sum.checked_add(kcal))
    }

    /// Puts it with what the home ate and opened before, by good.
    pub(crate) fn join<T: TryFrom<u128> + Into<u128> + Copy>(
        &self,
        eaten: &mut [T],
        opened: &mut [u64],
    ) -> Option<()> {
        for (&good, &kcal) in &self.kcal {
            let row = eaten.get_mut(good)?;
            *row = T::try_from((*row).into().checked_add(kcal.into())?).ok()?;
        }
        for (&good, &units) in &self.opened {
            let row = opened.get_mut(good)?;
            *row = row.checked_add(units)?;
        }
        Some(())
    }
}

impl GrainRights {
    fn divided(&mut self, errand: &Errand<'_>, place: &PlaceState) -> Option<&mut FreshRights> {
        if self.0.is_none() {
            let goods = errand.rules.goods.len();
            let mut rights = FreshRights::of_recipes(goods);
            for (building, owners) in errand.owners.iter().enumerate() {
                let shares = owners.iter().zip(&place.pops);
                let shares: Vec<u64> = shares
                    .map(|(&share, home)| {
                        let empty = home.workers == 0 && home.dependents == 0;
                        if empty { 0 } else { share }
                    })
                    .collect();
                if shares.iter().all(|&share| share == 0) {
                    continue;
                }
                for good in 0..goods {
                    if errand.rules.goods[good].is_unmilled() {
                        let units = in_building(errand, place, building, good)?;
                        rights.divide(building, good, units, &shares).ok()?;
                    }
                }
            }
            self.0 = Some(rights);
        }
        self.0.as_mut()
    }

    /// The home's bushels in every place, its own store first. What its buildings have set aside for their work is among them.
    fn bushels(
        &mut self,
        errand: &Errand<'_>,
        place: &PlaceState,
        allowances: &[Vec<u64>],
    ) -> Option<Vec<Bushels<Option<Store>>>> {
        let Errand {
            rules, pop, locks, ..
        } = *errand;
        let rights = self.divided(errand, place)?;
        let claims = claims(place, pop)?;
        let mut bushels = Vec::new();
        let mut add = |from: Option<Store>, good: usize, units: u64, rate: u32| {
            let at = match from {
                None => GrainPlace::Store,
                Some(Store::Account(index)) => GrainPlace::Account(index),
                Some(
                    Store::Building(index)
                    | Store::Common(index)
                    | Store::Workers(index)
                    | Store::Recipes(index),
                ) => GrainPlace::Share(index),
            };
            let claimed = claims.get(&(at, good)).copied().unwrap_or(0).min(units);
            for (units, claimed) in [(units - claimed, false), (claimed, true)] {
                if units > 0 {
                    bushels.push(Bushels {
                        from,
                        good,
                        units,
                        rate,
                        claimed,
                    });
                }
            }
        };
        let rate =
            |index: usize, good| food_plan::rate_in(rules, &place.buildings[index], good).ok();
        for (good, item) in rules.goods.iter().enumerate() {
            if !item.is_unmilled() {
                continue;
            }
            let held = *place.pops.get(pop)?.stock.get(good)?;
            let held = locks.personal_available(pop, good, held)?;
            add(None, good, held, item.spoil_ppm);
            for index in crate::storehouses(&place.buildings) {
                let accounts = place.buildings[index].storehouse_accounts.as_ref()?;
                let held = *accounts.pops.get(pop)?.get(good)?;
                let held = locks.account_available(index, pop, good, held)?;
                add(Some(Store::Account(index)), good, held, rate(index, good)?);
            }
            let common = crate::storehouses(&place.buildings).next();
            for index in crate::needs_draw_order(&place.buildings) {
                let there = in_building(errand, place, index, good)?;
                let mut units = rights.most(pop, index, good, there);
                let mut store = Store::Building(index);
                if place.buildings[index].storehouse_accounts.is_some() {
                    if common != Some(index) {
                        continue;
                    }
                    units = units.min(*allowances.get(pop)?.get(good)?);
                    store = Store::Common(index);
                }
                if units > 0 {
                    add(Some(store), good, units, rate(index, good)?);
                }
            }
        }
        Some(bushels)
    }

    /// The home eats its last resort. `burn` is what it burns today, and `eaten` what it has eaten of everything. Nothing is changed for a
    /// home that has had half of its burn.
    pub(crate) fn eat(
        &mut self,
        errand: &Errand<'_>,
        place: &mut PlaceState,
        allowances: &mut [Vec<u64>],
        (burn, eaten): (u64, u64),
        ledger: &mut DailyConsumptionLedger,
    ) -> Option<Raw> {
        let mut raw = Raw::default();
        let Errand { rules, pop, .. } = *errand;
        let allowance = allowance(burn, eaten);
        if allowance == 0 {
            return Some(raw);
        }
        let pantry = &mut place.pops.get_mut(pop)?.consumption.pantry_kcal;
        if pantry.is_empty() {
            *pantry = vec![0; rules.goods.len()];
        }
        let bushels = self.bushels(errand, place, allowances)?;
        let pantry = place.pops[pop].consumption.pantry_kcal.clone();
        let servings = servings(
            rules,
            allowance,
            |good| pantry.get(good).copied().unwrap_or(0),
            bushels,
        )?;
        for Serving { good, open, kcal } in servings {
            if let Some((store, units)) = open {
                if let Some(store) = store {
                    let stock = &mut place.pops[pop].stock[good];
                    *stock = stock.checked_add(units)?;
                    let (prices, locks) = (errand.prices, errand.locks);
                    take(rules, place, pop, store, good, units, prices, locks)?;
                    if let Store::Building(index) | Store::Common(index) = store {
                        self.0.as_mut()?.took(pop, index, good, units);
                    }
                    if let Store::Common(_) = store {
                        let left = allowances.get_mut(pop)?.get_mut(good)?;
                        *left = left.checked_sub(units)?;
                    }
                }
                open_units(rules, place, pop, good, units, ledger)?;
                *raw.opened.entry(good).or_default() += units;
            }
            eat_opened(place, pop, good, kcal)?;
            *raw.kcal.entry(good).or_default() += kcal;
        }
        Some(raw)
    }
}

/// The units of a good in a building that neither an estate nor the workers' part holds. A storehouse's are those of its common store.
fn in_building(
    errand: &Errand<'_>,
    place: &PlaceState,
    building: usize,
    good: usize,
) -> Option<u64> {
    let state = place.buildings.get(building)?;
    let accounts = state.storehouse_accounts.as_ref();
    let held = accounts.map_or(&state.stock, |accounts| &accounts.communal);
    let key = u32::try_from(good).ok()?;
    let free = errand
        .locks
        .building_available(building, Resource::Good(key), *held.get(good)?)?;
    // The holds have the workers' part as far as it counts today. The rest of it is theirs too.
    let part = state.workers_part.foods.get(&key);
    let part = part.map_or(0, |food| food.units);
    Some(free.saturating_sub(part.saturating_sub(errand.locks.part(building, key))))
}

/// The whole units of a home's grain that are promised to a mill, by where they lie.
fn claims(place: &PlaceState, pop: usize) -> Option<BTreeMap<(GrainPlace, usize), u64>> {
    let mut claims = BTreeMap::<_, ExactRatio>::new();
    for delivery in place.food_day.deliveries(place.now) {
        for used in &delivery.grain {
            if used.source.pop == pop {
                let sum = claims
                    .entry((used.source.at, used.source.good))
                    .or_insert(ExactRatio::ZERO);
                *sum = &*sum + &used.units;
            }
        }
    }
    let whole = |units: ExactRatio| u64::try_from(units.ceil().to_integer()).ok();
    claims
        .into_iter()
        .map(|(at, units)| Some((at, whole(units)?)))
        .collect()
}

/// Opens units of the home's stock into its pantry, with their age.
pub(super) fn open_units(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
    ledger: &mut DailyConsumptionLedger,
) -> Option<()> {
    if units == 0 {
        return Some(());
    }
    let home = &mut place.pops[pop];
    let of_unit = rules.goods[good].food_value();
    let consumption = &mut home.consumption;
    consumption.stock_spoilage.transfer(
        &mut consumption.pantry_spoilage,
        u32::try_from(good).ok()?,
        home.stock[good],
        units,
        consumption.pantry_kcal[good],
        of_unit,
    )?;
    home.stock[good] = home.stock[good].checked_sub(units)?;
    let pantry = &mut consumption.pantry_kcal[good];
    *pantry = pantry.checked_add(units.checked_mul(of_unit)?)?;
    count_opened(rules, home, ledger, good, units)
}

/// The home eats of what is open, and its age goes with it.
pub(super) fn eat_opened(place: &mut PlaceState, pop: usize, good: usize, kcal: u64) -> Option<()> {
    let key = u32::try_from(good).ok()?;
    let consumption = &mut place.pops.get_mut(pop)?.consumption;
    let pantry = consumption.pantry_kcal.get_mut(good)?;
    let age = consumption.pantry_spoilage.get(key);
    let gone = spoilage::moved_remainder(*pantry, age, kcal)?;
    *pantry = pantry.checked_sub(kcal)?;
    consumption.pantry_spoilage.set(key, age.checked_sub(gone)?);
    Some(())
}

/// Kills animals of a home that still has less than half of its burn, by the rules of every emergency slaughter, and only for what it lacks of
/// that. Returns whether it lacked any.
pub(super) fn slaughter(
    errand: &Errand<'_>,
    place: &mut PlaceState,
    (burn, eaten): (u64, u64),
    turn: &mut crate::OwnerTurn<'_>,
    ledger: &mut DailyConsumptionLedger,
) -> Option<bool> {
    let lacks = emergency_half(errand.rules, burn).saturating_sub(eaten);
    if lacks == 0 {
        return Some(false);
    }
    let Errand {
        rules, pop, locks, ..
    } = *errand;
    crate::butcher_emergency_with_locks(rules, place, pop, lacks.into(), ledger, locks, turn)
        .ok()?;
    Some(true)
}

/// The home eats of its ready food up to `kcal`, by its diet. Returns what it ate and opened.
pub(super) fn eat_ready(
    errand: &Errand<'_>,
    place: &mut PlaceState,
    kcal: u64,
    diet: Option<&super::MealDiet>,
    ledger: &mut DailyConsumptionLedger,
) -> Option<Raw> {
    let Errand {
        rules, pop, locks, ..
    } = *errand;
    let before = place.pops.get(pop)?.stock.clone();
    let eaten = eat_kcal_with_locks(rules, &mut place.pops[pop], pop, locks, kcal, diet)?;
    let mut meal = Raw::default();
    for (good, (before, eaten)) in before.into_iter().zip(eaten).enumerate() {
        let units = before.checked_sub(place.pops[pop].stock[good])?;
        if units > 0 {
            count_opened(rules, &mut place.pops[pop], ledger, good, units)?;
            meal.opened.insert(good, units);
        }
        if eaten > 0 {
            meal.kcal.insert(good, u64::try_from(eaten).ok()?);
        }
    }
    Some(meal)
}
