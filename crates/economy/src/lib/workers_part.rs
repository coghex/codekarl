//! The workers' part of the food a building makes, in play: theirs from the day it is made (CK-796).
//!
//! A worker's home at a building is a home to which payday gives a wage claim there. Of each food the building makes, its thousandths for
//! labour are a count of units in its store that nobody else takes. The homes eat from it by day, and what they open comes off their pay.
//! Pay is by the wage, so the part counts for no more than the building owes its workers.

use super::{
    BTreeMap, BuildingState, Canonical, CanonicalError, DataError, Date, PlaceState, Reader, Rules,
    contracts::PlaceEstateLocks,
    daily_production::{self, HoldSplit},
    days_in_month,
    evening_keeping::store,
    largest_remainder, missing_data, owner_shares_readonly, receive_pop, record_food_receipt,
    record_shared_food_payment, spoilage, stock_receipts,
};
use crate::{bigint::Big, fractions::Fraction};

#[cfg(test)]
#[path = "workers_part_tests.rs"]
mod tests;

/// What is under one unit is counted in billionths.
const UNIT: u64 = 1_000_000_000;

fn fail() -> DataError {
    missing_data(
        "building.workers_part".into(),
        "invalid workers' part or arithmetic",
    )
}

/// The workers' part of one food.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FoodPart {
    /// Whole units in the building's store. Never more than it holds free of the estates.
    pub units: u64,
    /// The units that count today: all of them, or fewer where the workers are owed less than they are worth.
    pub counts: u64,
    /// The growth that is under one unit, in billionths.
    pub carry: u64,
}

/// The workers' part of a building's foods, and what its workers' homes have drawn since the last payday.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkersPart {
    /// By good. A food that the building made while it had workers' homes keeps its row when nothing is left in it.
    pub foods: BTreeMap<u32, FoodPart>,
    /// The worth drawn by pop slot, in thousandths of value.
    pub drawn: BTreeMap<u32, u64>,
    /// The days of the month in which worth was last drawn, by which the homes' days of work earn. Nothing since the last payday is 0.
    pub month_days: u8,
}

impl WorkersPart {
    /// The units of a food that count today.
    #[must_use]
    pub fn counts(&self, good: u32) -> u64 {
        self.foods.get(&good).map_or(0, |food| food.counts)
    }

    fn grow(&mut self, good: u32, billionths: u64) -> Option<()> {
        let food = self.foods.entry(good).or_default();
        let carry = food.carry.checked_add(billionths)?;
        food.units = food.units.checked_add(carry / UNIT)?;
        food.carry = carry % UNIT;
        Some(())
    }

    /// The store holds `free` units past the estates now. The part is never more, and what is taken from under it is gone from it.
    pub(crate) fn clip(&mut self, good: u32, free: u64) {
        if let Some(food) = self.foods.get_mut(&good) {
            food.units = food.units.min(free);
            food.counts = food.counts.min(food.units);
        }
    }

    fn take(&mut self, good: u32, units: u64) -> Option<()> {
        let food = self.foods.get_mut(&good)?;
        food.units = food.units.checked_sub(units)?;
        food.counts = food.counts.checked_sub(units)?;
        Some(())
    }

    /// What the building's own work takes from the part when it takes `units` of the `free` units it may take: the two sides give as they
    /// stand to each other.
    pub(crate) fn given(&self, good: u32, units: u64, free: u64) -> Option<u64> {
        let part = self.counts(good).min(free);
        if part == 0 || units == 0 {
            return Some(0);
        }
        largest_remainder(units, &[part, free - part])
            .ok()?
            .first()
            .copied()
    }

    /// The building's own work has taken `units` of the `free` units it might take.
    pub(crate) fn worked(&mut self, good: u32, units: u64, free: u64) -> Option<()> {
        let given = self.given(good, units, free)?;
        if given > 0 {
            self.take(good, given)?;
        }
        self.clip(good, free.checked_sub(units)?);
        Some(())
    }

    /// Of `before` units in the store `lost` have spoiled, and `free` are left past the estates. The part loses the same proportion, rounded
    /// down.
    pub(crate) fn spoil(&mut self, good: u32, before: u64, lost: u64, free: u64) -> Option<()> {
        if let Some(food) = self.foods.get_mut(&good) {
            for units in [&mut food.units, &mut food.counts] {
                let share = u128::from(*units) * u128::from(lost) / u128::from(before.max(1));
                *units = units.checked_sub(u64::try_from(share).ok()?)?;
            }
        }
        self.clip(good, free);
        Some(())
    }

    /// Payday has settled the month: the part and the worth drawn begin again at nothing.
    pub(crate) fn end_month(&mut self) {
        for food in self.foods.values_mut() {
            *food = FoodPart::default();
        }
        self.drawn.clear();
        self.month_days = 0;
    }

