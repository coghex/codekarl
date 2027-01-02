//! Same-day receipts are isolated from physical stock until the day's commit.

mod boilers;

use std::rc::Rc;

use super::{
    Households, add, add_stock,
    caps::CapTable,
    error,
    firewood::Firewood,
    make::MonthMake,
    salt_containers::SaltContainers,
    workers_part::{WorkersPart, stock as own_stock},
};
use crate::{
    BuildingState, DataError, Date, LandCounts, PlaceState, Reach, ReceiptCaps, Reckoned, Rooms,
    Route, Rules, StorehouseAccounts, Surplus, alms_order,
    fuel::{Homes, Origin, Rounds, Schedule, SurplusDay, is_home_fuel},
    give_away, is_craft_workshop, largest_remainder, open_to_surplus, owner_shares_readonly,
    place_surplus, pop_store_accepts, receive_pop,
    stock_receipts::{ProjectedStock, storehouse_stock_with_communal},
    storehouse_physical_stock_checked,
    supply::reserve::{workshop_lacks, workshop_month},
};

/// The goods that a place receives in a month of the replay.
#[derive(Clone, Debug)]
pub struct Receipts {
    /// What each building made today and still has, by good.
    pub today_own_make: Vec<Vec<u64>>,
    /// Everything made today, whether its building keeps it or it goes on.
    pub(super) today_made: Vec<Vec<u64>>,
    building_other: Vec<Vec<u64>>,
    /// Own make that nobody had room for, stacked at its maker. It never joins the month's make (CK-686).
    stacked: Vec<Vec<u64>>,
    /// What each pop's account at each storehouse received, by building, pop and good. No rows for other buildings.
    pub(super) account_other: Vec<Vec<Vec<u64>>>,
    pub(super) pop_other: Vec<Vec<u64>>,
    historical_food: Vec<Vec<u64>>,
    pub(super) caps: Rc<CapTable>,
    homes: Option<HomeDay>,
    /// The wood that lies in the stores for the pans' fires, and what of [`Self::building_other`] comes to it today (CK-836).
    lying: Firewood,
    pub(super) coming: Firewood,
}

/// What a surplus of fuel needs to be shared by the homes' need: the day, the month of the start, by which the place's record of twelve
/// months is read, each building's owners, and what keeps the homes on schedule before the workshops.
#[derive(Clone, Debug)]
pub(super) struct HomeDay {
    day: Date,
    start_month: u8,
    owners: Rc<Vec<Vec<u64>>>,
    schedule: Rc<Schedule>,
}

/// Up to what the homes take of a lot of fuel.
#[derive(Clone, Copy)]
enum Cover {
    /// Before the workshops: what keeps them on schedule for their year (CK-760).
    Schedule,
    /// After the workshops: their need until the fuel is made again (CK-757), in these rounds.
    Need(Rounds),
}

impl HomeDay {
    /// Nobody moves and nothing changes hands in the replayed year, so the owners are the same every day.
    pub(super) fn new(
        rules: &Rules,
        place: &PlaceState,
        land: &LandCounts,
        day: Date,
        start: Date,
    ) -> Result<Self, DataError> {
        Ok(Self {
            day,
            start_month: start.month,
            owners: owners_of(place)?,
            schedule: Rc::new(Schedule::new(
                rules,
                place,
                land,
                (start.year, start.month),
            )?),
        })
    }

    #[cfg(test)]
    pub(super) fn with_schedule(mut self, schedule: Schedule) -> Self {
        self.schedule = Rc::new(schedule);
        self
    }

    pub(super) fn on(&self, day: Date) -> Self {
        Self {
            day,
            ..self.clone()
        }
    }

    /// The day of a lot, and the record by which the homes' need from it on is reckoned.
    fn of_lot<'a>(&self, place: &'a PlaceState, origin: Origin) -> SurplusDay<'a> {
        SurplusDay {
            origin,
            date: self.day,
            anchor: self.start_month,
            degree_hours: &place.dh_months,
            days: &place.dh_month_days,
        }
    }
}

