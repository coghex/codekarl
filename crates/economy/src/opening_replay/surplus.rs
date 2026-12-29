//! Historic payday receipts and the six-hop surplus route, with proportional ages.

use super::{Receipts, caps::CapTable, error};
use crate::{
    BuildingState, DataError, PlaceState, PopState, ReceiptCaps, Rules, open_to_surplus,
    receive_building_with_caps, receive_pop, receive_storehouse_with_caps, split_with_caps,
    spoilage::Ages, storehouse_physical_stock_checked,
};

/// Stock withdrawn for one recipient, including the age that travels with it.
pub(super) struct Lot {
    good: usize,
    key: u32,
    remaining: u64,
    age: Ages,
}

impl Lot {
    pub(super) fn withdraw(
        rules: &Rules,
        building: &mut BuildingState,
        make: &mut u64,
        good: usize,
        units: u64,
    ) -> Result<Self, DataError> {
        let key = u32::try_from(good).map_err(|_| error("good index exceeds u32"))?;
        let recipe = &mut building.recipe_state;
        let (stock, ages) = if let Some(accounts) = &mut building.storehouse_accounts {
            (&mut accounts.communal, &mut recipe.communal_spoilage)
        } else {
            (&mut building.stock, &mut recipe.stock_spoilage)
        };
        let mut age = Ages::default();
        ages.transfer(&mut age, key, stock[good], units, 0, 1)
            .ok_or_else(|| error("invalid payday withdrawal age"))?;
        stock[good] -= units;
        // Retire old stock before any of the month's make.
        *make = (*make).min(stock[good]);
        if let Some(accounts) = &building.storehouse_accounts {
            building.stock = storehouse_physical_stock_checked(rules, accounts)?;
        }
        Ok(Self {
            good,
            key,
            remaining: units,
            age,
        })
    }

    fn transfer(&mut self, target: &mut Ages, before: u64, received: u64) -> Result<(), DataError> {
        if received > 0 {
            self.age
                .transfer(target, self.key, self.remaining, received, before, 1)
                .ok_or_else(|| error("invalid historical surplus age"))?;
            self.remaining -= received;
        }
        Ok(())
    }

    pub(super) fn receive_pop(
        &mut self,
        rules: &Rules,
        pop: &mut PopState,
    ) -> Result<(), DataError> {
        let before = pop.stock[self.good];
        let left = receive_pop(rules, pop, self.good, self.remaining)?;
        self.transfer(
            &mut pop.consumption.stock_spoilage,
            before,
            self.remaining - left,
        )
    }

    fn receive_building(
        &mut self,
        rules: &Rules,
        building: &mut BuildingState,
        offer: u64,
        caps: &impl ReceiptCaps,
    ) -> Result<(), DataError> {
        let before = building
            .storehouse_accounts
            .as_ref()
            .map_or(building.stock[self.good], |a| a.communal[self.good]);
        let left = receive_building_with_caps(rules, building, self.good, offer, caps)?;
        let ages = if building.storehouse_accounts.is_some() {
            &mut building.recipe_state.communal_spoilage
        } else {
            &mut building.recipe_state.stock_spoilage
        };
        self.transfer(ages, before, offer - left)
    }

    fn receive_account(
        &mut self,
        rules: &Rules,
        building: &mut BuildingState,
        giver: usize,
        caps: &impl ReceiptCaps,
    ) -> Result<(), DataError> {
        let before = building
            .storehouse_accounts
            .as_ref()
            .and_then(|accounts| accounts.pops.get(giver))
            .and_then(|stock| stock.get(self.good))
            .copied()
            .ok_or_else(|| error("missing historical surplus account"))?;
        let left = receive_storehouse_with_caps(
            rules,
            building,
            Some(giver),
            self.good,
            self.remaining,
            caps,
        )?;
        if left < self.remaining {
            let owner = u32::try_from(giver).map_err(|_| error("pop index exceeds u32"))?;
            let ages = building
                .recipe_state
                .account_spoilage
                .entry(owner)
                .or_default();
            self.transfer(ages, before, self.remaining - left)?;
            if ages.is_empty() {
                building.recipe_state.account_spoilage.remove(&owner);
            }
        }
        Ok(())
    }

