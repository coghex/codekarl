//! Work done only for those who have asked for its goods (CK-877): the grinding of grain.
//!
//! A method that names a class in `made_to_order` does nothing by itself. Whoever plans the building's day sets the orders, each of them
//! whole units of one good of that class for one home or for sale, the first to be served first. Without orders the method takes no
//! inputs, wears nothing and makes nothing.
//!
//! The work divides its inputs as finely as it needs. A unit that is only partly made stays with whoever it is made for until it is
//! whole, past paydays and pauses. The other goods of the work, such as husks, lie together in the building until they make a unit.

use ck_sim::exact_ratio::ExactRatio;

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, LevelRecord, Method, Recipe, RecipeInput,
    RecipeState, Rules,
    fractions::Fraction,
    missing_data,
    recipe::{fraction_value, split_fraction},
};

pub(crate) mod room;

pub(crate) use room::fit_task;
pub(crate) use room::without;

pub(crate) use crate::method_rules::judged;
pub(crate) use crate::method_rules::judging;
use crate::method_rules::serves;
pub(crate) use crate::state_records::work::Order;
pub(crate) use crate::state_records::work::ToOrder;

/// The part of a unit of `good` begun for `recipient`.
///
/// # Errors
/// Returns an error for an invalid saved fraction.
pub(crate) fn begun(
    work: &ToOrder,
    good: u32,
    recipient: Option<u32>,
) -> Result<ExactRatio, DataError> {
    let begun = work.unfinished.get(&good);
    fraction_value(begun.and_then(|parts| parts.get(&recipient)))
}

fn fail() -> DataError {
    missing_data(
        "production.to_order".into(),
        "invalid work to order or arithmetic",
    )
}

/// The thousandths of `good` that a batch of `recipe` makes, where the recipe is worked for orders of it.
fn made_for_orders(rules: &Rules, class: &str, recipe: &Recipe, good: u32) -> Option<u64> {
    let item = rules.goods.get(good as usize)?;
    let made = recipe.outputs_milli.get(&item.id).copied()?;
    (made > 0 && serves(rules, good, class)).then_some(made)
}

/// A recipe to be worked in one pass over a method's work.
pub(crate) struct Task {
    pub(crate) recipe: usize,
    /// The order it is for. None for a method that is not worked to order.
    pub(crate) order: Option<OrderTask>,
}

/// What an order asks of a recipe.
pub(crate) struct OrderTask {
    /// Its place in the list of orders.
    pub(crate) index: usize,
    /// The batches that finish it.
    batches: Fraction,
    /// The part of a unit that is begun for it.
    begun: ExactRatio,
    /// The thousandths of its good in a batch.
    made: u64,
}

impl Task {
    /// The part of `work` days that may go to the task.
    pub(crate) fn within(&self, recipe: &Recipe, work: Fraction) -> Fraction {
        match &self.order {
            Some(order) => {
                work.min(&(order.batches).mul(&Fraction::ratio(recipe.work_milli.into(), 1000)))
            }
            None => work,
        }
    }
}

/// What a method works on, one after another: its recipes by the worth of a day's work or, where it is worked to order, its orders
/// (CK-877). Whoever plans them takes the room for each with [`fit_task`], once it knows what there is time, grain and stone for.
///
/// # Errors
/// Returns an error for invalid prices, outputs, work or saved fractions.
pub(crate) fn tasks(
    rules: &Rules,
    prices: &[u64],
    method: &Method,
    building: &BuildingState,
) -> Result<Vec<Task>, DataError> {
    let state = &building.recipe_state;
    if method.made_to_order.is_none() {
        let order = crate::daily_recipe::recipe_order(rules, prices, method)?;
        let whole = |recipe| Task {
            recipe,
            order: None,
        };
        return Ok(order.into_iter().map(whole).collect());
    }
    remaining(rules, method, &state.to_order.orders, &state.to_order)
}

