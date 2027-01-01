//! Saved trade state and vehicle materials validation.

use super::{JobKind, VehicleKind, VehicleMaterials};
use crate::{DataError, EconomyState, Rules, missing_data};
use ck_sim::{Date, GameTime};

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

/// The most person-days a building's pop can have been away between two paydays: 31 days of 2^32 people.
pub(crate) const MOST_DAYS_AWAY: u64 = 31 << 32;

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
    validate_trade(rules, state, None)
}

/// [`validate_trade_state`] for a state saved at game hour `now`: no hour of an expedition's trip is after it (CK-432), and the animals
/// at home have been fed at the last noon before it (CK-886).
///
/// # Errors
/// The first value out of its domain, named by place.
pub fn validate_trade_state_at(
    rules: &Rules,
    state: &EconomyState,
    now: u64,
) -> Result<(), DataError> {
    validate_trade(rules, state, Some(now))
}

#[expect(
    clippy::too_many_lines,
    reason = "One check for each saved field's domain, in the order the fields are saved, so each is visible beside the others."
)]
fn validate_trade(
    rules: &Rules,
    state: &EconomyState,
    saved: Option<u64>,
) -> Result<(), DataError> {
    let last = last_hour();
    let now = saved.unwrap_or(last);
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
    super::market_report::validate_market_reports(rules, state)?;
    crate::herd_condition::validate(rules, state, saved)?;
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
                || look.rotation.is_some_and(|reached| {
                    reached as usize >= state.places.len() || reached as usize == place_index
                })
            {
                return Err(refuse(
                    "looks".to_owned(),
                    "names a pop that does not exist, a look that has not happened, a pending look before its last, or a rotation at home or at no place",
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
        for ((building, pop, job), amount) in &place.trade.worked_days_millionths {
            if *building as usize >= buildings
                || *pop as usize >= pops
                || job.is_empty()
                || *amount == 0
                || *amount > MOST_DAYS_AWAY * 1_000_000
            {
                return Err(refuse(
                    "worked_days_millionths".to_owned(),
                    "names an invalid building, pop or job, or has an invalid total",
                ));
            }
        }
        for building in &place.buildings {
            let accounts = building.storehouse_accounts.as_ref();
            let store = accounts.map_or(&building.stock, |accounts| &accounts.communal);
            if !building.workers_part.valid_for(store, pops) {
                return Err(refuse(
                    "workers_part".to_owned(),
                    "exceeds the building's store, or names an invalid good or pop",
                ));
            }
            for (&good, &made) in &building.monthly_make {
                let physical = building.storehouse_accounts.as_ref().map_or_else(
                    || building.stock.get(good as usize),
                    |accounts| accounts.communal.get(good as usize),
                );
                if made == 0 || physical.is_none_or(|stock| made > *stock) {
                    return Err(refuse(
                        "monthly_make".to_owned(),
                        "names an invalid good or exceeds building stock",
                    ));
                }
            }
        }
    }
    Ok(())
}
