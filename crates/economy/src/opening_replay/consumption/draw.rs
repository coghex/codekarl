//! Common household withdrawal order, age movement and old-stock-first make.
use super::super::{
    Holding, PlaceLedger, add, caps::CapTable, make::MonthMake, pans,
    workers_part::stock as own_stock,
};
use super::{error, people};
use crate::{
    BuildingState, DataError, FreshRights, OwnerTurn, PlaceState, Rules, TurnPool,
    debit_storehouse,
    food_energy::{last_helping::Offers, last_resort::Bushels, plate::Foods},
    largest_remainder, needs_draw_order, owner_shares_readonly, pop_store_accepts,
    spoilage::{self, Ages},
    supply,
};
use std::collections::BTreeMap;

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
    /// The month of light that each church keeps for its services out of what is not protected, by building (CK-801).
    services: BTreeMap<usize, Vec<u64>>,
    dirty: bool,
    year: u16,
    turn: OwnerTurn<'static>,
    /// While the place eats, what each home may still take of the fresh food (CK-793).
    meal: Option<FreshRights>,
    /// The homes that eat at that meal.
    eats: Vec<bool>,
    /// What each home may still take at that meal of the food that keeps which the buildings have set aside for their recipes. It is divided
    /// when a home first asks for it (CK-795).
    recipes: Option<FreshRights>,
    /// The same of all the unmilled grain in the buildings, for a last resort (CK-895).
    grain: Option<FreshRights>,
}

