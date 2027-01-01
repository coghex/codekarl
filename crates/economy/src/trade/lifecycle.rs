//! Starting, completing, giving up, and advancing trade jobs.

use super::attendance::count_job;
use super::{
    Hands, Job, JobKind, NOON, TradeCounters, Vehicle, convert, free_hand_count,
    pay_from_with_locks, place_head, pop_wage, record_hired_wage, reserve_hands,
    wage_goods_with_locks,
};
use crate::last_person_assets::nobody_left;
use crate::{DataError, EconomyState, PlaceState, Rules, herd_rooms, missing_data, receive_pop};
use ck_sim::{Date, GameTime};
use rayon::prelude::{IntoParallelIterator, ParallelIterator};
use std::collections::BTreeMap;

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
        JobKind::Replace { vehicle, .. } => {
            let vehicle = *vehicle;
            return super::replacement::put_to(rules, place, index, vehicle);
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
            let mut wage_age = pay_from_with_locks(rules, &mut work, trader, good, units, locks)?;
            let before = work.pops[pop].stock[good];
            let unaccepted = receive_pop(rules, &mut work.pops[pop], good, units)?;
            if unaccepted != 0 {
                return Err(missing_data(
                    "trade.wage".to_owned(),
                    "a wage the store accepted no longer fits",
                ));
            }
            let key = u32::try_from(good)
                .map_err(|_| missing_data("trade.spoilage".into(), "good index overflow"))?;
            wage_age
                .transfer(
                    &mut work.pops[pop].consumption.stock_spoilage,
                    key,
                    units,
                    units,
                    before,
                    1,
                )
                .ok_or_else(|| missing_data("trade.spoilage".into(), "invalid wage receipt age"))?;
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

/// The hands a completed build releases, by `(building, pop)`, and the pops whose builds are done.
type Completed = (BTreeMap<(u32, u32), u64>, Vec<u32>);

/// Completes the builds whose time is up: the inputs and the animals are in the vehicle, which belongs to the trader pop, free, and the
/// job ends (r5 3.4, 11b.2 rule 4). A vehicle for a pop with nobody left passes on at once, as an estate's does.
/// Returns the hands released, by pop, and the pops whose builds are done, which look again at once (11b.4 rule 14).
fn complete_builds(
    rules: &Rules,
    month: u8,
    quality: &crate::FarmlandQuality,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    now: u64,
) -> Result<Completed, DataError> {
    let mut released = BTreeMap::new();
    let mut built = Vec::new();
    let mut index = 0;
    while index < place.trade.jobs.len() {
        // A build whose animals starved stops, and waits for others.
        if place.trade.jobs[index].lost_animals()
            && let Some(hands) = place.trade.jobs[index].hands.take()
        {
            free_hands(rules, month, quality, place, &hands, now, &mut released)?;
        }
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
        // Its materials cease to be a food holding when the build is completed.
        place.trade.job_spoilage.remove(&job.number);
        if let Some(hands) = &job.hands {
            free_hands(rules, month, quality, place, hands, now, &mut released)?;
        }
        let JobKind::Build { vehicle, parts, .. } = job.kind else {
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
            parts,
            gift: false,
            animals: job.animals,
            fleece: job.fleece,
            conditions: job.conditions,
        });
        let slot = job.pop as usize;
        let trader = place
            .pops
            .get(slot)
            .ok_or_else(|| missing_data("trade.builds".to_owned(), "no such pop slot"))?;
        if nobody_left(trader) {
            crate::contracts::release_vehicles(rules, place, slot)
                .map_err(|problem| missing_data("trade.builds".to_owned(), problem))?;
        }
        built.push(job.pop);
    }
    Ok((released, built))
}

/// The hands of a build go home, and the places they left are counted in `released`.
fn free_hands(
    rules: &Rules,
    month: u8,
    quality: &crate::FarmlandQuality,
    place: &mut PlaceState,
    hands: &Hands,
    now: u64,
    released: &mut BTreeMap<(u32, u32), u64>,
) -> Result<(), DataError> {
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
    Ok(())
}

