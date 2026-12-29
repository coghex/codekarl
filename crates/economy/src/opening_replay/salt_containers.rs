//! Wood for the containers and the fires of the salt pans, from the day's own cut of the place's camps (CK-823, CK-836).
//!
//! A pan has no claim on fuel, and a camp pays its hands all the wood it holds. So the boilers are offered what their season takes from what
//! the homes and the workshops leave of a cut: first what holds the salt, and after all the homes' rounds what boils it. Only the year before
//! the start does this, and nothing of it is saved.

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;

use super::{allocation::contribution, herd::work_budgets, pans::is_pan};
use crate::{
    BuildingState, BuildingType, DataError, Date, Method, PlaceState, Recipe, Rules,
    burns_only_fuel, daily_recipe::recipe_order, missing_data, recipe_batch,
};

const SALT: &str = "sea_salt";
pub(super) const WOOD: &str = "hardwood";

/// The boilers of a place and what they were sent in this replay.
#[derive(Debug, Default)]
pub(super) struct SaltContainers {
    /// The wood that is offered.
    wood: Option<usize>,
    boilers: Vec<Boiler>,
}

/// A working building with salt boilers.
#[derive(Debug)]
struct Boiler {
    building: usize,
    containers: Season,
    /// What it was sent for its containers.
    sent: u64,
    fires: Season,
    /// The most it is sent for its fires in the year, from the first lot that reaches them on.
    ceiling: Option<u64>,
    fired: u64,
}

/// What a year's boiling takes of the wood.
#[derive(Debug)]
struct Season {
    /// Whole loads for all the days of the year.
    all: u64,
    /// Whole loads for the days after each day.
    after: BTreeMap<Date, u64>,
    /// The last day that takes any.
    last: Option<Date>,
}

impl Season {
    /// The loads that a day of each month takes, over the days of `window`.
    fn new(months: &[ExactRatio], window: &[Date]) -> Result<Self, DataError> {
        let loads = |left: &ExactRatio| {
            u64::try_from(left.ceil().to_integer()).map_err(|_| fail("a year's wood overflows"))
        };
        // From the last day back, so that each day knows what the days after it take.
        let (mut left, mut after, mut last) = (ExactRatio::ZERO, BTreeMap::new(), None);
        for day in window.iter().rev() {
            after.insert(*day, loads(&left)?);
            let taken = &months[usize::from(day.month) - 1];
            if !taken.is_zero() {
                last = last.or(Some(*day));
                left += taken;
            }
        }
        Ok(Self {
            all: loads(&left)?,
            after,
            last,
        })
    }

    fn later(&self, day: Date) -> Result<u64, DataError> {
        let later = self.after.get(&day).copied();
        later.ok_or_else(|| fail("a day outside the year"))
    }
}

/// What lies in a building with boilers: the wood above what it orders for its other work, and by itself the wood for the fires.
pub(super) struct Lying {
    pub(super) spare: u64,
    pub(super) firewood: u64,
}

fn fail(problem: &str) -> DataError {
    missing_data("opening_replay.salt_containers".into(), problem)
}

impl SaltContainers {
    /// What the boilers of the place need for the days of `window`, with the hands they have and every input at hand.
    pub(super) fn new(
        rules: &Rules,
        place: &PlaceState,
        window: &[Date],
    ) -> Result<Self, DataError> {
        let Some(wood) = rules.goods.iter().position(|good| good.id == WOOD) else {
            return Ok(Self::default());
        };
        let mut boilers = Vec::new();
        for (index, building) in place.buildings.iter().enumerate() {
            let Some(loads) = loads_by_month(rules, building, wood)? else {
                continue;
            };
            boilers.push(Boiler {
                building: index,
                containers: Season::new(&loads.containers, window)?,
                sent: 0,
                fires: Season::new(&loads.fires, window)?,
                ceiling: None,
                fired: 0,
            });
        }
        Ok(Self {
            wood: Some(wood),
            boilers,
        })
    }

