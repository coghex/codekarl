//! Trade job dispatch, hired-hand day counts, expedition movement, and return completion.

use super::{
    BTreeMap, DataError, Expedition, ExpeditionVehicle, Group, Hours, HoursTotal, JobKind, Leg,
    Limiter, Mode, Phase, PlaceState, Plan, Rules, TradeCounters, assign_leg, missing_data,
    pace_of, species_of, step, trade, unload, whole,
};

/// The whole ticks a stretch of travel of `hours` takes: it moves one hour at each tick, so the hours rounded up, and at least one.
pub(crate) fn ticks_of(hours: &Hours) -> Option<u64> {
    u64::try_from(hours.ceil().to_integer())
        .ok()
        .map(|ticks| ticks.max(1))
}

/// The days a hired hand is paid for (r5 3.4: the days of the whole job, a trip of hours counting as a day), worked from the ticks the
/// simulation will run: the expedition first moves at tick `first` (the noon tick itself for a job started in the daily step, the next
/// one for a job started in the hour's step), arrives at the tick its outbound travel ends, trades at the first noon whose cutoff of
/// 11:00 it met, and starts back in that noon's step to move in the same tick (11c.1). The days are the hours from the start to the
/// tick it is home, rounded up, never fewer than one. `None` when a leg cannot be made or a time is not representable.
pub(crate) fn plan_days(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    plan: &Plan,
    now: u64,
    first: u64,
) -> Option<u64> {
    let (_, _, home) = plan_ticks(rules, vehicles, people, plan, first)?;
    let elapsed = home.checked_sub(now)?;
    Some(elapsed.div_ceil(24).max(1))
}

/// Forecast arrival, last market noon and home tick using dispatch's saved loads.
pub(crate) fn plan_ticks(
    rules: &Rules,
    vehicles: &[ExpeditionVehicle],
    people: u64,
    plan: &Plan,
    first: u64,
) -> Option<(u64, u64, u64)> {
    let paced = |legs: &[Leg], cargo: &[u64]| -> Option<u64> {
        let mut total = HoursTotal::new();
        for leg in legs {
            let assigned = assign_leg(rules, vehicles, people, cargo, &plan.supplies, leg.mode)?;
            let (pace, _) = pace_of(
                rules,
                vehicles,
                &assigned,
                leg.mode,
                false,
                vehicles.is_empty(),
            );
            total.add(leg, pace);
        }
        ticks_of(&total.total())
    };
    let out = paced(&plan.out, &plan.cargo)?;
    let back = paced(&plan.back, plan.back_load.as_ref().unwrap_or(&plan.wanted))?;
    // The tick its outbound travel ends in: movement ticks first, first + 1, ...
    let arrival = first.checked_add(out)?.checked_sub(1)?;
    let (day, hour) = (arrival / 24, arrival % 24);
    let day = if hour <= 11 { day } else { day.checked_add(1)? };
    let noon = day.checked_mul(24)?.checked_add(12)?;
    let departure =
        noon.checked_add(u64::from(plan.market_days.checked_sub(1)?).checked_mul(24)?)?;
    let home = departure.checked_add(back)?.checked_sub(1)?;
    Some((arrival, departure, home))
}

/// The most units of one good a plan may take, bring back or carry as supplies: with a good's smallest weight a cart's load is far
/// below it, and it bounds the search for what fits (11c.2 rule 5) to a few million amounts at the most.
pub(crate) const MOST_UNITS: u64 = 1 << 22;

/// Whether every leg of both ways of a plan assigns with what it takes out and what it is to bring back (11c.2 rule 7).
fn plan_assigns(rules: &Rules, vehicles: &[ExpeditionVehicle], people: u64, plan: &Plan) -> bool {
    let ways = [
        (&plan.out, &plan.cargo),
        (&plan.back, plan.back_load.as_ref().unwrap_or(&plan.wanted)),
    ];
    ways.iter().all(|(legs, load)| {
        [Mode::Land, Mode::Water]
            .into_iter()
            .filter(|mode| legs.iter().any(|leg| leg.mode == *mode))
            .all(|mode| assign_leg(rules, vehicles, people, load, &plan.supplies, mode).is_some())
    })
}

