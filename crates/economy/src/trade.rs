//! Trade, part B: vehicles and jobs (CK-431; trade spec section 6 with rules 11b.2, 11b.1 and 11c.1).
//!
//! A **vehicle** is a kind from the rules, the pop that owns it and whether it is free. A **job** is a temporary one-off building:
//! it has its own stockpile and its own animals, it wants goods the way a pop does, it hires hands when its goods are gathered, and
//! it ends in a vehicle for its trader (a build) or is given up when it was not started in time. This slice builds vehicles from a
//! given build order; deciding when to build is part D's, and the trips are part C's.
//!
//! The order of a game hour is the spec's (11c.1): at noon the economy's daily step first, with the jobs' take before the exchange
//! and the starts after it, before the day's eating; then, every hour, builds that are done complete, ready jobs start in their
//! numbers' order, expired jobs are given up and what a given-up job still holds goes back.

use std::collections::BTreeMap;

use ck_sim::{Canonical, CanonicalError, Date, GameTime, Reader, encode_length};
use serde::Deserialize;

use crate::expedition::{Expedition, Plan};
use crate::{
    BuildingState, DataError, EconomyState, PlaceState, Rules, building_market_sells, herd_levels,
    herd_maximums, herd_standard_level, missing_data, pop_market_holding, receive_pop,
    resolve_owner_shares, swap::wide_shares,
};

/// The hour of the day the economy's daily step runs.
pub(crate) const NOON: u8 = 12;

/// One thing a vehicle is built from: a category any of whose goods may supply it (the cheapest at the place is taken), or one good.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VehicleInput {
    /// The category, such as `wood` or `fabric`, where the input is not one good.
    #[serde(default)]
    pub category: Option<String>,
    /// The good, where the input is one good.
    #[serde(default)]
    pub good: Option<String>,
    /// Category units (as the goods' `supplies` count them) or whole units of the good.
    pub amount: u64,
}

#[cfg(test)]
mod estate_lock_tests {
    use super::*;

    #[test]
    fn job_collection_leaves_personal_and_account_estate_goods_in_place() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        place.pops[0].stock[oats] = 4;
        let house = crate::swap_tests::storehouse(&rules, &mut place);
        crate::swap_tests::account(&mut place, house, 0, oats, 3);
        crate::swap_tests::account(&mut place, house, 1, oats, 15);
        let mut book = crate::contracts::ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let mut goods = vec![0; rules.goods.len()];
        goods[oats] = 10;
        let animals = vec![0; rules.herd_species.len()];
        let prices = place.prices_milli.clone();
        assert_eq!(
            wage_goods_with_locks(&rules, &place, 0, 1, 1, &locks).unwrap(),
            None
        );
        assert!(pay_from_with_locks(&rules, &mut place, 0, oats, 1, &locks).is_err());
        let (held, _, _) = take(&rules, &mut place, &prices, 0, &goods, &animals, &locks).unwrap();
        assert_eq!(held[oats], 0);
        assert_eq!(place.pops[0].stock[oats], 4);
        assert_eq!(
            place.buildings[house]
                .storehouse_accounts
                .as_ref()
                .unwrap()
                .pops[0][oats],
            3
        );
        let (other, _, _) = take(&rules, &mut place, &prices, 1, &goods, &animals, &locks).unwrap();
        assert_eq!(other[oats], 10);
        assert_eq!(
            place.buildings[house]
                .storehouse_accounts
                .as_ref()
                .unwrap()
                .pops[1][oats],
            5
        );
        assert_eq!(place.buildings[house].stock[oats], 8);
    }

    #[test]
    fn job_collection_cannot_draw_another_owners_building_lock() {
        let rules = crate::fixtures::rules();
        let oats = crate::fixtures::good(&rules, "oats");
        let mut place = crate::fixtures::place(&rules, 2);
        place.pops[0].id = 42;
        place.pops[1].id = 99;
        let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
        crate::swap_tests::own(&mut place, farm, 0, 1);
        crate::swap_tests::own(&mut place, farm, 1, 1);
        place.buildings[farm].stock[oats] = 1_000_000;
        let mut book = crate::contracts::ContractBook::default();
        book.capture_estate(&place, 0).unwrap();
        let locks = crate::contracts::PlaceEstateLocks::snapshot(&place, &book).unwrap();
        let mut goods = vec![0; rules.goods.len()];
        goods[oats] = 1_000_000;
        let animals = vec![0; rules.herd_species.len()];
        let prices = place.prices_milli.clone();
        let (got, _, _) = take(&rules, &mut place, &prices, 1, &goods, &animals, &locks).unwrap();
        assert!(got[oats] > 0);
        assert!(got[oats] <= 500_000);
        assert!(place.buildings[farm].stock[oats] >= 500_000);
    }
}

/// A live animal a vehicle is built with and keeps (r139).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VehicleAnimal {
    /// The herd species, by its animal's good id.
    pub species: String,
    /// Head.
    pub count: u64,
}

/// What a stretch of 30 days' travel uses up (T23).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VehicleWear {
    /// The good used up.
    pub good: String,
    /// Whole units for each 30 days of travel.
    pub units: u64,
}

/// One kind of vehicle: a row of the spec's section 3.1, in the order the rules list them.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VehicleKind {
    /// Stable lower-case key.
    pub id: String,
    /// Hours the hands spend building it.
    pub build_hours: u32,
    /// Hands a build holds for those hours.
    pub hands: u64,
    /// The cultures that may build it; empty when anyone may (r47).
    #[serde(default)]
    pub cultures: Vec<String>,
    /// What it is built from.
    pub inputs: Vec<VehicleInput>,
    /// The animals it is built with, which are part of it from then on.
    #[serde(default)]
    pub animals: Vec<VehicleAnimal>,
    /// What it holds, in grams.
    pub carries_g: u64,
    /// What it holds, in millilitres.
    pub carries_ml: u64,
    /// What it takes up when carried, animal included, in grams; none for a vehicle nothing carries.
    #[serde(default)]
    pub carried_g: Option<u64>,
    /// What it takes up when carried, in millilitres.
    #[serde(default)]
    pub carried_ml: Option<u64>,
    /// Its full crew.
    pub crew_full: u64,
    /// The fewest people it moves with.
    pub crew_fewest: u64,
    /// Its pace on land in per-mille of walking pace; none for a vehicle that cannot move on land by itself.
    #[serde(default)]
    pub land_pace_pm: Option<u32>,
    /// The travel profile that moves it on water; none for a vehicle that is carried over water.
    #[serde(default)]
    pub water: Option<String>,
    /// What it uses up as it travels.
    pub wear: VehicleWear,
}

impl VehicleKind {
    /// Refuses a kind the economy cannot build or carry.
    pub(crate) fn validate(&self, rules: &Rules, file: &str) -> Result<(), DataError> {
        let refuse = |field: &str, problem: &str| DataError {
            file: file.to_owned(),
            entry: format!("vehicles.{}.{field}", self.id),
            problem: problem.to_owned(),
        };
        if self.id.is_empty() {
            return Err(refuse("id", "must not be empty"));
        }
        if self.build_hours == 0 || self.hands == 0 {
            return Err(refuse("build_hours", "a build needs hours and hands"));
        }
        if self.crew_fewest == 0 || self.crew_fewest > self.crew_full {
            return Err(refuse("crew_fewest", "must be from 1 to the full crew"));
        }
        if self.carried_g.is_some() != self.carried_ml.is_some() {
            return Err(refuse(
                "carried_g",
                "weight and space are both given or neither",
            ));
        }
        if self.land_pace_pm == Some(0) {
            return Err(refuse("land_pace_pm", "must be positive"));
        }
        if self.land_pace_pm.is_none() && self.water.is_none() && self.carried_g.is_none() {
            return Err(refuse(
                "land_pace_pm",
                "moves on no ground and cannot be carried",
            ));
        }
        if self.inputs.is_empty() {
            return Err(refuse("inputs", "a vehicle is built from something"));
        }
        for input in &self.inputs {
            let ok = match (&input.category, &input.good) {
                (Some(category), None) => rules
                    .goods
                    .iter()
                    .any(|good| good.units_for_category(category, 1).is_some()),
                (None, Some(good)) => rules.goods.iter().any(|item| item.id == *good),
                _ => false,
            };
            if !ok || input.amount == 0 {
                return Err(refuse(
                    "inputs",
                    "an input names one category or one good that exist, and an amount",
                ));
            }
        }
        for animal in &self.animals {
            if animal.count == 0
                || !rules
                    .herd_species
                    .iter()
                    .any(|species| species.animal == animal.species)
            {
                return Err(refuse("animals", "names an unknown species or no head"));
            }
        }
        if !rules.goods.iter().any(|good| good.id == self.wear.good) || self.wear.units == 0 {
            return Err(refuse("wear", "names an unknown good or no units"));
        }
        Ok(())
    }
}

/// How many vehicles, jobs and expeditions the economy has numbered so far; the next of each is one more. Numbers are the economy's, across
/// every place and trader, and are saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TradeCounters {
    /// Vehicles numbered.
    pub vehicles: u64,
    /// Jobs numbered.
    pub jobs: u64,
    /// Expeditions numbered (CK-432).
    pub expeditions: u64,
}

/// A vehicle in the game (T7, T14): a kind, the pop that owns it and whether it is free. It lasts and is never bought or sold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vehicle {
    /// The vehicle's number.
    pub number: u64,
    /// Its kind, an index into the rules' vehicles.
    pub kind: u32,
    /// The owning pop's slot in the place.
    pub pop: u32,
    /// Whether it is free for a job; one reserved by a trade job or away on a trip is not (part C).
    pub free: bool,
    /// The actual goods and animals used by the build; `None` for a vehicle given at the start.
    pub materials: Option<VehicleMaterials>,
}

/// What a build consumed, indexed by the rules' goods and herd species.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VehicleMaterials {
    /// Goods, in rules order.
    pub goods: Vec<u64>,
    /// Animals, in herd species order.
    pub animals: Vec<u64>,
}

fn valid_materials(rules: &Rules, kind: &VehicleKind, materials: &VehicleMaterials) -> bool {
    if materials.goods.len() != rules.goods.len()
        || materials.animals.len() != rules.herd_species.len()
    {
        return false;
    }
    let animals_match =
        rules
            .herd_species
            .iter()
            .zip(&materials.animals)
            .all(|(species, count)| {
                kind.animals
                    .iter()
                    .filter(|a| a.species == species.animal)
                    .fold(0_u64, |sum, a| sum.saturating_add(a.count))
                    == *count
            });
    let bounded = materials.goods.iter().enumerate().all(|(index, amount)| {
        let ceiling = kind.inputs.iter().fold(0_u128, |sum, input| {
            sum.saturating_add(match (&input.category, &input.good) {
                (Some(category), _) => rules.goods[index]
                    .units_for_category(category, input.amount)
                    .unwrap_or(0),
                (None, Some(good)) if rules.goods[index].id == *good => u128::from(input.amount),
                _ => 0,
            })
        });
        u128::from(*amount) <= ceiling
    });
    let met = kind
        .inputs
        .iter()
        .all(|input| match (&input.category, &input.good) {
            (Some(category), _) => {
                rules
                    .goods
                    .iter()
                    .zip(&materials.goods)
                    .fold(0_u128, |sum, (good, amount)| {
                        sum.saturating_add(good.category_supplied(category, u128::from(*amount)))
                    })
                    >= u128::from(input.amount) * 1000
            }
            (None, Some(id)) => rules
                .goods
                .iter()
                .position(|good| good.id == *id)
                .is_some_and(|i| materials.goods[i] >= input.amount),
            _ => false,
        });
    animals_match && bounded && met
}

