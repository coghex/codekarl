//! What the rules say of animals: their kinds, the room for them, their feed and their manure.

use crate::construction_rules::BuildingType;
use crate::core_errors::DataError;
use crate::method_rules::MANURE;
use crate::rules_data::{Rules, missing_data};
use crate::state_records::herds::{CLASS, fail};
use serde::Deserialize;
use std::collections::BTreeMap;

/// One good received for each slaughtered animal.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HerdYield {
    /// Good identifier.
    pub good: String,
    /// Whole units per head.
    pub units: u64,
}

/// A recurring herd product, with one of season or month.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HerdProduct {
    /// Good identifier.
    pub good: String,
    /// Thousandths of a unit per head per year.
    pub amount_milli: Option<u64>,
    /// Seasonal share table.
    pub season: Option<String>,
    /// Month of payment, when not seasonal.
    pub month: Option<u8>,
}

/// Rules for a species, in display and ledger order.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HerdSpecies {
    /// Species head supported by one herder.
    #[serde(default)]
    pub head_per_herder: u64,
    /// Butcher capacity consumed per slaughtered head.
    #[serde(default)]
    pub carcass_units: u64,
    /// Months in which this species' fleece may be shorn; empty for no fleece.
    #[serde(default)]
    pub shearing_months: Vec<u8>,
    /// Live animal good.
    pub animal: String,
    /// Births per thousand per year.
    pub births_pm_year: u64,
    /// Deaths per thousand per year.
    pub deaths_pm_year: u64,
    /// Emergency slaughter priority, lowest first.
    pub emergency_order: u32,
    /// Slaughter outputs in payout order.
    pub yields: Vec<HerdYield>,
    /// Recurring products in authored order.
    #[serde(default)]
    pub products: Vec<HerdProduct>,
    /// Dry bundles of manure that herders gather from one live head in a year (CK-739).
    #[serde(default)]
    pub manure_bundles_year: Option<u64>,
}

/// Capacity per farming level.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct HerdCapacity {
    /// Maximum head per level.
    pub maximum: u64,
}

/// Herds do not supply goods automatically; recipes produce their products.
#[must_use]
pub fn herd_supplies(_rules: &Rules, _building: &BuildingType, _good_id: &str) -> bool {
    false
}

/// The herd species each good is the live animal of (CK-430), by good index: a species' animal is a good of the same id.
#[must_use]
pub fn live_species(rules: &Rules) -> Vec<Option<usize>> {
    rules
        .goods
        .iter()
        .map(|good| {
            rules
                .herd_species
                .iter()
                .position(|species| species.animal == good.id)
        })
        .collect()
}

/// A herd's standard level (r163): its maximum times the standard per-mille, rounded down.
///
/// # Panics
/// Panics if the standard share is above the whole.
#[inline]
#[must_use]
pub fn herd_standard_level(rules: &Rules, maximum: u64) -> u64 {
    u64::try_from(u128::from(maximum) * u128::from(rules.herd_standard_pm) / 1000)
        .expect("a share of a u64 fits a u64")
}

/// What one good is to one species.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Worth {
    /// The useful units in a kilogram.
    pub units_per_kg: u32,
    /// The most of a full day's need that it may cover, in hundredths.
    pub most_pct: u8,
}

/// What the goods of the class `animal_feed` are to each species. Empty where no animal eats from the stores.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AnimalFeed {
    /// The feeds in the order in which they are offered. Those of one step are offered together and share the limit of the first of them.
    steps: Vec<Vec<String>>,
    species: BTreeMap<String, Ration>,
}

/// What one animal of a species needs, and what each feed gives it.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Ration {
    units_per_day: u32,
    feeds: BTreeMap<String, Worth>,
}

impl AnimalFeed {
    /// Checks that every species has a positive need and a row for each good of the class, that a feed gives something exactly where it may
    /// be eaten, and that no feed of a step may cover more than the first.
    pub(crate) fn validate(&self, rules: &Rules) -> Result<(), DataError> {
        if *self == Self::default() {
            return Ok(());
        }
        let refuse = |path: &str, problem: &str| {
            let path = format!("animal_feed.{path}");
            Err(missing_data(path, problem))
        };
        let mut offered = self.steps.iter().flatten().collect::<Vec<_>>();
        offered.sort_unstable();
        let goods = rules.goods.iter();
        let goods = goods.filter(|good| good.tags.iter().any(|tag| tag == CLASS));
        let mut feeds = goods.map(|good| &good.id).collect::<Vec<_>>();
        feeds.sort_unstable();
        if offered != feeds || self.steps.iter().any(Vec::is_empty) {
            return refuse("steps", "the steps do not name each good of the class once");
        }
        let weightless = |id: &&String| {
            let good = rules.goods.iter().find(|good| good.id == **id);
            good.is_none_or(|good| good.weight_g == 0)
        };
        if feeds.iter().any(weightless) {
            return refuse("steps", "a feed has no weight");
        }
        let kept = &rules.herd_species;
        if let Some(id) = self.species.keys().find(|id| {
            let id = id.as_str();
            !kept.iter().any(|species| species.animal == id)
        }) {
            return refuse(&format!("species.{id}"), "unknown herd species");
        }
        for species in kept {
            let path = format!("species.{}", species.animal);
            let Some(ration) = self.species.get(&species.animal) else {
                return refuse(&path, "value is missing");
            };
            if ration.units_per_day == 0 {
                return refuse(&path, "an animal needs feed every day");
            }
            if !ration.feeds.keys().eq(feeds.iter().copied()) {
                return refuse(&path, "must have a row for each good of the class");
            }
            for worth in ration.feeds.values() {
                if worth.most_pct > 100 || (worth.units_per_kg == 0) != (worth.most_pct == 0) {
                    return refuse(
                        &path,
                        "a feed has a limit without a worth, or none with one",
                    );
                }
            }
            for step in &self.steps {
                let most = |id: &String| ration.feeds[id].most_pct;
                if step.iter().any(|id| most(id) > most(&step[0])) {
                    return refuse(&path, "a feed may cover more than the first of its step");
                }
            }
        }
        Ok(())
    }