/// What a method still has to do on these `orders`, in their order, with what `state` has begun.
fn remaining(
    rules: &Rules,
    method: &Method,
    orders: &[Order],
    state: &ToOrder,
) -> Result<Vec<Task>, DataError> {
    let Some(class) = &method.made_to_order else {
        return Ok(Vec::new());
    };
    let mut credited = std::collections::BTreeSet::new();
    let mut tasks = Vec::new();
    for (index, order) in orders.iter().enumerate() {
        let mut recipes = method.recipes.iter().enumerate();
        let Some((recipe, made)) = recipes.find_map(|(at, recipe)| {
            made_for_orders(rules, class, recipe, order.good).map(|made| (at, made))
        }) else {
            continue;
        };
        let left = order.wanted.saturating_sub(order.made);
        if left == 0 {
            continue;
        }
        // What is begun counts once, for the first order of the same recipient.
        let begun = if credited.insert((order.good, order.recipient)) {
            begun(state, order.good, order.recipient)?
        } else {
            ExactRatio::ZERO
        };
        let left = ExactRatio::from(left) - &begun;
        if left <= ExactRatio::ZERO {
            continue;
        }
        let batches = left * ExactRatio::from_unsigned(1000, made.into());
        tasks.push(Task {
            recipe,
            order: Some(OrderTask {
                index,
                batches: Fraction::from_nonnegative_rational(&batches).ok_or_else(fail)?,
                begun,
                made,
            }),
        });
    }
    Ok(tasks)
}

/// Books what a task has made, in thousandths of a unit by good: the goods ordered to its order, the others to the building's own carry.
/// Whole units wait in `finished`.
pub(crate) fn book(
    rules: &Rules,
    state: &mut RecipeState,
    order: usize,
    made: &BTreeMap<String, Fraction>,
) -> Result<(), DataError> {
    let mut next = state.to_order.clone();
    let mut whole_milli = state.output_milli.clone();
    let mut fractions = state.output_fractions.clone();
    for (id, amount) in made {
        let good = rules.good_index_by_id(id).ok_or_else(fail)?;
        let good = u32::try_from(good).map_err(|_| fail())?;
        let amount = amount.to_exact_ratio();
        let row = next.orders.get_mut(order).ok_or_else(fail)?;
        let units = if row.good == good {
            let total =
                amount / ExactRatio::from(1000_u64) + begun(&state.to_order, good, row.recipient)?;
            let (units, begun) = split_fraction(&total)?;
            row.made = row.made.checked_add(units).ok_or_else(fail)?;
            let parts = next.unfinished.entry(good).or_default();
            match begun {
                Some(begun) => parts.insert(row.recipient, begun),
                None => parts.remove(&row.recipient),
            };
            if parts.is_empty() {
                next.unfinished.remove(&good);
            }
            units
        } else {
            let held = whole_milli.remove(id).unwrap_or(0);
            let total =
                amount + ExactRatio::from(held) + fraction_value(fractions.remove(id).as_ref())?;
            let (milli, fraction) = split_fraction(&total)?;
            if milli % 1000 > 0 {
                whole_milli.insert(id.clone(), milli % 1000);
            }
            if let Some(fraction) = fraction {
                fractions.insert(id.clone(), fraction);
            }
            milli / 1000
        };
        if units > 0 {
            let finished = next.finished.entry(good).or_default();
            *finished = finished.checked_add(units).ok_or_else(fail)?;
        }
    }
    state.to_order = next;
    state.output_milli = whole_milli;
    state.output_fractions = fractions;
    Ok(())
}

/// Below sixty per cent a building's condition slows the work to order, while it takes its part of what other work has made. So all that is
/// ground comes out of the mill.
pub fn slow_by_condition(
    definition: &BuildingType,
    building: &BuildingState,
    level_work: &mut [Vec<(u32, Fraction)>],
) {
    if building.condition.value >= 60_000 {
        return;
    }
    let speed = Fraction::ratio(building.condition.value.into(), 60_000);
    for (method, levels) in definition.methods.iter().zip(level_work) {
        if method.made_to_order.is_some() {
            for (_, work) in levels {
                *work = work.mul(&speed);
            }
        }
    }
}