/// What a job is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobKind {
    /// Build a vehicle of the rules' vehicle kind (an index).
    Build {
        /// The vehicle kind.
        vehicle: u32,
        /// The trip the vehicle is built for, when a trader's look chose the build for one (CK-433, 11b.4 rule 14): its destination
        /// and amounts, which count as a forecast from the hour the job is made (r5 3.5 item 9) and which the trader decides afresh
        /// when the vehicle is built.
        trip: Option<Box<Trip>>,
    },
    /// Carry out a plan: gather the cargo, the animals and the supplies, and when its people can be had and its legs assign, send
    /// the expedition (CK-432; its stockpile becomes the expedition's).
    Trade {
        /// The plan, which also names the vehicles the job has reserved.
        plan: Box<Plan>,
    },
    /// Animals an unloaded expedition brought home that no job wanted and no herd of the trader had room for: held on offer at the
    /// place and slaughtered after the set time, as a given-up job's are (11b.1 rule 1). It has no needs and is already given up.
    Held {
        /// The head put on offer, by herd species, kept after the slaughter so what its yield can be is bounded by it.
        origin: Vec<u64>,
    },
}

/// The trip a build is for: the plan's destination and what the plan would take and bring back, in rules order (CK-433).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trip {
    /// The destination's place index.
    pub destination: u32,
    /// What the trip would take to trade.
    pub cargo: Vec<u64>,
    /// What the trip would bring back.
    pub wanted: Vec<u64>,
}

/// When a trader last looked, and a look still to come after a trip (CK-433, 11b.4 rule 16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The hour of its last look.
    pub last: u64,
    /// The hour a look is pending after an expedition of its unloaded (that hour plus the rest), if one is.
    pub rest: Option<u64>,
}

/// The hands a started job holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hands {
    /// The pop they come from.
    pub pop: u32,
    /// How many.
    pub count: u64,
    /// The building each hand works in, as `(building, hands)` in building order: the building that employs most of the pop's
    /// ordinary workers takes the next hand, ties by building order; managers are used only when no ordinary job is held.
    pub by_building: Vec<(u32, u64)>,
    /// Sex, held job and condition memberships of these hands.
    pub rows: Vec<crate::away::AwayRow>,
    /// The hour the job started.
    pub started: u64,
    /// The hour the build is done.
    pub done: u64,
    /// What the hired pop was paid, as `(good, units)`; empty for the trader's own people.
    pub paid: Vec<(u32, u64)>,
}

/// A job: a temporary one-off building with its own stockpile and animals (T20).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// The job's number, in the order jobs are made.
    pub number: u64,
    /// The trader pop's slot in the place.
    pub pop: u32,
    /// What it is for.
    pub kind: JobKind,
    /// The hour it was made.
    pub made: u64,
    /// The goods it needs, in rules order.
    pub need_goods: Vec<u64>,
    /// The animals it needs, by herd species.
    pub need_animals: Vec<u64>,
    /// What it has gathered, in rules order; it is no longer the trader's to eat, offer or count.
    pub stock: Vec<u64>,
    /// The animals it holds, by herd species: they neither breed nor yield and need nothing.
    pub animals: Vec<u64>,
    /// Fleece held with its animals, keyed by species.
    pub fleece: BTreeMap<String, u64>,
    /// The hands it holds once it has started.
    pub hands: Option<Hands>,
    /// The hour it was given up, once it has been.
    pub given_up: Option<u64>,
}

impl Job {
    /// What the job still lacks of a good: its trader's buy order. A job that has started or been given up lacks nothing.
    pub(crate) fn lack(&self, good: usize) -> u64 {
        if self.hands.is_some() || self.given_up.is_some() {
            return 0;
        }
        self.need_goods[good].saturating_sub(self.stock[good])
    }

    /// What the job still lacks of an animal species.
    pub(crate) fn animal_lack(&self, species: usize) -> u64 {
        if self.hands.is_some() || self.given_up.is_some() {
            return 0;
        }
        self.need_animals[species].saturating_sub(self.animals[species])
    }

    fn waiting(&self) -> bool {
        self.hands.is_none() && self.given_up.is_none()
    }

    pub(crate) fn ready(&self) -> bool {
        self.waiting()
            && self
                .need_goods
                .iter()
                .zip(&self.stock)
                .all(|(need, have)| have >= need)
            && self
                .need_animals
                .iter()
                .zip(&self.animals)
                .all(|(need, have)| have >= need)
    }
}

/// A place's vehicles and jobs, and the days its buildings' workers were away on jobs since each building's last payday.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceTrade {
    /// The vehicles of the place's pops, in the order they were built.
    pub vehicles: Vec<Vehicle>,
    /// The jobs, in the order they were made (so in their numbers' order).
    pub jobs: Vec<Job>,
    /// Person-days away from the work of a building, by `(building, pop)`, counted at each noon a hand is on a build and cleared by
    /// the building's payday (r5 3.6). Saved.
    pub days_away: BTreeMap<(u32, u32), u64>,
    /// Accumulated lost sick-work person-days, in millionths, by building and pop.
    pub sick_days_millionths: BTreeMap<(u32, u32), u64>,
    /// The expeditions of the place's pops that are away, in the order they were made (CK-432). Saved.
    pub expeditions: Vec<Expedition>,
    /// When each pop last looked at the places it might trade with, by the pop's slot; a pop with no entry has never looked (CK-433).
    /// Saved.
    pub looks: BTreeMap<u32, Look>,
}

impl PlaceTrade {
    /// Add sick-work loss in millionths, returning false without mutation on overflow.
    pub fn accrue_sick_days(&mut self, building: usize, pop: usize, amount: u64) -> bool {
        let (Ok(building), Ok(pop)) = (u32::try_from(building), u32::try_from(pop)) else {
            return false;
        };
        if amount == 0 {
            return true;
        }
        let key = (building, pop);
        let Some(next) = self
            .sick_days_millionths
            .get(&key)
            .copied()
            .unwrap_or(0)
            .checked_add(amount)
        else {
            return false;
        };
        self.sick_days_millionths.insert(key, next);
        true
    }

    /// Anonymous people in each cell who are physically home, excluding named people and all away hands.
    /// Returns none when a census or saved away roster is inconsistent.
    #[must_use]
    pub fn anonymous_at_home(
        &self,
        pop: usize,
        cells: &crate::population::Population,
        named: &crate::population::Population,
    ) -> Option<crate::population::Population> {
        use crate::population::Sex;
        let mut home = cells.without(named)?;
        let mut men = 0_u64;
        let mut women = 0_u64;
        let mut add = |count: u64, rows: &[crate::away::AwayRow]| -> Option<()> {
            let mut total = 0_u64;
            for row in rows {
                if row.flagged > row.count {
                    return None;
                }
                total = total.checked_add(row.count)?;
                let value = match row.sex {
                    Sex::Man => &mut men,
                    Sex::Woman => &mut women,
                };
                *value = value.checked_add(row.count)?;
            }
            (total == count).then_some(())
        };
        for hands in self
            .jobs
            .iter()
            .filter_map(|job| job.hands.as_ref())
            .filter(|hands| hands.pop as usize == pop)
        {
            add(hands.count, &hands.rows)?;
        }
        for group in self
            .expeditions
            .iter()
            .flat_map(|expedition| &expedition.groups)
            .filter(|group| group.pop as usize == pop)
        {
            add(group.count, &group.rows)?;
        }
        home.men.adults = home.men.adults.checked_sub(men)?;
        home.women.adults = home.women.adults.checked_sub(women)?;
        Some(home)
    }

    /// The hands of started jobs and the people of expeditions held from a pop, who cannot be hired by another job.
    pub(crate) fn held(&self, pop: usize) -> u64 {
        self.jobs
            .iter()
            .filter_map(|job| job.hands.as_ref())
            .filter(|hands| hands.pop as usize == pop)
            .fold(0_u64, |sum, hands| sum.saturating_add(hands.count))
            .saturating_add(self.away(pop))
    }

    /// The people of a pop who are away with an expedition: they eat from its supplies and not at home (r5 3.6).
    pub(crate) fn away(&self, pop: usize) -> u64 {
        self.expeditions
            .iter()
            .flat_map(|expedition| &expedition.groups)
            .filter(|group| group.pop as usize == pop)
            .fold(0, |sum, group| sum.saturating_add(group.count))
    }

    /// The animals of a species that given-up jobs of a pop offer at the place, and no herd of the pop could take back (11b.1).
    pub(crate) fn offered(&self, pop: usize, species: usize) -> u64 {
        self.jobs
            .iter()
            .filter(|job| job.given_up.is_some() && job.pop as usize == pop)
            .fold(0, |sum, job| sum.saturating_add(job.animals[species]))
    }
}

pub(crate) fn convert(value: usize) -> u32 {
    u32::try_from(value).expect("a pop, building or kind index fits 32 bits")
}

/// The place's whole lacks, as `(goods by pop, animals by pop)`: what the pops' waiting jobs want and have not got, which is added to
/// their buy orders (r5 3.4) and to what they seek in the exchange.
pub(crate) fn lacks(rules: &Rules, place: &PlaceState) -> (Vec<Vec<u64>>, Vec<Vec<u64>>) {
    let mut goods = vec![vec![0_u64; rules.goods.len()]; place.pops.len()];
    let mut animals = vec![vec![0_u64; rules.herd_species.len()]; place.pops.len()];
    for job in &place.trade.jobs {
        let pop = job.pop as usize;
        for (good, total) in goods[pop].iter_mut().enumerate() {
            *total = total.saturating_add(job.lack(good));
        }
        for (species, total) in animals[pop].iter_mut().enumerate() {
            *total = total.saturating_add(job.animal_lack(species));
        }
    }
    (goods, animals)
}

/// The units of a good a pop's waiting jobs still lack in all: what a swap may deliver straight into their stockpiles, beyond what the
/// pop's own store has room for (r5 3.4: the job's stockpile is its own receiving account).
pub(crate) fn lack_of(place: &PlaceState, pop: usize, good: usize) -> u64 {
    place
        .trade
        .jobs
        .iter()
        .filter(|job| job.pop as usize == pop)
        .fold(0, |sum, job| sum.saturating_add(job.lack(good)))
}

/// Delivers goods a pop received for its jobs straight into the oldest of its jobs that lack them, never through its store, and
/// returns how many units went in (r5 3.4: goods got for a job go to the job).
pub(crate) fn deliver_good(place: &mut PlaceState, pop: usize, good: usize, units: u64) -> u64 {
    let mut left = units;
    let mut moved = 0;
    for job in &mut place.trade.jobs {
        if left == 0 {
            break;
        }
        if job.pop as usize != pop {
            continue;
        }
        let take = job.lack(good).min(left);
        job.stock[good] += take;
        left -= take;
        moved += take;
    }
    moved
}

