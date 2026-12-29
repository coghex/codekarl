//! What the buildings of a place could make into clothing in a year of what they grow and slaughter themselves (CK-816).
//!
//! It is an estimate to choose work by. None of its goods goes into a store, an account or the year before the start.

use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;

use super::{BuildingAssignment, Crew, Ground, Opening, Placing, Site};
use crate::{
    Candidate, DataError, Method, PopState, RecipeInput, Rules, clothing, missing_data,
    opening_hands::Levels, opening_output_of_herds, opening_replay, recipe,
};

/// The working days that one more person has in the estimate.
const DAYS: u64 = 365;

/// The heads of each kind of animal that a building keeps with its levels.
pub(crate) type HerdsOf<'a> =
    dyn Fn(&Opening, &BuildingAssignment) -> Result<Vec<u64>, DataError> + 'a;

/// A year's wear of these people, in tenths of a person-day.
pub(crate) fn year_of_wear(pops: &[PopState]) -> Result<u128, DataError> {
    pops.iter()
        .try_fold(0_u128, |total, pop| {
            let day = clothing::daily_need(&pop.cells)?;
            total.checked_add(u128::from(day).checked_mul(DAYS.into())?)
        })
        .ok_or_else(|| missing_data("projection".into(), "clothing need overflow"))
}

/// Whether a level of `method` makes clothing of goods that lie there.
pub(crate) fn makes_clothing(rules: &Rules, method: &Method) -> bool {
    let clothes = |id: &String| {
        let mut goods = rules.goods.iter();
        goods.any(|good| good.id == *id && good.clothing_person_days > 0)
    };
    !method.recipes.is_empty()
        && method.recipes.iter().all(|recipe| {
            matches!(recipe.input, RecipeInput::Good(_))
                && recipe.extra_inputs.is_empty()
                && recipe.outputs_milli.keys().all(clothes)
        })
}

/// The crafts of `placing` that have a level and nobody to work it.
pub(crate) fn empty_crafts<'a>(
    site: &Site<'a>,
    assignment: &BuildingAssignment,
) -> Vec<&'a Method> {
    let levels = assignment.level_records.iter().zip(&assignment.hands);
    levels
        .map(|(record, hands)| (&site.building.methods[record.method as usize], hands))
        .filter(|(method, hands)| makes_clothing(site.rules, method) && !hands.works(method))
        .map(|(method, _)| method)
        .collect()
}

/// A level more of a craft and what it adds.
pub(super) struct Craft {
    pub(super) candidate: Candidate,
    /// The wear of the whole finished goods more, in tenths of a person-day.
    pub(super) wear: u128,
    /// The value of the whole finished goods more, at base prices.
    pub(super) value: u128,
}

/// What a building's crafts have to work with: whole units of each good that its other levels give in a year.
#[derive(Clone, Default)]
pub(super) struct Supply {
    goods: Vec<u64>,
    /// The levels it is reckoned of.
    of: usize,
}

/// A building's crafts with what they have to work with.
pub(super) struct Crafts<'a> {
    site: &'a Site<'a>,
    methods: Vec<usize>,
}

impl<'a> Crafts<'a> {
    pub(super) fn of(site: &'a Site<'a>) -> Self {
        let methods = site.building.methods.iter().enumerate();
        Self {
            site,
            methods: methods
                .filter(|(_, method)| makes_clothing(site.rules, method))
                .map(|(index, _)| index)
                .collect(),
        }
    }

    /// Whether any level of `placing` is one of its crafts.
    pub(super) fn has_one(&self, placing: &Placing) -> bool {
        self.methods
            .iter()
            .any(|index| placing.assigned[*index] > 0)
    }

