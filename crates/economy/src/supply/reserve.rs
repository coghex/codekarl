//! Thirty-day building input reservations for the opening replay (CK-580, design §5.3 step R1).
//!
//! The live planner reserves a whole year of one building's inputs and upkeep. The replay reserves a month of them from a
//! stock it is given: every target is scaled by the caller's ratio *before* it is allocated, and the walk is the planner's
//! own (recipe groups in method order, then the upkeep, structural and repair purposes), so a month of an alternative that
//! would run for a year is reserved as the month it is, not as a share of the year.

use super::{
    Assignment, DataError, ExactRatio, Input, Purpose, Rules, annual_targets_parts, assign, group,
    missing_data,
};

/// The whole units one building keeps back, by the group or purpose that keeps them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reserve {
    /// Units by good for each method whose recipes are reserved for, in method order. A method with one goods or class recipe
    /// is a group of one.
    pub recipes: Vec<(usize, Vec<u64>)>,
    /// Units by good for each upkeep purpose, keyed by its position in the building's upkeep list (so that two purposes of
    /// one class stay apart). Containers are never reserved for.
    pub upkeep: Vec<(usize, Vec<u64>)>,
}

/// The standing building's annual upkeep and repair purposes, excluding containers.
/// Uses the planner's ordered upkeep list and treats historical year zero as year one.
pub(crate) fn upkeep_purposes(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
) -> Result<Vec<Purpose>, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| error("unknown building"))?;
    let (_, upkeep) = annual_targets_parts(rules, definition, building, year.max(1), prices)?;
    Ok(upkeep
        .into_iter()
        .filter(|purpose| !is_container(&purpose.input))
        .collect())
}

/// The purposes of one method with a goods or class recipe, as a range of the building's recipe purposes.
struct MethodRange {
    method: usize,
    start: usize,
    end: usize,
}

/// Containers have no step R1 reservation, as a recipe's input or as an upkeep purpose.
fn is_container(input: &Input) -> bool {
    matches!(input, Input::Class { id, .. } if id == "container")
}

fn error(problem: &str) -> DataError {
    missing_data("supply.reserve".into(), problem)
}

/// Where each method's recipe purposes sit among the building's recipe purposes, in the order `annual_targets_parts` makes
/// them. The total is checked against the purposes it made, so that the two walks cannot drift apart unseen.
fn method_ranges(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    recipe_count: usize,
) -> Result<Vec<MethodRange>, DataError> {
    let mut counts = vec![0_u64; definition.methods.len()];
    for record in &building.level_records {
        *counts
            .get_mut(record.method as usize)
            .ok_or_else(|| error("unknown method"))? += 1;
    }
    let mut offset = 0;
    let mut ranges = Vec::new();
    for (method_index, (method, count)) in definition.methods.iter().zip(counts).enumerate() {
        if count == 0 || method.producer.is_none() {
            continue;
        }
        let start = offset;
        for recipe in &method.recipes {
            if matches!(
                recipe.input,
                crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
            ) {
                offset += crate::recipe_batch::requirements(rules, method, recipe)?.len();
            }
        }
        if offset > start {
            ranges.push(MethodRange {
                method: method_index,
                start,
                end: offset,
            });
        }
    }
    if offset != recipe_count {
        return Err(error("recipe purposes do not match the methods"));
    }
    Ok(ranges)
}

/// Whole units taken from `stock` since `before`, or nothing when none were.
fn taken(before: &[u64], stock: &[u64]) -> Option<Vec<u64>> {
    let units: Vec<u64> = before.iter().zip(stock).map(|(b, s)| b - s).collect();
    units.iter().any(|&amount| amount > 0).then_some(units)
}

/// Reserve `scale` of one year's inputs and upkeep of `building` out of `stock`, with no pantry.
///
/// `stock` is the stock the building's reservations are drawn from (a storehouse's communal account, say) and is left as
/// given. `year` is the year the annual targets are made for and `prices` the planner's price vector.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub(crate) fn thirty_day_reserve(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    scale: &ExactRatio,
    stock: &[u64],
) -> Result<Reserve, DataError> {
    if stock.len() != rules.goods.len() {
        return Err(error("stock dimensions differ"));
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| error("unknown building"))?;
    let (recipes, upkeep) = annual_targets_parts(rules, definition, building, year, prices)?;
    let mut free = stock.to_vec();
    let mut pantry = vec![ExactRatio::ZERO; stock.len()];
    let mut reserve = Reserve::default();
    for (method, before, after, _) in scaled_recipes(
        rules,
        definition,
        building,
        year,
        prices,
        scale,
        &recipes,
        &mut free,
        &mut pantry,
    )? {
        if let Some(units) = taken(&before, &after) {
            reserve.recipes.push((method, units));
        }
    }
    for (position, purpose) in upkeep.iter().enumerate() {
        if is_container(&purpose.input) {
            continue;
        }
        let before = free.clone();
        scaled_assign(rules, prices, &mut free, &mut pantry, purpose, scale)?;
        if let Some(units) = taken(&before, &free) {
            reserve.upkeep.push((position, units));
        }
    }
    Ok(reserve)
}

/// The month of materials a craft workshop keeps for its own work (CK-658).
#[derive(Clone, Debug, Default)]
pub(crate) struct WorkshopMonth {
    /// Units of its stock that belong to the month, by good, the cheapest of a class first.
    pub kept: Vec<u64>,
    /// What the month still lacks of each material.
    lacks: Vec<Lack>,
}

#[derive(Clone, Debug)]
struct Lack {
    /// The goods that serve, each with what a unit of it contributes.
    members: Vec<(usize, ExactRatio)>,
    left: ExactRatio,
}