/// Who owns what, by building and pop. Routing reads it and never changes it.
pub(super) fn owners_of(place: &PlaceState) -> Result<Rc<Vec<Vec<u64>>>, DataError> {
    (0..place.buildings.len())
        .map(|building| owner_shares_readonly(place, building).map(|(shares, _)| shares))
        .collect::<Result<_, _>>()
        .map(Rc::new)
}

// Equality describes the books. Filling a shared cap table changes no receipt.
impl PartialEq for Receipts {
    fn eq(&self, other: &Self) -> bool {
        self.today_own_make == other.today_own_make
            && self.today_made == other.today_made
            && self.building_other == other.building_other
            && self.stacked == other.stacked
            && self.account_other == other.account_other
            && self.pop_other == other.pop_other
            && self.historical_food == other.historical_food
            && self.coming == other.coming
    }
}

impl Eq for Receipts {}

impl Receipts {
    /// The books of a month in which nothing has come yet.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn new(rules: &Rules, place: &PlaceState) -> Self {
        Self::new_with_caps(rules, place, Rc::default())
    }

    fn new_with_caps(rules: &Rules, place: &PlaceState, caps: Rc<CapTable>) -> Self {
        let empty = vec![0; rules.goods.len()];
        Self {
            today_own_make: vec![empty.clone(); place.buildings.len()],
            today_made: vec![empty.clone(); place.buildings.len()],
            building_other: vec![empty.clone(); place.buildings.len()],
            stacked: vec![empty.clone(); place.buildings.len()],
            account_other: place
                .buildings
                .iter()
                .map(|building| {
                    let accounts = building.storehouse_accounts.as_ref();
                    vec![empty.clone(); accounts.map_or(0, |accounts| accounts.pops.len())]
                })
                .collect(),
            pop_other: vec![empty.clone(); place.pops.len()],
            historical_food: vec![empty; place.pops.len()],
            caps,
            homes: None,
            lying: Firewood::default(),
            coming: Firewood::new(rules, place.buildings.len()),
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

    /// Share surplus fuel among the homes by their need, as of this day (CK-757).
    pub(super) fn covering_homes(mut self, homes: HomeDay) -> Self {
        self.homes = Some(homes);
        self
    }

    /// The day begins with this wood in the stores for the pans' fires.
    pub(super) fn beside(mut self, lying: &Firewood) -> Self {
        self.see(lying);
        self
    }

    /// This much of that wood is left.
    pub(super) fn see(&mut self, lying: &Firewood) {
        self.lying.clone_from(lying);
    }

    /// The wood for its pans' fires that a building holds with today's receipts.
    fn firewood(&self, index: usize, good: usize) -> Result<u64, DataError> {
        let mut loads = self.lying.of(index, good);
        add(&mut loads, self.coming.of(index, good))?;
        Ok(loads)
    }

    /// A storehouse's pop accounts with today's receipts in them.
    fn add_accounts(
        &self,
        index: usize,
        accounts: &mut StorehouseAccounts,
    ) -> Result<(), DataError> {
        for (account, received) in accounts.pops.iter_mut().zip(&self.account_other[index]) {
            add_stock(account, received)?;
        }
        Ok(())
    }

    /// What each building's store takes in, by good.
    pub(super) fn received(&self) -> Result<Vec<Vec<u64>>, DataError> {
        let rows = self.today_own_make.iter().zip(&self.building_other);
        rows.zip(&self.stacked)
            .map(|((own, other), stacked)| {
                let mut received = own.clone();
                add_stock(&mut received, other)?;
                add_stock(&mut received, stacked)?;
                Ok(received)
            })
            .collect()
    }

    /// The units of a good that are on their way to a store of the place.
    pub(super) fn pending(&self, good: usize) -> Result<u128, DataError> {
        let received = self.received()?;
        let buildings = received.iter().map(|row| row[good]);
        let accounts = self.account_other.iter().flatten().map(|row| row[good]);
        let homes = self.pop_other.iter().map(|row| row[good]);
        let all = buildings.chain(accounts).chain(homes);
        Ok(all.map(u128::from).sum())
    }

    /// A building as it stands with what the month has given it.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn building_projection(
        &self,
        rules: &Rules,
        place: &PlaceState,
        index: usize,
    ) -> Result<BuildingState, DataError> {
        let mut building = place.buildings[index].clone();
        if let Some(accounts) = &mut building.storehouse_accounts {
            add_stock(&mut accounts.communal, &self.today_own_make[index])?;
            add_stock(&mut accounts.communal, &self.building_other[index])?;
            self.add_accounts(index, accounts)?;
            building.stock = storehouse_physical_stock_checked(rules, accounts)?;
        } else {
            add_stock(&mut building.stock, &self.today_own_make[index])?;
            add_stock(&mut building.stock, &self.building_other[index])?;
            add_stock(&mut building.stock, &self.stacked[index])?;
        }
        // The live receipt helper marks its own make on this projection only.
        building.monthly_make.clear();
        Ok(building)
    }

    /// The stock of a building with what the month has given it.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn projected_stock(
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
            let mut stock = storehouse_stock_with_communal(rules, accounts, &communal)?;
            for received in &self.account_other[index] {
                add_stock(&mut stock, received)?;
            }
            Ok(ProjectedStock {
                stock,
                communal: Some(communal),
            })
        } else {
            let mut stock = building.stock.clone();
            add_stock(&mut stock, &self.today_own_make[index])?;
            add_stock(&mut stock, &self.building_other[index])?;
            add_stock(&mut stock, &self.stacked[index])?;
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
        self.alms_order_with(rules, place, None)
    }

    /// The homes that take alms, each with what it is `given` beside what it has and has been sent today.
    fn alms_order_with(
        &self,
        rules: &Rules,
        place: &PlaceState,
        given: Option<&StorehouseAccounts>,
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
        let mut accounts = Vec::new();
        for (index, building) in place.buildings.iter().enumerate() {
            if let Some(table) = &building.storehouse_accounts {
                let mut table = table.clone();
                self.add_accounts(index, &mut table)?;
                accounts.push(table);
            }
        }
        let accounts = accounts.iter().chain(given).collect::<Vec<_>>();
        alms_order(rules, &crate::food_plan::AlmsDay::Held, &pops, &accounts)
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
        let building = &place.buildings[index];
        let projected = self.projected_stock(rules, place, index)?;
        let lacking = if is_craft_workshop(&building.kind) {
            // A craft workshop is filled to a month of its work and a year of its other needs (CK-684).
            let prices = rules
                .goods
                .iter()
                .map(|item| item.base_price)
                .collect::<Vec<_>>();
            let needs = self
                .caps
                .at(index)
                .needs(rules, building, place.supply_year, &prices)?;
            workshop_lacks(rules, building, &needs, &prices, &projected.stock)?.room(good)?
        } else {
            let firewood = self.firewood(index, good)?;
            target.saturating_sub(projected.stock[good].saturating_sub(firewood))
        };
        let offer = offered.min(lacking);
        projected.building_accepts(rules, building, good, offer, &self.caps.at(index))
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

    /// As [`Self::source_room`], once the units in `opened`, by good, have left the store.
    pub(super) fn source_room_without(
        &self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
        opened: &[u64],
    ) -> Result<u64, DataError> {
        let mut projected = self.projected_stock(rules, place, source)?;
        projected.take_out(opened)?;
        let caps = self.caps.at(source);
        projected.own_make_accepts(rules, &place.buildings[source], good, u64::MAX, &caps)
    }

    /// How much of `units` of a building's own make past its store would find room today, as [`Self::route_from`] sends it (CK-822).
    /// The day's receipts count, and nothing is booked.
    pub(super) fn room_past_store(
        &self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
        units: u64,
    ) -> Result<u64, DataError> {
        let rooms = HeldRooms {
            receipts: self,
            rules,
            place,
            good,
        };
        let mut reckoned = Reckoned::new(&rooms, good, units);
        for index in 0..place.buildings.len() {
            let room = self.downstream_received(rules, place, source, index, good, u64::MAX)?;
            reckoned.taken_by(index, room);
        }
        let owners = self.owners(place)?;
        Ok(units - reckoned.past_store(source, &owners, &crate::LiveCaps)?)
    }

    fn owners(&self, place: &PlaceState) -> Result<Rc<Vec<Vec<u64>>>, DataError> {
        match &self.homes {
            Some(homes) => Ok(homes.owners.clone()),
            None => owners_of(place),
        }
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

    /// What a building still wants of a dug good: its year's target less what it holds with today's receipts, as far as it has room.
    pub(super) fn order_room(
        &self,
        rules: &Rules,
        place: &PlaceState,
        index: usize,
        good: usize,
    ) -> Result<u64, DataError> {
        let building = &place.buildings[index];
        if building.abandoned
            || building.storehouse_accounts.is_some()
            || building.storage.is_some()
        {
            return Ok(0);
        }
        let caps = self.caps.at(index);
        let mut held = building.stock[good];
        add(&mut held, self.today_own_make[index][good])?;
        add(&mut held, self.building_other[index][good])?;
        let lacks = caps.target(rules, building, good)?.saturating_sub(held);
        if lacks == 0 {
            return Ok(0);
        }
        self.projected_stock(rules, place, index)?
            .building_accepts(rules, building, good, lacks, &caps)
    }

    /// Book units dug for a building, which it has room for.
    pub(super) fn receive_dug(
        &mut self,
        index: usize,
        good: usize,
        units: u64,
    ) -> Result<(), DataError> {
        add(&mut self.building_other[index][good], units)
    }

    /// The homes' part of a day's wood on schedule (CK-760), then the first two
    /// hops of the daily route, updating the receipts before another output can
    /// compete for the same room. Return the undelivered part.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules.
    pub fn route_operational(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        part: &mut WorkersPart,
        source: usize,
        origin: Origin,
        (good, amount): (usize, u64),
    ) -> Result<u64, DataError> {
        // A recipe draws wood from any maker's store, so the homes take their part before the maker stores its own.
        let left = self.cover_homes(
            rules,
            place,
            (source, origin),
            (good, amount),
            Cover::Schedule,
        )?;
        let mut remaining = self.keep_own_make(rules, place, source, good, left)?;
        if remaining == 0 {
            return Ok(0);
        }
        remaining -= self.pay_beyond(rules, place, part, source, good)?;

        // Measure each receiver on the same snapshot, including today's receipts.
        let mut rooms = Vec::new();
        for index in 0..place.buildings.len() {
            let room = self.downstream_received(rules, place, source, index, good, u64::MAX)?;
            if room > 0 {
                rooms.push((index, room));
            }
        }
        self.share_out(good, rooms, remaining)
    }

    /// What the store cannot hold of the workers' part goes to their homes today, as pay, as far as they have room (CK-796). Returns what
    /// they took. The rest has left the part and goes on as the owners'.
    fn pay_beyond(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        part: &mut WorkersPart,
        source: usize,
        good: usize,
    ) -> Result<u64, DataError> {
        if part.coming(source, good) == 0 {
            return Ok(0);
        }
        let mut held = own_stock(&place.buildings[source], good);
        for received in [&self.today_own_make, &self.building_other, &self.stacked] {
            add(&mut held, received[source][good])?;
        }
        let mut taken = 0;
        for (pop, units) in part.beyond(source, good, held)?.into_iter().enumerate() {
            let received = self.receive_home(rules, place, pop, good, units)?;
            part.paid(source, good, pop, received)?;
            taken += received;
        }
        Ok(taken)
    }

    /// Hold goods for a home's own stores, up to what it has room for, and return how much that is.
    fn receive_home(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        home: usize,
        good: usize,
        units: u64,
    ) -> Result<u64, DataError> {
        if units == 0 {
            return Ok(0);
        }
        let mut pop = place.pops[home].clone();
        let held = &mut self.pop_other[home];
        add_stock(&mut pop.stock, held)?;
        let received = units - receive_pop(rules, &mut pop, good, units)?;
        add(&mut held[good], received)?;
        Ok(received)
    }

    /// Whether a home has room for one more unit of a good, with it or in its account at a storehouse, past today's receipts.
    pub(super) fn home_takes(
        &self,
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        good: usize,
    ) -> Result<bool, DataError> {
        let rooms = HeldRooms {
            receipts: self,
            rules,
            place,
            good,
        };
        if rooms.home(pop)? > 0 {
            return Ok(true);
        }
        for (index, building) in place.buildings.iter().enumerate() {
            if building.storehouse_accounts.is_some() && rooms.storehouse(index, Some(pop))? > 0 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// One unit that the source made today goes straight to a home that it is owed to (CK-816). It counts as made there and never as kept.
    /// Returns whether the home had room.
    pub(super) fn pay_home(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        (source, good): (usize, usize),
        pop: usize,
    ) -> Result<bool, DataError> {
        let mut unit = HeldSurplus {
            receipts: self,
            rules,
            place,
            good,
            left: 1,
        };
        unit.give_pop(pop)?;
        for (index, building) in place.buildings.iter().enumerate() {
            if building.storehouse_accounts.is_some() {
                unit.give_account(index, pop)?;
            }
        }
        let paid = unit.left == 0;
        if paid {
            add(&mut self.today_made[source][good], 1)?;
        }
        Ok(paid)
    }

    /// Put into the source's own store what it takes, and return the rest.
    fn keep_own_make(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
        amount: u64,
    ) -> Result<u64, DataError> {
        let accepted = self.source_received(rules, place, source, good, amount)?;
        add(&mut self.today_own_make[source][good], accepted)?;
        Ok(amount - accepted)
    }

    /// What each craft workshop beside `source` still takes of `good` for its month of work, with today's receipts booked.
    pub(super) fn month_rooms(
        &self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
    ) -> Result<Vec<(usize, u64)>, DataError> {
        let prices = rules
            .goods
            .iter()
            .map(|item| item.base_price)
            .collect::<Vec<_>>();
        let mut rooms = Vec::new();
        for (index, building) in place.buildings.iter().enumerate() {
            let caps = self.caps.at(index);
            if index == source
                || building.abandoned
                || !is_craft_workshop(&building.kind)
                || caps.target(rules, building, good)? == 0
            {
                continue;
            }
            let projected = self.projected_stock(rules, place, index)?;
            let lacks = workshop_month(
                rules,
                building,
                place.supply_year,
                &prices,
                &projected.stock,
            )?
            .room(good)?;
            let room = projected.building_accepts(rules, building, good, lacks, &caps)?;
            if room > 0 {
                rooms.push((index, room));
            }
        }
        Ok(rooms)
    }

    /// A workshop's main good fills its own store first, then the months of the workshops beside it. It goes nowhere else.
    pub(super) fn route_main_good(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
        amount: u64,
    ) -> Result<u64, DataError> {
        add(&mut self.today_made[source][good], amount)?;
        let remaining = self.keep_own_make(rules, place, source, good, amount)?;
        if remaining == 0 {
            return Ok(0);
        }
        let rooms = self.month_rooms(rules, place, source, good)?;
        self.share_out(good, rooms, remaining)
    }

    /// Share `remaining` among the receivers, each up to its room, and return what none of them takes.
    fn share_out(
        &mut self,
        good: usize,
        mut rooms: Vec<(usize, u64)>,
        mut remaining: u64,
    ) -> Result<u64, DataError> {
        let total = rooms
            .iter()
            .map(|&(_, room)| u128::from(room))
            .sum::<u128>();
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

    /// Give each home what it takes of a building's fuel for its need, and return the rest.
    fn cover_homes(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        (source, origin): (usize, Origin),
        (good, units): (usize, u64),
        cover: Cover,
    ) -> Result<u64, DataError> {
        let Some(homes) = &self.homes else {
            return Ok(units);
        };
        if units == 0 || !is_home_fuel(&rules.goods[good]) {
            return Ok(units);
        }
        let mut stocks = Vec::with_capacity(place.pops.len());
        for (pop, waiting) in place.pops.iter().zip(&self.pop_other) {
            let mut stock = pop.stock.clone();
            add_stock(&mut stock, waiting)?;
            stocks.push(stock);
        }
        let day = homes.of_lot(place, origin);
        let building = &place.buildings[source];
        let takers = Homes {
            pops: &place.pops,
            stocks,
            owners: &homes.owners[source],
        };
        let lot = (good, units);
        let shares = match cover {
            Cover::Schedule => homes.schedule.shares(rules, &day, building, takers, lot)?,
            Cover::Need(rounds) => {
                crate::fuel::surplus_shares_in(&day, rounds, rules, building, takers, lot, None)?
            }
        };
        let mut left = units;
        for (waiting, share) in self.pop_other.iter_mut().zip(shares) {
            add(&mut waiting[good], share)?;
            left -= share;
        }
        Ok(left)
    }

    #[cfg(test)]
    pub(super) fn route(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        good: usize,
        amount: u64,
    ) -> Result<u64, DataError> {
        let mut part = WorkersPart::new(rules, place)?;
        self.route_from(
            rules,
            place,
            &mut part,
            (source, Origin::Raw),
            (good, amount),
            None,
        )
    }

    /// The day's own output of a building, of which its workers have no part.
    #[cfg(test)]
    pub(super) fn route_alone(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        origin: Origin,
        lot: (usize, u64),
    ) -> Result<u64, DataError> {
        let mut part = WorkersPart::new(rules, place)?;
        self.route_output(rules, place, &mut part, source, origin, lot)
    }

    /// How much of `offered` surplus a building would take, with all that has come today.
    fn surplus_room(
        &self,
        rules: &Rules,
        place: &PlaceState,
        index: usize,
        good: usize,
        offered: u64,
    ) -> Result<u64, DataError> {
        let building = &place.buildings[index];
        let stock = self.projected_stock(rules, place, index)?;
        let offered = open_to_surplus(
            rules,
            building,
            &stock.stock,
            good,
            offered,
            &crate::LiveCaps,
        )?;
        stock.building_accepts(rules, building, good, offered, &self.caps.at(index))
    }

    /// What the workshops leave of a lot: for the homes' need, and for the salt pans if it is wood of a camp. Containers are asked for after
    /// today's fires where the homes have had their part on schedule, and else after all their need (CK-823). Wood for the pans' own fires
    /// always comes after all their need (CK-836).
    fn cover_homes_and_boilers(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        (source, origin): (usize, Origin),
        (good, units): (usize, u64),
        boilers: Option<&mut SaltContainers>,
    ) -> Result<u64, DataError> {
        let from = (source, origin);
        let building = &place.buildings[source];
        let (Some(homes), Some(boilers)) = (
            &self.homes,
            boilers.filter(|boilers| origin == Origin::Raw && boilers.take_from(building, good)),
        ) else {
            return self.cover_homes(rules, place, from, (good, units), Cover::Need(Rounds::All));
        };
        let today = homes.day;
        let scheduled =
            homes
                .schedule
                .applies(rules, &homes.of_lot(place, origin), building, good)?;
        let (before, later) = if scheduled {
            (Rounds::Today, Some(Rounds::Later))
        } else {
            (Rounds::All, None)
        };
        let mut left = self.cover_homes(rules, place, from, (good, units), Cover::Need(before))?;
        left = self.supply_boilers(rules, place, today, (good, left), boilers)?;
        if let Some(later) = later {
            left = self.cover_homes(rules, place, from, (good, left), Cover::Need(later))?;
        }
        self.fire_boilers(rules, place, source, today, (good, left), boilers)
    }

    /// Send the boilers what containers they still need of a lot, as far as their buildings have room, and return the rest.
    fn supply_boilers(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        day: Date,
        (good, units): (usize, u64),
        boilers: &mut SaltContainers,
    ) -> Result<u64, DataError> {
        if units == 0 {
            return Ok(0);
        }
        let offers = boilers.offers(day, |index| {
            Ok(self.lying_for_boilers(rules, place, index, good)?.spare)
        })?;
        let rooms = self.rooms_of(rules, place, good, offers)?;
        let (got, left) = self.send_to(good, units, rooms)?;
        for (index, units) in got {
            boilers.sent(index, units)?;
        }
        Ok(left)
    }

    /// Hold a building's output for the day: the homes' part on schedule, the building, the local workplaces that lack the good and the
    /// homes' need of fuel, then the building's owners and the common steps (CK-661). Returns what nobody took.
    fn route_from(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        part: &mut WorkersPart,
        (source, origin): (usize, Origin),
        (good, amount): (usize, u64),
        boilers: Option<&mut SaltContainers>,
    ) -> Result<u64, DataError> {
        add(&mut self.today_made[source][good], amount)?;
        let left = self.route_operational(rules, place, part, source, origin, (good, amount))?;
        let lot = (good, left);
        let left = self.cover_homes_and_boilers(rules, place, (source, origin), lot, boilers)?;
        self.share_surplus(rules, place, source, (good, left))
    }

    /// Hold what is left of a lot for the building's owners and the common steps, and return what nobody took.
    fn share_surplus(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        (good, left): (usize, u64),
    ) -> Result<u64, DataError> {
        if left == 0 {
            return Ok(0);
        }
        let owners = self.owners(place)?;
        let mut goods = HeldSurplus {
            receipts: self,
            rules,
            place,
            good,
            left,
        };
        if owners[source].iter().all(|share| *share == 0) {
            for pop in goods.alms_order()? {
                goods.give_pop(pop)?;
            }
            goods.give_common_stock()?;
            return Ok(goods.left);
        }
        let parts = largest_remainder(left, &owners[source]).map_err(error)?;
        let mut unplaced = 0;
        for (owner, units) in parts.into_iter().enumerate() {
            goods.left = units;
            goods.give_pop(owner)?;
            place_surplus(
                &mut goods,
                &Route {
                    giver: owner,
                    shares: &owners,
                    left_out: Some(source),
                    no_alms: &[],
                    accounts: true,
                    reach: Reach::Voucher,
                },
                &crate::LiveCaps,
            )?;
            unplaced += goods.left;
        }
        goods.left = unplaced;
        give_away(&mut goods, Some(source), None, &[])?;
        Ok(goods.left)
    }

    /// Route the day's own output of a building and return what is lost. Wood and turf that nobody has room for stay stacked at
    /// their maker (CK-686).
    pub(super) fn route_output(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        part: &mut WorkersPart,
        source: usize,
        origin: Origin,
        lot: (usize, u64),
    ) -> Result<u64, DataError> {
        self.route_and_stack(rules, place, part, (source, origin), lot, None)
    }

    /// The same for what a building cuts, digs or gathers, of which the boilers of the place are offered containers.
    pub(super) fn route_cut(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        part: &mut WorkersPart,
        source: usize,
        lot: (usize, u64),
        boilers: &mut SaltContainers,
    ) -> Result<u64, DataError> {
        self.route_and_stack(
            rules,
            place,
            part,
            (source, Origin::Raw),
            lot,
            Some(boilers),
        )
    }

    fn route_and_stack(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        part: &mut WorkersPart,
        (source, origin): (usize, Origin),
        (good, amount): (usize, u64),
        boilers: Option<&mut SaltContainers>,
    ) -> Result<u64, DataError> {
        let left = self.route_from(
            rules,
            place,
            part,
            (source, origin),
            (good, amount),
            boilers,
        )?;
        if left == 0 || !stacks(rules, place, source, good) {
            return Ok(left);
        }
        add(&mut self.stacked[source][good], left)?;
        Ok(0)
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
        monthly_make.firewood.put_all(&self.coming)?;
        for (building, projected) in place.buildings.iter_mut().zip(buildings) {
            building.stock = projected.stock;
            building.storehouse_accounts = projected.storehouse_accounts;
        }
        for (pop, stock) in place.pops.iter_mut().zip(pops) {
            pop.stock = stock;
        }
        monthly_make.part.arrive(place)
    }
}

/// Whether a good that finds no room is stacked at its maker (CK-686).
fn stacks(rules: &Rules, place: &PlaceState, source: usize, good: usize) -> bool {
    rules.goods[good].stack_spoil_ppm.is_some()
        && place.buildings[source].storehouse_accounts.is_none()
}

/// What the day's receipts have left of each store's room for a good.
struct HeldRooms<'a> {
    receipts: &'a Receipts,
    rules: &'a Rules,
    place: &'a PlaceState,
    good: usize,
}

impl Rooms for HeldRooms<'_> {
    fn rules(&self) -> &Rules {
        self.rules
    }

    fn buildings(&self) -> &[BuildingState] {
        &self.place.buildings
    }

    fn home(&self, pop: usize) -> Result<u64, DataError> {
        let home = &self.place.pops[pop];
        let mut stock = home.stock.clone();
        add_stock(&mut stock, &self.receipts.pop_other[pop])?;
        let size = crate::HomeSize::of(self.rules, home)?;
        pop_store_accepts(self.rules, size, &stock, self.good, u64::MAX)
    }

    fn building(&self, index: usize) -> Result<u64, DataError> {
        self.receipts
            .surplus_room(self.rules, self.place, index, self.good, u64::MAX)
    }

    fn storehouse(&self, index: usize, account: Option<usize>) -> Result<u64, DataError> {
        self.receipts
            .projected_stock(self.rules, self.place, index)?
            .storehouse_accepts(
                self.rules,
                &self.place.buildings[index],
                account,
                self.good,
                u64::MAX,
                &self.receipts.caps.at(index),
            )
    }

    fn alms_order(&self, given: &StorehouseAccounts) -> Result<Vec<usize>, DataError> {
        self.receipts
            .alms_order_with(self.rules, self.place, Some(given))
    }
}

/// A surplus of the day's output. It fits what the day's receipts have left, and waits with them for the commit.
struct HeldSurplus<'a> {
    receipts: &'a mut Receipts,
    rules: &'a Rules,
    place: &'a PlaceState,
    good: usize,
    left: u64,
}

impl HeldSurplus<'_> {
    /// Offer everything left to the common stock of the place's first storehouse. Only an ownerless building's goods go there.
    fn give_common_stock(&mut self) -> Result<(), DataError> {
        let Some(index) = self
            .place
            .buildings
            .iter()
            .position(|building| building.storehouse_accounts.is_some())
        else {
            return Ok(());
        };
        let received = self.storehouse_room(index, None)?;
        add(
            &mut self.receipts.building_other[index][self.good],
            received,
        )?;
        self.left -= received;
        Ok(())
    }

    fn storehouse_room(&self, index: usize, account: Option<usize>) -> Result<u64, DataError> {
        self.receipts
            .projected_stock(self.rules, self.place, index)?
            .storehouse_accepts(
                self.rules,
                &self.place.buildings[index],
                account,
                self.good,
                self.left,
                &self.receipts.caps.at(index),
            )
    }
}

