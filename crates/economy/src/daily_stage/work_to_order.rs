//! The work to order of a place, a step of its own between the noon market and all other work of the afternoon (CK-877).
//!
//! The room for the goods is looked at and the grain and the stone are used in one go, mill by mill. So no receipt of other work can take the
//! room between the look and the use.

use super::{BTreeMap, BuildingMorning, DataError, Rules, daily_production, recipe_output};
use crate::{
    BuildingState, BuildingType, PlaceProductionLedger, PlaceState,
    daily_recipe::MorningPlan,
    fractions::Fraction,
    to_order::{Promised, keep_what_fits, note_homes, release},
};

fn fail() -> DataError {
    crate::missing_data("production.to_order".into(), "invalid work to order")
}

/// Works what the morning has planned to order, in the order of the place's buildings.
///
/// The noon market may have filled the homes and the stores that the morning counted on. So each building first looks at the homes as they are
/// now, with what the buildings before it have promised them and not yet brought there, and drops the work whose goods find no room. Nothing is
/// planned in its place: the time for it is lost, and the order comes again tomorrow. Then it uses its grain and stone and puts its goods away,
/// and only after that the next building looks.
///
/// # Errors
/// Returns an error for plans, factors or tools that do not fit the place.
pub(crate) fn work_orders(
    rules: &Rules,
    place: &mut PlaceState,
    plans: &mut [BuildingMorning],
    prices: &[u64],
    factors_pm: &[Vec<u16>],
    tools: &[Vec<Fraction>],
) -> Result<Vec<PlaceProductionLedger>, DataError> {
    let mut promised = Promised::new();
    let mut ledgers = Vec::new();
    for (index, plan) in plans.iter_mut().enumerate() {
        if (plan.recipes.recipes.iter()).all(|item| item.order.is_none()) {
            continue;
        }
        let building = place.buildings.get_mut(index).ok_or_else(fail)?;
        let definition = rules.building_def(&building.kind).ok_or_else(fail)?;
        note_homes(&place.pops, &promised, &mut building.recipe_state.to_order)?;
        let Some(ready) = take_orders(
            rules,
            definition,
            building,
            &mut plan.recipes,
            &mut plan.stock_nominal,
            &mut plan.reservation_splits,
        )?
        else {
            continue;
        };
        let Ready {
            orders,
            mut brings,
            nominal,
            splits,
        } = ready;
        let factors = factors_pm.get(index).ok_or_else(fail)?;
        let tools = tools.get(index).ok_or_else(fail)?;
        let mut ledger =
            PlaceProductionLedger::new(&place.id, rules.goods.len(), rules.herd_species.len());
        ledger.stock_before = crate::total_stored_goods(rules, place)?;
        ledger.herds_before = crate::total_herds(place, rules.herd_species.len())?;
        let building = &mut place.buildings[index];
        let (opened, theirs) =
            orders.consume_shared(rules, definition, building, &splits, &plan.estate)?;
        let held = |pops: &[crate::PopState], slot: u32, good: u32| {
            let stock = &pops.get(slot as usize)?.stock;
            stock.get(good as usize).copied()
        };
        let before: Option<Vec<_>> = (brings.keys())
            .map(|&(slot, good)| held(&place.pops, slot, good))
            .collect();
        let rates = crate::daily_recipe::recipe_credit_rates(rules, definition)?;
        ledgers.push(recipe_output::finish_recipe_output(
            rules,
            place,
            index,
            prices,
            factors,
            Some(tools),
            &rates,
            &plan.estate,
            &plan.recipes.reservation.stock,
            &plan.recipes.reservation.pantry_milli,
            &nominal,
            &BTreeMap::new(),
            &[],
            &opened,
            &theirs,
            plan.date,
            ledger,
        )?);
        // What has come to a home lies there now. The rest is still promised.
        for ((&(slot, good), units), before) in brings.iter_mut().zip(before.ok_or_else(fail)?) {
            let now = held(&place.pops, slot, good).ok_or_else(fail)?;
            let rest = units.saturating_sub(now.saturating_sub(before));
            let sum = promised.entry((slot, good)).or_default();
            *sum = sum.checked_add(rest).ok_or_else(fail)?;
        }
    }
    Ok(ledgers)
}

