//! The workers' part of the food a building makes, in play: theirs from the day it is made (CK-796).
//!
//! A worker's home at a building is a home to which payday gives a wage claim there. Of each food the building makes, its thousandths for
//! labour are a count of units in its store that nobody else takes. The homes eat from it by day, and what they open comes off their pay.
//! Pay is by the wage, so the part counts for no more than the building owes its workers.

use crate::contracts::PlaceEstateLocks;
use crate::daily_production::HoldSplit;
use crate::fractions::Fraction;
use crate::state_records::evening::store;
#[cfg(test)]
use crate::state_records::work::UNIT;
use crate::{
    BTreeMap, BuildingState, DataError, Date, PlaceState, Rules, daily_production, days_in_month,
    largest_remainder, owner_shares_readonly, receive_pop, record_food_receipt,
    record_shared_food_payment, spoilage, stock_receipts,
};

#[cfg(test)]
#[path = "workers_part_tests.rs"]
mod tests;
pub(crate) use crate::ledger_ops::claims_moved;
pub use crate::state_records::work::FoodPart;
pub use crate::state_records::work::WorkersPart;
use crate::state_records::work::billionths;
use crate::state_records::work::fail;

/// Takes the worth a home drew off what it is owed: from earlier months first, then for this month.
pub(crate) fn less_drawn(drawn: u64, arrears: &mut u64, current: &mut u64) {
    let old = drawn.min(*arrears);
    *arrears -= old;
    *current = current.saturating_sub(drawn - old);
}

/// The month closes at a building that payday went past. What its workers' homes drew comes off the claims it has saved for them.
pub fn settle_unpaid_draws(building: &mut BuildingState) {
    let mut part = std::mem::take(&mut building.workers_part);
    for (slot, &drawn) in &part.drawn {
        let mut left = [&building.wage_arrears, &building.wage_current]
            .map(|claims| claims.get(slot).copied().unwrap_or(0));
        let [arrears, current] = &mut left;
        less_drawn(drawn, arrears, current);
        for (claims, left) in [&mut building.wage_arrears, &mut building.wage_current]
            .into_iter()
            .zip(left)
        {
            if left == 0 {
                claims.remove(slot);
            } else {
                claims.insert(*slot, left);
            }
        }
    }
    part.end_month();
    building.workers_part = part;
}

/// The homes of one building: its owners, and what each worker's home may still draw.
#[derive(Clone, Debug)]
pub struct Crew {
    /// The owners' shares.
    owners: Vec<u64>,
    /// What payday would owe each worker's home if it came today, less the worth it has drawn.
    pub balances: Vec<u64>,
    month_days: u8,
}

impl Crew {
    /// None for a building without a worker's home.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    pub fn of(place: &PlaceState, index: usize, date: Date) -> Result<Option<Self>, DataError> {
        let building = place.buildings.get(index).ok_or_else(fail)?;
        if building.abandoned {
            return Ok(None);
        }
        let (owners, abandoned) = owner_shares_readonly(place, index)?;
        if abandoned {
            return Ok(None);
        }
        let month_days = days_in_month(date.year, date.month).map_err(|_| fail())?;
        let days = u64::from(month_days);
        let worked = &place.trade.worked_days_millionths;
        let mut balances = vec![0; owners.len()];
        let mut works = false;
        for (pop, balance) in balances.iter_mut().enumerate() {
            if owners[pop] > 0 {
                continue;
            }
            let slot = u32::try_from(pop).map_err(|_| fail())?;
            let saved = |claims: &BTreeMap<u32, u64>| claims.get(&slot).copied().unwrap_or(0);
            let earned =
                daily_production::worked_pay(worked, &building.wage_offers, index, pop, days);
            let claim = saved(&building.wage_arrears)
                .checked_add(saved(&building.wage_current))
                .zip(earned)
                .and_then(|(claims, earned)| claims.checked_add(earned))
                .ok_or_else(fail)?;
            works |= claim > 0
                || building
                    .employment
                    .get(pop)
                    .is_some_and(|crew| crew.workers > 0);
            *balance = claim.saturating_sub(saved(&building.workers_part.drawn));
        }
        Ok(works.then_some(Self {
            owners,
            balances,
            month_days,
        }))
    }

    /// Books food that has gone from the part to a worker's home, as pay it has drawn: its worth off the home's balance, its calories as food
    /// in for the home and as food paid out for the owners by their shares.
    fn paid(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        index: usize,
        pop: usize,
        (good, units, price): (usize, u64, u64),
    ) -> Result<(), DataError> {
        let worth = units.checked_mul(price).ok_or_else(fail)?;
        let slot = u32::try_from(pop).map_err(|_| fail())?;
        self.balances[pop] = self.balances[pop].checked_sub(worth).ok_or_else(fail)?;
        if worth > 0 {
            let part = &mut place.buildings[index].workers_part;
            part.month_days = self.month_days;
            let drawn = part.drawn.entry(slot).or_default();
            *drawn = drawn.checked_add(worth).ok_or_else(fail)?;
        }
        record_food_receipt(rules, &mut place.pops[pop], good, units)?;
        record_shared_food_payment(rules, &mut place.pops, &self.owners, good, units)
    }
}

