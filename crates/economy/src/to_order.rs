//! Work done only for those who have asked for its goods (CK-877): the grinding of grain.
//!
//! A method that names a class in `made_to_order` does nothing by itself. Whoever plans the building's day sets the orders, each of them
//! whole units of one good of that class for one home or for sale, the first to be served first. Without orders the method takes no
//! inputs, wears nothing and makes nothing.
//!
//! The work divides its inputs as finely as it needs. A unit that is only partly made stays with whoever it is made for until it is
//! whole, past paydays and pauses. The other goods of the work, such as husks, lie together in the building until they make a unit.

use ck_sim::{Canonical, CanonicalError, Reader, exact_ratio::ExactRatio};

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, LevelRecord, Method, Recipe, RecipeFraction,
    RecipeInput, RecipeState, Rules,
    fractions::Fraction,
    missing_data,
    recipe::{fraction_value, split_fraction},
};

pub(crate) mod room;

#[cfg(test)]
pub(crate) use room::note_rooms;
pub(crate) use room::{
    Homes, Promised, fit_task, keep_what_fits, note_homes, promise, release, without,
};

#[cfg(test)]
#[path = "to_order_tests.rs"]
mod tests;

/// Whole units of one good that somebody wants made in a building.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    /// The good's index. It is of the class that the building's method makes to order.
    pub good: u32,
    /// The slot of the pop whose home it is for, or none when it is for sale.
    pub recipient: Option<u32>,
    /// The units wanted, the one that is already begun for this recipient included.
    pub wanted: u64,
    /// The units finished since the order was set.
    pub made: u64,
}

/// What a building works on to order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToOrder {
    /// What may be worked on, the first in the list first. The planner of the day sets it before the morning's inputs are reserved. It is not
    /// saved, so that it has to be set anew each day.
    pub orders: Vec<Order>,
    /// The part of a unit begun, by good and by whom it is for.
    pub(crate) unfinished: BTreeMap<u32, BTreeMap<Option<u32>, RecipeFraction>>,
    /// The workers' share of each main input that lies opened in the building: the share they had in the units it comes from.
    pub(crate) theirs: BTreeMap<u32, crate::daily_rounding::MonthlyRound>,
    /// The stores of the homes that have ordered something, with what is on its way to them ([`note_homes`]). It is not saved.
    pub(crate) homes: Homes,
    /// Whole units by good made in the pass that is being settled, until they are put in the store. It is not saved.
    pub(crate) finished: BTreeMap<u32, u64>,
}

impl ToOrder {
    /// The part of a unit of `good` begun for `recipient`.
    ///
    /// # Errors
    /// Returns an error for an invalid saved fraction.
    pub fn begun(&self, good: u32, recipient: Option<u32>) -> Result<ExactRatio, DataError> {
        let begun = self.unfinished.get(&good);
        fraction_value(begun.and_then(|parts| parts.get(&recipient)))
    }

    /// Takes and clears `finished` outputs for tests.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub(crate) fn test_take_finished(&mut self) -> BTreeMap<u32, u64> {
        std::mem::take(&mut self.finished)
    }
}

impl Canonical for ToOrder {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.unfinished.encode(out)?;
        self.theirs.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            unfinished: BTreeMap::decode(input)?,
            theirs: BTreeMap::decode(input)?,
            ..Self::default()
        })
    }
}

fn fail() -> DataError {
    missing_data(
        "production.to_order".into(),
        "invalid work to order or arithmetic",
    )
}

