//! Trade, part D: choosing a trade (CK-433; trade spec section 8 with rules 11b.4, 11c.3 and 11d.2, and r5 3.5).
//!
//! Each trader keeps the hour it last looked and looks again when it is due: 720 hours after its last look, 12 hours after an expedition
//! of its has unloaded, the hour a vehicle it was building is done, or when it never has (r134). A look **evaluates exactly** every place
//! the network reaches from home but its neighbours (11d.2 rule 3): for each, the plans of rule 12, each worked as the trip would be,
//! with its clipped itineraries out and back at the pace its load gives, the supplies it needs by a fixed point (rule 4), the noon wait,
//! the forecast from the destination's funded demand and day prices, and what the trip gains. The cheapest plan of a destination is
//! kept (T22), the destination with the greatest gain wins, and the trip is made a job if it gains (T4) or a vehicle is built for it if
//! the year's gain pays for the vehicle (T13).
//!
//! The network is the application's: this module asks it for itineraries through [`Ways`] and never sees the map.

use num_bigint::BigInt;
use num_rational::BigRational;
mod forecast;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::expedition::{
    ExpeditionVehicle, Hours, Leg, Mode, Phase, Plan, assign_leg, pace_of, species_of, ticks_of,
    whole,
};
use crate::swap;
use crate::trade::{self, Look, Trip};
use crate::{DataError, EconomyState, PlaceState, Rules, missing_data};

/// What moves a plan, which says which profile its way is found for: the profile of its boat if it has one (a boat's profile reaches
/// the land as well, by the approach to a landing), else the cart's (a land vehicle or people on foot), and whether it may use only
/// water (11c.3 rule 10).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Party {
    /// The travel profile's id.
    pub profile: String,
    /// Whether the plan is a boat alone: its way has no land leg (CK-402 r10 rule 1).
    pub boat_only: bool,
}

/// Which way of a trip is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// From home to the destination.
    Out,
    /// From the destination to home.
    Back,
}

/// The pace a party moves at on each mode for the load it carries, in thousandths of walking pace (the speeds of a mode scaled by it,
/// 11b.3 rule 6). A mode the party cannot go by with the load has none, which is written 0: the search leaves it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Paces {
    /// On land.
    pub land: u32,
    /// On water.
    pub water: u32,
}

impl Paces {
    /// The same pace on both modes.
    #[must_use]
    pub const fn uniform(pace_pm: u32) -> Self {
        Self {
            land: pace_pm,
            water: pace_pm,
        }
    }

    /// The pace on a mode.
    #[must_use]
    pub const fn on(self, mode: Mode) -> u32 {
        match mode {
            Mode::Land => self.land,
            Mode::Water => self.water,
        }
    }
}

/// The modes a way of one kind of travel may use (CK-465): on land only, on water only, or on both. With the party it is the kind of travel
/// a way is asked for: what the shape of a plan allows for that direction, fixed before any cargo, supplies or return load is known. A
/// load never changes it, and so never changes the route (the usual route of the kind, [`Ways::journey`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Modes {
    /// Land legs are allowed.
    pub land: bool,
    /// Water legs are allowed.
    pub water: bool,
}

impl Modes {
    /// Land only.
    pub const LAND: Self = Self {
        land: true,
        water: false,
    };
    /// Water only.
    pub const WATER: Self = Self {
        land: false,
        water: true,
    };
    /// Land and water.
    pub const BOTH: Self = Self {
        land: true,
        water: true,
    };

    /// Whether a mode is allowed.
    #[must_use]
    pub const fn allows(self, mode: Mode) -> bool {
        match mode {
            Mode::Land => self.land,
            Mode::Water => self.water,
        }
    }

    /// The paces the usual route is found at: walking pace (1000) on every allowed mode and none on a mode that is not (CK-465 rule 2).
    #[must_use]
    pub const fn usual_paces(self) -> Paces {
        Paces {
            land: if self.land { 1000 } else { 0 },
            water: if self.water { 1000 } else { 0 },
        }
    }
}

/// One way of a trip as the network gives it: the clipped legs and the point it ends at (11b.3 rule 10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Journey {
    /// The legs, in the order they are travelled.
    pub legs: Vec<Leg>,
    /// The point the way ends at, in fixed-point map units.
    pub arrival: [i64; 2],
}

impl Journey {
    /// The hours of the way at the paces: each leg at the pace of its own mode.
    #[must_use]
    pub fn hours(&self, paces: Paces) -> Hours {
        let mut hours = crate::expedition::HoursTotal::new();
        for leg in &self.legs {
            hours.add(leg, paces.on(leg.mode));
        }
        hours.total()
    }
}

/// A pace on each mode that no plan of any shape exceeds (CK-460): a network that bounds a trader's trips by the hours they take needs
/// the fastest a trip can be timed at. A pace is the least of the paces offered (11c.2 rule 4: each moving vehicle's base pace lowered by
/// its load and its crew, the walkers' pace, each driven species' pace, lowered again by half when the supplies are gone, and at least
/// 1), so it never exceeds the greatest base pace offered: a land vehicle's, the walkers', a driven species' or, by default, walking.
/// A boat's pace is the walking pace's thousand lowered by its load and crew, and no walker or herd is paced on water.
#[must_use]
pub fn fastest_paces(rules: &Rules) -> Paces {
    let walking = rules.expedition.walking_pace_pm;
    let land = rules
        .vehicles
        .iter()
        .filter_map(|kind| kind.land_pace_pm)
        .chain(rules.expedition.animals.iter().map(|animal| animal.pace_pm))
        .fold(walking, u32::max);
    Paces {
        land,
        water: walking,
    }
}

/// The travel network as a trader's look needs it (CK-402 through the application). Places are named by their ids.
pub trait Ways {
    /// Whether two places are neighbours: under twice the visiting radius apart in a straight line (rule 9 of part E).
    fn neighbours(&self, a: &str, b: &str) -> bool;

    /// Every place the network reaches from `home` for a party, in a fixed order, and from which it reaches home (11d.2 rule 3: the
    /// places a forward search from home and a reverse search into it both reach, with no time cut-off, which is what a look that is
    /// left with no place to evaluate reads its reason from; [`Self::candidates`] is what a look evaluates).
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn destinations(&mut self, home: &str, party: &Party) -> Result<Vec<String>, String>;

    /// The places of [`Self::destinations`] a look of `party` from `home` with a limit of `limit_hours` evaluates (CK-478 rule 8, the quick
    /// first test): a place is left out when the whole seconds the network stores for its round trip, centre to centre and untrimmed, are
    /// over the limit and a margin at the fastest paces `fastest`. The noon wait is counted as nothing. It is a rule of the game and not a
    /// bound to be proved: a place left out is not a destination of that look, also where a trimmed way would have fitted. `None` when the
    /// network has no such test, and the look then evaluates every place [`Self::destinations`] gives.
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn candidates(
        &mut self,
        _home: &str,
        _party: &Party,
        _fastest: Paces,
        _limit_hours: u64,
    ) -> Result<Option<Vec<String>>, String> {
        Ok(None)
    }

    /// The usual route between `home` and `other` for a kind of travel (CK-465 rule 2): the clipped quickest way for the party at walking
    /// pace (1000) on every mode `modes` allows and none on a mode it does not ([`Modes::usual_paces`]), with the stretches' states of
    /// the moment. Out is from home, back is from `other`, each its own route. A load changes how long the route takes ([`Journey::hours`]
    /// at the paces of the load) and never which route it is, so nothing but the kind is asked. `None` when there is none.
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn journey(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String>;

    /// The same route as [`Self::journey`] with the points its legs run through frozen (what a plan carries, and a position after a save
    /// is read from). A look asks it only for the route it chooses: freezing the geometry of every candidate's route would be most of what
    /// looking costs, and the time of a route does not depend on it.
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn freeze(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
        modes: Modes,
        way: Way,
    ) -> Result<Option<Journey>, String>;

    /// The hours of the clipped one-way way from `home` to `other` for a party at walking pace on every mode (the opening reads the
    /// nearness of a producer from it), or none when the places are not connected for the party. A way that lies wholly within the
    /// visiting radius of home takes no time. The default reads the way [`Self::journey`] gives; a network whose journey refuses such a
    /// way says what it takes here.
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn clipped_hours(
        &mut self,
        home: &str,
        other: &str,
        party: &Party,
    ) -> Result<Option<Hours>, String> {
        Ok(self
            .journey(home, other, party, Modes::BOTH, Way::Out)?
            .map(|journey| journey.hours(Paces::uniform(1000))))
    }

    /// Whether the way out from `home` to `other` for a party is left out of the opening's nearness (CK-478 rule 8): the opening reads the
    /// nearness of a producer from [`Self::clipped_hours`] and gives a share only to one within a threshold `hours`, and a way whose
    /// stored whole seconds are over that threshold (in seconds, rounded up) and a margin is left out without being trimmed. `false` is "not
    /// left out". The default leaves nothing out.
    ///
    /// # Errors
    /// A message when the network cannot be searched.
    fn farther_than(
        &mut self,
        _home: &str,
        _other: &str,
        _party: &Party,
        _hours: &Hours,
    ) -> Result<bool, String> {
        Ok(false)
    }

    /// Whether `place` is on an island, which the network reaches only by sea (the opening's fleets, r141 and r142). A network with no
    /// islands says no.
    fn island(&self, _place: &str) -> bool {
        false
    }
}

/// What happens in a look, for whoever watches: the evidence's harness and the cases. The economy keeps no counters of its own; it
/// reports each of these as it happens to the observer it is given (`()` watches nothing), so what looking cost is the harness's to
/// tally (11d.2 rule 3: the due traders, the destinations and plans evaluated).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookEvent {
    /// A trader looks, and why it was due (coincident triggers are one look).
    Look {
        /// It had never looked.
        first: bool,
        /// 720 hours had passed since its last look.
        timer: bool,
        /// Its pending rest look's hour came.
        rest: bool,
        /// A vehicle it was building was done.
        build: bool,
    },
    /// A destination is evaluated.
    Destination,
    /// A plan is worked in full.
    Plan,
    /// A plan is refused before the exchange is worked: its time, its load, its people or nothing to be had.
    Refused,
    /// A trade job is made.
    Trade,
    /// A vehicle build is made.
    Build,
}

/// Whoever watches the looks.
pub trait LookObserver {
    /// Sees one event.
    fn observe(&mut self, event: LookEvent);

    /// Whether the observer keeps the look trace (CK-455, section 1): the lines are built only when it does, so a game that watches
    /// nothing pays nothing for them.
    fn tracing(&self) -> bool {
        false
    }

    /// One line of the look trace, a canonical text with no timings or search counters in it.
    fn trace(&mut self, _line: &str) {}
}

impl LookObserver for () {
    fn observe(&mut self, _event: LookEvent) {}
}

/// The counts of the looks an observer has seen, for the evidence and the cases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LookReport {
    /// Traders that looked.
    pub looks: u64,
    /// Of them, those whose look was due by the timer.
    pub by_timer: u64,
    /// Those due by the rest after an expedition.
    pub by_rest: u64,
    /// Those due because a vehicle they were building was done.
    pub by_build: u64,
    /// Those that had never looked.
    pub by_first: u64,
    /// Destinations evaluated, over all the looks and all the parties.
    pub destinations: u64,
    /// The destinations the look being watched has evaluated so far (CK-460: how many places a look is given).
    pub in_this_look: u64,
    /// The most destinations any look evaluated.
    pub most_destinations: u64,
    /// Plans worked in full.
    pub plans: u64,
    /// Plans refused before the exchange was worked.
    pub refused: u64,
    /// Trade jobs made.
    pub trades: u64,
    /// Vehicle builds made.
    pub builds: u64,
}

impl LookObserver for LookReport {
    fn observe(&mut self, event: LookEvent) {
        match event {
            LookEvent::Look {
                first,
                timer,
                rest,
                build,
            } => {
                self.looks += 1;
                self.by_first += u64::from(first);
                self.by_timer += u64::from(timer);
                self.by_rest += u64::from(rest);
                self.by_build += u64::from(build);
                self.in_this_look = 0;
            }
            LookEvent::Destination => {
                self.destinations += 1;
                self.in_this_look += 1;
                self.most_destinations = self.most_destinations.max(self.in_this_look);
            }
            LookEvent::Plan => self.plans += 1,
            LookEvent::Refused => self.refused += 1,
            LookEvent::Trade => self.trades += 1,
            LookEvent::Build => self.builds += 1,
        }
    }
}

/// A look report that also keeps the look trace (CK-455, section 1): one canonical line for each look and for what it made or changed,
/// with no timings and no search or refusal counters in it. The evidence's harness and the cases that compare traces watch with it.
#[derive(Clone, Debug, Default)]
pub struct LookTrace {
    /// The counts, as a [`LookReport`] has them.
    pub report: LookReport,
    /// The trace, a line (ended by a newline) for each record.
    pub text: String,
}

impl LookObserver for LookTrace {
    fn observe(&mut self, event: LookEvent) {
        self.report.observe(event);
    }

    fn tracing(&self) -> bool {
        true
    }

    fn trace(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push('\n');
    }
}

impl LookReport {
    /// Adds another hour's counts.
    pub fn add(&mut self, other: &Self) {
        self.looks += other.looks;
        self.by_timer += other.by_timer;
        self.by_rest += other.by_rest;
        self.by_build += other.by_build;
        self.by_first += other.by_first;
        self.destinations += other.destinations;
        self.most_destinations = self.most_destinations.max(other.most_destinations);
        self.plans += other.plans;
        self.refused += other.refused;
        self.trades += other.trades;
        self.builds += other.builds;
    }
}

