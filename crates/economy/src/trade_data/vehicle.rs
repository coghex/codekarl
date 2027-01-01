//! What a vehicle is made of, and the living animals that pull it (CK-882).

use std::collections::BTreeMap;

use super::{Job, JobKind, PlaceTrade, VehicleKind, good_index};
use crate::{
    DataError, PlaceState, Rules,
    herd_condition::{Conditions, Group, HerdTransfer},
    largest_remainder, missing_data,
};

/// The share of each build line that comes back when a vehicle is taken apart, in percent.
const RECOVERED_PCT: u64 = 75;

/// What was built into a vehicle: for each line of its kind, in their order, the goods and their units.
pub type BuildParts = Vec<Vec<(u32, u64)>>;

/// A vehicle in the game (T7, T14): a kind, the pop that owns it and whether it is free. It lasts and is never bought or sold.
///
/// This row is the only record of its team, also while the vehicle is away. Then only its expedition may change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vehicle {
    /// The vehicle's number.
    pub number: u64,
    /// Its kind, an index into the rules' vehicles.
    pub kind: u32,
    /// The owning pop's slot in the place.
    pub pop: u32,
    /// Whether it is free for a job. One that a trade job has reserved or that is away on a trip is not (part C).
    pub free: bool,
    /// What is built into it.
    pub parts: BuildParts,
    /// Whether it was given complete, so that nobody spent its parts or animals.
    pub gift: bool,
    /// The living animals that pull it, by herd species.
    pub animals: Vec<u64>,
    /// Their fleece, by species.
    pub fleece: BTreeMap<String, u64>,
    /// How they stand, by species.
    pub conditions: Conditions,
}

impl VehicleKind {
    /// The animals that pull it, by herd species.
    #[must_use]
    pub fn team(&self, rules: &Rules) -> Vec<u64> {
        let heads = |species: &crate::HerdSpecies| {
            let animals = self.animals.iter();
            let same = animals.filter(|animal| animal.species == species.animal);
            same.fold(0, |sum: u64, animal| sum.saturating_add(animal.count))
        };
        rules.herd_species.iter().map(heads).collect()
    }

    /// Whether a vehicle of this kind can be made of these parts. A line of a category has no unit that it could do without.
    #[must_use]
    pub fn can_be_made_of(&self, rules: &Rules, parts: &BuildParts) -> bool {
        self.inputs.len() == parts.len()
            && self.inputs.iter().zip(parts).all(|(input, line)| {
                let goods = line
                    .iter()
                    .map(|&(good, units)| Some((rules.goods.get(good as usize)?, units)));
                let Some(goods) = goods.collect::<Option<Vec<_>>>() else {
                    return false;
                };
                let once = line.windows(2).all(|pair| pair[0].0 < pair[1].0);
                once && match (&input.category, &input.good) {
                    (Some(category), _) => {
                        let gives = |good: &crate::Good, units: u64| {
                            good.category_supplied(category, units.into())
                        };
                        let supplied = goods.iter().fold(0_u128, |sum, (good, units)| {
                            sum.saturating_add(gives(good, *units))
                        });
                        let needed = u128::from(input.amount) * 1000;
                        let spare = supplied.checked_sub(needed);
                        spare.is_some_and(|spare| {
                            let mut goods = goods.iter();
                            goods.all(|(good, units)| *units > 0 && gives(good, 1) > spare)
                        })
                    }
                    (None, Some(id)) => {
                        matches!(&goods[..], [(good, units)] if good.id == *id && *units == input.amount)
                    }
                    (None, None) => false,
                }
            })
    }