/// The methods of the building that work to order and have a level.
fn standing<'a>(
    definition: &'a BuildingType,
    building: &'a BuildingState,
) -> impl Iterator<Item = (usize, &'a Method)> {
    let methods = definition.methods.iter().enumerate();
    methods.filter(|(index, method)| {
        let mut levels = building.level_records.iter();
        method.made_to_order.is_some() && levels.any(|level| level.method as usize == *index)
    })
}

/// The main inputs of the work to order that the building has levels for, by good, with the thousandths of each that are paid for beyond
/// the work done, by this month's account of the `inputs`. Of these it is known whose grain lies open.
pub(crate) fn sources(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    inputs: &BTreeMap<u32, BTreeMap<u32, crate::daily_rounding::MonthlyRound>>,
) -> Option<BTreeMap<u32, Fraction>> {
    let mut sources = BTreeMap::new();
    for (index, method) in standing(definition, building) {
        let index = u32::try_from(index).ok()?;
        for recipe in &method.recipes {
            let RecipeInput::Good(id) = &recipe.input else {
                continue;
            };
            let good = u32::try_from(rules.good_index_by_id(id)?).ok()?;
            let paid = inputs.get(&index);
            let credit = match paid.and_then(|goods| goods.get(&good)) {
                Some(round) => round.prepaid()?,
                None => Fraction::integer(0),
            };
            sources.insert(good, credit);
        }
    }
    Some(sources)
}

/// The building type as [`judging`] has it, for whoever was given it beside the rules.
pub fn judging_type<'a>(rules: &'a Rules, definition: &'a BuildingType) -> &'a BuildingType {
    if definition.methods.iter().all(judged) {
        return definition;
    }
    let kind = judging(rules).building_def(&definition.id);
    kind.unwrap_or(definition)
}

/// A forecast that is handed the real work to order has missed [`judging`]. A debug build refuses a building type that has any of it.
/// The unit tests of this crate and of the planner may call the parts of a forecast with the rules they have, so there a level of it must
/// stand.
#[inline]
pub fn refuse_real(definition: &BuildingType, levels: &[LevelRecord]) {
    let real = |method: &Method| !judged(method) && method.apart.is_none();
    let standing = |method: usize| levels.iter().any(|level| level.method as usize == method);
    debug_assert!(
        !(definition.methods.iter().enumerate()).any(|(index, method)| real(method)
            && (!cfg!(any(test, feature = "lenient-forecasts")) || standing(index))),
        "a forecast got the real rules for the work to order of a {}",
        definition.id
    );
}

/// Whether this level is none that works to order ([`judged`]).
pub fn judges(definition: &BuildingType, record: &LevelRecord) -> bool {
    let method = definition.methods.get(record.method as usize);
    method.is_none_or(judged)
}