/// Why a trader looks this hour; coincident triggers make one look (11c.3 rule 12).
#[derive(Clone, Copy, Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "The four triggers are independent and a look can have several at once."
)]
struct Due {
    first: bool,
    timer: bool,
    rest: bool,
    build: bool,
}

impl Due {
    fn any(self) -> bool {
        self.first || self.timer || self.rest || self.build
    }
}

fn due_of(rules: &Rules, place: &PlaceState, pop: usize, now: u64, built: bool) -> Due {
    let mut due = Due {
        build: built,
        ..Due::default()
    };
    match place.trade.looks.get(&trade::convert(pop)) {
        None => due.first = true,
        Some(look) => {
            due.timer = now >= look.last.saturating_add(rules.expedition.look_hours);
            due.rest = look.rest.is_some_and(|rest| now >= rest);
        }
    }
    due
}

/// A place's vehicles, jobs and expeditions, one text each, for the look trace to find what a look made or changed.
fn trade_snapshot(place: &PlaceState) -> Vec<String> {
    let trade = &place.trade;
    trade
        .vehicles
        .iter()
        .map(|vehicle| format!("vehicle {vehicle:?}"))
        .chain(trade.jobs.iter().map(|job| format!("job {job:?}")))
        .chain(
            trade
                .expeditions
                .iter()
                .map(|expedition| format!("expedition {expedition:?}")),
        )
        .collect()
}

/// Writes to the look trace what a look made or changed at its place since `before` (the jobs, expeditions and vehicles that are new
/// or differ).
fn trace_changes(observer: &mut dyn LookObserver, before: &[String], place: &PlaceState) {
    for line in trade_snapshot(place) {
        if !before.contains(&line) {
            observer.trace(&format!("  made-or-changed place={} {line}", place.id));
        }
    }
}

/// The hour's looks, in the order of places and then of pops (11b.2 rule 4 step 6): each trader that is due looks once, its last look
/// is set to this hour and any pending rest look is cleared, and a job or a build is made if the look finds a trip worth it. `built`
/// are the `(place, pop)` of the builds that completed this hour.
///
/// # Errors
/// A malformed state or a way the network cannot give. Each look is whole; those made before the error stand.
pub(crate) fn run_looks(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
    built: &[(usize, u32)],
    ways: &mut dyn Ways,
    observer: &mut dyn LookObserver,
) -> Result<(), DataError> {
    let built: BTreeSet<(usize, u32)> = built.iter().copied().collect();
    for place in 0..state.places.len() {
        for pop in 0..state.places[place].pops.len() {
            let due = due_of(
                rules,
                &state.places[place],
                pop,
                now,
                built.contains(&(place, trade::convert(pop))),
            );
            if !due.any() {
                continue;
            }
            observer.observe(LookEvent::Look {
                first: due.first,
                timer: due.timer,
                rest: due.rest,
                build: due.build,
            });
            // Every look, whatever it finds, sets its last look and clears the pending rest look (rule 4).
            state.places[place].trade.looks.insert(
                trade::convert(pop),
                Look {
                    last: now,
                    rest: None,
                },
            );
            let decision = Looker {
                rules,
                state,
                now,
                ways,
                observer: &mut *observer,
                opening: false,
                reason: "",
                chosen: None,
            }
            .look(place, pop)?;
            let before = observer
                .tracing()
                .then(|| trade_snapshot(&state.places[place]));
            match decision {
                Some(Decision::Trade(plan)) => {
                    state.order_trade(rules, place, pop, *plan, now)?;
                    observer.observe(LookEvent::Trade);
                    trade::start_new_job(rules, state, place, now)?;
                }
                Some(Decision::Build { kind, trip }) => {
                    state.order_build_for(rules, place, pop, kind, Some(*trip), now)?;
                    observer.observe(LookEvent::Build);
                    trade::start_new_job(rules, state, place, now)?;
                }
                Some(Decision::Given { .. }) => {
                    return Err(missing_data(
                        "trade.look".to_owned(),
                        "a look outside the opening gave a vehicle",
                    ));
                }
                None => {}
            }
            if let Some(before) = &before {
                trace_changes(observer, before, &state.places[place]);
            }
        }
    }
    Ok(())
}

/// What the opening's first looks made, for the report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FirstLooks {
    /// The traders that looked, in the order they did.
    pub order: Vec<(usize, u32)>,
    /// Those whose look made no job.
    pub idle: Vec<(usize, u32)>,
    /// Trade jobs made, vehicles given with them, and the trips that started at once, as expeditions part way out.
    pub jobs: u64,
    /// Vehicles given because a chosen plan lacked them.
    pub given: u64,
    /// Expeditions started part way out, with the hours each has travelled.
    pub started: Vec<(usize, u64, u64)>,
}

/// The opening's first looks (CK-434, part F, 11c.5 rule 19): every trader of `order` looks once, in that order, at hour `now` (the hour
/// before the first tick): the chooser runs as part D has it with each plan's vehicles either the trader's own and free or new and free,
/// ranked by what a year of the trip costs (a new vehicle's price once), a vehicle of its own before one given on a tie. A plan chosen
/// that lacks a vehicle is given it, already built; the job it makes starts at once if it can, and a trip that starts is put part way
/// out by `draw(place id, pop slot)` per-mille (11b.6 rule 24). Every look sets the trader's last look to `stamp`, the hour of the first
/// tick (the designer's intent: a first look that makes a job has last look S), while `now` is the hour before it that stages the trips.
///
/// # Errors
/// A malformed state or a way the network cannot give; the looks made before the error stand.
#[expect(
    clippy::too_many_arguments,
    reason = "The opening's hour, the look timestamp, the order, the network, the observer and the draw are each a separate input."
)]
pub(crate) fn run_first_looks(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
    stamp: u64,
    order: &[(usize, usize)],
    ways: &mut dyn Ways,
    observer: &mut dyn LookObserver,
    draw: &dyn Fn(&str, u32) -> u64,
) -> Result<FirstLooks, DataError> {
    let mut report = FirstLooks::default();
    for &(place, pop) in order {
        let slot = trade::convert(pop);
        observer.observe(LookEvent::Look {
            first: true,
            timer: false,
            rest: false,
            build: false,
        });
        state.places[place].trade.looks.insert(
            slot,
            Look {
                last: stamp,
                rest: None,
            },
        );
        report.order.push((place, slot));
        let decision = Looker {
            rules,
            state,
            now,
            ways,
            observer: &mut *observer,
            opening: true,
            reason: "",
            chosen: None,
        }
        .look(place, pop)?;
        let snapshot = observer
            .tracing()
            .then(|| trade_snapshot(&state.places[place]));
        let plan = match decision {
            Some(Decision::Trade(plan)) => *plan,
            Some(Decision::Given { plan, held }) => {
                let mut plan = *plan;
                let mut counters = state.trade.clone();
                let mut numbers = Vec::with_capacity(held.len());
                for (kind, number) in held {
                    numbers.push(if let Some(number) = number {
                        number
                    } else {
                        report.given += 1;
                        trade::give_vehicle(&mut state.places[place], &mut counters, pop, kind)?
                    });
                }
                state.trade = counters;
                plan.vehicles = numbers;
                plan
            }
            Some(Decision::Build { .. }) => {
                return Err(missing_data(
                    "trade.opening".to_owned(),
                    "the opening's look chose to build",
                ));
            }
            None => {
                report.idle.push((place, slot));
                continue;
            }
        };
        state.order_trade(rules, place, pop, plan, now)?;
        observer.observe(LookEvent::Trade);
        report.jobs += 1;
        let before = state.trade.expeditions;
        trade::start_new_job(rules, state, place, now)?;
        // Each trip that started puts itself part way out at its trader's own draw.
        for number in before + 1..=state.trade.expeditions {
            let trader = state.places[place]
                .trade
                .expeditions
                .iter()
                .find(|expedition| expedition.number == number)
                .map(|expedition| expedition.trader)
                .ok_or_else(|| {
                    missing_data(
                        "trade.opening".to_owned(),
                        "a trip that started is not among the place's expeditions",
                    )
                })?;
            let id = state.places[place].id.clone();
            let hours = crate::expedition::advance_opening(
                rules,
                &mut state.places[place],
                number,
                draw(&id, trader),
                now,
            )?;
            report.started.push((place, number, hours));
            observer.trace(&format!(
                "  started-part-way-out place={} expedition={number} hours={hours}",
                state.places[place].id
            ));
        }
        if let Some(snapshot) = &snapshot {
            trace_changes(observer, snapshot, &state.places[place]);
        }
    }
    Ok(report)
}

/// What a look decides.
enum Decision {
    /// Carry out a plan with vehicles the trader has free, or on foot.
    Trade(Box<Plan>),
    /// Build a vehicle of the kind for a trip.
    Build { kind: usize, trip: Box<Trip> },
    /// The opening's choice with a vehicle the trader lacks: carry out the plan with the vehicles of `held`, in the plan's order, each
    /// as `(kind, number)` where the number is the trader's own free vehicle's, or none for one that is given, already built (r141).
    Given {
        plan: Box<Plan>,
        held: Vec<(usize, Option<u64>)>,
    },
}

/// The kinds of crew a plan may be made with (rule 12).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Crew {
    Full,
    Fewest,
    /// On foot, this many people.
    Foot(u64),
}

/// A vehicle of a plan: its kind, and its number if the trader has it free, or none if the plan would have it built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    kind: usize,
    number: Option<u64>,
}

/// One shape of plan (rule 12): the vehicles and the crew. A destination is tried with each.
#[derive(Clone, Debug)]
struct Shape {
    land: Option<Held>,
    boat: Option<Held>,
    crew: Crew,
    boat_only: bool,
    /// The one mode the way out (or the way back) is restricted to, for a land vehicle with a boat: that direction's load is fitted to the
    /// mode alone, so a way wholly on land (or wholly on water) needs its load to assign on that mode only, each direction by its own
    /// itinerary's legs (11d.2).
    out_only: Option<Mode>,
    back_only: Option<Mode>,
}

impl Shape {
    fn held(&self) -> impl Iterator<Item = &Held> {
        self.land.iter().chain(self.boat.iter())
    }

    fn party(&self, rules: &Rules) -> Party {
        let profile = self
            .boat
            .and_then(|boat| rules.vehicles[boat.kind].water.clone())
            .unwrap_or_else(|| "cart".to_owned());
        Party {
            profile,
            boat_only: self.boat_only,
        }
    }

    /// How many people it sends: on foot, as given; with vehicles, the most any leg needs of the crews of the vehicles that move it,
    /// the full crews or the fewest (11c.2 rule 6).
    fn people(&self, rules: &Rules) -> u64 {
        match self.crew {
            Crew::Foot(count) => count,
            crew => self
                .held()
                .map(|held| {
                    let kind = &rules.vehicles[held.kind];
                    if crew == Crew::Full {
                        kind.crew_full
                    } else {
                        kind.crew_fewest
                    }
                })
                .max()
                .unwrap_or(1),
        }
    }

    /// The kind of travel of a way of the plan (CK-465 rule 1): the modes its shape allows for that direction, whatever load it will carry.
    fn kind(&self, way: Way) -> Modes {
        let modes = self.modes_for(way);
        Modes {
            land: modes.contains(&Mode::Land),
            water: modes.contains(&Mode::Water),
        }
    }

    /// The kinds of leg a way of the plan may meet: on land only, on land and water, or on water only.
    fn modes_for(&self, way: Way) -> Vec<Mode> {
        let only = match way {
            Way::Out => self.out_only,
            Way::Back => self.back_only,
        };
        if let Some(only) = only {
            vec![only]
        } else if self.boat_only || (self.land.is_none() && self.boat.is_some()) {
            vec![Mode::Water]
        } else if self.boat.is_some() {
            vec![Mode::Land, Mode::Water]
        } else {
            vec![Mode::Land]
        }
    }

    fn vehicles(&self) -> Vec<ExpeditionVehicle> {
        let mut spare = u64::MAX;
        self.held()
            .map(|held| {
                let number = held.number.unwrap_or_else(|| {
                    spare -= 1;
                    spare
                });
                ExpeditionVehicle {
                    number,
                    kind: trade::convert(held.kind),
                    worn_hours: whole(0),
                }
            })
            .collect()
    }

    /// The order the ties of rule 13 take: fewer vehicles, then the kinds in the rules' order (on foot last), then fewer people.
    fn order(&self, rules: &Rules) -> (usize, Vec<usize>, u64) {
        let mut kinds: Vec<usize> = self.held().map(|held| held.kind).collect();
        if kinds.is_empty() {
            kinds.push(usize::MAX);
        }
        (self.held().count(), kinds, self.people(rules))
    }
}

/// The trips a year (r5 3.5, the yearly test): the fewer of the round trips that fit in the year, exactly (a trip of 100.9 hours is 86
/// in 8,760, not 87), and the trips the need left unmet takes, which for each good wanted is its unmet deficit over what a trip brings,
/// rounded up: a single trip that fills the need counts once, not as many as time would allow.
pub(crate) fn trips_in_a_year(year_hours: u64, round_trip: &Hours, unmet: &[(u128, u64)]) -> u64 {
    let (numer, denom) = (round_trip.numer(), round_trip.denom());
    let by_time = if numer.sign() == num_bigint::Sign::Plus {
        u64::try_from(BigInt::from(year_hours) * denom / numer).unwrap_or(u64::MAX)
    } else {
        u64::MAX
    };
    let by_need = unmet
        .iter()
        .map(|(deficit, brings)| {
            u64::try_from(deficit.div_ceil(u128::from(*brings))).unwrap_or(u64::MAX)
        })
        .max()
        .unwrap_or(0);
    by_time.min(by_need)
}

