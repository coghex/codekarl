//! What the people of a place can eat of all it makes in a year, before a move and after it (CK-776 slice 4, rule 5; CK-781).

use super::{
    BuildingState, DataError, Fraction, JointProjection, Making, Meals, PlaceState, Rules, Wanted,
    WantedBase, add_quantities, missing_data,
};
use crate::opening_level_selection::{Food, Room, YEAR_KCAL, foods};

/// The people of a place as they eat a year's food.
pub(super) struct Eaters {
    /// What they need in a year, in kcal.
    pub(super) need: u128,
    /// The foods in the order they are counted.
    pub(super) foods: Vec<Food>,
}

impl Eaters {
    pub(super) fn new(rules: &Rules, place: &PlaceState) -> Result<Self, DataError> {
        let people = place
            .pops
            .iter()
            .map(|pop| u128::from(pop.workers) + u128::from(pop.dependents))
            .sum::<u128>();
        Ok(Self {
            need: people * YEAR_KCAL,
            foods: foods(rules, people, |_| true)?,
        })
    }

    /// The whole units of each food that is `made`, less what the work of the place uses up of it.
    pub(super) fn units(
        &self,
        made: &[&[Fraction]],
        used: &[u128],
    ) -> Result<Vec<u128>, DataError> {
        self.foods
            .iter()
            .map(|food| {
                made.iter()
                    .fold(Fraction::default(), |sum, part| sum.add(&part[food.good]))
                    .saturating_sub(&Fraction::integer(used[food.good]))
                    .whole()
                    .ok_or_else(|| missing_data("look.food".into(), "output overflow"))
            })
            .collect()
    }

    /// What they eat in a year of so many units of each food, never more than they need.
    pub(super) fn meals(&self, units: Vec<u128>) -> Meals {
        let mut room = Room::new(&self.foods, self.need);
        let eaten = self
            .foods
            .iter()
            .zip(&units)
            .enumerate()
            .map(|(at, (food, units))| room.eat(at, &food.year(*units)))
            .collect();
        Meals { units, eaten }
    }
}

/// The food of a place as a building stands, and what a move leaves as it is.
pub(super) struct FoodBefore {
    /// The kcal its people can eat of all it makes as it stands.
    standing: u128,
    /// What they eat of it without the levels that are given up, if that is less than their year's need.
    rest: Option<Meals>,
    /// What the building's recipes make without those levels, and what of it they cut from carcasses.
    rest_recipes: Vec<Fraction>,
    rest_cut: Vec<Fraction>,
    /// The worth of what the levels given up add to it past every order.
    pub(super) worth_given_up: Fraction,
    /// What the other buildings make in a year.
    others: Vec<Fraction>,
    /// What the work of the other buildings uses up.
    used: Vec<u128>,
    /// What the levels that stay make by themselves with nothing lost for want of tools.
    staying: Vec<Fraction>,
}

/// What recipes make in a year, and what they use up.
pub(super) struct RecipeYield {
    pub(super) output: Vec<Fraction>,
    /// The part of `output` that is cut from carcasses.
    pub(super) cut: Vec<Fraction>,
    pub(super) used: Vec<u128>,
}

impl RecipeYield {
    pub(super) fn nothing(rules: &Rules) -> Self {
        Self {
            output: vec![Fraction::default(); rules.goods.len()],
            cut: vec![Fraction::default(); rules.goods.len()],
            used: vec![0; rules.goods.len()],
        }
    }

    pub(super) fn of(joint: &JointProjection) -> Self {
        Self {
            output: joint.output.clone(),
            cut: joint.cut.clone(),
            used: joint.used.iter().map(|units| u128::from(*units)).collect(),
        }
    }
}

/// The yearly output of a judged building as it stands, by the parts that a look reckons apart.
#[derive(Clone, Copy)]
pub(super) struct Standing<'a> {
    pub(super) building: &'a BuildingState,
    pub(super) index: usize,
    /// The numbers of the levels given up.
    pub(super) sources: &'a [u32],
    /// What the levels that stay make, less what they lose for want of tools.
    pub(super) kept: &'a [Fraction],
    /// What the levels given up make with nothing lost.
    pub(super) given_up: &'a [Fraction],
    pub(super) herd: &'a [Fraction],
    /// All that the building makes as the place's wants count it.
    pub(super) own: &'a [Fraction],
    pub(super) recipes: Option<&'a JointProjection>,
    /// The building's forecast year without the levels given up. With none given up it is `recipes`.
    pub(super) rest: Option<&'a JointProjection>,
    /// What the place still wants with the levels that stay, and the prices.
    pub(super) want: &'a Wanted,
    pub(super) prices: &'a [u64],
}

/// What a building makes in the year after a move.
pub(super) struct NewOutput<'a> {
    /// What the new levels make by themselves, less what they lose.
    pub(super) by_levels: &'a [Fraction],
    pub(super) herd: &'a [Fraction],
    pub(super) recipes: Option<&'a JointProjection>,
    /// What the levels that stay lose for want of tools.
    pub(super) kept_loses: &'a [Fraction],
}

