//! What a home keeps of fuel until its own camp or bog gives again (CK-762).

use std::collections::BTreeMap;

use ck_sim::{Date, exact_ratio::ExactRatio};
use num_bigint::BigInt;

use super::{
    fuel_year_target,
    schedule::level_fuels,
    surplus::{Origin, SurplusDay, add_needs, is_home_fuel, month_days, next_month},
};
use crate::{
    DataError, FarmlandQuality, PlaceState, Rules, daily_capacity::good_cap, missing_data,
    recipe_batch, resolved_owner_shares_readonly, supply::Input,
};

/// How many days the floor looks ahead, the day itself among them.
const DAYS: u64 = 365;

/// One fuel that a building's levels make by the rules.
struct Fuel {
    good: usize,
    /// The heat of one unit.
    heat: u128,
    /// The most units the building's store takes. What a day makes above it goes to the homes that are coldest, not to the owners.
    cap: u128,
    /// For each month from January on, a thousand times the units made in it.
    made: [u128; 12],
}

/// What a building's levels make by the rules, and whose it is.
struct Make {
    /// Each home's share, and all of them.
    shares: Vec<u64>,
    all: u128,
    fuels: Vec<Fuel>,
}

/// What a building's recipes take of the homes' fuels, and whose it is.
struct Take {
    shares: Vec<u64>,
    all: u128,
    inputs: Vec<Need>,
}

/// One input that some of the homes' fuels can serve.
struct Need {
    /// In which months it is taken, from January on.
    months: [bool; 12],
    /// The fuels that serve, in rules order, each with the heat of a day's input at full work.
    fuels: Vec<(usize, u128)>,
}

/// What each home of a place keeps at the noon of `date`, in thousandths of a load: what it expects to need until its own fuel next comes
/// in, and never more than its year. A home that expects no fuel of its own keeps its year.
///
/// It is a household's reckoning by the rules and no guarantee: levels count at full work, whoever works them, and nothing is taken off
/// for what wages, a rent or the noon market take of the fuel before the evening's draw.
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn floors(
    rules: &Rules,
    place: &PlaceState,
    quality: &FarmlandQuality,
    date: Date,
) -> Result<Vec<u128>, DataError> {
    let makes = makes(rules, place, quality, date)?;
    let takes = if makes.is_empty() {
        Vec::new()
    } else {
        takes(rules, place)?
    };
    let day = SurplusDay {
        origin: Origin::Raw,
        date,
        anchor: date.month,
        degree_hours: &place.dh_months,
        days: &place.dh_month_days,
    };
    let homes = place.pops.len();
    let (mut needs, mut comes, mut floors) = (vec![0; homes], vec![0_u128; homes], vec![0; homes]);
    let (mut year, mut month) = (date.year, date.month);
    // The day's own make is settled before the noon.
    let mut settled = 1;
    for run in crate::fuel::surplus::runs_of(&day, DAYS)? {
        add_needs(rules, &place.pops, run, &mut needs)?;
        let days = (run.0 - settled, month_days(year, month)?);
        for (home, comes) in comes.iter_mut().enumerate() {
            *comes = expected(&makes, &takes, home, usize::from(month) - 1, days)
                .and_then(|part| comes.checked_add(part))
                .ok_or_else(overflow)?;
        }
        for ((floor, need), comes) in floors.iter_mut().zip(&needs).zip(&comes) {
            *floor = u128::saturating_sub(*need, *comes).max(*floor);
        }
        settled = 0;
        next_month(&mut year, &mut month);
    }
    for ((floor, comes), pop) in floors.iter_mut().zip(comes).zip(&place.pops) {
        let target = fuel_year_target(rules, place, pop)?;
        *floor = if comes == 0 {
            target
        } else {
            target.min(*floor)
        };
    }
    Ok(floors)
}