impl WorkshopMonth {
    /// The most units of `good` the month still takes. A material that several goods serve is one lack for all of them.
    pub(crate) fn room(&self, good: usize) -> Result<u64, DataError> {
        let mut units = 0_u64;
        for lack in &self.lacks {
            for (_, effective) in lack.members.iter().filter(|(index, _)| *index == good) {
                let more = u64::try_from((&lack.left / effective).ceil().to_integer())
                    .map_err(|_| error("month overflow"))?;
                units = units
                    .checked_add(more)
                    .ok_or_else(|| error("month overflow"))?;
            }
        }
        Ok(units)
    }

    /// Count `units` of `good` that arrived towards what the month lacks.
    pub(crate) fn fill(&mut self, good: usize, units: u64) {
        let mut units = ExactRatio::from(units);
        for lack in &mut self.lacks {
            for (_, effective) in lack.members.iter().filter(|(index, _)| *index == good) {
                let used = units.clone().min(&lack.left / effective);
                lack.left -= &used * effective;
                units -= used;
            }
        }
    }
}

/// Thirty days of full work by all the standing levels of `building`, set against `stock`.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub(crate) fn workshop_month(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    stock: &[u64],
) -> Result<WorkshopMonth, DataError> {
    if stock.len() != rules.goods.len() {
        return Err(error("stock dimensions differ"));
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| error("unknown building"))?;
    let year = year.max(1);
    let (recipes, _) = annual_targets_parts(rules, definition, building, year, prices)?;
    let days = if ck_sim::is_leap_year(year) { 366 } else { 365 };
    let scale = ExactRatio::from_signed(30, days);
    let mut free = stock.to_vec();
    let mut pantry = vec![ExactRatio::ZERO; stock.len()];
    let mut lacks = Vec::new();
    for (_, _, _, purposes) in scaled_recipes(
        rules,
        definition,
        building,
        year,
        prices,
        &scale,
        &recipes,
        &mut free,
        &mut pantry,
    )? {
        for (purpose, assignment) in purposes {
            if assignment.shortfall > ExactRatio::ZERO {
                lacks.push(Lack {
                    members: group::members(rules, prices, &purpose.input)?,
                    left: assignment.shortfall,
                });
            }
        }
    }
    let kept = stock
        .iter()
        .zip(&free)
        .map(|(held, left)| held - left)
        .collect();
    Ok(WorkshopMonth { kept, lacks })
}

/// One method's scaled recipes: the method, the stock before and after it, and what each purpose was given.
type ScaledMethod = (usize, Vec<u64>, Vec<u64>, Vec<(Purpose, Assignment)>);

/// Walk the recipe purposes of `building` over `free`, each scaled before it is allocated.
#[expect(
    clippy::too_many_arguments,
    reason = "The walk takes the planner's own inputs and the two balances it draws down."
)]
fn scaled_recipes(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    scale: &ExactRatio,
    recipes: &[Purpose],
    free: &mut [u64],
    pantry: &mut [ExactRatio],
) -> Result<Vec<ScaledMethod>, DataError> {
    let groups = group::groups(rules, definition, building, year, prices)?;
    let mut walked = Vec::new();
    for range in method_ranges(rules, definition, building, recipes.len())? {
        let before = free.to_vec();
        let mut purposes = Vec::new();
        if let Some(found) = groups.iter().find(|item| item.start == range.start) {
            if found.end != range.end {
                return Err(error("a recipe group does not match its method"));
            }
            // The year's batches are scaled first, so that the grouped allocation sees the month, and the containers
            // a recipe asks for are left out, so that they neither limit an alternative nor are reserved.
            let mut month = found.clone();
            for alternative in &mut month.recipes {
                alternative.batches = &alternative.batches * scale;
                alternative
                    .requirements
                    .retain(|requirement| !is_container(&requirement.input));
            }
            let month = skip_container_only(month);
            purposes = group::plan(rules, building, prices, free, pantry, &month)?.purposes;
        } else {
            for purpose in recipes[range.start..range.end]
                .iter()
                .filter(|purpose| !is_container(&purpose.input))
            {
                purposes.push(scaled_assign(rules, prices, free, pantry, purpose, scale)?);
            }
        }
        walked.push((range.method, before, free.to_vec(), purposes));
    }
    Ok(walked)
}

/// Skip an alternative that asks for nothing but containers once they are left out (design ruling on CK-580, option c).
///
/// It reserves nothing and takes no share of the thirty days of work, as an alternative with no batches is skipped, so the others
/// are walked as if it were not there. The ledger cannot count on it running: containers are never reserved, and the replay opens
/// them only from stock left free. `group::plan` cannot compute a recipe with no requirement, which is the other reason. A preferred
/// alternative that asks for nothing but containers draws nothing from the work the others leave, as it stands.
fn skip_container_only(month: group::Group) -> group::Group {
    let group::Group {
        start,
        end,
        recipes,
        preferred,
        full_containers,
    } = month;
    let mut kept = Vec::new();
    let mut preferred_at = 0;
    for (index, alternative) in recipes.into_iter().enumerate() {
        if index == preferred {
            preferred_at = kept.len();
            kept.push(alternative);
        } else if !alternative.requirements.is_empty() {
            kept.push(alternative);
        }
    }
    group::Group {
        start,
        end,
        recipes: kept,
        preferred: preferred_at,
        full_containers,
    }
}

fn scaled_assign(
    rules: &Rules,
    prices: &[u64],
    stock: &mut [u64],
    pantry: &mut [ExactRatio],
    purpose: &Purpose,
    scale: &ExactRatio,
) -> Result<(Purpose, Assignment), DataError> {
    let mut month = purpose.clone();
    month.target = &month.target * scale;
    let assignment = assign(rules, prices, stock, pantry, std::slice::from_ref(&month))?.remove(0);
    Ok((month, assignment))
}
