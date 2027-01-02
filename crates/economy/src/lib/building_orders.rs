//! Building sell orders and reserves for owners and suppliers.

use std::borrow::Cow;

use super::{
    BuildingState, DataError, PlaceState, Rules, building_market_holding, church_light, contracts,
    daily_recipe::keeping::is_fresh, fuel, herd_levels, live_species, missing_data, status, supply,
};

/// Zero reserve for each building: survival fuel is held in personal stores.
pub fn no_building_fuel_reserves(
    rules: &Rules,
    place: &PlaceState,
    _prices: &[u64],
) -> Vec<Vec<u64>> {
    vec![vec![0; rules.goods.len()]; place.buildings.len()]
}

type BuildingStock = Vec<Vec<u64>>;

/// What a building keeps back of each good for its own work.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn building_supply_protection(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
) -> Result<(BuildingStock, BuildingStock), DataError> {
    let survival = no_building_fuel_reserves(rules, place, prices);
    let protected = (0..place.buildings.len())
        .map(|index| one_building_protection(rules, place, &place.buildings[index], index, prices))
        .collect::<Result<_, _>>()?;
    Ok((survival, protected))
}

/// What one building keeps back of each good for its work. `building` is the place's, as it stands or without what is held in it.
pub(super) fn one_building_protection(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    index: usize,
    prices: &[u64],
) -> Result<Vec<u64>, DataError> {
    if building.storehouse_accounts.is_some() || building.level_records.is_empty() {
        return Ok(vec![0; rules.goods.len()]);
    }
    let entry = "supply.protection";
    let plan = supply::cached_plan_arc_for_building(rules, place, building, index, prices, entry)?;
    Ok(plan.protected.clone())
}

/// Each building of a place less what estates hold in it, or none if the locks do not fit the place. Only those that hold something for
/// others are copied.
pub(crate) fn unlocked_buildings<'a>(
    rules: &Rules,
    place: &'a PlaceState,
    locks: &contracts::PlaceEstateLocks,
) -> Option<Vec<Cow<'a, BuildingState>>> {
    if locks.is_empty() {
        return Some(place.buildings.iter().map(Cow::Borrowed).collect());
    }
    locks.validate_against(place, rules)?;
    (0..place.buildings.len())
        .map(|index| locks.building_supply_view_unchecked(place, index, rules))
        .collect()
}

/// What each of the `buildings`, those of the place as [`unlocked_buildings`] has them, protects for its own work.
pub(crate) fn unlocked_supply_protection(
    rules: &Rules,
    place: &PlaceState,
    buildings: &[Cow<'_, BuildingState>],
    prices: &[u64],
) -> Result<BuildingStock, DataError> {
    buildings
        .iter()
        .enumerate()
        .map(|(index, building)| one_building_protection(rules, place, building, index, prices))
        .collect()
}

/// Takes out of what a building protects the fresh food that it keeps back for its keeping recipes alone (CK-793): at a meal the homes
/// come first, and those recipes work on what they leave.
///
/// # Errors
/// Returns an error when the building's plan cannot be made.
pub fn keep_no_fresh_food_for_keeping(
    rules: &Rules,
    place: &PlaceState,
    building: &BuildingState,
    index: usize,
    prices: &[u64],
    protected: &mut [u64],
) -> Result<(), DataError> {
    if building.storehouse_accounts.is_some() || building.level_records.is_empty() {
        return Ok(());
    }
    if let Some(plan) = supply::plan_without_keeping(rules, place, building, index, prices)? {
        for (good, kept) in plan.protected.into_iter().enumerate() {
            if is_fresh(&rules.goods[good]) {
                protected[good] = protected[good].min(kept);
            }
        }
    }
    Ok(())
}

/// What each building can sell of each good, with the herds that its owners keep for their standing held back.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn building_market_sells_with_status(
    rules: &Rules,
    place: &PlaceState,
    supply: &PlaceState,
    prices: &[u64],
    locks: &contracts::PlaceEstateLocks,
) -> Result<Vec<Vec<u128>>, DataError> {
    let mut sells = building_market_sells(rules, supply, prices)?;
    let plan = status::herd_plan_with_locks(rules, place, locks, true)
        .ok_or_else(|| missing_data("market.sell".into(), "invalid status herd plan"))?;
    for (building, row) in sells.iter_mut().enumerate() {
        for (good, species) in live_species(rules).into_iter().enumerate() {
            if let Some(species) = species {
                let heads = supply.buildings[building]
                    .herds
                    .get(species)
                    .copied()
                    .unwrap_or(0);
                row[good] = row[good].min(u128::from(
                    heads.saturating_sub(plan.reserve[building][species]),
                ));
            }
        }
    }
    Ok(sells)
}

