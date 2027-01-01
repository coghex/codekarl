//! What the work of a place's buildings would use in a year (CK-776 slice 1).

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, Fraction, JointProjection, Method, Rules,
    SignedFraction,
};
use crate::supply::Input;

/// The yearly recipe inputs of one building's standing levels at full staffing, each recipe's only where the building has
/// something of the recipe's other inputs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct WorkWants {
    /// Inputs that name a good.
    pub(super) goods: BTreeMap<usize, Fraction>,
    /// The fuel class, in the units of the homes' heat.
    pub(super) heat: Fraction,
    /// The other classes, in class units.
    pub(super) classes: BTreeMap<String, Fraction>,
}

impl WorkWants {
    fn add(&mut self, input: Input, amount: &Fraction) {
        let into = match input {
            Input::Good(good) => self.goods.entry(good).or_default(),
            Input::Class { id, .. } if id == "fuel" => &mut self.heat,
            Input::Class { id, .. } | Input::BuildingClass(id) => {
                self.classes.entry(id).or_default()
            }
        };
        *into = into.add(amount);
    }
}

/// What a building holds of each good free of its reserves, in thousandths and with what lies open for its recipes: all that a
/// forecast year begins with.
pub(super) fn held_free(
    rules: &Rules,
    building: &BuildingState,
    reserved: &[u64],
) -> Result<Vec<u128>, DataError> {
    let mut held = building.clone();
    crate::upkeep::protect_forecast_reserves(rules, &mut held, reserved)?;
    let opened = &held.recipe_state.pantry_milli;
    Ok(rules
        .goods
        .iter()
        .zip(&held.stock)
        .map(|(good, units)| {
            u128::from(*units) * 1000 + u128::from(opened.get(&good.id).copied().unwrap_or(0))
        })
        .collect())
}

/// The goods of which a building holds some free of its reserves, or makes some: by its levels' yearly output or in its
/// standing forecast, those included that its own recipes use up.
pub(super) fn goods_at_hand(
    rules: &Rules,
    building: &BuildingState,
    reserved: &[u64],
    made_by_levels: &[Fraction],
    standing: Option<&JointProjection>,
) -> Result<Vec<bool>, DataError> {
    let held = held_free(rules, building, reserved)?;
    Ok((0..rules.goods.len())
        .map(|good| {
            held[good] > 0
                || made_by_levels[good].positive()
                || standing.is_some_and(|forecast| {
                    forecast.output[good].positive() || forecast.used_as_made[good]
                })
        })
        .collect())
}

/// Whether `good` can go into an input of `method`. A fire that burns only what the homes can spare burns what homes burn, so
/// tallow is nothing to it (CK-809). Soap takes tallow by its name.
pub(super) fn takes(rules: &Rules, method: &Method, input: &Input, good: usize) -> bool {
    match input {
        Input::Good(wanted) => *wanted == good,
        Input::Class { id, .. } | Input::BuildingClass(id) => {
            rules.goods[good].category_supplied(id, 1) > 0
                && (crate::fuel::is_home_fuel(&rules.goods[good])
                    || !crate::fuel::is_zero_procurement_input(rules, method, input))
        }
    }
}

/// Whether something of an input of `method` is among the goods marked in `at_hand`.
pub(super) fn has_some(rules: &Rules, method: &Method, input: &Input, at_hand: &[bool]) -> bool {
    if let Input::Good(good) = input {
        return at_hand[*good];
    }
    let mut goods = at_hand.iter().enumerate();
    goods.any(|(good, held)| *held && takes(rules, method, input, good))
}

/// What limits the salting that a building wants goods for (CK-835).
pub(super) struct SaltingWants<'a> {
    /// The pounds of salted meat that it may make.
    pub(super) room: Option<&'a ck_sim::exact_ratio::ExactRatio>,
    /// The forecast of its year, which knows its hands and tools. `None` if all its levels are paused.
    pub(super) year: Option<&'a crate::salting::Forecast>,
}

/// What the building's work would use in the year, at full staffing but for its salting.
pub(super) fn work_wants(
    rules: &Rules,
    building: &BuildingState,
    def: &BuildingType,
    year: u16,
    at_hand: &[bool],
    salting: &SaltingWants<'_>,
) -> Result<WorkWants, DataError> {
    crate::to_order::refuse_real(def, &building.level_records);
    let mut wants = WorkWants::default();
    for (index, method) in def.methods.iter().enumerate() {
        let levels = building
            .level_records
            .iter()
            .filter(|record| record.method as usize == index)
            .count() as u64;
        if levels == 0 {
            continue;
        }
        for recipe in &method.recipes {
            if !matches!(
                recipe.input,
                crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_)
            ) {
                continue;
            }
            let inputs = crate::recipe_batch::requirements(rules, method, recipe)?;
            let held = inputs
                .iter()
                .map(|item| has_some(rules, method, &item.input, at_hand))
                .collect::<Vec<_>>();
            let salts = crate::salting::salts(method);
            let mut batches = match salting.year.filter(|_| salts) {
                Some(forecast) => forecast.able_batches(recipe),
                None => crate::supply::yearly_batches(rules, method, recipe, levels, year)?,
            };
            if let Some(room) = salting.room.filter(|_| salts)
                && let Some(most) = crate::salting::batches_for(recipe, room)
            {
                batches = batches.min(most);
            }
            for (at, item) in inputs.into_iter().enumerate() {
                let others = held
                    .iter()
                    .enumerate()
                    .all(|(other, held)| other == at || *held);
                // What only burns the homes' spare fuel wants none of it, its forecast says what it burns (CK-809). Soap wants no tallow (CK-820).
                if others && !crate::fuel::is_zero_procurement_input(rules, method, &item.input) {
                    let amount = SignedFraction::from_rational(&(item.per_batch * &batches));
                    wants.add(item.input, &amount.magnitude);
                }
            }
        }
    }
    Ok(wants)
}
