//! Same-day receipts are isolated from physical stock until the day's commit.

use std::rc::Rc;

use super::{Households, add, add_stock, caps::CapTable, make::MonthMake};
use crate::{
    BuildingState, DataError, PlaceState, ReceiptCaps, Rules, alms_order, receive_pop,
    stock_receipts::{ProjectedStock, storehouse_stock_with_communal},
    storehouse_physical_stock_checked,
};

#[derive(Clone, Debug)]
pub(super) struct Receipts {
    pub(super) today_own_make: Vec<Vec<u64>>,
    /// Everything made today, whether its building keeps it or it goes on.
    pub(super) today_made: Vec<Vec<u64>>,
    building_other: Vec<Vec<u64>>,
    pub(super) pop_other: Vec<Vec<u64>>,
    historical_food: Vec<Vec<u64>>,
    pub(super) caps: Rc<CapTable>,
}

// Equality describes the books. Filling a shared cap table changes no receipt.
impl PartialEq for Receipts {
    fn eq(&self, other: &Self) -> bool {
        self.today_own_make == other.today_own_make
            && self.today_made == other.today_made
            && self.building_other == other.building_other
            && self.pop_other == other.pop_other
            && self.historical_food == other.historical_food
    }
}

impl Eq for Receipts {}

impl Receipts {
    #[cfg(test)]
    pub(super) fn new(rules: &Rules, place: &PlaceState) -> Self {
        Self::new_with_caps(rules, place, Rc::default())
    }

    fn new_with_caps(rules: &Rules, place: &PlaceState, caps: Rc<CapTable>) -> Self {
        let empty = vec![0; rules.goods.len()];
        Self {
            today_own_make: vec![empty.clone(); place.buildings.len()],
            today_made: vec![empty.clone(); place.buildings.len()],
            building_other: vec![empty.clone(); place.buildings.len()],
            pop_other: vec![empty.clone(); place.pops.len()],
            historical_food: vec![empty; place.pops.len()],
            caps,
        }
    }

    #[cfg(test)]
    pub(super) fn with_food(rules: &Rules, place: &PlaceState, households: &Households) -> Self {
        Self::with_food_and_caps(rules, place, households, Rc::default())
    }

    pub(super) fn with_food_and_caps(
        rules: &Rules,
        place: &PlaceState,
        households: &Households,
        caps: Rc<CapTable>,
    ) -> Self {
        let mut receipts = Self::new_with_caps(rules, place, caps);
        receipts.historical_food = households.food_rows();
        receipts
    }

    pub(super) fn building_projection(
        &self,
        rules: &Rules,
        place: &PlaceState,
        index: usize,
    ) -> Result<BuildingState, DataError> {
        let mut building = place.buildings[index].clone();
        if let Some(accounts) = &mut building.storehouse_accounts {
            add_stock(&mut accounts.communal, &self.today_own_make[index])?;
            add_stock(&mut accounts.communal, &self.building_other[index])?;
            building.stock = storehouse_physical_stock_checked(rules, accounts)?;
        } else {
            add_stock(&mut building.stock, &self.today_own_make[index])?;
            add_stock(&mut building.stock, &self.building_other[index])?;
        }
        // The live receipt helper marks its own make on this projection only.
        building.monthly_make.clear();
        Ok(building)
    }

    pub(super) fn projected_stock(
        &self,
        rules: &Rules,
        place: &PlaceState,
        index: usize,
    ) -> Result<ProjectedStock, DataError> {
        let building = &place.buildings[index];
        if let Some(accounts) = &building.storehouse_accounts {
            let mut communal = accounts.communal.clone();
            add_stock(&mut communal, &self.today_own_make[index])?;
            add_stock(&mut communal, &self.building_other[index])?;
            Ok(ProjectedStock {
                stock: storehouse_stock_with_communal(rules, accounts, &communal)?,
                communal: Some(communal),
            })
        } else {
            let mut stock = building.stock.clone();
            add_stock(&mut stock, &self.today_own_make[index])?;
            add_stock(&mut stock, &self.building_other[index])?;
            Ok(ProjectedStock {
                stock,
                communal: None,
            })
        }
    }

    pub(super) fn historical_alms_order(
        &self,
        rules: &Rules,
        place: &PlaceState,
    ) -> Result<Vec<usize>, DataError> {
        let mut pops = place.pops.clone();
        for (index, pop) in pops.iter_mut().enumerate() {
            add_stock(&mut pop.stock, &self.pop_other[index])?;
            pop.consumption
                .pantry_kcal
                .clone_from(&self.historical_food[index]);
            pop.consumption.last_food_burn = if pop.kind == "labourer" {
                0
            } else {
                super::consumption::daily_kcal(rules, place, index)?
            };
        }
        let storehouse = place
            .buildings
            .iter()
            .find(|b| b.storehouse_accounts.is_some());
        alms_order(rules, &pops, storehouse)
    }

    fn source_received(
        &self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
        offered: u64,
    ) -> Result<u64, DataError> {
        self.projected_stock(rules, place, source)?
            .own_make_accepts(
                rules,
                &place.buildings[source],
                good,
                offered,
                &self.caps.at(source),
            )
    }

    fn downstream_received(
        &self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        index: usize,
        good: usize,
        offered: u64,
    ) -> Result<u64, DataError> {
        let target = downstream_target_with_caps(
            rules,
            source,
            index,
            &place.buildings[index],
            good,
            &self.caps.at(index),
        )?;
        if target == 0 {
            return Ok(0);
        }
        let projected = self.projected_stock(rules, place, index)?;
        let offer = offered.min(target.saturating_sub(projected.stock[good]));
        projected.building_accepts(
            rules,
            &place.buildings[index],
            good,
            offer,
            &self.caps.at(index),
        )
    }