/// What a building's reckoning and its receipts go by on a day.
pub struct PartDay<'a> {
    /// The rules.
    pub rules: &'a Rules,
    /// The opening prices of the day.
    pub prices: &'a [u64],
    /// The day.
    pub date: Date,
    /// The estates' holds in the building, by good.
    pub estate: &'a [HoldSplit],
}

impl PartDay<'_> {
    fn price(&self, good: usize) -> Result<u64, DataError> {
        self.prices.get(good).copied().ok_or_else(fail)
    }

    /// The units of a good in the store past the estates, with `made` units more.
    fn free(&self, building: &BuildingState, good: usize, made: u64) -> Result<u64, DataError> {
        let hold = self.estate.get(good).ok_or_else(fail)?;
        store(building)
            .get(good)
            .and_then(|held| held.checked_add(made))
            .and_then(|held| held.checked_sub(hold.old)?.checked_sub(hold.made))
            .ok_or_else(fail)
    }

    /// Clips the counts to what the building holds with today's `made`, and cuts them to the wages: where the foods together are worth more
    /// than the workers' homes are owed, each counts for less by the same proportion.
    fn reckon(
        &self,
        place: &mut PlaceState,
        index: usize,
        crew: Option<&Crew>,
        made: &[u64],
    ) -> Result<(), DataError> {
        let building = &mut place.buildings[index];
        let mut part = std::mem::take(&mut building.workers_part);
        let mut worth = 0_u128;
        for (&good, food) in &mut part.foods {
            let good = usize::try_from(good).map_err(|_| fail())?;
            let made = made.get(good).copied().unwrap_or(0);
            food.units = food.units.min(self.free(building, good, made)?);
            worth = u128::from(food.units)
                .checked_mul(self.price(good)?.into())
                .and_then(|units| worth.checked_add(units))
                .ok_or_else(fail)?;
        }
        let owed = crew.map_or(0, |crew| {
            crew.balances.iter().map(|&owed| u128::from(owed)).sum()
        });
        for food in part.foods.values_mut() {
            food.counts = if crew.is_none() {
                0
            } else if worth <= owed {
                food.units
            } else {
                u128::from(food.units)
                    .checked_mul(owed)
                    .and_then(|units| u64::try_from(units / worth).ok())
                    .ok_or_else(fail)?
            };
        }
        building.workers_part = part;
        Ok(())
    }

    /// A building's receipt of what it made. `growth` is what the workers' part of each food grows by, in billionths of a unit. The part is
    /// cut to the wages before anything is sent out. Where it is more than the store can hold, what is over goes home to the workers as pay,
    /// as far as they have room, and `route` sends the rest of the make on its way.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    pub fn receive(
        &self,
        place: &mut PlaceState,
        index: usize,
        output: &[u64],
        growth: &BTreeMap<u32, u64>,
        route: impl FnOnce(&mut PlaceState, &[u64]) -> Result<(), DataError>,
    ) -> Result<(), DataError> {
        let crew = if growth.is_empty() {
            None
        } else {
            Crew::of(place, index, self.date)?
        };
        let Some(mut crew) = crew else {
            return route(place, output);
        };
        for (&good, &billionths) in growth {
            let part = &mut place.buildings[index].workers_part;
            part.grow(good, billionths).ok_or_else(fail)?;
        }
        self.reckon(place, index, Some(&crew), output)?;
        let output = self.pay_beyond(place, index, &mut crew, output)?;
        route(place, &output)?;
        self.reckon(place, index, Some(&crew), &[])
    }

    /// Sends home what the store cannot hold of the part. Returns the make that is left.
    fn pay_beyond(
        &self,
        place: &mut PlaceState,
        index: usize,
        crew: &mut Crew,
        output: &[u64],
    ) -> Result<Vec<u64>, DataError> {
        let mut left = output.to_vec();
        if place.buildings[index].storehouse_accounts.is_some() {
            return Ok(left);
        }
        // The goods come in one after another, and each takes room from the next.
        let mut stock = place.buildings[index].stock.clone();
        for (good, left) in left.iter_mut().enumerate().filter(|(_, left)| **left > 0) {
            let building = &place.buildings[index];
            let kept = stock_receipts::own_make_accepts(self.rules, building, &stock, good, *left)?;
            let key = u32::try_from(good).map_err(|_| fail())?;
            let held = self.free(building, good, kept)?;
            let over = building.workers_part.counts(key).saturating_sub(held);
            if over > 0 {
                *left -= self.send_home(place, index, crew, good, over)?;
            }
            stock[good] = stock[good].checked_add(kept).ok_or_else(fail)?;
        }
        Ok(left)
    }

    /// Divides units of the day's make among the workers' homes by their balances, each within its balance and its room, and what one cannot
    /// take among the others. Returns the units that went home.
    fn send_home(
        &self,
        place: &mut PlaceState,
        index: usize,
        crew: &mut Crew,
        good: usize,
        units: u64,
    ) -> Result<u64, DataError> {
        let key = u32::try_from(good).map_err(|_| fail())?;
        let price = self.price(good)?;
        let parts = largest_remainder(units, &crew.balances).map_err(|_| fail())?;
        let mut left = units;
        for its_part_only in [true, false] {
            for (pop, &part) in parts.iter().enumerate() {
                let wants = if its_part_only { part } else { left };
                let paid_for = crew.balances[pop].checked_div(price).unwrap_or(wants);
                let offered = wants.min(paid_for).min(left);
                if offered == 0 || crew.balances[pop] == 0 {
                    continue;
                }
                let home = &mut place.pops[pop];
                let before = home.stock[good];
                let taken = offered - receive_pop(self.rules, home, good, offered)?;
                if taken == 0 {
                    continue;
                }
                spoilage::Ages::default()
                    .transfer(
                        &mut home.consumption.stock_spoilage,
                        key,
                        taken,
                        taken,
                        before,
                        1,
                    )
                    .ok_or_else(fail)?;
                let part = &mut place.buildings[index].workers_part;
                part.take(key, taken).ok_or_else(fail)?;
                crew.paid(self.rules, place, index, pop, (good, taken, price))?;
                left -= taken;
            }
        }
        Ok(units - left)
    }
}

