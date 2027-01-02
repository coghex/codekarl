//! Stored feed for the animals that grazing leaves hungry (CK-887).
//!
//! After the day's grass each group may eat straw and husks, then hay, and last the oats that no home needs for its people. Only stock that
//! is free for any use is offered, and only as it lies in the stores when the animals are fed. What is opened and not eaten stays as feed
//! where it lies.

use std::collections::BTreeMap;

#[cfg(test)]
use ck_sim::Canonical;
use serde::Deserialize;

use crate::{DataError, Rules, missing_data};

mod grain;
mod offer;
pub(crate) mod ration;
mod stores;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use crate::ledger_ops::open_feed::follow;
pub(crate) use crate::ledger_ops::open_feed::has_open;
pub(crate) use crate::ledger_ops::open_feed::throw_away;
use crate::state_records::herds::CLASS;
pub(crate) use crate::state_records::herds::FedUnits;
pub use crate::state_records::herds::Holder;
#[cfg(test)]
use crate::state_records::herds::MOST_UNITS;
use crate::state_records::herds::Mass;
pub use crate::state_records::herds::OpenFeed;
pub use crate::state_records::herds::OpenHere;
use crate::state_records::herds::fail;
use crate::state_records::herds::unit_ticks;
pub use offer::{Eater, Home};
use ration::Worth;
pub(crate) use stores::{Reserved, live_free, take_free};
pub use stores::{Used, any, reserve};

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
struct Ration {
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
    pub(crate) fn table(&self, rules: &Rules) -> Result<Option<Table>, DataError> {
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
pub(crate) struct Table {
    steps: Vec<Vec<usize>>,
    /// The units that each species needs a day, and the worth of each feed to it.
    species: Vec<(u32, BTreeMap<usize, Worth>)>,
}

impl Table {
    /// The feeds in the order in which they are offered.
    fn goods(&self) -> impl Iterator<Item = usize> + '_ {
        self.steps.iter().flatten().copied()
    }
}

/// A day's loss of the opened feed of a building, whoever it belongs to.
///
/// # Errors
/// Returns an error for a good without a valid loss or an overflow.
pub fn spoil_all(
    feeds: &mut OpenHere,
    rate: impl Fn(usize) -> Result<u32, DataError>,
) -> Result<(), DataError> {
    for feed in feeds.values_mut() {
        feed.spoil(&rate)?;
    }
    feeds.retain(|_, feed| !feed.is_empty());
    Ok(())
}

/// Whether the opened feed of a building can have been left by feedings at a place with `pops` homes: less than a unit of each good, of an
/// owner or in an account of a storehouse.
pub(crate) fn valid_in(rules: &Rules, pops: usize, building: &crate::BuildingState) -> bool {
    let accounts = building.storehouse_accounts.as_ref();
    let accounts = accounts.map_or(0, |accounts| accounts.pops.len());
    building
        .recipe_state
        .open_feed
        .iter()
        .all(|(holder, feed)| {
            let here = match holder {
                Holder::Share(_) => pops,
                Holder::Account(_) => accounts.min(pops),
            };
            (holder.pop() as usize) < here
                && !feed.is_empty()
                && feed.valid(rules, |unit| unit.checked_sub(1))
        })
}

/// What each owner of a building has of `free` units of a good there, by their `shares`. What animals ate this noon comes off the part of
/// their owner alone.
///
/// # Errors
/// Names what does not fit.
pub fn parts_of(
    building: &crate::BuildingState,
    good: usize,
    free: u128,
    shares: &[u64],
) -> Result<Vec<u128>, &'static str> {
    let fed = &building.recipe_state.fed_units;
    let fed = u32::try_from(good).ok().and_then(|good| fed.get(&good));
    left_of(fed, free, shares)
}

/// What the owners of a building have left of `free` units of a good, divided by their `shares` as if no animal had eaten of it.
pub(crate) fn left_of(
    fed: Option<&BTreeMap<u32, u64>>,
    free: u128,
    shares: &[u64],
) -> Result<Vec<u128>, &'static str> {
    let Some(fed) = fed else {
        return crate::ownership_shares::wide_shares(free, shares);
    };
    let all = fed.values().map(|&units| u128::from(units)).sum::<u128>() + free;
    let mut parts = crate::ownership_shares::wide_shares(all, shares)?;
    let mut lack = 0;
    for (&pop, &units) in fed {
        let part = parts.get_mut(pop as usize).ok_or("unknown owner")?;
        lack += u128::from(units).saturating_sub(*part);
        *part = part.saturating_sub(units.into());
    }
    // Where less is free than when the animals were fed, what an owner had too much of comes out of the largest parts.
    while lack > 0 {
        let most = parts.iter_mut().max().filter(|part| **part > 0);
        let most = most.ok_or("more was fed than there was")?;
        let units = lack.min(*most);
        *most -= units;
        lack -= units;
    }
    Ok(parts)
}

/// The noon is over: the next day divides what there is anew.
pub fn forget(place: &mut crate::PlaceState) {
    for building in &mut place.buildings {
        building.recipe_state.fed_units.clear();
    }
}
