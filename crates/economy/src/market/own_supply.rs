//! Owners supply their own buildings each noon, before the market opens (CK-658).

use std::cmp::Reverse;

use super::{
    BuildingParts, DataError, Exchange, PlaceEstateLocks, PlaceState, Rules, missing_data,
};
use crate::supply::StockPlan;
use crate::supply::reserve::WorkshopMonth;

#[cfg(test)]
mod tests;

/// Moves the goods owners have in one of their buildings, or at home, to what another of their buildings in the place wants.
///
/// Returns each owner's part of the buildings' spare goods, less what it sent and what its workshops keep for one another. The market
/// goes on with the same record, so a part is never divided again that noon and goods that arrived here are in nobody's part.
pub(super) fn supply_own_buildings(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    locks: &PlaceEstateLocks,
) -> Result<BuildingParts, DataError> {
    let mut supply = OwnSupply::new(rules, place, prices, locks)?;
    supply.share_materials(place)?;
    supply.walk(place)?;
    supply.keep_for_workshops()
}

/// One noon's own supply, with one running count for each receiving building.
struct OwnSupply<'a> {
    rules: &'a Rules,
    prices: &'a [u64],
    locks: &'a PlaceEstateLocks,
    /// The place as the noon began, less what estates hold.
    view: PlaceState,
    parts: BuildingParts,
    workshops: Vec<bool>,
    /// Each building's plan. Its wants are lowered copy-on-write when a transfer arrives.
    plans: Vec<Option<std::sync::Arc<StockPlan>>>,
    /// Each building's owners by household, or nothing where it has no plan.
    shares: Vec<Vec<u64>>,
    /// Made when a building is first offered something, before anything arrives, and lowered by what arrives.
    limits: Vec<Option<Limits>>,
}

