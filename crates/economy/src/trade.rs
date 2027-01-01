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

use crate::expedition::{Expedition, Plan};
use crate::{DataError, Rules};
use serde::Deserialize;
use std::collections::BTreeMap;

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
    /// The good that a given vehicle counts as made of where its place has none of the category (CK-882).
    #[serde(default)]
    pub default: Option<String>,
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

/// What a stretch of travel uses up (T23).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VehicleWear {
    /// The good used up.
    pub good: String,
    /// Whole units for each stretch.
    pub units: u64,
    /// The hours of movement in a stretch; none for the expedition rules' `wear_hours` (CK-741).
    #[serde(default)]
    pub hours: Option<u64>,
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
    /// The hours of movement for which it uses up its wear once.
    #[must_use]
    pub fn wear_hours(&self, rules: &Rules) -> u64 {
        self.wear.hours.unwrap_or(rules.expedition.wear_hours)
    }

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
            let ok = match (&input.category, &input.good, &input.default) {
                (Some(category), None, Some(default)) => rules.goods.iter().any(|good| {
                    good.id == *default && good.units_for_category(category, 1).is_some()
                }),
                (None, Some(good), None) => rules.goods.iter().any(|item| item.id == *good),
                _ => false,
            };
            if !ok || input.amount == 0 {
                return Err(refuse(
                    "inputs",
                    "an input names one category with a good of it as its default, or one good, and an amount",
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
        if self.wear.hours == Some(0) {
            return Err(refuse("wear", "its hours must be positive"));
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
        /// What it is to be made of. The job's need of goods is their sum.
        parts: BuildParts,
    },
    /// Find the animals that the team of a vehicle lacks, and put them to it (CK-882). It needs no goods and no hands.
    Replace {
        /// The vehicle's number.
        vehicle: u64,
        /// Its kind, an index into the rules' vehicles. It bounds what the order can have held when the vehicle is gone.
        of: u32,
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
    /// The place the trader's rotation through the markets outside its fullest six has reached, by its index in the economy; none until
    /// its first look at eight markets only (CK-653).
    pub rotation: Option<u32>,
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
    /// How its animals stand, by species (CK-886).
    pub conditions: crate::herd_condition::Conditions,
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

    /// Whether a build has lost animals to hunger since it started.
    pub(crate) fn lost_animals(&self) -> bool {
        self.hands.is_some() && self.animals != self.need_animals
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
#[derive(Clone, Default, PartialEq, Eq)]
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
    /// This month's effective worked millionth-days by building, pop and job (CK-519 §3.4).
    pub worked_days_millionths: BTreeMap<(u32, u32, String), u64>,
    /// The expeditions of the place's pops that are away, in the order they were made (CK-432). Saved.
    pub expeditions: Vec<Expedition>,
    /// When each pop last looked at the places it might trade with, by the pop's slot; a pop with no entry has never looked (CK-433).
    /// Saved.
    pub looks: BTreeMap<u32, Look>,
    /// Saved spoilage age of each waiting job's stock, keyed by job number.
    pub(crate) job_spoilage: BTreeMap<u64, crate::spoilage::Ages>,
    /// What the place held when the last noon closed, or at the start: units of each good in rules order, with the heads in its building
    /// herds for a live animal good. Every place has one or none has. Saved, and never compared with what is held now (CK-653).
    pub(crate) market_report: Option<Vec<u64>>,
    /// The vehicles that homes took apart in the last 30 days, in that order, for their panels. Saved.
    pub taken_apart: Vec<TakenApart>,
    /// Boats of levels that are gone, by the kind of pop they fall to and the kind of vehicle, until the step that took the levels
    /// stands and they are numbered (CK-740). Always empty between steps, and not saved.
    freed_boats: Vec<(&'static str, u32)>,
    /// Animals of vehicles that the meals took apart which found no room, held on offer, until the meals stand and [`apart::number_held`]
    /// numbers them. Always empty between steps, and not saved.
    unnumbered: Vec<Job>,
    /// Away cohorts of expeditions temporarily staged out of `expeditions` for a noon market's
    /// parallel group phase, so the home place still subtracts their crew from household staffing
    /// and daily orders while they trade. Always empty between steps, and not saved.
    pub(crate) staged_away: Vec<crate::expedition::Group>,
}

#[expect(
    clippy::missing_fields_in_debug,
    reason = "Transient staged_away and unnumbered are excluded from Debug to preserve the state trace digest."
)]
impl std::fmt::Debug for PlaceTrade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = f.debug_struct("PlaceTrade");
        shown
            .field("vehicles", &self.vehicles)
            .field("jobs", &self.jobs)
            .field("days_away", &self.days_away)
            .field("sick_days_millionths", &self.sick_days_millionths)
            .field("worked_days_millionths", &self.worked_days_millionths)
            .field("expeditions", &self.expeditions)
            .field("looks", &self.looks)
            .field("job_spoilage", &self.job_spoilage)
            .field("market_report", &self.market_report)
            .field("freed_boats", &self.freed_boats);
        if !self.taken_apart.is_empty() {
            shown.field("taken_apart", &self.taken_apart);
        }
        shown.finish()
    }
}

impl PlaceTrade {
    /// Keep the boats of levels that are being taken away, for [`lifecycle::give_freed_boats`].
    pub(crate) fn free_boats(&mut self, owner: &'static str, kinds: impl IntoIterator<Item = u32>) {
        self.freed_boats
            .extend(kinds.into_iter().map(|kind| (owner, kind)));
    }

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
    #[must_use]
    pub fn held(&self, pop: usize) -> u64 {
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

mod apart;
mod attendance;
mod canonical;
mod hands;
mod lifecycle;
mod market_report;
mod replacement;
mod stock;
mod validation;
mod vehicle;
mod wages;

pub use apart::TakenApart;
pub(crate) use apart::{Need, let_go, number_held, take_apart, to_take_apart};

pub(crate) use stock::deliver_good;
pub(crate) use stock::fill_job_with_locks;
pub(crate) use stock::good_index;
pub(crate) use stock::in_harness;
pub(crate) use stock::lack_of;
pub(crate) use stock::lacks;
pub(crate) use stock::own_lots;
pub(crate) use stock::place_head;
#[cfg(test)]
pub(crate) use stock::take;
#[cfg(test)]
pub(crate) use stock::take_waiting;
pub(crate) use stock::take_waiting_with_locks;
#[cfg(test)]
pub(crate) use stock::try_take;
pub(crate) use stock::{preview_take_ages, preview_take_for_vehicle, wants_food};

pub use vehicle::{BuildParts, Vehicle};
pub(crate) use vehicle::{is_here, recovered, units_of};

pub(crate) use wages::hand_buildings;
#[cfg(test)]
pub(crate) use wages::pay_from;
pub(crate) use wages::pay_from_with_locks;
pub(crate) use wages::pop_wage;
pub(crate) use wages::record_hired_wage;
pub(crate) use wages::{WageOrder, wage_goods_in, wage_goods_with_locks};

pub(crate) use hands::free_hand_count;
pub(crate) use hands::held_job_counts;
pub(crate) use hands::plan_reserve_hands;
pub(crate) use hands::reserve_hands;

pub(crate) use lifecycle::end_unstarted_jobs;
pub(crate) use lifecycle::give_freed_boats;
pub(crate) use lifecycle::give_vehicle;
pub use lifecycle::run_trade_hour;
pub use lifecycle::run_trade_hour_with_looks;
pub use lifecycle::run_trade_hour_with_looks_and_quality;
pub use lifecycle::run_trade_hour_with_quality;
pub(crate) use lifecycle::start_new_job;
#[cfg(test)]
pub(crate) use lifecycle::start_ready;
pub(crate) use lifecycle::start_ready_with_locks;

pub(crate) use attendance::accumulate_sick_days;
pub(crate) use attendance::count_days_away;
pub(crate) use attendance::take_days_away;

pub(crate) use market_report::{open_market_reports, refresh_market_reports};

pub use validation::validate_trade_state;
pub use validation::validate_trade_state_at;
pub(crate) use validation::{MOST_DAYS_AWAY, last_hour};

#[cfg(test)]
mod tests;
