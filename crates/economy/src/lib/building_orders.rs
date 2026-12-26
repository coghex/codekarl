//! Building sell orders and reserves for owners and suppliers.

use super::{
    DataError, PlaceState, Rules, building_market_holding, contracts, default_class_food_orders,
    food_target_units, fuel, herd_levels, largest_remainder, live_species, missing_data, status,
    supply,
};

/// Each building's offer above its owners' food reserve, also used by the exchange.
/// Zero reserve for each building: survival fuel is held in personal stores.
pub(super) fn no_building_fuel_reserves(
    rules: &Rules,
    place: &PlaceState,
    _prices: &[u64],
) -> Vec<Vec<u64>> {
    vec![vec![0; rules.goods.len()]; place.buildings.len()]
}

type BuildingStock = Vec<Vec<u64>>;

pub(super) fn building_supply_protection(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
) -> Result<(BuildingStock, BuildingStock), DataError> {
    let survival = no_building_fuel_reserves(rules, place, prices);
    let mut protected = Vec::with_capacity(place.buildings.len());
    for (index, building) in place.buildings.iter().enumerate() {
        if building.storehouse_accounts.is_some() || building.level_records.is_empty() {
            protected.push(survival[index].clone());
            continue;
        }
        protected.push(
            supply::cached_plan_arc(rules, place, index, prices, "supply.protection")?
                .protected
                .clone(),
        );
    }
    Ok((survival, protected))
}

pub(super) fn owner_food_targets(
    rules: &Rules,
    kind: &str,
    people: u64,
) -> Result<Vec<u128>, DataError> {
    let profile = rules
        .diet_profiles
        .get(kind)
        .ok_or_else(|| missing_data(format!("diet_profiles.{kind}"), "profile is missing"))?;
    if profile
        .keys()
        .any(|id| !rules.goods.iter().any(|good| &good.id == id))
    {
        let mut targets = default_class_food_orders(rules, profile, people, 60)?;
        for (target, good) in targets.iter_mut().zip(&rules.goods) {
            if good.kcal == 0 {
                *target = 0;
            }
        }
        Ok(targets)
    } else {
        (0..rules.goods.len())
            .map(|good| food_target_units(rules, kind, people, good, 60))
            .collect()
    }
}

pub(super) fn building_market_sells_with_status(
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

#[expect(
    clippy::too_many_lines,
    reason = "Owner shares and each building's protected stock determine one sale allocation."
)]
pub(super) fn building_market_sells(
    rules: &Rules,
    place: &PlaceState,
    prices: &[u64],
) -> Result<Vec<Vec<u128>>, DataError> {
    let pop_sizes = place
        .pops
        .iter()
        .map(|pop| {
            pop.workers.checked_add(pop.dependents).ok_or_else(|| {
                missing_data("market.pop.size".to_owned(), "population size overflow")
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut owner_people_by_building = vec![vec![0_u64; place.pops.len()]; place.buildings.len()];
    let resolved_owners = super::ownership_shares::owner_shares_readonly_all(place)?;
    for building in &place.buildings {
        if building.employment.len() != place.pops.len() {
            return Err(missing_data(
                format!("places.{}.buildings.{}.employment", place.id, building.kind),
                "employment dimensions do not match place pops",
            ));
        }
    }
    for (pop_index, people) in pop_sizes.iter().copied().enumerate() {
        let shares_by_building = resolved_owners
            .iter()
            .map(|(shares, _)| shares[pop_index])
            .collect::<Vec<_>>();
        let owner_people = largest_remainder(people, &shares_by_building)
            .map_err(|problem| missing_data("market.owner_reserve".to_owned(), problem))?;
        for (building_index, people) in owner_people.into_iter().enumerate() {
            owner_people_by_building[building_index][pop_index] = people;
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
        let survival: Vec<_> = rules
            .goods
            .iter()
            .enumerate()
            .map(|(index, good)| {
                if good.category_supplied("fuel", 1) > 0 {
                    available[index] - spare[index]
                } else {
                    0
                }
            })
            .collect();
        let cached_plan_guard;
        let protected: &[u64] =
            if building.storehouse_accounts.is_none() && !building.level_records.is_empty() {
                cached_plan_guard =
                    supply::cached_plan_arc(rules, place, building_index, prices, "supply.offers")?;
                &cached_plan_guard.protected
            } else {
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
        let mut owner_reserves = vec![0_u128; rules.goods.len()];
        for (pop_index, people) in owner_people_by_building[building_index]
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, people)| *people > 0)
        {
            let pop = &place.pops[pop_index];
            let targets = owner_food_targets(rules, &pop.kind, people)?;
            for (good_index, good) in rules.goods.iter().enumerate() {
                if good.kcal == 0
                    || good.category_supplied("fuel", 1) > 0
                    || live[good_index].is_some()
                {
                    continue;
                }
                let target = targets[good_index];
                owner_reserves[good_index] = owner_reserves[good_index]
                    .checked_add(target)
                    .ok_or_else(|| {
                        missing_data("market.owner_reserve".to_owned(), "owner reserve overflow")
                    })?;
            }
        }
        for (good_index, good) in rules.goods.iter().enumerate() {
            if good.category_supplied("fuel", 1) > 0 {
                continue;
            }
            if let Some(species) = live[good_index] {
                // A live animal is offered from the herd above its standard level, never from the stock (CK-430).
                sells[building_index][good_index] = u128::from(herd_offers[species].0);
                continue;
            }
            let holding = building_market_holding(rules, place, building, good_index)?;
            let free = holding.saturating_sub(u128::from(protected[good_index]));
            sells[building_index][good_index] = if good.kcal > 0 {
                free.saturating_sub(owner_reserves[good_index])
            } else {
                free
            };
        }
    }
    Ok(sells)
}
