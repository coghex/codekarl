//! Thirty-day building input reservations for the opening replay (CK-580, design §5.3 step R1).
//!
//! The live planner reserves a whole year of one building's inputs and upkeep. The replay reserves a month of them from a
//! stock it is given: every target is scaled by the caller's ratio *before* it is allocated, and the walk is the planner's
//! own (recipe groups in method order, then the upkeep, structural and repair purposes), so a month of an alternative that
//! would run for a year is reserved as the month it is, not as a share of the year.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Assignment, DataError, ExactRatio, Input, Purpose, Rules, annual_targets_parts, assign, group,
    missing_data,
};

/// The whole units one building keeps back, by the group or purpose that keeps them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reserve {
    /// Units by good for each method whose recipes are reserved for, in method order. A method with one goods or class recipe
    /// is a group of one.
    pub recipes: Vec<(usize, Vec<u64>)>,
    /// Units by good for each upkeep purpose, keyed by its position in the building's upkeep list (so that two purposes of
    /// one class stay apart). Containers are never reserved for.
    pub upkeep: Vec<(usize, Vec<u64>)>,
}

impl Reserve {
    /// This reserve with the units of every good that gives heat taken from `other`, a reserve of the same building.
    pub fn with_fuels_of(self, rules: &Rules, other: Self) -> Self {
        let merge = |mine: Vec<(usize, Vec<u64>)>, others: Vec<(usize, Vec<u64>)>| {
            let mut rows: BTreeMap<usize, Vec<u64>> = BTreeMap::new();
            for (from, fuel) in [(mine, false), (others, true)] {
                for (key, units) in from {
                    let row = rows.entry(key).or_insert_with(|| vec![0; units.len()]);
                    for ((kept, units), good) in row.iter_mut().zip(units).zip(&rules.goods) {
                        if crate::building_records::unclaimed(good) == fuel {
                            *kept += units;
                        }
                    }
                }
            }
            rows.retain(|_, units| units.iter().any(|&units| units > 0));
            rows.into_iter().collect()
        };
        Self {
            recipes: merge(self.recipes, other.recipes),
            upkeep: merge(self.upkeep, other.upkeep),
        }
    }
}

/// The standing building's annual upkeep and repair purposes, excluding containers.
/// Uses the planner's ordered upkeep list and treats historical year zero as year one.
///
/// # Errors
/// Returns an error for an unknown building or a plan that cannot be made.
pub fn upkeep_purposes(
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
pub(super) fn is_container(input: &Input) -> bool {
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
/// given. `year` is the year the annual targets are made for and `prices` the planner's price vector. Nothing is reserved for a recipe's
/// fresh food (CK-775): a keeping recipe takes in the evening what the homes have left.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub fn thirty_day_reserve(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    scale: &ExactRatio,
    stock: &[u64],
) -> Result<Reserve, DataError> {
    reserve_with(rules, building, year, prices, scale, stock, Vec::new())
}

/// The units by good that a building in play keeps of `stock` at payday for its next thirty days (CK-795): what the replay reserves for
/// it, and after that the wear of its boats. What is backed already of its repairs is not kept again.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub(crate) fn month_at_payday(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    stock: &[u64],
) -> Result<Vec<u64>, DataError> {
    let mut view = std::borrow::Cow::Borrowed(building);
    if building.condition.repair_intent.is_some() {
        super::credit_repair_reserve(rules, view.to_mut(), building)?;
    }
    let year = year.max(1);
    let days = if ck_sim::is_leap_year(year) { 366 } else { 365 };
    let scale = ExactRatio::from_signed(30, days);
    let boats = super::boat_purposes(rules, building)?;
    let reserve = reserve_with(rules, &view, year, prices, &scale, stock, boats)?;
    let mut kept = vec![0_u64; stock.len()];
    for (_, units) in reserve.recipes.iter().chain(&reserve.upkeep) {
        for (kept, units) in kept.iter_mut().zip(units) {
            *kept += units;
        }
    }
    Ok(kept)
}

