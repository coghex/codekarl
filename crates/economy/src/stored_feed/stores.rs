//! Where the animals' feed lies, who may take it, and how it leaves the stores (CK-887).

use std::{cmp::Reverse, collections::BTreeMap};

use ck_sim::exact_ratio::ExactRatio;

use super::{
    Eater, Holder, Home, Mass, OpenFeed, Table, fail,
    grain::free_grain,
    offer::{self, Award, Lot, Pool, Rows},
    unit_ticks,
};
use crate::{
    DataError, PlaceState, Rules,
    contracts::PlaceEstateLocks,
    food_plan::{GrainPlace, GrainSource},
    ownership_shares::wide_shares,
    spoilage,
};

/// The units of a good that are free for any use: of all the owners together in a building, or of one pop in its account or its own store.
pub(crate) type Free<'a> = &'a dyn Fn(GrainPlace, usize, usize) -> u64;

/// Feed that is set aside for the hungry animals of a place.
pub struct Reserved {
    table: Table,
    eaters: Vec<Eater>,
    lots: Vec<Lot>,
    pools: Vec<Pool>,
    /// How many of the pools, the first ones, give no more than was promised out of each lot: those for the teams of vehicles, and the
    /// feed of one building for its own herd.
    promised: usize,
    awards: Vec<Vec<Award>>,
    /// What each pool was to give by lot.
    given: Vec<BTreeMap<usize, u128>>,
}

/// What the animals of a place have eaten from the stores.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Used {
    /// By home and species, in days of one head.
    pub meals: Vec<(Home, usize, ExactRatio)>,
    /// The whole units opened, by good.
    pub opened: Vec<u64>,
}

/// What a place has free of each good but grain when `view` is the place without all that is held: what its buildings have past their
/// work, their repairs and their services, and what its homes have.
pub(crate) fn live_free(
    rules: &Rules,
    view: &PlaceState,
    prices: &[u64],
) -> Result<impl Fn(GrainPlace, usize, usize) -> u64, DataError> {
    let sells = crate::building_market_sells(rules, view, prices)?;
    let homes = view.pops.iter().map(|pop| pop.stock.clone());
    let homes = homes.collect::<Vec<_>>();
    let accounts = view.buildings.iter().map(|building| {
        let accounts = building.storehouse_accounts.as_ref();
        accounts.map(|accounts| accounts.pops.clone())
    });
    let accounts = accounts.collect::<Vec<_>>();
    Ok(move |at, pop: usize, good: usize| match at {
        GrainPlace::Share(building) => u64::try_from(sells[building][good]).unwrap_or(u64::MAX),
        GrainPlace::Store => homes[pop][good],
        GrainPlace::Account(building) => accounts[building]
            .as_ref()
            .map_or(0, |pops| pops[pop][good]),
    })
}

/// Whether any feed lies in the place, whole or open, that an animal could eat.
///
/// # Errors
/// Returns an error when the rules for feed are invalid.
pub fn any(rules: &Rules, place: &PlaceState) -> Result<bool, DataError> {
    let table = rules.animal_feed.table(rules)?;
    Ok(table.is_some_and(|table| any_feed(place, &table)))
}

fn any_feed(place: &PlaceState, table: &Table) -> bool {
    let goods = table.goods().collect::<Vec<_>>();
    let some = |stock: &[u64]| {
        goods
            .iter()
            .any(|&good| stock.get(good).is_some_and(|&units| units > 0))
    };
    place
        .buildings
        .iter()
        .any(|building| some(&building.stock) || !building.recipe_state.open_feed.is_empty())
        || place
            .pops
            .iter()
            .any(|pop| some(&pop.stock) || !pop.consumption.open_feed.is_empty())
}

