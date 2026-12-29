//! Wood for the containers of the salt pans, from the day's own cut of the place's camps (CK-823).
//!
//! A pan has no claim on fuel, and a camp pays its hands all the wood it holds. So the boilers are offered what containers their season
//! takes from what the homes and the workshops leave of a cut. Only the year before the start does this, and nothing of it is saved.

use std::collections::BTreeMap;

use ck_sim::exact_ratio::ExactRatio;

use super::{herd::work_budgets, pans::is_pan};
use crate::{
    BuildingState, BuildingType, DataError, Date, Method, PlaceState, Rules, burns_only_fuel,
    daily_recipe::recipe_order, missing_data,
};

const SALT: &str = "sea_salt";
const WOOD: &str = "hardwood";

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
    /// Whole loads for all the days of the year.
    allowance: u64,
    /// Whole loads for the days after each day.
    after: BTreeMap<Date, u64>,
    sent: u64,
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
        let holds = rules.goods[wood].category_supplied("container", 1);
        if holds == 0 {
            return Ok(Self::default());
        }
        let mut boilers = Vec::new();
        for (index, building) in place.buildings.iter().enumerate() {
            let months = containers_by_month(rules, building)?;
            if months.iter().all(ExactRatio::is_zero) {
                continue;
            }
            // From the last day back, so that each day knows what the days after it take.
            let loads = |containers: &ExactRatio| {
                u64::try_from(
                    (containers * ExactRatio::from_unsigned(1000, holds))
                        .ceil()
                        .to_integer(),
                )
                .map_err(|_| fail("a year's containers overflow"))
            };
            let mut left = ExactRatio::ZERO;
            let mut after = BTreeMap::new();
            for day in window.iter().rev() {
                after.insert(*day, loads(&left)?);
                left += &months[usize::from(day.month) - 1];
            }
            boilers.push(Boiler {
                building: index,
                allowance: loads(&left)?,
                after,
                sent: 0,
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

    /// Each building with boilers and the most it may still be sent on `day`: what its later days take, less what `spare` says it holds
    /// for them, and never more in the year than its whole allowance.
    pub(super) fn offers(
        &self,
        day: Date,
        spare: impl Fn(usize) -> Result<u64, DataError>,
    ) -> Result<Vec<(usize, u64)>, DataError> {
        self.boilers
            .iter()
            .map(|boiler| {
                let later = boiler
                    .after
                    .get(&day)
                    .ok_or_else(|| fail("a day outside the year"))?;
                let open = boiler
                    .allowance
                    .saturating_sub(boiler.sent)
                    .min(later.saturating_sub(spare(boiler.building)?));
                Ok((boiler.building, open))
            })
            .collect()
    }

    /// Count what a building has received.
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

/// Whether a method of a building of `kind` boils salt.
fn boils_salt(rules: &Rules, kind: &str, method: &Method) -> Result<bool, DataError> {
    let makes = |recipe: &crate::Recipe| recipe.outputs_milli.get(SALT).is_some_and(|&n| n > 0);
    Ok(burns_only_fuel(method) && method.recipes.iter().any(makes) && is_pan(rules, kind, method)?)
}

/// The containers that a day's work of the building's salt boilers fills in each month.
fn containers_by_month(
    rules: &Rules,
    building: &BuildingState,
) -> Result<Vec<ExactRatio>, DataError> {
    let mut months = vec![ExactRatio::ZERO; 12];
    if building.abandoned || building.level_records.is_empty() {
        return Ok(months);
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
        return Ok(months);
    }
    let work = producer_days(definition, building)?;
    for ((method, days), _) in definition
        .methods
        .iter()
        .zip(&work)
        .zip(boilers)
        .filter(|((_, days), boils)| *boils && !days.is_zero())
    {
        for (month, containers) in months.iter_mut().enumerate() {
            *containers += days * containers_per_day(rules, method, month)?;
        }
    }
    Ok(months)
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

/// The containers that one day of work fills in a month: at the method's first recipe in order that is in season.
fn containers_per_day(
    rules: &Rules,
    method: &Method,
    month: usize,
) -> Result<ExactRatio, DataError> {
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
    let Some(recipe) = recipe_order(rules, &prices, method)?
        .into_iter()
        .find(in_season)
        .map(|index| &method.recipes[index])
    else {
        return Ok(ExactRatio::ZERO);
    };
    let mut containers = ExactRatio::ZERO;
    for (good, milli) in &recipe.outputs_milli {
        if let Some(ratio) = method.containers_per_output.get(good) {
            // 1000 / work_milli batches a day, each of milli / 1000 units.
            containers += ExactRatio::from_unsigned((*milli).into(), recipe.work_milli.into())
                * ExactRatio::from_unsigned(ratio.numerator.into(), ratio.denominator.into());
        }
    }
    Ok(containers)
}
