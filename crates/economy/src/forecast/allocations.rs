//! What a building's forecast year receives from outside for its work, month by month (CK-776 slice 3).

use crate::supply::Input;
use crate::{
    BuildingState, BuildingType, DataError, Method, Rules,
    forecast::monthly_forecasts::receive_forecast,
    fractions::{Fraction, SignedFraction},
    missing_data,
};

/// What a forecast year may receive for one input of its recipes.
struct Allocation {
    /// The goods it comes as, the cheapest first: the units left of each and what a unit gives of the input.
    goods: Vec<(usize, Fraction, Fraction)>,
    /// What the levels use of the input in each month at full staffing.
    by_month: [Fraction; 12],
    /// What the months so far were offered and had no room for.
    waiting: Fraction,
}

/// The year's allocations of a building's forecast, offered month by month.
pub struct Allocations(Vec<Allocation>);

/// An input, the first of the methods that take it, and what the levels use of it in each month at full staffing.
type Use<'a> = (&'a Method, Input, [Fraction; 12]);

/// Add the use of an input by the levels of `method`.
fn add_use<'a>(
    uses: &mut Vec<Use<'a>>,
    method: &'a Method,
    input: &Input,
    by_month: impl Iterator<Item = Fraction>,
) {
    let same = |held: &Input| match (held, input) {
        (Input::Good(held), Input::Good(good)) => held == good,
        (Input::Class { id: held, .. }, Input::Class { id, .. }) => held == id,
        _ => false,
    };
    let at = uses.iter().position(|(_, held, _)| same(held));
    let at = at.unwrap_or_else(|| {
        uses.push((method, input.clone(), Default::default()));
        uses.len() - 1
    });
    for (total, amount) in uses[at].2.iter_mut().zip(by_month) {
        *total = total.add(&amount);
    }
}

impl Allocations {
    /// For each input of the standing levels' recipes the smaller of what is to spare and the levels' yearly use. Two inputs that
    /// the same good fills share it, the earlier first. Work that burns only what the homes can spare receives no fuel (CK-809), and soap no tallow (CK-820).
    ///
    /// # Errors
    /// Returns an error if the building or its method does not fit the rules, or a total overflows.
    pub fn new(
        rules: &Rules,
        def: &BuildingType,
        building: &BuildingState,
        spare: &[Fraction],
        year: u16,
        prices: &[u64],
    ) -> Result<Self, DataError> {
        if spare.iter().all(|units| !units.positive()) {
            return Ok(Self(Vec::new()));
        }
        let mut uses = Vec::new();
        for (index, method) in def.methods.iter().enumerate() {
            let levels = building
                .level_records
                .iter()
                .filter(|record| record.method as usize == index && !record.paused)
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
                let batches = crate::supply::monthly_batches(rules, method, recipe, levels, year)?;
                for item in crate::recipe_batch::requirements(rules, method, recipe)? {
                    if crate::rules_data::is_zero_procurement_input(rules, method, &item.input) {
                        continue;
                    }
                    add_use(
                        &mut uses,
                        method,
                        &item.input,
                        batches.iter().map(|batches| {
                            SignedFraction::from_rational(&(&item.per_batch * batches)).magnitude
                        }),
                    );
                }
            }
        }
        let mut pool = spare.to_vec();
        let mut allocations = Vec::new();
        for (method, input, by_month) in uses {
            let mut lack = by_month
                .iter()
                .fold(Fraction::default(), |sum, month| sum.add(month));
            let mut members = Vec::new();
            for (good, left) in pool.iter().enumerate() {
                let supply = supplied(rules, method, &input, good);
                if left.positive() && supply.positive() {
                    let price = Fraction::integer(u128::from(prices[good])).div(&supply);
                    members.push((price, good, supply));
                }
            }
            members.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            let mut goods = Vec::new();
            for (_, good, supply) in members {
                let units = pool[good].min(&lack.div(&supply));
                if units.positive() {
                    pool[good] = pool[good].saturating_sub(&units);
                    lack = lack.saturating_sub(&units.mul(&supply));
                    goods.push((good, units, supply));
                }
            }
            if !goods.is_empty() {
                allocations.push(Allocation {
                    goods,
                    by_month,
                    waiting: Fraction::default(),
                });
            }
        }
        Ok(Self(allocations))
    }

    /// Offer the building what its levels use in `month` and what earlier months had no room for, in whole units.
    ///
    /// # Errors
    /// Returns an error if the building or its method does not fit the rules, or a total overflows.
    pub fn offer(
        &mut self,
        rules: &Rules,
        building: &mut BuildingState,
        month: u8,
    ) -> Result<(), DataError> {
        for allocation in &mut self.0 {
            let mut offered = allocation
                .waiting
                .add(&allocation.by_month[usize::from(month - 1)]);
            for (good, left, supply) in &mut allocation.goods {
                let exact = left.min(&offered.div(supply));
                let units = exact
                    .whole()
                    .and_then(|units| u64::try_from(units).ok())
                    .ok_or_else(|| missing_data("look.spare".into(), "offer overflow"))?;
                if units == 0 {
                    continue;
                }
                let refused = receive_forecast(rules, building, *good, units)?;
                let taken = Fraction::integer(u128::from(units - refused));
                *left = left.saturating_sub(&taken);
                offered = offered.saturating_sub(&taken.mul(supply));
                if refused > 0 {
                    break;
                }
            }
            allocation.waiting = offered;
        }
        Ok(())
    }
}

/// How much a unit of `good` gives of an input of `method`, in the input's own units.
#[must_use]
pub fn supplied(rules: &Rules, method: &Method, input: &Input, good: usize) -> Fraction {
    if !takes(rules, method, input, good) {
        return Fraction::default();
    }
    match input {
        Input::Good(_) => Fraction::integer(1),
        Input::Class { id, .. } | Input::BuildingClass(id) => {
            Fraction::ratio(rules.goods[good].category_supplied(id, 1), 1000)
        }
    }
}

/// Whether `good` can go into an input of `method`. A fire that burns only what the homes can spare burns what homes burn, so
/// tallow is nothing to it (CK-809). Soap takes tallow by its name.
#[must_use]
pub fn takes(rules: &Rules, method: &Method, input: &Input, good: usize) -> bool {
    match input {
        Input::Good(wanted) => *wanted == good,
        Input::Class { id, .. } | Input::BuildingClass(id) => {
            rules.goods[good].category_supplied(id, 1) > 0
                && (crate::rules_data::is_home_fuel(&rules.goods[good])
                    || !crate::rules_data::is_zero_procurement_input(rules, method, input))
        }
    }
}
