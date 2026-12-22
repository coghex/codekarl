//! Exact craft capacity search and atomic provisional execution (§5.3 T3 and item 4).

use std::collections::BTreeSet;

#[cfg(test)]
use super::pantry::Withdrawal;
use super::{
    PlaceLedger, Protection, Receipts,
    allocation::{Assignment, Inputs, Problem, Segment},
    pantry::{Pantries, donors},
    recipes::{RecipeDay, accrue_output, outputs},
};
#[cfg(test)]
use crate::PlaceState;
use crate::{DataError, Recipe, Rules, spoilage::Ages};
use ck_sim::exact_ratio::ExactRatio as Q;

/// The independent whole-place reference owns every book that T2 or T3 can change. Work is charged only
/// after acceptance; the herd state and all other method carries are untouched.
#[cfg(test)]
#[derive(PartialEq, Eq)]
pub(super) struct CraftTrial {
    place: PlaceState,
    monthly_make: Vec<Vec<u64>>,
    protection: Protection,
    ledger: PlaceLedger,
    pantries: Pantries,
    receipts: Receipts,
    carry: Vec<Q>,
}

#[cfg(test)]
impl CraftTrial {
    pub(super) fn capture(day: &RecipeDay<'_>, (b, mi): (usize, usize)) -> Self {
        Self {
            place: day.withdrawal.place.clone(),
            monthly_make: day.withdrawal.monthly_make.to_vec(),
            protection: day.withdrawal.protection.clone(),
            ledger: day.withdrawal.ledger.clone(),
            pantries: day.pantries.clone(),
            receipts: day.receipts.clone(),
            carry: day.production.carry[b][mi].clone(),
        }
    }

    pub(super) fn commit(self, day: &mut RecipeDay<'_>, (b, mi): (usize, usize)) {
        *day.withdrawal.place = self.place;
        day.withdrawal
            .monthly_make
            .clone_from_slice(&self.monthly_make);
        *day.withdrawal.protection = self.protection;
        *day.withdrawal.ledger = self.ledger;
        *day.pantries = self.pantries;
        *day.receipts = self.receipts;
        day.production.carry[b][mi] = self.carry;
    }
}

