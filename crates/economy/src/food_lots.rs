//! The owners' lots of food in the buildings, what each home counts on of them, and what is left to offer (CK-810).
//!
//! A building's free food is divided once into whole units. A home counts its own lots and no others towards its food, and the
//! building keeps just what the home counted, so no grain is promised twice.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

use crate::{
    BuildingState, DataError, PlaceState, Rules, TasteSnapshot, contracts::PlaceEstateLocks,
    diet_classes, food_plan::GrainPlace, food_targets, missing_data,
    ownership_shares::single_owner_index,
};

/// Units by building, household and good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoodLots {
    pops: usize,
    goods: usize,
    units: Vec<u64>,
}

impl FoodLots {
    pub(crate) fn empty(place: &PlaceState, goods: usize) -> Self {
        let pops = place.pops.len();
        Self {
            pops,
            goods,
            units: vec![0; place.buildings.len() * pops * goods],
        }
    }

    /// Divides what each building has free of each food among its owners at market, whole units by the largest remainder.
    ///
    /// `supply` is the place less what estates hold. What the work of a building keeps is not free, a storehouse has only its common
    /// stock to divide, and a building nobody owns divides nothing.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn divide(rules: &Rules, supply: &PlaceState, prices: &[u64]) -> Result<Self, DataError> {
        let buildings = supply.buildings.iter().map(Cow::Borrowed);
        Self::divide_buildings(rules, supply, &buildings.collect::<Vec<_>>(), prices)
    }

    /// The same for the `buildings` of a place less what estates hold in them, with its homes as they stand.
    fn divide_buildings(
        rules: &Rules,
        place: &PlaceState,
        buildings: &[Cow<'_, BuildingState>],
        prices: &[u64],
    ) -> Result<Self, DataError> {
        let mut lots = Self::empty(place, rules.goods.len());
        let foods = rules.market_foods();
        let protected = crate::unlocked_supply_protection(rules, place, buildings, prices)?;
        let owners = crate::ownership_shares::owner_shares_readonly_all(place)?;
        for (index, building) in buildings.iter().enumerate() {
            let held = building
                .storehouse_accounts
                .as_ref()
                .map_or(&building.stock, |accounts| &accounts.communal);
            if held.len() != rules.goods.len() {
                return Err(missing_data(
                    "market.food".into(),
                    "building stock dimension mismatch",
                ));
            }
            let (shares, abandoned) = &owners[index];
            if *abandoned {
                continue;
            }
            let sole_owner = single_owner_index(shares);
            for &good in foods.iter() {
                let free = held[good].saturating_sub(protected[index][good]);
                if free == 0 {
                    continue;
                }
                if let Some(pop) = sole_owner {
                    let at = lots.at(index, pop, good);
                    lots.units[at] = free;
                    continue;
                }
                let key = u32::try_from(good)
                    .map_err(|_| missing_data("market.food".into(), "good index overflow"))?;
                let fed = building.recipe_state.fed_units.get(&key);
                let parts = crate::stored_feed::left_of(fed, free.into(), shares)
                    .map_err(|problem| missing_data("market.food".into(), problem))?;
                for (pop, part) in parts.into_iter().enumerate() {
                    let at = lots.at(index, pop, good);
                    // A part is no more than the free units, which are a u64.
                    lots.units[at] = u64::try_from(part)
                        .map_err(|_| missing_data("market.food".into(), "food lot overflow"))?;
                }
            }
        }
        Ok(lots)
    }

    fn at(&self, building: usize, pop: usize, good: usize) -> usize {
        (building * self.pops + pop) * self.goods + good
    }

    /// A household's units of a food in a building.
    #[must_use]
    #[inline]
    pub fn of(&self, building: usize, pop: usize, good: usize) -> u64 {
        self.units[self.at(building, pop, good)]
    }

    /// All the units of a food in a building that are divided.
    pub(crate) fn free(&self, building: usize, good: usize) -> Option<u64> {
        let mut lots = (0..self.pops).map(|pop| self.of(building, pop, good));
        lots.try_fold(0_u64, u64::checked_add)
    }

    /// Takes units that leave a building off their owner's lot.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn take(
        &mut self,
        building: usize,
        pop: usize,
        good: usize,
        units: u64,
    ) -> Result<(), DataError> {
        let at = self.at(building, pop, good);
        self.units[at] = self.units[at]
            .checked_sub(units)
            .ok_or_else(|| missing_data("market.food".into(), "food lot underflow"))?;
        Ok(())
    }

    fn buildings(&self) -> usize {
        self.units
            .len()
            .checked_div(self.pops * self.goods)
            .unwrap_or(0)
    }

    /// Whether a household has the same lots in `other`.
    fn same_for(&self, other: &Self, pop: usize) -> bool {
        self.units.len() == other.units.len()
            && (0..self.buildings()).all(|building| {
                let row = self.at(building, pop, 0)..self.at(building, pop + 1, 0);
                self.units[row.clone()] == other.units[row]
            })
    }

    /// The kcal of a household's lots, by good.
    pub(crate) fn kcal(&self, rules: &Rules, pop: usize) -> Option<Vec<u128>> {
        let mut kcal = vec![0_u128; self.goods];
        for building in 0..self.buildings() {
            for (good, sum) in kcal.iter_mut().enumerate() {
                let units = self.of(building, pop, good);
                if units > 0 {
                    let more = u128::from(units).checked_mul(u128::from(rules.goods[good].kcal))?;
                    *sum = sum.checked_add(more)?;
                }
            }
        }
        Some(kcal)
    }

    /// What a home can spare of its lots: each less its part of the units that hold what the home counts on.
    ///
    /// The kcal are rounded up to units once for each good and dealt over the home's lots by their sizes, the largest remainder in the
    /// order of the buildings.
    pub(crate) fn spare(
        &self,
        rules: &Rules,
        pop: usize,
        home: &HomeFood,
    ) -> Result<Vec<Vec<u64>>, DataError> {
        let mut spare: Vec<Vec<u64>> = (0..self.buildings())
            .map(|building| {
                (0..self.goods)
                    .map(|good| self.of(building, pop, good))
                    .collect()
            })
            .collect();
        for (good, &counted) in home.barn.iter().enumerate() {
            if counted == 0 {
                continue;
            }
            let units = u64::try_from(counted.div_ceil(u128::from(rules.goods[good].kcal)))
                .map_err(|_| missing_data("market.food".into(), "food hold overflow"))?;
            let mut single: Option<usize> = None;
            let mut multiple = false;
            for (b, row) in spare.iter().enumerate() {
                if row[good] > 0 {
                    if single.is_some() {
                        multiple = true;
                        break;
                    }
                    single = Some(b);
                }
            }
            if !multiple && let Some(b) = single {
                spare[b][good] = spare[b][good]
                    .checked_sub(units)
                    .ok_or_else(|| missing_data("market.food".into(), "food hold above its lot"))?;
                continue;
            }
            let sizes: Vec<u64> = spare.iter().map(|row| row[good]).collect();
            let holds = crate::largest_remainder(units, &sizes)
                .map_err(|problem| missing_data("market.food".into(), problem))?;
            for (row, hold) in spare.iter_mut().zip(holds) {
                row[good] = row[good]
                    .checked_sub(hold)
                    .ok_or_else(|| missing_data("market.food".into(), "food hold above its lot"))?;
            }
        }
        for (building, good, units) in home.grain.in_buildings() {
            let left = spare.get_mut(building).and_then(|row| row.get_mut(good));
            let left = left.and_then(|left| {
                *left = left.checked_sub(units)?;
                Some(())
            });
            left.ok_or_else(|| missing_data("market.food".into(), "grain hold above its lot"))?;
        }
        Ok(spare)
    }
}