/// What each building offers of every good but food: its stock above what its work and its services keep, and its herds above their level.
///
/// Food is divided among the owners first, and each building keeps what its owners' homes count on (`food_lots`, CK-810).
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn building_market_sells(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
) -> Result<Vec<Vec<u128>>, DataError> {
    for pop in &place.pops {
        pop.workers.checked_add(pop.dependents).ok_or_else(|| {
            missing_data("market.pop.size".to_owned(), "population size overflow")
        })?;
    }
    let resolved_owners = super::ownership_shares::owner_shares_readonly_all(place)?;
    for building in &place.buildings {
        if building.employment.len() != place.pops.len() {
            return Err(missing_data(
                format!("places.{}.buildings.{}.employment", place.id, building.kind),
                "employment dimensions do not match place pops",
            ));
        }
    }
    let mut sells = vec![vec![0_u128; rules.goods.len()]; place.buildings.len()];
    let live = live_species(rules);
    for (building_index, building) in place.buildings.iter().enumerate() {
        if resolved_owners[building_index].1 {
            continue;
        }
        let available = building
            .storehouse_accounts
            .as_ref()
            .map_or(building.stock.as_slice(), |accounts| {
                accounts.communal.as_slice()
            });
        let spare = fuel::fuel_spare(rules, available, 0, 0, prices)?;
        let cached_plan_guard;
        let survival: Vec<u64>;
        let protected: &[u64] =
            if building.storehouse_accounts.is_none() && !building.level_records.is_empty() {
                cached_plan_guard =
                    supply::cached_plan_arc(rules, place, building_index, prices, "supply.offers")?;
                &cached_plan_guard.protected
            } else {
                survival = (0..rules.goods.len())
                    .map(|index| {
                        if rules.fuel_supply(index) > 0 {
                            available[index] - spare[index]
                        } else {
                            0
                        }
                    })
                    .collect();
                &survival
            };
        for (index, units) in spare.into_iter().enumerate() {
            sells[building_index][index] = sells[building_index][index]
                .checked_add(u128::from(
                    units.min(available[index].saturating_sub(protected[index])),
                ))
                .ok_or_else(|| missing_data("fuel.sell".to_owned(), "sell overflow"))?;
        }
        let herd_offers = herd_levels(rules, building)?;
        for (good_index, good) in rules.goods.iter().enumerate() {
            if rules.fuel_supply(good_index) > 0 {
                continue;
            }
            if let Some(species) = live[good_index] {
                // A live animal is offered from the herd above its standard level, never from the stock (CK-430).
                sells[building_index][good_index] = u128::from(herd_offers[species].0);
                continue;
            }
            if good.food_value() > 0 {
                sells[building_index][good_index] = 0;
                continue;
            }
            let holding = building_market_holding(rules, place, building, good_index)?;
            sells[building_index][good_index] =
                holding.saturating_sub(u128::from(protected[good_index]));
        }
    }
    // A church offers nothing of the light it keeps for its next thirty days (CK-801).
    let kept = church_light::kept_by_building(
        rules,
        place,
        place.supply_year,
        prices,
        |building, good| u64::try_from(sells[building][good]).unwrap_or(u64::MAX),
    )?;
    for (building, row) in kept {
        for (sells, units) in sells[building].iter_mut().zip(row) {
            *sells -= u128::from(units);
        }
    }
    Ok(sells)
}
