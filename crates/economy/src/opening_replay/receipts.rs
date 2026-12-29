//! Same-day receipts are isolated from physical stock until the day's commit.

use std::rc::Rc;

use super::{
    Households, add, add_stock, caps::CapTable, make::MonthMake, salt_containers::SaltContainers,
};
use crate::{
    BuildingState, DataError, Date, LandCounts, PlaceState, ReceiptCaps, Rules, alms_order,
    fuel::{Homes, Origin, Rounds, Schedule, SurplusDay, is_home_fuel},
    is_craft_workshop, owner_shares_readonly, receive_pop,
    stock_receipts::{ProjectedStock, storehouse_stock_with_communal},
    storehouse_physical_stock_checked,
    supply::reserve::{workshop_lacks, workshop_month},
};

#[derive(Clone, Debug)]
pub(super) struct Receipts {
    pub(super) today_own_make: Vec<Vec<u64>>,
    /// Everything made today, whether its building keeps it or it goes on.
    pub(super) today_made: Vec<Vec<u64>>,
    building_other: Vec<Vec<u64>>,
    /// Own make that nobody had room for, stacked at its maker. It never joins the month's make (CK-686).
    stacked: Vec<Vec<u64>>,
    pub(super) pop_other: Vec<Vec<u64>>,
    historical_food: Vec<Vec<u64>>,
    pub(super) caps: Rc<CapTable>,
    homes: Option<HomeDay>,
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
        let owners = (0..place.buildings.len())
            .map(|building| owner_shares_readonly(place, building).map(|(shares, _)| shares))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            day,
            start_month: start.month,
            owners: Rc::new(owners),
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

// Equality describes the books. Filling a shared cap table changes no receipt.
impl PartialEq for Receipts {
    fn eq(&self, other: &Self) -> bool {
        self.today_own_make == other.today_own_make
            && self.today_made == other.today_made
            && self.building_other == other.building_other
            && self.stacked == other.stacked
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
            stacked: vec![empty.clone(); place.buildings.len()],
            pop_other: vec![empty.clone(); place.pops.len()],
            historical_food: vec![empty; place.pops.len()],
            caps,
            homes: None,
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
            add_stock(&mut building.stock, &self.stacked[index])?;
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
            target.saturating_sub(projected.stock[good])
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
    pub(super) fn route_operational(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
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
        let remaining = self.keep_own_make(rules, place, source, good, left)?;
        if remaining == 0 {
            return Ok(0);
        }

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
            Cover::Need(rounds) => day.shares_in(rounds, rules, building, takers, lot, None)?,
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
        self.route_from(rules, place, source, Origin::Raw, (good, amount), None)
    }

    /// What the workshops leave of a lot: for the homes' need, and for the containers of the salt pans if it is wood of a camp (CK-823).
    /// The boilers are asked after today's fires where the homes have had their part on schedule, and else after all their need.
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
        Ok(left)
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
            let ordinary = self
                .caps
                .at(index)
                .target(rules, &place.buildings[index], good)?;
            let held = self.projected_stock(rules, place, index)?.stock[good];
            Ok(held.saturating_sub(ordinary))
        })?;
        let mut rooms = Vec::new();
        for (index, offer) in offers {
            let room = self
                .projected_stock(rules, place, index)?
                .building_accepts(
                    rules,
                    &place.buildings[index],
                    good,
                    offer,
                    &self.caps.at(index),
                )?;
            if room > 0 {
                rooms.push((index, room));
            }
        }
        let before = rooms
            .iter()
            .map(|&(index, _)| (index, self.building_other[index][good]))
            .collect::<Vec<_>>();
        let left = self.share_out(good, rooms, units)?;
        for (index, before) in before {
            boilers.sent(index, self.building_other[index][good] - before)?;
        }
        Ok(left)
    }

    fn route_from(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        origin: Origin,
        (good, amount): (usize, u64),
        boilers: Option<&mut SaltContainers>,
    ) -> Result<u64, DataError> {
        add(&mut self.today_made[source][good], amount)?;
        let left = self.route_operational(rules, place, source, origin, (good, amount))?;
        let lot = (good, left);
        let mut remaining =
            self.cover_homes_and_boilers(rules, place, (source, origin), lot, boilers)?;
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

    /// Route the day's own output of a building and return what is lost. Wood and turf that nobody has room for stay stacked at
    /// their maker (CK-686).
    pub(super) fn route_output(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        origin: Origin,
        lot: (usize, u64),
    ) -> Result<u64, DataError> {
        self.route_and_stack(rules, place, source, origin, lot, None)
    }

    /// The same for what a building cuts, digs or gathers, of which the boilers of the place are offered containers.
    pub(super) fn route_cut(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        lot: (usize, u64),
        boilers: &mut SaltContainers,
    ) -> Result<u64, DataError> {
        self.route_and_stack(rules, place, source, Origin::Raw, lot, Some(boilers))
    }

    fn route_and_stack(
        &mut self,
        rules: &Rules,
        place: &PlaceState,
        source: usize,
        origin: Origin,
        (good, amount): (usize, u64),
        boilers: Option<&mut SaltContainers>,
    ) -> Result<u64, DataError> {
        let left = self.route_from(rules, place, source, origin, (good, amount), boilers)?;
        if left == 0
            || rules.goods[good].stack_spoil_ppm.is_none()
            || place.buildings[source].storehouse_accounts.is_some()
        {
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