/// Set feed aside for the animals that grazing leaves hungry. What a pop has goes to the teams of its vehicles first (CK-882). Then each
/// building's own free feed goes to its own herd. What is left of the owners' shares in buildings, of their accounts and of their own
/// stores goes to all the herds and lots that are theirs, and what the fewest groups may have goes first.
///
/// `place` has nothing that is held for another use. Its `free` units count for every feed but grain. Of grain only what the homes' own
/// plans leave free is offered, and only if it is `with_grain`.
///
/// # Errors
/// Returns an error for invalid rules for feed, owners or stock, or an overflow.
pub fn reserve(
    rules: &Rules,
    place: &PlaceState,
    eaters: Vec<Eater>,
    prices: &[u64],
    free: Free<'_>,
    with_grain: bool,
) -> Result<Option<Reserved>, DataError> {
    let Some(table) = rules.animal_feed.table(rules)? else {
        return Ok(None);
    };
    if eaters.is_empty() || !any_feed(place, &table) {
        return Ok(None);
    }
    let owners = crate::ownership_shares::owner_shares_readonly_all(place)?;
    let share = |building: usize, pop: usize| {
        let (shares, abandoned) = &owners[building];
        let share = shares.get(pop).copied().unwrap_or(0);
        if *abandoned { 0 } else { share }
    };
    // The groups that each pop's own feed may go to.
    let mut theirs = vec![Vec::new(); place.pops.len()];
    for (index, eater) in eaters.iter().enumerate() {
        match eater.home {
            Home::Lot { pop, .. } | Home::Team { pop, .. } => {
                theirs.get_mut(pop).ok_or_else(fail)?.push(index);
            }
            Home::Building(building) => {
                for (pop, groups) in theirs.iter_mut().enumerate() {
                    if share(building, pop) > 0 {
                        groups.push(index);
                    }
                }
            }
        }
    }
    let grain = if with_grain {
        free_grain(rules, place, prices, &table, &theirs, &owners)?
    } else {
        BTreeMap::new()
    };
    let lots = lots(rules, place, &table, &theirs, &owners, (free, &grain))?;
    let (pools, promised) = pools(rules, place, &eaters, &theirs, &lots)?;
    let (awards, given) = offer::offer(rules, &table, prices, &eaters, &pools, &lots)?;
    Ok(Some(Reserved {
        table,
        eaters,
        lots,
        pools,
        promised,
        awards,
        given,
    }))
}

