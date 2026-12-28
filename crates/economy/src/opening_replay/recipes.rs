//! Daily goods/class recipe production (design §4.2, step 4).

use super::{
    DataError, Date, Household, Households, PlaceLedger, PlaceState, Protection, Receipts, Rules,
    add,
    allocation::{Assignment, Inputs, Problem},
    compute_protection, error,
    pantry::{Pantries, Withdrawal},
    production::Production,
    stock_rows,
};
use crate::{
    Method, Recipe, RecipeInput,
    daily_recipe::{
        self,
        keeping::{Hour, has_keeping},
    },
    fuel::Origin,
    switching::Fraction,
};
use ck_sim::exact_ratio::ExactRatio as Q;

pub(super) fn protection(
    rules: &Rules,
    place: &PlaceState,
    day: Date,
    degree_hours: u64,
    history: &Households,
) -> Result<Protection, DataError> {
    let household = household_need(rules, place, degree_hours, |index| {
        (history.pops[index].hearth, history.pops[index].clothing)
    })?;
    compute_protection(
        rules,
        place,
        &stock_rows(place)?,
        day.year,
        Some(&household),
    )
}

pub(super) fn household_need(
    rules: &Rules,
    place: &PlaceState,
    degree_hours: u64,
    offsets: impl Fn(usize) -> (u128, u128),
) -> Result<Household, DataError> {
    let mut household = Household::default();
    for (index, pop) in place.pops.iter().enumerate() {
        let kcal = u128::from(super::consumption::daily_kcal(rules, place, index)?);
        let heat = crate::fuel::fuel_daily_need_at(rules, pop, degree_hours)?;
        let wear = u128::from(
            crate::clothing::daily_need(&pop.cells)
                .ok_or_else(|| error("invalid historical clothing need"))?,
        );
        let (hearth, clothing) = offsets(index);
        let overflow = || error("historical household need overflow");
        household.daily_kcal = household
            .daily_kcal
            .checked_add(kcal)
            .ok_or_else(overflow)?;
        household.daily_heat_milli = household
            .daily_heat_milli
            .checked_add(heat)
            .ok_or_else(overflow)?;
        household.hearth_milli = household
            .hearth_milli
            .checked_add(hearth)
            .ok_or_else(overflow)?;
        household.clothing_tenths = household
            .clothing_tenths
            .checked_add(clothing)
            .ok_or_else(overflow)?;
        household.daily_wear_tenths = household
            .daily_wear_tenths
            .checked_add(wear)
            .ok_or_else(overflow)?;
    }
    Ok(household)
}