/// Where an arriving head goes (11b.1 rule 1): to the trader's oldest job that still lacks that species, else to the first herd of
/// that species, by building order, that the trader owns and that is below its standard level, else to the first such herd below its
/// maximum. Returns the heads and fleece that found no place.
pub(crate) fn place_head(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    species: usize,
    mut head: u64,
    mut fleece: u64,
) -> Result<(u64, u64), DataError> {
    let name = &rules.herd_species[species].animal;
    for job in &mut place.trade.jobs {
        let take = job.animal_lack(species).min(head);
        if job.pop as usize == pop && take > 0 {
            let carried = crate::herd::fleece_share(fleece, head, take)?;
            let total = job.fleece.entry(name.clone()).or_default();
            *total = total
                .checked_add(carried)
                .ok_or_else(|| missing_data("trade.fleece".into(), "fleece overflow"))?;
            fleece -= carried;
            job.animals[species] += take;
            head -= take;
        }
    }
    let ownership = (0..place.buildings.len())
        .map(|index| resolve_owner_shares(place, index))
        .collect::<Result<Vec<_>, _>>()?;
    for to_standard in [true, false] {
        for (index, building) in place.buildings.iter_mut().enumerate() {
            if head == 0 {
                break;
            }
            if ownership[index].get(pop).copied().unwrap_or(0) == 0 {
                continue;
            }
            let Some(maximum) = herd_maximums(rules, building)?[species] else {
                continue;
            };
            let limit = if to_standard {
                herd_standard_level(rules, maximum)
            } else {
                maximum
            };
            let room = limit.saturating_sub(building.herds[species]);
            let taken = room.min(head);
            let carried = crate::herd::fleece_share(fleece, head, taken)?;
            if carried > 0 {
                let total = building
                    .recipe_state
                    .fleece
                    .entry(name.clone())
                    .or_default();
                *total = total
                    .checked_add(carried)
                    .ok_or_else(|| missing_data("trade.fleece".into(), "fleece overflow"))?;
            }
            fleece -= carried;
            building.herds[species] += taken;
            head -= taken;
        }
    }
    Ok((head, fleece))
}

/// Takes from a pop what it holds of the given needs, for a job: its store first, then its storehouse account, then its part of the
/// spare stock of the buildings it owns, animals from the herds it owns above their standard levels (r5 3.4). Returns what was got.
#[expect(
    clippy::type_complexity,
    reason = "The returned goods, heads and fleece are transferred together"
)]
#[expect(
    clippy::too_many_lines,
    reason = "Collection keeps each locked source and its transfer together."
)]
fn take(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    pop: usize,
    goods: &[u64],
    animals: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(Vec<u64>, Vec<u64>, BTreeMap<String, u64>), DataError> {
    let mut got = vec![0_u64; goods.len()];
    let mut head = vec![0_u64; animals.len()];
    let mut fleece = BTreeMap::<String, u64>::new();
    for (good, lack) in goods.iter().enumerate() {
        let available = locks
            .personal_available(pop, good, place.pops[pop].stock[good])
            .ok_or_else(|| missing_data("trade.take".into(), "invalid personal estate lock"))?;
        let moved = (*lack).min(available);
        super::fuel::debit_comfort_first(rules, &mut place.pops[pop], good, moved);
        place.pops[pop].stock[good] -= moved;
        got[good] += moved;
    }
    if let Some(house) = place
        .buildings
        .iter()
        .position(|building| building.storehouse_accounts.is_some())
    {
        let building = &mut place.buildings[house];
        if let Some(accounts) = &mut building.storehouse_accounts {
            for (good, lack) in goods.iter().enumerate() {
                let available = locks
                    .account_available(house, pop, good, accounts.pops[pop][good])
                    .ok_or_else(|| {
                        missing_data("trade.take".into(), "invalid account estate lock")
                    })?;
                let moved = (*lack - got[good]).min(available);
                accounts.pops[pop][good] -= moved;
                building.stock[good] -= moved;
                got[good] += moved;
            }
        }
    }
    let locked_view = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place)
                .ok_or_else(|| missing_data("trade.take".into(), "invalid estate locks"))?,
        )
    };
    let sells = building_market_sells(rules, locked_view.as_ref().unwrap_or(&*place), prices)?;
    let ownership = (0..place.buildings.len())
        .map(|index| resolve_owner_shares(place, index))
        .collect::<Result<Vec<_>, _>>()?;
    for (b, building) in place.buildings.iter_mut().enumerate() {
        let weights = &ownership[b];
        if weights.get(pop).is_none_or(|owners| *owners == 0) {
            continue;
        }
        for (good, lack) in goods.iter().enumerate() {
            let wanted = *lack - got[good];
            if wanted == 0 {
                continue;
            }
            let share = wide_shares(sells[b][good], weights)
                .map_err(|problem| missing_data("trade.take".to_owned(), problem))?[pop];
            let moved = u64::try_from(share).unwrap_or(u64::MAX).min(wanted);
            if moved == 0 {
                continue;
            }
            if let Some(accounts) = &mut building.storehouse_accounts {
                accounts.communal[good] = accounts.communal[good]
                    .checked_sub(moved)
                    .ok_or_else(|| missing_data("trade.take".to_owned(), "communal underflow"))?;
            }
            building.stock[good] = building.stock[good]
                .checked_sub(moved)
                .ok_or_else(|| missing_data("trade.take".to_owned(), "building stock underflow"))?;
            got[good] += moved;
        }
        let offers = herd_levels(
            rules,
            locked_view
                .as_ref()
                .map_or(&*building, |view| &view.buildings[b]),
        )?;
        for (species, lack) in animals.iter().enumerate() {
            let wanted = *lack - head[species];
            if wanted == 0 {
                continue;
            }
            let share = wide_shares(u128::from(offers[species].0), weights)
                .map_err(|problem| missing_data("trade.take".to_owned(), problem))?[pop];
            let moved = u64::try_from(share).unwrap_or(u64::MAX).min(wanted);
            if moved == 0 {
                continue;
            }
            let name = &rules.herd_species[species].animal;
            if let Some(total) = building.recipe_state.fleece.get_mut(name) {
                let carried = crate::herd::fleece_share(*total, building.herds[species], moved)?;
                *total -= carried;
                let entry = fleece.entry(name.clone()).or_default();
                *entry = entry
                    .checked_add(carried)
                    .ok_or_else(|| missing_data("trade.fleece".into(), "fleece overflow"))?;
            }
            building.herds[species] -= moved;
            head[species] += moved;
        }
    }
    Ok((got, head, fleece))
}

/// Makes a job take, from its trader, what it lacks and the trader holds.
pub(crate) fn fill_job_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    index: usize,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    let job = &place.trade.jobs[index];
    let pop = job.pop as usize;
    let goods: Vec<u64> = (0..rules.goods.len()).map(|good| job.lack(good)).collect();
    let animals: Vec<u64> = (0..rules.herd_species.len())
        .map(|species| job.animal_lack(species))
        .collect();
    if goods.iter().chain(&animals).all(|lack| *lack == 0) {
        return Ok(());
    }
    let (got, head, fleece) = take(rules, place, prices, pop, &goods, &animals, locks)?;
    let job = &mut place.trade.jobs[index];
    for (stock, more) in job.stock.iter_mut().zip(got) {
        *stock += more;
    }
    for (held, more) in job.animals.iter_mut().zip(head) {
        *held += more;
    }
    for (species, total) in fleece {
        let stored = job.fleece.entry(species).or_default();
        *stored = stored
            .checked_add(total)
            .ok_or_else(|| missing_data("trade.fleece".into(), "fleece overflow"))?;
    }
    Ok(())
}

/// Each waiting job takes again what its trader has come to hold of what it lacks, the jobs of a trader oldest first (r5 3.4). Run
/// each noon before the exchange, at the prices the exchange begins with.
#[cfg(test)]
pub(crate) fn take_waiting(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
) -> Result<(), DataError> {
    take_waiting_with_locks(
        rules,
        place,
        prices,
        &crate::contracts::PlaceEstateLocks::default(),
    )
}

pub(crate) fn take_waiting_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    prices: &[u64],
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    for index in 0..place.trade.jobs.len() {
        if place.trade.jobs[index].waiting() {
            fill_job_with_locks(rules, place, prices, index, locks)?;
        }
    }
    Ok(())
}

pub(crate) fn good_index(rules: &Rules, id: &str) -> Result<usize, DataError> {
    rules
        .goods
        .iter()
        .position(|good| good.id == id)
        .ok_or_else(|| missing_data(format!("goods.{id}"), "good is missing"))
}

/// The good a category need is filled from: the qualifying good that costs least at the place's prices for the amount needed, equal
/// costs in the goods' order (r5 3.2). Returns it with the whole units needed.
fn fill_category(
    rules: &Rules,
    place: &PlaceState,
    category: &str,
    amount: u64,
) -> Result<(usize, u64), DataError> {
    let mut best: Option<(u128, usize, u128)> = None;
    for (index, good) in rules.goods.iter().enumerate() {
        let Some(units) = good.units_for_category(category, amount) else {
            continue;
        };
        let cost = units.saturating_mul(u128::from(place.prices_milli[index]));
        if best.is_none_or(|(least, _, _)| cost < least) {
            best = Some((cost, index, units));
        }
    }
    let (_, index, units) = best.ok_or_else(|| {
        missing_data(
            format!("categories.{category}"),
            "no good supplies the category",
        )
    })?;
    let units = u64::try_from(units)
        .map_err(|_| missing_data(format!("categories.{category}"), "units exceed u64"))?;
    Ok((index, units))
}

impl EconomyState {
    /// Orders a build: a job of the pop `pop` of the place `place` to build a vehicle of kind `vehicle` (the rules' vehicle id), made at
    /// game hour `now`. The order is given (by a test, and by part D's choosing); the job takes at once whatever its trader holds of
    /// what it needs (r5 3.4). Returns the job's number.
    ///
    /// # Errors
    /// An unknown place, pop or vehicle, or a pop whose culture may not build the vehicle (the currach is for Irish pops, r47),
    /// leaving the state unchanged.
    pub fn order_build(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        vehicle: &str,
        now: u64,
    ) -> Result<u64, DataError> {
        let entry = || format!("trade.order_build.{vehicle}");
        let kind = rules
            .vehicles
            .iter()
            .position(|kind| kind.id == vehicle)
            .ok_or_else(|| missing_data(entry(), "vehicle kind is missing"))?;
        if now > last_hour() {
            return Err(missing_data(entry(), "the hour is outside the calendar"));
        }
        let number = self
            .trade
            .jobs
            .checked_add(1)
            .ok_or_else(|| missing_data(entry(), "job numbers are used up"))?;
        let state = self
            .places
            .get_mut(place)
            .ok_or_else(|| missing_data(entry(), "place is outside the economy"))?;
        let locks = crate::contracts::PlaceEstateLocks::snapshot(state, &self.contracts)
            .ok_or_else(|| missing_data(entry(), "invalid estate locks"))?;
        let culture = state
            .pops
            .get(pop)
            .ok_or_else(|| missing_data(entry(), "pop is outside the place"))?
            .culture
            .clone();
        let definition = &rules.vehicles[kind];
        if !definition.cultures.is_empty() && !definition.cultures.contains(&culture) {
            return Err(missing_data(entry(), "the pop's culture may not build it"));
        }
        let mut need_goods = vec![0_u64; rules.goods.len()];
        for input in &definition.inputs {
            let (good, units) = match (&input.category, &input.good) {
                (Some(category), _) => fill_category(rules, state, category, input.amount)?,
                (None, Some(good)) => (good_index(rules, good)?, input.amount),
                (None, None) => return Err(missing_data(entry(), "an input names nothing")),
            };
            need_goods[good] = need_goods[good]
                .checked_add(units)
                .ok_or_else(|| missing_data(entry(), "need overflow"))?;
        }
        let mut need_animals = vec![0_u64; rules.herd_species.len()];
        for animal in &definition.animals {
            let species = rules
                .herd_species
                .iter()
                .position(|species| species.animal == animal.species)
                .ok_or_else(|| missing_data(entry(), "species is missing"))?;
            need_animals[species] = need_animals[species].saturating_add(animal.count);
        }
        state.trade.jobs.push(Job {
            number,
            pop: convert(pop),
            kind: JobKind::Build {
                vehicle: convert(kind),
                trip: None,
            },
            made: now,
            need_goods,
            need_animals,
            stock: vec![0; rules.goods.len()],
            animals: vec![0; rules.herd_species.len()],
            fleece: BTreeMap::default(),
            hands: None,
            given_up: None,
        });
        let index = state.trade.jobs.len() - 1;
        let prices = state.prices_milli.clone();
        let result = fill_job_with_locks(rules, state, &prices, index, &locks);
        if let Err(error) = result {
            state.trade.jobs.pop();
            return Err(error);
        }
        self.trade.jobs = number;
        Ok(number)
    }
}