/// The work to order of one building, ready to use its inputs.
pub(crate) struct Ready {
    pub(crate) orders: MorningPlan,
    /// What it will bring to the homes that have room.
    brings: Promised,
    /// What each level makes of it, in thousandths by good.
    pub(crate) nominal: BTreeMap<u32, BTreeMap<String, Fraction>>,
    /// The old and made parts of the units that it opens.
    pub(crate) splits: Vec<daily_production::HoldSplit>,
}

/// Takes the work to order out of a building's plan `recipes`, out of what the levels make by it and out of the parts of the units that it
/// holds. What finds no room in the homes, as the building knows them, and in the store is dropped. None if nothing is left.
pub(crate) fn take_orders(
    rules: &Rules,
    definition: &BuildingType,
    building: &mut BuildingState,
    recipes: &mut MorningPlan,
    made: &mut BTreeMap<u32, BTreeMap<String, Fraction>>,
    splits: &mut [daily_production::HoldSplit],
) -> Result<Option<Ready>, DataError> {
    release(rules, definition, building);
    let morning = recipes.orders(rules, building)?;
    let mut orders = morning.clone();
    let brings = keep_what_fits(rules, definition, building, &mut orders)?;
    let nominal = take_nominal(rules, definition, building, made, [&morning, &orders]);
    recipes.without_orders(rules, building, &orders)?;
    let splits = split_off(
        splits,
        &recipes.reservation.stock,
        &orders.reservation.stock,
    )?;
    Ok((!orders.recipes.is_empty()).then_some(Ready {
        orders,
        brings,
        nominal,
        splits,
    }))
}

/// Takes what the levels make to order out of what a plan `made`. Each does the same part of its `morning`'s work on a good as the building does `now`.
fn take_nominal(
    rules: &Rules,
    definition: &BuildingType,
    building: &BuildingState,
    made: &mut BTreeMap<u32, BTreeMap<String, Fraction>>,
    [morning, now]: [&MorningPlan; 2],
) -> BTreeMap<u32, BTreeMap<String, Fraction>> {
    let (morning, now) = (batches(morning), batches(now));
    let mut nominal = BTreeMap::new();
    for level in crate::to_order::levels(definition, building) {
        let Some(was) = made.remove(&level) else {
            continue;
        };
        let mut goods = BTreeMap::<String, Fraction>::new();
        for (at, before) in &morning {
            let recipe = &definition.methods[at.0].recipes[at.1];
            let Some(now) = now.get(at) else { continue };
            // Each recipe to order has a good that no other makes.
            let own = was.iter().find_map(|(id, amount)| {
                let good = rules.goods.iter().find(|good| &good.id == id)?;
                let class = definition.methods[at.0].made_to_order.as_ref()?;
                let made = recipe.outputs_milli.get(id)?;
                (good.category_supplied(class, 1) > 0)
                    .then(|| amount.div(&Fraction::integer(u128::from(*made))))
            });
            let Some(batches) = own else { continue };
            let batches = batches.mul(&now.div(before));
            for (id, made) in &recipe.outputs_milli {
                let sum = goods.entry(id.clone()).or_default();
                *sum = sum.add(&batches.mul(&Fraction::integer(u128::from(*made))));
            }
        }
        if !goods.is_empty() {
            nominal.insert(level, goods);
        }
    }
    nominal
}

/// The batches of each recipe in a plan, by method and recipe.
fn batches(plan: &MorningPlan) -> BTreeMap<(usize, usize), Fraction> {
    let mut batches = BTreeMap::<_, Fraction>::new();
    for item in &plan.recipes {
        let sum = batches.entry((item.method, item.recipe)).or_default();
        *sum = sum.add(&item.plan.batches);
    }
    batches
}

/// Takes the old and made parts of the units `opened` for orders from the `splits` of the morning, and leaves no more than the `rest` of the plan
/// holds.
fn split_off(
    splits: &mut [daily_production::HoldSplit],
    rest: &[u64],
    opened: &[u64],
) -> Result<Vec<daily_production::HoldSplit>, DataError> {
    let mut taken = Vec::with_capacity(opened.len());
    for ((split, &units), &rest) in splits.iter_mut().zip(opened).zip(rest) {
        let old = split.old.min(units);
        let made = units - old;
        split.old = (split.old - old).min(rest);
        let left = split.made.checked_sub(made).ok_or_else(fail)?;
        split.made = rest - split.old;
        if split.made > left {
            return Err(fail());
        }
        taken.push(daily_production::HoldSplit { old, made });
    }
    Ok(taken)
}