/// A plan worked in full.
struct Worked {
    plan: Plan,
    shape: Shape,
    /// The cost of running it, the gain, and the hours of its round trip for the limit and for the tie (exact).
    cost: i128,
    gain: i128,
    hours: Hours,
    /// The paces its two ways were searched at, so the way chosen can be searched again with its geometry frozen.
    paces: (Paces, Paces),
    /// The kinds the plan would have built.
    new: Vec<usize>,
    /// What the opening ranks the plan by (r141, 11c.5 rule 19): its running cost for each trip of the year, plus what the vehicles it
    /// lacks cost once. Not worked, and 0, outside the opening.
    yearly: i128,
}

/// What the markets and the pop look like at the look, and what the trips under way have spoken for.
struct Forecasts {
    /// Goods the plans under way are to take from each place, `[place][good]`.
    spoken: Vec<Vec<u64>>,
    /// Goods the plans under way are to bring to each pop, by `(place, pop)`.
    expected: BTreeMap<(usize, u32), Vec<u64>>,
}

impl Forecasts {
    /// A plan gives way to what happened (r5 3.5 item 9): a trip that has traded counts what it has aboard as what home is to expect and
    /// takes nothing more from the place; a given-up job counts for nothing.
    fn new(rules: &Rules, state: &EconomyState) -> Self {
        let goods = rules.goods.len();
        let mut spoken = vec![vec![0_u64; goods]; state.places.len()];
        let mut expected: BTreeMap<(usize, u32), Vec<u64>> = BTreeMap::new();
        let mut add = |home: usize, pop: u32, destination: Option<usize>, wanted: &[u64]| {
            let row = expected
                .entry((home, pop))
                .or_insert_with(|| vec![0; goods]);
            for (slot, units) in row.iter_mut().zip(wanted) {
                *slot = slot.saturating_add(*units);
            }
            if let Some(destination) = destination {
                for (slot, units) in spoken[destination].iter_mut().zip(wanted) {
                    *slot = slot.saturating_add(*units);
                }
            }
        };
        for (home, place) in state.places.iter().enumerate() {
            for job in &place.trade.jobs {
                if job.given_up.is_some() {
                    continue;
                }
                match &job.kind {
                    trade::JobKind::Trade { plan } => {
                        add(home, job.pop, Some(plan.destination as usize), &plan.wanted);
                    }
                    trade::JobKind::Build {
                        trip: Some(trip), ..
                    } => add(home, job.pop, Some(trip.destination as usize), &trip.wanted),
                    _ => {}
                }
            }
            for expedition in &place.trade.expeditions {
                if expedition.traded || expedition.phase == Phase::Homeward {
                    // Home is to expect what is aboard, less its supplies.
                    let aboard: Vec<u64> = expedition.cargo.clone();
                    add(home, expedition.trader, None, &aboard);
                } else {
                    add(
                        home,
                        expedition.trader,
                        Some(expedition.plan.destination as usize),
                        &expedition.plan.wanted,
                    );
                }
            }
        }
        Self { spoken, expected }
    }
}

/// One trader's look.
struct Looker<'a> {
    rules: &'a Rules,
    state: &'a EconomyState,
    now: u64,
    ways: &'a mut dyn Ways,
    observer: &'a mut dyn LookObserver,
    /// Whether this is the opening's first look (CK-434): a vehicle the trader lacks is given, already built, and no yearly test is made.
    opening: bool,
    /// Why the look decided nothing, one reason of the decision and never of the search (the look trace, CK-455).
    reason: &'static str,
    /// What the look chose, as the look trace writes it, when the observer keeps one.
    chosen: Option<String>,
}

/// The presence fixed at the start of the destination's current economy day.
pub(crate) struct LookTaste<'a> {
    cultures: &'a BTreeMap<String, Vec<crate::culture_goods::CultureGood>>,
    present: Vec<bool>,
}

impl LookTaste<'_> {
    pub(crate) fn snapshot(&self) -> crate::TasteSnapshot<'_> {
        crate::TasteSnapshot {
            cultures: self.cultures,
            present: &self.present,
        }
    }
}

pub(crate) fn look_taste<'a>(
    rules: &Rules,
    state: &'a EconomyState,
    place: &PlaceState,
) -> Result<Option<LookTaste<'a>>, DataError> {
    if state.culture_goods.is_empty() {
        return Ok(None);
    }
    let present = place
        .market
        .day_presence(rules.goods.len())
        .ok_or_else(|| missing_data("market.presence".into(), "invalid saved day snapshot"))?;
    Ok(Some(LookTaste {
        cultures: &state.culture_goods,
        present,
    }))
}

/// A good the trader wants, with how much (after what is already coming) and how it ranks.
struct Want {
    good: usize,
    deficit: u128,
    tier: u8,
    share_pm: u128,
}

/// What a place has to make a vehicle of, in the opening: goods by rules order, animals above the standard level by herd species.
pub(crate) struct Available {
    pub(crate) goods: Vec<u128>,
    pub(crate) animals: Vec<u64>,
}

impl Available {
    /// Whether every input and animal of the kind is to be had (the opening gives a vehicle only of a kind its place could make).
    fn makes(&self, rules: &Rules, kind: &crate::VehicleKind) -> bool {
        self.makes_all(rules, &[kind])
    }

    /// Whether all of the kinds could be made at once from the one pool: each input and animal takes from what the kinds before it left
    /// (a plan with a cart and a boat cannot count the same wood or the same head twice, §10 rule 3, §11c.5 rule 19). A category input
    /// takes goods in the rules' order until the category's amount is supplied.
    pub(crate) fn makes_all(&self, rules: &Rules, kinds: &[&crate::VehicleKind]) -> bool {
        let (mut goods, mut animals) = (self.goods.clone(), self.animals.clone());
        // First what is named: the specific goods and the animals of every kind are reserved before any category input picks a substitute,
        // so that a flexible input (a wagon's fabric, which a hide or linen can supply) does not spend the good another kind needs by name
        // (a currach's hides) whatever order the kinds come in.
        for kind in kinds {
            for input in &kind.inputs {
                match (&input.category, &input.good) {
                    (None, Some(id)) => {
                        let Some(index) = rules.goods.iter().position(|good| good.id == *id) else {
                            return false;
                        };
                        let units = u128::from(input.amount);
                        if goods[index] < units {
                            return false;
                        }
                        goods[index] -= units;
                    }
                    (None, None) => return false,
                    (Some(_), _) => {}
                }
            }
            for animal in &kind.animals {
                let Some(index) = rules
                    .herd_species
                    .iter()
                    .position(|species| species.animal == animal.species)
                else {
                    return false;
                };
                if animals[index] < animal.count {
                    return false;
                }
                animals[index] -= animal.count;
            }
        }
        // Then the category inputs, a search for an allocation whenever one exists: each input tries each good that supplies its category as
        // the first to be taken from (then the rest in the rules' order), and the inputs after it must be satisfied from what that leaves.
        let inputs: Vec<(&str, u128)> = kinds
            .iter()
            .flat_map(|kind| &kind.inputs)
            .filter_map(|input| {
                input
                    .category
                    .as_deref()
                    .map(|category| (category, u128::from(input.amount) * 1000))
            })
            .collect();
        category_inputs_fit(rules, &inputs, &goods)
    }
}

/// Whether the category inputs `(category, amount in per-mille)` can all be supplied from `goods` (units by rules order), by an exact
/// search: each input in turn is covered by some whole units of each good that supplies it, and the inputs after it must be covered from
/// what is left. Only coverings that are minimal (no unit could be left out) need be tried, since a unit more never helps another input.
fn category_inputs_fit(rules: &Rules, inputs: &[(&str, u128)], goods: &[u128]) -> bool {
    let Some(((category, amount), rest)) = inputs.split_first() else {
        return true;
    };
    let suppliers: Vec<(usize, u128)> = (0..rules.goods.len())
        .filter_map(|index| {
            let each = rules.goods[index].category_supplied(category, 1);
            (each > 0 && goods[index] > 0).then_some((index, each))
        })
        .collect();
    let mut coverings: Vec<Vec<(usize, u128)>> = Vec::new();
    covers(
        rules,
        category,
        &suppliers,
        goods,
        (*amount, *amount),
        &mut Vec::new(),
        &mut coverings,
    );
    coverings.into_iter().any(|covering| {
        let mut left = goods.to_vec();
        for (index, units) in covering {
            left[index] -= units;
        }
        category_inputs_fit(rules, rest, &left)
    })
}

/// Every minimal covering of `total` (per-mille of a category) by whole units of the `suppliers` from `goods`, added to `out` as
/// `(good, units)` lists; `need` is what the covering being built (`taken`) has still to supply. A covering is minimal when leaving one
/// unit of any good out would not cover `total`.
fn covers(
    rules: &Rules,
    category: &str,
    suppliers: &[(usize, u128)],
    goods: &[u128],
    (total, need): (u128, u128),
    taken: &mut Vec<(usize, u128)>,
    out: &mut Vec<Vec<(usize, u128)>>,
) {
    if need == 0 {
        let supplied =
            |index: usize, units: u128| rules.goods[index].category_supplied(category, units);
        let sum: u128 = taken
            .iter()
            .map(|(index, units)| supplied(*index, *units))
            .sum();
        let minimal = taken.iter().all(|(index, units)| {
            sum - supplied(*index, *units) + supplied(*index, units - 1) < total
        });
        if minimal {
            out.push(taken.clone());
        }
        return;
    }
    let Some(((index, each), rest)) = suppliers.split_first() else {
        return;
    };
    let most = goods[*index].min(need.div_ceil(*each));
    for units in (0..=most).rev() {
        let supplied = rules.goods[*index].category_supplied(category, units);
        if units > 0 {
            taken.push((*index, units));
        }
        covers(
            rules,
            category,
            rest,
            goods,
            (total, need.saturating_sub(supplied)),
            taken,
            out,
        );
        if units > 0 {
            taken.pop();
        }
    }
}

fn price(place: &PlaceState, good: usize) -> u128 {
    u128::from(place.prices_milli[good])
}

fn worth(place: &PlaceState, amounts: &[u64]) -> i128 {
    amounts
        .iter()
        .enumerate()
        .map(|(good, units)| {
            i128::try_from(u128::from(*units) * price(place, good)).unwrap_or(i128::MAX)
        })
        .fold(0_i128, i128::saturating_add)
}

