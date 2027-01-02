//! The food plan of one home: what it lacks by day for a year, the grain it has, and what of that is free (CK-894).

use super::{
    Delivery, Gap, GrainPlace, GrainSource, UsableGrain,
    cover::{self, Food, Part},
    hold::{self, Hold, Lack, Lot, Wear},
    joint,
    runs::Runs,
    work::HomeWork,
};
use crate::{
    BuildingState, DataError, Good, PlaceState, Rules,
    contracts::PlaceEstateLocks,
    food_energy,
    food_lots::{FoodLots, HomeFood},
    home_goods::HomeParts,
    missing_data, spoilage,
};
use ck_sim::exact_ratio::ExactRatio;
use std::sync::{Arc, OnceLock};

pub(super) fn fail() -> DataError {
    missing_data("food_plan".into(), "invalid food plan or arithmetic")
}

/// A lot of food of the home, and what of it is already on its way to a mill.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
    at: GrainSource,
    lot: Lot,
    claimed: ExactRatio,
}

impl Source {
    /// The whole units that claims have begun.
    fn begun(&self) -> Option<u64> {
        u64::try_from(self.claimed.ceil().to_integer()).ok()
    }

    /// The lot without the units that claims have begun. They lie there and lose until the mill takes them.
    fn left(&self) -> Option<Lot> {
        self.lot.without(self.begun()?)
    }
}

/// All that a home's plan is made of. Two states of a place in which these are the same have the same plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Facts {
    burn: u64,
    /// What it has eaten today of its burn.
    spent: u64,
    /// The days to the end of the harvest month.
    harvest: u64,
    /// The days of the whole plan.
    days: u64,
    /// What comes in and goes out by day without the flour of the deliveries, if all of them come.
    runs: Runs,
    /// All the food that is ready to eat, by good.
    ready: Vec<Food>,
    /// The kcal of it in its own store and accounts, opened food included, as whoever counts them in this place finds them. Where the place
    /// still has what estates hold there, that is among them.
    own: u128,
    /// What last resorts have left of their bushels, by good. Only the next last resort may eat it, and it eats it first (CK-895).
    opened: Vec<Food>,
    /// Its unmilled grain. Nothing of it is claimed yet.
    sources: Vec<Source>,
    /// The deliveries that it was promised, and the flour that each would bring.
    work: HomeWork,
    flour: Vec<Food>,
}

/// The food plan of one home from today for the twelve months to come. Only what it keeps for its last resort ends with the harvest month.
///
/// The grain in it has one balance: what is claimed for a mill, what is kept for the last resort, and what is free. Nothing in it is saved.
/// It is made once for a state of the place, and every reader of the home's food has the same one: the ordinary order, the hungry line, the
/// alms, the tools and the free grain.
#[derive(Clone, Debug)]
pub struct HomePlan {
    facts: Facts,
    sources: Vec<Source>,
    /// The deliveries that stand, and the flour of the history that gives way to them.
    work: HomeWork,
    /// Its ready food and their flour, in the order in which they are eaten.
    foods: Vec<Food>,
    /// What the food that comes in leaves it lacking on all the days of the plan.
    lacks: Vec<Lack>,
    /// The meals that its ordinary food leaves out on them.
    missing: Vec<Lack>,
    held: OnceLock<Hold>,
}