/// [`thirty_day_reserve`] with purposes that follow the building's upkeep.
fn reserve_with(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    scale: &ExactRatio,
    stock: &[u64],
    after: Vec<Purpose>,
) -> Result<Reserve, DataError> {
    if stock.len() != rules.goods.len() {
        return Err(error("stock dimensions differ"));
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| error("unknown building"))?;
    let (mut recipes, mut upkeep) =
        annual_targets_parts(rules, definition, building, year, prices)?;
    upkeep.extend(after);
    let mut groups = group::groups(rules, definition, building, year, prices)?;
    for purpose in &mut recipes {
        if crate::supply::is_fresh_food(&purpose.input, rules) {
            purpose.target = ExactRatio::ZERO;
        }
    }
    for alternative in groups.iter_mut().flat_map(|group| &mut group.recipes) {
        let requirements = &mut alternative.requirements;
        requirements.retain(|requirement| !crate::supply::is_fresh_food(&requirement.input, rules));
    }
    let mut free = stock.to_vec();
    let mut pantry = vec![ExactRatio::ZERO; stock.len()];
    let mut reserve = Reserve::default();
    for walked in scaled_recipes(
        rules,
        definition,
        building,
        &groups,
        prices,
        scale,
        &recipes,
        &mut free,
        &mut pantry,
    )? {
        if let Some(units) = taken(&walked.before, &walked.after) {
            reserve.recipes.push((walked.method, units));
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
pub struct WorkshopMonth {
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
    ///
    /// # Errors
    /// Returns an error for an unknown good.
    #[inline]
    pub fn room(&self, good: usize) -> Result<u64, DataError> {
        units_lacking(&self.lacks, good)
    }

    /// Count `units` of `good` that arrived towards what the month lacks.
    pub fn fill(&mut self, good: usize, units: u64) {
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

/// The most units of `good` that `lacks` still take.
fn units_lacking(lacks: &[Lack], good: usize) -> Result<u64, DataError> {
    let mut units = 0_u64;
    for lack in lacks {
        for (_, effective) in lack.members.iter().filter(|(index, _)| *index == good) {
            let more = u64::try_from((&lack.left / effective).ceil().to_integer())
                .map_err(|_| error("lack overflow"))?;
            units = units
                .checked_add(more)
                .ok_or_else(|| error("lack overflow"))?;
        }
    }
    Ok(units)
}

/// What a craft workshop still takes in the year replayed before the start, from one walk over its stock (CK-684).
#[derive(Clone, Debug)]
pub struct WorkshopLacks {
    /// What its month of work still lacks. Iron ore is counted for the year.
    pub month: WorkshopMonth,
    /// What its other purposes still lack for the year: upkeep, tools, containers and rope.
    other: Vec<Lack>,
}

impl WorkshopLacks {
    /// The most units of `good` that both parts together still take.
    #[inline]
    pub fn room(&self, good: usize) -> Result<u64, DataError> {
        self.month
            .room(good)?
            .checked_add(units_lacking(&self.other, good)?)
            .ok_or_else(|| error("lack overflow"))
    }
}

/// What a craft workshop needs in a year, whatever it holds: the part of the month's walk that a caller may keep.
#[derive(Debug)]
pub struct YearlyNeeds {
    recipes: Vec<Purpose>,
    groups: Vec<group::Group>,
    upkeep: Vec<Purpose>,
    /// Thirty days as a part of the year.
    scale: ExactRatio,
}

impl YearlyNeeds {
    fn new(
        rules: &Rules,
        building: &crate::BuildingState,
        year: u16,
        prices: &[u64],
    ) -> Result<Self, DataError> {
        let definition = definition(rules, building)?;
        let year = year.max(1);
        let (recipes, upkeep) = annual_targets_parts(rules, definition, building, year, prices)?;
        let days = if ck_sim::is_leap_year(year) { 366 } else { 365 };
        Ok(Self {
            recipes,
            groups: group::groups(rules, definition, building, year, prices)?,
            upkeep,
            scale: ExactRatio::from_signed(30, days),
        })
    }

    /// The needs in the year replayed before the start, where iron ore is counted for the whole year (CK-684).
    ///
    /// # Errors
    /// Returns an error for invalid rules, records or prices.
    pub fn with_a_year_of_ore(
        rules: &Rules,
        building: &crate::BuildingState,
        year: u16,
        prices: &[u64],
    ) -> Result<Self, DataError> {
        let mut needs = Self::new(rules, building, year, prices)?;
        // The walk scales every target to the month, so ore is raised by as much first. The bloomery has one recipe; a method
        // with several would be walked as a group, which reads its own targets.
        for purpose in &mut needs.recipes {
            if matches!(&purpose.input, Input::Class { id, .. } if id == "iron_ore") {
                purpose.target = &purpose.target / &needs.scale;
            }
        }
        Ok(needs)
    }
}

fn definition<'a>(
    rules: &'a Rules,
    building: &crate::BuildingState,
) -> Result<&'a crate::BuildingType, DataError> {
    rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| error("unknown building"))
}

/// Thirty days of full work by all the standing levels of `building`, set against `stock`.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub fn workshop_month(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    stock: &[u64],
) -> Result<WorkshopMonth, DataError> {
    let needs = YearlyNeeds::new(rules, building, year, prices)?;
    Ok(walk_month(rules, building, &needs, prices, stock)?.0)
}

/// Thirty days of full work and then a year of the other purposes of `building`, set against `stock` in one walk.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub fn workshop_lacks(
    rules: &Rules,
    building: &crate::BuildingState,
    needs: &YearlyNeeds,
    prices: &[u64],
    stock: &[u64],
) -> Result<WorkshopLacks, DataError> {
    let (month, mut free, mut pantry) = walk_month(rules, building, needs, prices, stock)?;
    let assigned = assign(rules, prices, &mut free, &mut pantry, &needs.upkeep)?;
    let mut other = Vec::new();
    for (purpose, assignment) in needs.upkeep.iter().zip(assigned) {
        push_lack(rules, prices, purpose, assignment, &mut other)?;
    }
    Ok(WorkshopLacks { month, other })
}