    /// The year's goods of the other levels of `placing`, reckoned again only when these have changed.
    pub(super) fn supply<'s>(
        &self,
        opening: &Opening,
        placing: &Placing,
        herds: &HerdsOf,
        held: &'s mut Option<Supply>,
    ) -> Result<&'s Supply, DataError> {
        let crafts = self
            .methods
            .iter()
            .map(|index| placing.assigned[*index] as usize);
        let of = placing.levels.records.len() - crafts.sum::<usize>();
        if held.as_ref().is_none_or(|held| held.of != of) {
            let goods = if self.methods.is_empty() {
                vec![0; self.site.rules.goods.len()]
            } else {
                self.year(opening, placing, herds)?
            };
            *held = Some(Supply { goods, of });
        }
        held.as_ref()
            .ok_or_else(|| missing_data("projection.clothing".into(), "missing supply"))
    }

    fn year(
        &self,
        opening: &Opening,
        placing: &Placing,
        herds: &HerdsOf,
    ) -> Result<Vec<u64>, DataError> {
        let Site {
            rules,
            building,
            quality_pm,
            culture,
            calendar,
        } = *self.site;
        let Levels { records, hands } = &placing.levels;
        let animals = herds(opening, &placing.clone().finish(self.site)?)?;
        let levels = (&records[..], Some(&hands[..]));
        let made = opening_output_of_herds(
            rules,
            building,
            levels,
            Some(&animals),
            culture,
            calendar,
            quality_pm,
        )?;
        let clip = opening_replay::year_clip(rules, building, levels, &animals, culture, calendar)?;
        rules
            .goods
            .iter()
            .zip(clip)
            .map(|(good, clip)| {
                made.get(&good.id)
                    .copied()
                    .unwrap_or(0)
                    .checked_add(clip)
                    .ok_or_else(|| missing_data("projection.clothing".into(), "supply overflow"))
            })
            .collect()
    }

    /// The people at work on each of its methods in `placing`.
    fn workers(&self, placing: &Placing) -> Vec<u64> {
        let mut workers = vec![0; self.site.building.methods.len()];
        for (record, hands) in placing.levels.records.iter().zip(&placing.levels.hands) {
            let index = record.method as usize;
            workers[index] += hands.producing(&self.site.building.methods[index]).0;
        }
        workers
    }

    /// The whole finished goods that so many `workers` on each method make of `supply` in a year.
    fn made(&self, supply: &Supply, workers: &[u64]) -> Result<Vec<u64>, DataError> {
        let rules = self.site.rules;
        let good = |id: &str| {
            let mut goods = rules.goods.iter();
            goods
                .position(|good| good.id == id)
                .ok_or_else(|| missing_data("projection.clothing".into(), "unknown good"))
        };
        let units = supply.goods.iter().map(|units| ExactRatio::from(*units));
        let mut left = units.collect::<Vec<_>>();
        let mut made = vec![ExactRatio::ZERO; rules.goods.len()];
        for index in &self.methods {
            if workers[*index] == 0 {
                continue;
            }
            let mut candidates = Vec::new();
            let mut outputs = Vec::new();
            for recipe in &self.site.building.methods[*index].recipes {
                let RecipeInput::Good(id) = &recipe.input else {
                    continue;
                };
                let input = good(id)?;
                // Of one unit of the material: the batch may take several, or a part of one.
                let of_a_unit = |milli: u64| {
                    ExactRatio::new(
                        BigInt::from(milli) * BigInt::from(recipe.input_denominator),
                        BigInt::from(recipe.input_units) * BigInt::from(1000),
                    )
                };
                let mut value = ExactRatio::ZERO;
                let mut gives = Vec::new();
                for (id, milli) in &recipe.outputs_milli {
                    let output = good(id)?;
                    let units = of_a_unit(*milli);
                    value += &units * ExactRatio::from(rules.goods[output].base_price);
                    gives.push((output, units));
                }
                candidates.push(recipe::Candidate {
                    input: Some(input),
                    limit: left[input].clone(),
                    work_per_unit: of_a_unit(recipe.work_milli),
                    output_value: value,
                });
                outputs.push(gives);
            }
            let days = ExactRatio::from(workers[*index].saturating_mul(DAYS));
            let used = recipe::allocate(days, &candidates, &mut left)?;
            for (used, gives) in used.into_iter().zip(outputs) {
                for (output, units) in gives {
                    made[output] += &used * units;
                }
            }
        }
        made.into_iter()
            .map(|units| {
                u64::try_from(units.to_integer())
                    .map_err(|_| missing_data("projection.clothing".into(), "output overflow"))
            })
            .collect()
    }

    /// The wear of what its crafts in `placing` make of `supply`, in tenths of a person-day.
    pub(super) fn wear(&self, supply: &Supply, placing: &Placing) -> Result<u128, DataError> {
        if !self.has_one(placing) {
            return Ok(0);
        }
        let made = self.made(supply, &self.workers(placing))?;
        Ok(self.sum(&made, |good| u128::from(good.clothing_person_days) * 10))
    }

    fn sum(&self, units: &[u64], each: impl Fn(&crate::Good) -> u128) -> u128 {
        let goods = units.iter().zip(&self.site.rules.goods);
        goods
            .map(|(units, good)| u128::from(*units).saturating_mul(each(good)))
            .fold(0, u128::saturating_add)
    }

    /// One level more of each craft that `placing` has the units and the place the people for, where it adds a whole finished good.
    pub(super) fn next(
        &self,
        supply: &Supply,
        placing: &Placing,
        units_left: u32,
        ground: &Ground,
    ) -> Result<Vec<Craft>, DataError> {
        let mut crafts = Vec::new();
        let workers = self.workers(placing);
        let mut before = None;
        for index in &self.methods {
            let method = &self.site.building.methods[*index];
            if method.size_units > units_left {
                continue;
            }
            let mut free = ground.hands_for(self.site);
            let Some(hands) = crate::opening_hands::working_crew(&mut free, method, None) else {
                continue;
            };
            let mut more = workers.clone();
            more[*index] += hands.producing(method).0;
            let before = match &before {
                Some(before) => before,
                None => before.insert(self.made(supply, &workers)?),
            };
            let after = self.made(supply, &more)?;
            let added = after
                .iter()
                .zip(before)
                .map(|(after, before)| after.saturating_sub(*before))
                .collect::<Vec<_>>();
            let wear = self.sum(&added, |good| u128::from(good.clothing_person_days) * 10);
            if wear == 0 {
                continue;
            }
            crafts.push(Craft {
                candidate: Candidate {
                    index: *index,
                    terrain: None,
                    output: Vec::new(),
                    removed: Vec::new(),
                    accompanies: Vec::new(),
                    cut: None,
                    burnt: None,
                    keeps: None,
                    crew: Crew {
                        hands: vec![hands],
                        without: Vec::new(),
                    },
                },
                wear,
                value: self.sum(&added, |good| u128::from(good.base_price)),
            });
        }
        Ok(crafts)
    }
}