impl RecipeDay<'_> {
    /// Evaluate a trial on private copies, leaving the live books untouched
    /// whether it succeeds, fails the delivery test, or returns a data error.
    #[cfg(test)]
    pub(super) fn trial_craft(
        &self,
        key: (usize, usize),
        recipe: &Recipe,
        inputs: &Inputs,
        assignment: &Assignment,
    ) -> Result<Option<CraftTrial>, DataError> {
        let (b, mi) = key;
        let mut trial = CraftTrial::capture(self, key);
        Withdrawal {
            place: &mut trial.place,
            monthly_make: &mut trial.monthly_make,
            protection: &mut trial.protection,
            ledger: &mut trial.ledger,
        }
        .commit(&mut trial.pantries, b, mi, inputs, assignment)?;
        let output = outputs(self.rules, recipe, inputs, assignment)?;
        // All destination caps are evaluated after withdrawal and before the
        // first delivery. Positive fractional accrual also requires a destination.
        for (g, _) in output
            .iter()
            .enumerate()
            .filter(|(_, accrued)| !accrued.is_zero())
        {
            if trial
                .receipts
                .operational_room(self.rules, &trial.place, b, g)?
                == 0
            {
                return Ok(None);
            }
        }
        for (g, accrued) in output
            .into_iter()
            .enumerate()
            .filter(|(_, accrued)| !accrued.is_zero())
        {
            let emitted = accrue_output(&mut trial.carry[g], &mut trial.ledger, g, accrued)?;
            if emitted > 0
                && trial
                    .receipts
                    .route_operational(self.rules, &trial.place, b, g, emitted)?
                    != 0
            {
                return Ok(None);
            }
        }
        Ok(Some(trial))
    }

    /// Commit an accepted trial in place; restore every writable book on a
    /// refusal or a data error, including an error after an earlier delivery.
    pub(super) fn try_craft(
        &mut self,
        key: (usize, usize),
        recipe: &Recipe,
        inputs: &Inputs,
        assignment: &Assignment,
    ) -> Result<bool, DataError> {
        let before = TrialUndo::capture(self, key, assignment);
        let result = self.apply_craft(key, recipe, inputs, assignment);
        if !matches!(result, Ok(true)) {
            before.restore(self, key);
        }
        result
    }

    fn apply_craft(
        &mut self,
        (b, mi): (usize, usize),
        recipe: &Recipe,
        inputs: &Inputs,
        assignment: &Assignment,
    ) -> Result<bool, DataError> {
        self.withdrawal
            .commit(self.pantries, b, mi, inputs, assignment)?;
        let output = outputs(self.rules, recipe, inputs, assignment)?;
        // All destination caps are evaluated after withdrawal and before the
        // first delivery. Positive fractional accrual also requires a destination.
        for (g, _) in output
            .iter()
            .enumerate()
            .filter(|(_, accrued)| !accrued.is_zero())
        {
            if self
                .receipts
                .operational_room(self.rules, self.withdrawal.place, b, g)?
                == 0
            {
                return Ok(false);
            }
        }
        for (g, accrued) in output
            .into_iter()
            .enumerate()
            .filter(|(_, accrued)| !accrued.is_zero())
        {
            let emitted = accrue_output(
                &mut self.production.carry[b][mi][g],
                self.withdrawal.ledger,
                g,
                accrued,
            )?;
            if emitted > 0
                && self.receipts.route_operational(
                    self.rules,
                    self.withdrawal.place,
                    b,
                    g,
                    emitted,
                )? != 0
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn select_craft(
        &mut self,
        key: (usize, usize),
        recipe: &Recipe,
        inputs: &Inputs,
        problem: &Problem,
        upper: Assignment,
    ) -> Result<Assignment, DataError> {
        if self.try_craft(key, recipe, inputs, &upper)? {
            return Ok(upper);
        }
        let segments = problem.segments(&upper.batches)?;
        let (b, mi) = key;
        let candidates = candidates(
            self.rules,
            recipe,
            inputs,
            &self.production.carry[b][mi],
            &segments,
            &upper.batches,
        )?;
        for batches in candidates.into_iter().rev() {
            let assignment = problem.at(&batches)?;
            if self.try_craft(key, recipe, inputs, &assignment)? {
                return Ok(assignment);
            }
        }
        Ok(Assignment::zero(
            self.rules.goods.len(),
            inputs.requirements.len(),
        ))
    }
}

/// Withdrawal can write only the workshop and its eligible free-stock donors.
/// Their stock and age fields are the only physical holdings it can change.
struct BuildingUndo {
    index: usize,
    stock: Vec<u64>,
    ages: Ages,
    monthly_make: Vec<u64>,
}

struct TrialUndo {
    buildings: Vec<BuildingUndo>,
    protection: Protection,
    ledger: PlaceLedger,
    pantries: Pantries,
    receipts: Receipts,
    carry: Vec<Q>,
}

impl TrialUndo {
    fn capture(day: &RecipeDay<'_>, (b, mi): (usize, usize), assignment: &Assignment) -> Self {
        let place = &*day.withdrawal.place;
        // Only positive physical input requirements can open free or reserved stock.
        let input_goods = assignment
            .physical
            .iter()
            .flat_map(|row| {
                row.iter()
                    .enumerate()
                    .filter_map(|(good, units)| (!units.is_zero()).then_some(good))
            })
            .collect::<Vec<_>>();
        let buildings = donors(place, b)
            .filter(|&index| {
                index == b
                    || day
                        .withdrawal
                        .protection
                        .free
                        .get(&super::Holding::Building(index))
                        .is_some_and(|row| {
                            input_goods
                                .iter()
                                .any(|&good| row.get(good).is_some_and(|&held| held > 0))
                        })
            })
            .map(|index| BuildingUndo {
                index,
                stock: place.buildings[index].stock.clone(),
                ages: place.buildings[index].recipe_state.stock_spoilage.clone(),
                monthly_make: day.withdrawal.monthly_make[index].clone(),
            })
            .collect();
        Self {
            buildings,
            protection: day.withdrawal.protection.clone(),
            ledger: day.withdrawal.ledger.clone(),
            pantries: day.pantries.clone(),
            receipts: day.receipts.clone(),
            carry: day.production.carry[b][mi].clone(),
        }
    }

    fn restore(self, day: &mut RecipeDay<'_>, (b, mi): (usize, usize)) {
        for saved in self.buildings {
            let building = &mut day.withdrawal.place.buildings[saved.index];
            building.stock = saved.stock;
            building.recipe_state.stock_spoilage = saved.ages;
            day.withdrawal.monthly_make[saved.index] = saved.monthly_make;
        }
        *day.withdrawal.protection = self.protection;
        *day.withdrawal.ledger = self.ledger;
        *day.pantries = self.pantries;
        *day.receipts = self.receipts;
        day.production.carry[b][mi] = self.carry;
    }
}

/// Enumerate exactly the solver-independent fallback set on the maximal
/// affine intervals. Endpoints and roots are represented by exact fractions.
pub(super) fn candidates(
    rules: &Rules,
    recipe: &Recipe,
    inputs: &Inputs,
    carry: &[Q],
    segments: &[Segment],
    upper: &Q,
) -> Result<BTreeSet<Q>, DataError> {
    let mut result = BTreeSet::new();
    let total = |assignment: &Assignment| -> Result<Vec<Q>, DataError> {
        Ok(outputs(rules, recipe, inputs, assignment)?
            .into_iter()
            .zip(carry)
            .map(|(accrued, held)| accrued + held)
            .collect())
    };
    for segment in segments {
        let start = &segment.start.batches;
        let end = &segment.end.batches;
        let low_outputs = total(&segment.start)?;
        let high_outputs = total(&segment.end)?;
        // Interior kinks with a whole emission, including endpoints of
        // constant integer segments. No endpoint from a zero-emission kink.
        for (batch, amounts) in [(start, &low_outputs), (end, &high_outputs)] {
            if *batch > Q::ZERO && batch < upper && amounts.iter().any(|amount| *amount >= Q::ONE) {
                result.insert(batch.clone());
            }
        }
        for (left, right) in low_outputs.iter().zip(&high_outputs) {
            if left == right {
                // Constant integer-output intervals contribute only their
                // endpoints, which were already included by the kink rule.
                continue;
            }
            let mut integer = left.min(right).ceil().max(Q::ONE);
            let limit = left.max(right).floor();
            while integer <= limit {
                // Handles both increasing and decreasing output accruals.
                let batch = start + (&integer - left) * (end - start) / (right - left);
                if batch > Q::ZERO && batch < *upper {
                    result.insert(batch);
                }
                integer += Q::ONE;
            }
        }
    }
    Ok(result)
}