impl Looker<'_> {
    fn limit(&self, place: usize, pop: usize) -> Option<u64> {
        let kind = &self.state.places[place].pops[pop].kind;
        self.rules.expedition.limit_hours.get(kind).copied()
    }

    /// The goods the trader wants, necessities first, the biggest share of its target first (r5 3.5 item 1); a hungry trader plans for
    /// food only (T6).
    fn wants(&self, view: &swap::TraderView, expected: Option<&Vec<u64>>) -> Vec<Want> {
        let mut wants = Vec::new();
        for (good, item) in self.rules.goods.iter().enumerate() {
            if view.hungry && item.kcal == 0 {
                continue;
            }
            let coming = expected.map_or(0, |row| u128::from(row[good]));
            let deficit = view.deficit[good].saturating_sub(coming);
            if deficit == 0 {
                continue;
            }
            let target = view.target[good];
            let share_pm = if target == 0 {
                1000
            } else {
                (deficit * 1000 / target).min(1000)
            };
            let tier = u8::from(item.kcal == 0 && item.category_supplied("fuel", 1) == 0);
            wants.push(Want {
                good,
                deficit,
                tier,
                share_pm,
            });
        }
        wants.sort_by(|a, b| {
            a.tier
                .cmp(&b.tier)
                .then(b.share_pm.cmp(&a.share_pm))
                .then(b.deficit.cmp(&a.deficit))
                .then(a.good.cmp(&b.good))
        });
        wants
    }

    /// One look: what it decides, and, when the observer keeps the look trace, its record (CK-455, section 1).
    fn look(&mut self, home: usize, pop: usize) -> Result<Option<Decision>, DataError> {
        let decision = self.decide(home, pop)?;
        if self.observer.tracing() {
            let line = self.look_line(home, pop, decision.as_ref());
            self.observer.trace(&line);
        }
        Ok(decision)
    }

    /// The look's line of the trace: the hour, the trader and the outcome of the chooser's own decision, never a search's or a
    /// refusal's reason, so that a destination skipped early cannot change it.
    fn look_line(&self, home: usize, pop: usize, decision: Option<&Decision>) -> String {
        let place = &self.state.places[home];
        let mut line = format!(
            "look hour={} opening={} place={} pop={} kind={} outcome=",
            self.now, self.opening, place.id, pop, place.pops[pop].kind
        );
        match decision {
            None => line.push_str(self.reason),
            Some(Decision::Trade(_) | Decision::Given { .. }) => {
                line.push_str(self.chosen.as_deref().unwrap_or("chosen"));
                if let Some(Decision::Given { held, .. }) = decision {
                    let _ = write!(line, " held={held:?}");
                }
            }
            Some(Decision::Build { kind, trip }) => {
                let _ = write!(
                    line,
                    "build kind={} destination={} cargo={:?} wanted={:?}",
                    self.rules.vehicles[*kind].id,
                    self.state.places[trip.destination as usize].id,
                    trip.cargo,
                    trip.wanted
                );
            }
        }
        line
    }

    /// A chosen plan as the trace writes it: where, with what, at which paces, what it costs and gains, the hours of the round trip
    /// (the noon wait included) and of every leg, and the plan with its frozen points.
    fn chosen_trace(&self, kind: &str, worked: &Worked, plan: &Plan) -> String {
        let mut text = format!(
            "{kind} destination={} shape={:?} paces={:?}/{:?} cost={} gain={} hours={} yearly={} new={:?}",
            self.state.places[plan.destination as usize].id,
            worked.shape,
            worked.paces.0,
            worked.paces.1,
            worked.cost,
            worked.gain,
            worked.hours,
            worked.yearly,
            worked.new
        );
        for (name, legs, paces) in [
            ("out", &plan.out, worked.paces.0),
            ("back", &plan.back, worked.paces.1),
        ] {
            let hours: Vec<String> = legs
                .iter()
                .map(|leg| leg.hours(paces.on(leg.mode)).to_string())
                .collect();
            let _ = write!(text, " {name}-hours=[{}]", hours.join(","));
        }
        let _ = write!(text, " plan={plan:?}");
        text
    }

    #[expect(
        clippy::too_many_lines,
        reason = "One look: the trader's position, the vehicles it could use, every destination and plan, and the choice, in order."
    )]
    fn decide(&mut self, home: usize, pop: usize) -> Result<Option<Decision>, DataError> {
        let rules = self.rules;
        let state = self.state;
        let place = &state.places[home];
        let Some(limit) = self.limit(home, pop) else {
            self.reason = "skipped: its pops have no time limit";
            return Ok(None);
        };
        let forecasts = Forecasts::new(rules, state);
        let home_day = look_taste(rules, state, place)?;
        let home_taste = home_day.as_ref().map(LookTaste::snapshot);
        let home_locks = crate::contracts::PlaceEstateLocks::snapshot(place, &state.contracts)
            .ok_or_else(|| missing_data("trade.look".into(), "invalid estate locks"))?;
        let view =
            swap::trader_view_with_locks(rules, place, pop, home_taste.as_ref(), &home_locks)?;
        let expected = forecasts.expected.get(&(home, trade::convert(pop)));
        let wants = self.wants(&view, expected);
        if wants.is_empty() {
            self.reason = "skipped: nothing to trade";
            return Ok(None);
        }
        let available = if self.opening {
            Some(self.available_at(home, pop, &view)?)
        } else {
            None
        };
        let shapes = self.shapes(home, pop, available.as_ref());
        if shapes.is_empty() {
            self.reason = "skipped: no vehicle or way to go";
            return Ok(None);
        }
        let mut parties: BTreeMap<Party, Vec<String>> = BTreeMap::new();
        // The parties whose places were screened by the time limit (CK-460): they are not the places the network reaches, which only
        // the reason of a look that finds none can need.
        let mut screened: Vec<Party> = Vec::new();
        let fastest = fastest_paces(rules);
        for shape in &shapes {
            let party = shape.party(rules);
            if let std::collections::btree_map::Entry::Vacant(slot) = parties.entry(party) {
                let kept = self
                    .ways
                    .candidates(&place.id, slot.key(), fastest, limit)
                    .map_err(|problem| {
                        missing_data("trade.look.destinations".to_owned(), &problem)
                    })?;
                let found = if let Some(kept) = kept {
                    screened.push(slot.key().clone());
                    kept
                } else {
                    self.ways
                        .destinations(&place.id, slot.key())
                        .map_err(|problem| {
                            missing_data("trade.look.destinations".to_owned(), &problem)
                        })?
                };
                slot.insert(found);
            }
        }
        // Each destination is a place index, not home and not a neighbour; the places in the order of the economy.
        let mut destinations: Vec<usize> = Vec::new();
        for (index, other) in state.places.iter().enumerate() {
            if index != home
                && !self.ways.neighbours(&place.id, &other.id)
                && parties.values().any(|ids| ids.contains(&other.id))
            {
                destinations.push(index);
            }
        }
        if destinations.is_empty() {
            // With no place left after the screen the look's reason is still the unscreened one: "no destination" when the network
            // reaches no place but a neighbour, and "no destination gains within the time limit" when it reaches one that was left out.
            let mut reached = false;
            for party in &screened {
                let all = self
                    .ways
                    .destinations(&place.id, party)
                    .map_err(|problem| {
                        missing_data("trade.look.destinations".to_owned(), &problem)
                    })?;
                reached = reached
                    || state.places.iter().enumerate().any(|(index, other)| {
                        index != home
                            && !self.ways.neighbours(&place.id, &other.id)
                            && all.contains(&other.id)
                    });
            }
            self.reason = if reached {
                "no plan: no destination gains within the time limit"
            } else {
                "no plan: no destination"
            };
            return Ok(None);
        }
        let mut best: Option<(i128, Hours, String, Worked)> = None;
        for destination in destinations {
            self.observer.observe(LookEvent::Destination);
            let other = &state.places[destination];
            // What the destination can give and wants today, less what trips under way have spoken for there.
            let destination_day = look_taste(rules, state, other)?;
            let taste = destination_day.as_ref().map(LookTaste::snapshot);
            let locks = crate::contracts::PlaceEstateLocks::snapshot(other, &state.contracts)
                .ok_or_else(|| missing_data("trade.look".into(), "invalid estate locks"))?;
            let (dest_want, dest_spare) =
                swap::place_totals_with_locks(rules, other, taste.as_ref(), &locks)?;
            let mut cheapest: Option<Worked> = None;
            for shape in &shapes {
                let party = shape.party(rules);
                if !parties
                    .get(&party)
                    .is_some_and(|ids| ids.contains(&other.id))
                {
                    continue;
                }
                let Some(worked) = Evaluation {
                    looker: self,
                    home,
                    pop,
                    destination,
                    limit,
                    view: &view,
                    wants: &wants,
                    dest_want: &dest_want,
                    dest_spare: &dest_spare,
                    spoken: &forecasts.spoken[destination],
                    available: available.as_ref(),
                }
                .work(shape)?
                else {
                    continue;
                };
                // A plan that does not gain is no plan (T4): it would only be the cheapest because it does nothing.
                if worked.gain <= 0 {
                    continue;
                }
                // The cheapest running cost; then the greater gain; then fewer vehicles, the kinds' order, fewer people (rule 13). In
                // the opening the plan that costs least over a year comes first (its running cost for the year's trips and what the
                // vehicles it lacks cost once), a plan with a vehicle of the trader's own before one with a vehicle given when the costs tie
                // (11c.5 rule 19).
                let better = cheapest.as_ref().is_none_or(|old| {
                    if self.opening {
                        (
                            worked.yearly,
                            worked.new.len(),
                            worked.cost,
                            -worked.gain,
                            worked.shape.order(rules),
                        ) < (
                            old.yearly,
                            old.new.len(),
                            old.cost,
                            -old.gain,
                            old.shape.order(rules),
                        )
                    } else {
                        (worked.cost, -worked.gain, worked.shape.order(rules))
                            < (old.cost, -old.gain, old.shape.order(rules))
                    }
                });
                if better {
                    cheapest = Some(worked);
                }
            }
            let Some(worked) = cheapest else {
                continue;
            };
            // Among destinations: the greatest gain, then the shorter round trip, then the place id in sort order (rule 13).
            let key = (worked.gain, &worked.hours, &other.id);
            let better = best.as_ref().is_none_or(|(gain, hours, id, _)| {
                key.0 > *gain
                    || (key.0 == *gain
                        && (key.1 < hours || (key.1 == hours && key.2.as_str() < id.as_str())))
            });
            if better {
                best = Some((worked.gain, worked.hours.clone(), other.id.clone(), worked));
            }
        }
        let Some((_, _, _, worked)) = best else {
            self.reason = "no plan: no destination gains within the time limit";
            return Ok(None);
        };
        if worked.new.is_empty() {
            let mut plan = worked.plan.clone();
            self.freeze(home, &worked.shape, &mut plan)?;
            if self.observer.tracing() {
                self.chosen = Some(self.chosen_trace("trade", &worked, &plan));
            }
            return Ok(Some(Decision::Trade(Box::new(plan))));
        }
        if self.opening {
            // The opening gives the vehicles a plan lacks, already built (r141).
            let mut plan = worked.plan.clone();
            self.freeze(home, &worked.shape, &mut plan)?;
            if self.observer.tracing() {
                self.chosen = Some(self.chosen_trace("given", &worked, &plan));
            }
            let held = worked
                .shape
                .held()
                .map(|held| (held.kind, held.number))
                .collect();
            return Ok(Some(Decision::Given {
                plan: Box::new(plan),
                held,
            }));
        }
        // A plan that needs a vehicle the trader lacks was kept only if the year's gain pays for it (T13): build the first it lacks.
        let kind = worked.new[0];
        Ok(Some(Decision::Build {
            kind,
            trip: Box::new(Trip {
                destination: worked.plan.destination,
                cargo: worked.plan.cargo.clone(),
                wanted: worked.plan.wanted.clone(),
            }),
        }))
    }

    /// Gives the way chosen its geometry: the usual routes of its two kinds, with the points their legs run through frozen. Only the way
    /// chosen is frozen; what was worked is the same legs without them, so nothing about the plan changes: the route evaluated is the
    /// route frozen (CK-465 rule 3).
    fn freeze(&mut self, home: usize, shape: &Shape, plan: &mut Plan) -> Result<(), DataError> {
        let party = shape.party(self.rules);
        let (home_id, other_id) = (
            self.state.places[home].id.clone(),
            self.state.places[plan.destination as usize].id.clone(),
        );
        for way in [Way::Out, Way::Back] {
            let frozen = self
                .ways
                .freeze(&home_id, &other_id, &party, shape.kind(way), way)
                .map_err(|problem| missing_data("trade.look.freeze".to_owned(), &problem))?
                .ok_or_else(|| {
                    missing_data(
                        "trade.look.freeze".to_owned(),
                        "a way that was worked has no geometry",
                    )
                })?;
            let (legs, arrival) = match way {
                Way::Out => (&mut plan.out, Some(frozen.arrival)),
                Way::Back => (&mut plan.back, None),
            };
            *legs = frozen.legs;
            if arrival.is_some() {
                plan.arrival = arrival;
            }
        }
        Ok(())
    }

    /// The trips a year of a plan (r5 3.5, the yearly test): the fewer of what time allows and what the need left unmet allows, so a second
    /// vehicle is judged on what the trips already under way leave unmet.
    fn trips_a_year(
        &self,
        home: usize,
        pop: usize,
        wants: &[Want],
        worked: &Worked,
    ) -> Result<u64, DataError> {
        // The need the trips must meet is what the trader lacks (after the trips already coming, `wants`) and the home market cannot give
        // it: what the other pops of its place offer above what they want themselves (T13: the need that cannot be met at home).
        let place = &self.state.places[home];
        let day = look_taste(self.rules, self.state, place)?;
        let taste = day.as_ref().map(LookTaste::snapshot);
        let locks = crate::contracts::PlaceEstateLocks::snapshot(place, &self.state.contracts)
            .ok_or_else(|| missing_data("trade.look".into(), "invalid estate locks"))?;
        let (_, home_offers) =
            swap::place_totals_with_locks(self.rules, place, taste.as_ref(), &locks)?;
        let others_want = swap::market_claims_of_others_with_locks(
            self.rules,
            place,
            pop,
            taste.as_ref(),
            &locks,
        )?;
        let unmet: Vec<(u128, u64)> = worked
            .plan
            .wanted
            .iter()
            .enumerate()
            .filter(|(_, brings)| **brings > 0)
            .map(|(good, brings)| {
                let deficit = wants
                    .iter()
                    .find(|want| want.good == good)
                    .map_or(0, |want| want.deficit);
                let at_home = home_offers[good].saturating_sub(others_want[good]);
                (deficit.saturating_sub(at_home), *brings)
            })
            .collect();
        Ok(trips_in_a_year(
            self.rules.expedition.year_hours,
            &worked.hours,
            &unmet,
        ))
    }

    /// Whether the year's gain pays for the vehicles a plan lacks (r5 3.5, the yearly test).
    fn pays_for_vehicles(
        &self,
        home: usize,
        pop: usize,
        wants: &[Want],
        worked: &Worked,
    ) -> Result<bool, DataError> {
        let trips = self.trips_a_year(home, pop, wants, worked)?;
        let yearly_gain = worked.gain.saturating_mul(i128::from(trips));
        let mut cost = 0_i128;
        for kind in &worked.new {
            cost = cost.saturating_add(self.vehicle_cost(home, pop, *kind)?);
        }
        Ok(yearly_gain >= cost)
    }

    /// What a vehicle costs the trader to have built: its inputs and animal at home prices and the build's wages (r5 3.5).
    fn vehicle_cost(&self, home: usize, pop: usize, kind: usize) -> Result<i128, DataError> {
        let place = &self.state.places[home];
        let definition = &self.rules.vehicles[kind];
        let mut cost = self.vehicle_price(home, kind)?;
        // The hands' wages: the trader's own are not paid; otherwise the cheapest pop with enough at home, for the build's days.
        let days = u128::from(definition.build_hours.div_ceil(24).max(1));
        let own_home = place.pops[pop]
            .workers
            .saturating_sub(place.trade.held(pop));
        if own_home < definition.hands {
            let wage = (0..place.pops.len())
                .filter(|other| {
                    *other != pop
                        && place.pops[*other]
                            .workers
                            .saturating_sub(place.trade.held(*other))
                            >= definition.hands
                })
                .map(|other| {
                    u128::from(definition.hands)
                        * u128::from(trade::pop_wage(self.rules, place, other))
                        * days
                        / 30
                        + 1
                })
                .min();
            cost = cost.saturating_add(
                wage.map_or(i128::MAX, |wage| i128::try_from(wage).unwrap_or(i128::MAX)),
            );
        }
        Ok(cost)
    }

    /// A vehicle's price once: its inputs and its animal at home prices, with no wages (the opening's ranking, r141).
    fn vehicle_price(&self, home: usize, kind: usize) -> Result<i128, DataError> {
        let rules = self.rules;
        let place = &self.state.places[home];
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
                        let value = units.saturating_mul(price(place, index));
                        if best.is_none_or(|(least, _, _)| value < least) {
                            best = Some((value, index, units));
                        }
                    }
                    let Some((_, index, units)) = best else {
                        return Ok(i128::MAX);
                    };
                    (index, units)
                }
                (None, Some(good)) => (trade::good_index(rules, good)?, u128::from(input.amount)),
                (None, None) => return Ok(i128::MAX),
            };
            cost = cost.saturating_add(
                i128::try_from(units.saturating_mul(price(place, good))).unwrap_or(i128::MAX),
            );
        }
        for animal in &definition.animals {
            let good = trade::good_index(rules, &animal.species)?;
            cost = cost.saturating_add(
                i128::try_from(u128::from(animal.count).saturating_mul(price(place, good)))
                    .unwrap_or(i128::MAX),
            );
        }
        Ok(cost)
    }

    /// What the opening can find at a trader's place to make a vehicle of (11c.5 rule 19: "its own goods, or what other pops there could
    /// swap it, animals above the standard level included"): the trader's own stock and what the others offer, by good; the head above
    /// the standard level in the place's herds, by species.
    fn available_at(
        &self,
        home: usize,
        pop: usize,
        view: &swap::TraderView,
    ) -> Result<Available, DataError> {
        let place = &self.state.places[home];
        let day = look_taste(self.rules, self.state, place)?;
        let taste = day.as_ref().map(LookTaste::snapshot);
        let locks = crate::contracts::PlaceEstateLocks::snapshot(place, &self.state.contracts)
            .ok_or_else(|| missing_data("trade.look".into(), "invalid estate locks"))?;
        let (_, offered) =
            swap::place_totals_with_locks(self.rules, place, taste.as_ref(), &locks)?;
        let goods = offered
            .iter()
            .zip(&view.spare)
            .zip(&place.pops[pop].stock)
            .enumerate()
            .map(|(good, ((offered, own_spare), stock))| {
                let available = locks.personal_available(pop, good, *stock).ok_or_else(|| {
                    missing_data("trade.look".into(), "invalid estate stock lock")
                })?;
                Ok(offered
                    .saturating_sub(*own_spare)
                    .saturating_add(u128::from(available)))
            })
            .collect::<Result<Vec<_>, DataError>>()?;
        let mut animals = vec![0_u64; self.rules.herd_species.len()];
        for (index, building) in place.buildings.iter().enumerate() {
            for (species, (above, _)) in crate::herd_levels(self.rules, building)?
                .into_iter()
                .enumerate()
            {
                let resource = crate::contracts::Resource::Herd(
                    u32::try_from(species)
                        .map_err(|_| missing_data("trade.look".into(), "herd index overflow"))?,
                );
                let unlocked = locks
                    .building_available(
                        index,
                        resource,
                        building.herds.get(species).copied().unwrap_or(0),
                    )
                    .ok_or_else(|| missing_data("trade.look".into(), "invalid estate herd lock"))?;
                animals[species] = animals[species].saturating_add(above.min(unlocked));
            }
        }
        Ok(Available { goods, animals })
    }

    /// The plans to try (rule 12): on foot with 1 to `foot_people` people; or one land vehicle of each kind the trader has free (or
    /// could build), alone or with one boat of each kind it has free or could build; each with its full crew or its fewest; and a boat
    /// alone (11c.3 rule 10). Of two free vehicles of one kind the lower number is used (rule 11).
    fn shapes(&self, home: usize, pop: usize, available: Option<&Available>) -> Vec<Shape> {
        let rules = self.rules;
        let place = &self.state.places[home];
        let culture = &place.pops[pop].culture;
        let options = |water: bool| -> Vec<Held> {
            let mut found = Vec::new();
            for (kind, definition) in rules.vehicles.iter().enumerate() {
                let moves = if water {
                    definition.water.is_some()
                } else {
                    definition.land_pace_pm.is_some() && definition.water.is_none()
                };
                if !moves {
                    continue;
                }
                let free = place
                    .trade
                    .vehicles
                    .iter()
                    .filter(|vehicle| {
                        vehicle.pop as usize == pop && vehicle.kind as usize == kind && vehicle.free
                    })
                    .map(|vehicle| vehicle.number)
                    .min();
                if let Some(number) = free {
                    found.push(Held {
                        kind,
                        number: Some(number),
                    });
                } else if (definition.cultures.is_empty() || definition.cultures.contains(culture))
                    && available.is_none_or(|available| available.makes(rules, definition))
                {
                    found.push(Held { kind, number: None });
                }
            }
            found
        };
        let (lands, boats) = (options(false), options(true));
        let mut shapes = Vec::new();
        for people in 1..=rules.expedition.foot_people {
            shapes.push(Shape {
                land: None,
                boat: None,
                crew: Crew::Foot(people),
                boat_only: false,
                out_only: None,
                back_only: None,
            });
        }
        for crew in [Crew::Full, Crew::Fewest] {
            for land in &lands {
                shapes.push(Shape {
                    land: Some(*land),
                    boat: None,
                    crew,
                    boat_only: false,
                    out_only: None,
                    back_only: None,
                });
                for boat in &boats {
                    // The way out and the way back may each be wholly on land, wholly on water, or both: a trip can carry nine units out
                    // by land and two home by water.
                    for out_only in [None, Some(Mode::Land), Some(Mode::Water)] {
                        for back_only in [None, Some(Mode::Land), Some(Mode::Water)] {
                            shapes.push(Shape {
                                land: Some(*land),
                                boat: Some(*boat),
                                crew,
                                boat_only: false,
                                out_only,
                                back_only,
                            });
                        }
                    }
                }
            }
            for boat in &boats {
                shapes.push(Shape {
                    land: None,
                    boat: Some(*boat),
                    crew,
                    boat_only: true,
                    out_only: None,
                    back_only: None,
                });
            }
        }
        shapes
    }
}