    /// What a vehicle of this kind that is given counts as made of: of each category the good with the least base price for the line that
    /// `here` says there is at the place, equal ones in the goods' order, or else the one that the data name.
    fn gift_parts(
        &self,
        rules: &Rules,
        here: impl Fn(usize) -> bool,
    ) -> Result<BuildParts, DataError> {
        let none = || missing_data(format!("vehicles.{}", self.id), "nothing supplies an input");
        let of_line = |input: &super::VehicleInput| {
            let (good, units) = match (&input.category, &input.good) {
                (Some(category), _) => {
                    let units = |good: usize| {
                        let good: &crate::Good = &rules.goods[good];
                        good.units_for_category(category, input.amount)
                    };
                    let local = (0..rules.goods.len()).filter(|&good| here(good));
                    let priced = local.filter_map(|good| {
                        let units = units(good)?;
                        let base = u128::from(rules.goods[good].base_price);
                        Some((units.saturating_mul(base), good, units))
                    });
                    let named = || {
                        let good = rules.good_index_by_id(input.default.as_ref()?)?;
                        Some((good, units(good)?))
                    };
                    let least = priced.min().map(|(_, good, units)| (good, units));
                    least.or_else(named).ok_or_else(none)?
                }
                (None, Some(good)) => (good_index(rules, good)?, input.amount.into()),
                (None, None) => return Err(none()),
            };
            let units = u64::try_from(units).map_err(|_| none())?;
            Ok(vec![(super::convert(good), units)])
        };
        self.inputs.iter().map(of_line).collect()
    }
}

/// The units of each good in these parts.
#[must_use]
pub fn units_of(rules: &Rules, parts: &BuildParts) -> Option<Vec<u64>> {
    let mut goods = vec![0_u64; rules.goods.len()];
    for &(good, units) in parts.iter().flatten() {
        let sum = goods.get_mut(good as usize)?;
        *sum = sum.checked_add(units)?;
    }
    Some(goods)
}

/// What comes back of these parts when they are taken apart, by good: three quarters of each line, rounded down, and at least one unit.
///
/// # Errors
/// Returns an error for parts that the rules do not know.
pub(crate) fn recovered(rules: &Rules, parts: &BuildParts) -> Result<Vec<u64>, DataError> {
    let fail = || missing_data("trade.vehicles.parts".into(), "these parts cannot be");
    let mut goods = vec![0_u64; rules.goods.len()];
    for line in parts {
        let units = line.iter().map(|&(_, units)| units).collect::<Vec<_>>();
        let all = units
            .iter()
            .try_fold(0_u64, |sum, units| sum.checked_add(*units));
        let all = u128::from(all.ok_or_else(fail)?);
        if all == 0 {
            continue;
        }
        let back = (all * u128::from(RECOVERED_PCT) / 100).max(1);
        let back = u64::try_from(back).map_err(|_| fail())?;
        let back = largest_remainder(back, &units).map_err(|_| fail())?;
        for (&(good, _), back) in line.iter().zip(back) {
            let sum = goods.get_mut(good as usize).ok_or_else(fail)?;
            *sum = sum.checked_add(back).ok_or_else(fail)?;
        }
    }
    Ok(goods)
}

impl Vehicle {
    /// A vehicle that is given, free and complete, its team in full condition. `here` says whether there is a good at the place.
    ///
    /// # Errors
    /// Returns an error for a kind that does not exist or that nothing can be built into.
    pub fn given(
        rules: &Rules,
        (number, kind, pop): (u64, usize, usize),
        here: impl Fn(usize) -> bool,
    ) -> Result<Self, DataError> {
        let definition = rules
            .vehicles
            .get(kind)
            .ok_or_else(|| missing_data("trade.vehicles".into(), "the kind does not exist"))?;
        let animals = definition.team(rules);
        let mut conditions = Conditions::default();
        for (species, heads) in animals.iter().enumerate() {
            if *heads > 0 {
                conditions.begin(species);
            }
        }
        Ok(Self {
            number,
            kind: super::convert(kind),
            pop: super::convert(pop),
            free: true,
            parts: definition.gift_parts(rules, here)?,
            gift: true,
            animals,
            fleece: BTreeMap::new(),
            conditions,
        })
    }

    /// The animals of a species that pull it.
    pub fn herd<'a>(&'a mut self, rules: &'a Rules, species: usize) -> Group<'a> {
        Group {
            species,
            name: &rules.herd_species[species].animal,
            heads: &mut self.animals[species],
            fleece: &mut self.fleece,
            conditions: &mut self.conditions,
        }
    }

    /// The animals that its team lacks, by herd species.
    #[must_use]
    pub fn missing(&self, rules: &Rules) -> Vec<u64> {
        let team = rules.vehicles[self.kind as usize].team(rules);
        let there = self.animals.iter().chain(std::iter::repeat(&0));
        let lacks = |(all, there): (u64, &u64)| all.saturating_sub(*there);
        team.into_iter().zip(there).map(lacks).collect()
    }

