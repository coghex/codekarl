//! Historic payday receipts and their surplus route, with proportional ages.

use super::{Receipts, error};
use crate::{
    BuildingState, DataError, PlaceState, PopState, Reach, ReceiptCaps, Route, Rules, Surplus,
    building_room, open_to_surplus, place_surplus, receive_building_with_caps, receive_pop,
    receive_storehouse_with_caps, spoilage::Ages, storehouse_physical_stock_checked,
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
        let before = building.stock[self.good];
        let left = receive_building_with_caps(rules, building, self.good, offer, caps)?;
        self.transfer(
            &mut building.recipe_state.stock_spoilage,
            before,
            offer - left,
        )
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

    /// Place what the pop's store did not take, and return the units lost. Ownership is the read-only snapshot shared by all
    /// payments this month. The building that paid takes part like any other: the lot is out of its store by now, and what comes back
    /// is a receipt and not make (CK-709).
    pub(super) fn route(
        self,
        rules: &Rules,
        place: &mut PlaceState,
        owners: &[Vec<u64>],
        giver: usize,
        receipts: &Receipts,
    ) -> Result<u64, DataError> {
        let mut goods = PaydaySurplus {
            lot: self,
            rules,
            place,
            receipts,
        };
        place_surplus(
            &mut goods,
            &Route {
                giver,
                shares: owners,
                left_out: None,
                no_alms: &[],
                accounts: true,
                reach: Reach::Alms,
            },
        )?;
        Ok(goods.lot.remaining)
    }
}

/// A payday lot on its way through the place of the replayed year.
struct PaydaySurplus<'a> {
    lot: Lot,
    rules: &'a Rules,
    place: &'a mut PlaceState,
    receipts: &'a Receipts,
}

impl Surplus for PaydaySurplus<'_> {
    fn rules(&self) -> &Rules {
        self.rules
    }

    fn buildings(&self) -> &[BuildingState] {
        &self.place.buildings
    }

    fn good(&self) -> usize {
        self.lot.good
    }

    fn left(&self) -> u64 {
        self.lot.remaining
    }

    fn room(&self, index: usize) -> Result<u64, DataError> {
        let building = &self.place.buildings[index];
        let (good, left) = (self.lot.good, self.lot.remaining);
        let offered = open_to_surplus(self.rules, building, &building.stock, good, left)?;
        building_room(
            self.rules,
            building,
            good,
            offered,
            &self.receipts.caps.at(index),
        )
    }

    fn give_building(&mut self, index: usize, offered: u64) -> Result<(), DataError> {
        self.lot.receive_building(
            self.rules,
            &mut self.place.buildings[index],
            offered,
            &self.receipts.caps.at(index),
        )
    }

    fn give_account(&mut self, index: usize, pop: usize) -> Result<(), DataError> {
        if self.lot.remaining == 0 {
            return Ok(());
        }
        self.lot.receive_account(
            self.rules,
            &mut self.place.buildings[index],
            pop,
            &self.receipts.caps.at(index),
        )
    }

    fn give_pop(&mut self, index: usize) -> Result<(), DataError> {
        self.lot
            .receive_pop(self.rules, &mut self.place.pops[index])
    }

    // Payday has no same-day receipts yet. The order uses the historical food and burn, not the live pantry fields.
    fn alms_order(&self) -> Result<Vec<usize>, DataError> {
        self.receipts.historical_alms_order(self.rules, self.place)
    }
}