    /// Whether a day's cut of `good` at `source` is offered to boilers.
    pub(super) fn take_from(&self, source: &BuildingState, good: usize) -> bool {
        source.kind == "lumber_camp" && self.wood == Some(good) && !self.boilers.is_empty()
    }

    /// Each building with boilers and the most it may still be sent for containers on `day`: what its later days take, less what `spare` says it holds
    /// for them, and never more in the year than its whole allowance.
    pub(super) fn offers(
        &self,
        day: Date,
        spare: impl Fn(usize) -> Result<u64, DataError>,
    ) -> Result<Vec<(usize, u64)>, DataError> {
        self.boilers
            .iter()
            .map(|boiler| {
                let later = boiler.containers.later(day)?;
                let open = boiler
                    .containers
                    .all
                    .saturating_sub(boiler.sent)
                    .min(later.saturating_sub(spare(boiler.building)?));
                Ok((boiler.building, open))
            })
            .collect()
    }

    /// Each building with boilers and the most it may still be sent for its fires on `day`. The first of these lots settles how much that is
    /// in the year: what all the days take, less the wood that lies there beyond what its containers still need. Whatever becomes of the wood
    /// it was sent, it gets no more for it.
    pub(super) fn fires(
        &mut self,
        day: Date,
        lies: impl Fn(usize) -> Result<Lying, DataError>,
    ) -> Result<Vec<(usize, u64)>, DataError> {
        self.boilers
            .iter_mut()
            .map(|boiler| {
                let Lying { spare, firewood } = lies(boiler.building)?;
                let excess = spare.saturating_sub(boiler.containers.later(day)?);
                let ceiling = *boiler
                    .ceiling
                    .get_or_insert(boiler.fires.all.saturating_sub(excess));
                let later = boiler.fires.later(day)?;
                let open = ceiling
                    .saturating_sub(boiler.fired)
                    .min(later.saturating_sub(firewood).saturating_sub(excess));
                Ok((boiler.building, open))
            })
            .collect()
    }

    /// Count what a building has received for its fires.
    pub(super) fn fired(&mut self, building: usize, units: u64) -> Result<(), DataError> {
        for boiler in self
            .boilers
            .iter_mut()
            .filter(|boiler| boiler.building == building)
        {
            super::add(&mut boiler.fired, units)?;
        }
        Ok(())
    }

    /// The buildings that boil on `day` for the last time in the year.
    pub(super) fn done_on(&self, day: Date) -> impl Iterator<Item = usize> + '_ {
        let done = move |boiler: &&Boiler| boiler.fires.last == Some(day);
        self.boilers
            .iter()
            .filter(done)
            .map(|boiler| boiler.building)
    }

    /// Count what a building has received for its containers.
    pub(super) fn sent(&mut self, building: usize, units: u64) -> Result<(), DataError> {
        for boiler in self
            .boilers
            .iter_mut()
            .filter(|boiler| boiler.building == building)
        {
            super::add(&mut boiler.sent, units)?;
        }
        Ok(())
    }
}

pub(super) fn makes_salt(recipe: &Recipe) -> bool {
    recipe.outputs_milli.get(SALT).is_some_and(|&n| n > 0)
}

/// Whether a method of a building of `kind` boils salt.
fn boils_salt(rules: &Rules, kind: &str, method: &Method) -> Result<bool, DataError> {
    Ok(burns_only_fuel(method)
        && method.recipes.iter().any(makes_salt)
        && is_pan(rules, kind, method)?)
}

/// The loads of wood that a day's work of a building's salt boilers takes in each month.
struct Loads {
    containers: Vec<ExactRatio>,
    fires: Vec<ExactRatio>,
}

