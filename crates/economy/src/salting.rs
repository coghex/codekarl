//! Salting meat, which goes no further than what a place still wants of it (CK-835).
//!
//! A place's homes order so much salted meat for a year after their fresh food. The place keeps that one number until its next look. What is
//! there already comes off it, and the rest is the room that all its salters share.

use ck_sim::exact_ratio::ExactRatio as Q;

use crate::{
    BuildingState, BuildingType, DataError, JobPool, Method, PlaceState, Recipe, Rules,
    contracts::{PlaceEstateLocks, Resource},
    fractions::Fraction,
    missing_data, workshop_store,
};

/// What the work makes.
pub const GOOD: &str = "salted_meat";

/// Whether the levels of a method salt meat.
#[must_use]
pub fn salts(method: &Method) -> bool {
    method.id == "meat_salting"
}

/// The place of salted meat among the goods, if the rules have it.
#[must_use]
pub fn good(rules: &Rules) -> Option<usize> {
    rules.goods.iter().position(|good| good.id == GOOD)
}

/// The pounds of salted meat that a batch makes.
fn pounds_a_batch(recipe: &Recipe) -> Option<Q> {
    let milli = *recipe.outputs_milli.get(GOOD)?;
    (milli > 0).then(|| Q::from_unsigned(milli.into(), 1000))
}

/// The most batches whose salted meat finds `room`, in pounds. None for a recipe that makes none.
#[must_use]
pub fn batches_for(recipe: &Recipe, room: &Q) -> Option<Q> {
    Some(room / pounds_a_batch(recipe)?)
}

/// What is left of a `room` once some batches are made.
#[must_use]
pub fn less_batches(recipe: &Recipe, room: &Q, batches: &Q) -> Q {
    pounds_a_batch(recipe).map_or_else(
        || room.clone(),
        |pounds| (room - batches * pounds).max(Q::ZERO),
    )
}

/// The room that a forecast has for salted meat, and what it has made of it.
#[derive(Clone, Debug, Default)]
pub struct Forecast {
    /// The pounds that it may make in all. None for a forecast that goes by no orders.
    room: Option<Q>,
    made: Q,
    /// The most that it had made at any time, trials with other tools among it.
    reach: Q,
    /// The days of salting that its hands get through at the speed of their tools, if nothing else is short.
    able: Q,
}

/// The levels of a building that salt, and the days of work a day that each gets out of its hands, in thousandths under its `manager`.
/// One that stands idle counts in full: what it wants is what it needs to start again.
pub(crate) fn hands(
    def: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[Q],
    manager: u64,
) -> Result<Vec<(usize, Q)>, DataError> {
    let mut hands = Vec::new();
    for (level, record) in building.level_records.iter().enumerate() {
        let method = def.methods.get(record.method as usize);
        let Some(method) = method.filter(|method| salts(method)) else {
            continue;
        };
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        let days = crate::attributed_job_days_exact(def, building, pools, staffed, producer)?;
        let days = if days[level] > Q::ZERO {
            &days[level] * Q::from_unsigned(manager.into(), 1000)
        } else {
            let mut jobs = method.jobs.iter().filter(|job| job.id == producer);
            jobs.next()
                .map_or(Q::ZERO, |job| record.places_of(job.places).into())
        };
        hands.push((level, days));
    }
    Ok(hands)
}

impl Forecast {
    /// An empty forecast that may make no more than `room`, where there is one.
    #[must_use]
    pub fn within(room: Option<Q>) -> Self {
        Self {
            room,
            ..Self::default()
        }
    }

    /// The pounds that it has made.
    #[must_use]
    pub const fn made(&self) -> &Q {
        &self.made
    }

    /// Whether it would be the same with this `room`: it never came to more.
    #[must_use]
    pub fn fits(&self, room: &Q) -> bool {
        self.reach <= *room
    }

    /// The most batches that it may still make. None if nothing limits them.
    #[must_use]
    pub fn batches_left(&self, recipe: &Recipe) -> Option<Q> {
        batches_for(recipe, &(self.room.as_ref()? - &self.made))
    }

    /// Count the salted meat of these batches, where the recipe makes some.
    pub fn make(&mut self, recipe: &Recipe, batches: &Q) {
        if let Some(pounds) = pounds_a_batch(recipe) {
            self.made += batches * pounds;
            self.reach = self.reach.clone().max(self.made.clone());
        }
    }