/// Reckons anew, before the day's make, what counts of the workers' part in every building of a place.
///
/// # Errors
/// Returns an error for inconsistent claims or stock.
pub fn begin_day(
    rules: &Rules,
    place: &mut PlaceState,
    book: &super::contracts::ContractBook,
    prices: &[u64],
    date: Date,
) -> Result<(), DataError> {
    let mut holds = None;
    for index in 0..place.buildings.len() {
        let part = &place.buildings[index].workers_part;
        if part.foods.values().all(|food| food.units == 0) {
            continue;
        }
        if holds.is_none() {
            holds = Some(PlaceEstateLocks::before_parts(place, book).ok_or_else(fail)?);
        }
        let holds = holds.as_ref().ok_or_else(fail)?;
        let estate = holds
            .building_rows(index, rules.goods.len())
            .ok_or_else(fail)?;
        let crew = Crew::of(place, index, date)?;
        let day = PartDay {
            rules,
            prices,
            date,
            estate: &estate,
        };
        day.reckon(place, index, crew.as_ref(), &[])?;
    }
    Ok(())
}

/// A worker's home opens units of the part. They are in its stock already and leave the building's store here, with their age.
pub fn open_at_work(
    rules: &Rules,
    place: &mut PlaceState,
    (index, pop): (usize, usize),
    crew: &mut Crew,
    (good, units, price): (usize, u64, u64),
    locks: &mut PlaceEstateLocks,
) -> Option<()> {
    if units == 0 {
        return Some(());
    }
    let key = u32::try_from(good).ok()?;
    let building = place.buildings.get_mut(index)?;
    let home = place.pops.get_mut(pop)?;
    let before = home.stock.get(good)?.checked_sub(units)?;
    let held = *store(building).get(good)?;
    let ages = if building.storehouse_accounts.is_some() {
        &mut building.recipe_state.communal_spoilage
    } else {
        &mut building.recipe_state.stock_spoilage
    };
    let into = &mut home.consumption.stock_spoilage;
    ages.transfer(into, key, held, units, before, 1)?;
    building.workers_part.take(key, units)?;
    let made = locks.release_part(index, key, units)?;
    if let Some(accounts) = &mut building.storehouse_accounts {
        let common = accounts.communal.get_mut(good)?;
        *common = common.checked_sub(units)?;
    }
    building.stock[good] = building.stock[good].checked_sub(units)?;
    if made > 0 {
        let this_month = building.monthly_make.get_mut(&key)?;
        *this_month = this_month.checked_sub(made)?;
        if *this_month == 0 {
            building.monthly_make.remove(&key);
        }
    }
    crew.paid(rules, place, index, pop, (good, units, price))
        .ok()
}

