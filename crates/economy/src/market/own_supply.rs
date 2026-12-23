//! Owners supply their own buildings each noon, before the market opens (CK-658).

use std::cmp::Reverse;

use super::{
    BuildingParts, DataError, Exchange, PlaceEstateLocks, PlaceState, Rules, missing_data,
};
use crate::supply::reserve::WorkshopMonth;

#[cfg(test)]
mod tests;

/// Moves the goods owners have in one of their buildings, or at home, to what another of their buildings in the place wants.
///
/// Returns each owner's part of the buildings' spare goods, less what it sent. The market goes on with the same record, so a part
/// is never divided again that noon and goods that arrived here are in nobody's part.
pub(super) fn supply_own_buildings(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    locks: &PlaceEstateLocks,
) -> Result<BuildingParts, DataError> {
    let mut view = if locks.is_empty() {
        place.clone()
    } else {
        locks
            .supply_view(place, rules)
            .ok_or_else(|| missing_data("supply.own".into(), "invalid estate locks"))?
    };
    let mut parts = BuildingParts::new_with_status(rules, place, &view, prices, 0, locks)?;
    let workshops = place
        .buildings
        .iter()
        .map(|building| crate::is_craft_workshop(&building.kind))
        .collect::<Vec<_>>();
    let plans = (0..place.buildings.len())
        .map(|index| crate::budget::building_plan(rules, place, &mut view, index, prices))
        .collect::<Result<Vec<_>, _>>()?;
    for receiver in 0..place.buildings.len() {
        let Some(plan) = &plans[receiver] else {
            continue;
        };
        let (shares, _) = crate::owner_shares_readonly(place, receiver)?;
        let mut owners = (0..shares.len())
            .filter(|&pop| shares[pop] > 0)
            .collect::<Vec<_>>();
        if owners.is_empty() {
            continue;
        }
        owners.sort_by_key(|&pop| (Reverse(shares[pop]), pop));
        let mut limits = None;
        for (good, mut left) in plan.wants.iter().copied().enumerate() {
            for &pop in &owners {
                for source in sources(&workshops, receiver) {
                    if left == 0 {
                        break;
                    }
                    let free = match source {
                        Source::Workshop(building) | Source::Building(building) => {
                            let part = parts.spare[building][pop][good];
                            match &plans[building] {
                                Some(own) if part > 0 && sells_its_upkeep(place, building) => {
                                    let all = parts.spare[building].iter().map(|row| row[good]);
                                    let kept = u128::from(own.protected[good]);
                                    part.min(all.sum::<u128>().saturating_sub(kept))
                                }
                                _ => part,
                            }
                        }
                        Source::Store => store_free(rules, place, locks, pop, good)?,
                    };
                    if free == 0 {
                        continue;
                    }
                    let limits = match &mut limits {
                        Some(limits) => limits,
                        empty => empty.insert(Limits::new(
                            rules,
                            place,
                            &view,
                            receiver,
                            prices,
                            &plan.wants,
                        )?),
                    };
                    let most = match source {
                        Source::Workshop(_) => left,
                        Source::Building(_) | Source::Store => left.min(limits.room(good)?),
                    };
                    let offered = u64::try_from(free).unwrap_or(u64::MAX).min(most);
                    let moved = deliver(rules, place, locks, source, pop, receiver, good, offered)?;
                    if let Source::Workshop(building) | Source::Building(building) = source {
                        // Only a workshop's own products count, as if its owner had bought them at the day's price.
                        crate::workshop_earnings::income(
                            rules,
                            &mut place.buildings[building],
                            good,
                            moved,
                            prices[good],
                        )?;
                        parts.spare[building][pop][good] -= u128::from(moved);
                    }
                    limits.count(good, moved);
                    left -= moved;
                }
            }
        }
    }
    Ok(parts)
}

/// Whether the market counts even a building's own upkeep goods as spare, as it does where there are no work levels.
///
/// Such a building sends none of them here, or two stores of one owner would pass the same goods back and forth every noon.
fn sells_its_upkeep(place: &PlaceState, building: usize) -> bool {
    place.buildings[building].level_records.is_empty()
}

#[derive(Clone, Copy)]
enum Source {
    Workshop(usize),
    Building(usize),
    Store,
}

/// Workshops first, then the other buildings, then the owner's own store. A building never supplies itself.
fn sources(workshops: &[bool], receiver: usize) -> impl Iterator<Item = Source> + '_ {
    let of = move |workshop: bool| {
        (0..workshops.len())
            .filter(move |&building| building != receiver && workshops[building] == workshop)
    };
    of(true)
        .map(Source::Workshop)
        .chain(of(false).map(Source::Building))
        .chain(std::iter::once(Source::Store))
}

