//! The protection ledger of the opening replay (design §5.3, `compute_protection`): which stock of a place is spoken for.
//!
//! Step R1 sets aside thirty days of every working building's inputs and upkeep. Step R2 then sets aside thirty days of the
//! households' food, fuel and clothing from what R1 left, and after them thirty days of light for the churches. The ledger changes nothing in the place; it says how every unit
//! it is given is held. Of the fuel that homes burn nothing is reserved for a salt pan (CK-697).

mod climate;
mod household;

use std::collections::{BTreeMap, BTreeSet};

use ck_sim::exact_ratio::ExactRatio;

use super::{DataError, PlaceState, Rules, calendar, error};
use crate::daily_recipe::keeping::is_fresh;
pub use climate::climate_degree_hours;
pub use household::Household;

/// One holding of a place that can be drawn on. A storehouse's physical stock is the sum of its accounts and is no holding
/// of its own; an abandoned building has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holding {
    /// A pop's own stock.
    Pop(usize),
    /// A pop's account in a storehouse.
    PopAccount {
        /// The storehouse's building index.
        building: usize,
        /// The pop's index.
        pop: usize,
    },
    /// A storehouse's communal account.
    Communal(usize),
    /// The stock of a building other than a storehouse.
    Building(usize),
}

/// Whole units by good, one row for each holding.
pub type Rows = BTreeMap<Holding, Vec<u64>>;

/// How every unit of a place is held. For every holding and good the units given are the sum of the five accounts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Protection {
    /// Units no step has spoken for, for every holding.
    pub free: Rows,
    /// Step R1 recipe inputs by `(building, method)`: the group of that method's recipes. Groups that reserve nothing are
    /// absent.
    pub reserved_recipe: BTreeMap<(usize, usize), Vec<u64>>,
    /// Step R1 upkeep by `(building, position)` of the purpose in the building's upkeep list. Purposes that reserve nothing
    /// are absent.
    pub reserved_upkeep: BTreeMap<(usize, usize), Vec<u64>>,
    /// What step R2 took from `free`, for every holding. It is zero when R2 did not run, and no recipe or upkeep may use it.
    pub reserved_household: Rows,
    /// What each church keeps after that for thirty days of light, by building (CK-801). Churches that keep nothing are absent.
    pub reserved_light: BTreeMap<usize, Vec<u64>>,
    /// What the salt pans leave in each building's store (CK-697). Empty in a place without a pan.
    pub floors: Vec<super::pans::Floor>,
    /// What the pan at work may open of each building's free stock. None while any other recipe works.
    pub for_pan: Option<Rows>,
}

impl Protection {
    /// The units of a good in a building that are free to the recipe at work.
    pub(super) fn open(&self, building: usize, good: usize) -> u64 {
        self.for_pan
            .as_ref()
            .unwrap_or(&self.free)
            .get(&Holding::Building(building))
            .map_or(0, |row| row[good])
    }

    /// The units of a good in a building that its upkeep and its methods other than this one have spoken for.
    pub(super) fn for_other_work(&self, building: usize, method: usize, good: usize) -> u64 {
        let recipes = self.reserved_recipe.range((building, 0)..(building + 1, 0));
        let upkeep = self.reserved_upkeep.range((building, 0)..(building + 1, 0));
        recipes
            .filter(|((_, other), _)| *other != method)
            .chain(upkeep)
            .map(|(_, row)| row[good])
            .sum()
    }

    /// Free the fresh food that is kept for the homes: they have eaten, and food that keeps under thirty days is no reserve (CK-792).
    pub(super) fn open_fresh_food(&mut self, rules: &Rules) -> Result<(), DataError> {
        for (holding, kept) in &mut self.reserved_household {
            let free = self.free.get_mut(holding);
            let free = free.ok_or_else(|| error("missing row"))?;
            for ((free, kept), good) in free.iter_mut().zip(kept).zip(&rules.goods) {
                if is_fresh(good) {
                    super::add(free, std::mem::take(kept))?;
                }
            }
        }
        Ok(())
    }
}

/// Every holding of the place, in ledger order.
fn holdings(place: &PlaceState) -> BTreeSet<Holding> {
    let mut all: BTreeSet<_> = (0..place.pops.len()).map(Holding::Pop).collect();
    for (building, state) in place.buildings.iter().enumerate() {
        if state.abandoned {
            continue;
        }
        if let Some(accounts) = &state.storehouse_accounts {
            all.insert(Holding::Communal(building));
            all.extend((0..accounts.pops.len()).map(|pop| Holding::PopAccount { building, pop }));
        } else {
            all.insert(Holding::Building(building));
        }
    }
    all
}

