//! Stored feed for the animals that grazing leaves hungry (CK-887).
//!
//! After the day's grass each group may eat straw and husks, then hay, and last the oats that no home needs for its people. Only stock that
//! is free for any use is offered, and only as it lies in the stores when the animals are fed. What is opened and not eaten stays as feed
//! where it lies.

use std::collections::BTreeMap;

use ck_sim::{Canonical, CanonicalError, Reader};
use serde::Deserialize;

use crate::{
    DataError, Rules, missing_data,
    spoilage::{self, Ages},
};

mod grain;
mod offer;
pub(crate) mod ration;
mod stores;
#[cfg(test)]
pub(crate) mod tests;

pub use offer::{Eater, Home};
use ration::Worth;
pub(crate) use stores::{Reserved, live_free, take_free};
pub use stores::{Used, any, reserve};

/// The class of the goods that animals eat.
const CLASS: &str = "animal_feed";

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

fn fail() -> DataError {
    missing_data("herds.stored_feed".into(), "invalid stored feed")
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

/// The ticks in a whole unit of a good.
fn unit_ticks(rules: &Rules, good: usize) -> Result<u64, DataError> {
    let ticks = u128::from(rules.goods[good].weight_g) * ration::TICKS_PER_G;
    u64::try_from(ticks).map_err(|_| fail())
}

/// The most whole units of a good that a home may have open. No load is larger, and what people bring to a new home comes nowhere near it.
const MOST_UNITS: u64 = crate::trade_data::expedition::MOST_UNITS;

/// Whose feed lies open in a building.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Holder {
    /// What a pop has opened of its units in the joint stock of the building's owners.
    Share(u32),
    /// What a pop has opened of its account in a storehouse.
    Account(u32),
}

impl Holder {
    fn pop(self) -> u32 {
        match self {
            Self::Share(pop) | Self::Account(pop) => pop,
        }
    }
}

/// The opened feed in a building by whose it is.
pub type OpenHere = BTreeMap<Holder, OpenFeed>;

/// Feed in ticks with the loss that is still under one tick, as [`Ages`] count it.
#[derive(Clone, Copy, Debug, Default)]
struct Mass {
    ticks: u64,
    age: u128,
}

impl Mass {
    /// Takes a part of it away, with as much of its age.
    fn take(&mut self, ticks: u128) -> Option<Self> {
        let ticks = u64::try_from(ticks).ok()?;
        let age = spoilage::moved_remainder(self.ticks, self.age, ticks)?;
        self.ticks = self.ticks.checked_sub(ticks)?;
        self.age = self.age.checked_sub(age)?;
        Some(Self { ticks, age })
    }
}

/// Feed that has been opened in one holding, by good. Animals may still eat it, and it is good for nothing else. A feeding leaves less than
/// one unit of each. People who move in may add theirs to what their new home has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenFeed {
    ticks: BTreeMap<u32, u64>,
    /// The loss that is still under one tick.
    ages: Ages,
}