/// Whether a good is divided and held as food, grain that must be milled first included.
#[must_use]
pub fn is_market_food(rules: &Rules, live: &[Option<usize>], good: usize) -> bool {
    let item = &rules.goods[good];
    item.food_value() > 0 && live[good].is_none() && rules.fuel_supply(good) == 0
}

/// What a home's food target makes of all it has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeFood {
    /// Units by good to have in its own store and accounts: what it keeps there and what it still wants.
    pub targets: Vec<u128>,
    /// Kcal by good that it counts on from its lots in the buildings.
    pub barn: Vec<u128>,
    /// The units among its targets that it buys first, for what its body is short of, in their order.
    pub mends: Vec<crate::food_energy::mends::Mend>,
    /// First-pass inputs and rule 4d ranking kept for second sharing when `mends` is non-empty (CK-834).
    pub mend_plan: Option<Box<food_targets::HomeMendPlan>>,
    /// The other units that it wants by its diet's uses, the use that is served first at the front (CK-874).
    pub orders: Vec<diet_classes::FoodOrder>,
    /// What its classes had to order by, kept for live exchange where it orders for any.
    pub known: Option<Box<diet_classes::KnownRoom>>,
    /// The unmilled grain that it keeps for its last resort and for the mill, by where it lies (CK-894). What it keeps in its own store and
    /// accounts is among its targets too.
    pub grain: crate::food_plan::Kept,
}