/// Of what a building's recipes make, the share of each good that is its workers': the share they had in the main input.
#[derive(Clone, Debug, Default)]
pub struct Theirs(BTreeMap<String, (Fraction, Fraction)>);

/// Test-fixture wrapper around `Theirs` so integration tests can pass recipe shares directly to `growth`.
#[cfg(any(test, feature = "test-fixtures"))]
pub struct TestTheirs(pub(crate) Theirs);

impl Theirs {
    /// A recipe makes these goods, and this share of its main input was the workers'.
    pub(crate) fn add(&mut self, made: BTreeMap<String, Fraction>, share: &Fraction) {
        for (id, amount) in made {
            let theirs = amount.mul(share);
            let row = self
                .0
                .entry(id)
                .or_insert_with(|| (Fraction::integer(0), Fraction::integer(0)));
            *row = (row.0.add(&amount), row.1.add(&theirs));
        }
    }

    /// Adds the amounts of other buildings to these.
    pub fn join(&mut self, other: Self) {
        for (id, (whole, theirs)) in other.0 {
            let row = self
                .0
                .entry(id)
                .or_insert_with(|| (Fraction::integer(0), Fraction::integer(0)));
            *row = (row.0.add(&whole), row.1.add(&theirs));
        }
    }

    /// None for a good that no reckoned recipe makes.
    fn share(&self, good: &str) -> Option<Fraction> {
        let (whole, theirs) = self.0.get(good)?;
        (*whole != Fraction::integer(0)).then(|| theirs.div(whole))
    }
}

/// The building's thousandths for labour.
pub(crate) fn labour(definition: &super::BuildingType) -> Fraction {
    Fraction::ratio(definition.labour_share_pm.into(), 1000)
}

/// What the workers' part of each food grows by, in billionths of a unit, when the building makes this many thousandths of each good. A
/// good that is not in `theirs` was made of nothing with a part, and goes by the building's thousandths for labour.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn growth(
    rules: &Rules,
    definition: &super::BuildingType,
    made_milli: &[u64],
    theirs: &Theirs,
) -> Result<BTreeMap<u32, u64>, DataError> {
    if definition.labour_share_pm == 0 {
        return Ok(BTreeMap::new());
    }
    let mut growth = BTreeMap::new();
    for (good, (&milli, item)) in made_milli.iter().zip(&rules.goods).enumerate() {
        if milli == 0 || item.food_value() == 0 {
            continue;
        }
        let share = theirs.share(&item.id).unwrap_or_else(|| labour(definition));
        let billionths = billionths(&share, &Fraction::integer(milli.into()))?;
        growth.insert(u32::try_from(good).map_err(|_| fail())?, billionths);
    }
    Ok(growth)
}

/// The same for goods made to order, whose exact thousandths are known (CK-877), added to `growth`.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn grow_with(
    rules: &Rules,
    definition: &super::BuildingType,
    made: &BTreeMap<String, Fraction>,
    theirs: &Theirs,
    growth: &mut BTreeMap<u32, u64>,
) -> Result<(), DataError> {
    if definition.labour_share_pm == 0 {
        return Ok(());
    }
    for (id, milli) in made {
        let good = rules.good_index_by_id(id).ok_or_else(fail)?;
        if rules.goods[good].kcal == 0 {
            continue;
        }
        let share = theirs.share(id).unwrap_or_else(|| labour(definition));
        let row = growth.entry(u32::try_from(good).map_err(|_| fail())?);
        let row = row.or_default();
        *row = row
            .checked_add(billionths(&share, milli)?)
            .ok_or_else(fail)?;
    }
    Ok(())
}

/// What the workers' part of each food grows by when the building makes these units of its own land, waters or animals.
///
/// # Errors
/// Returns an error for a state that does not fit the rules, or if an amount does not fit.
pub fn raw_growth(
    rules: &Rules,
    building: &BuildingState,
    output: &[u64],
) -> Result<BTreeMap<u32, u64>, DataError> {
    if output
        .iter()
        .zip(&rules.goods)
        .all(|(&units, item)| units == 0 || item.food_value() == 0)
    {
        return Ok(BTreeMap::new());
    }
    let definition = rules.buildings.iter().find(|kind| kind.id == building.kind);
    let milli = output
        .iter()
        .map(|units| units.checked_mul(1000).ok_or_else(fail))
        .collect::<Result<Vec<_>, _>>()?;
    growth(
        rules,
        definition.ok_or_else(fail)?,
        &milli,
        &Theirs::default(),
    )
}
