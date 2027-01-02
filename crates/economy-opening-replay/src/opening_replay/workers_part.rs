//! The workers' part of the food a building makes: theirs from the day it is made, by home (CK-796).
//!
//! A worker's home at a building is a home with people working there that has no share in it. Each food the building makes has a count for
//! every such home, its portion, and the part is their sum. The food lies in the building's store until the home eats it, the store has no
//! room for it, or payday comes.

use std::collections::BTreeMap;

use super::{add, error, food_pay::FoodPay};
use crate::{
    BuildingState, BuildingType, DataError, Date, PlaceState, Rules, building_job_pools,
    largest_remainder, owner_shares_readonly, staffed_job_days,
};
use ck_sim::exact_ratio::ExactRatio as Q;

/// What is under one unit is counted in billionths.
const UNIT: u64 = 1_000_000_000;

fn overflow() -> DataError {
    error("historical workers' part overflow")
}

/// One food of a building, by home.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Portions {
    /// Whole units in the store.
    held: Vec<u64>,
    /// Whole units of today's make, which waits for the day's commit.
    coming: Vec<u64>,
    /// Billionths owed beside the whole units. A home may be ahead by less than one unit: together the homes are owed less than one.
    carry: Vec<i128>,
}

impl Portions {
    fn new(homes: usize) -> Self {
        Self {
            held: vec![0; homes],
            coming: vec![0; homes],
            carry: vec![0; homes],
        }
    }

    /// Turn what is owed into whole units as far as the homes' carries together reach. The home that is owed most is served first.
    fn settle(&mut self) -> Result<(), DataError> {
        let unit = i128::from(UNIT);
        let homes = i128::try_from(self.carry.len()).map_err(|_| overflow())?;
        let mut left = self.carry.iter().sum::<i128>().div_euclid(unit);
        // All but the last few units of a home are its own whatever the others are owed.
        for (carry, coming) in self.carry.iter_mut().zip(&mut self.coming) {
            let sure = (carry.div_euclid(unit) - homes).max(0);
            *carry -= sure * unit;
            left -= sure;
            add(coming, u64::try_from(sure).map_err(|_| overflow())?)?;
        }
        while left > 0 {
            let most = (0..self.carry.len())
                .rev()
                .max_by_key(|&pop| self.carry[pop]);
            let most = most.ok_or_else(overflow)?;
            self.carry[most] -= unit;
            left -= 1;
            add(&mut self.coming[most], 1)?;
        }
        Ok(())
    }
}

/// The workers' homes of one building.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Crew {
    /// The homes' weights, as payday shares by them. Not all are zero.
    weights: Vec<u64>,
    labour_pm: u16,
    /// The shares of the building's owners, who pay.
    owners: Vec<u64>,
    /// The foods that the building has made since the year began.
    foods: BTreeMap<usize, Portions>,
}

/// Whose the food of a recipe's main input was, in the recipe's own measure of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Worked {
    /// All of the main input.
    pub(super) whole: Q,
    /// What came from each home's portion.
    pub(super) homes: Vec<Q>,
    /// What never had a part: the rest of a unit opened before, and goods the building does not make.
    pub(super) nobodys: Q,
}

impl Worked {
    /// Add `units` of the main input, one of them being worth `measure`.
    pub(super) fn add(&mut self, input: &Self, measure: &Q) {
        self.whole += &input.whole * measure;
        self.nobodys += &input.nobodys * measure;
        self.homes
            .resize(self.homes.len().max(input.homes.len()), Q::ZERO);
        for (home, units) in self.homes.iter_mut().zip(&input.homes) {
            *home += units * measure;
        }
    }
}

/// The parts of all buildings of a place, and the food its workers were paid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkersPart {
    /// The calories of a unit of each good. A good without any is no food and has no part.
    kcal: Vec<u64>,
    /// None for a building without a worker's home.
    crews: Vec<Option<Crew>>,
    pub(super) pay: FoodPay,
}