/// Pays the hired households of a trip in turn and holds everyone who goes, on a copy of the place. `None` if too few are at home or
/// one of them cannot be paid.
fn hire_people(
    rules: &Rules,
    place: &PlaceState,
    trader: usize,
    plan: &Plan,
    days: u128,
    order: trade::WageOrder,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<Option<(PlaceState, Vec<Group>)>, DataError> {
    let mut work = place.clone();
    let mut groups = Vec::with_capacity(plan.people.len());
    for (pop, count) in &plan.people {
        let pop = *pop as usize;
        let home = trade::free_hand_count(&work, pop)?;
        if home < *count {
            return Ok(None);
        }
        let mut paid = Vec::new();
        if pop != trader {
            let wage = u128::from(*count)
                .saturating_mul(u128::from(trade::pop_wage(rules, &work, pop)))
                .saturating_mul(days)
                / 30
                + 1;
            let Some((good, units)) =
                trade::wage_goods_in(order, rules, &work, trader, pop, wage, locks)?
            else {
                return Ok(None);
            };
            let mut wage_age =
                trade::pay_from_with_locks(rules, &mut work, trader, good, units, locks)?;
            let before = work.pops[pop].stock[good];
            if crate::receive_pop(rules, &mut work.pops[pop], good, units)? != 0 {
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
            paid.push((trade::convert(good), units));
        }
        let (by_building, rows) = trade::reserve_hands(rules, &mut work, pop, *count)?;
        for &(good, units) in &paid {
            let good = usize::try_from(good)
                .map_err(|_| missing_data("trade.wage".into(), "good index overflow"))?;
            trade::record_hired_wage(rules, &mut work, trader, pop, good, units)?;
        }
        groups.push(Group {
            pop: trade::convert(pop),
            count: *count,
            by_building,
            rows,
            paid,
        });
    }
    Ok(Some((work, groups)))
}

/// Starts a trade job whose goods are gathered if its people are at home and willing and its legs assign: hired pops are paid in goods,
/// the people are held, and the job's stockpile becomes an expedition (r5 3.4, 3.6; 11c.2 rule 7). Returns whether it started; a job
/// that cannot start keeps gathering and is given up in time.
#[expect(
    clippy::too_many_lines,
    reason = "The checks, the wages and the new expedition are one all-or-nothing start, kept in one place."
)]
pub(crate) fn start_trade(
    rules: &Rules,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    index: usize,
    now: u64,
    moves_now: bool,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<bool, DataError> {
    let job = &place.trade.jobs[index];
    let JobKind::Trade { plan } = &job.kind else {
        return Ok(false);
    };
    let plan = (**plan).clone();
    let trader = job.pop as usize;
    let entry = || format!("trade.start.{}", job.number);
    let number = counters
        .expeditions
        .checked_add(1)
        .ok_or_else(|| missing_data(entry(), "expedition numbers are used up"))?;
    let mut vehicles = Vec::with_capacity(plan.vehicles.len());
    for wanted in &plan.vehicles {
        let found = place
            .trade
            .vehicles
            .iter()
            .find(|vehicle| vehicle.number == *wanted && vehicle.pop as usize == trader)
            .ok_or_else(|| missing_data(entry(), "the plan names a vehicle the trader has not"))?;
        if !found.complete(rules) {
            return Ok(false);
        }
        vehicles.push(ExpeditionVehicle {
            number: found.number,
            kind: found.kind,
            worn_hours: whole(0),
        });
    }
    let people = plan
        .people
        .iter()
        .try_fold(0_u64, |sum, (_, count)| sum.checked_add(*count))
        .ok_or_else(|| missing_data(entry(), "the plan's people overflow"))?;
    if !plan_assigns(rules, &vehicles, people, &plan) {
        return Ok(false);
    }
    // The wage is for the days of the trip out of thirty, a trip of hours counting as a day (r5 3.4), worked from the ticks it will run.
    let first = if moves_now {
        now
    } else {
        now.saturating_add(1)
    };
    let Some(days) = plan_days(rules, &vehicles, people, &plan, now, first) else {
        // A trip that cannot be timed is not started; the job keeps gathering and is given up in time.
        return Ok(false);
    };
    let days = u128::from(days);
    let hire = |order| hire_people(rules, place, trader, &plan, days, order, locks);
    let mut hired = hire(trade::WageOrder::NeedsFirst)?;
    // Needs first can use up what a second household would have taken, and one alone can be paid in either order. Then all are paid
    // in the other, so that no trip stays for it (CK-699).
    let households = plan
        .people
        .iter()
        .filter(|(pop, _)| *pop as usize != trader);
    if hired.is_none() && households.count() > 1 {
        hired = hire(trade::WageOrder::UnitsFirst)?;
    }
    let Some((mut work, groups)) = hired else {
        return Ok(false);
    };
    let mut food =
        crate::food_expedition::dispatched_roster(rules, &work, &groups).ok_or_else(|| {
            missing_data(
                "trade.food_roster".into(),
                "cannot capture dispatched cells",
            )
        })?;
    let gathered = work.trade.jobs.remove(index);
    let mut job_age = work
        .trade
        .job_spoilage
        .remove(&gathered.number)
        .unwrap_or_default();
    let mut cargo_age = crate::spoilage::Ages::default();
    for good in 0..rules.goods.len() {
        let key = u32::try_from(good)
            .map_err(|_| missing_data("trade.spoilage".into(), "good index overflow"))?;
        // Live animals are gathered in the separate herd vector, not job stock.
        if species_of(rules, good).is_some() {
            continue;
        }
        let stock = gathered.stock[good];
        let cargo = plan.cargo[good];
        let supplies = plan.supplies[good];
        job_age
            .transfer(&mut cargo_age, key, stock, cargo, 0, 1)
            .and_then(|()| {
                job_age.transfer(
                    &mut food.supply_spoilage,
                    key,
                    stock.checked_sub(cargo)?,
                    supplies,
                    0,
                    1,
                )
            })
            .ok_or_else(|| {
                missing_data(
                    "trade.spoilage".into(),
                    "job age cannot be split for dispatch",
                )
            })?;
    }
    if !job_age.is_empty() {
        return Err(missing_data(
            "trade.spoilage".into(),
            "dispatch left aged stock behind",
        ));
    }
    let mut expedition = Expedition {
        food,
        cargo_spoilage: cargo_age,
        number,
        trader: trade::convert(trader),
        cargo: plan.cargo.clone(),
        fleece: gathered.fleece,
        conditions: gathered.conditions,
        received: vec![0; rules.goods.len()],
        received_live: vec![0; rules.goods.len()],
        received_spoilage: crate::spoilage::Ages::default(),
        sold: vec![0; rules.goods.len()],
        homeward_load: vec![0; rules.goods.len()],
        market_packed_cargo: vec![0; rules.goods.len()],
        market_packed_supplies: plan.supplies.clone(),
        market_appended: vec![0; rules.goods.len()],
        market_departure_bought: vec![0; rules.goods.len()],
        market_departure_supplies: vec![0; rules.goods.len()],
        received_fleece: BTreeMap::new(),
        received_conditions: crate::herd_condition::Conditions::default(),
        supplies: plan.supplies.clone(),
        loaded: plan.supplies.clone(),
        plan,
        groups,
        vehicles,
        gone: false,
        fed: None,
        phase: Phase::Outbound,
        traded: false,
        leg: 0,
        done: whole(0),
        pace_pm: rules.expedition.walking_pace_pm,
        limiter: Limiter::Nothing,
        reckoned: Vec::new(),
        reckoned_cargo: Vec::new(),
        reckoned_mode: Mode::Land,
        left: now,
        arrived: None,
        daily: moves_now,
    };
    expedition.set_pace(rules)?;
    work.trade.expeditions.push(expedition);
    counters.expeditions = number;
    *place = work;
    Ok(true)
}

/// Counts the noon just spent as a day away for the people of one expedition, at the building each is taken from (r5 3.6); `counted`
/// are the hands a build has just released at this noon, whose day was already counted in the build.
pub(super) fn count_people(
    place: &mut PlaceState,
    groups: &[Group],
    counted: &mut BTreeMap<(u32, u32), u64>,
) {
    for group in groups {
        for (building, count) in &group.by_building {
            let key = (*building, group.pop);
            let matched = counted.get_mut(&key).map_or(0, |free| {
                let matched = (*free).min(*count);
                *free -= matched;
                matched
            });
            if *count > matched {
                let days = place.trade.days_away.entry(key).or_insert(0);
                *days = days.saturating_add(*count - matched);
            }
        }
    }
}

/// Counts the noon just spent for every expedition of the place that is away (the daily step, after the day's starts).
pub(crate) fn count_noon_all(place: &mut PlaceState) {
    let groups: Vec<Vec<Group>> = place
        .trade
        .expeditions
        .iter()
        .map(|expedition| expedition.groups.clone())
        .collect();
    for list in &groups {
        count_people(place, list, &mut BTreeMap::new());
    }
}

/// Counts the noon just spent for the expeditions that left in the hour's step after it, numbered above `first_new`.
pub(crate) fn count_noon_for(
    place: &mut PlaceState,
    first_new: u64,
    released: &mut BTreeMap<(u32, u32), u64>,
) {
    let groups: Vec<Vec<Group>> = place
        .trade
        .expeditions
        .iter()
        .filter(|expedition| expedition.number > first_new)
        .map(|expedition| expedition.groups.clone())
        .collect();
    for list in &groups {
        count_people(place, list, released);
    }
}

/// Moves every expedition of the place one hour, arriving and unloading those that come home (11c.1 rule 2).
///
/// Returns the people that came home, as `(building, pop)` to how many: their noon was already counted as a day away in the daily
/// step, so one who leaves again in the same hour is not charged for it twice (the same one-person, one-noon rule as a build's hands).
#[expect(
    clippy::too_many_arguments,
    reason = "Return transfers share the current locks and pending interval account."
)]
pub(crate) fn move_expeditions(
    rules: &Rules,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    now: u64,
    month: u8,
    quality: &crate::FarmlandQuality,
    locks: &crate::contracts::PlaceEstateLocks,
    interval: &mut crate::SupperState,
) -> Result<BTreeMap<(u32, u32), u64>, DataError> {
    let mut released = BTreeMap::new();
    let mut index = 0;
    while index < place.trade.expeditions.len() {
        // An hour-step departure starts after movement; an opening placed at this clock follows the same order.
        if !place.trade.expeditions[index].daily && place.trade.expeditions[index].left == now {
            index += 1;
            continue;
        }
        if step(rules, &mut place.trade.expeditions[index], now)? {
            let expedition = place.trade.expeditions.remove(index);
            let (received, lost) = complete_return(
                rules,
                place,
                counters,
                &expedition,
                now,
                month,
                quality,
                locks,
                &mut released,
            )?;
            interval.interval_flow(
                &place.id,
                "expedition supplies and cargo returned",
                &received,
                true,
            )?;
            interval.interval_flow(&place.id, "return overflow lost", &lost, false)?;
            interval.returning_pantry(&place.id, &expedition.food.pantry_kcal)?;
        } else {
            index += 1;
        }
    }
    Ok(released)
}