/// Gives the pop `pop` of `place` a vehicle of the rules' `kind`, free and already built, with a team of its own, as the opening does
/// (r141: no inputs, no hands, no herd loses an animal). Returns its number, the next of the economy's.
///
/// # Errors
/// Vehicle numbers used up, or a kind that cannot be made of anything.
pub(crate) fn give_vehicle(
    rules: &Rules,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    pop: usize,
    kind: usize,
) -> Result<u64, DataError> {
    let number = counters
        .vehicles
        .checked_add(1)
        .ok_or_else(|| missing_data("trade.vehicles".to_owned(), "vehicle numbers are used up"))?;
    let here = |good| super::is_here(place, good);
    let vehicle = Vehicle::given(rules, (number, kind, pop), here)?;
    counters.vehicles = number;
    place.trade.vehicles.push(vehicle);
    Ok(number)
}

/// Makes free vehicles of the boats whose levels are gone, once the step that took the levels stands: place by place, each to the
/// first pop of its building's kind of owner that has people, else to the first pop that has any. Without people it is lost.
///
/// # Errors
/// Vehicle numbers used up.
pub(crate) fn give_freed_boats(
    rules: &Rules,
    places: &mut [PlaceState],
    counters: &mut TradeCounters,
) -> Result<(), DataError> {
    for place in places {
        for (owner, kind) in std::mem::take(&mut place.trade.freed_boats) {
            let first = |kind: Option<&str>| {
                place.pops.iter().position(|pop| {
                    pop.workers + pop.dependents > 0 && kind.is_none_or(|kind| pop.kind == kind)
                })
            };
            if let Some(pop) = first(Some(owner)).or_else(|| first(None)) {
                give_vehicle(rules, place, counters, pop, kind as usize)?;
            }
        }
    }
    Ok(())
}

/// Gives up a job that was not started in time: it holds no people, a live animal goes back as 11b.1 says and the rest stays with it
/// and is on offer, and its goods go back to the trader as room allows (r5 3.4).
pub(super) fn give_up(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
    now: u64,
) -> Result<(), DataError> {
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
    place_held_animals(rules, place, index)
}

/// Offers what a given-up job holds of animals to its trader as an arriving head is (11b.1 rule 1), each with its share of the fleece.
/// What finds no place stays with the job (CK-719).
fn place_held_animals(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
) -> Result<(), DataError> {
    for species in 0..rules.herd_species.len() {
        let job = &mut place.trade.jobs[index];
        let pop = job.pop as usize;
        let held = job.animals[species];
        if held == 0 {
            continue;
        }
        let arriving = job.herd(rules, species).take(held)?;
        let left = place_head(rules, place, pop, species, arriving)?;
        place.trade.jobs[index].herd(rules, species).put(left)?;
    }
    Ok(())
}

/// Returns what a given-up job holds of goods to its trader's store as room allows, nothing destroyed, and ends the job when it holds
/// nothing at all.
fn settle_given_up(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
    interval: &mut crate::SupperState,
) -> Result<(), DataError> {
    let returned = return_goods(rules, place, index, false)?;
    interval.interval_flow(&place.id, "given-up job goods returned", &returned, true)?;
    Ok(())
}

/// Moves what a job holds of goods, with their age, to its trader's store: as its room allows, or `whole` whatever its room. Returns
/// what the store took.
fn return_goods(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
    whole: bool,
) -> Result<Vec<u64>, DataError> {
    let mut returned = vec![0; rules.goods.len()];
    let pop = place.trade.jobs[index].pop as usize;
    let number = place.trade.jobs[index].number;
    let mut age = place.trade.job_spoilage.remove(&number).unwrap_or_default();
    for (good, returned_units) in returned.iter_mut().enumerate() {
        let units = place.trade.jobs[index].stock[good];
        if units == 0 {
            continue;
        }
        let left = if whole {
            let stock = &mut place.pops[pop].stock[good];
            *stock = stock
                .checked_add(units)
                .ok_or_else(|| missing_data("trade.estate".into(), "stock addition overflow"))?;
            0
        } else {
            receive_pop(rules, &mut place.pops[pop], good, units)?
        };
        let accepted = units - left;
        *returned_units = accepted;
        let before = place.pops[pop].stock[good]
            .checked_sub(accepted)
            .ok_or_else(|| missing_data("trade.spoilage".into(), "invalid return receipt"))?;
        let key = u32::try_from(good)
            .map_err(|_| missing_data("trade.spoilage".into(), "good index overflow"))?;
        age.transfer(
            &mut place.pops[pop].consumption.stock_spoilage,
            key,
            units,
            accepted,
            before,
            1,
        )
        .ok_or_else(|| missing_data("trade.spoilage".into(), "invalid return age"))?;
        place.trade.jobs[index].stock[good] = left;
    }
    if !age.is_empty() {
        place.trade.job_spoilage.insert(number, age);
    }
    Ok(returned)
}