impl HomePlan {
    /// The plan of a home with its own store and accounts as `place` has them, less what estates hold there and what is already drawn from
    /// each of them, with its `lots` in the buildings, if they are not those of the place as it stands, and with the deliveries that the
    /// place has accepted. None where no grain must be milled, and for a home that nobody eats in.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn of(
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        lots: Option<&FoodLots>,
        drawn: Option<&[HomeParts]>,
    ) -> Result<Option<Arc<Self>>, DataError> {
        if !rules.milling_active() {
            return Ok(None);
        }
        let burn = food_energy::household_burn(rules, place, pop)
            .ok_or_else(fail)?
            .total;
        if burn == 0 {
            return Ok(None);
        }
        Self::burning(rules, place, pop, lots, drawn, burn).map(Some)
    }

    /// The same, whoever is at home to eat: where nobody is now, the plan is for those who will be.
    pub(crate) fn of_all(
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        lots: Option<&FoodLots>,
        drawn: Option<&[HomeParts]>,
    ) -> Result<Option<Arc<Self>>, DataError> {
        if !rules.milling_active() {
            return Ok(None);
        }
        let burn = food_energy::household_burn(rules, place, pop)
            .ok_or_else(fail)?
            .total;
        let burn = if burn == 0 {
            food_energy::all_home_burn(rules, place, pop).ok_or_else(fail)?
        } else {
            burn
        };
        Self::burning(rules, place, pop, lots, drawn, burn).map(Some)
    }

    /// The plan that says what a home keeps of its grain. A home that nobody eats in has one too while it is promised flour.
    pub(super) fn that_keeps(
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        lots: &FoodLots,
        drawn: Option<&[HomeParts]>,
    ) -> Result<Option<Arc<Self>>, DataError> {
        let plan = Self::of(rules, place, pop, Some(lots), drawn)?;
        if plan.is_some()
            || place
                .food_day
                .work_for(place.now, pop)
                .deliveries
                .is_empty()
        {
            return Ok(plan);
        }
        Self::of_all(rules, place, pop, Some(lots), drawn)
    }

    /// The same for a home that burns this much a day.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn burning(
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        lots: Option<&FoodLots>,
        drawn: Option<&[HomeParts]>,
        burn: u64,
    ) -> Result<Arc<Self>, DataError> {
        let work = place.food_day.work_for(place.now, pop);
        // Its share of what lies in the buildings counts for every reader.
        let shared = lots.is_none().then(|| place.food_day.lots(rules, place));
        let shared = shared.transpose()?;
        let lots = lots.or(shared.as_deref()).ok_or_else(fail)?;
        let facts = Facts::of(rules, place, pop, lots, drawn, burn, work)?;
        place
            .food_day
            .plan(pop, facts, |facts| Self::resolve(rules, place, pop, facts))
    }

    /// The plan with the deliveries that find their grain, the earliest first. History for which none stands any more is history again.
    pub(super) fn resolve(
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        facts: Facts,
    ) -> Result<Self, DataError> {
        let promised = facts.work.clone();
        let mut plan = Self::bare(facts)?;
        for delivery in &promised.deliveries {
            plan.accept(rules, delivery)?;
        }
        plan.work.milled.clone_from(&promised.milled);
        if plan.work != promised {
            let days = plan.facts.days;
            let runs = food_energy::runs(rules, place, pop, days, &plan.work).ok_or_else(fail)?;
            plan.reckon(&runs)?;
        }
        Ok(plan)
    }

    /// The plan without any delivery.
    fn bare(facts: Facts) -> Result<Self, DataError> {
        let mut plan = Self {
            sources: facts.sources.clone(),
            work: HomeWork::default(),
            foods: facts.ready.clone(),
            lacks: Vec::new(),
            missing: Vec::new(),
            held: OnceLock::new(),
            facts,
        };
        let runs = plan.facts.runs.clone();
        plan.reckon(&runs)?;
        Ok(plan)
    }

    /// Reckons the days with this food coming in.
    fn reckon(&mut self, runs: &Runs) -> Result<(), DataError> {
        let Facts { burn, spent, .. } = self.facts;
        self.lacks = runs.lacks(burn, spent).ok_or_else(fail)?;
        self.eat()
    }

    /// Reckons again which meals its food and its bags leave out.
    fn eat(&mut self) -> Result<(), DataError> {
        cover::in_order(&mut self.foods);
        self.missing = cover::eat(&self.foods, &[], self.lacks.clone())
            .and_then(|lacks| hold::meals(lacks, self.facts.burn))
            .ok_or_else(fail)?;
        self.held = OnceLock::new();
        Ok(())
    }

    pub(super) const fn facts(&self) -> &Facts {
        &self.facts
    }

    /// The deliveries that stand.
    pub(crate) const fn work(&self) -> &HomeWork {
        &self.work
    }

    /// What may be lost of its food by the end of each of the `days`, which go up, before it is eaten: in kcal.
    pub(crate) fn lost(&self, days: &[u64]) -> Result<Vec<u128>, DataError> {
        cover::lost(&self.foods, self.lacks.clone(), days).ok_or_else(fail)
    }

    /// Whether it has these units by good of ready food, and can eat in full on each of the first `days` days once it has given them away.
    ///
    /// # Errors
    /// Fails on arithmetic overflow.
    pub fn feeds(&self, days: u64, taken: &[(usize, u64)]) -> Result<bool, DataError> {
        if !cover::has(&self.foods, taken).ok_or_else(fail)? {
            return Ok(false);
        }
        let missing = || {
            let lacks = hold::first_days(&self.lacks, days)?;
            let lacks = cover::eat(&self.foods, taken, lacks)?;
            hold::sum(&hold::meals(lacks, self.facts.burn)?)
        };
        Ok(missing().ok_or_else(fail)? == 0)
    }

    /// Units of a good, no more than `limit`, that it can give away beside what is `taken` and still eat in full on each of the first `days`
    /// days. This very number has been tried. A larger one may pass too, and a smaller one may not: whoever gives less tries that again.
    ///
    /// # Errors
    /// Returns an error for a place that does not fit the rules.
    pub fn most(
        &self,
        days: u64,
        taken: &[(usize, u64)],
        good: usize,
        limit: u64,
    ) -> Result<u64, DataError> {
        let mut all = taken.to_vec();
        all.push((good, 0));
        let at = taken.len();
        let (mut least, mut most, mut tried) = (0_u64, limit, limit);
        while least < most {
            all[at].1 = tried;
            if self.feeds(days, &all)? {
                least = tried;
            } else {
                most = tried - 1;
            }
            tried = most - (most - least) / 2;
        }
        Ok(least)
    }

    /// A home with this much ready food and these units of a grain in its own store, for the tests. Its harvest is over with the last day.
    #[cfg(test)]
    pub(crate) fn for_test(burn: u64, ready: u64, runs: Runs, good: usize, lot: Lot) -> Self {
        let at = GrainSource {
            pop: 0,
            at: GrainPlace::Store,
            good,
        };
        let days = runs.0.iter().map(|run| run.days).sum();
        let food = Food {
            good: 0,
            unit: 1,
            rate: 0,
            parts: vec![Part {
                from: 0,
                kcal: ready.into(),
                ..Part::default()
            }],
        };
        Self::bare(Facts {
            burn,
            spent: 0,
            harvest: days,
            days,
            runs,
            ready: vec![food],
            opened: Vec::new(),
            own: ready.into(),
            sources: vec![Source {
                at,
                lot,
                claimed: ExactRatio::ZERO,
            }],
            work: HomeWork::default(),
            flour: Vec::new(),
        })
        .unwrap()
    }

    /// What its ordinary food does not cover on the first `days` days, in runs of days that lack alike.
    ///
    /// # Errors
    /// Fails on arithmetic overflow.
    pub fn gaps(&self, days: u64) -> Result<Vec<Gap>, DataError> {
        let small = |days: u64| u32::try_from(days).map_err(|_| fail());
        let missing = hold::first_days(&self.missing, days).ok_or_else(fail)?;
        let gaps = missing.iter().map(|lack| {
            Ok(Gap {
                from: small(lack.from)?,
                days: small(lack.days)?,
                kcal: lack.kcal,
            })
        });
        gaps.collect()
    }

    /// The kcal of ready food in its own store and accounts, opened food included, below which it misses a meal of the first `days` days:
    /// what it holds and what it misses besides, or nothing if it misses none.
    pub(crate) fn line(&self, days: u64) -> Result<u128, DataError> {
        let missing = hold::first_days(&self.missing, days);
        let missing = missing.and_then(|missing| hold::sum(&missing));
        let missing = missing.ok_or_else(fail)?;
        if missing == 0 {
            return Ok(0);
        }
        self.facts.own.checked_add(missing).ok_or_else(fail)
    }

    /// Its grain without what claims have begun.
    fn left(&self) -> Option<Vec<Lot>> {
        self.sources.iter().map(Source::left).collect()
    }

    /// What its meals of the days before `until` lack of half its burn, once the bushels that are open are eaten up.
    fn halves(&self, until: u64) -> Option<Vec<Lack>> {
        let missing = hold::first_days(&self.missing, until.min(self.facts.harvest))?;
        let lacks = hold::to_half(&missing, self.facts.burn)?;
        cover::eat(&self.facts.opened, &[], lacks)
    }

    /// What it keeps for its last resort, by source, and what it still lacks then.
    fn held(&self) -> Result<&Hold, DataError> {
        if let Some(held) = self.held.get() {
            return Ok(held);
        }
        let reckon = || hold::hold(&self.left()?, self.halves(u64::MAX)?);
        let held = reckon().ok_or_else(fail)?;
        Ok(self.held.get_or_init(|| held))
    }

    /// Its grain by source, in the order of the goods and then its own store, its accounts and its lots in the buildings.
    ///
    /// # Errors
    /// Fails on arithmetic overflow.
    pub fn grain(&self) -> Result<Vec<UsableGrain>, DataError> {
        let held = self.held()?;
        let left = self.left().ok_or_else(fail)?;
        let rows = self.sources.iter().zip(&held.units).zip(left);
        rows.map(|((source, &held), left)| {
            Ok(UsableGrain {
                source: source.at,
                free: left.units.checked_sub(held).ok_or_else(fail)?,
                own_food_only: held,
                loses_ppm: left.least.rate,
            })
        })
        .collect()
    }

    /// The kcal that it will lack of half its burn until the harvest, with all the grain it keeps.
    ///
    /// # Errors
    /// Fails on arithmetic overflow.
    pub fn uncovered(&self) -> Result<u128, DataError> {
        hold::sum(&self.held()?.lacks).ok_or_else(fail)
    }

    /// Takes a delivery that has been checked into the plan, and gives back what it has taken of it. It is cut to the whole bags for which
    /// there is grain beside what the home needs for the days before the bags come. None if that is nothing, and for one that comes after
    /// the last day: it then claims nothing.
    pub(crate) fn accept(
        &mut self,
        rules: &Rules,
        delivery: &Delivery,
    ) -> Result<Option<Delivery>, DataError> {
        let by = u64::from(delivery.by);
        if by >= self.facts.days {
            return Ok(None);
        }
        let all = ExactRatio::from(delivery.bags);
        let mut most = delivery.bags;
        let mut uses = Vec::with_capacity(delivery.grain.len());
        for used in &delivery.grain {
            let at = self.sources.iter().position(|it| it.at == used.source);
            let Some(at) = at else { return Ok(None) };
            let source = &self.sources[at];
            let free = (ExactRatio::from(source.lot.units) - &source.claimed).max(ExactRatio::ZERO);
            let bags = (free * &all / &used.units).floor().to_integer();
            most = most.min(u64::try_from(bags).unwrap_or(u64::MAX));
            uses.push((at, &used.units));
        }
        let earlier = self.halves(by).ok_or_else(fail)?;
        // The earlier meals must be sure of all that they might have without this delivery.
        let lots = self.left().ok_or_else(fail)?;
        let before = hold::eat_at_best(&lots, earlier.clone());
        let before = before
            .and_then(|lacks| hold::sum(&lacks))
            .ok_or_else(fail)?;
        let claim = |bags: u64| {
            let mut sources = self.sources.clone();
            let part = ExactRatio::from(bags);
            for &(at, units) in &uses {
                let claimed = &mut sources[at].claimed;
                *claimed = &*claimed + &(units * &part / &all);
            }
            sources
        };
        let leaves = |bags: u64| {
            let lots: Option<Vec<Lot>> = claim(bags).iter().map(Source::left).collect();
            let lacks = lots.and_then(|lots| hold::eat(&lots, earlier.clone()));
            let after = lacks.and_then(|lacks| hold::sum(&lacks)).ok_or_else(fail)?;
            Ok::<_, DataError>(after <= before)
        };
        // The most bags that leave the earlier meals what they had.
        let (mut least, mut tried) = (0_u64, most);
        while least < most {
            if leaves(tried)? {
                least = tried;
            } else {
                most = tried - 1;
            }
            tried = most - (most - least) / 2;
        }
        if least == 0 {
            return Ok(None);
        }
        let part = ExactRatio::from(least);
        let mut taken = delivery.clone();
        taken.bags = least;
        for used in &mut taken.grain {
            used.units = &used.units * &part / &all;
        }
        let mut bags = flour(rules, &taken)?;
        match self.foods.iter_mut().find(|food| food.good == bags.good) {
            Some(food) => food.parts.append(&mut bags.parts),
            None => self.foods.push(bags),
        }
        self.sources = claim(least);
        self.work.deliveries.push(taken.clone());
        self.eat()?;
        Ok(Some(taken))
    }

    /// The units of a source that are neither for the last resort nor for the mill.
    pub(super) fn free_at(&self, source: GrainSource) -> Result<u64, DataError> {
        let grain = self.grain()?;
        let row = grain.iter().find(|row| row.source == source);
        Ok(row.map_or(0, |row| row.free))
    }

    /// The whole units by source that may not leave the home: those for the last resort, those for the mill, and of a stock with other owners
    /// those without which the next division would leave one of them without its own.
    fn kept(
        &self,
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        lots: &FoodLots,
    ) -> Result<Kept, DataError> {
        let mut owners = None;
        let mut kept = Kept::default();
        for (grain, source) in self.grain()?.into_iter().zip(&self.sources) {
            let GrainSource { at, good, .. } = grain.source;
            let mut units = source.lot.units.checked_sub(grain.free).ok_or_else(fail)?;
            let mut for_food = grain.own_food_only;
            if let GrainPlace::Share(building) = at {
                let owners = match &mut owners {
                    Some(owners) => owners,
                    none => none.insert(joint::joint_owners(place)?),
                };
                if let Some(shares) = owners.get(building).ok_or_else(fail)? {
                    let at = (pop, building, good);
                    (units, for_food) =
                        joint::kept_in(rules, place, lots, at, shares, (units, for_food))?;
                }
            }
            if units > 0 {
                kept.rows.push((at, good, units));
            }
            if for_food > 0 {
                kept.for_food.push((at, good, for_food));
            }
        }
        Ok(kept)
    }
}