/// The stock the place holds now, as the rows the ledger takes.
///
/// # Errors
/// Returns a data error for a place whose storehouse accounts name a pop that does not exist.
pub fn stock_rows(place: &PlaceState) -> Result<Rows, DataError> {
    let mut rows = Rows::new();
    for holding in holdings(place) {
        let row = match holding {
            Holding::Pop(pop) => place.pops[pop].stock.clone(),
            Holding::Building(building) => place.buildings[building].stock.clone(),
            Holding::Communal(building) => account(place, building)?.communal.clone(),
            Holding::PopAccount { building, pop } => account(place, building)?
                .pops
                .get(pop)
                .ok_or_else(|| error("unknown pop account"))?
                .clone(),
        };
        rows.insert(holding, row);
    }
    Ok(rows)
}

fn account(place: &PlaceState, building: usize) -> Result<&crate::StorehouseAccounts, DataError> {
    place.buildings[building]
        .storehouse_accounts
        .as_ref()
        .ok_or_else(|| error("storehouse accounts missing"))
}

/// Whether step R1 reserves for this building: one with standing level records, or a storehouse, barn or granary with levels
/// and no records.
pub(crate) fn keeps_a_month(building: &crate::BuildingState) -> bool {
    !building.abandoned
        && (!building.level_records.is_empty()
            || (building.levels > 0
                && (building.storehouse_accounts.is_some() || building.storage.is_some())))
}

/// Compute the ledger for `stock`, the rows that count for this call, at a reserve date in `year`.
///
/// `household` is the reserve date's values for step R2; `None` skips R2. Step R1 uses base prices and year 1 in place of
/// year 0, and scales its targets by thirty days over the length of `year` before it allocates them.
///
/// # Errors
/// Returns a data error when `stock` is not one row of the right size for each holding of the place, or for invalid rules,
/// records or arithmetic.
pub fn compute_protection(
    rules: &Rules,
    place: &PlaceState,
    stock: &Rows,
    year: u16,
    household: Option<&Household>,
) -> Result<Protection, DataError> {
    let goods = rules.goods.len();
    if !stock.keys().copied().eq(holdings(place)) || stock.values().any(|row| row.len() != goods) {
        return Err(error("stock rows do not match the holdings"));
    }
    let mut free = stock.clone();
    let mut protection = Protection::default();
    let prices = rules
        .goods
        .iter()
        .map(|good| {
            good.base_price
                .checked_mul(1000)
                .ok_or_else(|| error("price overflow"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let scale = ExactRatio::from_signed(30, i128::from(calendar::year_days(year)));
    for (index, building) in place.buildings.iter().enumerate() {
        if !keeps_a_month(building) {
            continue;
        }
        let holding = if building.storehouse_accounts.is_some() {
            Holding::Communal(index)
        } else {
            Holding::Building(index)
        };
        let thirty_days = |building| {
            crate::supply::reserve::thirty_day_reserve(
                rules,
                building,
                year.max(1),
                &prices,
                &scale,
                &stock[&holding],
            )
        };
        let mut reserve = thirty_days(building)?;
        if let Some(bare) = super::pans::without_pans(rules, building)? {
            reserve = reserve.with_fuels_of(rules, thirty_days(&bare)?);
        }
        let row = free.get_mut(&holding).ok_or_else(|| error("missing row"))?;
        let accounts = [
            (&reserve.recipes, &mut protection.reserved_recipe),
            (&reserve.upkeep, &mut protection.reserved_upkeep),
        ];
        for (kept, into) in accounts {
            for (key, units) in kept {
                for (held, &unit) in row.iter_mut().zip(units) {
                    *held = held
                        .checked_sub(unit)
                        .ok_or_else(|| error("reservation exceeds stock"))?;
                }
                into.insert((index, *key), units.clone());
            }
        }
    }
    protection.reserved_household = stock
        .keys()
        .map(|&holding| (holding, vec![0; goods]))
        .collect();
    if let Some(household) = household {
        household::reserve(
            rules,
            place,
            &mut free,
            &mut protection.reserved_household,
            household,
        )?;
    }
    let light = crate::church_light::kept_by_building(rules, place, year, &prices, |b, good| {
        free.get(&Holding::Building(b)).map_or(0, |row| row[good])
    })?;
    for (&building, units) in &light {
        let row = free
            .get_mut(&Holding::Building(building))
            .ok_or_else(|| error("missing row"))?;
        for (free, units) in row.iter_mut().zip(units) {
            *free -= units;
        }
    }
    protection.reserved_light = light;
    protection.free = free;
    Ok(protection)
}
