//! Exact batch and canonical input allocation (design §5.3, T1).

use std::collections::BTreeMap;

use super::{DataError, error};
use crate::{
    Method, Recipe, Rules,
    recipe_batch::{self, Requirement},
    supply::Input,
};
use ck_sim::exact_ratio::ExactRatio as Q;

pub(super) struct Inputs {
    pub(super) requirements: Vec<Requirement>,
    /// Containers follow the primary and extra inputs in canonical order.
    pub(super) non_container: usize,
}

impl Inputs {
    pub(super) fn new(rules: &Rules, method: &Method, recipe: &Recipe) -> Result<Self, DataError> {
        let mut requirements = recipe_batch::requirements(rules, method, recipe)?;
        let non_container = requirements.len();
        for good in &rules.goods {
            if let Some(amount) = recipe.outputs_milli.get(&good.id)
                && let Some(coefficient) = method.containers_per_output.get(&good.id)
            {
                if coefficient.denominator == 0 {
                    return Err(error("zero container denominator"));
                }
                let per_batch = Q::from_unsigned((*amount).into(), 1000)
                    * Q::from_unsigned(
                        coefficient.numerator.into(),
                        coefficient.denominator.into(),
                    );
                if !per_batch.is_zero() {
                    requirements.push(Requirement {
                        input: Input::Class {
                            id: "container".into(),
                            quality: BTreeMap::new(),
                        },
                        per_batch,
                    });
                }
            }
        }
        Ok(Self {
            requirements,
            non_container,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Assignment {
    pub(super) batches: Q,
    pub(super) physical: Vec<Vec<Q>>,
}

/// One variable for a requirement and a good that can actually contribute.
struct Member {
    requirement: usize,
    good: usize,
    contribution: Q,
}

fn contribution(input: &Input, rules: &Rules, good: usize) -> Result<Q, DataError> {
    match input {
        Input::Good(g) => Ok(Q::from(u64::from(*g == good))),
        Input::Class { id, quality } => {
            let item = &rules.goods[good];
            let supplied = item.category_supplied(id, 1);
            let quality = quality.get(&item.id).copied().unwrap_or(1000);
            if supplied > 0 && quality == 0 {
                return Err(error("zero recipe quality"));
            }
            Ok(Q::from_unsigned(supplied * u128::from(quality), 1_000_000))
        }
        Input::BuildingClass(_) => Err(error("building class in recipe")),
    }
}

impl Assignment {
    pub(super) fn zero(goods: usize, requirements: usize) -> Self {
        Self {
            batches: Q::ZERO,
            physical: vec![vec![Q::ZERO; goods]; requirements],
        }
    }
}

/// A maximal interval on which the canonical allocation is affine.
pub(super) struct Segment {
    pub(super) start: Assignment,
    pub(super) end: Assignment,
    slope: Vec<Q>,
}

/// The constraints and ordered objectives are fixed; only the work bound varies.
pub(super) struct Problem {
    goods: usize,
    requirements: usize,
    members: Vec<Member>,
    tableau: Tableau,
}

impl Problem {
    pub(super) fn new(
        rules: &Rules,
        inputs: &Inputs,
        free: &[Q],
        reserved: &[Q],
    ) -> Result<Option<Self>, DataError> {
        let goods = rules.goods.len();
        let mut members = Vec::new();
        for (j, requirement) in inputs.requirements.iter().enumerate() {
            let before = members.len();
            for g in 0..goods {
                if free[g].is_zero() && (j >= inputs.non_container || reserved[g].is_zero()) {
                    continue;
                }
                let contribution = contribution(&requirement.input, rules, g)?;
                if !contribution.is_zero() {
                    members.push(Member {
                        requirement: j,
                        good: g,
                        contribution,
                    });
                }
            }
            if members.len() == before {
                return Ok(None);
            }
        }
        let tableau = problem_tableau(rules, inputs, free, reserved, &members);
        Ok(Some(Self {
            goods,
            requirements: inputs.requirements.len(),
            members,
            tableau,
        }))
    }

    /// Maximize B, then minimize cost, then maximize x in canonical order.
    pub(super) fn at(&self, batches: &Q) -> Result<Assignment, DataError> {
        if batches.is_zero() {
            return Ok(Assignment::zero(self.goods, self.requirements));
        }
        let tableau = self.solve(batches)?;
        Ok(self.assignment(&tableau.values(tableau.rhs)))
    }

    fn solve(&self, batches: &Q) -> Result<Tableau, DataError> {
        let mut tableau = self.tableau.clone();
        tableau.rows[0][tableau.rhs] = batches.clone();
        tableau.solve()
    }

    fn assignment(&self, values: &[Q]) -> Assignment {
        let mut result = Assignment::zero(self.goods, self.requirements);
        result.batches = values[0].clone();
        for (i, member) in self.members.iter().enumerate() {
            result.physical[member.requirement][member.good] = values[i + 1].clone();
        }
        result
    }

    /// Solve at each breakpoint approached from the right. A basis remains
    /// optimal as long as its affine basic values remain nonnegative, since
    /// reduced objective coefficients are independent of the work bound.
    pub(super) fn segments(&self, upper: &Q) -> Result<Vec<Segment>, DataError> {
        let mut segments: Vec<Segment> = Vec::new();
        let mut start = Q::ZERO;
        while start < *upper {
            let tableau = self.solve(&start)?;
            let values = tableau.values(tableau.rhs);
            let slope = tableau.values(tableau.rhs + 1);
            let length = tableau.feasible_span(upper - &start);
            if length <= Q::ZERO || values[0] != start || slope[0] != Q::ONE {
                return Err(error("invalid affine recipe allocation interval"));
            }
            let end = &start + &length;
            let end_values = values
                .iter()
                .zip(&slope)
                .map(|(value, change)| value + change * &length)
                .collect::<Vec<_>>();
            let end_assignment = self.assignment(&end_values);
            if let Some(last) = segments.last_mut()
                && last.slope == slope
            {
                // A slack basis can change without changing any physical slope.
                // Adjacent identical slopes form one maximal affine segment.
                last.end = end_assignment;
            } else {
                segments.push(Segment {
                    start: self.assignment(&values),
                    end: end_assignment,
                    slope,
                });
            }
            start = end;
        }
        Ok(segments)
    }
}

fn problem_tableau(
    rules: &Rules,
    inputs: &Inputs,
    free: &[Q],
    reserved: &[Q],
    members: &[Member],
) -> Tableau {
    let goods = rules.goods.len();
    // Variable zero is B; all remaining variables are x in canonical order.
    let n = members.len() + 1;
    let mut constraints = Vec::new();
    let mut work = vec![Q::ZERO; n];
    work[0] = Q::ONE;
    constraints.push((work, Q::ZERO));
    for (j, requirement) in inputs.requirements.iter().enumerate() {
        let mut row = vec![Q::ZERO; n];
        row[0] = -&requirement.per_batch;
        for (i, member) in members
            .iter()
            .enumerate()
            .filter(|(_, m)| m.requirement == j)
        {
            row[i + 1] = member.contribution.clone();
        }
        // Equality expressed as two inequalities gives a zero initial solution,
        // including zero-valued slack variables, without an artificial phase.
        constraints.push((row.iter().map(|v| -v).collect(), Q::ZERO));
        constraints.push((row, Q::ZERO));
    }
    for g in 0..goods {
        if !members.iter().any(|member| member.good == g) {
            continue;
        }
        let mut all = vec![Q::ZERO; n];
        let mut container = all.clone();
        for (i, member) in members.iter().enumerate().filter(|(_, m)| m.good == g) {
            all[i + 1] = Q::ONE;
            if member.requirement >= inputs.non_container {
                container[i + 1] = Q::ONE;
            }
        }
        constraints.push((all, &free[g] + &reserved[g]));
        if container.iter().any(|v| !v.is_zero()) {
            constraints.push((container, free[g].clone()));
        }
    }
    // Objective rows are compared lexicographically; no large weights, epsilon,
    // or numerical tolerances mix cost with the tie-breakers.
    let mut objectives = Vec::with_capacity(n + 1);
    let mut batches = vec![Q::ZERO; n];
    batches[0] = Q::ONE;
    objectives.push(batches);
    let mut cost = vec![Q::ZERO; n];
    for (i, member) in members.iter().enumerate() {
        cost[i + 1] = -Q::from(rules.goods[member.good].base_price);
    }
    objectives.push(cost);
    for i in 1..n {
        let mut objective = vec![Q::ZERO; n];
        objective[i] = Q::ONE;
        objectives.push(objective);
    }
    Tableau::new(n, constraints, objectives)
}

/// Primal simplex for nonnegative variables with a feasible all-slack basis.
/// Bland's entering and leaving rules prevent cycling even at degenerate vertices.
#[derive(Clone)]
struct Tableau {
    rows: Vec<Vec<Q>>,
    basis: Vec<usize>,
    variables: usize,
    rhs: usize,
}

impl Tableau {
    fn new(variables: usize, constraints: Vec<(Vec<Q>, Q)>, objectives: Vec<Vec<Q>>) -> Self {
        let rhs = variables + constraints.len();
        let basis = (variables..rhs).collect::<Vec<_>>();
        let mut rows = Vec::new();
        for (i, (mut row, bound)) in constraints.into_iter().enumerate() {
            row.resize(rhs + 2, Q::ZERO);
            row[variables + i] = Q::ONE;
            row[rhs] = bound;
            // Work bound is the sole parametric right-hand side.
            if i == 0 {
                row[rhs + 1] = Q::ONE;
            }
            rows.push(row);
        }
        for mut row in objectives {
            row.resize(rhs + 2, Q::ZERO);
            rows.push(row);
        }
        Self {
            rows,
            basis,
            variables,
            rhs,
        }
    }

    fn solve(mut self) -> Result<Self, DataError> {
        while let Some(column) = (0..self.rhs).find(|&column| {
            self.rows[self.basis.len()..]
                .iter()
                .map(|row| &row[column])
                .find(|value| !value.is_zero())
                .is_some_and(|value| !value.is_negative())
        }) {
            let row = (0..self.basis.len())
                .filter(|&i| self.rows[i][column] > Q::ZERO)
                .min_by(|&a, &b| {
                    // Compare the value, then its derivative: exactly the
                    // ratio test for B + an infinitesimal positive increment.
                    let ratio = |i: usize| {
                        (
                            &self.rows[i][self.rhs] / &self.rows[i][column],
                            &self.rows[i][self.rhs + 1] / &self.rows[i][column],
                        )
                    };
                    ratio(a)
                        .cmp(&ratio(b))
                        .then_with(|| self.basis[a].cmp(&self.basis[b]))
                })
                .ok_or_else(|| error("unbounded historical recipe"))?;
            self.pivot(row, column);
        }
        Ok(self)
    }

    fn values(&self, column: usize) -> Vec<Q> {
        let mut values = vec![Q::ZERO; self.variables];
        for (i, &variable) in self.basis.iter().enumerate() {
            if variable < self.variables {
                values[variable] = self.rows[i][column].clone();
            }
        }
        values
    }

    fn feasible_span(&self, bound: Q) -> Q {
        self.rows[..self.basis.len()]
            .iter()
            .fold(bound, |length, row| {
                if row[self.rhs + 1].is_negative() {
                    length.min(&row[self.rhs] / -&row[self.rhs + 1])
                } else {
                    length
                }
            })
    }

    fn pivot(&mut self, row: usize, column: usize) {
        let divisor = self.rows[row][column].clone();
        for value in &mut self.rows[row] {
            *value = &*value / &divisor;
        }
        let normalized = self.rows[row].clone();
        for (i, current) in self.rows.iter_mut().enumerate() {
            if i == row || current[column].is_zero() {
                continue;
            }
            let factor = current[column].clone();
            for (value, pivot) in current.iter_mut().zip(&normalized) {
                *value -= &factor * pivot;
            }
        }
        self.basis[row] = column;
    }
}