/// Payday ends the month's account of the inputs. Work to order keeps what it has paid for and not yet used, and nothing else. Once the
/// last level of such work is gone, what it had begun is lost, the sack that is not full among it.
///
/// # Errors
/// Returns an error for an unknown building or invalid saved fractions.
pub fn close_month(rules: &Rules, building: &mut BuildingState) -> Result<(), DataError> {
    let rows = std::mem::take(&mut building.recipe_state.monthly_inputs);
    let definition = rules.building_def(&building.kind).ok_or_else(fail)?;
    let mut methods = definition.methods.iter();
    if methods.all(|method| method.made_to_order.is_none()) {
        return Ok(());
    }
    let stands = |method: usize| {
        let mut levels = building.level_records.iter();
        levels.any(|level| level.method as usize == method)
    };
    let mut lost = Vec::new();
    let mut kept = BTreeMap::new();
    for (method, goods) in rows {
        let at = method as usize;
        let to_order =
            (definition.methods.get(at)).is_some_and(|item| item.made_to_order.is_some());
        if !to_order {
            continue;
        }
        let mut credits = BTreeMap::new();
        for (good, round) in goods {
            if !stands(at) {
                lost.push((good, round.prepaid().ok_or_else(fail)?.to_exact_ratio()));
            } else if let Some(credit) = round.only_prepaid() {
                credits.insert(good, credit);
            }
        }
        if !credits.is_empty() {
            kept.insert(method, credits);
        }
    }
    let makes = |good: u32| {
        definition.methods.iter().enumerate().any(|(at, method)| {
            let class = method.made_to_order.as_ref().filter(|_| stands(at));
            class.is_some_and(|class| {
                let mut recipes = method.recipes.iter();
                recipes.any(|recipe| made_for_orders(rules, class, recipe, good).is_some())
            })
        })
    };
    let mut unfinished = std::mem::take(&mut building.recipe_state.to_order.unfinished);
    let gone = unfinished.keys().copied().filter(|&good| !makes(good));
    for good in gone.collect::<Vec<_>>() {
        for part in unfinished.remove(&good).into_iter().flatten() {
            let units = fraction_value(Some(&part.1))?;
            lost.push((good, units * ExactRatio::from(1000_u64)));
        }
    }
    // What no level that still stands makes along with its work.
    let mut carried = std::collections::BTreeSet::new();
    for (at, method) in definition.methods.iter().enumerate() {
        let outputs = method
            .recipes
            .iter()
            .flat_map(|recipe| recipe.outputs_milli.keys());
        if method.made_to_order.is_some() && !stands(at) {
            carried.extend(outputs);
        }
    }
    for (at, method) in definition.methods.iter().enumerate() {
        if stands(at) {
            for id in method
                .recipes
                .iter()
                .flat_map(|recipe| recipe.outputs_milli.keys())
            {
                carried.remove(id);
            }
        }
    }
    let open = sources(rules, definition, building, &kept).ok_or_else(fail)?;
    let open: std::collections::BTreeSet<_> = open.into_keys().collect();
    let state = &mut building.recipe_state;
    for id in carried {
        let part = ExactRatio::from(state.output_milli.remove(id).unwrap_or(0))
            + fraction_value(state.output_fractions.remove(id).as_ref())?;
        if part > ExactRatio::ZERO {
            let good = rules.good_index_by_id(id).ok_or_else(fail)?;
            lost.push((u32::try_from(good).map_err(|_| fail())?, part));
        }
    }
    state.monthly_inputs = kept;
    state.to_order.unfinished = unfinished;
    state.to_order.theirs.retain(|good, _| open.contains(good));
    for (good, milli) in lost {
        let id = &rules.goods.get(good as usize).ok_or_else(fail)?.id;
        let total = milli + fraction_value(state.spoiled_fractions.remove(id).as_ref())?;
        let (whole, fraction) = split_fraction(&total)?;
        if let Some(fraction) = fraction {
            state.spoiled_fractions.insert(id.clone(), fraction);
        }
        if whole > 0 {
            let spoiled = state.spoiled_milli.entry(id.clone()).or_default();
            *spoiled = spoiled.checked_add(whole).ok_or_else(fail)?;
        }
    }
    Ok(())
}

/// Whether what the building has begun to order fits its rules.
pub(crate) fn valid(rules: &Rules, definition: &BuildingType, building: &BuildingState) -> bool {
    let state = &building.recipe_state.to_order;
    let used = |good: u32| {
        let id = rules.goods.get(good as usize).map(|item| &item.id);
        let methods = definition.methods.iter();
        let mut recipes = methods
            .filter(|method| method.made_to_order.is_some())
            .flat_map(|method| &method.recipes);
        recipes.any(|recipe| matches!(&recipe.input, RecipeInput::Good(input) if Some(input) == id))
    };
    let whole = Fraction::integer(1);
    let shared = state.theirs.iter().all(|(&good, share)| {
        let share = share.as_fraction();
        used(good) && share.is_some_and(|share| share.cmp(&whole) != std::cmp::Ordering::Greater)
    });
    shared
        && state.unfinished.iter().all(|(&good, parts)| {
            let made = definition.methods.iter().any(|method| {
                method.made_to_order.as_ref().is_some_and(|class| {
                    let mut recipes = method.recipes.iter();
                    recipes.any(|recipe| made_for_orders(rules, class, recipe, good).is_some())
                })
            });
            made && !parts.is_empty()
                && parts
                    .values()
                    .all(|part| fraction_value(Some(part)).is_ok())
        })
}