/// The working of one plan at one destination.
struct Evaluation<'a, 'b> {
    looker: &'a mut Looker<'b>,
    home: usize,
    pop: usize,
    destination: usize,
    limit: u64,
    view: &'a swap::TraderView,
    wants: &'a [Want],
    dest_want: &'a [u128],
    dest_spare: &'a [u128],
    spoken: &'a [u64],
    /// In the opening, what the place has to make vehicles of: a plan's new vehicles must be makeable from it together.
    available: Option<&'a Available>,
}

/// The timing of a trip with a load (11d.2 rule 4): its two ways, the hours of its round trip, the hours it travels for the limit, the tick
/// it is home, the noons it eats at, and the hours it moves on land and on water (for the wear).
struct Timing {
    out: Journey,
    back: Journey,
    /// The paces the two ways were searched at.
    paces: (Paces, Paces),
    /// The hours of the round trip with the wait for the noon exchange: what the supplies, the days away, the ties between destinations,
    /// the trace and the trips a year read (CK-461 rule 3).
    hours: Hours,
    /// The hours the trip travels: the clipped way out plus the clipped way back, each at the pace its load gives, the wait not counted.
    /// This is what the trader's limit measures (CK-461 rule 2).
    travel: Hours,
    home_tick: u64,
    land: Hours,
    water: Hours,
    days: u64,
}

/// The people a plan sends, as `(pop, count)`, and the value of the wage the hired ones are paid.
type Hired = (Vec<(u32, u64)>, i128);

/// What an exchange gives a trader: what it receives and what it loads for home.
type Exchanged = (Vec<u64>, Vec<u64>);

/// The supplies dispatched, the cargo fitted to the legs with them aboard, and the trip timed with both.
struct Settled {
    supplies: Vec<u64>,
    cargo: Vec<u64>,
    timing: Timing,
}