fn job_heads(rules: &Rules, building: &BuildingState, pop: usize, manager: bool) -> u64 {
    let Some(definition) = rules.buildings.iter().find(|kind| kind.id == building.kind) else {
        return 0;
    };
    let Some(employment) = building.employment.get(pop) else {
        return 0;
    };
    employment
        .jobs
        .iter()
        .filter(|(id, _)| {
            definition
                .jobs
                .iter()
                .chain(definition.methods.iter().flat_map(|method| &method.jobs))
                .any(|job| job.id == **id && job.manager == manager)
        })
        .fold(0_u64, |sum, (_, count)| sum.saturating_add(*count))
}

/// The committed offer of the most-held job at the building from which a hand is drawn.
pub(crate) fn pop_wage(rules: &Rules, place: &PlaceState, pop: usize) -> u64 {
    let ordinary = place
        .buildings
        .iter()
        .any(|building| job_heads(rules, building, pop, false) > 0);
    let building = place
        .buildings
        .iter()
        .map(|building| job_heads(rules, building, pop, !ordinary))
        .enumerate()
        .filter(|(_, workers)| *workers > 0)
        .max_by(|(a, left), (b, right)| left.cmp(right).then_with(|| b.cmp(a)))
        .map(|(index, _)| &place.buildings[index]);
    let Some(building) = building else {
        return 0;
    };
    if building.storehouse_accounts.is_some() {
        return building.posted_wage();
    }
    let Some(definition) = rules.buildings.iter().find(|item| item.id == building.kind) else {
        return 0;
    };
    let Ok(pools) = crate::building_job_pools(definition, &vec![1; definition.methods.len()])
    else {
        return 0;
    };
    let Some(employment) = building.employment.get(pop) else {
        return 0;
    };
    pools
        .iter()
        .enumerate()
        .filter(|(_, pool)| pool.job.manager != ordinary)
        .map(|(index, pool)| {
            (
                index,
                employment.jobs.get(&pool.job.id).copied().unwrap_or(0),
                &pool.job.id,
            )
        })
        .filter(|(_, count, _)| *count > 0)
        .max_by(|(a, left, _), (b, right, _)| left.cmp(right).then_with(|| b.cmp(a)))
        .and_then(|(_, _, id)| building.wage_offers.get(id))
        .copied()
        .unwrap_or(0)
}

/// Allocate hands to ordinary jobs first, or managers when no ordinary job is held.
pub(crate) fn hand_buildings(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    count: u64,
) -> Vec<(u32, u64)> {
    let paid: Vec<u64> = place
        .buildings
        .iter()
        .map(|building| job_heads(rules, building, pop, false))
        .collect();
    let mut left = if paid.iter().any(|workers| *workers > 0) {
        paid
    } else {
        place
            .buildings
            .iter()
            .map(|building| job_heads(rules, building, pop, true))
            .collect()
    };
    // What the pop's hands held by other jobs already take of each building's positions.
    for job in &place.trade.jobs {
        if let Some(hands) = job.hands.as_ref().filter(|hands| hands.pop as usize == pop) {
            for (building, held) in &hands.by_building {
                if let Some(slot) = left.get_mut(*building as usize) {
                    *slot = slot.saturating_sub(*held);
                }
            }
        }
    }
    for group in place
        .trade
        .expeditions
        .iter()
        .flat_map(|expedition| &expedition.groups)
        .filter(|group| group.pop as usize == pop)
    {
        for (building, held) in &group.by_building {
            if let Some(slot) = left.get_mut(*building as usize) {
                *slot = slot.saturating_sub(*held);
            }
        }
    }
    let mut hands = vec![0_u64; left.len()];
    for _ in 0..count {
        let mut best = 0;
        for (index, workers) in left.iter().enumerate() {
            if *workers > left[best] {
                best = index;
            }
        }
        if left.get(best).is_none_or(|workers| *workers == 0) {
            break;
        }
        left[best] -= 1;
        hands[best] += 1;
    }
    hands
        .into_iter()
        .enumerate()
        .filter(|(_, count)| *count > 0)
        .map(|(building, count)| (convert(building), count))
        .collect()
}

/// The anonymous adults at home; older test fixtures without disease state use the aggregate pool.
pub(crate) fn free_hand_count(place: &PlaceState, pop: usize) -> Result<u64, DataError> {
    let state = &place.pops[pop];
    if let Some(free) = state
        .disease_state
        .home_adults()
        .map_err(|e| missing_data("trade.hands".into(), &e))?
    {
        free.men
            .checked_add(free.women)
            .ok_or_else(|| missing_data("trade.hands".into(), "free count overflow"))
    } else {
        Ok(state.workers.saturating_sub(place.trade.held(pop)))
    }
}

type ReservedHands = (Vec<(u32, u64)>, Vec<crate::away::AwayRow>);

/// Unflagged places this pop's away hands still hold in one job.
pub(crate) fn held_job_counts(
    place: &PlaceState,
    building: usize,
    pop: usize,
    job: &str,
) -> Result<crate::SexCounts, DataError> {
    let rows = place
        .trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .filter(|hands| hands.pop as usize == pop)
        .flat_map(|hands| &hands.rows)
        .chain(
            place
                .trade
                .expeditions
                .iter()
                .flat_map(|trip| &trip.groups)
                .filter(|group| group.pop as usize == pop)
                .flat_map(|group| &group.rows),
        );
    let mut held = crate::SexCounts::default();
    for row in rows.filter(|row| {
        row.building.is_some_and(|index| index as usize == building)
            && row.job.as_deref() == Some(job)
    }) {
        let count = row
            .count
            .checked_sub(row.flagged)
            .ok_or_else(|| missing_data("trade.hands".into(), "flags exceed held people"))?;
        let total = match row.sex {
            crate::population::Sex::Man => &mut held.men,
            crate::population::Sex::Woman => &mut held.women,
        };
        *total = total
            .checked_add(count)
            .ok_or_else(|| missing_data("trade.hands".into(), "held people overflow"))?;
    }
    Ok(held)
}

/// Select and reserve anonymous hands, moving their condition states into saved away rows.
#[expect(
    clippy::too_many_lines,
    reason = "Selection checks held and home employment before reserving complete memberships."
)]
pub(crate) fn reserve_hands(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    count: u64,
) -> Result<ReservedHands, DataError> {
    use crate::population::Sex;
    let Some(free) = place.pops[pop]
        .disease_state
        .home_adults()
        .map_err(|e| missing_data("trade.hands".into(), &e))?
    else {
        return Ok((hand_buildings(rules, place, pop, count), Vec::new()));
    };
    let held = place
        .trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .filter(|hands| hands.pop as usize == pop)
        .flat_map(|hands| &hands.rows)
        .chain(
            place
                .trade
                .expeditions
                .iter()
                .flat_map(|trip| &trip.groups)
                .filter(|group| group.pop as usize == pop)
                .flat_map(|group| &group.rows),
        );
    let mut away = BTreeMap::<(u32, String, u8), u64>::new();
    for row in held {
        if let (Some(building), Some(job)) = (row.building, &row.job) {
            let key = (building, job.clone(), u8::from(row.sex == Sex::Woman));
            let value = away.entry(key).or_default();
            *value = value
                .checked_add(row.count.checked_sub(row.flagged).ok_or_else(|| {
                    missing_data("trade.hands".into(), "flags exceed held people")
                })?)
                .ok_or_else(|| missing_data("trade.hands".into(), "away count overflow"))?;
        }
    }
    let mut jobs = Vec::new();
    for (building_index, building) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .ok_or_else(|| missing_data("trade.hands".into(), "building missing"))?;
        let levels = if definition.methods.is_empty() {
            vec![building.levels]
        } else {
            building.method_levels.clone()
        };
        let employment = building
            .employment
            .get(pop)
            .ok_or_else(|| missing_data("trade.hands".into(), "employment missing"))?;
        for (order, pool) in crate::building_job_pools(definition, &levels)?
            .into_iter()
            .enumerate()
        {
            let Some(occupied) = employment.sex_jobs.get(&pool.job.id) else {
                continue;
            };
            let building_id = convert(building_index);
            let men_away = away
                .get(&(building_id, pool.job.id.clone(), 0))
                .copied()
                .unwrap_or(0);
            let women_away = away
                .get(&(building_id, pool.job.id.clone(), 1))
                .copied()
                .unwrap_or(0);
            let people = crate::SexCounts {
                men: occupied.men.checked_sub(men_away).ok_or_else(|| {
                    missing_data("trade.hands".into(), "held men exceed occupancy")
                })?,
                women: occupied.women.checked_sub(women_away).ok_or_else(|| {
                    missing_data("trade.hands".into(), "held women exceed occupancy")
                })?,
            };
            jobs.push(crate::roster::AvailableJob {
                building: building_id,
                job: pool.job.id.clone(),
                order: convert(order),
                offer: building.wage_offers.get(&pool.job.id).copied().unwrap_or(0),
                manager: pool.job.manager,
                people,
            });
        }
    }
    let selected = crate::roster::select(&free, &jobs, count)
        .ok_or_else(|| missing_data("trade.hands".into(), "inconsistent anonymous roster"))?;
    let mut by_building = BTreeMap::<u32, u64>::new();
    for row in &selected {
        if let Some((building, _)) = &row.job {
            let entry = by_building.entry(*building).or_default();
            *entry = entry
                .checked_add(row.count)
                .ok_or_else(|| missing_data("trade.hands".into(), "building count overflow"))?;
        }
    }
    let pop = &mut place.pops[pop];
    let rows = crate::away::depart(&mut pop.disease_state, &mut pop.condition_states, &selected)
        .ok_or_else(|| missing_data("trade.hands".into(), "disease membership is inconsistent"))?;
    Ok((by_building.into_iter().collect(), rows))
}

/// What the trader pays a hired pop and in what goods: the fewest whole units of one good worth at least the wage, from the goods the
/// hired pop has buy orders for, the biggest deficit first, then any food, in the first of which the trader holds enough and the hired
/// pop's store takes all of it (r5 3.4). `None` when nothing can pay it.
pub(crate) fn wage_goods_with_locks(
    rules: &Rules,
    place: &PlaceState,
    payer: usize,
    hired: usize,
    wage_milli: u128,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Option<(usize, u64)>, DataError> {
    let view = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place)
                .ok_or_else(|| missing_data("trade.wage".into(), "invalid estate locks"))?,
        )
    };
    let supply = view.as_ref().unwrap_or(place);
    let food_targets = crate::live_food_targets(rules, supply, hired)?;
    let mut candidates = Vec::new();
    for (good, item) in rules.goods.iter().enumerate() {
        if rules
            .herd_species
            .iter()
            .any(|species| species.animal == item.id)
        {
            continue;
        }
        let deficit =
            crate::pop_target_from_food(rules, &place.pops[hired], good, food_targets[good])?
                .saturating_sub(pop_market_holding(place, hired, good)?);
        candidates.push((deficit, good));
    }
    // The biggest deficit first, the goods' order between equals; then any food that is not already listed.
    let mut order: Vec<usize> = {
        let mut wanted: Vec<_> = candidates
            .iter()
            .filter(|(deficit, _)| *deficit > 0)
            .collect();
        wanted.sort_by(|(a, left), (b, right)| b.cmp(a).then(left.cmp(right)));
        wanted.into_iter().map(|(_, good)| *good).collect()
    };
    for (good, item) in rules.goods.iter().enumerate() {
        if item.kcal > 0 && !order.contains(&good) {
            order.push(good);
        }
    }
    for good in order {
        let price = u128::from(place.prices_milli[good]);
        if price == 0 {
            continue;
        }
        let units = u64::try_from(wage_milli.div_ceil(price).max(1))
            .map_err(|_| missing_data("trade.wage".to_owned(), "wage units exceed u64"))?;
        if pop_market_holding(supply, payer, good)? < u128::from(units) {
            continue;
        }
        let people = place.pops[hired]
            .workers
            .checked_add(place.pops[hired].dependents)
            .ok_or_else(|| missing_data("trade.wage".to_owned(), "population size overflow"))?;
        let accepts =
            crate::pop_store_accepts(rules, people, &place.pops[hired].stock, good, units)?;
        if accepts == units {
            return Ok(Some((good, units)));
        }
    }
    Ok(None)
}