/// The flour of a delivery. It loses nothing at the noon of the day on which it comes.
fn flour(rules: &Rules, delivery: &Delivery) -> Result<Food, DataError> {
    let good = rules.goods.get(delivery.good).ok_or_else(fail)?;
    let part = || {
        let kcal = u128::from(delivery.bags).checked_mul(good.kcal.into())?;
        Some(Part {
            kcal,
            rate: good.spoil_ppm,
            from: delivery.by.into(),
            ..Part::default()
        })
    };
    Ok(Food {
        good: delivery.good,
        unit: good.kcal,
        rate: good.spoil_ppm,
        parts: vec![part().ok_or_else(fail)?],
    })
}

/// What a home has of a food in one place.
struct Row {
    at: GrainPlace,
    /// The units that are its own to eat.
    units: u64,
    /// Those that lie there and lose together with them: what estates, repairs and the work of a building hold, and the other owners' lots.
    beside: u64,
    /// The losses that all of them have begun, in millionths of a unit, and what they lose a day, in millionths.
    age: u128,
    rate: u32,
    /// Whether the units are divided among owners anew after each loss.
    divided: bool,
}

impl Row {
    /// Whether the home may get a unit less when what is left is divided again.
    const fn may_shift(&self) -> bool {
        self.divided && (self.rate > 0 || self.age >= spoilage::SCALE)
    }