impl WorkersPart {
    /// The parts before the first day of the year.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn new(rules: &Rules, place: &PlaceState) -> Result<Self, DataError> {
        let crews = place.buildings.iter().enumerate().map(|(index, building)| {
            let (owners, _) = owner_shares_readonly(place, index)?;
            if building.abandoned {
                return Ok(None);
            }
            let definition = rules.buildings.iter().find(|def| def.id == building.kind);
            let definition = definition.ok_or_else(|| error("unknown building for payday"))?;
            let weights = worker_weights(definition, building, &owners)?;
            let works = definition.labour_share_pm > 0 && weights.iter().any(|&weight| weight > 0);
            Ok(works.then(|| Crew {
                weights,
                labour_pm: definition.labour_share_pm,
                owners,
                foods: BTreeMap::new(),
            }))
        });
        Ok(Self {
            kcal: rules.goods.iter().map(|good| good.kcal).collect(),
            crews: crews.collect::<Result<_, DataError>>()?,
            pay: FoodPay::new(place.pops.len()),
        })
    }

    fn portions(&self, building: usize, good: usize) -> Option<&Portions> {
        self.crews.get(building)?.as_ref()?.foods.get(&good)
    }

    fn portions_mut(&mut self, building: usize, good: usize) -> Option<&mut Portions> {
        self.crews.get_mut(building)?.as_mut()?.foods.get_mut(&good)
    }

    /// Whether the building pays its workers a part of this good from the day it is made.
    pub(super) fn covers(&self, building: usize, good: usize) -> bool {
        self.kcal[good] > 0 && self.crews.get(building).is_some_and(Option::is_some)
    }

    /// Whether the home works at the building without a share in it.
    pub(super) fn works(&self, building: usize, pop: usize) -> bool {
        let crew = self.crews.get(building).and_then(Option::as_ref);
        crew.is_some_and(|crew| crew.weights.get(pop).is_some_and(|&weight| weight > 0))
    }

    /// The units of the part that lie in the building's store.
    pub(super) fn held(&self, building: usize, good: usize) -> u64 {
        self.portions(building, good)
            .map_or(0, |portions| portions.held.iter().sum())
    }

    /// The units of the part in today's make, which is not yet in the store.
    pub(super) fn coming(&self, building: usize, good: usize) -> u64 {
        self.portions(building, good)
            .map_or(0, |portions| portions.coming.iter().sum())
    }

    /// What lies in the store of a home's portion.
    pub(super) fn portion(&self, building: usize, good: usize, pop: usize) -> u64 {
        self.portions(building, good)
            .map_or(0, |portions| portions.held[pop])
    }

    /// The foods of a building that have a part in its store.
    pub(super) fn foods(&self, building: usize) -> Vec<usize> {
        let crew = self.crews.get(building).and_then(Option::as_ref);
        crew.map_or_else(Vec::new, |crew| {
            let foods = crew.foods.iter();
            foods
                .filter(|(_, portions)| portions.held.iter().any(|&units| units > 0))
                .map(|(&good, _)| good)
                .collect()
        })
    }

    /// The building made `units` of a good out of no food of its own: the building's thousandths of them are its workers', by the weights
    /// payday uses.
    pub(super) fn grow(
        &mut self,
        building: usize,
        good: usize,
        units: u64,
    ) -> Result<(), DataError> {
        self.grow_worked(building, good, &Q::from(units), &Worked::default())
    }

    /// A recipe made this much of a good. The homes whose food went into it have as much of it as they gave of the main input; what is made
    /// of food without a part is shared as the raw make is.
    pub(super) fn grow_worked(
        &mut self,
        building: usize,
        good: usize,
        made: &Q,
        worked: &Worked,
    ) -> Result<(), DataError> {
        if !self.covers(building, good) || made.is_zero() {
            return Ok(());
        }
        let Some(crew) = &mut self.crews[building] else {
            return Ok(());
        };
        let labour = Q::from_unsigned(crew.labour_pm.into(), 1000);
        let of_homes = worked.homes.iter().fold(Q::ZERO, |sum, home| sum + home);
        let (homes, nobodys) = if worked.whole.is_zero() {
            (Q::ZERO, labour)
        } else {
            (
                &of_homes / &worked.whole,
                &worked.nobodys / &worked.whole * labour,
            )
        };
        let billionths = |share: Q| {
            u64::try_from((share * made * Q::from(UNIT)).round().to_integer())
                .map_err(|_| overflow())
        };
        let mut growth = largest_remainder(billionths(nobodys)?, &crew.weights).map_err(error)?;
        if !of_homes.is_zero() {
            let shares = worked.homes.iter().map(|home| {
                let share = (home / &of_homes * Q::from(UNIT)).round();
                u64::try_from(share.to_integer()).map_err(|_| overflow())
            });
            let shares = shares.collect::<Result<Vec<_>, _>>()?;
            let theirs = largest_remainder(billionths(homes)?, &shares).map_err(error)?;
            super::add_stock(&mut growth, &theirs)?;
        }
        let count = crew.weights.len();
        let portions = crew
            .foods
            .entry(good)
            .or_insert_with(|| Portions::new(count));
        for (carry, growth) in portions.carry.iter_mut().zip(growth) {
            *carry += i128::from(growth);
        }
        portions.settle()
    }

    /// Take the units of today's part that a store of `held` units, today's make with it, does not hold, off the homes' portions. Returns
    /// what each home's portion lost.
    pub(super) fn beyond(
        &mut self,
        building: usize,
        good: usize,
        held: u64,
    ) -> Result<Vec<u64>, DataError> {
        let Some(portions) = self.portions_mut(building, good) else {
            return Ok(Vec::new());
        };
        let mut all = portions.held.clone();
        super::add_stock(&mut all, &portions.coming)?;
        let over = all.iter().sum::<u64>().saturating_sub(held);
        if over == 0 {
            return Ok(Vec::new());
        }
        let lost = largest_remainder(over, &all).map_err(error)?;
        for ((held, coming), &lost) in portions
            .held
            .iter_mut()
            .zip(&mut portions.coming)
            .zip(&lost)
        {
            let fresh = lost.min(*coming);
            *coming -= fresh;
            *held -= lost - fresh;
        }
        Ok(lost)
    }

    /// The day's make is in the stores, and the part of it with it.
    pub(super) fn arrive(&mut self, place: &PlaceState) -> Result<(), DataError> {
        for (index, crew) in self.crews.iter_mut().enumerate() {
            let Some(crew) = crew else { continue };
            for (&good, portions) in &mut crew.foods {
                for (held, coming) in portions.held.iter_mut().zip(&mut portions.coming) {
                    add(held, std::mem::take(coming))?;
                }
                clip(portions, stock(&place.buildings[index], good))?;
            }
        }
        Ok(())
    }

    /// The store holds `stock` units of the good now. The part is never more, and what is taken from under it is gone from it.
    pub(super) fn clip(
        &mut self,
        building: usize,
        good: usize,
        stock: u64,
    ) -> Result<(), DataError> {
        self.portions_mut(building, good)
            .map_or(Ok(()), |portions| clip(portions, stock))
    }

    /// Of `before` units in the store `lost` have spoiled. The part loses the same proportion, rounded down.
    pub(super) fn spoil(
        &mut self,
        building: usize,
        good: usize,
        before: u64,
        lost: u64,
    ) -> Result<(), DataError> {
        let part = self.held(building, good);
        if part == 0 || lost == 0 {
            return Ok(());
        }
        let share = u128::from(part) * u128::from(lost) / u128::from(before);
        let share = u64::try_from(share).map_err(|_| overflow())?;
        self.clip(building, good, (part - share).min(before - lost))
    }

    /// The building itself takes `units` of a good for its own work, out of `open` units it may take: from the part and from the rest as
    /// they stand to each other. Returns what each home's portion gave, and nothing for a good that the building does not make.
    pub(super) fn work(
        &mut self,
        building: usize,
        good: usize,
        units: u64,
        open: u64,
    ) -> Result<Option<Vec<u64>>, DataError> {
        let part = self.held(building, good).min(open);
        let Some(portions) = self.portions_mut(building, good) else {
            return Ok(None);
        };
        let sides = largest_remainder(units, &[part, open - part]).map_err(error)?;
        let gave = largest_remainder(sides[0], &portions.held).map_err(error)?;
        for (held, gave) in portions.held.iter_mut().zip(&gave) {
            *held -= gave;
        }
        Ok(Some(gave))
    }

    /// The home takes units of its portion out of the store, as pay in food on this day.
    pub(super) fn take(
        &mut self,
        building: usize,
        good: usize,
        pop: usize,
        units: u64,
    ) -> Result<(), DataError> {
        let portions = self.portions_mut(building, good);
        let held = portions.and_then(|portions| portions.held.get_mut(pop));
        let left = held.and_then(|held| {
            *held = held.checked_sub(units)?;
            Some(())
        });
        left.ok_or_else(|| error("a worker's home takes more than its portion"))?;
        self.paid(building, good, pop, units)
    }

    /// Write units that a home had of the part into the food records of the day.
    pub(super) fn paid(
        &mut self,
        building: usize,
        good: usize,
        pop: usize,
        units: u64,
    ) -> Result<(), DataError> {
        if units == 0 {
            return Ok(());
        }
        let crew = self.crews.get(building).and_then(Option::as_ref);
        let crew = crew.ok_or_else(|| error("a building without workers pays in food"))?;
        self.pay.gave(&crew.owners, units, self.kcal[good])?;
        self.pay.earned(pop, units, self.kcal[good])
    }

    /// Payday: hand out what is left of each home's portion of a food. The part begins again at nothing; what is under one unit stays owed.
    pub(super) fn pay_out(&mut self, building: usize, good: usize) -> Result<Vec<u64>, DataError> {
        let Some(portions) = self.portions_mut(building, good) else {
            return Ok(Vec::new());
        };
        let homes = portions.held.len();
        let due = std::mem::replace(&mut portions.held, vec![0; homes]);
        for (pop, &units) in due.iter().enumerate() {
            self.paid(building, good, pop, units)?;
        }
        Ok(due)
    }

    pub(super) fn begin_day(&mut self, day: Date) {
        self.pay.begin_day(day);
    }

    /// Put units of a food into the homes' portions, as if they had been made and stored.
    #[cfg(test)]
    pub(super) fn put(&mut self, building: usize, good: usize, units: &[u64]) {
        let crew = self.crews[building].as_mut().unwrap();
        let homes = crew.weights.len();
        let portions = crew
            .foods
            .entry(good)
            .or_insert_with(|| Portions::new(homes));
        super::add_stock(&mut portions.held, units).unwrap();
    }

    /// Take today's make as stored, whatever the stores hold.
    #[cfg(test)]
    pub(super) fn stored(&mut self) {
        let foods = self
            .crews
            .iter_mut()
            .flatten()
            .flat_map(|crew| crew.foods.values_mut());
        for portions in foods {
            super::add_stock(&mut portions.held, &portions.coming).unwrap();
            portions.coming.fill(0);
        }
    }

    /// What each home is owed of a food under one unit, in billionths.
    #[cfg(test)]
    pub(super) fn owed(&self, building: usize, good: usize) -> Vec<i128> {
        self.portions(building, good).unwrap().carry.clone()
    }
}