/// Record both sides of a committed hired-crew wage in the current month.
pub(crate) fn record_hired_wage(
    rules: &Rules,
    place: &mut PlaceState,
    payer: usize,
    hired: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    let kcal = rules
        .goods
        .get(good)
        .and_then(|item| item.kcal.checked_mul(units))
        .ok_or_else(|| missing_data("trade.wage".into(), "wage food kcal overflow"))?;
    let mut out = place.pops[payer].consumption.food_out_history.clone();
    let mut incoming = place.pops[hired].consumption.food_history.clone();
    if !out.receive(kcal) || !incoming.receive(kcal) {
        return Err(missing_data(
            "trade.wage".into(),
            "wage food history overflow",
        ));
    }
    place.pops[payer].consumption.food_out_history = out;
    place.pops[hired].consumption.food_history = incoming;
    Ok(())
}

/// Takes `units` of a good from a pop: its store first, then its storehouse account.
#[cfg(test)]
pub(crate) fn pay_from(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
) -> Result<(), DataError> {
    pay_from_with_locks(
        rules,
        place,
        pop,
        good,
        units,
        &crate::contracts::PlaceEstateLocks::default(),
    )
}

pub(crate) fn pay_from_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    let from_store = locks
        .personal_available(pop, good, place.pops[pop].stock[good])
        .ok_or_else(|| missing_data("trade.wage".into(), "invalid estate lock"))?
        .min(units);
    let from_account = units - from_store;
    if from_account > 0 {
        let house = place
            .buildings
            .iter()
            .position(|building| building.storehouse_accounts.is_some())
            .ok_or_else(|| missing_data("trade.wage".to_owned(), "the payer holds too little"))?;
        let building = &mut place.buildings[house];
        let held = building
            .storehouse_accounts
            .as_mut()
            .and_then(|accounts| accounts.pops.get_mut(pop))
            .and_then(|account| account.get_mut(good))
            .ok_or_else(|| missing_data("trade.wage".to_owned(), "the payer holds too little"))?;
        if locks
            .account_available(house, pop, good, *held)
            .is_none_or(|available| available < from_account)
        {
            return Err(missing_data(
                "trade.wage".into(),
                "the payer holds too little",
            ));
        }
        *held = held
            .checked_sub(from_account)
            .ok_or_else(|| missing_data("trade.wage".to_owned(), "the payer holds too little"))?;
        building.stock[good] -= from_account;
    }
    super::fuel::debit_comfort_first(rules, &mut place.pops[pop], good, from_store);
    place.pops[pop].stock[good] -= from_store;
    Ok(())
}

/// Starts a job whose goods are gathered if enough people are at home and willing at its wage (11b.2 rule 4, 11c.1): the trader's own
/// people are not paid; otherwise the pop at the lowest wage with enough people at home is paid in goods and its people are held for
/// the build (r5 3.4). A job that cannot pay does not start. Returns whether it started.
fn try_start(
    rules: &Rules,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    index: usize,
    now: u64,
    moves_now: bool,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<bool, DataError> {
    let job = &place.trade.jobs[index];
    if !job.ready() {
        return Ok(false);
    }
    let vehicle = match &job.kind {
        JobKind::Build { vehicle, .. } => *vehicle,
        JobKind::Trade { .. } => {
            return crate::expedition::start_trade(
                rules, place, counters, index, now, moves_now, locks,
            );
        }
        JobKind::Held { .. } => return Ok(false),
    };
    let kind = &rules.vehicles[vehicle as usize];
    let (trader, count) = (job.pop as usize, kind.hands);
    let days = u128::from(kind.build_hours.div_ceil(24).max(1));
    let mut options: Vec<(u128, usize)> = Vec::new();
    for pop in 0..place.pops.len() {
        let home = free_hand_count(place, pop)?;
        if home < count {
            continue;
        }
        let wage = if pop == trader {
            0
        } else {
            u128::from(count)
                .saturating_mul(u128::from(pop_wage(rules, place, pop)))
                .saturating_mul(days)
                / 30
                + 1
        };
        options.push((wage, pop));
    }
    options.sort_unstable();
    for (wage, pop) in options {
        let mut work = place.clone();
        let mut paid = Vec::new();
        if wage > 0 {
            let Some((good, units)) =
                wage_goods_with_locks(rules, place, trader, pop, wage, locks)?
            else {
                continue;
            };
            pay_from_with_locks(rules, &mut work, trader, good, units, locks)?;
            let unaccepted = receive_pop(rules, &mut work.pops[pop], good, units)?;
            if unaccepted != 0 {
                return Err(missing_data(
                    "trade.wage".to_owned(),
                    "a wage the store accepted no longer fits",
                ));
            }
            paid.push((convert(good), units));
        }
        let (by_building, rows) = reserve_hands(rules, &mut work, pop, count)?;
        for &(good, units) in &paid {
            let good = usize::try_from(good)
                .map_err(|_| missing_data("trade.wage".into(), "good index overflow"))?;
            record_hired_wage(rules, &mut work, trader, pop, good, units)?;
        }
        work.trade.jobs[index].hands = Some(Hands {
            pop: convert(pop),
            count,
            by_building,
            rows,
            started: now,
            done: now.saturating_add(u64::from(kind.build_hours)),
            paid,
        });
        *place = work;
        return Ok(true);
    }
    Ok(false)
}

/// Starts every ready job of a place, in the order of their numbers (11b.2 rule 4).
/// `moves_now` is whether an expedition started in this call moves in this very tick: a job started in the noon's daily step does (the
/// hourly step follows it in the same tick), one started in an hour's own step moves from the next tick.
#[cfg(test)]
pub(crate) fn start_ready(
    rules: &Rules,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    now: u64,
    moves_now: bool,
) -> Result<(), DataError> {
    start_ready_with_locks(
        rules,
        place,
        counters,
        now,
        moves_now,
        &crate::contracts::PlaceEstateLocks::default(),
    )
}

pub(crate) fn start_ready_with_locks(
    rules: &Rules,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    now: u64,
    moves_now: bool,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    // A trade job that starts leaves the list, so the next job takes its index.
    let mut index = 0;
    while index < place.trade.jobs.len() {
        let before = place.trade.jobs.len();
        try_start(rules, place, counters, index, now, moves_now, locks)?;
        if place.trade.jobs.len() == before {
            index += 1;
        }
    }
    Ok(())
}

/// Starts what the hour's looks have made ready at a place: a job whose goods its trader already held starts in the hour it was made
/// (part B rule 3), moving from the next tick.
pub(crate) fn start_new_job(
    rules: &Rules,
    state: &mut EconomyState,
    place: usize,
    now: u64,
) -> Result<(), DataError> {
    let mut counters = state.trade.clone();
    let locks =
        crate::contracts::PlaceEstateLocks::snapshot(&state.places[place], &state.contracts)
            .ok_or_else(|| missing_data("trade.estate".into(), "invalid estate locks"))?;
    start_ready_with_locks(
        rules,
        &mut state.places[place],
        &mut counters,
        now,
        false,
        &locks,
    )?;
    state.trade = counters;
    Ok(())
}

/// Counts the noon just spent on one job's hands as a day away from the other work of each, in the building that hand works in (r5
/// 3.6): it counts towards the building's next payday. A hand of a given building that `counted` says a build has just released was
/// counted at this noon in that build, so each such absence is matched once and not counted again.
fn count_job(place: &mut PlaceState, index: usize, counted: &mut BTreeMap<(u32, u32), u64>) {
    let mut add: Vec<((u32, u32), u64)> = Vec::new();
    if let Some(hands) = &place.trade.jobs[index].hands {
        for (building, count) in &hands.by_building {
            let key = (*building, hands.pop);
            let matched = counted.get_mut(&key).map_or(0, |free| {
                let matched = (*free).min(*count);
                *free -= matched;
                matched
            });
            if *count > matched {
                add.push((key, *count - matched));
            }
        }
    }
    for (key, count) in add {
        let days = place.trade.days_away.entry(key).or_insert(0);
        *days = days.saturating_add(count);
    }
}

/// Accumulate today's lost anonymous person-days for each staffed building.
/// Away people are already charged as absences and do not add a sick loss.
#[expect(
    clippy::too_many_lines,
    reason = "The hourly accounting handles the related resident and away cohorts together."
)]
pub(crate) fn accumulate_sick_days(rules: &Rules, place: &mut PlaceState) -> Result<(), DataError> {
    use crate::population::{Sex, Stage};
    let fail = || {
        missing_data(
            "sick_work".into(),
            "inconsistent condition, roster, or arithmetic overflow",
        )
    };
    let mut away = BTreeMap::<(u32, u32), u64>::new();
    let mut add_rows = |pop: u32, rows: &[crate::away::AwayRow]| -> Result<(), DataError> {
        for row in rows {
            if let Some(building) = row.building {
                let count = row.count.checked_sub(row.flagged).ok_or_else(fail)?;
                let value = away.entry((building, pop)).or_default();
                *value = value.checked_add(count).ok_or_else(fail)?;
            }
        }
        Ok(())
    };
    for hands in place.trade.jobs.iter().filter_map(|job| job.hands.as_ref()) {
        add_rows(hands.pop, &hands.rows)?;
    }
    for group in place.trade.expeditions.iter().flat_map(|trip| &trip.groups) {
        add_rows(group.pop, &group.rows)?;
    }
    let mut next = place.trade.clone();
    for (pop_index, pop) in place.pops.iter().enumerate() {
        let Some(home) = pop.disease_state.home_adults().map_err(|_| fail())? else {
            continue;
        };
        let adults = home.men.checked_add(home.women).ok_or_else(fail)?;
        let male = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
        let female = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
        let mut factors = Vec::new();
        for row in &rules.diseases.disease {
            if row.work_penalty_pm == 0 {
                continue;
            }
            if let Some(track) = pop.disease_state.diseases.get(&row.id) {
                let sick = track.cells[male]
                    .infected
                    .checked_add(track.cells[female].infected)
                    .ok_or_else(fail)?;
                factors.push((sick, row.work_penalty_pm));
            }
        }
        if let Some(conditions) = &pop.condition_states {
            let affected = |id: &str, state: usize| -> Result<Option<u64>, DataError> {
                let Ok(index) = conditions
                    .ids()
                    .binary_search_by(|item| item.as_str().cmp(id))
                else {
                    return Ok(None);
                };
                let count = |cell: usize| -> Option<u64> {
                    conditions
                        .cell(cell)?
                        .states()
                        .nth(index)?
                        .get(state)
                        .copied()
                };
                Ok(Some(
                    count(male)
                        .and_then(|a| count(female).and_then(|b| a.checked_add(b)))
                        .ok_or_else(fail)?,
                ))
            };
            if let Some(sick) = affected("scurvy", 1)? {
                factors.push((sick, rules.food_energy.scurvy_work_penalty_pm));
            }
            if let Some(sick) = affected("haemochromatosis", 2)? {
                factors.push((sick, rules.diseases.haemochromatosis_work_penalty_pm));
            }
            for row in &rules.diseases.environmental {
                if row.work_penalty_pm > 0
                    && let Some(sick) = affected(&row.id, 1)?
                {
                    factors.push((sick, row.work_penalty_pm));
                }
            }
        }
        if adults > 0 {
            let mut penalty = num_rational::BigRational::from_integer(0.into());
            for (cell, count) in [(male, home.men), (female, home.women)] {
                penalty += crate::food_energy::shortage(
                    &pop.consumption.nutrients[cell].values[2],
                    rules.food_energy.anaemia_threshold_pm,
                )
                .ok_or_else(fail)?
                    * num_bigint::BigInt::from(count);
            }
            penalty *= num_bigint::BigInt::from(rules.food_energy.anaemia_work_pm);
            penalty /= num_bigint::BigInt::from(adults);
            let penalty = u16::try_from(penalty.round().to_integer()).map_err(|_| fail())?;
            if penalty > 0 {
                factors.push((adults, penalty));
            }
        }
        let share = crate::disease::work_share_ppm(adults, &factors).ok_or_else(fail)?;
        for (building_index, building) in place.buildings.iter().enumerate() {
            let workers = building.employment.get(pop_index).ok_or_else(fail)?.workers;
            let held = away
                .get(&(convert(building_index), convert(pop_index)))
                .copied()
                .unwrap_or(0);
            let working = workers.checked_sub(held).ok_or_else(fail)?;
            let loss = working
                .checked_mul(u64::from(1_000_000 - share))
                .ok_or_else(fail)?;
            if !next.accrue_sick_days(building_index, pop_index, loss) {
                return Err(fail());
            }
        }
    }
    place.trade = next;
    Ok(())
}