/// The most units, up to `most`, for which `fits` holds, found by halving (it assumes `fits(0)`): a plan only has to assign, so a load
/// that fits but is not the largest is as good a plan.
fn halve(most: u128, fits: &dyn Fn(u128) -> bool) -> u128 {
    if fits(most) {
        return most;
    }
    let (mut low, mut high) = (0_u128, most);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if fits(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

impl Evaluation<'_, '_> {
    fn rules(&self) -> &Rules {
        self.looker.rules
    }

    fn pace(
        &self,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        cargo: &[u64],
        supplies: &[u64],
        mode: Mode,
    ) -> Option<u32> {
        let rules = self.rules();
        let assigned = assign_leg(rules, vehicles, people, cargo, supplies, mode)?;
        Some(pace_of(rules, vehicles, &assigned, mode, false, vehicles.is_empty()).0)
    }

    /// The way in one direction for a load: the usual route of the direction's kind (CK-465: the same whatever the load), timed leg by leg
    /// at the pace the load gives on each leg's own mode. A load that cannot go by a mode the route has a leg of gives no way; it is never
    /// moved to the route of another kind. `None` when the network gives no way.
    fn way(
        &mut self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        cargo: &[u64],
        supplies: &[u64],
        way: Way,
    ) -> Result<Option<(Journey, Hours, Paces)>, DataError> {
        let rules = self.looker.rules;
        let party = shape.party(rules);
        let home_id = self.looker.state.places[self.home].id.clone();
        let other_id = self.looker.state.places[self.destination].id.clone();
        let mut paces = Paces::uniform(0);
        for mode in shape.modes_for(way) {
            let pace = self
                .pace(vehicles, people, cargo, supplies, mode)
                .unwrap_or(0);
            match mode {
                Mode::Land => paces.land = pace,
                Mode::Water => paces.water = pace,
            }
        }
        if paces == Paces::uniform(0) {
            return Ok(None);
        }
        let journey = self
            .looker
            .ways
            .journey(&home_id, &other_id, &party, shape.kind(way), way)
            .map_err(|problem| missing_data("trade.look.journey".to_owned(), &problem))?;
        let Some(journey) = journey else {
            return Ok(None);
        };
        let mut total = crate::expedition::HoursTotal::new();
        for leg in &journey.legs {
            let pace = paces.on(leg.mode);
            if pace == 0 {
                return Ok(None);
            }
            total.add(leg, pace);
        }
        let hours = total.total();
        Ok(Some((journey, hours, paces)))
    }

    /// The timing of a trip with a load out and a load back (the supplies aboard both ways).
    fn timing(
        &mut self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        cargo: &[u64],
        wanted: &[u64],
        supplies: &[u64],
    ) -> Result<Option<Timing>, DataError> {
        let Some((out, out_hours, out_pace)) =
            self.way(shape, vehicles, people, cargo, supplies, Way::Out)?
        else {
            return Ok(None);
        };
        let Some((back, back_hours, back_pace)) =
            self.way(shape, vehicles, people, wanted, supplies, Way::Back)?
        else {
            return Ok(None);
        };
        // The expedition first moves in the hour after the look; it arrives in the tick its travel ends; it trades at the first noon its
        // arrival met the 11:00 cut-off of, and starts back in that noon's step to move in the same tick (11c.1).
        let now = self.looker.now;
        let first = now.saturating_add(1);
        let arrival = first.saturating_add(ticks_of(&out_hours).unwrap_or(u64::MAX)) - 1;
        let day = arrival / 24;
        let noon_day = if arrival % 24 <= 11 {
            day
        } else {
            day.saturating_add(1)
        };
        let noon = noon_day.saturating_mul(24).saturating_add(12);
        let home_tick = noon
            .saturating_add(ticks_of(&back_hours).unwrap_or(u64::MAX))
            .saturating_sub(1);
        let travel = &out_hours + &back_hours;
        let hours = &travel + whole(noon - arrival);
        let (mut land, mut water) = (
            crate::expedition::HoursTotal::new(),
            crate::expedition::HoursTotal::new(),
        );
        let mut pace_cache: BTreeMap<(bool, u8), u32> = BTreeMap::new();
        for (is_out, journey, load) in [(true, &out, cargo), (false, &back, wanted)] {
            for leg in &journey.legs {
                let key = (is_out, u8::from(leg.mode == Mode::Water));
                let pace = if let Some(pace) = pace_cache.get(&key) {
                    *pace
                } else {
                    let Some(pace) = self.pace(vehicles, people, load, supplies, leg.mode) else {
                        return Ok(None);
                    };
                    pace_cache.insert(key, pace);
                    pace
                };
                match leg.mode {
                    Mode::Land => land.add(leg, pace),
                    Mode::Water => water.add(leg, pace),
                }
            }
        }
        Ok(Some(Timing {
            out,
            back,
            paces: (out_pace, back_pace),
            hours,
            travel,
            home_tick,
            land: land.total(),
            water: water.total(),
            days: (home_tick.saturating_sub(now)).div_ceil(24).max(1),
        }))
    }

    /// Freeze the roster and exact kcal used to size a timing's supplies.
    fn food_plan(
        &self,
        timing: &Timing,
        people: u64,
    ) -> Option<(crate::food_expedition::FoodRoster, BigRational)> {
        let (groups, _) = self.people_for(people, timing.days).ok()??;
        let home = &self.looker.state.places[self.home];
        let roster = crate::food_expedition::planning_roster(self.rules(), home, &groups)?;
        let from = self.looker.now.saturating_add(1);
        let day = from - from % 24;
        let first_noon = if from % 24 <= 12 { day + 12 } else { day + 36 };
        let noons = if timing.home_tick >= first_noon {
            (timing.home_tick - 12) / 24 - (first_noon - 12) / 24 + 1
        } else {
            0
        };
        let kcal = crate::food_energy::saved_millionths(
            &(roster.burn(&self.rules().food_energy)? * BigInt::from(noons)),
        )?;
        Some((roster, kcal))
    }

    /// The supplies a timing needs: food for the people for every noon the trip eats at, and what its vehicles wear (T23, T25). The
    /// food is the one that costs least for its hunger at home prices.
    fn supplies_for(
        &self,
        timing: &Timing,
        vehicles: &[ExpeditionVehicle],
        people: u64,
    ) -> Option<Vec<u64>> {
        let rules = self.rules();
        let place = &self.looker.state.places[self.home];
        let mut supplies = vec![0_u64; rules.goods.len()];
        let (_, need_kcal) = self.food_plan(timing, people)?;
        if need_kcal > BigRational::from_integer(0.into()) {
            let good = rules
                .goods
                .iter()
                .enumerate()
                .filter(|(i, good)| good.kcal > 0 && price(place, *i) > 0)
                .min_by(|(a, left), (b, right)| {
                    (BigInt::from(price(place, *a)) * BigInt::from(right.kcal))
                        .cmp(&(BigInt::from(price(place, *b)) * BigInt::from(left.kcal)))
                })
                .map(|(i, _)| i)?;
            supplies[good] = u64::try_from(
                (need_kcal / BigInt::from(rules.goods[good].kcal))
                    .ceil()
                    .to_integer(),
            )
            .ok()?;
        }
        let unit = whole(rules.expedition.wear_hours);
        for vehicle in vehicles {
            let kind = &rules.vehicles[vehicle.kind as usize];
            let mut worn = whole(0);
            if kind.land_pace_pm.is_some() {
                worn += &timing.land;
            }
            if kind.water.is_some() {
                worn += &timing.water;
            }
            let units = u64::try_from((worn / &unit).floor().to_integer()).ok()?;
            let good = trade::good_index(rules, &kind.wear.good).ok()?;
            supplies[good] = supplies[good].checked_add(units.checked_mul(kind.wear.units)?)?;
        }
        Some(supplies)
    }

    /// The supplies by a fixed point (11d.2 rule 4): the supplies for the bare trip, then again with those aboard, until what is needed
    /// is no more than what is aboard, at most eight times. The load dispatched is that last quantity, and the cargo and the return load
    /// are fitted to the legs with it aboard. `None` when it does not settle or a leg cannot be made.
    fn settle(
        &mut self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        wanted: &[u64],
        back: &[u64],
    ) -> Result<Option<Settled>, DataError> {
        let goods = self.rules().goods.len();
        let mut aboard = vec![0_u64; goods];
        for _ in 0..9 {
            let cargo = self.cargo(shape, vehicles, people, wanted, &aboard);
            let load = self.fit_load(shape, vehicles, people, back, &aboard);
            let Some(timing) = self.timing(shape, vehicles, people, &cargo, &load, &aboard)? else {
                return Ok(None);
            };
            let Some(need) = self.supplies_for(&timing, vehicles, people) else {
                return Ok(None);
            };
            if need.iter().zip(&aboard).all(|(need, have)| need <= have) {
                // Settled: the quantity dispatched is the one needed, and every check uses it.
                let cargo = self.cargo(shape, vehicles, people, wanted, &need);
                let load = self.fit_load(shape, vehicles, people, back, &need);
                let Some(timing) = self.timing(shape, vehicles, people, &cargo, &load, &need)?
                else {
                    return Ok(None);
                };
                let Some(again) = self.supplies_for(&timing, vehicles, people) else {
                    return Ok(None);
                };
                if again.iter().zip(&need).all(|(again, need)| again <= need) {
                    return Ok(Some(Settled {
                        supplies: need,
                        cargo,
                        timing,
                    }));
                }
                aboard = again;
                continue;
            }
            aboard = need;
        }
        Ok(None)
    }

    /// Works one plan at the destination in full, or `None` when it is not possible: its time, its load on every leg, its people.
    #[expect(
        clippy::too_many_lines,
        reason = "One plan: people, cargo, the exchange worked forward, the supplies, the limit, the cost and the gain."
    )]
    fn work(&mut self, shape: &Shape) -> Result<Option<Worked>, DataError> {
        let rules = self.looker.rules;
        let state = self.looker.state;
        let home = &state.places[self.home];
        let vehicles = shape.vehicles();
        let people = shape.people(rules);
        let goods = rules.goods.len();
        // The wanted goods: the first tier that the destination can give, each as much as is wanted and can be had there (item 3).
        let mut wanted = vec![0_u64; goods];
        let mut tier: Option<u8> = None;
        for want in self.wants {
            let available =
                self.dest_spare[want.good].saturating_sub(u128::from(self.spoken[want.good]));
            if available == 0 || tier.is_some_and(|tier| want.tier != tier) {
                continue;
            }
            tier = Some(want.tier);
            wanted[want.good] = u64::try_from(want.deficit.min(available)).unwrap_or(u64::MAX);
        }
        if tier.is_none() {
            // Nothing the trader wants is to be had there: a trip gains nothing.
            self.looker.observer.observe(LookEvent::Refused);
            return Ok(None);
        }
        // The trip is timed with a return load, which is what the exchange then brings: the load wanted as far as it fits, worked again
        // with what the exchange gave until the load and the exchange agree (at most four times).
        let mut back = vec![0_u64; goods];
        let mut worked: Option<(Settled, Exchanged)> = None;
        for _ in 0..4 {
            let Some(settled) = self.settle(shape, &vehicles, people, &wanted, &back)? else {
                self.looker.observer.observe(LookEvent::Refused);
                return Ok(None);
            };
            // The travel is within the limit, the wait for the noon exchange not counted (CK-461 rule 2).
            if settled.timing.travel > whole(self.limit) {
                self.looker.observer.observe(LookEvent::Refused);
                return Ok(None);
            }
            let Some((groups, _)) = self.people_for(people, settled.timing.days)? else {
                self.looker.observer.observe(LookEvent::Refused);
                return Ok(None);
            };
            let fitted = self.fit_load(shape, &vehicles, people, &wanted, &settled.supplies);
            let Some((planning_food, planned_food_kcal)) = self.food_plan(&settled.timing, people)
            else {
                return Ok(None);
            };
            let plan = Plan {
                planning_food,
                planned_food_kcal,
                destination: trade::convert(self.destination),
                out: settled.timing.out.legs.clone(),
                back: settled.timing.back.legs.clone(),
                vehicles: shape.held().filter_map(|held| held.number).collect(),
                people: groups,
                cargo: settled.cargo.clone(),
                wanted: fitted,
                supplies: settled.supplies.clone(),
                arrival: Some(settled.timing.out.arrival),
            };
            let (received, loaded) = self.exchange(&vehicles, &plan)?;
            let agreed = loaded == back;
            back.clone_from(&loaded);
            worked = Some((settled, (received, loaded)));
            if agreed {
                break;
            }
        }
        let Some((settled, (received, loaded))) = worked else {
            return Ok(None);
        };
        self.looker.observer.observe(LookEvent::Plan);
        // The way back is the one for the load it really carries; it must still be within the limit and its supplies enough.
        let Some(timing) = self.timing(
            shape,
            &vehicles,
            people,
            &settled.cargo,
            &loaded,
            &settled.supplies,
        )?
        else {
            return Ok(None);
        };
        if timing.travel > whole(self.limit) {
            return Ok(None);
        }
        let Some(need) = self.supplies_for(&timing, &vehicles, people) else {
            return Ok(None);
        };
        if need
            .iter()
            .zip(&settled.supplies)
            .any(|(need, have)| need > have)
        {
            return Ok(None);
        }
        let Some((groups, wage_cost)) = self.people_for(people, timing.days)? else {
            return Ok(None);
        };
        let Some((planning_food, planned_food_kcal)) = self.food_plan(&timing, people) else {
            return Ok(None);
        };
        let plan = Plan {
            planning_food,
            planned_food_kcal,
            destination: trade::convert(self.destination),
            out: timing.out.legs.clone(),
            back: timing.back.legs.clone(),
            vehicles: shape.held().filter_map(|held| held.number).collect(),
            people: groups,
            cargo: settled.cargo.clone(),
            wanted: received.clone(),
            supplies: settled.supplies.clone(),
            arrival: Some(timing.out.arrival),
        };
        // The gain at home prices: what it receives less what it gives up, less its running cost (item 8). What it gives up is its cargo
        // less what comes back unsold.
        let given: Vec<u64> = plan
            .cargo
            .iter()
            .zip(&loaded)
            .zip(&received)
            .map(|((cargo, loaded), received)| {
                cargo.saturating_sub(loaded.saturating_sub(*received))
            })
            .collect();
        let supplies_cost = worth(home, &plan.supplies);
        let own_people = people.saturating_sub(
            plan.people
                .iter()
                .filter(|(pop, _)| *pop as usize != self.pop)
                .map(|(_, count)| *count)
                .sum::<u64>(),
        );
        let own = i128::try_from(
            u128::from(own_people)
                * u128::from(trade::pop_wage(self.rules(), home, self.pop))
                * u128::from(timing.days)
                / 30,
        )
        .unwrap_or(i128::MAX);
        let cost = supplies_cost.saturating_add(wage_cost).saturating_add(own);
        let gain = worth(home, &received)
            .saturating_sub(worth(home, &given))
            .saturating_sub(cost);
        let worked = Worked {
            plan,
            shape: shape.clone(),
            cost,
            gain,
            hours: timing.hours,
            paces: timing.paces,
            new: shape
                .held()
                .filter(|held| held.number.is_none())
                .map(|held| held.kind)
                .collect(),
            yearly: 0,
        };
        if self.looker.opening {
            // The vehicles a plan lacks are given only if the place could make them all together, from one pool of what it has.
            if worked.new.len() > 1
                && self.available.is_some_and(|available| {
                    let kinds: Vec<&crate::VehicleKind> = worked
                        .new
                        .iter()
                        .map(|kind| &self.looker.rules.vehicles[*kind])
                        .collect();
                    !available.makes_all(self.looker.rules, &kinds)
                })
            {
                return Ok(None);
            }
            // The opening makes no yearly test: a plan that gains is kept, and ranked by what a year of it costs (11c.5 rule 19).
            let mut worked = worked;
            let trips = self
                .looker
                .trips_a_year(self.home, self.pop, self.wants, &worked)?;
            let mut price = 0_i128;
            for kind in &worked.new {
                price = price.saturating_add(self.looker.vehicle_price(self.home, *kind)?);
            }
            worked.yearly = worked
                .cost
                .saturating_mul(i128::from(trips))
                .saturating_add(price);
            return Ok(Some(worked));
        }
        // A plan that needs a vehicle the trader lacks is possible only if the year's gain pays for the vehicle (T13).
        if !worked.new.is_empty()
            && (worked.gain <= 0
                || !self
                    .looker
                    .pays_for_vehicles(self.home, self.pop, self.wants, &worked)?)
        {
            return Ok(None);
        }
        Ok(Some(worked))
    }

    /// The weights the worth of a load is divided by (r5 3.5 item 3): each good's deficit, after the trips already coming, as a share of
    /// its target (a trader 40 % short of fish and 20 % short of barley gives the fish twice the share, whatever the units).
    fn share_weights(&self, goods: impl Iterator<Item = (usize, u128)>) -> Vec<(usize, u128)> {
        goods
            .map(|(good, deficit)| (good, share_weight(deficit, self.view.target[good])))
            .collect()
    }

    /// The most of a load that fits every kind of leg of the plan's way with the supplies aboard (a plan only has to assign, so a smaller
    /// load that does is as good a plan). When the whole load does not fit, the carrying capacity is shared as the payment is (see
    /// [`fit_shares`]).
    fn fit_load(
        &self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        load: &[u64],
        supplies: &[u64],
    ) -> Vec<u64> {
        let rules = self.rules();
        let modes = shape.modes_for(Way::Back);
        // No more of a good than the carriers can hold at all, whatever the market has to give (the sweep below tries every size up to this).
        let capped: Vec<u64> = load
            .iter()
            .enumerate()
            .map(|(good, units)| {
                let held = modes
                    .iter()
                    .map(|mode| carrier_bound(rules, vehicles, people, good, *mode))
                    .min()
                    .unwrap_or(0);
                (*units).min(crate::expedition::MOST_UNITS).min(held)
            })
            .collect();
        let fits = |trial: &[u64]| {
            modes
                .iter()
                .all(|mode| assign_leg(rules, vehicles, people, trial, supplies, *mode).is_some())
        };
        if fits(&capped) {
            return capped;
        }
        let other = &self.looker.state.places[self.destination];
        let weights = self.share_weights(
            self.wants
                .iter()
                .filter(|want| capped[want.good] > 0)
                .map(|want| (want.good, want.deficit)),
        );
        let only_wanted: Vec<u64> = capped
            .iter()
            .enumerate()
            .map(|(good, units)| {
                if weights.iter().any(|(wanted, _)| *wanted == good) {
                    *units
                } else {
                    0
                }
            })
            .collect();
        let mut fitted = fit_shares(&weights, &only_wanted, |good| price(other, good), &fits);
        // What else comes back (unsold cargo) takes what room is left, good by good.
        for good in 0..fitted.len() {
            if weights.iter().any(|(wanted, _)| *wanted == good) || capped[good] == 0 {
                continue;
            }
            let most = u128::from(capped[good]);
            let tries = |units: u128| {
                let Ok(units) = u64::try_from(units) else {
                    return false;
                };
                let mut trial = fitted.clone();
                trial[good] = units;
                fits(&trial)
            };
            fitted[good] = u64::try_from(halve(most, &tries)).unwrap_or(0);
        }
        fitted
    }

    /// The trader's own people first, the rest from the cheapest other pop with enough at home; the value of the wage (r5 3.4).
    fn people_for(&self, count: u64, days: u64) -> Result<Option<Hired>, DataError> {
        let rules = self.rules();
        let home = &self.looker.state.places[self.home];
        let at_home = |pop: usize| home.pops[pop].workers.saturating_sub(home.trade.held(pop));
        let own = at_home(self.pop).min(count);
        let rest = count - own;
        let mut groups = Vec::new();
        if own > 0 {
            groups.push((trade::convert(self.pop), own));
        }
        if rest == 0 {
            return Ok(Some((groups, 0)));
        }
        let mut options: Vec<(u128, usize)> = Vec::new();
        for other in 0..home.pops.len() {
            if other != self.pop && at_home(other) >= rest {
                let wage = u128::from(rest)
                    .saturating_mul(u128::from(trade::pop_wage(self.rules(), home, other)))
                    .saturating_mul(u128::from(days))
                    / 30
                    + 1;
                options.push((wage, other));
            }
        }
        options.sort_unstable();
        let locks =
            crate::contracts::PlaceEstateLocks::snapshot(home, &self.looker.state.contracts)
                .ok_or_else(|| missing_data("trade.wage".into(), "invalid estate locks"))?;
        for (wage, other) in options {
            if trade::wage_goods_with_locks(rules, home, self.pop, other, wage, &locks)?.is_some() {
                groups.push((trade::convert(other), rest));
                return Ok(Some((groups, i128::try_from(wage).unwrap_or(i128::MAX))));
            }
        }
        Ok(None)
    }

    /// The cargo out for a load: the trader's spare goods the destination wants that are not wanted back, the goods worth most for
    /// their bulk first, as much of each as the legs carry with the supplies aboard, until the worth of what is wanted is covered.
    fn cargo(
        &self,
        shape: &Shape,
        vehicles: &[ExpeditionVehicle],
        people: u64,
        wanted: &[u64],
        supplies: &[u64],
    ) -> Vec<u64> {
        let rules = self.rules();
        let home = &self.looker.state.places[self.home];
        let other = &self.looker.state.places[self.destination];
        let goods = rules.goods.len();
        let mut cargo = vec![0_u64; goods];
        let cap = {
            let covered = worth(other, wanted);
            let loss = i128::from(rules.swap_loss_limit_pm);
            let most_price = (0..goods).map(|good| price(other, good)).max().unwrap_or(0);
            covered
                .saturating_mul(1000)
                .checked_div(1000 - loss)
                .unwrap_or(covered)
                .saturating_add(i128::try_from(most_price).unwrap_or(0))
        };
        let mut order: Vec<usize> = (0..goods)
            .filter(|good| {
                wanted[*good] == 0
                    && species_of(rules, *good).is_none()
                    && self.view.spare[*good] > 0
                    && self.dest_want[*good] > 0
            })
            .collect();
        order.sort_by(|a, b| {
            let bulk = |good: usize| u128::from(rules.goods[good].volume_ml.max(1));
            (price(home, *b) * bulk(*a))
                .cmp(&(price(home, *a) * bulk(*b)))
                .then(a.cmp(b))
        });
        let modes = shape.modes_for(Way::Out);
        let mut value = 0_i128;
        for good in order {
            let unit_price = i128::try_from(price(other, good)).unwrap_or(i128::MAX);
            if value >= cap {
                break;
            }
            let by_value = if unit_price == 0 {
                u128::MAX
            } else {
                u128::try_from((cap - value) / unit_price + 1).unwrap_or(u128::MAX)
            };
            let most = self.view.spare[good]
                .min(self.dest_want[good])
                .min(by_value)
                .min(u128::from(crate::expedition::MOST_UNITS));
            let fits = |units: u128| {
                let Ok(units) = u64::try_from(units) else {
                    return false;
                };
                let mut trial = cargo.clone();
                trial[good] = units;
                modes.iter().all(|mode| {
                    assign_leg(rules, vehicles, people, &trial, supplies, *mode).is_some()
                })
            };
            // The most that fits, found by halving: a plan only has to assign, and a smaller load that does is as good a plan.
            let units = halve(most, &fits);
            cargo[good] = u64::try_from(units).unwrap_or(0);
            value = value.saturating_add(
                i128::try_from(units.saturating_mul(u128::try_from(unit_price).unwrap_or(0)))
                    .unwrap_or(i128::MAX),
            );
        }
        cargo
    }

    /// Forecasts the destination's funded demand and day prices without playing out the swap.
    fn exchange(
        &mut self,
        vehicles: &[ExpeditionVehicle],
        plan: &Plan,
    ) -> Result<Exchanged, DataError> {
        let rules = self.rules();
        let other = &self.looker.state.places[self.destination];
        let prices = &other.prices_milli;
        let day = look_taste(rules, self.looker.state, other)?;
        let taste = day.as_ref().map(LookTaste::snapshot);
        let locks =
            crate::contracts::PlaceEstateLocks::snapshot(other, &self.looker.state.contracts)
                .ok_or_else(|| missing_data("trade.look".into(), "invalid estate locks"))?;
        let view = if locks.is_empty() {
            None
        } else {
            Some(
                locks
                    .supply_view(other)
                    .ok_or_else(|| missing_data("trade.look".into(), "invalid estate locks"))?,
            )
        };
        let mut rows = crate::budget::orders_with_views(
            rules,
            other,
            view.as_ref().unwrap_or(other),
            prices,
            taste.as_ref(),
        )?
        .0;
        let fuels: Vec<_> = rules
            .goods
            .iter()
            .map(|good| (good.category_supplied("fuel", 1), good.base_price))
            .collect();
        let clothing: Vec<_> = rules
            .goods
            .iter()
            .map(|good| u128::from(good.clothing_person_days) * 10)
            .collect();
        let allocated =
            forecast::allocate_with_clothing(&mut rows, &plan.cargo, prices, &fuels, &clothing);
        let weights = self.share_weights(
            plan.wanted
                .iter()
                .enumerate()
                .filter(|(good, amount)| {
                    **amount > 0 && self.dest_spare[*good] > u128::from(self.spoken[*good])
                })
                .map(|(good, _)| {
                    let deficit = self
                        .wants
                        .iter()
                        .find(|want| want.good == good)
                        .map_or(self.view.deficit[good], |want| want.deficit);
                    (good, deficit)
                }),
        );
        let received = forecast::purchases(
            &plan.wanted,
            self.dest_spare,
            self.spoken,
            &weights,
            &allocated,
            prices,
        );
        let received_worth = received
            .iter()
            .zip(prices)
            .fold(0_u128, |sum, (amount, price)| {
                sum.saturating_add(u128::from(*amount) * u128::from(*price))
            });
        let given = forecast::payment(&allocated, &plan.cargo, prices, received_worth);
        let people = plan
            .people
            .iter()
            .fold(0_u64, |sum, (_, count)| sum.saturating_add(*count));
        let bulk: Vec<_> = rules.goods.iter().map(|good| good.volume_ml).collect();
        let bounds: Vec<_> = (0..rules.goods.len())
            .map(|good| {
                plan.back
                    .iter()
                    .map(|leg| carrier_bound(rules, vehicles, people, good, leg.mode))
                    .min()
                    .unwrap_or(crate::expedition::MOST_UNITS)
            })
            .collect();
        let loaded = forecast::pack(
            &received,
            &plan.cargo,
            &given,
            prices,
            &bulk,
            &bounds,
            |trial| {
                plan.back.iter().all(|leg| {
                    assign_leg(rules, vehicles, people, trial, &plan.supplies, leg.mode).is_some()
                })
            },
        );
        Ok((received, loaded))
    }
}