impl<'a> DayDraw<'a> {
    pub(in crate::opening_replay) fn new(
        rules: &'a Rules,
        place: &'a mut PlaceState,
        make: &'a mut MonthMake,
        ledger: &'a mut PlaceLedger,
        year: u16,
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
                let stock = stock - make.part.held(b, g);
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
            services: BTreeMap::new(),
            dirty: true,
            year,
            turn: OwnerTurn::outside(),
            meal: None,
            eats: Vec::new(),
            recipes: None,
            grain: None,
        })
    }

    /// Divides the fresh food that the stores hold free among the homes that eat, as the day's meal begins.
    pub(in crate::opening_replay) fn begin_meal(
        &mut self,
        foods: &Foods,
        eats: &[bool],
    ) -> Result<(), DataError> {
        self.refresh_protection()?;
        let mut rights = FreshRights::new(foods);
        for building in 0..self.place.buildings.len() {
            if self.place.buildings[building].abandoned {
                continue;
            }
            for good in foods.fresh() {
                let units = self.free(building, good);
                rights.divide(building, good, units, &self.eating(building, eats))?;
            }
        }
        self.meal = Some(rights);
        self.eats = eats.to_vec();
        self.recipes = None;
        self.grain = None;
        Ok(())
    }

    /// The keeper has worked: what it put of a fresh food into the stores, by building and good, is divided as at the beginning, and where
    /// a store holds less than the rights still open in it, they are cut to what is there.
    pub(in crate::opening_replay) fn resume_meal(
        &mut self,
        made: &[Vec<u64>],
        eats: &[bool],
    ) -> Result<(), DataError> {
        self.dirty = true;
        self.refresh_protection()?;
        let mut rights = self
            .meal
            .take()
            .ok_or_else(|| error("no historical meal has begun"))?;
        for (building, made) in made.iter().enumerate() {
            for (good, &units) in made.iter().enumerate() {
                if units > 0 && rights.hold(good) {
                    rights.divide(building, good, units, &self.eating(building, eats))?;
                }
            }
        }
        for (building, good) in rights.stores() {
            rights.fit(building, good, self.free(building, good))?;
        }
        self.meal = Some(rights);
        Ok(())
    }

    /// The fresh food that would spoil in the buildings until the next morning, as far as it is free (CK-832).
    pub(in crate::opening_replay) fn would_spoil(
        &mut self,
        foods: &Foods,
    ) -> Result<Offers, DataError> {
        self.refresh_protection()?;
        let caps = CapTable::default();
        let caps = |building| caps.at(building);
        let free = |building, good| Some(self.free(building, good));
        Offers::of(self.rules, self.place, foods, caps, free)
            .ok_or_else(|| error("invalid historical food about to spoil"))
    }

    /// Opens units of that food for the hungry. The building keeps count of them until its next pass of spoilage.
    pub(in crate::opening_replay) fn open_early(
        &mut self,
        building: usize,
        g: usize,
        units: u64,
    ) -> Result<(), DataError> {
        let storehouse = self.place.buildings[building].storehouse_accounts.is_some();
        let source = if storehouse {
            Holding::Communal(building)
        } else {
            Holding::Building(building)
        };
        let age = self.withdraw(source, g, units)?;
        let key = u32::try_from(g).map_err(|_| error("historical good index overflow"))?;
        self.place.buildings[building]
            .recipe_state
            .eaten_early
            .add(key, units, age)
            .ok_or_else(|| error("historical early eating overflow"))?;
        add(&mut self.ledger.household_opened[g], units)
    }

    pub(in crate::opening_replay) fn end_meal(&mut self) {
        self.meal = None;
        self.recipes = None;
        self.grain = None;
    }

    /// The bushels of unmilled grain that the home may open as its last resort, its own first. What its buildings have set aside for their work
    /// is among them, and what is the workers' is not (CK-895).
    pub(in crate::opening_replay) fn grain(
        &mut self,
        pop: usize,
    ) -> Result<Vec<Bushels<Holding>>, DataError> {
        let goods = &self.rules.goods;
        let marked: Vec<_> = (0..goods.len())
            .filter(|&good| goods[good].is_unmilled())
            .collect();
        if self.grain.is_none() {
            let mut rights = FreshRights::of_recipes(goods.len());
            for building in 0..self.place.buildings.len() {
                let shares = self.eating(building, &self.eats);
                if self.place.buildings[building].abandoned || shares.iter().all(|&n| n == 0) {
                    continue;
                }
                for &good in &marked {
                    rights.divide(building, good, self.owned(building, good), &shares)?;
                }
            }
            self.grain = Some(rights);
        }
        let mut sources = vec![Holding::Pop(pop)];
        let accounts = crate::storehouses(&self.place.buildings)
            .filter(|&building| !self.place.buildings[building].abandoned)
            .map(|building| Holding::PopAccount { building, pop });
        sources.extend(accounts);
        let common = |&building: &usize| {
            self.place.buildings[building].storehouse_accounts.is_none()
                || Some(building) == self.storehouse
        };
        let buildings = self.buildings.iter().copied().filter(common);
        sources.extend(buildings.map(|building| {
            if Some(building) == self.storehouse {
                Holding::Communal(building)
            } else {
                Holding::Building(building)
            }
        }));
        let mut found = Vec::new();
        for &good in &marked {
            for &from in &sources {
                let right = |building| {
                    let there = self.owned(building, good);
                    let rights = self.grain.as_ref();
                    rights.map_or(0, |rights| rights.most(pop, building, good, there))
                };
                let (units, building) = match from {
                    Holding::Pop(_) => (self.available(pop, from, good), None),
                    Holding::PopAccount { building, .. } => {
                        (self.available(pop, from, good), Some(building))
                    }
                    Holding::Building(building) => (right(building), Some(building)),
                    Holding::Communal(building) => {
                        let most = self.allowances[pop][good];
                        (right(building).min(most), Some(building))
                    }
                };
                if units == 0 {
                    continue;
                }
                let rate = building.map_or(Ok(goods[good].spoil_ppm), |building| {
                    let building = &self.place.buildings[building];
                    crate::food_plan::rate_in(self.rules, building, good)
                })?;
                found.push(Bushels {
                    from,
                    good,
                    units,
                    rate,
                    claimed: false,
                });
            }
        }
        Ok(found)
    }

    /// Opens units of that grain for the home alone. Returns their age.
    pub(in crate::opening_replay) fn consume_grain(
        &mut self,
        pop: usize,
        from: Holding,
        g: usize,
        units: u64,
    ) -> Result<u128, DataError> {
        if let Holding::Building(building) | Holding::Communal(building) = from
            && let Some(rights) = &mut self.grain
        {
            rights.took(pop, building, g, units);
        }
        if let Holding::Communal(_) = from {
            self.allowances[pop][g] -= units;
        }
        let age = self.withdraw(from, g, units)?;
        add(&mut self.ledger.household_opened[g], units)?;
        add(&mut self.consumed[pop][g], units)?;
        Ok(age)
    }

    /// The units of each food that keeps which the home may still take of what its buildings have set aside for their recipes, by building in
    /// the order in which it draws on them (CK-795). None are the workers'.
    pub(in crate::opening_replay) fn recipe_food(
        &mut self,
        pop: usize,
    ) -> Result<Vec<(usize, Vec<u64>)>, DataError> {
        self.refresh_protection()?;
        if self.recipes.is_none() {
            self.recipes = Some(self.divide_recipe_food()?);
        }
        let Some(rights) = &self.recipes else {
            return Ok(Vec::new());
        };
        let mut rows = BTreeMap::<usize, Vec<u64>>::new();
        for (building, good) in rights.stores() {
            let there = self.owned(building, good);
            let there = there.min(self.protected[building][good]);
            let units = rights.most(pop, building, good, there);
            if units > 0 {
                let empty = || vec![0; self.rules.goods.len()];
                rows.entry(building).or_insert_with(empty)[good] = units;
            }
        }
        let order = self.buildings.iter();
        Ok(order
            .filter_map(|&building| Some((building, rows.remove(&building)?)))
            .collect())
    }

    fn divide_recipe_food(&self) -> Result<FreshRights, DataError> {
        let mut rights = FreshRights::of_recipes(self.rules.goods.len());
        for (building, state) in self.place.buildings.iter().enumerate() {
            if state.abandoned
                || state.storehouse_accounts.is_some()
                || state.level_records.is_empty()
                || !supply::holds_lasting_food(self.rules, &self.protected[building])
            {
                continue;
            }
            let row = supply::recipe_food(self.rules, self.place, state, building, &self.prices)?;
            let shares = self.eating(building, &self.eats);
            for (good, units) in row.into_iter().enumerate() {
                let units = units.min(self.owned(building, good));
                rights.divide(building, good, units, &shares)?;
            }
        }
        Ok(rights)
    }

    /// Opens units of that food out of a building, for the home alone. Returns their age.
    pub(in crate::opening_replay) fn consume_recipe_food(
        &mut self,
        pop: usize,
        building: usize,
        g: usize,
        units: u64,
    ) -> Result<u128, DataError> {
        if let Some(rights) = &mut self.recipes {
            rights.took(pop, building, g, units);
        }
        let age = self.withdraw(Holding::Building(building), g, units)?;
        add(&mut self.ledger.household_opened[g], units)?;
        add(&mut self.consumed[pop][g], units)?;
        Ok(age)
    }

    /// The units of a good in a building's own store, without the wood for its pans' fires (CK-836).
    pub(in crate::opening_replay) fn in_store(&self, building: usize, good: usize) -> u64 {
        own_stock(&self.place.buildings[building], good)
            .saturating_sub(self.make.firewood.of(building, good))
    }

    /// The units of a good that a building holds past the workers' part.
    fn owned(&self, building: usize, good: usize) -> u64 {
        self.in_store(building, good)
            .saturating_sub(self.make.part.held(building, good))
    }

    /// The owners' shares in a building, of those who eat.
    fn eating(&self, building: usize, eats: &[bool]) -> Vec<u64> {
        let shares = self.owners[building].iter().zip(eats);
        shares
            .map(|(&share, &eats)| if eats { share } else { 0 })
            .collect()
    }

    /// The units of a good that a building's owners may take from it together, past the workers' part of it. A storehouse's are those of the
    /// common store.
    fn free(&self, building: usize, good: usize) -> u64 {
        let services = self.services.get(&building).map_or(0, |row| row[good]);
        self.free_with_services(building, good)
            .saturating_sub(services)
    }

    /// [`Self::free`] with the month of light that a church keeps.
    fn free_with_services(&self, building: usize, good: usize) -> u64 {
        self.in_store(building, good)
            .saturating_sub(self.protected[building][good])
            .saturating_sub(self.make.part.held(building, good))
    }

    /// Of `there` units of a good in a building, what the home may still take by its right in a fresh food. None outside a meal, and for a
    /// good that keeps.
    fn right(&self, pop: usize, building: usize, good: usize, there: u64) -> Option<u64> {
        let rights = self.meal.as_ref().filter(|rights| rights.hold(good))?;
        Some(rights.most(pop, building, good, there))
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
            self.protected = self.make.firewood.without(self.place, |place| {
                let mut kept = pans::kept_from_hearth(self.rules, place, &self.prices, &self.bare)?;
                for (index, protected) in kept.iter_mut().enumerate() {
                    crate::keep_no_fresh_food_for_keeping(
                        self.rules,
                        place,
                        &place.buildings[index],
                        index,
                        &self.prices,
                        protected,
                    )?;
                }
                Ok(kept)
            })?;
            self.services = crate::church_light::kept_by_building(
                self.rules,
                self.place,
                self.year,
                &self.prices,
                |building, good| self.free_with_services(building, good),
            )?;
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
        if matches!(order, Order::Food | Order::PersonalAccountOwned) {
            let accounts = crate::storehouses(&self.place.buildings)
                .filter(|&building| !self.place.buildings[building].abandoned)
                .map(|building| Holding::PopAccount { building, pop });
            sources.extend(accounts);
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
        if matches!(order, Order::Food) {
            // A building the home works at without a share in it: of that store it has its portion (CK-796).
            for b in 0..self.place.buildings.len() {
                if self.make.part.works(b, pop) {
                    let storehouse = self.place.buildings[b].storehouse_accounts.is_some();
                    sources.push(if storehouse {
                        Holding::Communal(b)
                    } else {
                        Holding::Building(b)
                    });
                }
            }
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
            Holding::Building(b) | Holding::Communal(b) if self.make.part.works(b, pop) => {
                self.make.part.portion(b, g, pop)
            }
            Holding::Building(b) => {
                let free = self.free(b, g);
                self.right(pop, b, g, free)
                    .unwrap_or_else(|| self.turn.most(&self.owners[b], b, TurnPool::Free(g), free))
            }
            Holding::Communal(b) => {
                let free = self.free(b, g);
                self.right(pop, b, g, free)
                    .unwrap_or(free)
                    .min(self.allowances[pop][g])
            }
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
                self.make.left(b, g, building.stock[g])?;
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
                self.make.left(b, g, stock)?;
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

    /// Counts a household's own withdrawal, before it is made, against its part of what it holds with others.
    fn debit_part(
        &mut self,
        pop: usize,
        source: Holding,
        g: usize,
        units: u64,
    ) -> Result<(), DataError> {
        if let Holding::Communal(b) | Holding::Building(b) = source
            && self.make.part.works(b, pop)
        {
            return self.make.part.take(b, g, pop, units);
        }
        if let (Holding::Communal(b) | Holding::Building(b), Some(rights)) =
            (source, &mut self.meal)
        {
            rights.took(pop, b, g, units);
        }
        match source {
            Holding::Communal(_) => self.allowances[pop][g] -= units,
            Holding::Building(b) => self.turn.took(b, TurnPool::Free(g), units),
            Holding::Pop(_) | Holding::PopAccount { .. } => {}
        }
        Ok(())
    }

    pub(in crate::opening_replay) fn consume(
        &mut self,
        pop: usize,
        source: Holding,
        g: usize,
        units: u64,
    ) -> Result<u128, DataError> {
        self.debit_part(pop, source, g, units)?;
        let age = self.withdraw(source, g, units)?;
        add(&mut self.ledger.household_opened[g], units)?;
        add(&mut self.consumed[pop][g], units)?;
        Ok(age)
    }

    /// The buildings whose month of light the home may open for what it lacks itself, in the order it draws on them.
    fn months_of_light(&mut self, pop: usize) -> Result<Vec<usize>, DataError> {
        self.refresh_protection()?;
        let buildings = self.buildings.iter().copied();
        Ok(buildings
            .filter(|&b| self.owners[b][pop] > 0 && self.services.contains_key(&b))
            .collect())
    }

    /// The units of a good that the home may open now from the month of light that a church keeps.
    fn services_give(&self, b: usize, g: usize) -> u64 {
        let kept = self.services.get(&b).map_or(0, |row| row[g]);
        let there = kept.min(self.free_with_services(b, g));
        self.turn
            .most(&self.owners[b], b, TurnPool::WorkshopMonth(g), there)
    }

    /// Whether a church that the home has a share in keeps light that the home may open.
    pub(in crate::opening_replay) fn finds_services(
        &mut self,
        pop: usize,
        ranking: &[(usize, u128)],
    ) -> Result<bool, DataError> {
        let months = self.months_of_light(pop)?;
        Ok(months
            .iter()
            .any(|&b| ranking.iter().any(|&(g, _)| self.services_give(b, g) > 0)))
    }

    /// Opens whole goods from the months of light of the home's churches for what is `due` today, while the home is `short` of its near need,
    /// and returns what was supplied. A unit that is due only in part is opened if `partly` (CK-801).
    pub(in crate::opening_replay) fn open_services(
        &mut self,
        pop: usize,
        ranking: &[(usize, u128)],
        due: u128,
        short: u128,
        partly: bool,
    ) -> Result<u128, DataError> {
        let mut supplied = 0_u128;
        for b in self.months_of_light(pop)? {
            for &(g, supply) in ranking {
                let due = due.saturating_sub(supplied);
                let units = if partly {
                    due.div_ceil(supply)
                } else {
                    due / supply
                };
                let short = short.saturating_sub(supplied).div_ceil(supply);
                let units = u64::try_from(units.min(short))
                    .unwrap_or(u64::MAX)
                    .min(self.services_give(b, g));
                if units == 0 {
                    continue;
                }
                self.turn.took(b, TurnPool::WorkshopMonth(g), units);
                self.withdraw(Holding::Building(b), g, units)?;
                add(&mut self.ledger.household_opened[g], units)?;
                add(&mut self.consumed[pop][g], units)?;
                supplied += u128::from(units) * supply;
            }
        }
        Ok(supplied)
    }

    /// Opens for a home that has nothing else left what today's fire still lacks, out of the wood that lies for the fires of the pans in the
    /// buildings it owns: of each at most its share, once in its turn, and no more than warms it (CK-836).
    pub(in crate::opening_replay) fn open_firewood(
        &mut self,
        pop: usize,
        hearth: &mut u128,
        target: u128,
    ) -> Result<(), DataError> {
        for position in 0..self.buildings.len() {
            let b = self.buildings[position];
            if *hearth >= target {
                break;
            }
            let Some((g, there)) = self.make.firewood.lying(b) else {
                continue;
            };
            let heat = self.rules.goods[g].category_supplied("fuel", 1);
            if heat == 0 || self.owners[b][pop] == 0 {
                continue;
            }
            let pool = TurnPool::Firewood(g);
            let due = u64::try_from((target - *hearth).div_ceil(heat)).unwrap_or(u64::MAX);
            let units = due.min(self.turn.most(&self.owners[b], b, pool, there));
            if units == 0 {
                continue;
            }
            self.turn.took(b, pool, units);
            self.make.firewood.take(b, units)?;
            self.withdraw(Holding::Building(b), g, units)?;
            add(&mut self.ledger.household_opened[g], units)?;
            add(&mut self.consumed[pop][g], units)?;
            *hearth = heat
                .checked_mul(units.into())
                .and_then(|heat| hearth.checked_add(heat))
                .ok_or_else(|| error("historical hearth overflow"))?;
        }
        Ok(())
    }

    /// Lights the lamps of every church for the day out of the light it has opened, and then out of its own store, its month included. What it
    /// opens is counted as the building's own use (CK-801).
    pub(in crate::opening_replay) fn light_services(&mut self, month: u8) -> Result<(), DataError> {
        self.dirty = true;
        self.refresh_protection()?;
        for (b, lamps) in crate::church_light::lamps(self.rules, self.place)? {
            let need = crate::church_light::day_need(lamps, month)?;
            let opened = self.place.buildings[b].recipe_state.church_light;
            let (light, taken) =
                crate::church_light::open(self.rules, &self.prices, opened, need, |good| {
                    self.free_with_services(b, good)
                })?;
            for (g, units) in taken {
                let kept = self.make.kept[b][g];
                self.withdraw(Holding::Building(b), g, units)?;
                self.make.used(b, g, kept)?;
                add(&mut self.ledger.upkeep_opened[g], units)?;
            }
            self.place.buildings[b].recipe_state.church_light = light.saturating_sub(need);
        }
        Ok(())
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
        self.debit_part(pop, source, g, units)?;
        let age = self.withdraw(source, g, units)?;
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
