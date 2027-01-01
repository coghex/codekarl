//! Digging by the day at noon: first for the owners' own buildings, then for paying orders (CK-680).

use std::cmp::Reverse;

use super::{
    BTreeMap, DataError, GroupMarket, ParticipantKind, PlaceEstateLocks, PlaceState, Rules,
    missing_data,
};
use crate::budget::Destination;
use crate::digging::{add_dug, charge, dug_in_year, most_units, same_owners};

#[cfg(test)]
mod tests;

/// The day's dug goods: which are in season, and what each place's ground allows in the year.
pub(crate) struct DigDay {
    year: u16,
    open: Vec<bool>,
    limits: Vec<Vec<u64>>,
}

impl DigDay {
    /// Reads the season of `date` and the ground of every place; a place whose land is not given digs nothing.
    pub(crate) fn new(
        rules: &Rules,
        places: &[PlaceState],
        date: crate::Date,
        lands: &BTreeMap<String, crate::LandCounts>,
    ) -> Self {
        let limits = |place: &PlaceState| {
            let limit = |dug| {
                lands
                    .get(&place.id)
                    .map_or(0, |land| crate::digging::ground_limit(dug, land))
            };
            rules.dug_goods.iter().map(limit).collect()
        };
        Self {
            year: date.year,
            open: rules
                .dug_goods
                .iter()
                .map(|dug| crate::digging::month_open(rules, dug.good, date.month))
                .collect(),
            limits: places.iter().map(limits).collect(),
        }
    }
}

/// What one place digs this noon.
pub(super) struct PlaceDigging<'a> {
    day: &'a DigDay,
    limits: &'a [u64],
    /// The place's digging buildings.
    diggers: Vec<usize>,
    /// Units by building and dug good.
    dug: Vec<Vec<u64>>,
}

impl<'a> PlaceDigging<'a> {
    pub(super) fn new(
        rules: &Rules,
        place: &PlaceState,
        day: &'a DigDay,
        global_place: usize,
    ) -> Self {
        let digs = |kind: &str| {
            rules
                .buildings
                .iter()
                .any(|item| item.id == kind && item.digs)
        };
        Self {
            day,
            limits: &day.limits[global_place],
            diggers: (0..place.buildings.len())
                .filter(|&index| digs(&place.buildings[index].kind))
                .collect(),
            dug: vec![vec![0; rules.dug_goods.len()]; place.buildings.len()],
        }
    }

    /// Units of each good dug, in the order of goods.
    pub(super) fn made(&self, rules: &Rules) -> Vec<u64> {
        let mut total = vec![0; rules.goods.len()];
        for (index, dug) in rules.dug_goods.iter().enumerate() {
            total[dug.good] = self.dug.iter().map(|building| building[index]).sum();
        }
        total
    }

    fn ground_left(&self, place: &PlaceState, dug: usize) -> u64 {
        if !self.day.open[dug] {
            return 0;
        }
        self.limits[dug].saturating_sub(dug_in_year(&place.dug_ground, dug, self.day.year))
    }