/// The homes that were reckoned again after food had moved, and what has changed for them.
#[derive(Debug, Default)]
pub struct KeptAgain {
    /// The homes that were reckoned again.
    pub homes: Vec<usize>,
    /// By home and grain, the units that it kept in its own store and accounts and those that it keeps now.
    pub changes: Vec<(usize, usize, u64, u64)>,
}

/// Every home's food at one moment, with what each can spare in the buildings.
#[derive(Clone, Debug)]
pub struct PlaceFood {
    homes: Vec<HomeFood>,
    spare: FoodLots,
    /// The lots that the homes were read against.
    lots: FoodLots,
    /// What is left of them, from the first movement on. The market books its sales here only where grain must be milled.
    left: Option<FoodLots>,
}

impl PlaceFood {
    /// Reads the place as it stands in `supply`, less what estates hold, with the lots divided now.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn now(
        rules: &Rules,
        supply: &PlaceState,
        prices: &[u64],
        taste: Option<&TasteSnapshot<'_>>,
    ) -> Result<Self, DataError> {
        Self::of(
            rules,
            supply,
            taste,
            &FoodLots::divide(rules, supply, prices)?,
        )
    }

    /// Reads the place at live exchange, retaining first-pass mend plans for second sharing (`CK-834`).
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn now_for_exchange(
        rules: &Rules,
        supply: &PlaceState,
        prices: &[u64],
        taste: Option<&TasteSnapshot<'_>>,
    ) -> Result<Self, DataError> {
        Self::of_for_exchange(
            rules,
            supply,
            taste,
            &FoodLots::divide(rules, supply, prices)?,
        )
    }

    /// Reads the homes against `lots`, and what is left of each lot.
    pub(crate) fn of(
        rules: &Rules,
        supply: &PlaceState,
        taste: Option<&TasteSnapshot<'_>>,
        lots: &FoodLots,
    ) -> Result<Self, DataError> {
        Self::gather(rules, supply, lots, |pop| {
            food_targets::home_food(rules, supply, pop, taste, lots)
        })
    }

    /// Reads the homes against `lots`, retaining first-pass mend plans for live exchange (`CK-834`).
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn of_for_exchange(
        rules: &Rules,
        supply: &PlaceState,
        taste: Option<&TasteSnapshot<'_>>,
        lots: &FoodLots,
    ) -> Result<Self, DataError> {
        Self::gather(rules, supply, lots, |pop| {
            food_targets::home_food_for_exchange(rules, supply, pop, taste, lots)
        })
    }

    /// Reads the homes again after goods have moved at the place in the same noon, retaining first-pass
    /// mend plans for live exchange (`CK-834`). A home that has the food it had `then`, in the same lots,
    /// keeps its earlier reading with its plan.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn again_for_exchange(
        &self,
        rules: &Rules,
        supply: &PlaceState,
        taste: Option<&TasteSnapshot<'_>>,
        lots: &FoodLots,
        then: &FoodThen,
    ) -> Result<Self, DataError> {
        let now = FoodThen::of(rules, supply)?;
        Self::gather(rules, supply, lots, |pop| {
            let read = || food_targets::home_food_for_exchange(rules, supply, pop, taste, lots);
            // What a home keeps of a stock with other owners goes by their food too (CK-895).
            let others = rules.milling_active();
            if others || now.held[pop] != then.held[pop] || !lots.same_for(&self.lots, pop) {
                return read();
            }
            let home = self.home(pop)?;
            debug_assert_eq!(Some(home), read().ok().as_ref());
            Ok(home.clone())
        })
    }

    fn gather(
        rules: &Rules,
        supply: &PlaceState,
        lots: &FoodLots,
        read: impl Fn(usize) -> Result<HomeFood, DataError>,
    ) -> Result<Self, DataError> {
        let mut spare = FoodLots::empty(supply, rules.goods.len());
        let mut homes = Vec::with_capacity(supply.pops.len());
        for pop in 0..supply.pops.len() {
            let home = read(pop)?;
            for (building, row) in lots.spare(rules, pop, &home)?.into_iter().enumerate() {
                for (good, units) in row.into_iter().enumerate() {
                    let at = spare.at(building, pop, good);
                    spare.units[at] = units;
                }
            }
            homes.push(home);
        }
        Ok(Self {
            homes,
            spare,
            lots: lots.clone(),
            left: None,
        })
    }

    /// Whether one home eats to mend a shortage. For tests.
    ///
    /// # Errors
    /// Returns an error for a pop that the place has not.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn mends(&self, pop: usize) -> Result<bool, DataError> {
        self.home(pop).map(|home| !home.mends.is_empty())
    }

    /// The food of a home.
    ///
    /// # Errors
    /// Returns an error for an unknown home.
    #[inline]
    pub fn home(&self, pop: usize) -> Result<&HomeFood, DataError> {
        self.homes
            .get(pop)
            .ok_or_else(|| missing_data("market.pop".into(), "unknown pop"))
    }

    /// The lots as they were divided.
    #[must_use]
    #[inline]
    pub fn lots(&self) -> &FoodLots {
        &self.lots
    }

    /// The lots less all that has been taken out of the buildings since.
    #[must_use]
    #[inline]
    pub fn left(&self) -> &FoodLots {
        self.left.as_ref().unwrap_or(&self.lots)
    }

    /// See `BuildingParts::food_moved`, the only caller.
    ///
    /// # Errors
    /// Returns an error for goods that were not there, or a place that does not fit the rules.
    pub fn moved(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        locks: &PlaceEstateLocks,
        homes: &[usize],
        out: &[(usize, usize, usize, u64)],
    ) -> Result<KeptAgain, DataError> {
        for &(building, pop, good, units) in out.iter().filter(|row| row.3 > 0) {
            let left = self.left.get_or_insert_with(|| self.lots.clone());
            left.take(building, pop, good, units)?;
        }
        if !rules.milling_active() {
            return Ok(KeptAgain::default());
        }
        let view = if locks.is_empty() {
            None
        } else {
            let view = locks.supply_view(place, rules);
            Some(view.ok_or_else(|| missing_data("swap.estate".into(), "invalid estate locks"))?)
        };
        let view = view.as_ref().unwrap_or(place);
        let goods = 0..rules.goods.len();
        let grains: Vec<_> = goods
            .filter(|&good| rules.goods[good].is_unmilled())
            .collect();
        // Another owner keeps for what the home needs of their stock. Whoever had none of it at the division has nothing to keep there.
        let mut all: BTreeSet<_> = homes.iter().copied().collect();
        for building in 0..self.lots.buildings() {
            let owns = |pop: usize| {
                grains
                    .iter()
                    .any(|&good| self.lots.of(building, pop, good) > 0)
            };
            if homes.iter().any(|&pop| owns(pop)) {
                all.extend((0..self.homes.len()).filter(|&pop| owns(pop)));
            }
        }
        let mut kept = KeptAgain::default();
        for pop in all {
            let now = crate::food_plan::kept_with(rules, view, pop, self.left())?;
            let home = &mut self.homes[pop];
            let before = std::mem::replace(&mut home.grain, now);
            for &good in &grains {
                let (was, is) = (before.of(good, true), home.grain.of(good, true));
                if was != is {
                    home.targets[good] = home.targets[good]
                        .checked_sub(was.into())
                        .and_then(|rest| rest.checked_add(is.into()))
                        .ok_or_else(|| missing_data("market.food".into(), "grain target"))?;
                    kept.changes.push((pop, good, was, is));
                }
                for building in 0..self.lots.buildings() {
                    let lot = self
                        .left
                        .as_ref()
                        .unwrap_or(&self.lots)
                        .of(building, pop, good);
                    let keep = home.grain.at(GrainPlace::Share(building), good);
                    let at = self.spare.at(building, pop, good);
                    self.spare.units[at] = lot.checked_sub(keep).ok_or_else(|| {
                        missing_data("market.food".into(), "grain hold above its lot")
                    })?;
                }
            }
            kept.homes.push(pop);
        }
        Ok(kept)
    }

    /// What a home can part with if its food were `home`, by building and good.
    ///
    /// # Errors
    /// Returns an error for a home that does not fit the lots.
    pub fn spare_with(
        &self,
        rules: &Rules,
        pop: usize,
        home: &HomeFood,
    ) -> Result<Vec<Vec<u64>>, DataError> {
        self.lots.spare(rules, pop, home)
    }

    /// How many homes the place has.
    #[must_use]
    pub fn homes(&self) -> usize {
        self.homes.len()
    }

    /// What a household can part with of a food in a building.
    #[must_use]
    #[inline]
    pub fn spare(&self, building: usize, pop: usize, good: usize) -> u64 {
        self.spare.of(building, pop, good)
    }

    /// What a household can part with, by building and good, after deducting already-drawn personal/account whole units
    /// (`deductions`) without cloning `PlaceState`: the same lots, read again as [`FoodStore::spare_of`] reads them for a load.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn spare_after_deductions(
        &self,
        rules: &Rules,
        supply: &PlaceState,
        pop: usize,
        taste: Option<&TasteSnapshot<'_>>,
        deductions: &[crate::home_goods::HomeParts],
    ) -> Result<Vec<Vec<u64>>, DataError> {
        let home = food_targets::home_food_with_deductions(
            rules,
            supply,
            pop,
            taste,
            &self.lots,
            Some(deductions),
        )?;
        self.lots.spare(rules, pop, &home)
    }

    /// The lots that the homes were read against, as the store of a load.
    pub fn store<'a>(&self, taste: Option<&TasteSnapshot<'a>>) -> FoodStore<'a> {
        static NONE: Cultures = BTreeMap::new();
        FoodStore {
            lots: self.lots.clone(),
            cultures: taste.map_or(&NONE, |taste| taste.cultures),
            present: taste.map_or_else(Vec::new, |taste| taste.present.to_vec()),
            latitude_e4: taste.and_then(|taste| taste.latitude_e4),
        }
    }

    /// What all the owners together can part with of a food in a building.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn offered(&self, building: usize, good: usize) -> u128 {
        (0..self.homes.len())
            .map(|pop| u128::from(self.spare(building, pop, good)))
            .sum()
    }
}

