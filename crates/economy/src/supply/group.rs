//! Stock-independent groups of alternative recipes sharing one method's work.
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

use super::Input;
use crate::{DataError, Rules, fuel, missing_data, recipe_batch};

#[derive(Clone, Debug)]
pub(super) struct Alternative {
    pub requirements: Vec<recipe_batch::Requirement>,
    pub procured: Vec<bool>,
    pub batches: ExactRatio,
    pub container_per_batch: ExactRatio,
}

#[derive(Clone, Debug)]
pub(super) struct Group {
    pub start: usize,
    pub end: usize,
    pub recipes: Vec<Alternative>,
    pub preferred: usize,
    pub full_containers: ExactRatio,
}

fn price(rules: &Rules, prices: &[u64], input: &Input) -> Result<ExactRatio, DataError> {
    let (index, contribution) = match input {
        Input::Good(index) => (*index, ExactRatio::ONE),
        Input::Class { id, quality } => {
            let (index, effective) = fuel::cheapest_class_member(rules, prices, id, quality)?
                .ok_or_else(|| missing_data("supply.group".into(), "class has no member"))?;
            (index, ExactRatio::from_unsigned(effective, 1_000_000))
        }
        Input::BuildingClass(id) => {
            let (index, supply) =
                crate::building_condition::cheapest_building_class_member(rules, prices, id)?
                    .ok_or_else(|| missing_data("supply.group".into(), "class has no member"))?;
            (index, ExactRatio::from_unsigned(supply, 1000))
        }
    };
    let cost = prices
        .get(index)
        .ok_or_else(|| missing_data("supply.group".into(), "price missing"))?;
    Ok(ExactRatio::from(*cost) / contribution)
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
        if let Some(group) = method_group(rules, method, count, year, prices, &mut offset)? {
            groups.push(group);
        }
    }
    Ok(groups)
}

