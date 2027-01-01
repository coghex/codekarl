//! A month of material (CK-816): on the first of the month, after payday, the weavers and tanners fetch what the homes of their place have
//! left over. It stands in for what the crafts buy in play. A home without a share in the building is owed the price.

use std::collections::{BTreeMap, BTreeSet};

use ck_sim::exact_ratio::ExactRatio;

use super::{
    Holding, Households, Protection, Receipts, Rows, credit::Credit, error, pantry::Pantries,
    production::days_of_work, recipes, surplus::Lot, workers_part::worker_weights,
};
use crate::{
    BuildingState, BuildingType, DataError, Date, LandCounts, PlaceState, Rules, boat_wear,
    building_room, makes_clothing, owner_shares_readonly,
    supply::{
        Choice,
        reserve::{boats_and_repairs_lack, craft_lacks},
    },
};

/// The days that a craft fetches material for.
const DAYS: u64 = 30;

/// Fetch a month of material for every craft of the place.
pub(super) fn fetch(
    rules: &Rules,
    place: &mut PlaceState,
    land: &LandCounts,
    (day, degree_hours): (Date, u64),
    (households, pantries, receipts): (&Households, &Pantries, &Receipts),
    credit: &mut Credit,
) -> Result<(), DataError> {
    Fetching {
        rules,
        place,
        land,
        households,
        pantries,
        receipts,
        credit,
    }
    .run(day, degree_hours)
}

/// The round of the crafts of one place.
struct Fetching<'a> {
    rules: &'a Rules,
    place: &'a mut PlaceState,
    land: &'a LandCounts,
    households: &'a Households,
    pantries: &'a Pantries,
    receipts: &'a Receipts,
    credit: &'a mut Credit,
}

/// A method that makes clothing, with the days that its present hands work in the month.
struct Craft<'a> {
    building: usize,
    method: usize,
    def: &'a BuildingType,
    days: ExactRatio,
}

/// What of the homes' goods the crafts may still fetch.
struct Homes {
    /// The free units in each home's own store and in its accounts.
    free: Rows,
    /// Of the goods that boats wear out: what the homes hold together past what the boats and the repairs of the place still need.
    open: BTreeMap<usize, u64>,
}

/// The holdings of one home, its own store first.
fn of_home(rows: &mut Rows, home: usize) -> impl Iterator<Item = (Holding, &mut Vec<u64>)> {
    rows.iter_mut().filter_map(move |(&holding, row)| {
        matches!(holding, Holding::Pop(pop) | Holding::PopAccount { pop, .. } if pop == home)
            .then_some((holding, row))
    })
}