/// Thirty days of full work and of its packaging, set against `stock` in one walk: what each ingredient of the recipes is given,
/// then the containers. The containers a recipe names itself are counted with those its goods are packed in.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub(super) fn month_and_containers(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    stock: &[u64],
) -> Result<(super::walk::Given, (Purpose, Assignment)), DataError> {
    let needs = YearlyNeeds::new(rules, building, year, prices)?;
    let mut free = stock.to_vec();
    let mut pantry = vec![ExactRatio::ZERO; stock.len()];
    let mut packaging = Purpose {
        input: Input::Class {
            id: "container".into(),
            quality: BTreeMap::new(),
        },
        target: ExactRatio::ZERO,
        daily_use: None,
        backed: BTreeMap::new(),
        makes: Vec::new(),
    };
    for purpose in needs.upkeep.iter().filter(|item| is_container(&item.input)) {
        packaging.target += &purpose.target * &needs.scale;
    }
    let mut ingredients = Vec::new();
    for walked in scaled_recipes(
        rules,
        definition(rules, building)?,
        building,
        &needs.groups,
        prices,
        &needs.scale,
        &needs.recipes,
        &mut free,
        &mut pantry,
    )? {
        packaging.target += walked.containers;
        ingredients.extend(walked.purposes);
    }
    let purposes = std::slice::from_ref(&packaging);
    let given = assign(rules, prices, &mut free, &mut pantry, purposes)?.remove(0);
    Ok((ingredients, (packaging, given)))
}

/// What `days` of work at one method lack that its recipes share between materials, set against the `usable` units (CK-816): the days
/// without material, and the materials in the order in which they are bought. What is counted as used is taken off `usable`. Nothing if no
/// day lacks material, or if the method's recipes are no choice between single materials.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub fn craft_lacks(
    rules: &Rules,
    (building, method): (&crate::BuildingState, usize),
    year: u16,
    prices: &[u64],
    days: &ExactRatio,
    usable: &mut [ExactRatio],
) -> Result<Option<super::Choice>, DataError> {
    let definition = definition(rules, building)?;
    let needs = YearlyNeeds::new(rules, building, year, prices)?;
    let ranges = method_ranges(rules, definition, building, needs.recipes.len())?;
    let start = ranges.iter().find(|range| range.method == method);
    let Some(start) = start.map(|range| range.start) else {
        return Ok(None);
    };
    let mut groups = needs.groups.into_iter();
    let Some(mut group) = groups.find(|group| group.start == start) else {
        return Ok(None);
    };
    for recipe in &mut group.recipes {
        recipe.batches = days * ExactRatio::from_unsigned(1000, recipe.work_milli.into());
    }
    let mut whole = vec![0; usable.len()];
    let plan = group::plan(rules, building, prices, &mut whole, usable, &group)?;
    Ok(group::choice_of(&group, &plan))
}

/// The units of `goods` that the boats and the repairs of a building lack for thirty days, past what it holds itself and what its month
/// of work takes of that (CK-816). Its boats' ways are set.
///
/// # Errors
/// Returns an error for invalid rules, records, prices or dimensions.
pub fn boats_and_repairs_lack(
    rules: &Rules,
    building: &crate::BuildingState,
    year: u16,
    prices: &[u64],
    goods: &BTreeSet<usize>,
) -> Result<BTreeMap<usize, ExactRatio>, DataError> {
    let mut lacks = BTreeMap::new();
    let boats = super::boat_purposes(rules, building)?;
    if boats.is_empty() && building.condition.repair_intent.is_none() {
        return Ok(lacks);
    }
    let needs = YearlyNeeds::new(rules, building, year, prices)?;
    let (_, mut free, mut pantry) = walk_month(rules, building, &needs, prices, &building.stock)?;
    for purpose in needs.upkeep.iter().chain(&boats) {
        let (_, given) =
            scaled_assign(rules, prices, &mut free, &mut pantry, purpose, &needs.scale)?;
        let members = group::members(rules, prices, &purpose.input)?;
        let serving = members.into_iter().find(|(good, _)| goods.contains(good));
        if let Some((good, effective)) = serving {
            *lacks.entry(good).or_default() += given.shortfall / effective;
        }
    }
    Ok(lacks)
}

