//! Stock-independent groups of alternative recipes sharing one method's work.
use num_bigint::BigInt;
use num_rational::BigRational;

use super::Input;
use crate::{DataError, Rules, fuel, missing_data, recipe_batch};

#[derive(Clone, Debug)]
pub(super) struct Alternative {
    pub requirements: Vec<recipe_batch::Requirement>,
    pub batches: BigRational,
    pub container_per_batch: BigRational,
}

#[derive(Clone, Debug)]
pub(super) struct Group {
    pub start: usize,
    pub end: usize,
    pub recipes: Vec<Alternative>,
    pub preferred: usize,
    pub full_containers: BigRational,
}

fn price(rules: &Rules, prices: &[u64], input: &Input) -> Result<BigRational, DataError> {
    let (index, contribution) = match input {
        Input::Good(index) => (*index, BigRational::from_integer(1.into())),
        Input::Class { id, quality } => {
            let index = *fuel::class_ranking(rules, prices, id, quality, false)?
                .first()
                .ok_or_else(|| missing_data("supply.group".into(), "class has no member"))?;
            let good = &rules.goods[index];
            let contribution = BigRational::new(
                BigInt::from(good.category_supplied(id, 1))
                    * BigInt::from(quality.get(&good.id).copied().unwrap_or(1000)),
                1_000_000.into(),
            );
            (index, contribution)
        }
    };
    let cost = prices
        .get(index)
        .ok_or_else(|| missing_data("supply.group".into(), "price missing"))?;
    Ok(BigRational::from_integer((*cost).into()) / contribution)
}

