//! Scheduled and first looks, destination work, and observations.

use super::{
    BTreeMap, BTreeSet, CachedPlace, DataError, Decision, EconomyState, Evaluation, JourneyQuery,
    Look, LookCache, LookInputs, Looker, Party, PlaceState, Rules, Shape, Trip, VehicleParts, Ways,
    Worked, missing_data, trade,
};
use crate::TradeOrders as _;
use crate::last_person_assets::nobody_left;
use crate::swap::HouseholdMarket;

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

    /// Observes a convergence round in a focused test.
    #[cfg(test)]
    fn convergence_round(
        &mut self,
        _back: &[u64],
        _days: u64,
        _loaded: &[u64],
        _next_days: u64,
        _supplies: &[u64],
    ) {
    }

    /// Whether the observer keeps the look trace (CK-455, section 1): the lines are built only when it does, so a game that watches
    /// nothing pays nothing for them.
    fn tracing(&self) -> bool {
        false
    }

    /// One line of the look trace, a canonical text with no timings or search counters in it.
    fn trace(&mut self, _line: &str) {}

    /// The hour's looks begin, whether or not a trader is due (CK-647).
    fn looks_begin(&mut self) {}

    /// The hour's looks have ended, as they should or with an error.
    fn looks_end(&mut self) {}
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
/// is set to this hour and any pending rest look is cleared, and a job or a build is made if the look finds a trip worth it. A pop with
/// nobody left is never due. `built` are the `(place, pop)` of the builds that completed this hour.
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
    latitudes: &BTreeMap<String, i32>,
) -> Result<(), DataError> {
    // An economy that runs without the application's opening writes its first reports here, before any trader acts (CK-653). Every place
    // has a report or none has, so the first place tells.
    if state
        .places
        .first()
        .is_some_and(|place| place.trade.market_report.is_none())
    {
        trade::open_market_reports(rules, &mut state.places)?;
    }
    let mut cache = LookCache::new(state.places.len());
    for (latitude, place) in cache.latitudes.iter_mut().zip(&state.places) {
        *latitude = latitudes.get(&place.id).copied();
    }
    run_looks_with_cache(rules, state, now, built, ways, observer, &mut cache)
}

/// One hour's looks, and the indices of the places whose stock they read in detail. Only tests ask which.
///
/// # Errors
/// Returns an error for inconsistent trade data or a failed way.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn run_looks_worked(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
    ways: &mut dyn Ways,
    observer: &mut dyn LookObserver,
) -> Result<Vec<usize>, DataError> {
    let mut cache = LookCache::new(state.places.len());
    run_looks_with_cache(rules, state, now, &[], ways, observer, &mut cache)?;
    Ok((1..cache.places.len())
        .filter(|&place| cache.places[place].is_some())
        .collect())
}