/// What the building's boilers take of the wood. None where they take none.
fn loads_by_month(
    rules: &Rules,
    building: &BuildingState,
    wood: usize,
) -> Result<Option<Loads>, DataError> {
    if building.abandoned || building.level_records.is_empty() {
        return Ok(None);
    }
    let definition = rules
        .buildings
        .iter()
        .find(|definition| definition.id == building.kind)
        .ok_or_else(|| fail("unknown building"))?;
    let boilers = definition
        .methods
        .iter()
        .map(|method| boils_salt(rules, &building.kind, method))
        .collect::<Result<Vec<_>, _>>()?;
    if !boilers.contains(&true) {
        return Ok(None);
    }
    let holds = rules.goods[wood].category_supplied("container", 1);
    let mut loads = Loads {
        containers: vec![ExactRatio::ZERO; 12],
        fires: vec![ExactRatio::ZERO; 12],
    };
    let work = producer_days(definition, building)?;
    for ((method, days), _) in definition
        .methods
        .iter()
        .zip(&work)
        .zip(boilers)
        .filter(|((_, days), boils)| *boils && !days.is_zero())
    {
        for month in 0..12 {
            let Some(recipe) = recipe_of(rules, method, month)? else {
                continue;
            };
            if holds > 0 {
                let each = ExactRatio::from_unsigned(1000, holds);
                loads.containers[month] += days * containers_per_day(method, recipe) * each;
            }
            loads.fires[month] += days * fires_per_day(rules, method, recipe, wood)?;
        }
    }
    let mut months = loads.containers.iter().chain(&loads.fires);
    let takes = months.any(|taken| !taken.is_zero());
    Ok(takes.then_some(loads))
}

/// The days of work that each method's producers do in a day, before any digging, as the replayed year has them.
fn producer_days(
    definition: &BuildingType,
    building: &BuildingState,
) -> Result<Vec<ExactRatio>, DataError> {
    let pools = crate::building_job_pools(definition, building)?;
    let away = vec![0; building.employment.len()];
    let staffed = crate::pool_staffing(&pools, &building.employment, &away, 1)?;
    let manager = crate::manager_factor(definition, building, &away, 1)?;
    work_budgets(definition, building, &pools, &staffed, manager)
}

/// What a method boils in a month: its first recipe in order that is in season.
fn recipe_of<'a>(
    rules: &Rules,
    method: &'a Method,
    month: usize,
) -> Result<Option<&'a Recipe>, DataError> {
    let prices = rules
        .goods
        .iter()
        .map(|good| good.base_price)
        .collect::<Vec<_>>();
    let in_season = |index: &usize| {
        method.recipes[*index].season.as_ref().is_none_or(|name| {
            let season = rules.seasons.get(name);
            season.is_some_and(|shares| shares[month] > 0)
        })
    };
    let first = recipe_order(rules, &prices, method)?
        .into_iter()
        .find(in_season);
    Ok(first.map(|index| &method.recipes[index]))
}

/// The containers that one day of work fills.
fn containers_per_day(method: &Method, recipe: &Recipe) -> ExactRatio {
    let mut containers = ExactRatio::ZERO;
    for (good, milli) in &recipe.outputs_milli {
        if let Some(ratio) = method.containers_per_output.get(good) {
            // 1000 / work_milli batches a day, each of milli / 1000 units.
            containers += ExactRatio::from_unsigned((*milli).into(), recipe.work_milli.into())
                * ExactRatio::from_unsigned(ratio.numerator.into(), ratio.denominator.into());
        }
    }
    containers
}

/// The loads of wood that boil one day's salt, if the pan burns nothing else. None where the recipe makes no salt or cannot burn wood.
fn fires_per_day(
    rules: &Rules,
    method: &Method,
    recipe: &Recipe,
    wood: usize,
) -> Result<ExactRatio, DataError> {
    let mut loads = ExactRatio::ZERO;
    if !makes_salt(recipe) {
        return Ok(loads);
    }
    for requirement in recipe_batch::requirements(rules, method, recipe)? {
        let heat = contribution(&requirement.input, rules, wood)?;
        if heat.is_zero() {
            return Ok(ExactRatio::ZERO);
        }
        loads += requirement.per_batch / heat;
    }
    Ok(loads * ExactRatio::from_unsigned(1000, recipe.work_milli.into()))
}