/// The most units of a good the carriers of a leg could hold at all (a bound, not a fit: the supplies and the other goods take room too):
/// each carrier takes at most what its weight and its space allow of the good, and a unit no carrier can hold is none. A live animal is
/// driven on land and carried aboard on water, by the packer's own rules ([`crate::expedition::assign_leg`]): on land the people left after
/// each moving vehicle's fewest crew drive at most `animals_per_drover` animals each, and on water each boat holds what its weight and the
/// species' space aboard allow, so the sweep never tries sizes the packer would refuse.
pub(crate) fn carrier_bound(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    good: usize,
    mode: Mode,
) -> u64 {
    if let Some(species) = species_of(rules, good) {
        return animal_bound(rules, vehicles, people, good, species, mode);
    }
    let item = &rules.goods[good];
    let (weight, space) = (u128::from(item.weight_g), u128::from(item.volume_ml));
    let per = |room_g: u128, room_ml: u128| -> u128 {
        let by_weight = room_g.checked_div(weight).unwrap_or(u128::MAX);
        let by_space = room_ml.checked_div(space).unwrap_or(u128::MAX);
        by_weight.min(by_space)
    };
    let mut total = 0_u128;
    if vehicles.is_empty() {
        if mode == Mode::Water {
            return 0;
        }
        let each = per(
            u128::from(rules.expedition.pack_g),
            u128::from(rules.expedition.pack_ml),
        );
        total = each.saturating_mul(u128::from(people));
    } else {
        for vehicle in vehicles {
            let Some(kind) = rules.vehicles.get(vehicle.kind as usize) else {
                continue;
            };
            let moves = match mode {
                Mode::Land => kind.land_pace_pm.is_some(),
                Mode::Water => kind.water.is_some(),
            };
            if moves {
                total = total
                    .saturating_add(per(u128::from(kind.carries_g), u128::from(kind.carries_ml)));
            }
        }
    }
    u64::try_from(total.min(u128::from(crate::expedition::MOST_UNITS))).unwrap_or(0)
}

/// The most head of a live good the carriers of a leg could hold at all (see [`carrier_bound`]).
fn animal_bound(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    good: usize,
    species: usize,
    mode: Mode,
) -> u64 {
    let most = u128::from(crate::expedition::MOST_UNITS);
    let total = match mode {
        Mode::Land => {
            // The fewest crew of each vehicle that moves on land come first; the people left drive.
            let crew = vehicles
                .iter()
                .filter_map(|vehicle| rules.vehicles.get(vehicle.kind as usize))
                .filter(|kind| kind.land_pace_pm.is_some())
                .fold(0_u64, |sum, kind| sum.saturating_add(kind.crew_fewest));
            u128::from(people.saturating_sub(crew))
                .saturating_mul(u128::from(rules.expedition.animals_per_drover))
        }
        Mode::Water => {
            let Some(aboard) = rules.expedition.driven(&rules.herd_species[species].animal) else {
                return 0;
            };
            let (weight, space) = (
                u128::from(rules.goods[good].weight_g),
                u128::from(aboard.aboard_ml),
            );
            vehicles
                .iter()
                .filter_map(|vehicle| rules.vehicles.get(vehicle.kind as usize))
                .filter(|kind| kind.water.is_some())
                .fold(0_u128, |sum, kind| {
                    let by_weight = u128::from(kind.carries_g)
                        .checked_div(weight)
                        .unwrap_or(u128::MAX);
                    let by_space = u128::from(kind.carries_ml)
                        .checked_div(space)
                        .unwrap_or(u128::MAX);
                    sum.saturating_add(by_weight.min(by_space))
                })
        }
    };
    u64::try_from(total.min(most)).unwrap_or(0)
}

/// The weight scale of a share of target (parts in a billion).
const SHARE_SCALE: u128 = 1_000_000_000;

/// The weight of a good in a division of worth: its deficit as a share of its target (a good with no target counts whole).
pub(crate) fn share_weight(deficit: u128, target: u128) -> u128 {
    if target == 0 {
        SHARE_SCALE
    } else {
        (deficit.saturating_mul(SHARE_SCALE) / target).max(1)
    }
}

/// The carrying capacity shared like a payment (r5 3.5 item 3), exactly over whole units: the load grows one unit at a time, each time
/// by the good whose worth so far is the smallest share of its weight (so the worths stay in the ratio of the weights as closely as whole
/// units allow, and a tie goes to the biggest weight, then the first good), each cut to its limit.
///
/// What fits is whatever `fits` says, and the packing it asks (first-fit, carrier by carrier) is not monotone: a load that does not fit
/// can be followed by a bigger one that does (four goods on four identical packs: `[3, 3, 4, 1]` is refused and `[3, 3, 5, 1]` is
/// taken), and a unit refused now can fit after another good has grown. So a refusal retires a good only from the unit steps; after
/// them every good is tried at every size up to its limit, the largest that fits is taken, and the steps go on from there, until a pass
/// takes nothing. The load that is left is one to which no good can add any number of units.
pub(crate) fn fit_shares(
    weights: &[(usize, u128)],
    limits: &[u64],
    unit_price: impl Fn(usize) -> u128,
    fits: &impl Fn(&[u64]) -> bool,
) -> Vec<u64> {
    let mut load = vec![0_u64; limits.len()];
    // The worth of a good's units so far, over its weight: compared by cross-multiplication.
    let worth = |load: &[u64], good: usize| u128::from(load[good]) * unit_price(good);
    loop {
        // The unit steps: a good that cannot take one more is out of them until the sweep below.
        let mut open: Vec<(usize, u128)> = weights
            .iter()
            .copied()
            .filter(|(good, _)| load[*good] < limits[*good])
            .collect();
        while !open.is_empty() {
            let mut best = 0;
            for index in 1..open.len() {
                let (good, weight) = open[index];
                let (held, held_weight) = open[best];
                let left = worth(&load, good).saturating_mul(held_weight);
                let right = worth(&load, held).saturating_mul(weight);
                if left < right || (left == right && weight > held_weight) {
                    best = index;
                }
            }
            let (good, _) = open[best];
            load[good] += 1;
            if fits(&load) {
                if load[good] == limits[good] {
                    open.remove(best);
                }
            } else {
                load[good] -= 1;
                open.remove(best);
            }
        }
        // The sweep: every good, every size, the largest that fits.
        let mut order: Vec<(usize, u128)> = weights.to_vec();
        order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut grew = false;
        for (good, _) in order {
            let held = load[good];
            for more in (1..=limits[good].saturating_sub(held)).rev() {
                load[good] = held + more;
                if fits(&load) {
                    grew = true;
                    break;
                }
                load[good] = held;
            }
        }
        if !grew {
            return load;
        }
    }
}