/// Counts the noon just spent on every started build (the daily step, after the day's starts).
pub(crate) fn count_days_away(place: &mut PlaceState) {
    for index in 0..place.trade.jobs.len() {
        count_job(place, index, &mut BTreeMap::new());
    }
    crate::expedition::count_noon_all(place);
}

/// The hands a completed build releases, by `(building, pop)`, and the pops whose builds are done.
type Completed = (BTreeMap<(u32, u32), u64>, Vec<u32>);

/// Completes the builds whose time is up: the inputs are gone, the vehicle belongs to the trader pop, free, its animal part of it from
/// then on, and the job ends (r5 3.4, 11b.2 rule 4). Returns the hands released, by pop, and the pops whose builds are done, which look
/// again at once (11b.4 rule 14).
fn complete_builds(
    rules: &Rules,
    month: u8,
    quality: u16,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    now: u64,
) -> Result<Completed, DataError> {
    let mut released = BTreeMap::new();
    let mut built = Vec::new();
    let mut index = 0;
    while index < place.trade.jobs.len() {
        let done = place.trade.jobs[index]
            .hands
            .as_ref()
            .is_some_and(|hands| hands.done <= now);
        if !done {
            index += 1;
            continue;
        }
        // A number that cannot be issued is an error before anything is committed, never a duplicate.
        let number = counters.vehicles.checked_add(1).ok_or_else(|| {
            missing_data("trade.vehicles".to_owned(), "vehicle numbers are used up")
        })?;
        counters.vehicles = number;
        let job = place.trade.jobs.remove(index);
        if let Some(hands) = &job.hands {
            let pop = &mut place.pops[hands.pop as usize];
            if !hands.rows.is_empty()
                && !crate::away::return_home(
                    &mut pop.disease_state,
                    &mut pop.condition_states,
                    &hands.rows,
                )
            {
                return Err(missing_data(
                    "trade.hands".into(),
                    "cannot restore disease memberships",
                ));
            }
            crate::switching::offer_flagged_returns(
                rules,
                place,
                hands.pop as usize,
                &hands.rows,
                month,
                quality,
                now,
            )?;
            for (building, count) in &hands.by_building {
                let held: &mut u64 = released.entry((*building, hands.pop)).or_insert(0);
                *held = held.saturating_add(*count);
            }
        }
        let JobKind::Build { vehicle, .. } = job.kind else {
            return Err(missing_data(
                "trade.builds".to_owned(),
                "a job that is not a build holds hands",
            ));
        };
        place.trade.vehicles.push(Vehicle {
            number,
            kind: vehicle,
            pop: job.pop,
            free: true,
            materials: Some(VehicleMaterials {
                goods: job.stock,
                animals: job.animals,
            }),
        });
        built.push(job.pop);
    }
    Ok((released, built))
}

/// Gives the pop `pop` of `place` a vehicle of the rules' `kind`, free and already built with its animal, as the opening does (r141: no
/// inputs, no hands, no herd loses an animal). Returns its number, the next of the economy's.
///
/// # Errors
/// Vehicle numbers used up.
pub(crate) fn give_vehicle(
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    pop: usize,
    kind: usize,
) -> Result<u64, DataError> {
    let number = counters
        .vehicles
        .checked_add(1)
        .ok_or_else(|| missing_data("trade.vehicles".to_owned(), "vehicle numbers are used up"))?;
    counters.vehicles = number;
    place.trade.vehicles.push(Vehicle {
        number,
        kind: convert(kind),
        pop: convert(pop),
        free: true,
        materials: None,
    });
    Ok(number)
}

/// Gives up a job that was not started in time: it holds no people, a live animal goes back as 11b.1 says and the rest stays with it
/// and is on offer, and its goods go back to the trader as room allows (r5 3.4).
fn give_up(rules: &Rules, place: &mut PlaceState, index: usize, now: u64) -> Result<(), DataError> {
    place.trade.jobs[index].given_up = Some(now);
    // A trade job that is given up lets go of the vehicles it reserved (11b.2 rule 5).
    if let JobKind::Trade { plan } = &place.trade.jobs[index].kind {
        for number in &plan.vehicles {
            if let Some(vehicle) = place
                .trade
                .vehicles
                .iter_mut()
                .find(|vehicle| vehicle.number == *number)
            {
                vehicle.free = true;
            }
        }
    }
    for species in 0..rules.herd_species.len() {
        let head = std::mem::take(&mut place.trade.jobs[index].animals[species]);
        if head == 0 {
            continue;
        }
        let pop = place.trade.jobs[index].pop as usize;
        let name = &rules.herd_species[species].animal;
        let fleece = place.trade.jobs[index].fleece.remove(name).unwrap_or(0);
        let (left, left_fleece) = place_head(rules, place, pop, species, head, fleece)?;
        place.trade.jobs[index].animals[species] = left;
        if left_fleece > 0 {
            place.trade.jobs[index]
                .fleece
                .insert(name.clone(), left_fleece);
        }
    }
    Ok(())
}

/// Returns what a given-up job holds of goods to its trader's store as room allows, nothing destroyed, and ends the job when it holds
/// nothing at all.
fn settle_given_up(rules: &Rules, place: &mut PlaceState, index: usize) -> Result<(), DataError> {
    let pop = place.trade.jobs[index].pop as usize;
    for good in 0..rules.goods.len() {
        let units = place.trade.jobs[index].stock[good];
        if units == 0 {
            continue;
        }
        let left = receive_pop(rules, &mut place.pops[pop], good, units)?;
        place.trade.jobs[index].stock[good] = left;
    }
    Ok(())
}

/// Slaughters the animals a given-up job still holds once the set time since it was given up has passed: their meat and hide go to
/// the job's stock, and so back to the trader (r5 3.2).
fn slaughter(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
    now: u64,
) -> Result<(), DataError> {
    let Some(since) = place.trade.jobs[index].given_up else {
        return Ok(());
    };
    if now < since.saturating_add(rules.held_animal_hours) {
        return Ok(());
    }
    for (species, rules_species) in rules.herd_species.iter().enumerate() {
        let head = std::mem::take(&mut place.trade.jobs[index].animals[species]);
        place.trade.jobs[index].fleece.remove(&rules_species.animal);
        for yielded in &rules_species.yields {
            let good = good_index(rules, &yielded.good)?;
            let units = head
                .checked_mul(yielded.units)
                .ok_or_else(|| missing_data("trade.slaughter".to_owned(), "yield overflow"))?;
            place.trade.jobs[index].stock[good] = place.trade.jobs[index].stock[good]
                .checked_add(units)
                .ok_or_else(|| missing_data("trade.slaughter".to_owned(), "yield overflow"))?;
        }
    }
    Ok(())
}

/// One game hour of the trade systems, after the day's step where it is noon (11c.1 rule 2): builds that are done complete, ready jobs
/// start in the order of their numbers, jobs at their give-up hour that did not start are given up, and what a given-up job holds goes
/// back. A job made ready in its give-up hour starts.
///
/// # Errors
/// A malformed saved job or place; the economy is left unchanged.
pub fn run_trade_hour(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
) -> Result<(), DataError> {
    run_hour(rules, state, date, None).map(|_| ())
}

/// Run one trade hour with the map's place qualities for returning worker transfers.
///
/// # Errors
/// Rejects malformed saved trade state without changing the economy.
pub fn run_trade_hour_with_quality(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality: &BTreeMap<String, u16>,
) -> Result<(), DataError> {
    run_hour(rules, state, date, Some(quality)).map(|_| ())
}

/// One game hour of the trade systems as [`run_trade_hour`] has it, followed by the hour's looks (CK-433, 11b.2 rule 4 step 6): every
/// trader that is due, in the order of places and then of pops, looks at the places the network reaches and makes a job if a trip
/// pays. `observer` is told of each look and each plan as it happens, for the evidence's harness and the cases (`&mut ()` watches
/// nothing).
///
/// # Errors
/// A malformed saved job or place, or a way the network cannot give: the hour's jobs and the looks made before the error stand, each
/// whole.
pub fn run_trade_hour_with_looks(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    ways: &mut dyn crate::choose::Ways,
    observer: &mut dyn crate::choose::LookObserver,
) -> Result<(), DataError> {
    run_trade_hour_with_looks_and_quality(rules, state, date, ways, observer, None)
}

/// Run trade and looks with the map's place qualities for returning worker transfers.
///
/// # Errors
/// Rejects malformed saved trade state or a route the network cannot provide.
pub fn run_trade_hour_with_looks_and_quality(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    ways: &mut dyn crate::choose::Ways,
    observer: &mut dyn crate::choose::LookObserver,
    quality: Option<&BTreeMap<String, u16>>,
) -> Result<(), DataError> {
    let built = run_hour(rules, state, date, quality)?;
    if !rules.expedition.looks {
        return Ok(());
    }
    let now = GameTime::from_date(date)
        .map_err(|_| missing_data("trade.hour".to_owned(), "the date is outside the calendar"))?
        .hours();
    crate::choose::run_looks(rules, state, now, &built, ways, observer)
}

/// The hour's builds, jobs and expeditions, without the looks; returns the `(place, pop)` of each build that completed.
fn run_hour(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality: Option<&BTreeMap<String, u16>>,
) -> Result<Vec<(usize, u32)>, DataError> {
    if state
        .places
        .iter()
        .any(|place| place.prices_milli.len() != rules.goods.len())
    {
        let mut next = state.clone();
        crate::rehydrate_market_prices(rules, &mut next)?;
        let result = run_hour(rules, &mut next, date, quality)?;
        *state = next;
        return Ok(result);
    }
    let now = GameTime::from_date(date)
        .map_err(|_| missing_data("trade.hour".to_owned(), "the date is outside the calendar"))?
        .hours();
    // Only a place with a job has anything to do this hour; its changes are worked on a copy and committed together.
    let mut counters = state.trade.clone();
    let mut worked: Vec<(usize, PlaceState)> = Vec::new();
    let mut built = Vec::new();
    for (index, original) in state.places.iter().enumerate() {
        if original.trade.jobs.is_empty() && original.trade.expeditions.is_empty() {
            continue;
        }
        let mut place = original.clone();
        let locks = crate::contracts::PlaceEstateLocks::snapshot(original, &state.contracts)
            .ok_or_else(|| missing_data("trade.estate".into(), "invalid estate locks"))?;
        for pop in hour_of_place(
            rules,
            &mut place,
            &mut counters,
            date,
            now,
            quality
                .and_then(|q| q.get(&original.id))
                .copied()
                .unwrap_or(1000),
            &locks,
        )? {
            built.push((index, pop));
        }
        worked.push((index, place));
    }
    state.trade = counters;
    for (index, place) in worked {
        state.places[index] = place;
    }
    Ok(built)
}