    /// Whether anybody here could dig one unit of a good now.
    fn can_dig(&self, rules: &Rules, place: &PlaceState, dug: usize) -> Result<bool, DataError> {
        for &digger in &self.diggers {
            if self.most(rules, place, digger, dug, 1)? > 0 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn most(
        &self,
        rules: &Rules,
        place: &PlaceState,
        digger: usize,
        dug: usize,
        asked: u64,
    ) -> Result<u64, DataError> {
        let state = place.buildings[digger].digging;
        most_units(
            rules.dug_goods[dug].rate,
            self.dug[digger][dug],
            asked,
            self.ground_left(place, dug),
            state.allowance,
            state.morning.saturating_sub(state.owed),
        )
    }

    /// Digs up to `asked` units into a building's store and returns how many it took.
    fn dig(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        digger: usize,
        receiver: usize,
        dug: usize,
        asked: u64,
    ) -> Result<u64, DataError> {
        let most = self.most(rules, place, digger, dug, asked)?;
        if most == 0 {
            return Ok(0);
        }
        let figures = &rules.dug_goods[dug];
        let left =
            crate::receive_building(rules, &mut place.buildings[receiver], figures.good, most)?;
        let units = most - left;
        if units == 0 {
            return Ok(0);
        }
        let before = self.dug[digger][dug];
        let cost = charge(before + units, figures.rate)? - charge(before, figures.rate)?;
        let building = &mut place.buildings[digger];
        building.digging.allowance -= cost;
        building.digging.owed += cost;
        self.dug[digger][dug] = before + units;
        crate::add_counter_units(
            &mut building.current_made,
            rules.goods.len(),
            figures.good,
            units,
            "building.current_made",
        )?;
        crate::add_counter_units(
            &mut place.counters.current.produced,
            rules.goods.len(),
            figures.good,
            units,
            "counters.produced",
        )?;
        add_dug(rules, &mut place.dug_ground, dug, self.day.year, units)?;
        Ok(units)
    }

    /// Digs what the owners' own buildings want straight into them, unpaid.
    pub(super) fn dig_for_own_buildings(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        prices: &[u64],
        locks: &PlaceEstateLocks,
    ) -> Result<(), DataError> {
        let mut possible = Vec::new();
        for dug in 0..rules.dug_goods.len() {
            if self.can_dig(rules, place, dug)? {
                possible.push(dug);
            }
        }
        if possible.is_empty() {
            return Ok(());
        }
        locks
            .validate_against(place, rules)
            .ok_or_else(|| missing_data("digging.own".into(), "invalid estate locks"))?;
        for receiver in 0..place.buildings.len() {
            let bview = locks
                .building_supply_view_unchecked(place, receiver, rules)
                .ok_or_else(|| missing_data("digging.own".into(), "invalid estate locks"))?;
            let Some(plan) = crate::budget::building_plan_for_view(
                rules, place, place, bview, receiver, prices,
            )?
            else {
                continue;
            };
            if possible
                .iter()
                .all(|&dug| plan.wants[rules.dug_goods[dug].good] == 0)
            {
                continue;
            }
            let mut diggers = Vec::new();
            for &digger in &self.diggers {
                if digger == receiver || same_owners(place, digger, receiver)? {
                    diggers.push(digger);
                }
            }
            for &dug in &possible {
                let mut want = plan.wants[rules.dug_goods[dug].good];
                diggers.sort_by_key(|&digger| {
                    let allowance = place.buildings[digger].digging.allowance;
                    (digger != receiver, Reverse(allowance), digger)
                });
                for &digger in &diggers {
                    if want == 0 {
                        break;
                    }
                    want -= self.dig(rules, place, digger, receiver, dug, want)?;
                }
            }
        }
        Ok(())
    }
}

/// One household's funded order of one dug good for one of its buildings.
struct Order {
    place: usize,
    pop: usize,
    dug: usize,
    units: u64,
}

impl GroupMarket<'_> {
    /// Digs for orders that a household's budget pays for, into the digger's own store, for its owners to sell.
    ///
    /// Budgets and paid wishes are fixed by now and do not count what is dug.
    pub(super) fn dig_for_paying_orders(
        &mut self,
        digging: &mut [PlaceDigging<'_>],
    ) -> Result<(), DataError> {
        if digging.iter().all(|place| place.diggers.is_empty()) {
            return Ok(());
        }
        let orders = self.dug_orders(digging)?;
        let mut fresh = BTreeMap::<(usize, usize, usize), u64>::new();
        for order in orders {
            let mut left = order.units;
            for (place, digger) in self.order_diggers(digging, &order)? {
                if left == 0 {
                    break;
                }
                let units = digging[place].dig(
                    self.rules,
                    &mut self.places[place],
                    digger,
                    digger,
                    order.dug,
                    left,
                )?;
                if units > 0 {
                    self.dug_places[place] = true;
                }
                left -= units;
                *fresh.entry((place, digger, order.dug)).or_default() += units;
            }
        }
        for ((place, digger, dug), units) in fresh {
            let (weights, _) = crate::owner_shares_readonly(&self.places[place], digger)?;
            let shares = crate::ownership_shares::wide_shares(u128::from(units), &weights)
                .map_err(|problem| missing_data("digging.shares".into(), problem))?;
            let good = self.rules.dug_goods[dug].good;
            for (pop, share) in shares.into_iter().enumerate() {
                if share > 0 {
                    self.days[place].parts.spare[digger][pop][good] += share;
                    self.record_pop_building(place, pop, digger);
                }
            }
        }
        Ok(())
    }

    /// The orders to dig for, before anything is dug: none of a household that can still buy the good from somebody else.
    fn dug_orders(&self, digging: &[PlaceDigging<'_>]) -> Result<Vec<Order>, DataError> {
        let mut orders = Vec::new();
        let mut sellers = vec![None::<Vec<usize>>; self.rules.dug_goods.len()];
        for (place, day) in self.days.iter().enumerate() {
            let mut funded = BTreeMap::<(usize, usize, usize), u128>::new();
            for (pop, rows) in day.book.funded.iter().flatten().enumerate() {
                for row in rows.iter().filter(|row| row.funded > 0) {
                    let Destination::BuildingInput { building, good } = row.destination else {
                        continue;
                    };
                    let dug = self.rules.dug_goods.iter().position(|dug| dug.good == good);
                    if let Some(dug) = dug.filter(|&dug| digging[place].day.open[dug]) {
                        *funded.entry((building, pop, dug)).or_default() += row.funded;
                    }
                }
            }
            for ((_, pop, dug), units) in funded {
                if sellers[dug].is_none() {
                    let good = self.rules.dug_goods[dug].good;
                    let mut offer = Vec::new();
                    for part in 0..self.participants.len() {
                        if self.participant_surplus(part, good)? > 0 {
                            offer.push(part);
                        }
                    }
                    sellers[dug] = Some(offer);
                }
                let offered = sellers[dug].iter().flatten().any(|&seller| {
                    let seller = self.participants[seller];
                    let own =
                        seller.local_place == place && seller.kind == ParticipantKind::Pop(pop);
                    !own && self.in_reach(place, seller.local_place)
                });
                if !offered {
                    orders.push(Order {
                        place,
                        pop,
                        dug,
                        units: u64::try_from(units).unwrap_or(u64::MAX),
                    });
                }
            }
        }
        Ok(orders)
    }

    /// Those of the buyer's place in which the household has a share, then all others in reach, each with the largest allowance first.
    fn order_diggers(
        &self,
        digging: &[PlaceDigging<'_>],
        order: &Order,
    ) -> Result<Vec<(usize, usize)>, DataError> {
        let mut ranked = Vec::new();
        for (place, here) in digging.iter().enumerate() {
            if !self.in_reach(order.place, place) {
                continue;
            }
            for &digger in &here.diggers {
                if here.most(self.rules, &self.places[place], digger, order.dug, 1)? == 0 {
                    continue;
                }
                let (shares, _) = crate::owner_shares_readonly(&self.places[place], digger)?;
                if shares.iter().all(|&share| share == 0) {
                    continue;
                }
                let own = place == order.place && shares[order.pop] > 0;
                let allowance = self.places[place].buildings[digger].digging.allowance;
                ranked.push((!own, Reverse(allowance), place, digger));
            }
        }
        ranked.sort_unstable();
        Ok(ranked
            .into_iter()
            .map(|(.., place, digger)| (place, digger))
            .collect())
    }

    pub(super) fn in_reach(&self, buyer: usize, seller: usize) -> bool {
        buyer == seller || self.local_adj[buyer][seller]
    }
}