    /// Count a month of so many days for these `hands`, each level at the speed of its tools.
    pub(crate) fn count_month(&mut self, hands: &[(usize, Q)], speeds: &[Q], days: u64) {
        for (level, hands) in hands {
            self.able += hands * &speeds[*level] * Q::from(days);
        }
    }

    /// The most batches that its hands and tools can make in the time it has counted.
    #[must_use]
    pub fn able_batches(&self, recipe: &Recipe) -> Q {
        &self.able / Q::from_unsigned(recipe.work_milli.into(), 1000)
    }

    /// Give up what a trial has made since `before`. It has spent nothing, but its reach counts.
    pub(crate) fn back_to(&mut self, before: Self) {
        let reach = std::mem::take(&mut self.reach);
        *self = before;
        self.reach = reach;
    }
}

/// The whole pounds of a good that a place has free in the stores of its homes and buildings, each account once and with the workers'
/// portions.
///
/// # Errors
/// Refuses holds that are larger than what they hold.
pub fn stored(
    place: &PlaceState,
    good: usize,
    locks: &PlaceEstateLocks,
) -> Result<u128, DataError> {
    let key = u32::try_from(good).map_err(|_| invalid_stock())?;
    let mut units = 0_u128;
    let mut count = |free: Option<u64>| {
        units += u128::from(free.ok_or_else(invalid_stock)?);
        Ok::<_, DataError>(())
    };
    for (index, pop) in place.pops.iter().enumerate() {
        let own = *pop.stock.get(good).ok_or_else(invalid_stock)?;
        count(locks.personal_available(index, good, own))?;
    }
    for (index, building) in place.buildings.iter().enumerate() {
        let held = if let Some(accounts) = &building.storehouse_accounts {
            for (pop, account) in accounts.pops.iter().enumerate() {
                let own = *account.get(good).ok_or_else(invalid_stock)?;
                count(locks.account_available(index, pop, good, own))?;
            }
            &accounts.communal
        } else {
            &building.stock
        };
        let held = *held.get(good).ok_or_else(invalid_stock)?;
        count(locks.building_available(index, Resource::Good(key), held))?;
    }
    Ok(units)
}

/// The pounds of salted meat in its open calories.
#[must_use]
pub fn pounds_open(rules: &Rules, good: usize, kcal: u128) -> Q {
    match rules.goods[good].kcal {
        0 => Q::ZERO,
        of_unit => Q::from_unsigned(kcal, of_unit.into()),
    }
}

/// What a place still wants of salted meat, in pounds: its `orders` less what it has free. That is what its stores hold, what lies open
/// at home, and what is made and not delivered yet. `on_plates` is what of the open food the homes have on their plates, in calories. None
/// if the rules have no salted meat.
///
/// # Errors
/// Refuses holds that are larger than what they hold.
pub fn room(
    rules: &Rules,
    place: &PlaceState,
    orders: u128,
    locks: &PlaceEstateLocks,
    on_plates: u128,
) -> Result<Option<Q>, DataError> {
    let Some(good) = good(rules) else {
        return Ok(None);
    };
    let mut open = 0_u128;
    for pop in &place.pops {
        // A home that has not eaten yet has no pantry.
        let kcal = pop.consumption.pantry_kcal.get(good);
        open += u128::from(kcal.copied().unwrap_or(0));
    }
    let open = open.checked_sub(on_plates).ok_or_else(invalid_stock)?;
    let mut undelivered = Fraction::integer(0);
    for building in &place.buildings {
        undelivered = undelivered.add(&workshop_store::undelivered(rules, building, good)?);
    }
    let there = Q::from(stored(place, good, locks)?)
        + undelivered.to_exact_ratio() / Q::from(1000_u64)
        + pounds_open(rules, good, open);
    Ok(Some(left_of(orders, &there)))
}

/// What is left of a place's `orders` beside the pounds that are there.
#[must_use]
pub fn left_of(orders: u128, there: &Q) -> Q {
    (Q::from(orders) - there).max(Q::ZERO)
}

fn invalid_stock() -> DataError {
    missing_data("salting.stock".into(), "invalid stock of salted meat")
}

#[cfg(test)]
#[path = "salting/tests.rs"]
mod tests;