    fn lot(&self, item: &Good, early: bool) -> Lot {
        let wear = Wear {
            lost: self.age,
            rate: self.rate,
            beside: self.beside,
        };
        let lot = Lot::sure(self.units, item.food_value(), wear, item.spoil_ppm);
        let mut lot = Lot { early, ..lot };
        if self.divided {
            // All that is lost may be this home's, and when the rest is divided again it may get a unit less. At best it loses its own part.
            lot.first = self.may_shift();
            lot.least = Wear {
                rate: self.rate,
                ..Wear::default()
            };
        }
        lot
    }

    fn part(&self, item: &Good, early: bool) -> Option<Part> {
        let unit = u128::from(item.kcal);
        let more = if self.may_shift() { spoilage::SCALE } else { 0 };
        Some(Part {
            kcal: u128::from(self.units).checked_mul(unit)?,
            begun: self.age.checked_add(more)?.checked_mul(unit)?,
            rate: self.rate,
            beside: u128::from(self.beside).checked_mul(unit)?,
            from: 0,
            early,
            closed: self.at != GrainPlace::Store,
        })
    }
}

/// What a home has of a food, by where it lies: its own store, its accounts and its `lots` in the buildings. What estates hold is taken off
/// each of them here and nowhere else. In a view of the place that lacks it already it is only known to lie there. So both give the same. What
/// is `drawn` already is gone with its age.
fn rows(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    good: usize,
    lots: &FoodLots,
    drawn: Option<&HomeParts>,
) -> Result<Vec<Row>, DataError> {
    let item = &rules.goods[good];
    let key = u32::try_from(good).map_err(|_| fail())?;
    let day = &place.food_day;
    let mut found = Vec::new();
    let mut own = |at: GrainPlace, stock: u64, age: u128, rate: u32, drawn: u64| {
        let (free, beside) = day.free(pop, at, good, stock);
        let units = free.checked_sub(drawn)?;
        let all = Wear {
            lost: age,
            rate,
            beside,
        };
        if units > 0 || beside > 0 {
            found.push(Row {
                at,
                units,
                beside,
                age: all.left(free, units)?.lost,
                rate,
                divided: false,
            });
        }
        Some(())
    };
    let household = place.pops.get(pop).ok_or_else(fail)?;
    let stock = *household.stock.get(good).ok_or_else(fail)?;
    let age = household.consumption.stock_spoilage.get(key);
    let store = drawn.map_or(0, |drawn| drawn.store);
    own(GrainPlace::Store, stock, age, item.spoil_ppm, store).ok_or_else(fail)?;
    let drawn_at = |house: usize| {
        let rows = drawn.iter().flat_map(|drawn| &drawn.accounts);
        rows.filter(|row| row.0 == house)
            .map(|row| row.1)
            .sum::<u64>()
    };
    for (index, building) in place.buildings.iter().enumerate() {
        let Some(accounts) = &building.storehouse_accounts else {
            continue;
        };
        let stock = accounts.pops.get(pop).and_then(|row| row.get(good));
        let stock = *stock.ok_or_else(fail)?;
        if stock == 0 && drawn_at(index) == 0 {
            continue;
        }
        let owner = u32::try_from(pop).map_err(|_| fail())?;
        let ages = building.recipe_state.account_spoilage.get(&owner);
        let age = ages.map_or(0, |ages| ages.get(key));
        let rate = rate_in(rules, building, good)?;
        own(
            GrainPlace::Account(index),
            stock,
            age,
            rate,
            drawn_at(index),
        )
        .ok_or_else(fail)?;
    }
    for (index, building) in place.buildings.iter().enumerate() {
        let units = lots.of(index, pop, good);
        if units == 0 {
            continue;
        }
        let state = &building.recipe_state;
        let (stock, ages) = match &building.storehouse_accounts {
            Some(accounts) => (accounts.communal.get(good), &state.communal_spoilage),
            None => (building.stock.get(good), &state.stock_spoilage),
        };
        let held = stock.and_then(|stock| stock.checked_add(day.apart(index, good)));
        let held = held.ok_or_else(fail)?;
        let rate = rate_in(rules, building, good)?;
        // The next noon still reckons the loss of what was eaten of it in the evening. What that is more than the units eaten falls on the rest.
        let early = state.eaten_early.get(key);
        let eaten = u128::from(early.units);
        let more = eaten
            .checked_mul(rate.into())
            .and_then(|lost| lost.checked_add(early.age));
        let more = more
            .ok_or_else(fail)?
            .saturating_sub(eaten * spoilage::SCALE);
        found.push(Row {
            at: GrainPlace::Share(index),
            units,
            beside: held.checked_sub(units).ok_or_else(fail)?,
            age: ages.get(key).checked_add(more).ok_or_else(fail)?,
            rate,
            divided: units < lots.free(index, good).ok_or_else(fail)?,
        });
    }
    Ok(found)
}

