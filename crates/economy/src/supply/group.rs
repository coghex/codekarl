//! Stock-independent groups of alternative recipes sharing one method's work.
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

use super::Input;
use crate::{DataError, Rules, fuel, missing_data, recipe_batch};

/// One recipe of a group that can take the place of the others.
#[derive(Clone, Debug)]
pub struct Alternative {
    /// What a batch needs.
    pub requirements: Vec<recipe_batch::Requirement>,
    /// Whether each need is brought in.
    pub procured: Vec<bool>,
    /// The batches of the year.
    pub batches: ExactRatio,
    /// What a batch needs of a container.
    pub container_per_batch: ExactRatio,
    /// The work of a batch, in thousandths of a day.
    pub work_milli: u64,
    /// Whether the recipe runs on every day of the year.
    pub all_year: bool,
    /// Its place in the order in which the group's materials are bought (CK-813), from 0.
    pub rank: usize,
    /// The goods that the recipe makes, by-products too.
    pub makes: Vec<usize>,
}

/// The recipes of a method that can take each other's place.
#[derive(Clone, Debug)]
pub struct Group {
    /// The first of them among the method's recipes.
    pub start: usize,
    /// The one after the last.
    pub end: usize,
    /// The recipes.
    pub recipes: Vec<Alternative>,
    /// The one that the building prefers.
    pub preferred: usize,
    /// The containers that a full year needs.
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

/// The days of the months in which a recipe is worked, and whether that is the whole year.
fn working_days(
    rules: &Rules,
    recipe: &crate::Recipe,
    year: u16,
) -> Result<(u64, bool), DataError> {
    let mut days = 0_u64;
    let mut all_year = true;
    for month in 1..=12 {
        let active = recipe.season.as_ref().is_none_or(|season| {
            rules
                .seasons
                .get(season)
                .and_then(|months| months.get(usize::from(month - 1)))
                .is_some_and(|share| *share > 0)
        });
        all_year &= active;
        if active {
            days += u64::from(
                ck_sim::days_in_month(year, month)
                    .map_err(|_| missing_data("supply.group".into(), "invalid year"))?,
            );
        }
    }
    Ok((days, all_year))
}

/// Locate groups in the unchanged full-year purposes used for holding caps.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn groups(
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
    let mut values = Vec::new();
    for (recipe, value) in ranked {
        let (days, all_year) = working_days(rules, recipe, year)?;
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
            work_milli: recipe.work_milli,
            all_year,
            rank: 0,
            makes: recipe_batch::makes(rules, recipe)?,
        });
        values.push(ExactRatio::new(value, 1000.into()));
    }
    if alternatives.len() < 2 {
        return Ok(None);
    }
    make_group(rules, prices, start, *offset, alternatives, &values).map(Some)
}