    /// Whether its team has all its animals.
    #[must_use]
    pub fn complete(&self, rules: &Rules) -> bool {
        rules.vehicles[self.kind as usize].animals.is_empty()
            || self.missing(rules).iter().all(|heads| *heads == 0)
    }

    /// What its parts give back, by good, when it is taken apart.
    #[must_use]
    pub fn gives_back(&self, rules: &Rules) -> Vec<u64> {
        recovered(rules, &self.parts).unwrap_or_default()
    }

    /// Take the whole team out, by herd species.
    ///
    /// # Errors
    /// Returns an error when their fleece is impossible.
    pub(crate) fn take_team(&mut self, rules: &Rules) -> Result<Vec<HerdTransfer>, DataError> {
        (0..self.animals.len())
            .map(|species| {
                let heads = self.animals[species];
                self.herd(rules, species).take(heads)
            })
            .collect()
    }

    /// It is back from a trip on which its team was not fed as those at home were.
    pub fn back_home(&mut self) {
        for (species, heads) in self.animals.iter().enumerate() {
            if *heads > 0 {
                let condition = self.conditions.of(species);
                let new_here = crate::herd_condition::Condition {
                    new_here: true,
                    ..condition
                };
                self.conditions.set(species, new_here);
            }
        }
        self.free = true;
    }
}

impl Job {
    /// Whether its animals are to pull a vehicle: those of a build, and those that replace lost ones.
    #[must_use]
    pub fn for_harness(&self) -> bool {
        self.given_up.is_none()
            && matches!(self.kind, JobKind::Build { .. } | JobKind::Replace { .. })
    }
}

impl PlaceTrade {
    /// Which of the vehicles are at home: those that are free, and those that wait for a trip that a job prepares. The others are away,
    /// also while a market has taken their trips out of the list.
    #[must_use]
    pub fn at_home(&self) -> Vec<bool> {
        let waiting = self.jobs.iter().filter(|job| job.given_up.is_none());
        let reserved = waiting
            .filter_map(|job| match &job.kind {
                JobKind::Trade { plan } => Some(&plan.vehicles),
                _ => None,
            })
            .flatten()
            .collect::<std::collections::BTreeSet<_>>();
        let home = |vehicle: &Vehicle| vehicle.free || reserved.contains(&vehicle.number);
        self.vehicles.iter().map(home).collect()
    }
}

/// Whether there is any of a good at a place, in its buildings or its homes.
#[inline]
pub fn is_here(place: &PlaceState, good: usize) -> bool {
    let some = |stock: &[u64]| stock.get(good).is_some_and(|units| *units > 0);
    place.buildings.iter().any(|building| some(&building.stock))
        || place.pops.iter().any(|pop| some(&pop.stock))
}

/// A vehicle's price once: its inputs and its animal at home prices, with no wages (the opening's ranking, r141). No animal is chosen
/// for it yet, so it counts as a healthy one.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn vehicle_price(rules: &Rules, place: &PlaceState, kind: usize) -> Result<i128, DataError> {
    let price = |good: usize| u128::from(place.prices_milli[good]);
    let definition = &rules.vehicles[kind];
    let mut cost = 0_i128;
    for input in &definition.inputs {
        let (good, units) = match (&input.category, &input.good) {
            (Some(category), _) => {
                let mut best: Option<(u128, usize, u128)> = None;
                for (index, item) in rules.goods.iter().enumerate() {
                    let Some(units) = item.units_for_category(category, input.amount) else {
                        continue;
                    };
                    let value = units.saturating_mul(price(index));
                    if best.is_none_or(|(least, _, _)| value < least) {
                        best = Some((value, index, units));
                    }
                }
                let Some((_, index, units)) = best else {
                    return Ok(i128::MAX);
                };
                (index, units)
            }
            (None, Some(good)) => (good_index(rules, good)?, u128::from(input.amount)),
            (None, None) => return Ok(i128::MAX),
        };
        cost = cost
            .saturating_add(i128::try_from(units.saturating_mul(price(good))).unwrap_or(i128::MAX));
    }
    for animal in &definition.animals {
        let good = good_index(rules, &animal.species)?;
        cost = cost.saturating_add(
            i128::try_from(u128::from(animal.count).saturating_mul(price(good)))
                .unwrap_or(i128::MAX),
        );
    }
    Ok(cost)
}

#[cfg(test)]
#[path = "vehicle_tests.rs"]
mod tests;