/// What a last resort has left of a bushel, if anything. The next bushel is opened into the same pantry and shares the losses that have begun
/// there. So they are taken off at once, in whole kcal and one more, however early the rest is eaten.
fn rest_of(good: usize, item: &Good, (opened, age): (u64, u128), early: bool) -> Option<Food> {
    let begun = match age {
        0 => 0,
        // It is never so large that one more does not fit.
        _ => age.div_ceil(spoilage::SCALE) + 1,
    };
    let kcal = u128::from(opened).saturating_sub(begun);
    let part = Part {
        kcal,
        rate: item.spoil_ppm,
        early,
        ..Part::default()
    };
    (kcal > 0).then(|| Food {
        good,
        unit: 1,
        rate: item.spoil_ppm,
        parts: vec![part],
    })
}

/// The food of a good that is ready to eat in a home: what lies in `found`, and its pantry with so many kcal and these losses begun.
fn ready_food(
    item: &Good,
    good: usize,
    (opened, age): (u64, u128),
    found: &[Row],
    early: bool,
) -> Option<Food> {
    let mut parts = Vec::new();
    if opened > 0 {
        parts.push(Part {
            kcal: opened.into(),
            begun: age,
            rate: item.spoil_ppm,
            early,
            ..Part::default()
        });
    }
    for row in found {
        // What comes later is laid into the home's own store, beside what is held there.
        if row.units > 0 || row.at == GrainPlace::Store {
            parts.push(row.part(item, early)?);
        }
    }
    Some(Food {
        good,
        unit: item.kcal,
        rate: item.spoil_ppm,
        parts,
    })
}