impl Fetching<'_> {
    fn run(&mut self, day: Date, degree_hours: u64) -> Result<(), DataError> {
        let rules = self.rules;
        let crafts = crafts(rules, self.place)?;
        if crafts.is_empty() {
            return Ok(());
        }
        let prices = rules
            .goods
            .iter()
            .map(|good| good.base_price.checked_mul(1000))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| error("historical base price overflow"))?;
        let year = day.year.max(1);
        let protection =
            recipes::protection(rules, self.place, day, degree_hours, self.households)?;
        let mut homes = self.homes(&protection, year, &prices)?;
        // What a recipe may open in the stores of the place beside what its own building keeps for it. It counts once for all crafts.
        let mut shared = vec![ExactRatio::ZERO; rules.goods.len()];
        for (index, building) in self.place.buildings.iter().enumerate() {
            let free = protection.free.get(&Holding::Building(index));
            if let Some(free) = free.filter(|_| building.storage.is_none()) {
                for (total, &units) in shared.iter_mut().zip(free) {
                    *total += ExactRatio::from(units);
                }
            }
        }
        for craft in &crafts {
            let own =
                self.pantries
                    .kept_for(&protection, (craft.building, craft.method), shared.len());
            let all: Vec<_> = own.iter().zip(&shared).map(|(a, b)| a + b).collect();
            let mut left = all.clone();
            let building = &self.place.buildings[craft.building];
            let lacks = craft_lacks(
                rules,
                (building, craft.method),
                year,
                &prices,
                &craft.days,
                &mut left,
            )?;
            for (good, shared) in shared.iter_mut().enumerate() {
                let used = &all[good] - &left[good];
                *shared -= (used - &own[good]).max(ExactRatio::ZERO);
            }
            if let Some(lacks) = lacks {
                self.fetch(craft, lacks, &mut homes)?;
            }
        }
        Ok(())
    }

    /// Fetch for the days without material: of the building's owners first, then of its other workers, then of the other homes, and of each
    /// of them in the order in which the craft buys.
    fn fetch(
        &mut self,
        craft: &Craft<'_>,
        lacks: Choice,
        homes: &mut Homes,
    ) -> Result<(), DataError> {
        let mut days = lacks.need;
        let (owners, _) = owner_shares_readonly(self.place, craft.building)?;
        let workers = worker_weights(craft.def, &self.place.buildings[craft.building], &owners)?;
        let rank = |pop: usize| match (owners[pop], workers[pop]) {
            (0, 0) => 2,
            (0, _) => 1,
            _ => 0,
        };
        for group in 0..3 {
            let pops: Vec<_> = (0..owners.len())
                .filter(|&pop| rank(pop) == group)
                .collect();
            for material in &lacks.members {
                if days <= ExactRatio::ZERO {
                    return Ok(());
                }
                let units = u64::try_from((&days / &material.supply).ceil().to_integer())
                    .map_err(|_| error("a month of material exceeds u64"))?;
                let good = material.good;
                let price = self.rules.goods[good].base_price;
                for (pop, units) in self.collect(craft.building, good, units, &pops, homes)? {
                    if group > 0 {
                        let value = units
                            .checked_mul(price)
                            .ok_or_else(|| error("the value of material overflows"))?;
                        self.credit.owe(craft.building, pop, good, value);
                    }
                    days -= ExactRatio::from(units) * &material.supply;
                }
            }
        }
        Ok(())
    }

    /// Bring up to `units` of a good from these homes into the building, as far as it has room. Returns what each gave.
    fn collect(
        &mut self,
        building: usize,
        good: usize,
        units: u64,
        pops: &[usize],
        homes: &mut Homes,
    ) -> Result<Vec<(usize, u64)>, DataError> {
        let caps = self.receipts.caps.at(building);
        let store = &self.place.buildings[building];
        let mut units = building_room(self.rules, store, good, units, &caps)?;
        if let Some(open) = homes.open.get(&good) {
            units = units.min(*open);
        }
        let held = pops.iter().map(|&pop| {
            let units = of_home(&mut homes.free, pop)
                .map(|(_, row)| row[good])
                .sum();
            (pop, units)
        });
        let given = evenly(units, held.collect());
        for &(pop, units) in &given {
            let mut left = units;
            for (holding, row) in of_home(&mut homes.free, pop) {
                let part = left.min(row[good]);
                if part > 0 {
                    Lot::from_home(self.rules, self.place, holding, good, part)?.deliver(
                        self.rules,
                        &mut self.place.buildings[building],
                        &caps,
                    )?;
                    row[good] -= part;
                    left -= part;
                }
            }
            if let Some(open) = homes.open.get_mut(&good) {
                *open -= units;
            }
        }
        Ok(given)
    }

    fn homes(
        &self,
        protection: &Protection,
        year: u16,
        prices: &[u64],
    ) -> Result<Homes, DataError> {
        let mut free = protection.free.clone();
        free.retain(|holding, _| matches!(holding, Holding::Pop(_) | Holding::PopAccount { .. }));
        let mut open = BTreeMap::new();
        for (good, kept) in self.for_boats_and_repairs(year, prices)? {
            let held: u64 = free.values().map(|row| row[good]).sum();
            open.insert(good, held.saturating_sub(kept));
        }
        // What came back to a home today stays there.
        for pop in 0..self.place.pops.len() {
            for good in 0..self.rules.goods.len() {
                let mut back = self.credit.settled(pop, good);
                if back == 0 {
                    continue;
                }
                for (_, row) in of_home(&mut free, pop) {
                    let part = back.min(row[good]);
                    row[good] -= part;
                    back -= part;
                }
            }
        }
        Ok(Homes { free, open })
    }

    /// The whole units of what boats wear out that the boats and the repairs of the place lack for the month. The way of each boat is worked
    /// out on a copy of its building; in the year before the start none is set.
    fn for_boats_and_repairs(
        &self,
        year: u16,
        prices: &[u64],
    ) -> Result<BTreeMap<usize, u64>, DataError> {
        let rules = self.rules;
        let goods = rules
            .vehicles
            .iter()
            .map(|kind| crate::trade_data::good_index(rules, &kind.wear.good))
            .collect::<Result<BTreeSet<_>, _>>()?;
        let mut lacks = BTreeMap::<usize, ExactRatio>::new();
        for building in self.place.buildings.iter().filter(|item| !item.abandoned) {
            let mut sailing: BuildingState = building.clone();
            boat_wear::set_ways_of(rules, Some(self.land), &mut sailing)
                .map_err(|reason| error(&reason))?;
            for (good, units) in boats_and_repairs_lack(rules, &sailing, year, prices, &goods)? {
                *lacks.entry(good).or_default() += units;
            }
        }
        let whole = |(good, units): (usize, ExactRatio)| {
            let units = u64::try_from(units.ceil().to_integer());
            Ok((good, units.map_err(|_| error("boat wear exceeds u64"))?))
        };
        lacks.into_iter().map(whole).collect()
    }
}

/// The crafts with hands, in building and method order.
fn crafts<'a>(rules: &'a Rules, place: &PlaceState) -> Result<Vec<Craft<'a>>, DataError> {
    let mut crafts = Vec::new();
    for (building, state) in place.buildings.iter().enumerate() {
        if state.abandoned || state.storehouse_accounts.is_some() {
            continue;
        }
        let mut kinds = rules.buildings.iter();
        let def = kinds
            .find(|def| def.id == state.kind)
            .ok_or_else(|| error("unknown building definition"))?;
        if !def
            .methods
            .iter()
            .any(|method| makes_clothing(rules, method))
        {
            continue;
        }
        for (method, days) in days_of_work(def, state)?.into_iter().enumerate() {
            if days > ExactRatio::ZERO && makes_clothing(rules, &def.methods[method]) {
                crafts.push(Craft {
                    building,
                    method,
                    def,
                    days: days * ExactRatio::from(DAYS),
                });
            }
        }
    }
    Ok(crafts)
}

/// Share out `units` among homes, one apiece in turn and nothing more of a home that has given all it holds.
fn evenly(units: u64, held: Vec<(usize, u64)>) -> Vec<(usize, u64)> {
    let (mut left, mut given) = (units, vec![0; held.len()]);
    loop {
        let before = left;
        for (given, &(_, held)) in given.iter_mut().zip(&held) {
            if left > 0 && *given < held {
                *given += 1;
                left -= 1;
            }
        }
        if left == 0 || left == before {
            break;
        }
    }
    let given = held
        .into_iter()
        .zip(given)
        .map(|((pop, _), units)| (pop, units));
    given.filter(|&(_, units)| units > 0).collect()
}