fn clip(portions: &mut Portions, stock: u64) -> Result<(), DataError> {
    if portions.held.iter().sum::<u64>() > stock {
        portions.held = largest_remainder(stock, &portions.held).map_err(error)?;
    }
    Ok(())
}

/// The units a building holds as its own: a storehouse's are those of the common store.
pub(super) fn stock(building: &BuildingState, good: usize) -> u64 {
    let accounts = building.storehouse_accounts.as_ref();
    accounts.map_or(building.stock[good], |accounts| accounts.communal[good])
}

/// What each home's work at a building weighs at its payday. A home with a share in the building works for itself.
pub(super) fn worker_weights(
    def: &BuildingType,
    building: &BuildingState,
    owners: &[u64],
) -> Result<Vec<u64>, DataError> {
    let pools = building_job_pools(def, building)?;
    building
        .employment
        .iter()
        .zip(owners)
        .map(|(employment, &owner)| {
            if owner > 0 {
                return Ok(0);
            }
            let staffed = staffed_job_days(&pools, employment, 1, 0)?;
            pools
                .iter()
                .zip(staffed)
                .try_fold(0, |mut total, (pool, workers)| {
                    let weight = workers
                        .checked_mul(u64::from(pool.job.wage_weight_pm))
                        .ok_or_else(|| error("historical worker weight overflow"))?;
                    add(&mut total, weight)?;
                    Ok(total)
                })
        })
        .collect()
}