fn hour_of_place(
    rules: &Rules,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    date: Date,
    now: u64,
    quality: u16,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Vec<u32>, DataError> {
    let (mut released, built) = complete_builds(rules, date.month, quality, place, counters, now)?;
    // Expeditions move one hour, arrive and unload, before the day's jobs start (11c.1 rule 2), so the people and vehicles that come
    // home this hour can be hired and reserved by a job that starts in it.
    let came_home =
        crate::expedition::move_expeditions(rules, place, counters, now, date.month, quality)?;
    for (key, count) in came_home {
        let held: &mut u64 = released.entry(key).or_insert(0);
        *held = held.saturating_add(count);
    }
    let waiting: Vec<u64> = place
        .trade
        .jobs
        .iter()
        .filter(|job| job.waiting())
        .map(|job| job.number)
        .collect();
    let first_new = counters.expeditions;
    start_ready_with_locks(rules, place, counters, now, false, locks)?;
    if date.hour == NOON {
        // The noon's count has run in the daily step; a job that starts now has spent this noon too (11c.1 rule 1), but a hand a build
        // has just released was counted at that noon in the build, at the building it worked in, and is one person away for one day,
        // not two: a new job counts only the hands at each building beyond those released from it.
        for number in waiting {
            if let Some(index) = place.trade.jobs.iter().position(|job| job.number == number)
                && place.trade.jobs[index].hands.is_some()
            {
                count_job(place, index, &mut released);
            }
        }
        // The people of an expedition that left in this hour's step are away at this noon too.
        crate::expedition::count_noon_for(place, first_new, &mut released);
    }
    for index in 0..place.trade.jobs.len() {
        let job = &place.trade.jobs[index];
        if job.waiting() && job.made.saturating_add(rules.job_giveup_hours) <= now {
            give_up(rules, place, index, now)?;
        }
    }
    for index in 0..place.trade.jobs.len() {
        slaughter(rules, place, index, now)?;
        if place.trade.jobs[index].given_up.is_some() {
            settle_given_up(rules, place, index)?;
        }
    }
    place.trade.jobs.retain(|job| {
        job.given_up.is_none()
            || job.stock.iter().any(|units| *units > 0)
            || job.animals.iter().any(|head| *head > 0)
    });
    Ok(built)
}

/// The days a building's workers were away since its last payday, by pop, and clears them (the payday has counted them).
pub(crate) fn take_days_away(place: &mut PlaceState, building: usize) -> Vec<u64> {
    let mut away = vec![0_u64; place.pops.len()];
    let keys: Vec<(u32, u32)> = place
        .trade
        .days_away
        .range((convert(building), 0)..=(convert(building), u32::MAX))
        .map(|(key, _)| *key)
        .collect();
    for key in keys {
        if let Some(days) = place.trade.days_away.remove(&key)
            && let Some(slot) = away.get_mut(key.1 as usize)
        {
            *slot = days;
        }
    }
    let sick_keys: Vec<_> = place
        .trade
        .sick_days_millionths
        .range((convert(building), 0)..=(convert(building), u32::MAX))
        .map(|(key, _)| *key)
        .collect();
    for key in sick_keys {
        if let Some(millionths) = place.trade.sick_days_millionths.remove(&key)
            && let Some(slot) = away.get_mut(key.1 as usize)
        {
            *slot = slot.saturating_add(millionths / 1_000_000);
        }
    }
    away
}

impl Canonical for PlaceTrade {
    #[expect(
        clippy::too_many_lines,
        reason = "The trade save writes each state field in canonical order."
    )]
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        encode_length(self.vehicles.len(), out)?;
        for vehicle in &self.vehicles {
            vehicle.number.encode(out)?;
            vehicle.kind.encode(out)?;
            vehicle.pop.encode(out)?;
            vehicle.free.encode(out)?;
            match &vehicle.materials {
                Some(materials) => {
                    true.encode(out)?;
                    materials.goods.encode(out)?;
                    materials.animals.encode(out)?;
                }
                None => false.encode(out)?,
            }
        }
        encode_length(self.jobs.len(), out)?;
        for job in &self.jobs {
            job.number.encode(out)?;
            job.pop.encode(out)?;
            match &job.kind {
                JobKind::Build { vehicle, trip } => {
                    0_u8.encode(out)?;
                    vehicle.encode(out)?;
                    match trip {
                        Some(trip) => {
                            true.encode(out)?;
                            trip.destination.encode(out)?;
                            trip.cargo.encode(out)?;
                            trip.wanted.encode(out)?;
                        }
                        None => false.encode(out)?,
                    }
                }
                JobKind::Trade { plan } => {
                    1_u8.encode(out)?;
                    plan.encode(out)?;
                }
                JobKind::Held { origin } => {
                    2_u8.encode(out)?;
                    origin.encode(out)?;
                }
            }
            job.made.encode(out)?;
            job.need_goods.encode(out)?;
            job.need_animals.encode(out)?;
            job.stock.encode(out)?;
            job.animals.encode(out)?;
            job.fleece.encode(out)?;
            match &job.hands {
                Some(hands) => {
                    true.encode(out)?;
                    hands.pop.encode(out)?;
                    hands.count.encode(out)?;
                    encode_length(hands.by_building.len(), out)?;
                    for (building, count) in &hands.by_building {
                        building.encode(out)?;
                        count.encode(out)?;
                    }
                    hands.rows.encode(out)?;
                    hands.started.encode(out)?;
                    hands.done.encode(out)?;
                    encode_length(hands.paid.len(), out)?;
                    for (good, units) in &hands.paid {
                        good.encode(out)?;
                        units.encode(out)?;
                    }
                }
                None => false.encode(out)?,
            }
            match job.given_up {
                Some(hour) => {
                    true.encode(out)?;
                    hour.encode(out)?;
                }
                None => false.encode(out)?,
            }
        }
        encode_length(self.days_away.len(), out)?;
        for ((building, pop), days) in &self.days_away {
            building.encode(out)?;
            pop.encode(out)?;
            days.encode(out)?;
        }
        encode_length(self.sick_days_millionths.len(), out)?;
        for ((building, pop), amount) in &self.sick_days_millionths {
            building.encode(out)?;
            pop.encode(out)?;
            amount.encode(out)?;
        }
        self.expeditions.encode(out)?;
        encode_length(self.looks.len(), out)?;
        for (pop, look) in &self.looks {
            pop.encode(out)?;
            look.last.encode(out)?;
            match look.rest {
                Some(hour) => {
                    true.encode(out)?;
                    hour.encode(out)?;
                }
                None => false.encode(out)?,
            }
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "One decode of each saved field of a place's trade state, in the order they are encoded."
    )]
    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        let count = input.length()?;
        let mut vehicles = Vec::with_capacity(count);
        for _ in 0..count {
            vehicles.push(Vehicle {
                number: u64::decode(input)?,
                kind: u32::decode(input)?,
                pop: u32::decode(input)?,
                free: bool::decode(input)?,
                materials: if bool::decode(input)? {
                    Some(VehicleMaterials {
                        goods: Vec::<u64>::decode(input)?,
                        animals: Vec::<u64>::decode(input)?,
                    })
                } else {
                    None
                },
            });
        }
        let count = input.length()?;
        let mut jobs = Vec::with_capacity(count);
        for _ in 0..count {
            let number = u64::decode(input)?;
            let pop = u32::decode(input)?;
            let kind = match u8::decode(input)? {
                0 => JobKind::Build {
                    vehicle: u32::decode(input)?,
                    trip: if bool::decode(input)? {
                        Some(Box::new(Trip {
                            destination: u32::decode(input)?,
                            cargo: Vec::<u64>::decode(input)?,
                            wanted: Vec::<u64>::decode(input)?,
                        }))
                    } else {
                        None
                    },
                },
                1 => JobKind::Trade {
                    plan: Box::new(Plan::decode(input)?),
                },
                2 => JobKind::Held {
                    origin: Vec::<u64>::decode(input)?,
                },
                tag => return Err(CanonicalError::BadTag { ty: "JobKind", tag }),
            };
            let made = u64::decode(input)?;
            let need_goods = Vec::<u64>::decode(input)?;
            let need_animals = Vec::<u64>::decode(input)?;
            let stock = Vec::<u64>::decode(input)?;
            let animals = Vec::<u64>::decode(input)?;
            let fleece = BTreeMap::decode(input)?;
            let hands = if bool::decode(input)? {
                let pop = u32::decode(input)?;
                let count = u64::decode(input)?;
                let buildings = input.length()?;
                let mut by_building = Vec::with_capacity(buildings);
                for _ in 0..buildings {
                    by_building.push((u32::decode(input)?, u64::decode(input)?));
                }
                let rows = Vec::<crate::away::AwayRow>::decode(input)?;
                let started = u64::decode(input)?;
                let done = u64::decode(input)?;
                let paid_len = input.length()?;
                let mut paid = Vec::with_capacity(paid_len);
                for _ in 0..paid_len {
                    paid.push((u32::decode(input)?, u64::decode(input)?));
                }
                Some(Hands {
                    pop,
                    count,
                    by_building,
                    rows,
                    started,
                    done,
                    paid,
                })
            } else {
                None
            };
            let given_up = if bool::decode(input)? {
                Some(u64::decode(input)?)
            } else {
                None
            };
            jobs.push(Job {
                number,
                pop,
                kind,
                made,
                need_goods,
                need_animals,
                stock,
                animals,
                fleece,
                hands,
                given_up,
            });
        }
        let count = input.length()?;
        let mut days_away = BTreeMap::new();
        for _ in 0..count {
            let key = (u32::decode(input)?, u32::decode(input)?);
            days_away.insert(key, u64::decode(input)?);
        }
        let count = input.length()?;
        let mut sick_days_millionths = BTreeMap::new();
        for _ in 0..count {
            let key = (u32::decode(input)?, u32::decode(input)?);
            if sick_days_millionths
                .insert(key, u64::decode(input)?)
                .is_some()
            {
                return Err(CanonicalError::BadTag {
                    ty: "PlaceTrade.sick_days_millionths",
                    tag: 0,
                });
            }
        }
        let expeditions = Vec::<Expedition>::decode(input)?;
        let count = input.length()?;
        let mut looks = BTreeMap::new();
        for _ in 0..count {
            let pop = u32::decode(input)?;
            let last = u64::decode(input)?;
            let rest = if bool::decode(input)? {
                Some(u64::decode(input)?)
            } else {
                None
            };
            if looks.insert(pop, Look { last, rest }).is_some() {
                return Err(CanonicalError::BadTag {
                    ty: "PlaceTrade.looks",
                    tag: 0,
                });
            }
        }
        Ok(Self {
            vehicles,
            jobs,
            days_away,
            sick_days_millionths,
            expeditions,
            looks,
        })
    }
}

impl Canonical for TradeCounters {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.vehicles.encode(out)?;
        self.jobs.encode(out)?;
        self.expeditions.encode(out)
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            vehicles: u64::decode(input)?,
            jobs: u64::decode(input)?,
            expeditions: u64::decode(input)?,
        })
    }
}

/// The most person-days a building's pop can have been away between two paydays: 31 days of 2^32 people.
const MOST_DAYS_AWAY: u64 = 31 << 32;