/// Complete one returned expedition using the same receipt and hand-release path.
#[expect(
    clippy::too_many_arguments,
    reason = "A return needs the place, clock, rules, locks and release ledger."
)]
pub(crate) fn complete_return(
    rules: &Rules,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    expedition: &Expedition,
    now: u64,
    month: u8,
    quality: &crate::FarmlandQuality,
    locks: &crate::contracts::PlaceEstateLocks,
    released: &mut BTreeMap<(u32, u32), u64>,
) -> Result<(Vec<u64>, Vec<u64>), DataError> {
    let mut together = crate::switching::ReturnsTogether::default();
    for group in &expedition.groups {
        let pop_index = group.pop as usize;
        // The people at home: the pop's people less every party away, this one included (CK-538 rule 11).
        let mut home = place.pops[pop_index]
            .cells
            .workers()
            .checked_add(place.pops[pop_index].cells.dependents())
            .ok_or_else(|| missing_data("trade.food_roster".into(), "population overflow"))?;
        for trip in &place.trade.expeditions {
            for cell in trip.food.cells.iter().filter(|cell| cell.pop == group.pop) {
                home = home.checked_sub(cell.people()).ok_or_else(|| {
                    missing_data("trade.food_roster".into(), "away exceeds population")
                })?;
            }
        }
        for cell in expedition
            .food
            .cells
            .iter()
            .filter(|cell| cell.pop == group.pop)
        {
            home = home.checked_sub(cell.people()).ok_or_else(|| {
                missing_data("trade.food_roster".into(), "return exceeds population")
            })?;
        }
        let pop = &mut place.pops[pop_index];
        if !expedition.food.merge_home(rules, group.pop, pop, home) {
            return Err(missing_data(
                "trade.food_roster".into(),
                "cannot merge returning weights",
            ));
        }
        if !group.rows.is_empty()
            && !crate::away::return_home(
                &mut pop.disease_state,
                &mut pop.condition_states,
                &group.rows,
            )
        {
            return Err(missing_data(
                "trade.hands".into(),
                "cannot restore disease memberships",
            ));
        }
        crate::switching::offer_each_return(
            rules,
            place,
            group.pop as usize,
            &group.rows,
            month,
            quality,
            now,
            &mut together,
        )?;
        for (building, count) in &group.by_building {
            let held: &mut u64 = released.entry((*building, group.pop)).or_insert(0);
            *held = held.saturating_add(*count);
        }
    }
    together.offer(rules, place, month, quality, now)?;
    unload(rules, place, counters, expedition, now, locks)
}