fn serves(rules: &Rules, good: u32, class: &str) -> bool {
    rules
        .goods
        .get(good as usize)
        .is_some_and(|good| good.category_supplied(class, 1) > 0)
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
            state.begun(order.good, order.recipient)?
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
                amount / ExactRatio::from(1000_u64) + state.to_order.begun(good, row.recipient)?;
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
pub(crate) fn slow_by_condition(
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

impl Rules {
    /// The rules for everything that forecasts or judges (CK-877). No forecast knows yet who will order what. So a method that works to
    /// order is an empty room there: it keeps its number, its id and its size, and nobody works in it, nothing goes in and nothing comes
    /// out. Whoever moves people, pays them, buys or works does it by the real rules, and so does a look that tries a move on a copy of
    /// the place.
    ///
    /// They are made once, and like the other derived tables they rest on rules that do not change any more.
    #[must_use]
    pub fn judging(&self) -> &Self {
        self.supply_rules_identity.judging(self)
    }
}

/// The rules with their work to order set apart, or none where they have no such work or have set it apart already.
pub(crate) fn for_judging(rules: &Rules) -> Option<Box<Rules>> {
    let open = |method: &Method| !judged(method) && method.apart.is_none();
    let mut kinds = rules.buildings.iter();
    if !kinds.any(|kind| kind.methods.iter().any(open)) {
        return None;
    }
    let mut rules = rules.clone();
    let methods = rules
        .buildings
        .iter_mut()
        .flat_map(|kind| &mut kind.methods);
    for method in methods.filter(|method| open(method)) {
        *method = set_apart(method);
    }
    Some(Box::new(rules))
}

/// All that a forecast finds of a method that works to order. Each field is named, so that a new one has to be thought of here.
fn set_apart(method: &Method) -> Method {
    Method {
        id: method.id.clone(),
        size_units: method.size_units,
        resource: method.resource.clone(),
        suitability: method.suitability.clone(),
        serves: method.serves.clone(),
        made_to_order: method.made_to_order.clone(),
        apart: Some(Box::new(method.clone())),
        grows: false,
        jobs: Vec::new(),
        made_by: BTreeMap::new(),
        producer: None,
        herding: None,
        herding_terrain: Vec::new(),
        herding_land_size: None,
        recipes: Vec::new(),
        input_quality_pm: BTreeMap::new(),
        gear_annual_milli: BTreeMap::new(),
        fuel_after_homes: false,
        worker_tools_milli: 0,
        containers_per_output: BTreeMap::new(),
        dug_by_the_day: None,
        cells_per_level: None,
        annual_output: BTreeMap::new(),
        score_share_pm: BTreeMap::new(),
        byproducts: BTreeMap::new(),
        weight_byproducts: Vec::new(),
    }
}

/// The building type as [`Rules::judging`] has it, for whoever was given it beside the rules.
pub fn judging_type<'a>(rules: &'a Rules, definition: &'a BuildingType) -> &'a BuildingType {
    if definition.methods.iter().all(judged) {
        return definition;
    }
    let kind = rules.judging().building_def(&definition.id);
    kind.unwrap_or(definition)
}

/// A forecast that is handed the real work to order has missed [`Rules::judging`]. A debug build refuses a building type that has any of it.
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

/// The places that the building's levels have for work to order, where the rules for forecasts set them apart. Its store was built for
/// them too.
pub(crate) fn places_apart(definition: &BuildingType, building: &BuildingState) -> u128 {
    let levels = definition.methods.iter().zip(&building.method_levels);
    let places = levels.flat_map(|(method, levels)| {
        let jobs = method.apart.iter().flat_map(|real| &real.jobs);
        jobs.map(|job| u128::from(job.places) * u128::from(*levels))
    });
    places.sum()
}

/// Whether a method is none that works to order. What does is never founded, given up, paused or ranked by a judgement (CK-877).
#[must_use]
pub fn judged(method: &Method) -> bool {
    method.made_to_order.is_none()
}

/// Whether this level is none that works to order ([`judged`]).
pub fn judges(definition: &BuildingType, record: &LevelRecord) -> bool {
    let method = definition.methods.get(record.method as usize);
    method.is_none_or(judged)
}

/// The numbers of the levels that work to order.
#[must_use]
pub fn levels(
    definition: &BuildingType,
    building: &BuildingState,
) -> std::collections::BTreeSet<u32> {
    let records = building.level_records.iter();
    records
        .filter(|record| {
            let method = definition.methods.get(record.method as usize);
            method.is_some_and(|method| method.made_to_order.is_some())
        })
        .map(|record| record.number)
        .collect()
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

/// Checks a method that is worked to order. Each recipe makes one good of the class, and no other recipe of the building makes it to order.
///
/// # Errors
/// Says what is wrong.
pub(crate) fn check_method(
    rules: &Rules,
    building: &BuildingType,
    method: &Method,
) -> Result<(), String> {
    let Some(class) = &method.made_to_order else {
        return Ok(());
    };
    if method.recipes.is_empty() || method.fuel_after_homes {
        return Err("work to order needs recipes that do not wait for the homes' fuel".into());
    }
    let mut others = building.methods.iter().filter(|other| {
        other.id != method.id && other.made_to_order.as_ref().is_some_and(|it| it == class)
    });
    if others.next().is_some() {
        return Err(format!("a second method makes {class} to order"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for recipe in &method.recipes {
        if !matches!(recipe.input, RecipeInput::Good(_)) {
            return Err("work to order needs a good as its main input".into());
        }
        // A quern wears away as it grinds. Without this a mill would work with no stone in it.
        let wears = recipe.extra_inputs.iter().any(|item| {
            item.input == RecipeInput::Class("stone".into()) && item.quantity.numerator > 0
        });
        if class == "flour" && !wears {
            return Err("grinding has to wear stone".into());
        }
        if recipe.season.is_some() || !recipe.physical_byproducts.is_empty() {
            return Err("work to order has no season and no by-products by weight".into());
        }
        let mut ordered = 0;
        for id in recipe.outputs_milli.keys() {
            if good_of(rules, id)?.category_supplied(class, 1) > 0 {
                ordered += 1;
                if !seen.insert(id) {
                    return Err(format!("two recipes make {id} to order"));
                }
            }
        }
        if ordered != 1 {
            return Err(format!(
                "each recipe must make one good of the class {class}"
            ));
        }
    }
    Ok(())
}

/// Checks that the goods of each recipe of a method worked to order have together the weight and the food of its main input, so that nothing
/// is lost and nothing comes of nothing, and that each of them takes room in a store. This is a matter of the data, looked at once as they are
/// loaded.
///
/// # Errors
/// Says what does not add up.
pub(crate) fn check_amounts(rules: &Rules, method: &Method) -> Result<(), String> {
    for recipe in method
        .recipes
        .iter()
        .filter(|_| method.made_to_order.is_some())
    {
        let RecipeInput::Good(input) = &recipe.input else {
            return Err("work to order needs a good as its main input".into());
        };
        let input = good_of(rules, input)?;
        let mut weight = 0_u128;
        let mut food = [0_u128; 8];
        for (id, &milli) in &recipe.outputs_milli {
            let good = good_of(rules, id)?;
            if good.weight_g == 0 || good.volume_ml == 0 {
                return Err(format!(
                    "{id} is made to order and needs a weight and a volume"
                ));
            }
            weight += u128::from(milli) * u128::from(good.weight_g);
            for (sum, amount) in food.iter_mut().zip(nutrients(good)) {
                *sum += u128::from(milli) * amount;
            }
        }
        let units = u128::from(recipe.input_units) * 1000;
        let per = u128::from(recipe.input_denominator);
        if weight * per != units * u128::from(input.weight_g) {
            return Err("the goods made to order must weigh what their main input weighs".into());
        }
        let mut food = food.iter().zip(nutrients(input));
        if food.any(|(made, held)| made * per != units * held) {
            return Err("the goods made to order must hold the food of their main input".into());
        }
    }
    Ok(())
}

/// A good of the rules that are being checked. They have no index yet, because a reader may still change them.
fn good_of<'a>(rules: &'a Rules, id: &str) -> Result<&'a super::Good, String> {
    let good = rules.goods.iter().find(|good| good.id == id);
    good.ok_or_else(|| format!("unknown good {id}"))
}

fn nutrients(good: &super::Good) -> [u128; 8] {
    [
        good.kcal.into(),
        good.protein_g.into(),
        good.vitamin_a_ug.into(),
        good.vitamin_c_mg.into(),
        good.vitamin_d_ug.into(),
        good.iron_mg.into(),
        good.iodine_ug.into(),
        good.calcium_mg.into(),
    ]
}
