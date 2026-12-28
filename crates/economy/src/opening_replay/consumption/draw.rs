//! Common household withdrawal order, age movement and old-stock-first make.
use super::super::{Holding, PlaceLedger, add, make::MonthMake, pans};
use super::{error, people};
use crate::{
    BuildingState, DataError, OwnerTurn, PlaceState, Rules, TurnPool, debit_storehouse,
    largest_remainder, needs_draw_order, owner_shares_readonly, pop_store_accepts,
    spoilage::{self, Ages},
};

#[derive(Clone, Copy)]
pub(in crate::opening_replay) enum Order {
    Food,
    PersonalAccountOwned,
    Fuel,
    Owned,
    Personal,
}

pub(in crate::opening_replay) struct DayDraw<'a> {
    pub(in crate::opening_replay) rules: &'a Rules,
    pub(in crate::opening_replay) place: &'a mut PlaceState,
    pub(in crate::opening_replay) make: &'a mut MonthMake,
    pub(in crate::opening_replay) ledger: &'a mut PlaceLedger,
    pub(in crate::opening_replay) consumed: Vec<Vec<u64>>,
    pub(in crate::opening_replay) prices: Vec<u64>,
    owners: Vec<Vec<u64>>,
    allowances: Vec<Vec<u64>>,
    buildings: Vec<usize>,
    storehouse: Option<usize>,
    /// The buildings with salt pans, without them.
    bare: Vec<(usize, BuildingState)>,
    protected: Vec<Vec<u64>>,
    dirty: bool,
    turn: OwnerTurn<'static>,
}