/// The food that the homes of a place had when it was read.
pub struct FoodThen {
    /// Units by household and good in its own store and accounts.
    held: Vec<Vec<u128>>,
}

impl FoodThen {
    /// What the homes of a place hold of each food now.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn of(rules: &Rules, supply: &PlaceState) -> Result<Self, DataError> {
        let goods = rules.goods.iter().enumerate();
        let foods: Vec<usize> = goods
            .filter(|row| row.1.food_value() > 0)
            .map(|row| row.0)
            .collect();
        let held = (0..supply.pops.len())
            .map(|pop| {
                foods
                    .iter()
                    .map(|&good| crate::pop_market_holding(supply, pop, good))
                    .collect()
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { held })
    }
}

/// The cultures' tastes by name, empty in a game without cultures.
type Cultures = BTreeMap<String, Vec<crate::culture_goods::CultureGood>>;

/// The lots that loads are taken from at a place, and what its homes' food is reckoned with.
pub struct FoodStore<'a> {
    /// The lots that are left.
    pub lots: FoodLots,
    cultures: &'a Cultures,
    present: Vec<bool>,
    latitude_e4: Option<i32>,
}

impl<'a> FoodStore<'a> {
    /// The lots of a place as it stands, less what estates hold.
    ///
    /// # Errors
    /// Returns an error if a home's food cannot be reckoned.
    pub fn now(
        rules: &Rules,
        place: &PlaceState,
        locks: &PlaceEstateLocks,
        prices: &[u64],
        cultures: &'a Cultures,
        latitude_e4: Option<i32>,
    ) -> Result<Self, DataError> {
        let buildings = crate::unlocked_buildings(rules, place, locks)
            .ok_or_else(|| missing_data("market.food".into(), "invalid estate locks"))?;
        let lots = FoodLots::divide_buildings(rules, place, &buildings, prices)?;
        let present = if cultures.is_empty() {
            Vec::new()
        } else {
            place
                .market
                .day_presence(rules.goods.len())
                .ok_or_else(|| missing_data("market.presence".into(), "invalid saved snapshot"))?
        };
        Ok(Self {
            lots,
            cultures,
            present,
            latitude_e4,
        })
    }

    /// What one household can part with now, by building and good, with its own stores and accounts as `supply` has them.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn spare_of(
        &self,
        rules: &Rules,
        supply: &PlaceState,
        pop: usize,
    ) -> Result<Vec<Vec<u64>>, DataError> {
        let taste = (!self.cultures.is_empty()).then(|| TasteSnapshot {
            cultures: self.cultures,
            present: &self.present,
            latitude_e4: self.latitude_e4,
        });
        let home = food_targets::home_food(rules, supply, pop, taste.as_ref(), &self.lots)?;
        self.lots.spare(rules, pop, &home)
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl FoodStore<'static> {
    /// The same in a game without cultures.
    ///
    /// # Errors
    /// Returns an error for a stock that does not fit the rules.
    pub fn plain(
        rules: &Rules,
        place: &PlaceState,
        locks: &PlaceEstateLocks,
        prices: &[u64],
    ) -> Result<Self, DataError> {
        static NONE: Cultures = BTreeMap::new();
        Self::now(rules, place, locks, prices, &NONE, None)
    }
}

#[cfg(test)]
pub(crate) mod tests;