    fn split_buildings(
        &mut self,
        rules: &Rules,
        buildings: &mut [BuildingState],
        weighted: &[(usize, u64)],
        table: &CapTable,
    ) -> Result<(), DataError> {
        let weights = weighted
            .iter()
            .map(|&(_, weight)| weight)
            .collect::<Vec<_>>();
        let caps = weighted
            .iter()
            .map(|&(index, _)| {
                let mut projected = buildings[index].clone();
                let offered = open_to_surplus(rules, &projected, self.good, self.remaining)?;
                let left = receive_building_with_caps(
                    rules,
                    &mut projected,
                    self.good,
                    offered,
                    &table.at(index),
                )?;
                Ok(offered - left)
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let shares = split_with_caps(self.remaining, &weights, &caps).map_err(error)?;
        for (&(index, _), share) in weighted.iter().zip(shares) {
            self.receive_building(rules, &mut buildings[index], share, &table.at(index))?;
        }
        Ok(())
    }

    /// Ownership is the read-only snapshot shared by all payments this month. The building that paid takes part like any other: the lot
    /// is out of its store by now, and what comes back is a receipt and not make (CK-709).
    pub(super) fn route(
        mut self,
        rules: &Rules,
        place: &mut PlaceState,
        owners: &[Vec<u64>],
        giver: usize,
        receipts: &Receipts,
    ) -> Result<u64, DataError> {
        if self.remaining == 0 {
            return Ok(0);
        }
        if let Some(index) = place
            .buildings
            .iter()
            .position(|b| b.storehouse_accounts.is_some())
        {
            self.receive_account(
                rules,
                &mut place.buildings[index],
                giver,
                &receipts.caps.at(index),
            )?;
        }
        let owns = owners.iter().any(|shares| shares[giver] > 0);
        let mut tried = vec![false; place.buildings.len()];
        if self.remaining > 0 {
            let weighted = place
                .buildings
                .iter()
                .enumerate()
                .filter_map(|(index, building)| {
                    if building.storage.is_some() {
                        return None;
                    }
                    let weight = if owns {
                        owners[index][giver]
                    } else {
                        building
                            .employment
                            .get(giver)
                            .map_or(0, |entry| entry.workers)
                    };
                    if weight == 0 {
                        return None;
                    }
                    tried[index] = true;
                    Some((index, weight))
                })
                .collect::<Vec<_>>();
            self.split_buildings(rules, &mut place.buildings, &weighted, &receipts.caps)?;
        }
        if owns && self.remaining > 0 {
            let mut storage = place
                .buildings
                .iter()
                .enumerate()
                .filter_map(|(index, b)| {
                    (b.storage.is_some() && owners[index][giver] > 0).then_some((
                        b.kind != "granary",
                        std::cmp::Reverse(owners[index][giver]),
                        index,
                    ))
                })
                .collect::<Vec<_>>();
            storage.sort_unstable();
            for (_, _, index) in storage {
                self.receive_building(
                    rules,
                    &mut place.buildings[index],
                    self.remaining,
                    &receipts.caps.at(index),
                )?;
                if self.remaining == 0 {
                    return Ok(0);
                }
            }
        }
        if self.remaining > 0 {
            let church = place
                .buildings
                .iter()
                .enumerate()
                .filter_map(|(index, b)| {
                    (!tried[index]
                        && b.storage.is_none()
                        && b.levels > 0
                        && rules
                            .buildings
                            .iter()
                            .any(|def| def.id == b.kind && def.church))
                    .then_some((index, u64::from(b.levels)))
                })
                .collect::<Vec<_>>();
            self.split_buildings(rules, &mut place.buildings, &church, &receipts.caps)?;
        }
        if self.remaining > 0 {
            // Payday has no same-day receipts yet. Use the daily route's historical
            // alms computation rather than the live pantry and last-food-burn fields.
            for index in receipts.historical_alms_order(rules, place)? {
                if index != giver {
                    self.receive_pop(rules, &mut place.pops[index])?;
                }
                if self.remaining == 0 {
                    break;
                }
            }
        }
        Ok(self.remaining)
    }
}