/// What an owner's own store can give: nothing a hearth could burn, or firewood would leave home and be fetched back.
fn store_free(
    rules: &Rules,
    place: &PlaceState,
    locks: &PlaceEstateLocks,
    pop: usize,
    good: usize,
) -> Result<u128, DataError> {
    if rules.goods[good].category_supplied("fuel", 1) > 0 {
        return Ok(0);
    }
    locks
        .personal_available(pop, good, place.pops[pop].stock[good])
        .map(u128::from)
        .ok_or_else(|| missing_data("supply.own".into(), "invalid personal lock"))
}

/// How far goods that are not a workshop's own may fill one building: its repairs, and a workshop's month of materials.
pub(super) struct Limits {
    repair: Vec<u64>,
    month: Option<WorkshopMonth>,
}

impl Limits {
    pub(super) fn new(
        rules: &Rules,
        place: &PlaceState,
        view: &PlaceState,
        receiver: usize,
        prices: &[u64],
        wants: &[u64],
    ) -> Result<Self, DataError> {
        let building = &view.buildings[receiver];
        let repairs = crate::supply::repairs_first(
            rules,
            building,
            &place.buildings[receiver],
            view.supply_year,
            prices,
        )?;
        let repair = repairs
            .wants
            .iter()
            .zip(wants)
            .map(|(&lacks, &want)| lacks.min(want))
            .collect();
        // Stock that serves repairs cannot serve the month as well. The month counts no opened material, so only whole units are shared.
        let for_work = building
            .stock
            .iter()
            .zip(&repairs.protected)
            .map(|(held, repairs)| held - repairs)
            .collect::<Vec<_>>();
        let month = crate::is_craft_workshop(&building.kind)
            .then(|| {
                crate::supply::reserve::workshop_month(
                    rules,
                    building,
                    view.supply_year,
                    prices,
                    &for_work,
                )
            })
            .transpose()?;
        Ok(Self { repair, month })
    }

    /// Leaves out what a hearth could burn where it is for repairs: the evening would only take it home (CK-659).
    pub(super) fn leave_out_fuel_for_repairs(&mut self, rules: &Rules) {
        for (units, good) in self.repair.iter_mut().zip(&rules.goods) {
            if good.category_supplied("fuel", 1) > 0 {
                *units = 0;
            }
        }
    }

    pub(super) fn room(&self, good: usize) -> Result<u64, DataError> {
        let month = match &self.month {
            Some(month) => month.room(good)?,
            None => 0,
        };
        Ok(self.repair[good].saturating_add(month))
    }

    /// Repairs are filled before work.
    pub(super) fn count(&mut self, good: usize, units: u64) {
        let repaired = units.min(self.repair[good]);
        self.repair[good] -= repaired;
        if let Some(month) = &mut self.month {
            month.fill(good, units - repaired);
        }
    }
}

/// Moves up to `offered` units with their age, as far as the receiver has room, and returns how many moved.
#[expect(
    clippy::too_many_arguments,
    reason = "A delivery names its place, holds, owner, source, receiver and goods."
)]
fn deliver(
    rules: &Rules,
    place: &mut PlaceState,
    locks: &PlaceEstateLocks,
    source: Source,
    pop: usize,
    receiver: usize,
    good: usize,
    offered: u64,
) -> Result<u64, DataError> {
    let key = u32::try_from(good)
        .map_err(|_| missing_data("supply.own".into(), "good index overflow"))?;
    let building = &mut place.buildings[receiver];
    let held = building
        .storehouse_accounts
        .as_ref()
        .map_or(building.stock[good], |accounts| accounts.communal[good]);
    let moved = offered - crate::receive_building(rules, building, good, offered)?;
    if moved == 0 {
        return Ok(0);
    }
    let from = match source {
        Source::Workshop(building) | Source::Building(building) => building + 1,
        Source::Store => 0,
    };
    let exchange = Exchange {
        rules,
        estate_locks: Some(locks),
        house: None,
    };
    let (_, mut age) = exchange.pay_source(place, from, pop, good, moved)?;
    let building = &mut place.buildings[receiver];
    let ages = if building.storehouse_accounts.is_some() {
        &mut building.recipe_state.communal_spoilage
    } else {
        &mut building.recipe_state.stock_spoilage
    };
    age.transfer(ages, key, moved, moved, held, 1)
        .ok_or_else(|| missing_data("supply.own".into(), "invalid delivery age"))?;
    Ok(moved)
}
