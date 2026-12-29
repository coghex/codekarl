//! Exchange settlement, inventory movement and funded receipts.

use super::{Book, HerdWants, RoutedReceipt};
use crate::{
    DataError, PlaceState, Rules, missing_data, pop_store_limits, receive_building, receive_pop,
    trade, volume_used,
};

pub(crate) struct Exchange<'a> {
    pub(crate) rules: &'a Rules,
    pub(crate) estate_locks: Option<&'a crate::contracts::PlaceEstateLocks>,
    /// The place's storehouse, where it has one: a pop's goods given leave its account there after its store.
    pub(crate) house: Option<usize>,
}

impl Exchange<'_> {
    pub(crate) fn people(place: &PlaceState, pop_index: usize) -> Result<u64, DataError> {
        let pop = &place.pops[pop_index];
        pop.workers
            .checked_add(pop.dependents)
            .ok_or_else(|| missing_data("swap.pop.size".to_owned(), "population size overflow"))
    }

    /// The units of a good a pop's own store can take as it stands (rule 13): what the good's limit leaves, and what the store's free
    /// volume holds. A store at its limit, full or over its volume takes none.
    pub(crate) fn room(
        &self,
        place: &PlaceState,
        pop: usize,
        good_index: usize,
    ) -> Result<u128, DataError> {
        // What the pop's jobs lack goes straight into their stockpiles, past the store, so it is room beyond the store's own (r5 3.4).
        Ok(self
            .store_room(place, pop, good_index)?
            .saturating_add(u128::from(trade::lack_of(place, pop, good_index))))
    }

    /// The units of a good a pop's own store can take as it stands.
    fn store_room(
        &self,
        place: &PlaceState,
        pop: usize,
        good_index: usize,
    ) -> Result<u128, DataError> {
        if self.live(good_index).is_some() {
            // An animal never enters a store (its limit is zero); it joins a herd, and the want bounds what comes.
            return Ok(u128::MAX);
        }
        let people = Self::people(place, pop)?;
        let stock = crate::pop_occupied_stock(self.rules, &place.pops[pop])?;
        let (good_cap, capacity) = pop_store_limits(self.rules, people, good_index)?;
        let by_limit = u128::from(good_cap.saturating_sub(stock[good_index]));
        if self.rules.goods[good_index].stacked_outside {
            return Ok(by_limit);
        }
        let volume = u128::from(self.rules.goods[good_index].volume_ml);
        // A store that is full or over its volume takes nothing, a good that takes no room included (rule 13).
        let free = capacity.saturating_sub(volume_used(self.rules, &stock, None)?);
        if free == 0 {
            return Ok(0);
        }
        if volume == 0 {
            return Ok(by_limit);
        }
        Ok(by_limit.min(free / volume))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The fixed route names the book, place, receipt and destination together."
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "The funded receipt keeps its routing and fleece transfer together"
    )]
    pub(crate) fn receive_funded(
        &self,
        place: &mut PlaceState,
        book: &mut Book,
        herds: &mut HerdWants,
        pop: usize,
        good: usize,
        units: u64,
        fleece: u64,
        mut age: crate::spoilage::Ages,
        to_building: Option<usize>,
        route: Option<crate::budget::Route>,
    ) -> Result<RoutedReceipt, DataError> {
        let Some(route) = route else {
            if !age.is_empty() {
                return Err(missing_data(
                    "swap.spoilage".into(),
                    "unrouted aged receipt",
                ));
            }
            return self
                .receive(
                    place,
                    herds,
                    pop,
                    good,
                    units,
                    fleece,
                    &mut age,
                    to_building,
                )
                .map(|job| RoutedReceipt {
                    job,
                    building_input: 0,
                });
        };
        if self.live(good).is_none() && fleece != 0 {
            return Err(missing_data(
                "swap.fleece".into(),
                "fleece accompanies a non-animal good",
            ));
        }
        if route.units != u128::from(units) {
            return Err(missing_data(
                "swap.route".into(),
                "funded route is shorter than the swap",
            ));
        }
        let mut routed = RoutedReceipt::default();
        let mut remaining_age_units = units;
        let age_key = u32::try_from(good)
            .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
        let mut remaining_heads = units;
        let mut remaining_fleece = fleece;
        for (destination, amount) in route.deliveries {
            let amount = u64::try_from(amount)
                .map_err(|_| missing_data("swap.route".into(), "receipt exceeds u64"))?;
            let carried = if self.live(good).is_some() {
                let carried = crate::herd::fleece_share(remaining_fleece, remaining_heads, amount)?;
                remaining_heads -= amount;
                remaining_fleece -= carried;
                carried
            } else {
                0
            };
            if self.live(good).is_none() {
                match &destination {
                    crate::budget::Destination::Fuel
                    | crate::budget::Destination::ComfortFuel
                    | crate::budget::Destination::Clothing
                    | crate::budget::Destination::Household(_)
                    | crate::budget::Destination::Mend { .. } => {
                        if let Some(index) = to_building {
                            let building = &mut place.buildings[index];
                            let held = building
                                .storehouse_accounts
                                .as_ref()
                                .map_or(building.stock[good], |a| a.communal[good]);
                            let target = if building.storehouse_accounts.is_some() {
                                &mut building.recipe_state.communal_spoilage
                            } else {
                                &mut building.recipe_state.stock_spoilage
                            };
                            age.transfer(target, age_key, remaining_age_units, amount, held, 1)
                                .ok_or_else(|| {
                                    missing_data("swap.spoilage".into(), "invalid building receipt")
                                })?;
                        } else {
                            let target = &mut place.pops[pop];
                            age.transfer(
                                &mut target.consumption.stock_spoilage,
                                age_key,
                                remaining_age_units,
                                amount,
                                target.stock[good],
                                1,
                            )
                            .ok_or_else(|| {
                                missing_data("swap.spoilage".into(), "invalid household receipt")
                            })?;
                        }
                    }
                    crate::budget::Destination::Job {
                        job,
                        good: item,
                        species: None,
                    } => {
                        let target = &place.trade.jobs[*job];
                        let held = target.stock[*item];
                        let number = target.number;
                        let ages = place.trade.job_spoilage.entry(number).or_default();
                        age.transfer(ages, age_key, remaining_age_units, amount, held, 1)
                            .ok_or_else(|| {
                                missing_data("swap.spoilage".into(), "invalid job receipt")
                            })?;
                        if ages.is_empty() {
                            place.trade.job_spoilage.remove(&number);
                        }
                    }
                    crate::budget::Destination::BuildingInput {
                        building: index,
                        good: item,
                    } => {
                        let building = &mut place.buildings[*index];
                        let held = building
                            .storehouse_accounts
                            .as_ref()
                            .map_or(building.stock[*item], |a| a.communal[*item]);
                        let target = if building.storehouse_accounts.is_some() {
                            &mut building.recipe_state.communal_spoilage
                        } else {
                            &mut building.recipe_state.stock_spoilage
                        };
                        age.transfer(target, age_key, remaining_age_units, amount, held, 1)
                            .ok_or_else(|| {
                                missing_data("swap.spoilage".into(), "invalid input receipt")
                            })?;
                    }
                    _ => {
                        return Err(missing_data(
                            "swap.spoilage".into(),
                            "non-animal routed to herd",
                        ));
                    }
                }
            }
            remaining_age_units -= amount;
            match destination {
                crate::budget::Destination::Fuel
                | crate::budget::Destination::ComfortFuel
                | crate::budget::Destination::Clothing
                | crate::budget::Destination::Household(_)
                | crate::budget::Destination::Mend { .. } => {
                    if carried != 0 {
                        return Err(missing_data(
                            "swap.fleece".into(),
                            "live animal routed to a household store",
                        ));
                    }
                    let rejected = if let Some(building) = to_building {
                        receive_building(self.rules, &mut place.buildings[building], good, amount)?
                    } else {
                        receive_pop(self.rules, &mut place.pops[pop], good, amount)?
                    };
                    if rejected != 0 {
                        return Err(missing_data("swap.route".into(), "destination lost room"));
                    }
                    if destination == crate::budget::Destination::ComfortFuel
                        && to_building.is_none()
                    {
                        let heat =
                            crate::fuel::comfort_heat(&self.rules.goods[good], u128::from(amount));
                        let heat = u64::try_from(heat).map_err(|_| {
                            missing_data("swap.route".into(), "comfort receipt overflow")
                        })?;
                        let balance = &mut place.pops[pop].consumption.comfort_milli;
                        *balance = balance.checked_add(heat).ok_or_else(|| {
                            missing_data("swap.route".into(), "comfort balance overflow")
                        })?;
                    }
                }
                crate::budget::Destination::Job { job, good, species } => {
                    let job = &mut place.trade.jobs[job];
                    if let Some(species) = species {
                        if carried > 0 {
                            let name = &self.rules.herd_species[species].animal;
                            let total = job.fleece.entry(name.clone()).or_default();
                            *total = total.checked_add(carried).ok_or_else(|| {
                                missing_data("swap.fleece".into(), "fleece overflow")
                            })?;
                        }
                        job.animals[species] =
                            job.animals[species].checked_add(amount).ok_or_else(|| {
                                missing_data("swap.route".into(), "job animals overflow")
                            })?;
                    } else {
                        job.stock[good] = job.stock[good].checked_add(amount).ok_or_else(|| {
                            missing_data("swap.route".into(), "job stock overflow")
                        })?;
                        routed.job = routed.job.checked_add(amount).ok_or_else(|| {
                            missing_data("swap.route".into(), "job receipts overflow")
                        })?;
                    }
                }
                crate::budget::Destination::BuildingInput { building, good } => {
                    if carried != 0 {
                        return Err(missing_data(
                            "swap.route".into(),
                            "animal routed to building input",
                        ));
                    }
                    let rejected =
                        receive_building(self.rules, &mut place.buildings[building], good, amount)?;
                    if rejected != 0 {
                        return Err(missing_data("swap.route".into(), "destination lost room"));
                    }
                    // Funded live-animal receipts are never added to the personal book.
                    if self.live(good).is_none() {
                        routed.building_input =
                            routed.building_input.checked_add(amount).ok_or_else(|| {
                                missing_data("swap.route".into(), "building receipts overflow")
                            })?;
                    }
                }
                crate::budget::Destination::Herd {
                    building, species, ..
                } => {
                    if carried > 0 {
                        let name = &self.rules.herd_species[species].animal;
                        let total = place.buildings[building]
                            .recipe_state
                            .fleece
                            .entry(name.clone())
                            .or_default();
                        *total = total
                            .checked_add(carried)
                            .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
                    }
                    place.buildings[building].herds[species] = place.buildings[building].herds
                        [species]
                        .checked_add(amount)
                        .ok_or_else(|| missing_data("swap.route".into(), "herd overflow"))?;
                    herds[building][pop][species] = herds[building][pop][species]
                        .checked_sub(amount)
                        .ok_or_else(|| missing_data("swap.route".into(), "herd want underflow"))?;
                }
            }
        }
        if self.live(good).is_some() && (remaining_heads != 0 || remaining_fleece != 0) {
            return Err(missing_data(
                "swap.fleece".into(),
                "animal route did not deliver the whole hold",
            ));
        }
        book.funded.as_mut().expect("funded route has a book")[pop] = route.rows;
        Ok(routed)
    }

    /// The herd species a good is the live animal of.
    pub(crate) fn live(&self, good_index: usize) -> Option<usize> {
        let id = &self.rules.goods.get(good_index)?.id;
        self.rules
            .herd_species
            .iter()
            .position(|species| species.animal == *id)
    }

    /// Takes `units` of a good from a pop: its store first, then its storehouse account (rule 13).
    pub(super) fn pay(
        &self,
        place: &mut PlaceState,
        pop: usize,
        good_index: usize,
        units: u64,
    ) -> Result<(), DataError> {
        let stock = place.pops[pop].stock[good_index];
        let available = self
            .estate_locks
            .map_or(Some(stock), |locks| {
                locks.personal_available(pop, good_index, stock)
            })
            .ok_or_else(|| missing_data("swap.estate".into(), "invalid personal lock"))?;
        let from_store = available.min(units);
        let from_account = units - from_store;
        if from_account > 0 {
            let short = || missing_data("swap.pair".to_owned(), "a pop gives more than it holds");
            let house = self.house.ok_or_else(short)?;
            let building = &mut place.buildings[house];
            let held = building
                .storehouse_accounts
                .as_mut()
                .and_then(|accounts| accounts.pops.get_mut(pop))
                .and_then(|account| account.get_mut(good_index))
                .ok_or_else(short)?;
            let available = self
                .estate_locks
                .map_or(Some(*held), |locks| {
                    locks.account_available(house, pop, good_index, *held)
                })
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid account lock"))?;
            if available < from_account {
                return Err(short());
            }
            *held -= from_account;
            building.stock[good_index] -= from_account;
        }
        place.pops[pop].stock[good_index] -= from_store;
        Ok(())
    }

    /// Limit a saved market allocation by the herd and reserve as they stand now.
    pub(crate) fn live_source_spare(
        &self,
        place: &PlaceState,
        source: usize,
        good: usize,
        nominal: u128,
    ) -> Result<u128, DataError> {
        if nominal == 0 {
            return Ok(0);
        }
        let Some(species) = self.live(good) else {
            return Ok(nominal);
        };
        if source == 0 {
            return Ok(nominal);
        }
        let target = match self.rules.herd_species[species].animal.as_str() {
            "cattle" => 0,
            "horses" => 1,
            _ => return Ok(nominal),
        };
        if !place.pops.iter().any(|pop| {
            pop.consumption
                .status
                .as_ref()
                .is_some_and(|status| status.targets[target].is_some())
        }) {
            return Ok(nominal);
        }
        let building = source - 1;
        let empty = crate::contracts::PlaceEstateLocks::default();
        let locks = self.estate_locks.unwrap_or(&empty);
        let plan = crate::status::herd_plan_with_locks(self.rules, place, locks, true)
            .ok_or_else(|| missing_data("swap.status".into(), "invalid herd plan"))?;
        let herd = if locks.is_empty() {
            std::borrow::Cow::Borrowed(&place.buildings[building])
        } else {
            locks
                .building_supply_view(place, building, self.rules)
                .ok_or_else(|| missing_data("swap.status".into(), "invalid estate locks"))?
        };
        let heads = herd.herds.get(species).copied().unwrap_or(0);
        let ordinary = crate::herd_levels(self.rules, &herd)?[species].0;
        let free = heads.saturating_sub(plan.reserve[building][species]);
        Ok(nominal.min(u128::from(ordinary.min(free))))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Each source and its estate lock are debited in one path."
    )]
    pub(crate) fn pay_source(
        &self,
        place: &mut PlaceState,
        source: usize,
        pop: usize,
        good: usize,
        units: u64,
    ) -> Result<(u64, crate::spoilage::Ages), DataError> {
        if let Some(species) = self.live(good) {
            let name = &self.rules.herd_species[species].animal;
            let mut fleece = 0_u64;
            if source == 0 {
                // An animal the pop's given-up jobs have on offer, the oldest job's first (11b.1).
                let mut left = units;
                for job in &mut place.trade.jobs {
                    let taken = if job.given_up.is_some() && job.pop as usize == pop {
                        job.animals[species].min(left)
                    } else {
                        0
                    };
                    if taken > 0 {
                        if let Some(total) = job.fleece.get_mut(name) {
                            let carried =
                                crate::herd::fleece_share(*total, job.animals[species], taken)?;
                            *total -= carried;
                            fleece = fleece.checked_add(carried).ok_or_else(|| {
                                missing_data("swap.fleece".into(), "fleece overflow")
                            })?;
                        }
                        job.animals[species] -= taken;
                    }
                    left -= taken;
                }
                if left != 0 {
                    return Err(missing_data(
                        "swap.pair".to_owned(),
                        "a pop offers an animal no given-up job holds",
                    ));
                }
                return Ok((fleece, crate::spoilage::Ages::default()));
            }
            // An animal given leaves its herd, which only a building holds; the herd keeps the head count.
            let building = source
                .checked_sub(1)
                .and_then(|building| place.buildings.get_mut(building))
                .ok_or_else(|| {
                    missing_data(
                        "swap.pair".to_owned(),
                        "a pop gives an animal it has no herd for",
                    )
                })?;
            let heads = *building
                .herds
                .get(species)
                .ok_or_else(|| missing_data("swap.parts".into(), "missing herd"))?;
            let available = self
                .estate_locks
                .map_or(Some(heads), |locks| {
                    locks.building_available(
                        source - 1,
                        crate::contracts::Resource::Herd(u32::try_from(species).ok()?),
                        heads,
                    )
                })
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid herd lock"))?;
            if units > available {
                return Err(missing_data(
                    "swap.estate".into(),
                    "held herd cannot be spent",
                ));
            }
            if let Some(total) = building.recipe_state.fleece.get_mut(name) {
                fleece = crate::herd::fleece_share(*total, heads, units)?;
                *total -= fleece;
            }
            building.herds[species] = heads.checked_sub(units).ok_or_else(|| {
                missing_data("swap.parts".to_owned(), "herd head count underflow")
            })?;
            return Ok((fleece, crate::spoilage::Ages::default()));
        }
        if source == 0 {
            let key = u32::try_from(good)
                .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
            let held = place.pops[pop].stock[good];
            let available = self
                .estate_locks
                .map_or(Some(held), |locks| {
                    locks.personal_available(pop, good, held)
                })
                .ok_or_else(|| missing_data("swap.estate".into(), "invalid personal lock"))?;
            let personal = available.min(units);
            let account = units - personal;
            let mut age = crate::spoilage::Ages::default();
            let mut personal_age = place.pops[pop].consumption.stock_spoilage.clone();
            personal_age
                .transfer(&mut age, key, held, personal, 0, 1)
                .ok_or_else(|| missing_data("swap.spoilage".into(), "invalid personal age"))?;
            let mut account_update = None;
            if account > 0 {
                let house = self
                    .house
                    .ok_or_else(|| missing_data("swap.pair".into(), "missing account"))?;
                let building = &place.buildings[house];
                let held = building
                    .storehouse_accounts
                    .as_ref()
                    .and_then(|accounts| accounts.pops.get(pop))
                    .and_then(|stock| stock.get(good))
                    .copied()
                    .ok_or_else(|| missing_data("swap.pair".into(), "missing account stock"))?;
                let owner = u32::try_from(pop)
                    .map_err(|_| missing_data("swap.spoilage".into(), "pop index overflow"))?;
                let mut account_age = building
                    .recipe_state
                    .account_spoilage
                    .get(&owner)
                    .cloned()
                    .unwrap_or_default();
                account_age
                    .transfer(&mut age, key, held, account, personal, 1)
                    .ok_or_else(|| missing_data("swap.spoilage".into(), "invalid account age"))?;
                account_update = Some((house, owner, account_age));
            }
            self.pay(place, pop, good, units)?;
            place.pops[pop].consumption.stock_spoilage = personal_age;
            if let Some((house, owner, account_age)) = account_update {
                let ages = &mut place.buildings[house].recipe_state.account_spoilage;
                if account_age.is_empty() {
                    ages.remove(&owner);
                } else {
                    ages.insert(owner, account_age);
                }
            }
            return Ok((0, age));
        }
        let building = &mut place.buildings[source - 1];
        let held = building
            .storehouse_accounts
            .as_ref()
            .map_or(building.stock[good], |accounts| accounts.communal[good]);
        let available = self
            .estate_locks
            .map_or(Some(held), |locks| {
                locks.building_available(
                    source - 1,
                    crate::contracts::Resource::Good(u32::try_from(good).ok()?),
                    held,
                )
            })
            .ok_or_else(|| missing_data("swap.estate".into(), "invalid building lock"))?;
        if units > available {
            return Err(missing_data(
                "swap.estate".into(),
                "held goods cannot be spent",
            ));
        }
        let good_id = u32::try_from(good)
            .map_err(|_| missing_data("swap.parts".into(), "good index overflow"))?;
        let locked = self
            .estate_locks
            .map_or(
                Some(crate::daily_production::HoldSplit::default()),
                |locks| locks.building_good_split(source - 1, good_id),
            )
            .ok_or_else(|| missing_data("swap.estate".into(), "invalid building lock split"))?;
        let mut age = crate::spoilage::Ages::default();
        let mut source_age = if building.storehouse_accounts.is_some() {
            building.recipe_state.communal_spoilage.clone()
        } else {
            building.recipe_state.stock_spoilage.clone()
        };
        source_age
            .transfer(&mut age, good_id, held, units, 0, 1)
            .ok_or_else(|| missing_data("swap.spoilage".into(), "invalid building age"))?;
        crate::daily_production::debit_building(
            building,
            good,
            units,
            locked,
            crate::daily_production::DrawSource::Ordinary,
        )
        .ok_or_else(|| missing_data("swap.parts".into(), "invalid building stock draw"))?;
        if building.storehouse_accounts.is_some() {
            building.recipe_state.communal_spoilage = source_age;
        } else {
            building.recipe_state.stock_spoilage = source_age;
        }
        Ok((0, age))
    }

    /// Receives one side of a trade at that side's place. What the pop gets for its jobs goes straight to the oldest job that lacks it
    /// (r5 3.4), past its store; the rest goes to the store. Returns the units that went to jobs.
    #[expect(
        clippy::too_many_arguments,
        reason = "The receipt carries its destination and proportional fleece together"
    )]
    pub(crate) fn receive(
        &self,
        place: &mut PlaceState,
        herds: &mut HerdWants,
        pop: usize,
        good: usize,
        units: u64,
        fleece: u64,
        age: &mut crate::spoilage::Ages,
        to_building: Option<usize>,
    ) -> Result<u64, DataError> {
        if let Some(species) = self.live(good) {
            Self::receive_head(self.rules, place, herds, pop, species, units, fleece)?;
            return Ok(0);
        }
        if fleece != 0 {
            return Err(missing_data(
                "swap.fleece".into(),
                "fleece accompanies a non-animal good",
            ));
        }
        let key = u32::try_from(good)
            .map_err(|_| missing_data("swap.spoilage".into(), "good index overflow"))?;
        let mut age_units = units;
        if let Some(index) = to_building {
            let building = &mut place.buildings[index];
            let held = building
                .storehouse_accounts
                .as_ref()
                .map_or(building.stock[good], |a| a.communal[good]);
            let target = if building.storehouse_accounts.is_some() {
                &mut building.recipe_state.communal_spoilage
            } else {
                &mut building.recipe_state.stock_spoilage
            };
            age.transfer(target, key, units, units, held, 1)
                .ok_or_else(|| missing_data("swap.spoilage".into(), "invalid building gift"))?;
        } else {
            for job in &place.trade.jobs {
                if job.pop as usize != pop {
                    continue;
                }
                let amount = job.lack(good).min(age_units);
                if amount == 0 {
                    continue;
                }
                let target = place.trade.job_spoilage.entry(job.number).or_default();
                age.transfer(target, key, age_units, amount, job.stock[good], 1)
                    .ok_or_else(|| missing_data("swap.spoilage".into(), "invalid job gift"))?;
                if target.is_empty() {
                    place.trade.job_spoilage.remove(&job.number);
                }
                age_units -= amount;
            }
            let target = &mut place.pops[pop];
            age.transfer(
                &mut target.consumption.stock_spoilage,
                key,
                age_units,
                age_units,
                target.stock[good],
                1,
            )
            .ok_or_else(|| missing_data("swap.spoilage".into(), "invalid household gift"))?;
        }
        let mut delivered = 0;
        let unaccepted = if let Some(building) = to_building {
            receive_building(self.rules, &mut place.buildings[building], good, units)?
        } else {
            delivered = trade::deliver_good(place, pop, good, units);
            receive_pop(self.rules, &mut place.pops[pop], good, units - delivered)?
        };
        if unaccepted != 0 {
            return Err(missing_data(
                "swap.pair".to_owned(),
                "an allowed pair no longer has room",
            ));
        }
        Ok(delivered)
    }

    /// Adds `units` animals of a species that a pop received to the herds it wants them for: the first herd, in the buildings' order,
    /// where the pop's want is not spent (11b.1). A head is never lost or duplicated, and no herd goes past its standard level.
    fn receive_head(
        rules: &Rules,
        place: &mut PlaceState,
        herds: &mut HerdWants,
        pop: usize,
        species: usize,
        units: u64,
        mut fleece: u64,
    ) -> Result<(), DataError> {
        // A head goes first to the trader's oldest job that still lacks the species (11b.1 rule 1).
        let mut left = units;
        let name = &rules.herd_species[species].animal;
        for job in &mut place.trade.jobs {
            let taken = job.animal_lack(species).min(left);
            if job.pop as usize == pop && taken > 0 {
                let carried = crate::herd::fleece_share(fleece, left, taken)?;
                fleece -= carried;
                let total = job.fleece.entry(name.clone()).or_default();
                *total = total
                    .checked_add(carried)
                    .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
                job.animals[species] += taken;
                left -= taken;
            }
        }
        for (building, wants) in place.buildings.iter_mut().zip(herds.iter_mut()) {
            if left == 0 {
                break;
            }
            let taken = wants[pop][species].min(left);
            if taken == 0 {
                continue;
            }
            let carried = crate::herd::fleece_share(fleece, left, taken)?;
            fleece -= carried;
            let total = building
                .recipe_state
                .fleece
                .entry(name.clone())
                .or_default();
            *total = total
                .checked_add(carried)
                .ok_or_else(|| missing_data("swap.fleece".into(), "fleece overflow"))?;
            let herd = building.herds.get_mut(species).ok_or_else(|| {
                missing_data("swap.pair".to_owned(), "a want has no herd to receive it")
            })?;
            *herd = herd
                .checked_add(taken)
                .ok_or_else(|| missing_data("herds".to_owned(), "herd count overflow"))?;
            wants[pop][species] -= taken;
            left -= taken;
        }
        if left != 0 {
            return Err(missing_data(
                "swap.pair".to_owned(),
                "an animal arrived that no job or herd of the pop wants",
            ));
        }
        Ok(())
    }
}