/// What `days` days in a month of `whole` days bring to a home of its own fuels, less what the recipes of its buildings take.
fn expected(
    makes: &[Make],
    takes: &[Take],
    home: usize,
    month: usize,
    (days, whole): (u64, u64),
) -> Option<u128> {
    let mut parts = BTreeMap::new();
    for make in makes.iter().filter(|make| make.shares[home] > 0) {
        for fuel in &make.fuels {
            let part = make.part(fuel, home, month, (days.into(), whole.into()))?;
            if part > 0 {
                let sum = parts.entry(fuel.good).or_insert(0_u128);
                *sum = sum.checked_add(part)?;
            }
        }
    }
    let mut left = parts
        .values()
        .try_fold(0_u128, |sum, part| sum.checked_add(*part))?;
    for take in takes {
        for input in take.inputs.iter().filter(|input| input.months[month]) {
            // A class counts as the first of its fuels that comes to the home.
            let serves = |(good, _): &&(usize, u128)| parts.contains_key(good);
            let Some((_, heat)) = input.fuels.iter().find(serves) else {
                continue;
            };
            let all = heat.checked_mul(days.into())?;
            let own = all.checked_mul(take.shares[home].into())?;
            left = left.saturating_sub(own.div_ceil(take.all));
        }
    }
    Some(left)
}

impl Make {
    /// A home's part of `days` days' make in a month of `whole` days. One owner has all that the store takes. Of a shared building a home
    /// counts whole units a day, and its share of its share: the owners take from the store in turn, and another may sell its part at noon
    /// before the evening's draw divides what is left (CK-744).
    fn part(
        &self,
        fuel: &Fuel,
        home: usize,
        month: usize,
        (days, whole): (u128, u128),
    ) -> Option<u128> {
        let share = u128::from(self.shares[home]);
        if share == self.all {
            let made = fuel.made[month].checked_mul(fuel.heat)? / 1000;
            let most = fuel.cap.checked_mul(fuel.heat)?.checked_mul(days)?;
            return Some((made.checked_mul(days)? / whole).min(most));
        }
        let day = (fuel.made[month] / (1000 * whole)).min(fuel.cap);
        let twice = day.checked_mul(share)?.checked_mul(share)?;
        let units = twice / self.all.checked_mul(self.all)?;
        units.checked_mul(days)?.checked_mul(fuel.heat)
    }
}

/// What the recipes of the owned buildings of a place take of the homes' fuels, each level at full work.
fn takes(rules: &Rules, place: &PlaceState) -> Result<Vec<Take>, DataError> {
    let mut takes = Vec::new();
    for (index, building) in place.buildings.iter().enumerate() {
        if building.abandoned {
            continue;
        }
        let definition = rules.buildings.iter().find(|item| item.id == building.kind);
        let definition = definition.ok_or_else(|| fail("unknown building"))?;
        let mut inputs = Vec::new();
        for (number, method) in definition.methods.iter().enumerate() {
            let records = building.level_records.iter();
            let levels = records
                .filter(|record| record.method as usize == number)
                .count();
            if levels > 0 {
                inputs.extend(method_inputs(rules, method, levels)?);
            }
        }
        if inputs.is_empty() {
            continue;
        }
        let (shares, _) = resolved_owner_shares_readonly(place, index)?;
        let all = shares.iter().map(|share| u128::from(*share)).sum();
        if all > 0 {
            takes.push(Take {
                shares,
                all,
                inputs,
            });
        }
    }
    Ok(takes)
}