    /// `claims` of a home's wage claim have left it, with this share of the worth it had drawn. The worth goes with them to the home that got
    /// them, and ends where no home did. It is never more than the claims it goes with, so that the homes together can draw no more than the
    /// one could.
    fn move_worth(
        &mut self,
        source: u32,
        destination: Option<u32>,
        share: u64,
        claims: u64,
    ) -> Option<u64> {
        let held = self.drawn.get(&source).copied().unwrap_or(0);
        let moved = share.min(claims).min(held);
        if moved == 0 {
            return Some(0);
        }
        if moved == held {
            self.drawn.remove(&source);
        } else {
            self.drawn.insert(source, held - moved);
        }
        if let Some(destination) = destination {
            let target = self.drawn.entry(destination).or_default();
            *target = target.checked_add(moved)?;
        }
        Some(moved)
    }

    /// Whether the counts fit a building with this store and these homes.
    #[must_use]
    pub fn valid_for(&self, store: &[u64], pops: usize) -> bool {
        self.foods.iter().all(|(&good, food)| {
            food.carry < UNIT
                && food.counts <= food.units
                && store
                    .get(good as usize)
                    .is_some_and(|&held| food.units <= held)
        }) && self
            .drawn
            .iter()
            .all(|(&pop, &worth)| worth > 0 && (pop as usize) < pops)
            && ((28..=31).contains(&self.month_days)
                || (self.drawn.is_empty() && self.month_days == 0))
    }
}

/// `moved` of a home's saved claims at a building have left it. The worth it had drawn goes with them as they stand to its whole claim,
/// what is saved and what its days have earned, rounded down: the home that stays keeps the odd worth.
pub(crate) fn claims_moved(
    building: &mut BuildingState,
    worked: &daily_production::JobDays,
    index: usize,
    (source, destination): (u32, Option<u32>),
    moved: u64,
) -> Option<()> {
    let part = &building.workers_part;
    let Some(&drawn) = part.drawn.get(&source).filter(|_| moved > 0) else {
        return Some(());
    };
    let pop = usize::try_from(source).ok()?;
    let days = part.month_days.into();
    let earned = daily_production::worked_pay(worked, &building.wage_offers, index, pop, days)?;
    let whole = [&building.wage_arrears, &building.wage_current]
        .iter()
        .filter_map(|claims| claims.get(&source))
        .try_fold(moved.checked_add(earned)?, |sum, &left| {
            sum.checked_add(left)
        })?;
    let share = u128::from(drawn).checked_mul(moved.into())? / u128::from(whole);
    let share = u64::try_from(share).ok()?;
    let part = &mut building.workers_part;
    part.move_worth(source, destination, share, moved)?;
    Some(())
}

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
pub(crate) struct Crew {
    /// The owners' shares.
    owners: Vec<u64>,
    /// What payday would owe each worker's home if it came today, less the worth it has drawn.
    pub(crate) balances: Vec<u64>,
    month_days: u8,
}

impl Crew {
    /// None for a building without a worker's home.
    pub(crate) fn of(
        place: &PlaceState,
        index: usize,
        date: Date,
    ) -> Result<Option<Self>, DataError> {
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
pub(crate) struct PartDay<'a> {
    pub(crate) rules: &'a Rules,
    pub(crate) prices: &'a [u64],
    pub(crate) date: Date,
    /// The estates' holds in the building, by good.
    pub(crate) estate: &'a [HoldSplit],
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
    pub(crate) fn receive(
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
pub(crate) fn open_at_work(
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
pub(crate) struct Theirs(BTreeMap<String, (Fraction, Fraction)>);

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

    pub(crate) fn join(&mut self, other: Self) {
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
pub(crate) fn growth(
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

/// This share of `milli` thousandths of a unit, to the nearest billionth of one, so that days that add up to a unit give one.
fn billionths(share: &Fraction, milli: &Fraction) -> Result<u64, DataError> {
    let exact = share
        .mul(milli)
        .mul(&Fraction::integer((UNIT / 1000).into()));
    let twice = exact.numerator.mul(&Big::new(2)).add(&exact.denominator);
    twice
        .divmod(&exact.denominator.mul(&Big::new(2)))
        .0
        .to_u128()
        .and_then(|parts| u64::try_from(parts).ok())
        .ok_or_else(fail)
}

/// The same for goods made to order, whose exact thousandths are known (CK-877), added to `growth`.
pub(crate) fn grow_with(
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
pub(crate) fn raw_growth(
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

impl Canonical for FoodPart {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.units.encode(out)?;
        self.counts.encode(out)?;
        self.carry.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            units: u64::decode(input)?,
            counts: u64::decode(input)?,
            carry: u64::decode(input)?,
        })
    }
}

impl Canonical for WorkersPart {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.foods.encode(out)?;
        self.drawn.encode(out)?;
        self.month_days.encode(out)
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            foods: BTreeMap::decode(input)?,
            drawn: BTreeMap::decode(input)?,
            month_days: u8::decode(input)?,
        })
    }
}