/// Ends the jobs of a pop that have not started, when its last person dies (before its estate is captured) or leaves: they are given up, the
/// animals no herd takes are slaughtered at once, and all their goods join the pop's store. Returns the goods that joined it, or none
/// if there was no such job. An error can leave the place half changed, so the caller passes a staged one.
pub(crate) fn end_unstarted_jobs(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
) -> Result<Option<Vec<u64>>, DataError> {
    let unstarted = |job: &Job| job.pop as usize == pop && job.hands.is_none();
    if !place.trade.jobs.iter().any(unstarted) {
        return Ok(None);
    }
    check_lengths(rules, place, pop)?;
    for index in 0..place.trade.jobs.len() {
        let job = &place.trade.jobs[index];
        if unstarted(job) && job.waiting() {
            // The hour is not kept: the job ends below.
            let hour = job.made;
            give_up(rules, place, index, hour)?;
        }
    }
    let mut joined = vec![0_u64; rules.goods.len()];
    while let Some(index) = place.trade.jobs.iter().position(unstarted) {
        slaughter_held(rules, place, index)?;
        for (total, units) in joined
            .iter_mut()
            .zip(return_goods(rules, place, index, true)?)
        {
            *total = total
                .checked_add(units)
                .ok_or_else(|| missing_data("trade.estate".into(), "job goods overflow"))?;
        }
        let job = place.trade.jobs.remove(index);
        place.trade.job_spoilage.remove(&job.number);
    }
    Ok(Some(joined))
}

/// Refuses a place whose goods or animals do not match the rules, before the unstarted jobs of `pop` end: the pop's store, all its
/// jobs, and what `place_head` reads, which is the unstarted jobs of the other pops and the herds.
fn check_lengths(rules: &Rules, place: &PlaceState, pop: usize) -> Result<(), DataError> {
    let (goods, species) = (rules.goods.len(), rules.herd_species.len());
    let mut matching = place.pops[pop].stock.len() == goods
        && place
            .trade
            .jobs
            .iter()
            .filter(|job| job.pop as usize == pop || job.hands.is_none())
            .all(|job| {
                [job.need_goods.len(), job.stock.len()] == [goods; 2]
                    && [job.need_animals.len(), job.animals.len()] == [species; 2]
            });
    for building in &place.buildings {
        // A building that keeps no herd may have no counts at all.
        if building.herds.len() != species {
            matching &= building.herds.is_empty()
                && herd_rooms(rules, building)?.iter().all(Option::is_none);
        }
    }
    if matching {
        Ok(())
    } else {
        Err(missing_data(
            "trade.estate".into(),
            "goods and animals do not match the rules",
        ))
    }
}

/// Slaughters the animals a given-up job still holds once the set time since it was given up has passed: their meat, hide and wool go to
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
    slaughter_held(rules, place, index)
}

/// Turns the animals a job holds into what they give in its stock.
fn slaughter_held(rules: &Rules, place: &mut PlaceState, index: usize) -> Result<(), DataError> {
    let job = &mut place.trade.jobs[index];
    for species in 0..rules.herd_species.len() {
        let heads = job.animals[species];
        let animals = job.herd(rules, species).take(heads)?;
        for (good, units) in crate::herd_condition::carcasses(rules, species, &animals)? {
            job.stock[good] = job.stock[good]
                .checked_add(units)
                .ok_or_else(|| missing_data("trade.slaughter".to_owned(), "yield overflow"))?;
        }
    }
    job.fleece.clear();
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
    quality: &BTreeMap<String, crate::FarmlandQuality>,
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
    run_trade_hour_with_looks_and_quality(
        rules,
        state,
        date,
        ways,
        observer,
        None,
        &BTreeMap::new(),
    )
}