/// Divides the worth `total` among the goods in the ratio of their deficits, each cut to what can be had (`limits`) with what that frees
/// going to the others in the same ratio, in whole units; value left over by rounding goes to the biggest deficit first (r5 3.5 item 3).
fn divide_worth(
    total: i128,
    deficits: &[(usize, u128)],
    limits: &[u64],
    unit_price: impl Fn(usize) -> u128,
) -> Vec<u64> {
    let mut units = vec![0_u64; limits.len()];
    let mut open: Vec<(usize, u128)> = deficits.to_vec();
    let mut left = total.max(0);
    // A good whose share would pass what can be had is cut to it, and the rest shared again.
    loop {
        let weight: u128 = open.iter().map(|(_, deficit)| *deficit).sum();
        if weight == 0 || open.is_empty() {
            break;
        }
        let mut cut = None;
        for (index, (good, deficit)) in open.iter().enumerate() {
            let share = u128::try_from(left).unwrap_or(0) * deficit / weight;
            let price = unit_price(*good).max(1);
            if share / price > u128::from(limits[*good]) {
                cut = Some(index);
                break;
            }
        }
        if let Some(index) = cut {
            let (good, _) = open.remove(index);
            units[good] = limits[good];
            let spent =
                i128::try_from(u128::from(limits[good]) * unit_price(good)).unwrap_or(i128::MAX);
            left = left.saturating_sub(spent);
        } else {
            for (good, deficit) in &open {
                let share = u128::try_from(left).unwrap_or(0) * deficit / weight;
                units[*good] = u64::try_from(share / unit_price(*good).max(1)).unwrap_or(0);
            }
            break;
        }
    }
    // What rounding left over goes to the biggest deficit first, as whole units that fit under the limits.
    let spent: i128 = units
        .iter()
        .enumerate()
        .map(|(good, count)| {
            i128::try_from(u128::from(*count) * unit_price(good)).unwrap_or(i128::MAX)
        })
        .fold(0_i128, i128::saturating_add);
    let mut over = total.max(0).saturating_sub(spent);
    let mut order: Vec<(usize, u128)> = deficits.to_vec();
    order.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (good, _) in order {
        let price = i128::try_from(unit_price(good).max(1)).unwrap_or(i128::MAX);
        let room = limits[good].saturating_sub(units[good]);
        let more = u64::try_from(over / price).unwrap_or(0).min(room);
        units[good] += more;
        over -= i128::from(more) * price;
    }
    units
}

impl EconomyState {
    /// Orders a build as [`EconomyState::order_build`] does, for the trip `trip` a trader's look has chosen it for (11b.4 rule 14).
    ///
    /// # Errors
    /// As [`EconomyState::order_build`].
    pub(crate) fn order_build_for(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        kind: usize,
        trip: Option<Trip>,
        now: u64,
    ) -> Result<u64, DataError> {
        let id = rules
            .vehicles
            .get(kind)
            .ok_or_else(|| missing_data("trade.order_build".to_owned(), "vehicle kind is missing"))?
            .id
            .clone();
        let number = self.order_build(rules, place, pop, &id, now)?;
        if let Some(job) = self.places[place]
            .trade
            .jobs
            .iter_mut()
            .find(|job| job.number == number)
            && let trade::JobKind::Build { trip: slot, .. } = &mut job.kind
        {
            *slot = trip.map(Box::new);
        }
        Ok(number)
    }
}

#[cfg(test)]
mod shape_tests {
    use super::*;

    struct NoWays;
    impl Ways for NoWays {
        fn neighbours(&self, _: &str, _: &str) -> bool {
            false
        }
        fn destinations(&mut self, _: &str, _: &Party) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }
        fn journey(
            &mut self,
            _: &str,
            _: &str,
            _: &Party,
            _: Modes,
            _: Way,
        ) -> Result<Option<Journey>, String> {
            Ok(Some(Journey {
                legs: vec![Leg {
                    tide: None,
                    mode: Mode::Land,
                    terms: Vec::new(),
                    fixed: whole(1),
                    delays: crate::expedition::Delays::Along,
                    key: [0; 4],
                    along: Vec::new(),
                    path: Vec::new(),
                }],
                arrival: [0, 0],
            }))
        }
        fn freeze(
            &mut self,
            _: &str,
            _: &str,
            _: &Party,
            _: Modes,
            _: Way,
        ) -> Result<Option<Journey>, String> {
            Ok(None)
        }
    }

    #[test]
    fn chooser_forecast_packs_purchases_before_unsold_cargo() {
        use crate::fixtures::{self, CLERGY, PEASANT};
        let mut rules = fixtures::rules_with(&[]);
        for good in &mut rules.goods {
            good.weight_g = 1;
            good.volume_ml = 1;
        }
        rules.expedition.pack_g = 10;
        rules.expedition.pack_ml = 10;
        let home = fixtures::home_place(&rules, "home", 8, 8);
        let mut dest = fixtures::dest_place(&rules, "dest", 30, 50);
        fixtures::spare(&rules, &mut dest, CLERGY, "oats", 1000);
        fixtures::set_price(&rules, &mut dest, "barley", 20);
        fixtures::set_price(&rules, &mut dest, "white_fish", 5);
        let state = fixtures::world(vec![home, dest]);
        let fish = fixtures::good(&rules, "white_fish");
        let barley = fixtures::good(&rules, "barley");
        let (dest_want, dest_spare) = swap::place_totals(&rules, &state.places[1]).unwrap();
        let view = swap::trader_view(&rules, &state.places[0], PEASANT).unwrap();
        let wants = [Want {
            good: fish,
            deficit: 8,
            tier: 0,
            share_pm: 1000,
        }];
        let spoken = vec![0; rules.goods.len()];
        let leg = Leg {
            tide: None,
            mode: Mode::Land,
            terms: Vec::new(),
            fixed: whole(1),
            delays: crate::expedition::Delays::Along,
            key: [0; 4],
            along: Vec::new(),
            path: Vec::new(),
        };
        let mut plan = Plan {
            planning_food: crate::food_expedition::FoodRoster::default(),
            planned_food_kcal: BigRational::default(),
            destination: 1,
            out: vec![leg.clone()],
            back: vec![leg],
            vehicles: Vec::new(),
            people: vec![(u32::try_from(PEASANT).unwrap(), 1)],
            cargo: vec![0; rules.goods.len()],
            wanted: vec![0; rules.goods.len()],
            supplies: vec![0; rules.goods.len()],
            arrival: None,
        };
        plan.cargo[barley] = 8;
        plan.wanted[fish] = 8;
        let mut ways = NoWays;
        let mut observer = ();
        let mut looker = Looker {
            rules: &rules,
            state: &state,
            now: 0,
            ways: &mut ways,
            observer: &mut observer,
            opening: false,
            reason: "",
            chosen: None,
        };
        let mut evaluation = Evaluation {
            looker: &mut looker,
            home: 0,
            pop: PEASANT,
            destination: 1,
            limit: 48,
            view: &view,
            wants: &wants,
            dest_want: &dest_want,
            dest_spare: &dest_spare,
            spoken: &spoken,
            available: None,
        };
        let (received, loaded) = evaluation.exchange(&[], &plan).unwrap();
        assert_eq!(received[fish], 8);
        assert_eq!(loaded[fish], 8);
        assert_eq!(loaded[barley], 2);
        assert_eq!(plan.cargo[barley] - loaded[barley], 6);
        let shape = Shape {
            land: None,
            boat: None,
            crew: Crew::Foot(1),
            boat_only: false,
            out_only: None,
            back_only: None,
        };
        let timing = evaluation
            .timing(&shape, &[], 1, &plan.cargo, &loaded, &plan.supplies)
            .unwrap()
            .expect("the actual return load fits and can be timed");
        assert_eq!(timing.back.legs.len(), 1);
        let gained = worth(&state.places[0], &received)
            - i128::from(6_u8) * i128::try_from(price(&state.places[0], barley)).unwrap();
        assert_eq!(gained, 26_000);
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one fixture follows the same forecast across the saved day snapshot"
    )]
    fn ck462_direct_forecast_uses_the_saved_day_presence_for_trial_demand() {
        use crate::fixtures::{self, CLERGY, PEASANT};
        use ck_sim::Canonical;
        let mut rules = fixtures::rules_with(&[]);
        for good in &mut rules.goods {
            good.weight_g = 1;
            good.volume_ml = 1;
        }
        rules.expedition.pack_g = 100;
        rules.expedition.pack_ml = 100;
        let home = fixtures::home_place(&rules, "home", 8, 8);
        let mut dest = fixtures::dest_place(&rules, "dest", 30, 50);
        let fish = fixtures::good(&rules, "white_fish");
        let barley = fixtures::good(&rules, "barley");
        let wool = fixtures::good(&rules, "wool");
        for pop in &mut dest.pops {
            pop.stock[barley] = 0;
            pop.stock[wool] = 1_000_000;
        }
        fixtures::spare(&rules, &mut dest, CLERGY, "white_fish", 1000);
        fixtures::set_price(&rules, &mut dest, "barley", 20);
        fixtures::set_price(&rules, &mut dest, "white_fish", 5);
        let mut state = fixtures::world(vec![home, dest]);
        let ids: Vec<_> = rules.goods.iter().map(|good| good.id.clone()).collect();
        let mut culture = crate::culture_goods::opening(
            &ids,
            &rules.culture_goods["isles"],
            &crate::culture_goods::Defaults::default(),
        );
        culture[barley].known = false;
        state
            .culture_goods
            .insert(state.places[1].pops[0].culture.clone(), culture);
        let base: Vec<_> = rules
            .goods
            .iter()
            .map(|good| good.base_price * 1000)
            .collect();
        let wanted = vec![true; rules.goods.len()];
        let mut present = vec![false; rules.goods.len()];
        state.places[1]
            .market
            .snapshot(&present, &wanted, &base, 365)
            .unwrap();
        present[barley] = true;
        state.places[1]
            .market
            .enter_present(&present, &base)
            .unwrap();
        state.places[1].market =
            crate::good_market::Market::from_bytes(&state.places[1].market.to_bytes().unwrap())
                .unwrap();
        let leg = Leg {
            mode: Mode::Land,
            tide: None,
            terms: Vec::new(),
            fixed: whole(1),
            delays: crate::expedition::Delays::Along,
            key: [0; 4],
            along: Vec::new(),
            path: Vec::new(),
        };
        let mut plan = Plan {
            planning_food: crate::food_expedition::FoodRoster::default(),
            planned_food_kcal: BigRational::default(),
            destination: 1,
            out: vec![leg.clone()],
            back: vec![leg],
            vehicles: Vec::new(),
            people: vec![(u32::try_from(PEASANT).unwrap(), 1)],
            cargo: vec![0; rules.goods.len()],
            wanted: vec![0; rules.goods.len()],
            supplies: vec![0; rules.goods.len()],
            arrival: None,
        };
        plan.cargo[barley] = 8;
        plan.wanted[fish] = 8;
        let forecast = |state: &EconomyState| {
            let day = look_taste(&rules, state, &state.places[1]).unwrap();
            let taste = day.as_ref().map(LookTaste::snapshot);
            let (dest_want, mut dest_spare) =
                swap::place_totals_with_taste(&rules, &state.places[1], taste.as_ref()).unwrap();
            // Isolate the destination's funded demand from the separately calculated supply.
            dest_spare[fish] = 1000;
            let view = swap::trader_view(&rules, &state.places[0], PEASANT).unwrap();
            let wants = [Want {
                good: fish,
                deficit: 8,
                tier: 0,
                share_pm: 1000,
            }];
            let spoken = vec![0; rules.goods.len()];
            let mut ways = NoWays;
            let mut observer = ();
            let mut looker = Looker {
                rules: &rules,
                state,
                now: 100,
                ways: &mut ways,
                observer: &mut observer,
                opening: false,
                reason: "",
                chosen: None,
            };
            let mut evaluation = Evaluation {
                looker: &mut looker,
                home: 0,
                pop: PEASANT,
                destination: 1,
                limit: 48,
                view: &view,
                wants: &wants,
                dest_want: &dest_want,
                dest_spare: &dest_spare,
                spoken: &spoken,
                available: None,
            };
            evaluation.exchange(&[], &plan).unwrap().0[fish]
        };
        assert_eq!(
            forecast(&state),
            0,
            "late presence is not in today's forecast"
        );
        state.places[1]
            .market
            .snapshot(&present, &wanted, &base, 365)
            .unwrap();
        assert!(
            forecast(&state) > 0,
            "the next day's funded trial can pay for fish"
        );
    }

    fn mixed(out_only: Option<Mode>, back_only: Option<Mode>) -> Shape {
        let held = Held {
            kind: 0,
            number: Some(1),
        };
        Shape {
            land: Some(held),
            boat: Some(held),
            crew: Crew::Full,
            boat_only: false,
            out_only,
            back_only,
        }
    }

    #[test]
    fn each_way_of_a_land_vehicle_with_a_boat_has_the_modes_its_own_itinerary_may_use() {
        // A trip can go out wholly by land with the payment fitted to land, and come home wholly by water with the return fitted to
        // water: the two directions are restricted independently (11d.2: feasibility on each itinerary's legs).
        let shape = mixed(Some(Mode::Land), Some(Mode::Water));
        assert_eq!(shape.modes_for(Way::Out), [Mode::Land]);
        assert_eq!(shape.modes_for(Way::Back), [Mode::Water]);
        let free = mixed(None, Some(Mode::Land));
        assert_eq!(free.modes_for(Way::Out), [Mode::Land, Mode::Water]);
        assert_eq!(free.modes_for(Way::Back), [Mode::Land]);
        let mut boat_alone = mixed(None, None);
        boat_alone.land = None;
        boat_alone.boat_only = true;
        assert_eq!(boat_alone.modes_for(Way::Out), [Mode::Water]);
    }
}
