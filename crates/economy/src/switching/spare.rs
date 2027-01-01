//! What the work of the building that is judged may count on from outside: what the other buildings of its place have to spare
//! (CK-776 slice 3), or what the day's market had left for sale (CK-790).

use super::monthly_forecasts::receive_forecast;
use super::{
    BuildingState, BuildingType, DataError, Fraction, Method, Rules, SignedFraction, WantedBase,
    missing_data, wants_of_others,
};
use crate::start_formulas::KEEPS_DAYS;
use crate::supply::Input;

/// The yearly output of the other buildings that neither the households nor those buildings' own work want, by good. Fresh food
/// is nobody's to spare: it does not keep until the work wants it.
///
/// It rests on the other buildings' forecasts as they stand, which themselves receive nothing to spare.
pub(super) fn to_spare(
    rules: &Rules,
    base: &WantedBase,
    building_index: usize,
) -> Result<Vec<Fraction>, DataError> {
    let mut made = vec![Fraction::default(); rules.goods.len()];
    let others = base
        .levels_by_building
        .iter()
        .zip(&base.joint_by_building)
        .enumerate()
        .filter(|(index, _)| *index != building_index);
    for (_, (by_levels, standing)) in others {
        super::add_quantities(&mut made, by_levels);
        if let Some(standing) = standing {
            super::add_quantities(&mut made, &standing.output);
        }
    }
    let mut spare = wants_of_others(rules, base, building_index).unwanted(rules, &made);
    for (good, spare) in rules.goods.iter().zip(&mut spare) {
        let keeps = crate::spoilage::keep_days(good.spoil_ppm)
            .ok_or_else(|| missing_data(format!("goods.{}.spoil_ppm", good.id), "invalid rate"))?;
        let fresh = good.kcal > 0 && keeps.is_some_and(|days| days < KEEPS_DAYS);
        if fresh && good.category_supplied("fuel", 1) == 0 {
            *spare = Fraction::default();
        }
    }
    Ok(spare)
}

/// Of each good the larger of what is to `spare` and what the building's owners could have bought at that day's noon.
pub(super) fn with_lots(mut spare: Vec<Fraction>, building: &BuildingState) -> Vec<Fraction> {
    for (&good, &units) in &building.recipe_state.look_lots {
        let lot = Fraction::integer(u128::from(units));
        if lot.cmp(&spare[good]).is_gt() {
            spare[good] = lot;
        }
    }
    spare
}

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
pub(super) struct Allocations(Vec<Allocation>);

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
    pub(super) fn new(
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
                    if crate::fuel::is_zero_procurement_input(rules, method, &item.input) {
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
                let supply = super::supplied(rules, method, &input, good);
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
    pub(super) fn offer(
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