#[expect(
    clippy::too_many_lines,
    reason = "One pass over the places and their pops: the looks of the hour and the orders that follow from each."
)]
pub(super) fn run_looks_with_cache(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
    built: &[(usize, u32)],
    ways: &mut dyn Ways,
    observer: &mut dyn LookObserver,
    cache: &mut LookCache,
) -> Result<(), DataError> {
    let built: BTreeSet<(usize, u32)> = built.iter().copied().collect();
    for place in 0..state.places.len() {
        for pop in 0..state.places[place].pops.len() {
            if nobody_left(&state.places[place].pops[pop]) {
                continue;
            }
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
            // Every look, whatever it finds, sets its last look and clears the pending rest look (rule 4). Its rotation stays where the
            // last completed look left it until this one and what it orders have succeeded (CK-653).
            let slot = trade::convert(pop);
            let looks = &mut state.places[place].trade.looks;
            let rotation = looks.get(&slot).and_then(|look| look.rotation);
            looks.insert(
                slot,
                Look {
                    last: now,
                    rest: None,
                    rotation,
                },
            );
            // A team that has lost an animal seeks another one first (CK-882).
            let latitude = cache.latitudes[place];
            if trade::order_replacements(state, rules, place, pop, now, latitude)? {
                cache.invalidate_place(place);
            }
            let mut looker = Looker {
                rules,
                state,
                now,
                ways,
                observer: &mut *observer,
                cache,
                opening: false,
                reason: "",
                chosen: None,
                rotation: None,
            };
            let decision = looker.look(place, pop)?;
            let reached = looker.rotation;
            let before = observer
                .tracing()
                .then(|| trade_snapshot(&state.places[place]));
            let mut mutated = false;
            match decision {
                Some(Decision::Trade(plan)) => {
                    let latitude = cache.latitudes[place];
                    crate::expedition::order_trade_at(
                        state, rules, place, pop, *plan, now, latitude,
                    )?;
                    observer.observe(LookEvent::Trade);
                    trade::start_new_job(rules, state, place, now)?;
                    mutated = true;
                }
                Some(Decision::Build { kind, parts, trip }) => {
                    order_build_for(
                        state,
                        rules,
                        place,
                        pop,
                        kind,
                        parts.as_ref(),
                        Some(*trip),
                        now,
                        cache.latitudes[place],
                    )?;
                    observer.observe(LookEvent::Build);
                    trade::start_new_job(rules, state, place, now)?;
                    mutated = true;
                }
                Some(Decision::Given { .. }) => {
                    return Err(missing_data(
                        "trade.look".to_owned(),
                        "a look outside the opening gave a vehicle",
                    ));
                }
                None => {}
            }
            if mutated {
                cache.invalidate_place(place);
            }
            if reached.is_some()
                && let Some(look) = state.places[place].trade.looks.get_mut(&slot)
            {
                look.rotation = reached;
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
    /// Trade jobs made, including jobs that started at once.
    pub jobs: u64,
    /// Vehicles given because a chosen plan lacked them.
    pub given: u64,
    /// Started expeditions and their elapsed historical hours.
    pub started: Vec<(usize, u64, u64)>,
}

/// The opening's first looks (CK-434, part F, 11c.5 rule 19): every trader of `order` looks once, in that order, at hour `now` (the hour
/// before the first tick); a pop with nobody left is passed over. The chooser runs as part D has it with each plan's vehicles either the trader's own and free or new and free,
/// ranked by what a year of the trip costs (a new vehicle's price once), a vehicle of its own before one given on a tie. A plan chosen
/// that lacks a vehicle is given it, already built; the job it makes starts at once if it can. Trip histories are placed after all
/// looks, so no later look observes an earlier trip's history. Every look sets the trader's last look to `stamp`, the first tick.
///
/// # Errors
/// A malformed state or a way the network cannot give; the looks made before the error stand.
pub fn run_first_looks(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
    stamp: u64,
    order: &[(usize, usize)],
    ways: &mut dyn Ways,
    observer: &mut dyn LookObserver,
) -> Result<FirstLooks, DataError> {
    let mut cache = LookCache::new(state.places.len());
    run_first_looks_with_cache(rules, state, now, stamp, order, ways, observer, &mut cache)
}

#[expect(
    clippy::too_many_arguments,
    reason = "The opening's hour, look timestamp, order, network, observer and cache are separate inputs."
)]
pub(super) fn run_first_looks_with_cache(
    rules: &Rules,
    state: &mut EconomyState,
    now: u64,
    stamp: u64,
    order: &[(usize, usize)],
    ways: &mut dyn Ways,
    observer: &mut dyn LookObserver,
    cache: &mut LookCache,
) -> Result<FirstLooks, DataError> {
    let mut report = FirstLooks::default();
    for &(place, pop) in order {
        if nobody_left(&state.places[place].pops[pop]) {
            continue;
        }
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
                rotation: None,
            },
        );
        report.order.push((place, slot));
        let decision = Looker {
            rules,
            state,
            now,
            ways,
            observer: &mut *observer,
            cache,
            opening: true,
            reason: "",
            chosen: None,
            rotation: None,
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
                let home = &mut state.places[place];
                for (kind, number) in held {
                    numbers.push(if let Some(number) = number {
                        number
                    } else {
                        report.given += 1;
                        trade::give_vehicle(rules, home, &mut counters, pop, kind)?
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
        // Remember each started trip for the separate historical placement pass.
        for number in before + 1..=state.trade.expeditions {
            if !state.places[place]
                .trade
                .expeditions
                .iter()
                .any(|trip| trip.number == number)
            {
                return Err(missing_data(
                    "trade.opening".to_owned(),
                    "a started trip is missing",
                ));
            }
            report.started.push((place, number, 0));
            observer.trace(&format!(
                "  started-opening-trip place={} expedition={number}",
                state.places[place].id
            ));
        }
        cache.invalidate_place(place);
        if let Some(snapshot) = &snapshot {
            trace_changes(observer, snapshot, &state.places[place]);
        }
    }
    Ok(report)
}

enum DestinationEvent {
    Look(LookEvent),
    #[cfg(test)]
    Convergence {
        back: Vec<u64>,
        days: u64,
        loaded: Vec<u64>,
        next_days: u64,
        supplies: Vec<u64>,
    },
}

#[derive(Default)]
pub(super) struct DestinationEvents(Vec<DestinationEvent>);

impl LookObserver for DestinationEvents {
    fn observe(&mut self, event: LookEvent) {
        self.0.push(DestinationEvent::Look(event));
    }

    #[cfg(test)]
    fn convergence_round(
        &mut self,
        back: &[u64],
        days: u64,
        loaded: &[u64],
        next_days: u64,
        supplies: &[u64],
    ) {
        self.0.push(DestinationEvent::Convergence {
            back: back.to_vec(),
            days,
            loaded: loaded.to_vec(),
            next_days,
            supplies: supplies.to_vec(),
        });
    }
}

pub(super) struct DestinationOutcome {
    pub(super) destination: usize,
    pub(super) events: DestinationEvents,
    pub(super) snapshot: Option<CachedPlace>,
    pub(super) worked: Result<Option<Worked>, DataError>,
}

/// The households of a destination that sell to this trader: those that want a good it has to spare. A seller takes payment only in
/// goods it wants, so the others' goods are not to be had (CK-716).
pub(super) fn sellers_to<'a>(
    input: &LookInputs<'_>,
    households: &'a [HouseholdMarket],
) -> Vec<&'a HouseholdMarket> {
    households
        .iter()
        .filter(|household| {
            input
                .cargo_goods
                .iter()
                .any(|&good| household.want[good] > 0)
        })
        .collect()
}

/// What these sellers offer of the goods the trader wants, by good.
pub(super) fn offer_of(input: &LookInputs<'_>, sellers: &[&HouseholdMarket]) -> Vec<u128> {
    let mut offer = vec![0_u128; input.rules.goods.len()];
    for want in input.wants {
        offer[want.good] = sellers.iter().fold(0, |sum, seller| {
            sum.saturating_add(seller.surplus[want.good])
        });
    }
    offer
}

pub(super) fn work_destination(
    input: &LookInputs<'_>,
    destination: usize,
    shapes: &[Shape],
    parties: &BTreeMap<Party, Vec<String>>,
    cache: &LookCache,
    spoken: &[u64],
    journey: &mut JourneyQuery<'_>,
) -> DestinationOutcome {
    let mut outcome = DestinationOutcome {
        destination,
        events: DestinationEvents::default(),
        snapshot: None,
        worked: Ok(None),
    };
    outcome.events.observe(LookEvent::Destination);
    let cached = cache.places[destination].as_ref().filter(|_| cache.enabled);
    let entry = if let Some(cached) = cached {
        cached
    } else {
        let latitude = cache.latitudes[destination];
        match CachedPlace::build_at(input.rules, input.state, destination, latitude) {
            Ok(entry) => outcome.snapshot.insert(entry),
            Err(problem) => {
                outcome.worked = Err(problem);
                return outcome;
            }
        }
    };
    let sellers = sellers_to(input, entry.snapshot.households());
    let offer = offer_of(input, &sellers);
    let mut evaluation = Evaluation {
        input: *input,
        journey,
        observer: &mut outcome.events,
        destination,
        sellers: &sellers,
        offer: &offer,
        spoken,
        orders: entry.snapshot.funded_orders(),
        food_parties: BTreeMap::new(),
        outbound_ages: BTreeMap::new(),
    };
    outcome.worked = evaluation.cheapest(shapes, parties);
    outcome
}

pub(super) fn gather_destinations(
    state: &EconomyState,
    cache: &mut LookCache,
    observer: &mut dyn LookObserver,
    best: &mut Option<(usize, Worked)>,
    outcomes: impl IntoIterator<Item = DestinationOutcome>,
) -> Result<(), DataError> {
    for outcome in outcomes {
        let destination = outcome.destination;
        for event in outcome.events.0 {
            match event {
                DestinationEvent::Look(event) => observer.observe(event),
                #[cfg(test)]
                DestinationEvent::Convergence {
                    back,
                    days,
                    loaded,
                    next_days,
                    supplies,
                } => {
                    observer.convergence_round(&back, days, &loaded, next_days, &supplies);
                }
            }
        }
        if let Some(entry) = outcome.snapshot {
            cache.insert(destination, entry);
        }
        let Some(worked) = outcome.worked? else {
            continue;
        };
        // The greatest gain, then the shorter round trip, then the place id (rule 13).
        let better = best.as_ref().is_none_or(|(old_destination, old)| {
            worked.gain > old.gain
                || (worked.gain == old.gain
                    && (worked.hours < old.hours
                        || (worked.hours == old.hours
                            && state.places[destination].id < state.places[*old_destination].id)))
        });
        if better {
            *best = Some((destination, worked));
        }
    }
    Ok(())
}

/// Orders a build as [`trade::TradeOrders::order_build`] does, of the `parts` and for the trip `trip` a trader's look has chosen
/// (11b.4 rule 14, CK-731).
///
/// # Errors
/// As [`trade::TradeOrders::order_build`].
#[expect(
    clippy::too_many_arguments,
    reason = "The order names its trader, its vehicle, the vehicle's parts and the trip it is for."
)]
pub(crate) fn order_build_for(
    economy: &mut EconomyState,
    rules: &Rules,
    place: usize,
    pop: usize,
    kind: usize,
    parts: Option<&VehicleParts>,
    trip: Option<Trip>,
    now: u64,
    latitude_e4: Option<i32>,
) -> Result<u64, DataError> {
    let id = rules
        .vehicles
        .get(kind)
        .ok_or_else(|| missing_data("trade.order_build".to_owned(), "vehicle kind is missing"))?
        .id
        .clone();
    let number = trade::order_build_of(economy, rules, place, pop, &id, (parts, now), latitude_e4)?;
    if let Some(job) = economy.places[place]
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