/// The last hour the game calendar reaches: 23:00 on 31 December 9999.
pub(crate) fn last_hour() -> u64 {
    GameTime::from_date(Date {
        year: 9999,
        month: 12,
        day: 31,
        hour: 23,
    })
    .expect("the last hour of the calendar is a date")
    .hours()
}

/// Refuses a saved economy whose vehicles, jobs, hands and days away are outside their domains (CK-431): a same-build save is read by
/// the same code and must not carry a value the trade systems, the payday or the tick would trust. Every index names something that
/// exists; every count is bounded by the people or units it can come from; every hour is within the calendar, and so is every deadline
/// made from it; job and vehicle numbers are unique, below the next number, and the next number can be issued.
///
/// # Errors
/// The first value out of its domain, named by place.
pub fn validate_trade_state(rules: &Rules, state: &EconomyState) -> Result<(), DataError> {
    validate_trade_state_at(rules, state, last_hour())
}

/// [`validate_trade_state`] for a state saved at game hour `now`: no hour of an expedition's trip is after it (CK-432).
///
/// # Errors
/// The first value out of its domain, named by place.
#[expect(
    clippy::too_many_lines,
    reason = "One check for each saved field's domain, in the order the fields are saved, so each is visible beside the others."
)]
pub fn validate_trade_state_at(
    rules: &Rules,
    state: &EconomyState,
    now: u64,
) -> Result<(), DataError> {
    let last = last_hour();
    let in_calendar = |hour: u64, then: u64| hour.checked_add(then).is_some_and(|end| end <= last);
    if state.trade.vehicles == u64::MAX
        || state.trade.jobs == u64::MAX
        || state.trade.expeditions == u64::MAX
    {
        return Err(missing_data(
            "trade.counters".to_owned(),
            "the next vehicle or job number cannot be issued",
        ));
    }
    let mut vehicle_numbers = std::collections::BTreeSet::new();
    let mut job_numbers = std::collections::BTreeSet::new();
    let mut expedition_numbers = std::collections::BTreeSet::new();
    for (place_index, place) in state.places.iter().enumerate() {
        let refuse = |entry: String, problem: &str| {
            missing_data(format!("places.{}.trade.{entry}", place.id), problem)
        };
        let (pops, buildings) = (place.pops.len(), place.buildings.len());
        for vehicle in &place.trade.vehicles {
            if vehicle.kind as usize >= rules.vehicles.len()
                || vehicle.pop as usize >= pops
                || vehicle.number == 0
                || vehicle.number > state.trade.vehicles
                || !vehicle_numbers.insert(vehicle.number)
                || vehicle.materials.as_ref().is_some_and(|m| {
                    rules
                        .vehicles
                        .get(vehicle.kind as usize)
                        .is_none_or(|kind| !valid_materials(rules, kind, m))
                })
            {
                return Err(refuse(
                    format!("vehicles.{}", vehicle.number),
                    "names a kind or pop that does not exist, or a number out of range or used twice",
                ));
            }
        }
        let mut last_job = 0;
        for job in &place.trade.jobs {
            let entry = || format!("jobs.{}", job.number);
            for (name, total) in &job.fleece {
                let Some(index) = rules
                    .herd_species
                    .iter()
                    .position(|species| species.animal == *name)
                else {
                    return Err(refuse(entry(), "has fleece of an unknown species"));
                };
                if u128::from(*total)
                    > u128::from(job.animals.get(index).copied().unwrap_or(0)) * 12_000
                {
                    return Err(refuse(entry(), "fleece exceeds held animals"));
                }
            }
            if job.number <= last_job
                || job.number > state.trade.jobs
                || !job_numbers.insert(job.number)
            {
                return Err(refuse(
                    entry(),
                    "numbers are not unique, increasing and issued",
                ));
            }
            last_job = job.number;
            let vehicle = match &job.kind {
                JobKind::Build { vehicle, trip } => {
                    if let Some(trip) = trip
                        && (trip.destination as usize >= state.places.len()
                            || trip.destination as usize == place_index
                            || [trip.cargo.len(), trip.wanted.len()]
                                .iter()
                                .any(|len| *len != rules.goods.len())
                            || trip
                                .cargo
                                .iter()
                                .chain(&trip.wanted)
                                .any(|units| *units > crate::expedition::MOST_UNITS))
                    {
                        return Err(refuse(
                            entry(),
                            "is built for a trip whose destination or amounts are not those of a plan",
                        ));
                    }
                    *vehicle
                }
                JobKind::Trade { .. } | JobKind::Held { .. } => {
                    crate::expedition::validate_other_job(rules, state, place_index, job, now)?;
                    continue;
                }
            };
            let Some(kind) = rules.vehicles.get(vehicle as usize) else {
                return Err(refuse(entry(), "names a vehicle kind that does not exist"));
            };
            if job.pop as usize >= pops {
                return Err(refuse(entry(), "names a pop that does not exist"));
            }
            let goods = rules.goods.len();
            let species = rules.herd_species.len();
            if [job.need_goods.len(), job.stock.len()]
                .iter()
                .any(|len| *len != goods)
                || [job.need_animals.len(), job.animals.len()]
                    .iter()
                    .any(|len| *len != species)
            {
                return Err(refuse(entry(), "goods and animals do not match the rules"));
            }
            // What a build needs of animals is what its kind is built with; what a job that is not given up has gathered is at most
            // what it needs (a started one has all of it).
            let wanted_animals = rules.herd_species.iter().map(|rules_species| {
                kind.animals
                    .iter()
                    .filter(|animal| animal.species == rules_species.animal)
                    .fold(0_u64, |sum, animal| sum.saturating_add(animal.count))
            });
            if wanted_animals
                .zip(&job.need_animals)
                .any(|(wanted, need)| wanted != *need)
            {
                return Err(refuse(
                    entry(),
                    "needs animals its vehicle is not built with",
                ));
            }
            if job.given_up.is_none()
                && (job
                    .stock
                    .iter()
                    .zip(&job.need_goods)
                    .any(|(have, need)| have > need)
                    || job
                        .animals
                        .iter()
                        .zip(&job.need_animals)
                        .any(|(have, need)| have > need))
            {
                return Err(refuse(entry(), "holds more than it needs"));
            }
            if job.hands.is_some() && job.given_up.is_some() {
                return Err(refuse(entry(), "is both started and given up"));
            }
            if job.given_up.is_none() {
                // What was recorded at the order still meets the vehicle's inputs, whatever good a category was filled from.
                // Each good's recorded need is bounded by what the recipe could ask of that good, so the sums below cannot overflow.
                let ceiling = |index: usize| {
                    kind.inputs.iter().fold(0_u128, |sum, input| {
                        let units = match (&input.category, &input.good) {
                            (Some(category), _) => rules.goods[index]
                                .units_for_category(category, input.amount)
                                .unwrap_or(0),
                            (None, Some(good)) if rules.goods[index].id == *good => {
                                u128::from(input.amount)
                            }
                            _ => 0,
                        };
                        sum.saturating_add(units)
                    })
                };
                if job
                    .need_goods
                    .iter()
                    .enumerate()
                    .any(|(index, need)| u128::from(*need) > ceiling(index))
                {
                    return Err(refuse(
                        entry(),
                        "needs more of a good than its vehicle could ask",
                    ));
                }
                let met = kind
                    .inputs
                    .iter()
                    .all(|input| match (&input.category, &input.good) {
                        (Some(category), _) => {
                            let supplied = rules.goods.iter().zip(&job.need_goods).fold(
                                0_u128,
                                |sum, (good, need)| {
                                    sum.saturating_add(
                                        good.category_supplied(category, u128::from(*need)),
                                    )
                                },
                            );
                            supplied >= u128::from(input.amount) * 1000
                        }
                        (None, Some(good)) => rules
                            .goods
                            .iter()
                            .position(|item| item.id == *good)
                            .is_some_and(|index| job.need_goods[index] >= input.amount),
                        (None, None) => false,
                    });
                if !met {
                    return Err(refuse(entry(), "needs less than its vehicle is built from"));
                }
                // A job that has started has gathered every input.
                if job.hands.is_some()
                    && (job.stock != job.need_goods || job.animals != job.need_animals)
                {
                    return Err(refuse(entry(), "started without all it needs"));
                }
            }
            // Every saved hour is in the calendar. A deadline made from one (the gathering give-up of a waiting job, the slaughter of a
            // given-up one) may fall beyond the calendar's end, where the clock never reaches it; the arithmetic that makes it saturates.
            if !in_calendar(job.made, 0)
                || job
                    .given_up
                    .is_some_and(|hour| hour < job.made || !in_calendar(hour, 0))
            {
                return Err(refuse(entry(), "has an hour outside the calendar"));
            }
            if let Some(hands) = &job.hands {
                let held = hands
                    .by_building
                    .iter()
                    .try_fold(0_u64, |sum, (_, count)| sum.checked_add(*count));
                let ordered = hands
                    .by_building
                    .windows(2)
                    .all(|pair| pair[0].0 < pair[1].0);
                // The buildings were charged when the build started; people have changed since, so only what cannot change is checked.
                let placed = hands.by_building.iter().all(|(_, count)| *count > 0);
                if hands.pop as usize >= pops
                    || hands.count != kind.hands
                    || held.is_none_or(|held| held > hands.count)
                    || !ordered
                    || !placed
                    || !crate::away::valid_rows(
                        &place.pops[hands.pop as usize].disease_state,
                        place.pops[hands.pop as usize].condition_states.as_ref(),
                        &hands.rows,
                        hands.count,
                        &hands.by_building,
                    )
                    || hands
                        .by_building
                        .iter()
                        .any(|(building, _)| *building as usize >= buildings)
                    || hands
                        .paid
                        .iter()
                        .any(|(good, units)| *good as usize >= goods || *units == 0)
                    || hands.started < job.made
                    || !in_calendar(hands.started, 0)
                    || hands.done != hands.started.saturating_add(u64::from(kind.build_hours))
                {
                    return Err(refuse(
                        entry(),
                        "holds hands that do not exist, add up, or fit the build and the calendar",
                    ));
                }
            }
        }
        crate::expedition::validate_expeditions(
            rules,
            state,
            place_index,
            &mut expedition_numbers,
            now,
        )?;
        // A look is of a pop that exists, at an hour the clock has reached, and a pending look is after it and within the calendar.
        for (pop, look) in &place.trade.looks {
            if *pop as usize >= pops
                || look.last > now.min(last)
                || look
                    .rest
                    .is_some_and(|rest| rest < look.last || !in_calendar(rest, 0))
            {
                return Err(refuse(
                    "looks".to_owned(),
                    "names a pop that does not exist, a look that has not happened, or a pending look before its last",
                ));
            }
        }
        // Days away are person-days since a building's last payday, kept after the people they were of have changed (a worker who built a
        // cart and died keeps the days until the payday), so they are bounded by what no population reaches, a month of every person the
        // game can hold, which also keeps every sum of them inside 64 bits.
        for ((building, pop), days) in &place.trade.days_away {
            if *building as usize >= buildings
                || *pop as usize >= pops
                || *days == 0
                || *days > MOST_DAYS_AWAY
            {
                return Err(refuse(
                    "days_away".to_owned(),
                    "names a building or pop that does not exist, or more days than any population could have been away",
                ));
            }
        }
        for ((building, pop), amount) in &place.trade.sick_days_millionths {
            if *building as usize >= buildings
                || *pop as usize >= pops
                || *amount == 0
                || *amount > MOST_DAYS_AWAY * 1_000_000
            {
                return Err(refuse(
                    "sick_days_millionths".to_owned(),
                    "names an invalid building or pop, or has an invalid loss",
                ));
            }
        }
    }
    Ok(())
}