fn method_group(
    rules: &Rules,
    method: &crate::Method,
    count: u64,
    year: u16,
    prices: &[u64],
    offset: &mut usize,
) -> Result<Option<Group>, DataError> {
    if count == 0 {
        return Ok(None);
    }
    let Some(producer) = method.producer.as_deref() else {
        return Ok(None);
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
    let start = *offset;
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
        let batches = ExactRatio::new(
            BigInt::from(count) * BigInt::from(places) * BigInt::from(days) * BigInt::from(1000),
            recipe.work_milli.into(),
        );
        let requirements = recipe_batch::requirements(rules, method, recipe)?;
        *offset += requirements.len();
        let procured: Vec<bool> = requirements
            .iter()
            .map(|req| !fuel::is_zero_procurement_input(rules, method, &req.input))
            .collect();
        if !procured.iter().any(|&item| item) {
            continue;
        }
        let mut containers = ExactRatio::ZERO;
        for (good, output) in &recipe.outputs_milli {
            if let Some(ratio) = method.containers_per_output.get(good) {
                containers += ExactRatio::new(
                    BigInt::from(*output) * BigInt::from(ratio.numerator),
                    BigInt::from(1000) * BigInt::from(ratio.denominator),
                );
            }
        }
        alternatives.push(Alternative {
            requirements,
            procured,
            batches,
            container_per_batch: containers,
        });
    }
    if alternatives.len() < 2 {
        return Ok(None);
    }
    make_group(rules, prices, start, *offset, alternatives).map(Some)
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
    let mut full_containers = ExactRatio::ZERO;
    for (index, alternative) in recipes.iter().enumerate() {
        full_containers += &alternative.container_per_batch * &alternative.batches;
        let mut cost = ExactRatio::ZERO;
        for (requirement, &procured) in alternative.requirements.iter().zip(&alternative.procured) {
            if !procured {
                continue;
            }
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

pub(super) fn members(
    rules: &Rules,
    prices: &[u64],
    input: &Input,
) -> Result<Vec<(usize, ExactRatio)>, DataError> {
    match input {
        Input::Good(index) if *index < rules.goods.len() => Ok(vec![(*index, ExactRatio::ONE)]),
        Input::Good(_) => Err(missing_data("supply.group".into(), "unknown good")),
        Input::Class { id, quality } => Ok(fuel::class_ranking_with_effective(
            rules, prices, id, quality, false,
        )?
        .into_iter()
        .map(|(index, effective)| (index, ExactRatio::from_unsigned(effective, 1_000_000)))
        .collect()),
        Input::BuildingClass(id) => super::building_members(rules, prices, id),
    }
}

/// Exact batch limit with shared goods; the second requirement sees the first's draw.
///
/// Three or more requirements are exact only when no good can serve two of them: then no
/// requirement's draw changes what another can draw, and each requirement's own limit stands.
/// Validated rules guarantee this (`three or more recipe inputs share good`), but the planner
/// refuses a violation instead of relying on it.
fn complete_batches(
    rules: &Rules,
    prices: &[u64],
    balance: &[ExactRatio],
    requirements: &[recipe_batch::Requirement],
    procured: &[bool],
    maximum: &ExactRatio,
) -> Result<ExactRatio, DataError> {
    let zero = ExactRatio::ZERO;
    let active: Vec<&recipe_batch::Requirement> = requirements
        .iter()
        .zip(procured)
        .filter_map(|(item, &keep)| keep.then_some(item))
        .collect();
    if active.is_empty() {
        return Err(missing_data(
            "supply.group".into(),
            "unsupported requirements",
        ));
    }
    let sources = active
        .iter()
        .map(|item| members(rules, prices, &item.input))
        .collect::<Result<Vec<_>, _>>()?;
    if active.len() > 2 {
        let mut served = std::collections::BTreeSet::new();
        for source in &sources {
            let own: std::collections::BTreeSet<_> =
                source.iter().map(|(index, _)| *index).collect();
            if own.iter().any(|index| !served.insert(*index)) {
                return Err(missing_data(
                    "supply.group".into(),
                    "three or more requirements share a good",
                ));
            }
        }
    }
    let capacities: Vec<_> = sources
        .iter()
        .map(|source| {
            source.iter().fold(zero.clone(), |sum, (index, value)| {
                sum + &balance[*index] * value
            })
        })
        .collect();
    let mut limit = maximum.clone();
    for (capacity, requirement) in capacities.iter().zip(&active) {
        limit = limit.min(capacity / &requirement.per_batch);
    }
    if active.len() == 2 && limit > zero {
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
            let low = &prior_a / &active[0].per_batch;
            if low > limit {
                break;
            }
            let high = (&prior_a + &balance[*index] * value_a) / &active[0].per_batch;
            let numerator = &capacities[1] - &prior_b + &prior_a * value_b / value_a;
            let denominator = &active[1].per_batch + &active[0].per_batch * value_b / value_a;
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
    balance: &mut [ExactRatio],
    input: &Input,
    need: &ExactRatio,
) -> Result<ExactRatio, DataError> {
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
    pub container_delta: ExactRatio,
    /// The preferred recipe's purposes, one for each requirement, with what was assigned to each.
    pub purposes: Vec<(super::Purpose, super::Assignment)>,
}

pub(super) fn plan(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    stock: &mut [u64],
    pantry: &mut [ExactRatio],
    group: &Group,
) -> Result<GroupPlan, DataError> {
    let zero = ExactRatio::ZERO;
    let mut balance: Vec<_> = stock
        .iter()
        .zip(pantry.iter())
        .map(|(&whole, opened)| opened + BigInt::from(whole))
        .collect();
    let initial = balance.clone();
    let mut remaining = ExactRatio::ONE;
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
            &item.procured,
            &(&item.batches * &remaining),
        )?;
        if batches == zero {
            continue;
        }
        for (requirement, &procured) in item.requirements.iter().zip(&item.procured) {
            if !procured {
                continue;
            }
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
    let preferred_plan =
        preferred_purposes(rules, building, prices, &mut balance, preferred, &batches)?;
    let (wants, purposes) = (preferred_plan.wants, preferred_plan.purposes);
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
        purposes,
    })
}

struct PreferredPurposes {
    wants: Vec<u64>,
    purposes: Vec<(super::Purpose, super::Assignment)>,
}

fn preferred_purposes(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    balance: &mut [ExactRatio],
    preferred: &Alternative,
    batches: &ExactRatio,
) -> Result<PreferredPurposes, DataError> {
    let zero = ExactRatio::ZERO;
    let goods = rules.goods.len();
    let mut wants = vec![0_u64; goods];
    let mut purposes = Vec::new();
    for (requirement, &procured) in preferred.requirements.iter().zip(&preferred.procured) {
        if !procured {
            purposes.push((
                super::Purpose {
                    input: requirement.input.clone(),
                    target: zero.clone(),
                    daily_use: None,
                    backed: std::collections::BTreeMap::new(),
                },
                super::Assignment {
                    stock: vec![0; goods],
                    pantry: vec![zero.clone(); goods],
                    shortfall: zero.clone(),
                },
            ));
            continue;
        }
        let before = balance.to_vec();
        let residual = &requirement.per_batch * batches;
        let shortfall = draw(rules, prices, balance, &requirement.input, &residual)?;
        let assigned = before
            .iter()
            .zip(balance.iter())
            .map(|(a, b)| a - b)
            .collect();
        let purpose = super::Purpose {
            input: requirement.input.clone(),
            target: residual,
            daily_use: Some(&requirement.per_batch * &preferred.batches / BigInt::from(365)),
            backed: std::collections::BTreeMap::new(),
        };
        let assignment = super::Assignment {
            stock: vec![0; goods],
            pantry: assigned,
            shortfall,
        };
        for (index, units) in super::order_lots(rules, building, prices, &purpose, &assignment)? {
            wants[index] = wants[index]
                .checked_add(units)
                .ok_or_else(|| missing_data("supply.group".into(), "want overflow"))?;
        }
        purposes.push((purpose, assignment));
    }
    Ok(PreferredPurposes { wants, purposes })
}
#[cfg(test)]
mod tests;