/// The group prefers to buy for the recipe that leaves the most for a day's work: what a batch is worth, `values`, less what its
/// materials cost (CK-813). Of equals the one with the cheaper materials for a day comes first, then the earlier in the working order,
/// which stays as it is.
fn make_group(
    rules: &Rules,
    prices: &[u64],
    start: usize,
    end: usize,
    mut recipes: Vec<Alternative>,
    values: &[ExactRatio],
) -> Result<Group, DataError> {
    let mut full_containers = ExactRatio::ZERO;
    let mut order = Vec::with_capacity(recipes.len());
    for (index, (alternative, value)) in recipes.iter().zip(values).enumerate() {
        full_containers += &alternative.container_per_batch * &alternative.batches;
        let mut cost = ExactRatio::ZERO;
        for (requirement, &procured) in alternative.requirements.iter().zip(&alternative.procured) {
            if !procured {
                continue;
            }
            cost += price(rules, prices, &requirement.input)? * &requirement.per_batch;
        }
        let work = BigInt::from(alternative.work_milli);
        order.push(((value - &cost) / work.clone(), cost / work, index));
    }
    order.sort_by(|(left, left_cost, _), (right, right_cost, _)| {
        right.cmp(left).then_with(|| left_cost.cmp(right_cost))
    });
    let preferred = order.first().map_or(0, |&(_, _, index)| index);
    for (rank, (_, _, index)) in order.into_iter().enumerate() {
        recipes[index].rank = rank;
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

impl Group {
    /// What the preferred recipe still lacks as an order that any of the group's materials may fill (CK-813): each alternative takes
    /// one good of its own, no containers, and runs all year. Need and supplies are in days of work.
    pub(super) fn choice(&self, plan: &GroupPlan) -> Option<super::Choice> {
        let [(_, assignment)] = plan.purposes.as_slice() else {
            return None;
        };
        let mut ranked: Vec<&Alternative> = self.recipes.iter().collect();
        ranked.sort_by_key(|recipe| recipe.rank);
        let mut members: Vec<super::Alternative> = Vec::with_capacity(ranked.len());
        for recipe in ranked {
            let [requirement] = recipe.requirements.as_slice() else {
                return None;
            };
            let Input::Good(good) = requirement.input else {
                return None;
            };
            if !recipe.all_year
                || recipe.container_per_batch != ExactRatio::ZERO
                || members.iter().any(|member| member.good == good)
            {
                return None;
            }
            let day = ExactRatio::from_unsigned(u128::from(recipe.work_milli), 1000);
            members.push(super::Alternative {
                good,
                supply: day / &requirement.per_batch,
                wanted: 0,
                makes: recipe.makes.clone(),
            });
        }
        let first = members.first_mut()?;
        let lots = plan.lots.iter().filter(|lot| lot.good == first.good);
        first.wanted = lots.map(|lot| lot.units).sum();
        if first.wanted == 0 {
            return None;
        }
        let need = &assignment.shortfall * &first.supply;
        Some(super::Choice { need, members })
    }
}

pub(super) struct GroupPlan {
    pub lots: Vec<super::RecipeLot>,
    pub container_delta: ExactRatio,
    /// The preferred recipe's purposes, one for each requirement, with what was assigned to each.
    pub purposes: Vec<(super::Purpose, super::Assignment)>,
}

/// Plans one grouped recipe against mutable `stock` and `pantry` balances for tests.
///
/// # Errors
/// Returns an error if the building or group balances overflow.
#[cfg(any(test, feature = "test-fixtures"))]
pub(crate) fn test_plan(
    rules: &Rules,
    building: &crate::BuildingState,
    prices: &[u64],
    stock: &mut [u64],
    pantry: &mut [ExactRatio],
    group: &Group,
) -> Result<(), DataError> {
    plan(rules, building, prices, stock, pantry, group).map(|_| ())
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
        lots: preferred_plan.lots,
        container_delta: containers - &group.full_containers,
        purposes: preferred_plan.purposes,
    })
}

struct PreferredPurposes {
    lots: Vec<super::RecipeLot>,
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
    let mut lots = Vec::new();
    let mut purposes = Vec::new();
    for (requirement, &procured) in preferred.requirements.iter().zip(&preferred.procured) {
        if !procured {
            purposes.push((
                super::Purpose {
                    input: requirement.input.clone(),
                    target: zero.clone(),
                    daily_use: None,
                    backed: std::collections::BTreeMap::new(),
                    makes: preferred.makes.clone(),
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
            makes: preferred.makes.clone(),
        };
        let assignment = super::Assignment {
            stock: vec![0; goods],
            pantry: assigned,
            shortfall,
        };
        let ordered = super::order_lots(rules, building, prices, &purpose, &assignment)?;
        lots.extend(ordered.into_iter().map(|(good, units)| super::RecipeLot {
            good,
            units,
            makes: preferred.makes.clone(),
        }));
        purposes.push((purpose, assignment));
    }
    Ok(PreferredPurposes { lots, purposes })
}
#[cfg(test)]
mod tests;