impl<'a> DayDraw<'a> {
    pub(in crate::opening_replay) fn new(
        rules: &'a Rules,
        place: &'a mut PlaceState,
        make: &'a mut MonthMake,
        ledger: &'a mut PlaceLedger,
    ) -> Result<Self, DataError> {
        let goods = rules.goods.len();
        let prices = rules
            .goods
            .iter()
            .map(|good| {
                good.base_price
                    .checked_mul(1000)
                    .ok_or_else(|| error("historical base price overflow"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let owners = (0..place.buildings.len())
            .map(|index| owner_shares_readonly(place, index).map(|(shares, _)| shares))
            .collect::<Result<Vec<_>, _>>()?;
        let buildings = needs_draw_order(&place.buildings);
        let storehouse = place
            .buildings
            .iter()
            .position(|b| !b.abandoned && b.storehouse_accounts.is_some());
        let mut allowances = vec![vec![0; goods]; place.pops.len()];
        if let Some(b) = storehouse
            && owners[b].iter().any(|&share| share > 0)
        {
            let accounts = place.buildings[b]
                .storehouse_accounts
                .as_ref()
                .ok_or_else(|| error("historical accounts missing"))?;
            for (g, &stock) in accounts.communal.iter().enumerate() {
                for (pop, award) in largest_remainder(stock, &owners[b])
                    .map_err(error)?
                    .into_iter()
                    .enumerate()
                {
                    allowances[pop][g] = award;
                }
            }
        }
        let consumed = vec![vec![0; goods]; place.pops.len()];
        let bare = pans::bare_buildings(rules, place)?;
        Ok(Self {
            rules,
            place,
            make,
            ledger,
            consumed,
            prices,
            owners,
            allowances,
            buildings,
            storehouse,
            bare,
            protected: Vec::new(),
            dirty: true,
            turn: OwnerTurn::outside(),
        })
    }

    /// Starts a household's turn in one of the day's four passes, with nothing taken in it yet (CK-744).
    pub(in crate::opening_replay) fn begin_turn(&mut self, pop: usize) {
        self.turn = OwnerTurn::of(pop, &[]);
    }

    /// The live annual plan is distinct from the thirty-day replay ledger.
    /// Reuse the last plan until an ordinary building's stock changes. Of a home fuel a building protects what it would without
    /// its pans (CK-697).
    fn refresh_protection(&mut self) -> Result<(), DataError> {
        if self.dirty {
            self.protected =
                pans::kept_from_hearth(self.rules, self.place, &self.prices, &self.bare)?;
            self.dirty = false;
        }
        Ok(())
    }

    pub(in crate::opening_replay) fn sources(
        &mut self,
        pop: usize,
        order: Order,
    ) -> Result<Vec<Holding>, DataError> {
        let mut sources = Vec::new();
        if !matches!(order, Order::Owned) {
            sources.push(Holding::Pop(pop));
        }
        if matches!(order, Order::Personal) {
            return Ok(sources);
        }
        if matches!(order, Order::Food | Order::PersonalAccountOwned)
            && let Some(b) = self.storehouse
        {
            sources.push(Holding::PopAccount { building: b, pop });
        }
        self.refresh_protection()?;
        for &b in &self.buildings {
            if self.place.buildings[b].abandoned || self.owners[b][pop] == 0 {
                continue;
            }
            if self.place.buildings[b].storehouse_accounts.is_some() {
                if !matches!(order, Order::Food) && Some(b) == self.storehouse {
                    sources.push(Holding::Communal(b));
                }
            } else {
                sources.push(Holding::Building(b));
            }
        }
        if matches!(order, Order::Food)
            && let Some(b) = self.storehouse
            && self.owners[b][pop] > 0
        {
            sources.push(Holding::Communal(b));
        }
        Ok(sources)
    }

    pub(in crate::opening_replay) fn available(
        &self,
        pop: usize,
        source: Holding,
        g: usize,
    ) -> u64 {
        match source {
            Holding::Pop(p) => self.place.pops[p].stock[g],
            Holding::PopAccount { building, pop } => self.place.buildings[building]
                .storehouse_accounts
                .as_ref()
                .map_or(0, |accounts| accounts.pops[pop][g]),
            Holding::Building(b) => {
                let free = self.place.buildings[b].stock[g].saturating_sub(self.protected[b][g]);
                self.turn.most(&self.owners[b], b, TurnPool::Free(g), free)
            }
            Holding::Communal(b) => self.place.buildings[b]
                .storehouse_accounts
                .as_ref()
                .map_or(0, |accounts| accounts.communal[g])
                .saturating_sub(self.protected[b][g])
                .min(self.allowances[pop][g]),
        }
    }

    /// Physical withdrawal without a purpose charge; age is returned so it
    /// can travel to another holding or be retired with the withdrawn stock.
    pub(in crate::opening_replay) fn withdraw(
        &mut self,
        source: Holding,
        g: usize,
        units: u64,
    ) -> Result<u128, DataError> {
        if units == 0 {
            return Ok(0);
        }
        let key = u32::try_from(g).map_err(|_| error("historical good index overflow"))?;
        match source {
            Holding::Pop(p) => {
                let pop = &mut self.place.pops[p];
                retire(
                    &mut pop.stock[g],
                    &mut pop.consumption.stock_spoilage,
                    key,
                    units,
                )
            }
            Holding::Building(b) => {
                let building = &mut self.place.buildings[b];
                let age = retire(
                    &mut building.stock[g],
                    &mut building.recipe_state.stock_spoilage,
                    key,
                    units,
                )?;
                self.make.kept[b][g] = self.make.kept[b][g].min(building.stock[g]);
                self.dirty = true;
                Ok(age)
            }
            Holding::Communal(b) => {
                let building = &mut self.place.buildings[b];
                let mut stock = building
                    .storehouse_accounts
                    .as_ref()
                    .ok_or_else(|| error("historical communal account missing"))?
                    .communal[g];
                let age = retire(
                    &mut stock,
                    &mut building.recipe_state.communal_spoilage,
                    key,
                    units,
                )?;
                debit_storehouse(building, None, g, units)?;
                self.make.kept[b][g] = self.make.kept[b][g].min(stock);
                Ok(age)
            }
            Holding::PopAccount { building, pop } => {
                let building = &mut self.place.buildings[building];
                let mut stock = building
                    .storehouse_accounts
                    .as_ref()
                    .ok_or_else(|| error("historical personal account missing"))?
                    .pops[pop][g];
                let p = u32::try_from(pop).map_err(|_| error("historical pop index overflow"))?;
                let ages = building.recipe_state.account_spoilage.entry(p).or_default();
                let age = retire(&mut stock, ages, key, units)?;
                if ages.is_empty() {
                    building.recipe_state.account_spoilage.remove(&p);
                }
                debit_storehouse(building, Some(pop), g, units)?;
                Ok(age)
            }
        }
    }

    /// Counts a household's own withdrawal against its part of what it holds with others.
    fn debit_part(&mut self, pop: usize, source: Holding, g: usize, units: u64) {
        match source {
            Holding::Communal(_) => self.allowances[pop][g] -= units,
            Holding::Building(b) => self.turn.took(b, TurnPool::Free(g), units),
            Holding::Pop(_) | Holding::PopAccount { .. } => {}
        }
    }

    pub(in crate::opening_replay) fn consume(
        &mut self,
        pop: usize,
        source: Holding,
        g: usize,
        units: u64,
    ) -> Result<u128, DataError> {
        let age = self.withdraw(source, g, units)?;
        self.debit_part(pop, source, g, units);
        add(&mut self.ledger.household_opened[g], units)?;
        add(&mut self.consumed[pop][g], units)?;
        Ok(age)
    }

    /// Open whole goods, in source then member order, until a meter is met.
    pub(in crate::opening_replay) fn open_into(
        &mut self,
        pop: usize,
        order: Order,
        ranking: &[(usize, u128)],
        balance: &mut u128,
        target: u128,
    ) -> Result<(), DataError> {
        if *balance >= target {
            return Ok(());
        }
        for source in self.sources(pop, order)? {
            for &(g, supply) in ranking {
                let mut available = self.available(pop, source, g);
                while available > 0 && *balance < target {
                    self.consume(pop, source, g, 1)?;
                    *balance = balance
                        .checked_add(supply)
                        .ok_or_else(|| error("historical household balance overflow"))?;
                    available -= 1;
                }
                if *balance >= target {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    pub(in crate::opening_replay) fn consume_units(
        &mut self,
        pop: usize,
        order: Order,
        g: usize,
        mut due: u64,
    ) -> Result<(), DataError> {
        for source in self.sources(pop, order)? {
            let units = self.available(pop, source, g).min(due);
            self.consume(pop, source, g, units)?;
            due -= units;
            if due == 0 {
                break;
            }
        }
        Ok(())
    }

    /// A clothing redraw moves stock, not consumption; the source age travels
    /// to the pop's own stock and any communal allowance is charged once.
    pub(in crate::opening_replay) fn redraw(
        &mut self,
        pop: usize,
        source: Holding,
        g: usize,
        offered: u64,
    ) -> Result<u64, DataError> {
        let local = &self.place.pops[pop];
        let units = pop_store_accepts(
            self.rules,
            people(self.place, pop)?,
            &local.stock,
            g,
            offered,
        )?;
        if units == 0 {
            return Ok(0);
        }
        let key = u32::try_from(g).map_err(|_| error("historical good index overflow"))?;
        let age = self.withdraw(source, g, units)?;
        self.debit_part(pop, source, g, units);
        let local = &mut self.place.pops[pop];
        let (_, after) = spoilage::transfer_remainders(
            (units, age),
            (local.stock[g], local.consumption.stock_spoilage.get(key)),
            units,
            1,
        )
        .ok_or_else(|| error("historical clothing transfer age overflow"))?;
        add(&mut local.stock[g], units)?;
        local.consumption.stock_spoilage.set(key, after);
        Ok(units)
    }
}

fn retire(stock: &mut u64, ages: &mut Ages, key: u32, units: u64) -> Result<u128, DataError> {
    let age = ages.get(key);
    let moved = spoilage::moved_remainder(*stock, age, units)
        .ok_or_else(|| error("invalid historical withdrawal age or stock"))?;
    *stock -= units;
    ages.set(key, age - moved);
    Ok(moved)
}