impl Facts {
    /// What the home has in `place`, less what is held for others and what is `drawn` already, with its `lots` in the buildings.
    pub(super) fn of(
        rules: &Rules,
        place: &PlaceState,
        pop: usize,
        lots: &FoodLots,
        drawn: Option<&[HomeParts]>,
        burn: u64,
        work: HomeWork,
    ) -> Result<Self, DataError> {
        let date = place.now.date().map_err(|_| fail())?;
        let (harvest, days) = food_energy::harvest_month_end(rules, date).ok_or_else(fail)?;
        let runs = food_energy::runs(rules, place, pop, days, &work).ok_or_else(fail)?;
        let state = &place.pops.get(pop).ok_or_else(fail)?.consumption;
        // The losses come at noon, before the meals of the day.
        let early = date.hour < 12;
        let mut ready = Vec::new();
        let mut own = 0_u128;
        let mut rests = Vec::new();
        let mut sources = Vec::new();
        for (good, item) in rules.goods.iter().enumerate() {
            if item.food_value() == 0 {
                continue;
            }
            let drawn = drawn.and_then(|drawn| drawn.get(good));
            let found = rows(rules, place, pop, good, lots, drawn)?;
            let opened = state.pantry_kcal.get(good).copied().unwrap_or(0);
            let key = u32::try_from(good).map_err(|_| fail())?;
            let opened = (opened, state.pantry_spoilage.get(key));
            if item.is_unmilled() {
                rests.extend(rest_of(good, item, opened, early));
                let found = found.iter().filter(|row| row.units > 0);
                sources.extend(found.map(|row| Source {
                    at: GrainSource {
                        pop,
                        at: row.at,
                        good,
                    },
                    lot: row.lot(item, early),
                    claimed: ExactRatio::ZERO,
                }));
                continue;
            }
            own = own.checked_add(opened.0.into()).ok_or_else(fail)?;
            for row in &found {
                if matches!(row.at, GrainPlace::Share(_)) {
                    continue;
                }
                let held = if place.food_day.is_apart() {
                    0
                } else {
                    row.beside
                };
                let units = u128::from(row.units) + u128::from(held);
                let kcal = units.checked_mul(item.kcal.into());
                own = kcal
                    .and_then(|kcal| own.checked_add(kcal))
                    .ok_or_else(fail)?;
            }
            let food = ready_food(item, good, opened, &found, early).ok_or_else(fail)?;
            if !food.parts.is_empty() {
                ready.push(food);
            }
        }
        cover::in_order(&mut rests);
        let over = place.food_day.supper_is_over(place.now);
        let flour = work.deliveries.iter().map(|row| flour(rules, row));
        Ok(Self {
            burn,
            spent: if over {
                state.last_food_eaten.min(burn)
            } else {
                0
            },
            harvest,
            days,
            runs,
            ready,
            opened: rests,
            own,
            sources,
            flour: flour.collect::<Result<_, _>>()?,
            work,
        })
    }
}