impl FoodBefore {
    pub(super) fn new(
        rules: &Rules,
        base: &WantedBase,
        standing: Standing<'_>,
    ) -> Result<Self, DataError> {
        let mut used = vec![0; rules.goods.len()];
        for (index, joint) in base.joint_by_building.iter().enumerate() {
            if index != standing.index
                && let Some(joint) = joint
            {
                add_used(&mut used, joint);
            }
        }
        let others = less(&base.produced, standing.own);
        let leaves = |level: usize| {
            let number = standing.building.level_records[level].number;
            standing.sources.contains(&number)
        };
        let mut staying = standing.kept.to_vec();
        if let Some(joint) = &base.joint_by_building[standing.index] {
            let lost = lost_by(rules, &joint.lost_ramped_by_level, |level| !leaves(level));
            add_quantities(&mut staying, &lost);
        }
        let by_sources = standing.recipes.map_or_else(
            || standing.given_up.to_vec(),
            |joint| {
                let lost = lost_by(rules, &joint.lost_mature_by_level, leaves);
                less(standing.given_up, &lost)
            },
        );
        let eaters = &base.eaters;
        let RecipeYield {
            output: rest_recipes,
            cut: rest_cut,
            used: mut rest_used,
        } = standing
            .rest
            .map_or_else(|| RecipeYield::nothing(rules), RecipeYield::of);
        for (total, units) in rest_used.iter_mut().zip(&used) {
            *total += units;
        }
        // The levels that stay lose for want of tools what they do in the year of the rest.
        let kept_in_rest = match standing.rest {
            Some(rest) if !standing.sources.is_empty() => Some(less(
                &staying,
                &lost_by(rules, &rest.lost_ramped_by_level, |_| true),
            )),
            _ => None,
        };
        let kept_in_rest = kept_in_rest.as_deref().unwrap_or(standing.kept);
        let rest = [&others, kept_in_rest, standing.herd, &rest_recipes];
        let rest = eaters.meals(eaters.units(&rest, &rest_used)?);
        let made = [&others, standing.kept, &by_sources, standing.herd];
        let as_it_stands = with_recipes(eaters, &made, &used, standing.recipes)?;
        let short = rest.kcal() < eaters.need;
        let worth_given_up = if short && !standing.sources.is_empty() {
            let makes = makes(&by_sources, standing.recipes, (&rest_recipes, &rest_cut));
            let (want, prices) = (standing.want, standing.prices);
            eaters.worth_of_more(rules, &rest, &as_it_stands, &makes, want, prices)
        } else {
            Fraction::default()
        };
        Ok(Self {
            standing: eaters.meals(as_it_stands).kcal(),
            rest: short.then_some(rest),
            rest_recipes,
            rest_cut,
            worth_given_up,
            others,
            used,
            staying,
        })
    }

    /// The units of each food that the place has after a move.
    fn after(&self, eaters: &Eaters, new: &NewOutput<'_>) -> Result<Vec<u128>, DataError> {
        let staying = less(&self.staying, new.kept_loses);
        let made = [&self.others, staying.as_slice(), new.by_levels, new.herd];
        with_recipes(eaters, &made, &self.used, new.recipes)
    }

    /// Whether the people can eat no less after a move than as the place stands.
    pub(super) fn keeps(&self, eaters: &Eaters, new: &NewOutput<'_>) -> Result<bool, DataError> {
        Ok(eaters.meals(self.after(eaters, new)?).kcal() >= self.standing)
    }

    /// The worth of what the new levels add to what the people eat, past every order.
    pub(super) fn worth_of_new(
        &self,
        rules: &Rules,
        eaters: &Eaters,
        new: &NewOutput<'_>,
        want: &Wanted,
        prices: &[u64],
    ) -> Result<Fraction, DataError> {
        let Some(meals) = &self.rest else {
            return Ok(Fraction::default());
        };
        let after = self.after(eaters, new)?;
        let rest = (self.rest_recipes.as_slice(), self.rest_cut.as_slice());
        let makes = makes(new.by_levels, new.recipes, rest);
        Ok(eaters.worth_of_more(rules, meals, &after, &makes, want, prices))
    }
}

/// What a side of a move makes: by its levels, and by the building's recipes beyond what they make in the rest.
fn makes<'a>(
    by_levels: &'a [Fraction],
    recipes: Option<&'a JointProjection>,
    (rest_recipes, rest_cut): (&'a [Fraction], &'a [Fraction]),
) -> Vec<Making<'a>> {
    let mut makes = vec![Making {
        with: by_levels,
        without: None,
        cut: None,
    }];
    makes.extend(recipes.map(|joint| Making {
        with: &joint.output,
        without: Some(rest_recipes),
        cut: Some((&joint.cut, rest_cut)),
    }));
    makes
}

/// The units of each food when the judged building's recipes run as `recipes` forecasts them.
fn with_recipes(
    eaters: &Eaters,
    made: &[&[Fraction]],
    used: &[u128],
    recipes: Option<&JointProjection>,
) -> Result<Vec<u128>, DataError> {
    let Some(recipes) = recipes else {
        return eaters.units(made, used);
    };
    let mut made = made.to_vec();
    made.push(&recipes.output);
    let mut used = used.to_vec();
    add_used(&mut used, recipes);
    eaters.units(&made, &used)
}

fn add_used(used: &mut [u128], joint: &JointProjection) {
    for (total, units) in used.iter_mut().zip(&joint.used) {
        *total += u128::from(*units);
    }
}

/// What the levels numbered by `chosen` lose of a yearly output by level, taken together.
pub(super) fn lost_by(
    rules: &Rules,
    by_level: &[Vec<Fraction>],
    chosen: impl Fn(usize) -> bool,
) -> Vec<Fraction> {
    let mut lost = vec![Fraction::default(); rules.goods.len()];
    for (_, level) in by_level
        .iter()
        .enumerate()
        .filter(|(index, _)| chosen(*index))
    {
        add_quantities(&mut lost, level);
    }
    lost
}

/// `whole` less `part`, good by good and never below nothing.
pub(super) fn less(whole: &[Fraction], part: &[Fraction]) -> Vec<Fraction> {
    whole
        .iter()
        .zip(part)
        .map(|(whole, part)| whole.saturating_sub(part))
        .collect()
}