fn push_lack(
    rules: &Rules,
    prices: &[u64],
    purpose: &Purpose,
    assignment: Assignment,
    lacks: &mut Vec<Lack>,
) -> Result<(), DataError> {
    if assignment.shortfall > ExactRatio::ZERO {
        lacks.push(Lack {
            members: group::members(rules, prices, &purpose.input)?,
            left: assignment.shortfall,
        });
    }
    Ok(())
}

/// Every good that one of the `recipes` purposes takes, containers left out.
pub(super) fn materials(
    rules: &Rules,
    prices: &[u64],
    recipes: &[Purpose],
) -> Result<BTreeSet<usize>, DataError> {
    let mut materials = BTreeSet::new();
    for purpose in recipes
        .iter()
        .filter(|purpose| purpose.target > ExactRatio::ZERO && !is_container(&purpose.input))
    {
        let members = group::members(rules, prices, &purpose.input)?;
        materials.extend(members.into_iter().map(|(good, _)| good));
    }
    Ok(materials)
}

/// Walk the recipe purposes at thirty days. Returns the month, and the stock and opened goods it leaves.
fn walk_month(
    rules: &Rules,
    building: &crate::BuildingState,
    needs: &YearlyNeeds,
    prices: &[u64],
    stock: &[u64],
) -> Result<(WorkshopMonth, Vec<u64>, Vec<ExactRatio>), DataError> {
    if stock.len() != rules.goods.len() {
        return Err(error("stock dimensions differ"));
    }
    let mut free = stock.to_vec();
    let mut pantry = vec![ExactRatio::ZERO; stock.len()];
    let mut lacks = Vec::new();
    for walked in scaled_recipes(
        rules,
        definition(rules, building)?,
        building,
        &needs.groups,
        prices,
        &needs.scale,
        &needs.recipes,
        &mut free,
        &mut pantry,
    )? {
        for (purpose, assignment) in walked.purposes {
            push_lack(rules, prices, &purpose, assignment, &mut lacks)?;
        }
    }
    let kept = stock
        .iter()
        .zip(&free)
        .map(|(held, left)| held - left)
        .collect();
    let month = WorkshopMonth { kept, lacks };
    Ok((month, free, pantry))
}

/// One method's scaled recipes.
struct ScaledMethod {
    method: usize,
    /// The stock before and after it.
    before: Vec<u64>,
    after: Vec<u64>,
    /// What each purpose was given.
    purposes: Vec<(Purpose, Assignment)>,
    /// The containers these recipes take beyond the scaled part of the building's yearly containers: those a recipe names
    /// itself, and what the chosen alternatives take more or less than all of them together.
    containers: ExactRatio,
}

/// Walk the recipe purposes of `building` over `free`, each scaled before it is allocated.
#[expect(
    clippy::too_many_arguments,
    reason = "The walk takes the planner's own inputs and the two balances it draws down."
)]
fn scaled_recipes(
    rules: &Rules,
    definition: &crate::BuildingType,
    building: &crate::BuildingState,
    groups: &[group::Group],
    prices: &[u64],
    scale: &ExactRatio,
    recipes: &[Purpose],
    free: &mut [u64],
    pantry: &mut [ExactRatio],
) -> Result<Vec<ScaledMethod>, DataError> {
    let mut walked = Vec::new();
    for range in method_ranges(rules, definition, building, recipes.len())? {
        let before = free.to_vec();
        let mut purposes = Vec::new();
        let mut containers = ExactRatio::ZERO;
        if let Some(found) = groups.iter().find(|item| item.start == range.start) {
            if found.end != range.end {
                return Err(error("a recipe group does not match its method"));
            }
            // The year's batches are scaled first, so that the grouped allocation sees the month, and the containers
            // a recipe asks for are left out, so that they neither limit an alternative nor are reserved.
            let mut month = found.clone();
            month.full_containers = &month.full_containers * scale;
            for alternative in &mut month.recipes {
                alternative.batches = &alternative.batches * scale;
                for requirement in &alternative.requirements {
                    if is_container(&requirement.input) {
                        alternative.container_per_batch += &requirement.per_batch;
                    }
                }
                alternative
                    .requirements
                    .retain(|requirement| !is_container(&requirement.input));
            }
            let month = skip_container_only(month);
            let plan = group::plan(rules, building, prices, free, pantry, &month)?;
            purposes = plan.purposes;
            containers = plan.container_delta;
        } else {
            for purpose in &recipes[range.start..range.end] {
                if is_container(&purpose.input) {
                    containers += &purpose.target * scale;
                } else {
                    purposes.push(scaled_assign(rules, prices, free, pantry, purpose, scale)?);
                }
            }
        }
        walked.push(ScaledMethod {
            method: range.method,
            before,
            after: free.to_vec(),
            purposes,
            containers,
        });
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