/// Run trade and looks with the map's place qualities for returning worker transfers, and the places' latitudes. The homes of a place
/// without one order food as if no body were short of a nutrient (CK-799).
///
/// # Errors
/// Rejects malformed saved trade state or a route the network cannot provide.
pub fn run_trade_hour_with_looks_and_quality(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    ways: &mut dyn crate::choose::Ways,
    observer: &mut dyn crate::choose::LookObserver,
    quality: Option<&BTreeMap<String, crate::FarmlandQuality>>,
    latitudes: &BTreeMap<String, i32>,
) -> Result<(), DataError> {
    let built = run_hour(rules, state, date, quality)?;
    if !rules.expedition.looks {
        return Ok(());
    }
    let now = GameTime::from_date(date)
        .map_err(|_| missing_data("trade.hour".to_owned(), "the date is outside the calendar"))?
        .hours();
    observer.looks_begin();
    let looked = crate::choose::run_looks(rules, state, now, &built, ways, observer, latitudes);
    observer.looks_end();
    looked
}

/// The hour's builds, jobs and expeditions, without the looks; returns the `(place, pop)` of each build that completed.
fn run_hour(
    rules: &Rules,
    state: &mut EconomyState,
    date: Date,
    quality: Option<&BTreeMap<String, crate::FarmlandQuality>>,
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
    // Stage only places whose hour can touch pops, buildings, counters or supper.
    // Places whose only activity is waiting jobs or mid-leg expeditions never clone `PlaceState`.
    // Expedition stepping is deferred until the ordered place-index loop so earlier full-path
    // errors always take precedence before any later expedition is stepped.
    let mut counters = state.trade.clone();
    let mut interval = state.supper.clone();
    let mut active: Vec<(usize, PlacePlan)> = Vec::new();
    let mut full_indices: Vec<usize> = Vec::new();
    for (index, place) in state.places.iter().enumerate() {
        if place.trade.jobs.is_empty() && place.trade.expeditions.is_empty() {
            continue;
        }
        match classify_quiet_place(rules, place, &state.contracts, &counters, date, now) {
            PlacePlan::Skip => {}
            PlacePlan::MaybeQuietExpeditions => {
                active.push((index, PlacePlan::MaybeQuietExpeditions));
            }
            PlacePlan::Full => {
                active.push((index, PlacePlan::Full));
                full_indices.push(index);
            }
        }
    }
    let places = &state.places;
    let clone_place = |index: usize| (index, places[index].clone());
    let mut pre_cloned: std::collections::VecDeque<_> = if full_indices.len() <= 1 {
        full_indices.into_iter().map(clone_place).collect()
    } else {
        full_indices
            .into_par_iter()
            .map(clone_place)
            .collect::<Vec<_>>()
            .into()
    };

    let unscaled = crate::FarmlandQuality::uniform(1000);
    let mut fast_expeditions: Vec<(usize, Vec<crate::expedition::Expedition>)> = Vec::new();
    let mut worked: Vec<(usize, PlaceState)> = Vec::with_capacity(pre_cloned.len());
    let mut built = Vec::new();
    for (index, plan) in active {
        let original = &state.places[index];
        let mut place = match plan {
            PlacePlan::Skip => continue,
            PlacePlan::MaybeQuietExpeditions => {
                if let Some(stepped) =
                    try_step_quiet_expeditions(rules, &original.trade.expeditions, now)
                {
                    fast_expeditions.push((index, stepped));
                    continue;
                }
                original.clone()
            }
            PlacePlan::Full => {
                let (cloned_index, place) = pre_cloned.pop_front().expect("full place pre-cloned");
                debug_assert_eq!(cloned_index, index);
                place
            }
        };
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
                .unwrap_or(&unscaled),
            &locks,
            &mut interval,
        )? {
            built.push((index, pop));
        }
        worked.push((index, place));
    }
    state.trade = counters;
    state.supper = interval;
    for (index, expeditions) in fast_expeditions {
        state.places[index].trade.expeditions = expeditions;
    }
    for (index, place) in &mut worked {
        std::mem::swap(&mut state.places[*index], place);
    }
    // Reuse the staged rows for the displaced originals. Release them together
    // and join on the existing pool before returning to the trader looks.
    if worked.len() <= 1 {
        drop(worked);
    } else {
        worked.into_par_iter().for_each(drop);
    }
    Ok(built)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlacePlan {
    Skip,
    MaybeQuietExpeditions,
    Full,
}