    /// Room in the source's own store, with today's receipts already booked.
    pub(super) fn source_room(
        &self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
    ) -> Result<u64, DataError> {
        self.source_received(rules, place, source, good, u64::MAX)
    }

    /// Room in the source and its eligible downstream receivers, measured on
    /// the same post-withdrawal snapshot with today's receipts already booked.
    #[cfg(test)]
    pub(super) fn operational_room(
        &self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
    ) -> Result<u128, DataError> {
        let mut room = u128::from(self.source_received(rules, place, source, good, u64::MAX)?);
        for index in 0..place.buildings.len() {
            room += u128::from(self.downstream_received(
                rules,
                place,
                source,
                index,
                good,
                u64::MAX,
            )?);
        }
        Ok(room)
    }

    /// The first two hops of the daily route, updating the receipts before
    /// another output can compete for the same room. Return the undelivered part.
    pub(super) fn route_operational(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
        amount: u64,
    ) -> Result<u64, DataError> {
        let accepted = self.source_received(rules, place, source, good, amount)?;
        add(&mut self.today_own_make[source][good], accepted)?;
        let mut remaining = amount - accepted;
        if remaining == 0 {
            return Ok(0);
        }

        // Measure each receiver on the same snapshot, including today's receipts.
        let mut rooms = Vec::new();
        let mut total = 0_u128;
        for index in 0..place.buildings.len() {
            let room = self.downstream_received(rules, place, source, index, good, u64::MAX)?;
            if room > 0 {
                rooms.push((index, room));
                total += u128::from(room);
            }
        }
        if u128::from(remaining) >= total {
            for (index, room) in rooms {
                add(&mut self.building_other[index][good], room)?;
                remaining -= room;
            }
            return Ok(remaining);
        }

        // Share the shortage anew after each pass that fills a receiver. If
        // fewer units remain than receivers, give one each in building order.
        while remaining > 0 {
            let share = (remaining / rooms.len() as u64).max(1);
            for (index, room) in &mut rooms {
                let accepted = (*room).min(share).min(remaining);
                add(&mut self.building_other[*index][good], accepted)?;
                *room -= accepted;
                remaining -= accepted;
            }
            rooms.retain(|(_, room)| *room > 0);
        }
        Ok(0)
    }

    pub(super) fn route(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
        amount: u64,
    ) -> Result<u64, DataError> {
        add(&mut self.today_made[source][good], amount)?;
        let mut remaining = self.route_operational(rules, place, source, good, amount)?;
        if remaining > 0 {
            for index in self.historical_alms_order(rules, place)? {
                if remaining == 0 {
                    break;
                }
                let mut pop = place.pops[index].clone();
                add_stock(&mut pop.stock, &self.pop_other[index])?;
                let leftover = receive_pop(rules, &mut pop, good, remaining)?;
                add(&mut self.pop_other[index][good], remaining - leftover)?;
                remaining = leftover;
            }
        }
        if remaining > 0
            && let Some(index) = place
                .buildings
                .iter()
                .position(|b| b.storehouse_accounts.is_some())
        {
            let accepted = self
                .projected_stock(rules, place, index)?
                .storehouse_accepts(
                    rules,
                    &place.buildings[index],
                    None,
                    good,
                    remaining,
                    &self.caps.at(index),
                )?;
            add(&mut self.building_other[index][good], accepted)?;
            remaining -= accepted;
        }
        Ok(remaining)
    }

    pub(super) fn commit(
        self,
        rules: &Rules,
        place: &mut PlaceState,
        monthly_make: &mut MonthMake,
    ) -> Result<(), DataError> {
        // Prepare every holding before committing any of them, so a failed
        // checked addition cannot leave a partially committed day's receipts.
        let buildings = (0..place.buildings.len())
            .map(|index| self.building_projection(rules, place, index))
            .collect::<Result<Vec<_>, _>>()?;
        let pops = place
            .pops
            .iter()
            .zip(&self.pop_other)
            .map(|(pop, other)| {
                let mut stock = pop.stock.clone();
                add_stock(&mut stock, other)?;
                Ok(stock)
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        monthly_make.commit(&self.today_own_make, &self.today_made)?;
        for (building, projected) in place.buildings.iter_mut().zip(buildings) {
            building.stock = projected.stock;
            building.storehouse_accounts = projected.storehouse_accounts;
        }
        for (pop, stock) in place.pops.iter_mut().zip(pops) {
            pop.stock = stock;
        }
        Ok(())
    }
}

/// The same operational-consumer predicate is used for historical protection
/// and for output routing.
#[cfg(test)]
pub(super) fn downstream_target(
    rules: &Rules,
    source: usize,
    index: usize,
    building: &BuildingState,
    good: usize,
) -> Result<u64, DataError> {
    downstream_target_with_caps(rules, source, index, building, good, &crate::LiveCaps)
}

fn downstream_target_with_caps(
    rules: &Rules,
    source: usize,
    index: usize,
    building: &BuildingState,
    good: usize,
    caps: &impl ReceiptCaps,
) -> Result<u64, DataError> {
    if source == index
        || building.abandoned
        || building.storehouse_accounts.is_some()
        || building.storage.is_some()
    {
        return Ok(0);
    }
    caps.target(rules, building, good)
}