/// The whole units of unmilled grain that a home keeps, by where they lie. Nothing else may take them. Empty where no grain must be milled.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    rows: Vec<(GrainPlace, usize, u64)>,
    /// Those of them for its last resort that it may still give for ready food, in the same exchange alone (CK-895).
    for_food: Vec<(GrainPlace, usize, u64)>,
}

impl Kept {
    /// What is kept of a good in one place.
    #[must_use]
    #[inline]
    pub fn at(&self, place: GrainPlace, good: usize) -> u64 {
        let mut rows = self.rows.iter();
        rows.find(|row| (row.0, row.1) == (place, good))
            .map_or(0, |row| row.2)
    }

    /// What is kept in the buildings, by building and good.
    pub(crate) fn in_buildings(&self) -> impl Iterator<Item = (usize, usize, u64)> + '_ {
        self.rows.iter().filter_map(|&(at, good, units)| match at {
            GrainPlace::Share(building) => Some((building, good, units)),
            _ => None,
        })
    }

    /// What is kept of a good in all places, or in its own store and accounts alone.
    #[must_use]
    pub fn of(&self, good: usize, own: bool) -> u64 {
        let rows = self.rows.iter().filter(|row| row.1 == good);
        let rows = rows.filter(|row| !(own && matches!(row.0, GrainPlace::Share(_))));
        // They are no more than what the home holds.
        rows.map(|row| row.2).sum()
    }

    /// What it may still give for ready food, by where it lies and by good.
    #[must_use]
    #[inline]
    pub fn for_food(&self) -> &[(GrainPlace, usize, u64)] {
        &self.for_food
    }

    /// Lets go of units that go for ready food. None of them where the home may not give them.
    pub fn release(&mut self, at: GrainPlace, good: usize, units: u64) -> Option<()> {
        let of = |rows: &[(GrainPlace, usize, u64)]| {
            let row = rows.iter().position(|row| (row.0, row.1) == (at, good))?;
            Some((row, rows[row].2.checked_sub(units)?))
        };
        let (row, left) = of(&self.rows)?;
        let (given, still) = of(&self.for_food)?;
        self.rows[row].2 = left;
        self.for_food[given].2 = still;
        Some(())
    }
}