/// Locate groups in the unchanged full-year purposes used for holding caps.
pub(super) fn groups(
    rules: &Rules,
    def: &crate::BuildingType,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<Vec<Group>, DataError> {
    let mut counts = vec![0_u64; def.methods.len()];
    for level in &building.level_records {
        let Some(count) = counts.get_mut(level.method as usize) else {
            return Err(missing_data("supply.group".into(), "unknown method"));
        };
        *count += 1;
    }
    let mut offset = 0;
    let mut groups = Vec::new();
    for (method, count) in def.methods.iter().zip(counts) {
        if count == 0 {
            continue;
        }
        let Some(producer) = method.producer.as_deref() else {
            continue;
        };
        let places = method
            .jobs
            .iter()
            .find(|job| job.id == producer)
            .map_or(0, |job| u64::from(job.places));
        let mut ranked = Vec::new();
        for recipe in &method.recipes {
            if !matches!(
                recipe.input,
                crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
            ) {
                continue;
            }
            let mut value = BigInt::from(0);
            for (id, amount) in &recipe.outputs_milli {
                let index = rules
                    .goods
                    .iter()
                    .position(|good| good.id == *id)
                    .ok_or_else(|| missing_data("supply.group".into(), "unknown output"))?;
                value += BigInt::from(*amount) * BigInt::from(prices[index]);
            }
            ranked.push((recipe, value));
        }
        ranked.sort_by(|(a, av), (b, bv)| {
            (bv * BigInt::from(a.work_milli)).cmp(&(av * BigInt::from(b.work_milli)))
        });
        let start = offset;
        let mut alternatives = Vec::new();
        for (recipe, _) in ranked {
            let mut days = 0_u64;
            for month in 1..=12 {
                let active = recipe.season.as_ref().is_none_or(|season| {
                    rules
                        .seasons
                        .get(season)
                        .and_then(|months| months.get(usize::from(month - 1)))
                        .is_some_and(|share| *share > 0)
                });
                if active {
                    days += u64::from(
                        ck_sim::days_in_month(year, month)
                            .map_err(|_| missing_data("supply.group".into(), "invalid year"))?,
                    );
                }
            }
            if recipe.work_milli == 0 {
                return Err(missing_data("supply.group".into(), "zero work"));
            }
            let batches = BigRational::new(
                BigInt::from(count)
                    * BigInt::from(places)
                    * BigInt::from(days)
                    * BigInt::from(1000),
                recipe.work_milli.into(),
            );
            let requirements = recipe_batch::requirements(rules, method, recipe)?;
            offset += requirements.len();
            let mut containers = BigRational::from_integer(0.into());
            for (good, output) in &recipe.outputs_milli {
                if let Some(ratio) = method.containers_per_output.get(good) {
                    containers += BigRational::new(
                        BigInt::from(*output) * BigInt::from(ratio.numerator),
                        BigInt::from(1000) * BigInt::from(ratio.denominator),
                    );
                }
            }
            alternatives.push(Alternative {
                requirements,
                batches,
                container_per_batch: containers,
            });
        }
        if alternatives.len() < 2 {
            continue;
        }
        groups.push(make_group(rules, prices, start, offset, alternatives)?);
    }
    Ok(groups)
}

fn make_group(
    rules: &Rules,
    prices: &[u64],
    start: usize,
    end: usize,
    recipes: Vec<Alternative>,
) -> Result<Group, DataError> {
    let mut preferred = 0;
    let mut best = None;
    let mut full_containers = BigRational::from_integer(0.into());
    for (index, alternative) in recipes.iter().enumerate() {
        full_containers += &alternative.container_per_batch * &alternative.batches;
        let mut cost = BigRational::from_integer(0.into());
        for requirement in &alternative.requirements {
            cost += price(rules, prices, &requirement.input)?
                * &requirement.per_batch
                * &alternative.batches;
        }
        if best.as_ref().is_none_or(|prior| cost < *prior) {
            best = Some(cost);
            preferred = index;
        }
    }
    Ok(Group {
        start,
        end,
        recipes,
        preferred,
        full_containers,
    })
}

fn members(
    rules: &Rules,
    prices: &[u64],
    input: &Input,
) -> Result<Vec<(usize, BigRational)>, DataError> {
    match input {
        Input::Good(index) if *index < rules.goods.len() => {
            Ok(vec![(*index, BigRational::from_integer(1.into()))])
        }
        Input::Good(_) => Err(missing_data("supply.group".into(), "unknown good")),
        Input::Class { id, quality } => Ok(fuel::class_ranking(rules, prices, id, quality, false)?
            .into_iter()
            .map(|index| {
                let good = &rules.goods[index];
                let effective = BigRational::new(
                    BigInt::from(good.category_supplied(id, 1))
                        * BigInt::from(quality.get(&good.id).copied().unwrap_or(1000)),
                    1_000_000.into(),
                );
                (index, effective)
            })
            .collect()),
    }
}

/// Exact batch limit with shared goods; the second requirement sees the first's draw.
fn complete_batches(
    rules: &Rules,
    prices: &[u64],
    balance: &[BigRational],
    requirements: &[recipe_batch::Requirement],
    maximum: &BigRational,
) -> Result<BigRational, DataError> {
    let zero = BigRational::from_integer(0.into());
    if requirements.is_empty() || requirements.len() > 2 {
        return Err(missing_data(
            "supply.group".into(),
            "unsupported requirements",
        ));
    }
    let sources = requirements
        .iter()
        .map(|item| members(rules, prices, &item.input))
        .collect::<Result<Vec<_>, _>>()?;
    let capacities: Vec<_> = sources
        .iter()
        .map(|source| {
            source.iter().fold(zero.clone(), |sum, (index, value)| {
                sum + &balance[*index] * value
            })
        })
        .collect();
    let mut limit = maximum.clone();
    for (capacity, requirement) in capacities.iter().zip(requirements) {
        limit = limit.min(capacity / &requirement.per_batch);
    }
    if requirements.len() == 2 && limit > zero {
        let mut second = vec![zero.clone(); balance.len()];
        for (index, value) in &sources[1] {
            second[*index] = value.clone();
        }
        let (mut prior_a, mut prior_b, mut feasible) = (zero.clone(), zero.clone(), zero.clone());
        for (index, value_a) in &sources[0] {
            if balance[*index] == zero {
                continue;
            }
            let value_b = &second[*index];
            let low = &prior_a / &requirements[0].per_batch;
            if low > limit {
                break;
            }
            let high = (&prior_a + &balance[*index] * value_a) / &requirements[0].per_batch;
            let numerator = &capacities[1] - &prior_b + &prior_a * value_b / value_a;
            let denominator =
                &requirements[1].per_batch + &requirements[0].per_batch * value_b / value_a;
            let candidate = limit.clone().min(high).min(numerator / denominator);
            if candidate >= low {
                feasible = feasible.max(candidate);
            }
            prior_a += &balance[*index] * value_a;
            prior_b += &balance[*index] * value_b;
        }
        limit = feasible;
    }
    Ok(limit)
}

/// Draw up to the requested effective quantity and return its exact shortfall.
fn draw(
    rules: &Rules,
    prices: &[u64],
    balance: &mut [BigRational],
    input: &Input,
    need: &BigRational,
) -> Result<BigRational, DataError> {
    let mut left = need.clone();
    for (index, effective) in members(rules, prices, input)? {
        let take = balance[index].clone().min(&left / &effective);
        balance[index] -= &take;
        left -= take * effective;
    }
    Ok(left)
}

pub(super) struct GroupPlan {
    pub wants: Vec<u64>,
    pub container_delta: BigRational,
    pub shortfalls: Vec<(Input, BigRational)>,
}

pub(super) fn plan(
    rules: &Rules,
    prices: &[u64],
    stock: &mut [u64],
    pantry: &mut [BigRational],
    group: &Group,
) -> Result<GroupPlan, DataError> {
    let zero = BigRational::from_integer(0.into());
    let mut balance: Vec<_> = stock
        .iter()
        .zip(pantry.iter())
        .map(|(&whole, opened)| opened + BigInt::from(whole))
        .collect();
    let initial = balance.clone();
    let mut remaining = BigRational::from_integer(1.into());
    let mut containers = zero.clone();
    for (index, item) in group.recipes.iter().enumerate() {
        if index == group.preferred || remaining == zero {
            continue;
        }
        let batches = complete_batches(
            rules,
            prices,
            &balance,
            &item.requirements,
            &(&item.batches * &remaining),
        )?;
        if batches == zero {
            continue;
        }
        for requirement in &item.requirements {
            let shortfall = draw(
                rules,
                prices,
                &mut balance,
                &requirement.input,
                &(&requirement.per_batch * &batches),
            )?;
            if shortfall != zero {
                return Err(missing_data("supply.group".into(), "batch draw underflow"));
            }
        }
        remaining -= &batches / &item.batches;
        containers += &batches * &item.container_per_batch;
    }
    let preferred = &group.recipes[group.preferred];
    let batches = &preferred.batches * &remaining;
    containers += &batches * &preferred.container_per_batch;
    let mut wants = vec![0_u64; stock.len()];
    let mut shortfalls = Vec::new();
    for requirement in &preferred.requirements {
        let shortfall = draw(
            rules,
            prices,
            &mut balance,
            &requirement.input,
            &(&requirement.per_batch * &batches),
        )?;
        if shortfall > zero {
            shortfalls.push((requirement.input.clone(), shortfall.clone()));
        }
        if let Some((index, units)) = super::order(rules, prices, &requirement.input, &shortfall)? {
            wants[index] = wants[index]
                .checked_add(units)
                .ok_or_else(|| missing_data("supply.group".into(), "want overflow"))?;
        }
    }
    for index in 0..stock.len() {
        let used = &initial[index] - &balance[index];
        let opened = pantry[index].clone().min(used.clone());
        pantry[index] -= &opened;
        let whole = u64::try_from((used - opened).ceil().to_integer())
            .map_err(|_| missing_data("supply.group".into(), "stock overflow"))?;
        stock[index] = stock[index]
            .checked_sub(whole)
            .ok_or_else(|| missing_data("supply.group".into(), "stock underflow"))?;
    }
    Ok(GroupPlan {
        wants,
        container_delta: containers - &group.full_containers,
        shortfalls,
    })
}
/// Missing non-main requirements that would make an already-held alternative usable.
pub(super) fn opening_shortfalls(
    rules: &Rules,
    prices: &[u64],
    stock: &[u64],
    pantry: &[BigRational],
    group: &Group,
) -> Result<Vec<(Input, BigRational)>, DataError> {
    let zero = BigRational::from_integer(0.into());
    let mut balance: Vec<_> = stock
        .iter()
        .zip(pantry)
        .map(|(&whole, opened)| opened + BigInt::from(whole))
        .collect();
    let mut remaining = BigRational::from_integer(1.into());
    for (index, item) in group.recipes.iter().enumerate() {
        if index == group.preferred || remaining == zero {
            continue;
        }
        let maximum = &item.batches * &remaining;
        let held = complete_batches(rules, prices, &balance, &item.requirements[..1], &maximum)?;
        if held == zero {
            continue;
        }
        let complete = complete_batches(rules, prices, &balance, &item.requirements, &held)?;
        if complete < held {
            let mut trial = balance.clone();
            let main = &item.requirements[0];
            let _ = draw(
                rules,
                prices,
                &mut trial,
                &main.input,
                &(&main.per_batch * &held),
            )?;
            let mut missing = Vec::new();
            for requirement in &item.requirements[1..] {
                let short = draw(
                    rules,
                    prices,
                    &mut trial,
                    &requirement.input,
                    &(&requirement.per_batch * &held),
                )?;
                if short > zero {
                    missing.push((requirement.input.clone(), short));
                }
            }
            if !missing.is_empty() {
                return Ok(missing);
            }
        }
        if complete > zero {
            for requirement in &item.requirements {
                let _ = draw(
                    rules,
                    prices,
                    &mut balance,
                    &requirement.input,
                    &(&requirement.per_batch * &complete),
                )?;
            }
            remaining -= &complete / &item.batches;
        }
    }
    Ok(Vec::new())
}
