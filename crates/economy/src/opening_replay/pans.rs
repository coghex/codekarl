//! A pan of the year before the start has no claim on the fuel that homes burn (CK-697).
//!
//! A pan is a method outside the craft workshops whose recipe takes a home fuel: salt boiling. For those fuels its building stores,
//! reserves, protects and withholds what it would if the recipe were not there, and the pan burns what lies free in the morning.

use super::{
    DataError, Holding, Households, PlaceState, Protection, Rows, Rules, error, firewood::Firewood,
    make::MonthMake,
};
use crate::{
    BuildingState, Good, Method, RecipeInput, building_supply_protection,
    fuel::{fuel_daily_need_at, fuel_holding, is_home_fuel},
    is_craft_workshop, owner_shares_readonly, recipe_batch,
    supply::{Input, walk_purposes},
};

use ck_sim::exact_ratio::ExactRatio;
use std::borrow::Cow;

const DAYS: u128 = 30;

/// Whether a recipe of the method takes a home fuel, by itself or as one of a class. Containers are no part of this.
fn burns(rules: &Rules, method: &Method) -> Result<bool, DataError> {
    for recipe in &method.recipes {
        if !matches!(recipe.input, RecipeInput::Good(_) | RecipeInput::Class(_)) {
            continue;
        }
        for requirement in recipe_batch::requirements(rules, method, recipe)? {
            let taken = match &requirement.input {
                Input::Good(good) => is_home_fuel(&rules.goods[*good]),
                Input::Class { id, .. } => rules
                    .goods
                    .iter()
                    .any(|good| is_home_fuel(good) && good.category_supplied(id, 1) > 0),
                Input::BuildingClass(_) => false,
            };
            if taken {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Whether a pan has no claim on a good: any that gives heat. Of these it burns the fuel of the homes, above the floor of the store, and
/// nothing else, for tallow is their light.
pub(crate) fn unclaimed(good: &Good) -> bool {
    good.category_supplied("fuel", 1) > 0
}

/// Take from what a pan may use every good that it may not burn, such as tallow that another recipe has opened.
pub(super) fn only_home_fuels(rules: &Rules, available: &mut [ExactRatio]) {
    for (units, good) in available.iter_mut().zip(&rules.goods) {
        if unclaimed(good) && !is_home_fuel(good) {
            *units = ExactRatio::ZERO;
        }
    }
}

/// Whether this method of a building of `kind` is a pan.
pub(super) fn is_pan(rules: &Rules, kind: &str, method: &Method) -> Result<bool, DataError> {
    Ok(!is_craft_workshop(kind) && burns(rules, method)?)
}

/// The building as it would stand without its pans, or None if it has no pan: without their levels, and without their part of its
/// units and so of its upkeep and its standing places. What it holds is unchanged.
pub(crate) fn without_pans(
    rules: &Rules,
    building: &BuildingState,
) -> Result<Option<BuildingState>, DataError> {
    if building.abandoned || is_craft_workshop(&building.kind) || building.level_records.is_empty()
    {
        return Ok(None);
    }
    let definition = rules
        .buildings
        .iter()
        .find(|definition| definition.id == building.kind)
        .ok_or_else(|| error("unknown building with a pan"))?;
    let pans = definition
        .methods
        .iter()
        .map(|method| burns(rules, method))
        .collect::<Result<Vec<_>, _>>()?;
    let is_pan = |method: u32| pans.get(method as usize) == Some(&true);
    if !building
        .level_records
        .iter()
        .any(|record| is_pan(record.method))
    {
        return Ok(None);
    }
    let mut bare = building.clone();
    bare.level_records.retain(|record| !is_pan(record.method));
    for ((levels, method), pan) in bare
        .method_levels
        .iter_mut()
        .zip(&definition.methods)
        .zip(&pans)
    {
        if *pan {
            bare.levels = bare.levels.saturating_sub(*levels);
            bare.units = bare
                .units
                .saturating_sub(levels.saturating_mul(method.size_units));
            *levels = 0;
        }
    }
    Ok(Some(bare))
}

/// The building that everything reads which orders, keeps or receives this good: for a good that gives heat the one without its pans.
pub(crate) fn seen_by<'a>(
    rules: &Rules,
    building: &'a BuildingState,
    good: usize,
) -> Result<Cow<'a, BuildingState>, DataError> {
    let bare = if unclaimed(&rules.goods[good]) {
        without_pans(rules, building)?
    } else {
        None
    };
    Ok(bare.map_or(Cow::Borrowed(building), Cow::Owned))
}

/// The buildings of the place that have a pan, without it.
pub(super) fn bare_buildings(
    rules: &Rules,
    place: &PlaceState,
) -> Result<Vec<(usize, BuildingState)>, DataError> {
    let mut found = Vec::new();
    for (index, building) in place.buildings.iter().enumerate() {
        if let Some(bare) = without_pans(rules, building)? {
            found.push((index, bare));
        }
    }
    Ok(found)
}

/// The units of each good that the buildings' year plan keeps from the hearth. Of a good that gives heat a building with a pan keeps what
/// it would keep without it.
pub(super) fn kept_from_hearth(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
    bare: &[(usize, BuildingState)],
) -> Result<Vec<Vec<u64>>, DataError> {
    let mut kept = building_supply_protection(rules, place, prices)?.1;
    for (building, bare) in bare {
        let stock = &place.buildings[*building].stock;
        let walked = walk_purposes(rules, bare, place.supply_year, prices, stock)?;
        for (good, units) in kept[*building].iter_mut().enumerate() {
            if unclaimed(&rules.goods[good]) {
                *units = walked.iter().map(|item| item.assignment.stock[good]).sum();
            }
        }
    }
    Ok(kept)
}

/// What the pans of a place leave in one store of the homes' fuel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Floor {
    /// Units of each fuel: the month's make kept for the pay, and what is reserved or planned for others.
    each: Vec<u64>,
    /// The heat of those units, and on top the stock at which every home's own share covers what it lacks for thirty days.
    heat: u128,
}

/// The floor of each building's store this morning, or none in a place without a pan.
pub(super) fn floors(
    rules: &Rules,
    place: &PlaceState,
    protection: &Protection,
    make: &MonthMake,
    degree_hours: u64,
    homes: &Households,
) -> Result<Vec<Floor>, DataError> {
    let bare = bare_buildings(rules, place)?;
    if bare.is_empty() {
        return Ok(Vec::new());
    }
    let overflow = || error("a store's floor of fuel overflows");
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price.checked_mul(1000).ok_or_else(overflow))
        .collect::<Result<Vec<_>, _>>()?;
    let planned = kept_from_hearth(rules, place, &prices, &bare)?;
    let lacks = place
        .pops
        .iter()
        .zip(&homes.pops)
        .map(|(pop, history)| {
            Ok(fuel_daily_need_at(rules, pop, degree_hours)?
                .checked_mul(DAYS)
                .ok_or_else(overflow)?
                .saturating_sub(history.hearth)
                .saturating_sub(fuel_holding(rules, &pop.stock, 0)?))
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    let mut floors = Vec::new();
    for (building, planned) in planned.iter().enumerate() {
        let rows = protection
            .reserved_recipe
            .iter()
            .chain(&protection.reserved_upkeep)
            .filter(|((of, _), _)| *of == building)
            .map(|(_, row)| row)
            .chain(
                protection
                    .reserved_household
                    .get(&Holding::Building(building)),
            )
            .collect::<Vec<_>>();
        let mut floor = Floor {
            each: vec![0; rules.goods.len()],
            heat: 0,
        };
        for (good, item) in rules.goods.iter().enumerate() {
            if is_home_fuel(item) {
                let reserved: u64 = rows.iter().map(|row| row[good]).sum();
                floor.each[good] = make.kept[building][good]
                    .checked_add(reserved.max(planned[good]))
                    .ok_or_else(overflow)?;
                floor.heat += item.category_supplied("fuel", u128::from(floor.each[good]));
            }
        }
        let shares = owner_shares_readonly(place, building)?.0;
        let all = shares.iter().copied().map(u128::from).sum::<u128>();
        let mut hearth = 0;
        for (&share, lack) in shares.iter().zip(&lacks).filter(|(share, _)| **share > 0) {
            let covers = lack.checked_mul(all).ok_or_else(overflow)?;
            hearth = hearth.max(covers.div_ceil(share.into()));
        }
        floor.heat = floor.heat.checked_add(hearth).ok_or_else(overflow)?;
        floors.push(floor);
    }
    Ok(floors)
}

/// The units of each good that a pan may open from each building now, all of them together: of a home fuel what lies free above the
/// floor of the store, and of tallow nothing. One load that can hold the pan's output goes first, and then the cheapest heat. The wood that
/// lies there for the pans' fires counts for nothing here, or its heat would set other fuel free (CK-836).
pub(super) fn open_to_pan(
    rules: &Rules,
    place: &PlaceState,
    protection: &Protection,
    firewood: &Firewood,
) -> Rows {
    let mut open = protection.free.clone();
    let mut fuels = (0..rules.goods.len())
        .filter(|&good| is_home_fuel(&rules.goods[good]))
        .collect::<Vec<_>>();
    let heat = |good: usize| rules.goods[good].category_supplied("fuel", 1);
    fuels.sort_by(|&a, &b| {
        let part = |price: usize, of: usize| u128::from(rules.goods[price].base_price) * heat(of);
        part(a, b).cmp(&part(b, a)).then(a.cmp(&b))
    });
    let holders = fuels
        .iter()
        .filter(|&&good| rules.goods[good].category_supplied("container", 1) > 0)
        .map(|&good| (good, 1));
    let turns = holders
        .chain(fuels.iter().map(|&good| (good, u64::MAX)))
        .collect::<Vec<_>>();
    for (&holding, row) in &mut open {
        let Holding::Building(building) = holding else {
            continue;
        };
        let (stock, floor) = (
            &place.buildings[building].stock,
            &protection.floors[building],
        );
        let there = |good: usize| stock[good].saturating_sub(firewood.of(building, good));
        let held: u128 = fuels.iter().map(|&g| heat(g) * u128::from(there(g))).sum();
        let mut spare = held.saturating_sub(floor.heat);
        let mut left = row.clone();
        for (units, _) in row
            .iter_mut()
            .zip(&rules.goods)
            .filter(|(_, good)| unclaimed(good))
        {
            *units = 0;
        }
        for &good in &fuels {
            left[good] = left[good].min(there(good).saturating_sub(floor.each[good]));
        }
        for &(good, most) in &turns {
            let covered = u64::try_from(spare / heat(good)).unwrap_or(u64::MAX);
            let units = left[good].min(covered).min(most);
            left[good] -= units;
            row[good] += units;
            spare -= heat(good) * u128::from(units);
        }
    }
    open
}