/// What a method's recipes take, the containers for their goods among it, as far as some home fuel serves, for `levels` levels of it.
fn method_inputs(
    rules: &Rules,
    method: &crate::Method,
    levels: usize,
) -> Result<Vec<Need>, DataError> {
    let mut inputs = Vec::new();
    // The orders of the day bring what is worked to order (CK-877).
    let producer = method.producer.as_deref();
    let Some(producer) = producer.filter(|_| method.made_to_order.is_none()) else {
        return Ok(inputs);
    };
    let job = method.jobs.iter().find(|job| job.id == producer);
    let workers = ExactRatio::from(job.map_or(0, |job| u64::from(job.places)))
        * BigInt::from(levels)
        * BigInt::from(1000);
    for recipe in &method.recipes {
        if !matches!(
            recipe.input,
            crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
        ) {
            continue;
        }
        if recipe.work_milli == 0 {
            return Err(fail("zero recipe work"));
        }
        let months = match &recipe.season {
            None => [true; 12],
            Some(id) => {
                let season = rules.seasons.get(id).ok_or_else(|| fail("no season"))?;
                std::array::from_fn(|month| season.get(month).is_some_and(|part| *part > 0))
            }
        };
        let batches = &workers / BigInt::from(recipe.work_milli);
        let mut containers = ExactRatio::ZERO;
        for (good, amount) in &recipe.outputs_milli {
            if let Some(ratio) = method.containers_per_output.get(good) {
                let part = BigInt::from(*amount) * BigInt::from(ratio.numerator);
                containers += ExactRatio::new(part, BigInt::from(ratio.denominator) * 1000);
            }
        }
        let vessels = Input::Class {
            id: "container".into(),
            quality: BTreeMap::new(),
        };
        let requirements = recipe_batch::requirements(rules, method, recipe)?;
        let inputs_of_batch = requirements
            .into_iter()
            .map(|requirement| (requirement.input, requirement.per_batch))
            .chain([(vessels, containers)]);
        for (input, per_batch) in inputs_of_batch.filter(|(_, units)| *units > ExactRatio::ZERO) {
            let day = &per_batch * &batches;
            let mut fuels = Vec::new();
            for (index, good) in rules.goods.iter().enumerate() {
                let supplied = match &input {
                    Input::Good(wanted) => u128::from(*wanted == index) * 1_000_000,
                    Input::Class { id, quality } => {
                        let quality = quality.get(&good.id).copied().unwrap_or(1000);
                        good.category_supplied(id, 1) * u128::from(quality)
                    }
                    Input::BuildingClass(_) => 0,
                };
                if supplied > 0 && is_home_fuel(good) {
                    let heat = good.category_supplied("fuel", 1);
                    let heat = heat.checked_mul(1_000_000).ok_or_else(overflow)?;
                    let heat = &day * ExactRatio::from_unsigned(heat, supplied);
                    let heat = heat.ceil().to_integer();
                    fuels.push((index, u128::try_from(heat).map_err(|_| overflow())?));
                }
            }
            if !fuels.is_empty() {
                inputs.push(Need { months, fuels });
            }
        }
    }
    Ok(inputs)
}

/// What the owned buildings of a place that still stand make of the homes' fuels in their seasons.
fn makes(
    rules: &Rules,
    place: &PlaceState,
    quality: &FarmlandQuality,
    date: Date,
) -> Result<Vec<Make>, DataError> {
    let mut makes = Vec::new();
    for (index, building) in place.buildings.iter().enumerate() {
        if building.abandoned {
            continue;
        }
        let mut fuels = BTreeMap::new();
        for made in level_fuels(rules, building, quality, (date.year, date.month))? {
            let months = fuels.entry(made.good).or_insert([0_u128; 12]);
            for (sum, part) in months.iter_mut().zip(made.season) {
                let units = made.units.checked_mul(u128::from(*part));
                *sum = units
                    .and_then(|units| sum.checked_add(units))
                    .ok_or_else(overflow)?;
            }
        }
        if fuels.is_empty() {
            continue;
        }
        let (shares, _) = resolved_owner_shares_readonly(place, index)?;
        let all = shares.iter().map(|share| u128::from(*share)).sum();
        if all > 0 {
            let fuels = fuels
                .into_iter()
                .map(|(good, made)| {
                    Ok(Fuel {
                        good,
                        heat: rules.goods[good].category_supplied("fuel", 1),
                        cap: u128::from(good_cap(rules, building, good)?),
                        made,
                    })
                })
                .collect::<Result<_, DataError>>()?;
            makes.push(Make { shares, all, fuels });
        }
    }
    Ok(makes)
}

fn overflow() -> DataError {
    fail("forecast overflow")
}

fn fail(problem: &str) -> DataError {
    missing_data("fuel.floor".into(), problem)
}