/// Whether a building of the place has work left today for a keeping recipe.
pub(super) fn evening_due(
    rules: &Rules,
    place: &PlaceState,
    production: &Production,
) -> Result<bool, DataError> {
    for (building, work) in place.buildings.iter().zip(&production.work) {
        if building.abandoned || work.iter().all(Q::is_zero) {
            continue;
        }
        let definition = rules
            .buildings
            .iter()
            .find(|definition| definition.id == building.kind)
            .ok_or_else(|| error("unknown recipe building"))?;
        let mut methods = definition.methods.iter().zip(work);
        if methods.any(|(method, work)| !work.is_zero() && has_keeping(rules, method)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// All recipes share the day's receipt buffers and reservation ledger.
pub(super) struct RecipeDay<'a> {
    pub(super) rules: &'a Rules,
    pub(super) production: &'a mut Production,
    pub(super) pantries: &'a mut Pantries,
    pub(super) receipts: &'a mut Receipts,
    pub(super) withdrawal: Withdrawal<'a>,
}

impl RecipeDay<'_> {
    /// Work the recipes of `hour` in every building.
    pub(super) fn run(&mut self, day: Date, hour: Hour) -> Result<(), DataError> {
        let rules = self.rules;
        let prices = rules
            .goods
            .iter()
            .map(|good| good.base_price)
            .collect::<Vec<_>>();
        for b in 0..self.withdrawal.place.buildings.len() {
            let building = &self.withdrawal.place.buildings[b];
            if building.abandoned {
                continue;
            }
            let def = rules
                .buildings
                .iter()
                .find(|def| def.id == building.kind)
                .ok_or_else(|| error("unknown recipe building"))?;
            for (mi, method) in def.methods.iter().enumerate() {
                if self.production.work[b][mi].is_zero() || method.recipes.is_empty() {
                    continue;
                }
                for index in daily_recipe::recipe_order(self.rules, &prices, method)? {
                    let recipe = &method.recipes[index];
                    if !matches!(recipe.input, RecipeInput::Good(_) | RecipeInput::Class(_))
                        || !hour.works(rules, recipe)
                    {
                        continue;
                    }
                    if let Some(season) = &recipe.season {
                        let share = self
                            .rules
                            .seasons
                            .get(season)
                            .and_then(|months| months.get(usize::from(day.month - 1)))
                            .ok_or_else(|| error("unknown historical recipe season"))?;
                        if *share == 0 {
                            continue;
                        }
                    }
                    if self.production.work[b][mi].is_zero() {
                        break;
                    }
                    self.execute(b, mi, method, recipe)?;
                }
            }
        }
        Ok(())
    }

    /// The complete T1/T2/T3 transaction at the work- and stock-limited batch count.
    pub(super) fn execute(
        &mut self,
        b: usize,
        mi: usize,
        method: &Method,
        recipe: &Recipe,
    ) -> Result<Assignment, DataError> {
        if recipe.work_milli == 0 {
            return Err(error("zero historical recipe work"));
        }
        let inputs = Inputs::new(self.rules, method, recipe)?;
        let kind = &self.withdrawal.place.buildings[b].kind;
        let pan = !self.withdrawal.protection.floors.is_empty()
            && super::pans::is_pan(self.rules, kind, method)?;
        self.withdrawal.protection.for_pan = pan.then(|| {
            super::pans::open_to_pan(
                self.rules,
                self.withdrawal.place,
                self.withdrawal.protection,
            )
        });
        let (mut free, mut reserved) = self.pantries.availability(
            self.withdrawal.place,
            self.withdrawal.protection,
            b,
            mi,
            self.rules.goods.len(),
        );
        if pan {
            super::pans::only_home_fuels(self.rules, &mut free);
            super::pans::only_home_fuels(self.rules, &mut reserved);
        }
        let work_per_batch = Q::from_unsigned(recipe.work_milli.into(), 1000);
        let mut batches = &self.production.work[b][mi] / &work_per_batch;
        // A workshop stops when its own store is full of its main good, as it does in the game (CK-657), and the workshops beside it
        // have their month of it (CK-681).
        let main = crate::is_craft_workshop(&self.withdrawal.place.buildings[b].kind)
            .then(|| crate::workshop_store::main_good(self.rules, recipe))
            .flatten();
        if let Some((good, milli)) = main {
            let room = self
                .receipts
                .source_room(self.rules, self.withdrawal.place, b, good)?;
            let per_batch = Q::from_unsigned(milli.into(), 1000);
            let mut left = Q::from(room) - &self.production.carry[b][mi][good];
            if &batches * &per_batch > left {
                for (_, room) in
                    self.receipts
                        .month_rooms(self.rules, self.withdrawal.place, b, good)?
                {
                    left += Q::from(room);
                }
            }
            batches = batches.min(left.max(Q::ZERO) / per_batch);
        }
        let Some(problem) = Problem::new(self.rules, &inputs, &free, &reserved)? else {
            return Ok(Assignment::zero(
                self.rules.goods.len(),
                inputs.requirements.len(),
            ));
        };
        let assignment = problem.at(&batches)?;
        if assignment.batches.is_zero() {
            return Ok(assignment);
        }
        self.withdrawal
            .commit(self.pantries, b, mi, &inputs, &assignment)?;
        let output = outputs(self.rules, recipe, &inputs, &assignment)?;
        // The main good goes in first, so no other output takes the room that its batches were counted for.
        let mut made = output
            .into_iter()
            .enumerate()
            .filter(|(_, q)| !q.is_zero())
            .collect::<Vec<_>>();
        made.sort_by_key(|(g, _)| main.is_none_or(|(good, _)| good != *g));
        for (g, accrued) in made {
            let ledger = &mut *self.withdrawal.ledger;
            let units = accrue_output(&mut self.production.carry[b][mi][g], ledger, g, accrued)?;
            if units > 0 {
                let place = &*self.withdrawal.place;
                let dropped = if main.is_some_and(|(good, _)| good == g) {
                    self.receipts
                        .route_main_good(self.rules, place, b, g, units)?
                } else {
                    self.receipts
                        .route_output(self.rules, place, b, Origin::Recipe, (g, units))?
                };
                add(&mut ledger.overflow_loss[g], dropped)?;
            }
        }
        self.production.work[b][mi] -= &assignment.batches * work_per_batch;
        Ok(assignment)
    }
}

/// Emit a whole amount from the shared historical carry and count it once.
fn accrue_output(
    carry: &mut Q,
    ledger: &mut PlaceLedger,
    good: usize,
    accrued: Q,
) -> Result<u64, DataError> {
    *carry += accrued;
    let units = u64::try_from(carry.floor().to_integer())
        .map_err(|_| error("historical recipe output exceeds u64"))?;
    *carry -= Q::from(units);
    add(&mut ledger.gross_produced[good], units)?;
    add(&mut ledger.gross_recipe[good], units)?;
    Ok(units)
}

fn outputs(
    rules: &Rules,
    recipe: &Recipe,
    inputs: &Inputs,
    assignment: &Assignment,
) -> Result<Vec<Q>, DataError> {
    // Convert without narrowing either integer of the canonical rational allocation.
    // The live output rule counts only primary and extra ingredients for physical byproducts.
    let fraction = |value: &Q| {
        Fraction::from_nonnegative_rational(value)
            .ok_or_else(|| error("negative historical recipe quantity"))
    };
    let requirements = inputs.requirements[..inputs.non_container]
        .iter()
        .map(|requirement| {
            Ok(daily_recipe::Requirement {
                input: requirement.input.clone(),
                per_batch: fraction(&requirement.per_batch)?,
            })
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    let physical = assignment.physical[..inputs.non_container]
        .iter()
        .map(|row| row.iter().map(fraction).collect::<Result<Vec<_>, _>>())
        .collect::<Result<Vec<_>, _>>()?;
    let plan = daily_recipe::Plan {
        batches: fraction(&assignment.batches)?,
        physical,
    };
    let amounts = plan
        .output_milli(&requirements, recipe)
        .ok_or_else(|| error("invalid historical recipe output"))?;
    let mut output = vec![Q::ZERO; rules.goods.len()];
    for (id, amount) in amounts {
        let g = rules
            .goods
            .iter()
            .position(|good| good.id == id)
            .ok_or_else(|| error("unknown historical recipe output"))?;
        output[g] = amount.to_exact_ratio() / Q::from(1000_u64);
    }
    Ok(output)
}