impl<'a> OwnSupply<'a> {
    fn new(
        rules: &'a Rules,
        place: &PlaceState,
        prices: &'a [u64],
        locks: &'a PlaceEstateLocks,
    ) -> Result<Self, DataError> {
        let locked_view = if locks.is_empty() {
            None
        } else {
            Some(
                locks
                    .supply_view(place, rules)
                    .ok_or_else(|| missing_data("supply.own".into(), "invalid estate locks"))?,
            )
        };
        let supply_ref = locked_view.as_ref().unwrap_or(place);
        let parts = BuildingParts::whole(rules, place, supply_ref, prices, 0, locks)?;
        let plans = (0..place.buildings.len())
            .map(|index| {
                crate::budget::building_plan_readonly(rules, place, supply_ref, index, prices)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut owners_memo =
            crate::ownership_shares::ReadonlyMemo::new(place.buildings.len(), place.pops.len());
        let shares = plans
            .iter()
            .enumerate()
            .map(|(index, plan)| match plan {
                Some(_) => Ok(crate::ownership_shares::owner_shares_readonly_cached(
                    place,
                    index,
                    &mut owners_memo,
                )?
                .to_vec()),
                None => Ok(Vec::new()),
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let mut view = locked_view.unwrap_or_else(|| place.clone());
        for (index, building) in place.buildings.iter().enumerate() {
            if plans[index].is_none() {
                continue;
            }
            if let Some(communal) = view.buildings[index]
                .storehouse_accounts
                .as_ref()
                .map(|accounts| accounts.communal.clone())
            {
                view.buildings[index].stock = communal;
            }
            crate::supply::credit_repair_reserve(rules, &mut view.buildings[index], building)?;
        }
        Ok(Self {
            rules,
            prices,
            locks,
            view,
            parts,
            workshops: place
                .buildings
                .iter()
                .map(|building| crate::is_craft_workshop(&building.kind))
                .collect(),
            limits: plans.iter().map(|_| None).collect(),
            plans,
            shares,
        })
    }

    /// Divides what an owner's workshop has of a material among the owner's other workshops, by what each can take (CK-687).
    fn share_materials(&mut self, place: &mut PlaceState) -> Result<(), DataError> {
        for source in 0..self.workshops.len() {
            if !self.workshops[source] {
                continue;
            }
            for good in 0..self.rules.goods.len() {
                if self.dug(good) {
                    continue;
                }
                for pop in 0..self.parts.spare[source].len() {
                    if self.parts.spare[source][pop][good] > 0 {
                        self.share_part(place, source, pop, good)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn share_part(
        &mut self,
        place: &mut PlaceState,
        source: usize,
        pop: usize,
        good: usize,
    ) -> Result<(), DataError> {
        let mut receivers = Vec::new();
        for receiver in 0..self.workshops.len() {
            if receiver != source
                && self.workshops[receiver]
                && self.shares[receiver]
                    .get(pop)
                    .is_some_and(|&share| share > 0)
                && self.left(receiver, good) > 0
                && self.limits(place, receiver)?.is_material(good)
            {
                receivers.push(receiver);
            }
        }
        while !receivers.is_empty() {
            let free = self.free(place, Source::Workshop(source), pop, good)?;
            let mut rooms = Vec::with_capacity(receivers.len());
            for &receiver in &receivers {
                let store = crate::stock_receipts::receipt_room(
                    self.rules,
                    &place.buildings[receiver],
                    good,
                )?;
                let room = self.limits(place, receiver)?.room(good)?;
                rooms.push(room.min(store).min(self.left(receiver, good)));
            }
            let all = rooms.iter().map(|&room| u128::from(room)).sum::<u128>();
            if free == 0 || all == 0 {
                break;
            }
            let dealt = match u64::try_from(free) {
                Ok(free) if u128::from(free) < all => crate::largest_remainder(free, &rooms)
                    .map_err(|problem| missing_data("supply.own".into(), problem))?,
                _ => rooms,
            };
            let mut moved = 0;
            for (&receiver, units) in receivers.iter().zip(dealt) {
                if units > 0 {
                    moved +=
                        self.send(place, Source::Workshop(source), pop, receiver, good, units)?;
                }
            }
            if moved == 0 {
                break;
            }
        }
        Ok(())
    }

    /// Fills each building in the order of the list, from the owner with the largest share on.
    fn walk(&mut self, place: &mut PlaceState) -> Result<(), DataError> {
        for receiver in 0..self.plans.len() {
            let shares = &self.shares[receiver];
            let mut owners = (0..shares.len())
                .filter(|&pop| shares[pop] > 0)
                .collect::<Vec<_>>();
            if owners.is_empty() {
                continue;
            }
            owners.sort_by_key(|&pop| (Reverse(shares[pop]), pop));
            let sources = sources(&self.workshops, receiver).collect::<Vec<_>>();
            for good in 0..self.rules.goods.len() {
                for &pop in &owners {
                    if self.left(receiver, good) == 0 {
                        break;
                    }
                    for source in &sources {
                        let source = *source;
                        if self.left(receiver, good) == 0 {
                            break;
                        }
                        let free = self.free(place, source, pop, good)?;
                        if free == 0 {
                            continue;
                        }
                        let most = self.most(place, source, receiver, good)?;
                        let offered = u64::try_from(free).unwrap_or(u64::MAX).min(most);
                        self.send(place, source, pop, receiver, good, offered)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Holds back what the workshops still want of one another, from the parts and the counts as the deliveries left them (CK-712).
    fn keep_for_workshops(self) -> Result<BuildingParts, DataError> {
        let mut parts = self.parts;
        let claims = crate::own_workshops::Claims::new(
            self.rules,
            &self.view,
            self.prices,
            |building, good| parts.has(building, good),
            |receiver| Ok(self.plans[receiver].as_ref().map(|plan| plan.wants.clone())),
        )?;
        parts.cover = claims.keep(&mut parts.spare);
        Ok(parts)
    }

    /// The most a building may take of a good from one source.
    ///
    /// Dug goods are kept by the year, so an owner's part does not pile up where it was dug (CK-680). A workshop has its materials
    /// from its owner's other workshops already.
    fn most(
        &mut self,
        place: &PlaceState,
        source: Source,
        receiver: usize,
        good: usize,
    ) -> Result<u64, DataError> {
        let left = self.left(receiver, good);
        if self.dug(good) {
            return Ok(left);
        }
        let limits = self.limits(place, receiver)?;
        match source {
            Source::Workshop(_) if limits.is_material(good) => Ok(0),
            Source::Workshop(_) => Ok(left),
            Source::Building(_) | Source::Store => Ok(left.min(limits.room(good)?)),
        }
    }

    fn dug(&self, good: usize) -> bool {
        self.rules.dug_goods.iter().any(|dug| dug.good == good)
    }

    fn left(&self, receiver: usize, good: usize) -> u64 {
        self.plans[receiver]
            .as_ref()
            .map_or(0, |plan| plan.wants[good])
    }

    fn limits(&mut self, place: &PlaceState, receiver: usize) -> Result<&mut Limits, DataError> {
        let wants = self.plans[receiver]
            .as_ref()
            .map_or(&[][..], |plan| &plan.wants);
        match &mut self.limits[receiver] {
            Some(limits) => Ok(limits),
            empty => Ok(empty.insert(Limits::new(
                self.rules,
                place,
                &self.view,
                receiver,
                self.prices,
                wants,
            )?)),
        }
    }

    /// What a household can send of a good from one source.
    fn free(
        &self,
        place: &PlaceState,
        source: Source,
        pop: usize,
        good: usize,
    ) -> Result<u128, DataError> {
        let (Source::Workshop(building) | Source::Building(building)) = source else {
            return store_free(self.rules, place, self.locks, pop, good);
        };
        let part = self.parts.spare[building][pop][good];
        Ok(match &self.plans[building] {
            Some(own) if part > 0 && sells_its_upkeep(place, building) => {
                let all = self.parts.spare[building].iter().map(|row| row[good]);
                let kept = u128::from(own.protected[good]);
                part.min(all.sum::<u128>().saturating_sub(kept))
            }
            _ => part,
        })
    }

    /// Delivers up to `offered` units, books them, and lowers the part and the counts by what the receiver took.
    fn send(
        &mut self,
        place: &mut PlaceState,
        source: Source,
        pop: usize,
        receiver: usize,
        good: usize,
        offered: u64,
    ) -> Result<u64, DataError> {
        self.limits(place, receiver)?;
        let moved = deliver(
            self.rules, place, self.locks, source, pop, receiver, good, offered,
        )?;
        if let Source::Workshop(building) | Source::Building(building) = source {
            // Only a workshop's own products count, as if its owner had bought them at the day's price.
            crate::workshop_earnings::income(
                self.rules,
                &mut place.buildings[building],
                good,
                moved,
                self.prices[good],
            )?;
            self.parts.spare[building][pop][good] -= u128::from(moved);
        }
        self.limits(place, receiver)?.count(good, moved);
        if moved > 0
            && let Some(plan) = &mut self.plans[receiver]
        {
            std::sync::Arc::make_mut(plan).wants[good] -= moved;
        }
        Ok(moved)
    }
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

    /// Whether a recipe of the workshop takes the good, however full its month is.
    fn is_material(&self, good: usize) -> bool {
        self.month
            .as_ref()
            .is_some_and(|month| month.materials.contains(&good))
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