impl Surplus for HeldSurplus<'_> {
    fn rules(&self) -> &Rules {
        self.rules
    }

    fn buildings(&self) -> &[BuildingState] {
        &self.place.buildings
    }

    fn good(&self) -> usize {
        self.good
    }

    fn left(&self) -> u64 {
        self.left
    }

    fn room(&self, index: usize) -> Result<u64, DataError> {
        self.receipts
            .surplus_room(self.rules, self.place, index, self.good, self.left)
    }

    fn give_building(&mut self, index: usize, offered: u64) -> Result<(), DataError> {
        if offered == 0 {
            return Ok(());
        }
        let received = self.room(index)?.min(offered);
        add(
            &mut self.receipts.building_other[index][self.good],
            received,
        )?;
        self.left -= received;
        Ok(())
    }

    fn give_account(&mut self, index: usize, pop: usize) -> Result<(), DataError> {
        if self.left == 0 {
            return Ok(());
        }
        let received = self.storehouse_room(index, Some(pop))?;
        if received > 0 {
            add(
                &mut self.receipts.account_other[index][pop][self.good],
                received,
            )?;
            self.left -= received;
        }
        Ok(())
    }

    fn give_pop(&mut self, index: usize) -> Result<(), DataError> {
        if self.left == 0 {
            return Ok(());
        }
        let (rules, place) = (self.rules, self.place);
        self.left -= self
            .receipts
            .receive_home(rules, place, index, self.good, self.left)?;
        Ok(())
    }

    fn alms_order(&self) -> Result<Vec<usize>, DataError> {
        self.receipts.historical_alms_order(self.rules, self.place)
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