/// Classifies an active place without stepping expeditions or cloning `PlaceState`.
fn classify_quiet_place(
    rules: &Rules,
    place: &PlaceState,
    contracts: &crate::contracts::ContractBook,
    counters: &TradeCounters,
    date: Date,
    now: u64,
) -> PlacePlan {
    let jobs_quiet = place.trade.jobs.iter().all(|job| {
        !(job.given_up.is_some()
            || job.ready()
            || job.lost_animals()
            || job.hands.as_ref().is_some_and(|hands| hands.done <= now)
            || (job.waiting() && job.made.saturating_add(rules.job_giveup_hours) <= now))
    }) && place
        .trade
        .job_spoilage
        .keys()
        .all(|number| place.trade.jobs.iter().any(|job| job.number == *number))
        && (date.hour != NOON
            || (place
                .trade
                .expeditions
                .iter()
                .all(|expedition| expedition.number <= counters.expeditions)
                && !place.trade.jobs.iter().any(|waiting| {
                    waiting.waiting()
                        && place.trade.jobs.iter().any(|staffed| {
                            staffed.hands.is_some() && staffed.number == waiting.number
                        })
                })));
    if !jobs_quiet
        || super::replacement::any_stale(rules, place)
        || crate::contracts::PlaceEstateLocks::snapshot(place, contracts).is_none()
    {
        return PlacePlan::Full;
    }
    if place.trade.expeditions.is_empty() {
        PlacePlan::Skip
    } else {
        PlacePlan::MaybeQuietExpeditions
    }
}

/// Steps only a quiet place's expeditions; returns `None` if any expedition arrives or errors,
/// signaling fallback to the full `hour_of_place` path.
fn try_step_quiet_expeditions(
    rules: &Rules,
    expeditions: &[crate::expedition::Expedition],
    now: u64,
) -> Option<Vec<crate::expedition::Expedition>> {
    let mut stepped = expeditions.to_vec();
    for expedition in &mut stepped {
        if !expedition.daily && expedition.left == now {
            continue;
        }
        if !matches!(crate::expedition::step(rules, expedition, now), Ok(false)) {
            return None;
        }
    }
    Some(stepped)
}

#[expect(
    clippy::too_many_arguments,
    reason = "The hourly transaction shares its place locks and stock interval ledger."
)]
fn hour_of_place(
    rules: &Rules,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    date: Date,
    now: u64,
    quality: &crate::FarmlandQuality,
    locks: &crate::contracts::PlaceEstateLocks,
    interval: &mut crate::SupperState,
) -> Result<Vec<u32>, DataError> {
    let (mut released, built) = complete_builds(rules, date.month, quality, place, counters, now)?;
    // Expeditions move one hour, arrive and unload, before the day's jobs start (11c.1 rule 2), so the people and vehicles that come
    // home this hour can be hired and reserved by a job that starts in it.
    let came_home = crate::expedition::move_expeditions(
        rules, place, counters, now, date.month, quality, locks, interval,
    )?;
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
    super::replacement::give_up_stale(rules, place, now)?;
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
        // A herd of the trader's may have got room since the last hour, so its animals try again before their time runs out (CK-719).
        if place.trade.jobs[index].given_up.is_some() {
            place_held_animals(rules, place, index)?;
        }
        slaughter(rules, place, index, now)?;
        if place.trade.jobs[index].given_up.is_some() {
            settle_given_up(rules, place, index, interval)?;
        }
    }
    place.trade.jobs.retain(|job| {
        job.given_up.is_none()
            || job.stock.iter().any(|units| *units > 0)
            || job.animals.iter().any(|head| *head > 0)
    });
    place
        .trade
        .job_spoilage
        .retain(|number, _| place.trade.jobs.iter().any(|job| job.number == *number));
    Ok(built)
}

#[cfg(test)]
#[path = "lifecycle_staging_tests.rs"]
mod staging_tests;