/// Keeps the grain for the last resort and the mill in a home's food, which every sale, payment and load of the home is measured against.
/// Nothing where no grain must be milled.
pub(crate) fn keep_grain(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    lots: &FoodLots,
    drawn: Option<&[HomeParts]>,
    home: &mut HomeFood,
) -> Result<(), DataError> {
    home.grain = kept_after(rules, place, pop, lots, drawn)?;
    for &(at, good, units) in &home.grain.rows {
        if !matches!(at, GrainPlace::Share(_)) {
            let target = home.targets.get_mut(good).ok_or_else(fail)?;
            *target = target.checked_add(units.into()).ok_or_else(fail)?;
        }
    }
    Ok(())
}

/// The kcal of ready food in its own store and accounts below which a home is short of food for the coming `days`, counted as `place` has
/// them, less what is `drawn` already, with its `lots` in the buildings if they are not those of a new division. Where no grain must be milled
/// it is the burn of all of them, whatever is still to come.
pub(crate) fn line(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    (burn, days): (u64, u64),
    lots: Option<&FoodLots>,
    drawn: Option<&[HomeParts]>,
) -> Result<u128, DataError> {
    if !rules.milling_active() || burn == 0 {
        return Ok(u128::from(burn) * u128::from(days));
    }
    HomePlan::burning(rules, place, pop, lots, drawn, burn)?.line(days)
}

/// What a good loses a day in a building, in millionths.
///
/// # Errors
/// Returns an error for a building or good without valid rules.
pub fn rate_in(rules: &Rules, building: &BuildingState, good: usize) -> Result<u32, DataError> {
    let definition = rules.building_def(&building.kind).ok_or_else(fail)?;
    let item = &rules.goods[good];
    let modifier = spoilage::multiplier(&definition.spoil_pm, item).map_err(|_| fail())?;
    let rate = spoilage::effective_rate(item.spoil_ppm, modifier, building.condition.value);
    // What does not fit inside lies in the open.
    let open = item.stack_spoil_ppm.unwrap_or(0);
    Ok(rate.ok_or_else(fail)?.max(open))
}

/// The grain that a home keeps, by source, with its `lots` in the buildings as a stage has divided them and drawn from them since.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn kept_with(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    lots: &FoodLots,
) -> Result<Kept, DataError> {
    kept_after(rules, place, pop, lots, None)
}

/// The same once these have left its own store and accounts.
pub(crate) fn kept_after(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    lots: &FoodLots,
    drawn: Option<&[HomeParts]>,
) -> Result<Kept, DataError> {
    if !rules.milling_active() {
        return Ok(Kept::default());
    }
    HomePlan::that_keeps(rules, place, pop, lots, drawn)?.map_or_else(
        || kept_for_others(rules, place, pop, lots),
        |plan| plan.kept(rules, place, pop, lots),
    )
}

/// What a home that plans no meals of its own leaves in its stocks with other owners, for what they need there.
fn kept_for_others(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    lots: &FoodLots,
) -> Result<Kept, DataError> {
    let mut kept = Kept::default();
    for (building, shares) in joint::joint_owners(place)?.into_iter().enumerate() {
        let Some(shares) = shares else { continue };
        for (good, item) in rules.goods.iter().enumerate() {
            if !item.is_unmilled() || lots.of(building, pop, good) == 0 {
                continue;
            }
            let at = (pop, building, good);
            let (units, _) = joint::kept_in(rules, place, lots, at, &shares, (0, 0))?;
            if units > 0 {
                kept.rows.push((GrainPlace::Share(building), good, units));
            }
        }
    }
    Ok(kept)
}

/// The same with the lots divided now, without what `locks` hold for estates.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn kept_at(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    locks: &PlaceEstateLocks,
) -> Result<Kept, DataError> {
    if !rules.milling_active() {
        return Ok(Kept::default());
    }
    let view = (!locks.is_empty())
        .then(|| locks.supply_view(place, rules).ok_or_else(fail))
        .transpose()?;
    let place = view.as_ref().unwrap_or(place);
    let lots = FoodLots::divide(rules, place, &place.prices_milli)?;
    kept_with(rules, place, pop, &lots)
}