    /// The same by the numbers of the rules, or nothing where no animal eats from the stores.
    ///
    /// # Errors
    /// Returns an error for a state that does not fit the rules, or if an amount does not fit.
    pub fn table(&self, rules: &Rules) -> Result<Option<Table>, DataError> {
        if self.steps.is_empty() {
            return Ok(None);
        }
        let index = |id: &String| rules.good_index_by_id(id).ok_or_else(fail);
        let steps = self
            .steps
            .iter()
            .map(|step| step.iter().map(index).collect());
        let species = rules.herd_species.iter().map(|species| {
            let ration = self.species.get(&species.animal).ok_or_else(fail)?;
            let worth = ration.feeds.iter();
            let worth = worth.map(|(id, worth)| Ok((index(id)?, *worth)));
            Ok((
                ration.units_per_day,
                worth.collect::<Result<_, DataError>>()?,
            ))
        });
        Ok(Some(Table {
            steps: steps.collect::<Result<_, DataError>>()?,
            species: species.collect::<Result<_, DataError>>()?,
        }))
    }
}

/// The rations by the indexes of the goods and the species.
pub struct Table {
    /// The feeds of each step, in the order in which the steps are offered.
    pub steps: Vec<Vec<usize>>,
    /// The units that each species needs a day, and the worth of each feed to it.
    pub species: Vec<(u32, BTreeMap<usize, Worth>)>,
}

impl Table {
    /// The feeds in the order in which they are offered.
    pub fn goods(&self) -> impl Iterator<Item = usize> + '_ {
        self.steps.iter().flatten().copied()
    }
}

/// The good's index, or none where the rules have no manure.
#[must_use]
pub fn good(rules: &Rules) -> Option<usize> {
    rules.goods.iter().position(|good| good.id == MANURE)
}

/// Check the good and the rates against each other: all of them or none, and no second source of the good.
///
/// # Errors
/// Names the entry at fault and what is wrong with it.
pub fn validate(rules: &Rules) -> Result<(), (String, String)> {
    let Some(good) = good(rules) else {
        return match rules
            .herd_species
            .iter()
            .find(|species| species.manure_bundles_year.is_some())
        {
            Some(species) => Err((rate_entry(&species.animal), format!("no good {MANURE}"))),
            None => Ok(()),
        };
    };
    if rules.goods[good].category_supplied("fuel", 1) == 0 {
        return Err((
            format!("goods.{MANURE}.supplies"),
            "must supply fuel".into(),
        ));
    }
    for species in &rules.herd_species {
        if species.manure_bundles_year.is_none_or(|rate| rate == 0) {
            return Err((
                rate_entry(&species.animal),
                "must be a positive whole number".into(),
            ));
        }
    }
    match other_source(rules, MANURE) {
        Some(entry) => Err((entry, format!("a second source of {MANURE}"))),
        None => Ok(()),
    }
}

/// The first herd or method that makes a good, by its entry in the data.
pub(crate) fn other_source(rules: &Rules, good: &str) -> Option<String> {
    let herd = rules.herd_species.iter().find(|species| {
        species.animal == good
            || species.yields.iter().any(|item| item.good == good)
            || species.products.iter().any(|item| item.good == good)
    });
    if let Some(species) = herd {
        return Some(format!("herd_species.{}", species.animal));
    }
    for building in &rules.buildings {
        for method in &building.methods {
            let made = method.annual_output.contains_key(good)
                || method.byproducts.contains_key(good)
                || method
                    .weight_byproducts
                    .iter()
                    .any(|item| item.good == good)
                || method.recipes.iter().any(|recipe| {
                    recipe.outputs_milli.contains_key(good)
                        || recipe
                            .physical_byproducts
                            .iter()
                            .any(|item| item.output_good == good)
                });
            if made {
                return Some(format!("buildings.{}.methods.{}", building.id, method.id));
            }
        }
    }
    None
}

pub(crate) fn rate_entry(animal: &str) -> String {
    format!("herd_species.{animal}.manure_bundles_year")
}

#[cfg(test)]
#[path = "herd_rules_tests.rs"]
mod tests;