/// All feed that the pops with hungry animals may give, each pop's own: what it has open, and what is free of the whole units.
fn lots(
    rules: &Rules,
    place: &PlaceState,
    table: &Table,
    theirs: &[Vec<usize>],
    owners: &[(Vec<u64>, bool)],
    (free, grain): (Free<'_>, &BTreeMap<GrainSource, u64>),
) -> Result<Vec<Lot>, DataError> {
    let hungry = |pop: usize| theirs.get(pop).is_some_and(|groups| !groups.is_empty());
    let mut lots = Vec::new();
    for good in table.goods() {
        let unit = u128::from(unit_ticks(rules, good)?);
        let is_grain = rules.goods[good].food_value() > 0;
        let mut add = |at, pop, open, ticks: u128| {
            if ticks > 0 {
                let source = GrainSource { pop, at, good };
                lots.push(Lot {
                    source,
                    open,
                    ticks,
                });
            }
        };
        let units = |at, pop| {
            if is_grain {
                let units = grain.get(&GrainSource { pop, at, good });
                units.copied().unwrap_or(0)
            } else {
                free(at, pop, good)
            }
        };
        for (building, (shares, abandoned)) in owners.iter().enumerate() {
            let store = &place.buildings[building];
            for (&holder, feed) in &store.recipe_state.open_feed {
                let (at, pop) = match holder {
                    Holder::Share(pop) => (GrainPlace::Share(building), pop as usize),
                    Holder::Account(pop) => (GrainPlace::Account(building), pop as usize),
                };
                if hungry(pop) {
                    add(at, pop, true, feed.of(good).into());
                }
            }
            let ours = (0..shares.len()).any(|pop| shares[pop] > 0 && hungry(pop));
            if *abandoned || !ours {
                continue;
            }
            let at = GrainPlace::Share(building);
            if is_grain {
                for pop in 0..shares.len() {
                    add(at, pop, false, u128::from(units(at, pop)) * unit);
                }
            } else {
                // The whole units are divided once among the owners, and each opens only its own.
                let parts = wide_shares(units(at, 0).into(), shares).map_err(|_| fail())?;
                for (pop, part) in parts.into_iter().enumerate() {
                    add(at, pop, false, part * unit);
                }
            }
        }
        for pop in (0..theirs.len()).filter(|&pop| hungry(pop)) {
            for (building, store) in place.buildings.iter().enumerate() {
                if store.storehouse_accounts.is_some() {
                    let at = GrainPlace::Account(building);
                    add(at, pop, false, u128::from(units(at, pop)) * unit);
                }
            }
            let at = GrainPlace::Store;
            let open = place.pops[pop].consumption.open_feed.of(good);
            add(at, pop, true, open.into());
            add(at, pop, false, u128::from(units(at, pop)) * unit);
        }
    }
    Ok(lots)
}

/// The pools in the order in which they are offered, and how many of them are for teams or are a building's feed for its own herd. Each
/// gives what is open first, and then whole units out of the store where they spoil fastest.
fn pools(
    rules: &Rules,
    place: &PlaceState,
    eaters: &[Eater],
    theirs: &[Vec<usize>],
    lots: &[Lot],
) -> Result<(Vec<Pool>, usize), DataError> {
    let (first, theirs) = by_turn(place, eaters, theirs);
    let mut herds = BTreeMap::<usize, Vec<usize>>::new();
    for (index, eater) in eaters.iter().enumerate() {
        if let Home::Building(building) = eater.home {
            herds.entry(building).or_default().push(index);
        }
    }
    let own = herds.into_iter().map(|(building, eaters)| {
        let here = |lot: &Lot| {
            let GrainSource { at, pop, .. } = lot.source;
            at == GrainPlace::Share(building) && theirs[pop].contains(&eaters[0])
        };
        let mut rows = BTreeMap::<usize, Rows>::new();
        for open in [true, false] {
            let mut of_good = BTreeMap::<usize, Vec<usize>>::new();
            for (index, lot) in lots.iter().enumerate() {
                if lot.open == open && here(lot) {
                    of_good.entry(lot.source.good).or_default().push(index);
                }
            }
            for (good, row) in of_good {
                rows.entry(good).or_default().push(row);
            }
        }
        Pool { eaters, rows }
    });
    let own = own.collect::<Vec<_>>();
    let mut pools = shared_pools(rules, place, &first, lots)?;
    pools.extend(own);
    let promised = pools.len();
    pools.extend(shared_pools(rules, place, &theirs, lots)?);
    Ok((pools, promised))
}

/// The groups that each pop's feed may go to, parted into those in harness, which come first, and the others.
fn by_turn(
    place: &PlaceState,
    eaters: &[Eater],
    theirs: &[Vec<usize>],
) -> (Vec<Vec<usize>>, Vec<Vec<usize>>) {
    let parted = theirs.iter().map(|groups| {
        let groups = groups.iter().copied();
        groups.partition(|&group| eaters[group].home.in_harness(place))
    });
    parted.unzip()
}

/// The feed of each pop for the groups that are `theirs`, that of pops with the same groups together.
fn shared_pools(
    rules: &Rules,
    place: &PlaceState,
    theirs: &[Vec<usize>],
    lots: &[Lot],
) -> Result<Vec<Pool>, DataError> {
    if theirs.iter().all(Vec::is_empty) {
        return Ok(Vec::new());
    }
    let place_of = |at| match at {
        GrainPlace::Share(building) => (building, 0),
        GrainPlace::Account(building) => (building, 1),
        GrainPlace::Store => (usize::MAX, 0),
    };
    let mut shared = BTreeMap::<&[usize], Vec<(_, usize)>>::new();
    for (index, lot) in lots.iter().enumerate() {
        let GrainSource { at, pop, good } = lot.source;
        let fast = if lot.open {
            0
        } else {
            spoil_rate(rules, place, at, good)?
        };
        let key = (!lot.open, Reverse(fast), place_of(at), pop);
        shared.entry(&theirs[pop]).or_default().push((key, index));
    }
    let mut shared = shared
        .into_iter()
        .filter(|(eaters, _)| !eaters.is_empty())
        .map(|(eaters, mut lots)| {
            lots.sort();
            (eaters, lots)
        })
        .collect::<Vec<_>>();
    // Among pools for as few groups the one whose first building comes first is offered first, whether its feed is open or not.
    shared.sort_by_key(|(eaters, lots)| {
        let first = lots.iter().map(|((_, _, at, pop), _)| (*at, *pop)).min();
        (eaters.len(), first)
    });
    let mut pools = Vec::with_capacity(shared.len());
    for (eaters, lots_of) in shared {
        let mut rows = BTreeMap::<usize, Rows>::new();
        for (_, index) in lots_of {
            let rows = rows.entry(lots[index].source.good).or_default();
            rows.push(vec![index]);
        }
        let eaters = eaters.to_vec();
        pools.push(Pool { eaters, rows });
    }
    Ok(pools)
}

/// What a store loses of a good in a day, in millionths.
fn spoil_rate(
    rules: &Rules,
    place: &PlaceState,
    at: GrainPlace,
    good: usize,
) -> Result<u32, DataError> {
    let item = &rules.goods[good];
    let building = match at {
        GrainPlace::Store => return Ok(item.spoil_ppm),
        GrainPlace::Share(building) | GrainPlace::Account(building) => &place.buildings[building],
    };
    let definition = rules.building_def(&building.kind).ok_or_else(fail)?;
    let factor = spoilage::multiplier(&definition.spoil_pm, item).map_err(|_| fail())?;
    spoilage::effective_rate(item.spoil_ppm, factor, building.condition.value).ok_or_else(fail)
}

impl Reserved {
    /// Let the animals that are there by now eat of what was set aside for them, and take it out of the stores: what is open first, and
    /// then no more whole units than it needs. What they do not eat was never taken. `heads` counts a group, and `take` takes opened
    /// units of a good off the stock of a building that belongs to its owners together.
    pub fn eat(
        self,
        rules: &Rules,
        place: &mut PlaceState,
        heads: impl Fn(&PlaceState, &Eater) -> u64,
        mut take: impl FnMut(&mut PlaceState, usize, usize, u64) -> Result<(), DataError>,
    ) -> Result<Used, DataError> {
        let mut used = Used {
            meals: Vec::new(),
            opened: vec![0; rules.goods.len()],
        };
        let mut wanted = BTreeMap::<(usize, usize), u128>::new();
        for (eater, awards) in self.eaters.iter().zip(&self.awards) {
            if awards.is_empty() {
                continue;
            }
            let (days, from) = offer::eaten(&self.table, eater, heads(place, eater), awards)?;
            for (pool, ticks) in from {
                *wanted.entry(pool).or_default() += ticks;
            }
            if !days.is_zero() {
                used.meals.push((eater.home, eater.species, days));
            }
        }
        // What a herd leaves of its own building's feed is there for the pools behind it, which were promised no more than that.
        let mut left = self.lots.iter().map(|lot| lot.ticks).collect::<Vec<_>>();
        let mut opened = BTreeMap::<(usize, usize), u128>::new();
        let mut whole = BTreeMap::<(GrainPlace, usize, usize), u128>::new();
        for ((number, good), ticks) in wanted {
            let (pool, given) = (&self.pools[number], &self.given[number]);
            let (rows, unit) = (&pool.rows[&good], unit_ticks(rules, good)?.into());
            let from = if number < self.promised {
                let promised = |lot| given.get(&lot).copied().unwrap_or(0);
                offer::draw_promised(&self.lots, rows, unit, ticks, promised)?
            } else {
                offer::draw(&self.lots, rows, unit, ticks, |lot| left[lot])?
            };
            for (lot, part) in from {
                left[lot] = left[lot].checked_sub(part).ok_or_else(fail)?;
                let GrainSource { at, pop, good } = self.lots[lot].source;
                if self.lots[lot].open {
                    *opened.entry((lot, good)).or_default() += part;
                } else {
                    *whole.entry((at, pop, good)).or_default() += part;
                }
            }
        }
        for ((lot, good), ticks) in opened {
            let GrainSource { at, pop, .. } = self.lots[lot].source;
            open_in(place, at, pop, |feed| feed.take(good, ticks).map(|_| ()))?;
        }
        // Each pop opens the whole units that its part needs, and what nobody eats of them stays open with it.
        for ((at, pop, good), ticks) in whole {
            let units = ticks.div_ceil(unit_ticks(rules, good)?.into());
            let units = u64::try_from(units).map_err(|_| fail())?;
            let mut mass = unseal(rules, place, (at, pop, good), units, &mut take)?;
            mass.take(ticks).ok_or_else(fail)?;
            open_in(place, at, pop, |feed| feed.add(good, mass))?;
            let sum = &mut used.opened[good];
            *sum = sum.checked_add(units).ok_or_else(fail)?;
        }
        Ok(used)
    }
}

/// Changes the opened feed of a pop in one holding.
fn open_in(
    place: &mut PlaceState,
    at: GrainPlace,
    pop: usize,
    change: impl FnOnce(&mut OpenFeed) -> Option<()>,
) -> Result<(), DataError> {
    let key = u32::try_from(pop).map_err(|_| fail())?;
    let (building, holder) = match at {
        GrainPlace::Store => {
            return change(&mut place.pops[pop].consumption.open_feed).ok_or_else(fail);
        }
        GrainPlace::Share(building) => (building, Holder::Share(key)),
        GrainPlace::Account(building) => (building, Holder::Account(key)),
    };
    let open = &mut place.buildings[building].recipe_state.open_feed;
    change(open.entry(holder).or_default()).ok_or_else(fail)?;
    open.retain(|_, feed| !feed.is_empty());
    Ok(())
}

/// Take whole units of a pop out of a holding to open them, with their age. Those out of the owners' joint stock are noted as that owner's, so
/// that whoever divides the rest again that day leaves the other owners what was theirs.
fn unseal(
    rules: &Rules,
    place: &mut PlaceState,
    (at, pop, good): (GrainPlace, usize, usize),
    units: u64,
    take: &mut impl FnMut(&mut PlaceState, usize, usize, u64) -> Result<(), DataError>,
) -> Result<Mass, DataError> {
    let unit = unit_ticks(rules, good)?;
    let id = u32::try_from(good).map_err(|_| fail())?;
    let key = u32::try_from(pop).map_err(|_| fail())?;
    let mut age = 0;
    let mut out_of = |stock: u64, ages: &mut spoilage::Ages| {
        let all = ages.get(id);
        age = spoilage::moved_remainder(stock, all, units)?;
        ages.set(id, all - age);
        Some(())
    };
    match at {
        GrainPlace::Store => {
            let home = &mut place.pops[pop];
            let stock = &mut home.stock[good];
            out_of(*stock, &mut home.consumption.stock_spoilage).ok_or_else(fail)?;
            *stock = stock.checked_sub(units).ok_or_else(fail)?;
        }
        GrainPlace::Account(building) => {
            let store = &mut place.buildings[building];
            let accounts = store.storehouse_accounts.as_ref().ok_or_else(fail)?;
            let ages = &mut store.recipe_state.account_spoilage;
            let of_pop = ages.entry(key).or_default();
            out_of(accounts.pops[pop][good], of_pop).ok_or_else(fail)?;
            ages.retain(|_, ages| !ages.is_empty());
            crate::debit_storehouse(store, Some(pop), good, units)?;
        }
        GrainPlace::Share(building) => {
            let store = &mut place.buildings[building];
            let state = &mut store.recipe_state;
            let (stock, ages) = match &store.storehouse_accounts {
                Some(accounts) => (accounts.communal[good], &mut state.communal_spoilage),
                None => (store.stock[good], &mut state.stock_spoilage),
            };
            out_of(stock, ages).ok_or_else(fail)?;
            let fed = state.fed_units.entry(id).or_default();
            *fed.entry(key).or_default() += units;
            take(place, building, good, units)?;
        }
    }
    Ok(Mass {
        ticks: units.checked_mul(unit).ok_or_else(fail)?,
        age: age * u128::from(unit),
    })
}

/// Take opened units off what the owners of a building hold there together, past all that `locks` hold.
pub(crate) fn take_free(
    place: &mut PlaceState,
    locks: &PlaceEstateLocks,
    building: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let key = u32::try_from(good).map_err(|_| fail())?;
    let held = locks.building_good_split(building, key).ok_or_else(fail)?;
    crate::daily_production::debit_building(
        &mut place.buildings[building],
        good,
        units,
        held,
        crate::daily_production::DrawSource::Ordinary,
    )
    .ok_or_else(fail)
}