impl OpenFeed {
    /// Whether nothing is open.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ticks.is_empty()
    }

    fn of(&self, good: usize) -> u64 {
        let key = u32::try_from(good).ok();
        key.and_then(|key| self.ticks.get(&key))
            .copied()
            .unwrap_or(0)
    }

    /// What is open of each good, in whole grams, rounded down.
    pub fn grams(&self) -> impl Iterator<Item = (u32, u64)> + '_ {
        let grams = |ticks: u64| ticks / u64::try_from(ration::TICKS_PER_G).unwrap_or(u64::MAX);
        self.ticks
            .iter()
            .map(move |(&good, &ticks)| (good, grams(ticks)))
    }

    /// Take feed of a good out, with as much of its age.
    fn take(&mut self, good: usize, ticks: u128) -> Option<Mass> {
        let key = u32::try_from(good).ok()?;
        let mut mass = Mass {
            ticks: self.of(good),
            age: self.ages.get(key),
        };
        let taken = mass.take(ticks)?;
        self.set(key, mass.ticks, mass.age);
        Some(taken)
    }

    /// Put feed of a good with what is open.
    fn add(&mut self, good: usize, more: Mass) -> Option<()> {
        let key = u32::try_from(good).ok()?;
        let ticks = self.of(good).checked_add(more.ticks)?;
        let age = self.ages.get(key).checked_add(more.age)?;
        self.set(key, ticks, age);
        Some(())
    }

    pub(crate) fn set(&mut self, good: u32, ticks: u64, age: u128) {
        if ticks == 0 {
            self.ticks.remove(&good);
            self.ages.set(good, 0);
        } else {
            self.ticks.insert(good, ticks);
            self.ages.set(good, age);
        }
    }

    /// Hand over the part of each good that `people` of `size` have in `theirs`, rounded down, as far as it is still here and finds `room`, in
    /// millilitres.
    fn give(
        &mut self,
        rules: &Rules,
        to: &mut Self,
        theirs: &mut Self,
        (people, size): (u64, u64),
        room: &mut u128,
    ) -> Result<(), DataError> {
        for (good, all) in theirs.ticks.clone() {
            let index = usize::try_from(good).map_err(|_| fail())?;
            let item = rules.goods.get(index).ok_or_else(fail)?;
            let (unit, there) = (unit_ticks(rules, index)?, to.of(index));
            let part = u128::from(all) * u128::from(people) / u128::from(size);
            let most = u128::from(unit) * u128::from(MOST_UNITS);
            let mut most = most.saturating_sub(there.into());
            let bulk = |ticks: u128| (ticks * u128::from(item.volume_ml)).div_ceil(unit.into());
            let indoors = !item.stacked_outside && item.volume_ml > 0;
            if indoors {
                let fits = (bulk(there.into()) + *room) * u128::from(unit);
                let fits = fits / u128::from(item.volume_ml);
                most = most.min(fits.saturating_sub(there.into()));
            }
            let part = part.min(self.of(index).into()).min(most);
            let part = self.take(index, part).ok_or_else(fail)?;
            if indoors {
                let more = bulk(u128::from(there) + u128::from(part.ticks)) - bulk(there.into());
                *room = room.checked_sub(more).ok_or_else(fail)?;
            }
            theirs.set(good, all - part.ticks, 0);
            to.add(index, part).ok_or_else(fail)?;
        }
        Ok(())
    }

    /// The loss of one day, by the daily loss of each good in millionths.
    ///
    /// # Errors
    /// Returns an error for a good without a valid loss or an overflow.
    pub fn spoil(
        &mut self,
        rate: impl Fn(usize) -> Result<u32, DataError>,
    ) -> Result<(), DataError> {
        for (good, ticks) in std::mem::take(&mut self.ticks) {
            let rate = rate(usize::try_from(good).map_err(|_| fail())?)?;
            let (lost, age) =
                spoilage::daily_loss(ticks, self.ages.get(good), rate).ok_or_else(fail)?;
            self.set(good, ticks - lost, age);
        }
        Ok(())
    }

    /// The room that it takes, in whole millilitres, rounded up for each good. What stands outside takes none.
    pub(crate) fn volume_ml(&self, rules: &Rules) -> Result<u128, DataError> {
        self.ticks.iter().try_fold(0_u128, |sum, (&good, &ticks)| {
            let item = rules.goods.get(good as usize).ok_or_else(fail)?;
            if item.stacked_outside {
                return Ok(sum);
            }
            let unit = u128::from(unit_ticks(rules, good as usize)?);
            let room = (u128::from(ticks) * u128::from(item.volume_ml)).div_ceil(unit);
            Ok(sum + room)
        })
    }

    /// Whether it is feed under these rules, with no more of a good than `most` allows for the ticks of its unit.
    fn valid(&self, rules: &Rules, most: impl Fn(u64) -> Option<u64>) -> bool {
        let sound = |(&key, &ticks): (&u32, &u64)| {
            let good = key as usize;
            let item = rules.goods.get(good);
            let feed = item.is_some_and(|item| item.tags.iter().any(|tag| tag == CLASS));
            let most = unit_ticks(rules, good).ok().and_then(&most);
            feed && ticks > 0
                && most.is_some_and(|most| ticks <= most)
                && self.ages.get(key) <= (u128::from(ticks) + 1) * spoilage::SCALE
        };
        self.ticks.iter().all(sound) && self.ages.goods().all(|good| self.ticks.contains_key(&good))
    }

    /// Whether a home can have it open: of each good no more than `MOST_UNITS` units in all.
    pub(crate) fn valid_at_home(&self, rules: &Rules) -> bool {
        self.valid(rules, |unit| unit.checked_mul(MOST_UNITS))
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

/// Opened feed follows the people who move, as opened food does: `people` of the `size` in the home `from` take their part of `theirs`,
/// what the home had open before anybody left, and of what lies open in its accounts into the home `to`. What they take is taken off
/// `theirs`. What the new home has no room for stays, as whole goods do. This goes before the whole goods, which find only the room that it
/// leaves. A home's part of what its buildings have open stays there, as its part of their stock does.
pub(crate) fn follow(
    rules: &Rules,
    places: &mut [crate::PlaceState],
    [from, to]: [(usize, usize); 2],
    theirs: &mut OpenFeed,
    people: u64,
    size: u64,
) -> Result<(), DataError> {
    if size == 0 {
        return Err(fail());
    }
    let key = Holder::Account(u32::try_from(from.1).map_err(|_| fail())?);
    let old = &places[from.0];
    let in_account = |building: &crate::BuildingState| {
        let open = &building.recipe_state.open_feed;
        open.contains_key(&key)
    };
    if old.pops[from.1].consumption.open_feed.is_empty() && !old.buildings.iter().any(in_account) {
        return Ok(());
    }
    let home = &places[to.0].pops[to.1];
    let mut room = crate::HomeSize::of(rules, home)?.free_ml(rules, &home.stock)?;
    let mut new = home.consumption.open_feed.clone();
    let old = &mut places[from.0].pops[from.1].consumption.open_feed;
    old.give(rules, &mut new, theirs, (people, size), &mut room)?;
    for building in &mut places[from.0].buildings {
        let open = &mut building.recipe_state.open_feed;
        if let Some(feed) = open.get_mut(&key) {
            let mut all = feed.clone();
            feed.give(rules, &mut new, &mut all, (people, size), &mut room)?;
            open.retain(|_, feed| !feed.is_empty());
        }
    }
    places[to.0].pops[to.1].consumption.open_feed = new;
    Ok(())
}

/// Whether a pop has opened feed in a building, of its account or as an owner.
pub(crate) fn has_open(building: &crate::BuildingState, pop: usize) -> bool {
    let mut open = building.recipe_state.open_feed.keys();
    open.any(|holder| holder.pop() as usize == pop)
}

/// What a pop with nobody left had open is lost. It had been opened, and so was no stock any more.
pub(crate) fn throw_away(place: &mut crate::PlaceState, pop: usize) {
    if let Some(pop) = place.pops.get_mut(pop) {
        pop.consumption.open_feed = OpenFeed::default();
    }
    for building in &mut place.buildings {
        let open = &mut building.recipe_state.open_feed;
        open.retain(|holder, _| holder.pop() as usize != pop);
    }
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

/// The whole units that were opened this noon for animals out of each owner's part of a building's joint stock, by good and owner. Whoever
/// divides what is left among the owners again on the same noon divides it with this, and then takes it off those who had it.
pub(crate) type FedUnits = BTreeMap<u32, BTreeMap<u32, u64>>;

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

impl Canonical for Holder {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        matches!(self, Self::Account(_)).encode(out)?;
        self.pop().encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let account = bool::decode(input)?;
        let pop = u32::decode(input)?;
        Ok(if account {
            Self::Account(pop)
        } else {
            Self::Share(pop)
        })
    }
}

impl Canonical for OpenFeed {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.ticks.encode(out)?;
        self.ages.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            ticks: BTreeMap::decode(input)?,
            ages: Ages::decode(input)?,
        })
    }
}
