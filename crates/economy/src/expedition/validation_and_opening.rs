//! Plan bounds checking, place expedition validation, and `EconomyState` expedition validation.

use super::{
    BTreeMap, DataError, Delays, ExpeditionVehicle, Job, JobKind, Limiter, MOST_LEG_PATH,
    MOST_LEGS, MOST_UNITS, Mode, NOON, Phase, Plan, Rules, assign_leg, gate_open, last_noon_before,
    last_supper_before, missing_data, species_of, trade, whole,
};
use crate::herd_condition::HerdTransfer;

/// The most people one expedition holds: far above the few a plan sends, and what keeps a crew's carriers a small table.
pub(crate) const MOST_PEOPLE: u64 = 1024;

/// The most stretches one leg is made of.
const MOST_TERMS: usize = 1024;

fn gram_sum(values: &[u64]) -> bool {
    values
        .iter()
        .try_fold(0_u64, |sum, value| sum.checked_add(*value))
        .is_some()
}

/// What a trade job for a plan needs, by good and by herd species: the cargo and the supplies of a good, and the animals of a species
/// as the cargo of its animal good. `None` when any amount overflows, so a plan whose needs cannot be counted is refused before it is
/// ordered or accepted from a save.
pub(crate) fn job_needs(rules: &Rules, plan: &Plan) -> Option<(Vec<u64>, Vec<u64>)> {
    let mut need_goods = vec![0_u64; rules.goods.len()];
    let mut need_animals = vec![0_u64; rules.herd_species.len()];
    for (good, (cargo, supplies)) in plan.cargo.iter().zip(&plan.supplies).enumerate() {
        match species_of(rules, good) {
            Some(species) => need_animals[species] = need_animals[species].checked_add(*cargo)?,
            None => need_goods[good] = cargo.checked_add(*supplies)?,
        }
    }
    Some((need_goods, need_animals))
}

/// The units of a good that slaughtering `animals` (by herd species) yields, or `None` if the count overflows (11b.1: a slaughtered head
/// yields its meat and hide).
pub(crate) fn slaughter_yield(rules: &Rules, animals: &[HerdTransfer], good: usize) -> Option<u64> {
    let mut total = 0_u64;
    for (species, animals) in animals.iter().enumerate() {
        for (given, units) in crate::herd_condition::carcasses(rules, species, animals).ok()? {
            if given == good {
                total = total.checked_add(units)?;
            }
        }
    }
    Some(total)
}

/// The most of a good that these animals can give: what healthy ones in full wool do.
fn most_from_slaughter(rules: &Rules, animals: &[u64], good: usize) -> Option<u64> {
    let healthy = |&heads: &u64| HerdTransfer::healthy(heads, heads.saturating_mul(12_000));
    slaughter_yield(
        rules,
        &animals.iter().map(healthy).collect::<Vec<_>>(),
        good,
    )
}

/// Whether a job that was given up holds no more than a reachable game leaves in it: animals at most as many as it sought, and only
/// until their time is over, and goods at most what it sought, with what those animals gave on top after that time. Counted without
/// overflow. The clock of a saved state is the hour whose systems have not yet run.
pub(crate) fn can_be_left(rules: &Rules, job: &Job, now: u64) -> bool {
    let Some(since) = job.given_up else {
        return false;
    };
    let slaughtered = now > since.saturating_add(rules.held_animal_hours);
    let beyond = |have: &[u64], need: &[u64]| have.iter().zip(need).any(|(have, need)| have > need);
    !beyond(&job.animals, &job.need_animals)
        && (!slaughtered || job.animals.iter().all(|heads| *heads == 0))
        && (slaughtered || !beyond(&job.stock, &job.need_goods))
        && (0..rules.goods.len()).all(|good| {
            most_from_slaughter(rules, &job.need_animals, good)
                .and_then(|yielded| yielded.checked_add(job.need_goods[good]))
                .is_some_and(|most| job.stock[good] <= most)
        })
}

/// Checks the plan's market duration, goods vectors and their bounds.
fn validate_plan_goods(rules: &Rules, plan: &Plan) -> Result<(), &'static str> {
    let goods = rules.goods.len();
    let back_load = plan.back_load.as_ref().unwrap_or(&plan.wanted);
    if !(1..=366).contains(&plan.market_days) {
        return Err("its market_days is outside 1 to 366");
    }
    if back_load.len() != goods
        || back_load
            .iter()
            .zip(&plan.cargo)
            .zip(&plan.wanted)
            .any(|((back, cargo), wanted)| {
                u128::from(*back) > u128::from(*cargo) + u128::from(*wanted)
            })
    {
        return Err("its back_load has the wrong length or exceeds cargo and wanted");
    }
    if [plan.cargo.len(), plan.wanted.len(), plan.supplies.len()]
        .iter()
        .any(|len| *len != goods)
    {
        return Err("its goods do not match the rules");
    }
    if !gram_sum(&plan.cargo)
        || !gram_sum(&plan.wanted)
        || !gram_sum(&plan.supplies)
        || job_needs(rules, plan).is_none()
    {
        return Err("its amounts overflow");
    }
    if plan
        .cargo
        .iter()
        .zip(&plan.wanted)
        .any(|(cargo, wanted)| *cargo > 0 && *wanted > 0)
    {
        return Err("it takes a good it is to bring back");
    }
    if (0..goods).any(|good| species_of(rules, good).is_some() && plan.supplies[good] != 0) {
        return Err("it takes a live animal as supplies");
    }
    Ok(())
}

/// Refuses a plan whose people, vehicles, legs or goods no game could have made.
fn validate_plan(
    rules: &Rules,
    state: &crate::EconomyState,
    place_index: usize,
    trader: usize,
    plan: &Plan,
) -> Result<(), &'static str> {
    let place = &state.places[place_index];
    validate_plan_goods(rules, plan)?;
    let back_load = plan.back_load.as_ref().unwrap_or(&plan.wanted);
    if plan.destination as usize >= state.places.len() || plan.destination as usize == place_index {
        return Err("its destination is not another place of the economy");
    }
    if plan.people.is_empty() {
        return Err("it sends nobody");
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut people = 0_u64;
    for (pop, count) in &plan.people {
        people = people.saturating_add(*count);
        if *pop as usize >= place.pops.len() || *count == 0 || !seen.insert(*pop) {
            return Err("its people name a pop that does not exist, none, or a pop twice");
        }
    }
    if people > MOST_PEOPLE {
        return Err("it sends more people than an expedition holds");
    }
    let mut numbers = std::collections::BTreeSet::new();
    for number in &plan.vehicles {
        let owned = place
            .trade
            .vehicles
            .iter()
            .any(|vehicle| vehicle.number == *number && vehicle.pop as usize == trader);
        if !owned || !numbers.insert(*number) {
            return Err("its vehicles are not the trader's, or one is named twice");
        }
    }
    let vehicles: Vec<_> = plan
        .vehicles
        .iter()
        .filter_map(|number| {
            place
                .trade
                .vehicles
                .iter()
                .find(|v| v.number == *number)
                .map(|v| ExpeditionVehicle {
                    number: v.number,
                    kind: v.kind,
                    worn_hours: whole(0),
                })
        })
        .collect();
    if plan.back.iter().any(|leg| {
        assign_leg(
            rules,
            &vehicles,
            people,
            back_load,
            &plan.supplies,
            leg.mode,
        )
        .is_none()
    }) {
        return Err("its back_load does not assign on the way back");
    }
    if [&plan.cargo, &plan.wanted, &plan.supplies]
        .iter()
        .any(|amounts| amounts.iter().any(|units| *units > MOST_UNITS))
    {
        return Err("it takes or brings more of a good than any load holds");
    }
    for legs in [&plan.out, &plan.back] {
        if legs.len() > MOST_LEGS
            || legs
                .iter()
                .any(|leg| leg.terms.len() > MOST_TERMS || leg.path.len() > MOST_LEG_PATH)
        {
            return Err("its itinerary is longer than any a game has");
        }
        if legs.iter().any(|leg| {
            !leg.along.is_empty()
                && (leg.along.len() != leg.path.len()
                    || leg.along[0] != 0
                    || leg.along.windows(2).any(|pair| pair[0] > pair[1]))
        }) {
            return Err("a leg's path points are not in order along it");
        }
        if legs.iter().any(|leg| {
            leg.tide.is_some() && (leg.delays != Delays::AtStart || leg.mode != Mode::Land)
        }) {
            return Err("a tidal leg is not a land leg that waits at its start");
        }
    }
    // The slowest the trip can go is at a pace of 1: no time in it may be beyond what the calendar holds, so none is unrepresentable.
    let calendar = whole(trade::last_hour());
    let slowest = plan
        .out
        .iter()
        .chain(&plan.back)
        .fold(whole(0), |sum, leg| sum + leg.hours(1));
    if slowest > calendar {
        return Err("its trip takes longer than the calendar holds");
    }
    Ok(())
}

/// Checks the shape of a trade job or a held job (CK-432), for the saved-state check.
#[expect(
    clippy::too_many_lines,
    reason = "One check for each kind of job and each of its saved fields, in the order they are saved."
)]
pub(crate) fn validate_other_job(
    rules: &Rules,
    state: &crate::EconomyState,
    place_index: usize,
    job: &Job,
    now: u64,
) -> Result<(), DataError> {
    let place = &state.places[place_index];
    let refuse = |problem: &str| {
        missing_data(
            format!("places.{}.trade.jobs.{}", place.id, job.number),
            problem,
        )
    };
    let goods = rules.goods.len();
    let species = rules.herd_species.len();
    if job.pop as usize >= place.pops.len() {
        return Err(refuse("names a pop that does not exist"));
    }
    if [job.need_goods.len(), job.stock.len()]
        .iter()
        .any(|len| *len != goods)
        || [job.need_animals.len(), job.animals.len()]
            .iter()
            .any(|len| *len != species)
    {
        return Err(refuse("goods and animals do not match the rules"));
    }
    let last = trade::last_hour();
    if job.hands.is_some()
        || job.made > last
        || job
            .given_up
            .is_some_and(|hour| hour < job.made || hour > last)
    {
        return Err(refuse("holds hands, or has an hour outside the calendar"));
    }
    match &job.kind {
        JobKind::Build { .. } => Err(refuse("is a build")),
        JobKind::Held { origin } => {
            // A head on offer (before the set time since it was put on offer) or what its slaughter yielded that the trader's store
            // could not yet take (from that time on), never both: the heads are at most those put on offer, the yield at most what
            // those heads give, counted without overflow.
            let slaughtered_at = job
                .given_up
                .map(|since| since.saturating_add(rules.held_animal_hours));
            let on_offer = job.animals.iter().any(|head| *head > 0);
            let yielded = job.stock.iter().any(|units| *units > 0);
            let heads_ok = origin.len() == species
                && job
                    .animals
                    .iter()
                    .zip(origin)
                    .all(|(head, put)| head <= put);
            let yield_ok = (0..goods).all(|good| {
                most_from_slaughter(rules, origin, good).is_some_and(|most| job.stock[good] <= most)
            });
            // The clock of a saved state is the hour whose systems have not yet run: the slaughter at hour `at` is still to come at a
            // clock of `at`, and has run at a clock after it.
            let timed =
                slaughtered_at.is_some_and(|at| (!on_offer || now <= at) && (!yielded || now > at));
            if job.given_up.is_none()
                || job.need_goods.iter().any(|units| *units != 0)
                || job.need_animals.iter().any(|head| *head != 0)
                || (on_offer && yielded)
                || !heads_ok
                || !yield_ok
                || !timed
            {
                return Err(refuse(
                    "is held on offer but needs goods, holds more than its heads or their yield, or out of its time",
                ));
            }
            Ok(())
        }
        JobKind::Replace { vehicle, of } => {
            let none = |units: &[u64]| units.iter().all(|units| *units == 0);
            let sought = (1..=state.trade.vehicles).contains(vehicle)
                && rules.vehicles.get(*of as usize).is_some_and(|kind| {
                    let team = kind.team(rules);
                    job.need_animals
                        .iter()
                        .zip(&team)
                        .all(|(need, all)| need <= all)
                });
            let valid = sought
                && none(&job.need_goods)
                && if job.given_up.is_some() {
                    // The vehicle may be gone by now, or be somebody else's.
                    let mut vehicles = place.trade.vehicles.iter();
                    let there = vehicles.find(|item| item.number == *vehicle);
                    there.is_none_or(|item| item.kind == *of) && can_be_left(rules, job, now)
                } else {
                    let same = |other: &&Job| {
                        other.given_up.is_none()
                            && matches!(&other.kind, JobKind::Replace { vehicle: number, .. } if number == vehicle)
                    };
                    let chassis = place
                        .trade
                        .vehicles
                        .iter()
                        .find(|item| item.number == *vehicle);
                    none(&job.stock)
                        && place.trade.jobs.iter().filter(same).count() == 1
                        && chassis.is_some_and(|item| {
                            item.pop == job.pop
                                && item.kind == *of
                                && !item.complete(rules)
                                && item
                                    .missing(rules)
                                    .iter()
                                    .zip(&job.need_animals)
                                    .zip(&job.animals)
                                    .all(|((lack, need), have)| have <= need && need <= lack)
                        })
                };
            if valid && !none(&job.need_animals) {
                Ok(())
            } else {
                Err(refuse("seeks other animals than its vehicle lacks"))
            }
        }
        JobKind::Trade { plan } => {
            // A plan that was given up goes nowhere. Its vehicles may belong to somebody else by now, or be taken apart.
            if job.given_up.is_some() {
                validate_plan_goods(rules, plan).map_err(&refuse)?;
            } else {
                validate_plan(rules, state, place_index, job.pop as usize, plan)
                    .map_err(&refuse)?;
            }
            let Some((need_goods, need_animals)) = job_needs(rules, plan) else {
                return Err(refuse("its amounts overflow"));
            };
            if job.need_goods != need_goods || job.need_animals != need_animals {
                return Err(refuse("needs what its plan does not take"));
            }
            if job.given_up.is_none() {
                if job
                    .stock
                    .iter()
                    .zip(&job.need_goods)
                    .any(|(have, need)| have > need)
                    || job
                        .animals
                        .iter()
                        .zip(&job.need_animals)
                        .any(|(have, need)| have > need)
                {
                    return Err(refuse("holds more than it needs"));
                }
            } else if !can_be_left(rules, job, now) {
                return Err(refuse(
                    "holds more than it could have gathered and slaughtered",
                ));
            }
            Ok(())
        }
    }
}

/// Refuses the expeditions of a place, and the vehicles' reservations, that no reachable game could have saved (CK-432): every index
/// names something, every count is bounded, the position is inside the leg list, the phase and the hours agree, the people and vehicles
/// are the plan's, and what is aboard is what the legs ahead can still carry.
#[expect(
    clippy::too_many_lines,
    reason = "One check for each saved field's domain, in the order the fields are saved, so each is visible beside the others."
)]
pub(crate) fn validate_expeditions(
    rules: &Rules,
    state: &crate::EconomyState,
    place_index: usize,
    numbers: &mut std::collections::BTreeSet<u64>,
    now: u64,
) -> Result<(), DataError> {
    let place = &state.places[place_index];
    // No hour of a trip is later than the clock the state was saved at.
    let last = trade::last_hour().min(now);
    let (goods, pops, buildings) = (rules.goods.len(), place.pops.len(), place.buildings.len());
    let mut previous = 0;
    let mut reserved = std::collections::BTreeSet::new();
    for expedition in &place.trade.expeditions {
        let refuse = |problem: &str| {
            missing_data(
                format!(
                    "places.{}.trade.expeditions.{}",
                    place.id, expedition.number
                ),
                problem,
            )
        };
        if expedition.number <= previous
            || expedition.number > state.trade.expeditions
            || !numbers.insert(expedition.number)
        {
            return Err(refuse("numbers are not unique, increasing and issued"));
        }
        previous = expedition.number;
        let plan = &expedition.plan;
        if expedition.trader as usize >= pops {
            return Err(refuse("names a pop that does not exist"));
        }
        validate_plan(rules, state, place_index, expedition.trader as usize, plan)
            .map_err(&refuse)?;
        let vehicle_list: Vec<(u64, u32)> = plan
            .vehicles
            .iter()
            .filter_map(|number| {
                place
                    .trade
                    .vehicles
                    .iter()
                    .find(|vehicle| vehicle.number == *number)
                    .map(|vehicle| (vehicle.number, vehicle.kind))
            })
            .collect();
        if expedition.vehicles.len() != vehicle_list.len()
            || expedition
                .vehicles
                .iter()
                .zip(&vehicle_list)
                .any(|(held, (number, kind))| {
                    held.number != *number
                        || held.kind != *kind
                        || rules
                            .vehicles
                            .get(held.kind as usize)
                            .is_none_or(|kind| held.worn_hours >= whole(kind.wear_hours(rules)))
                })
        {
            return Err(refuse("its vehicles are not its plan's"));
        }
        for vehicle in &expedition.vehicles {
            if !reserved.insert(vehicle.number) {
                return Err(refuse("holds a vehicle another expedition holds"));
            }
        }
        // The people are the plan's, by pop, each group's absence charged to buildings that exist.
        if expedition.groups.len() != plan.people.len()
            || expedition
                .groups
                .iter()
                .zip(&plan.people)
                .any(|(group, (pop, count))| group.pop != *pop || group.count != *count)
        {
            return Err(refuse("its people are not its plan's"));
        }
        if !expedition.food.matches_groups(&expedition.groups) {
            return Err(refuse("its food roster does not match its held people"));
        }
        for group in &expedition.groups {
            let held = group
                .by_building
                .iter()
                .try_fold(0_u64, |sum, (_, count)| sum.checked_add(*count));
            let paid_ok = (group.pop == expedition.trader) == group.paid.is_empty();
            if held.is_none_or(|held| held > group.count)
                || !crate::away::valid_rows(
                    &place.pops[group.pop as usize].disease_state,
                    place.pops[group.pop as usize].condition_states.as_ref(),
                    &group.rows,
                    group.count,
                    &group.by_building,
                )
                || group
                    .by_building
                    .windows(2)
                    .any(|pair| pair[0].0 >= pair[1].0)
                || group
                    .by_building
                    .iter()
                    .any(|(building, count)| *building as usize >= buildings || *count == 0)
                || group
                    .paid
                    .iter()
                    .any(|(good, units)| *good as usize >= goods || *units == 0)
                || !paid_ok
            {
                return Err(refuse(
                    "holds people whose buildings do not exist, add up, or whose wage does not fit",
                ));
            }
        }
        if expedition.cargo.len() != goods
            || expedition.supplies.len() != goods
            || expedition.received.len() != goods
            || expedition.received_live.len() != goods
            || expedition.sold.len() != goods
            || expedition.homeward_load.len() != goods
            || expedition.market_packed_cargo.len() != goods
            || expedition.market_packed_supplies.len() != goods
            || expedition.market_appended.len() != goods
            || expedition.market_departure_bought.len() != goods
            || expedition.market_departure_supplies.len() != goods
        {
            return Err(refuse("its goods do not match the rules"));
        }
        if !expedition
            .food
            .supply_spoilage
            .valid_for(&expedition.supplies)
            || !expedition.cargo_spoilage.valid_for(&expedition.cargo)
            || !expedition
                .received_spoilage
                .valid_for(&expedition.received_live)
        {
            return Err(refuse("its supply spoilage age does not match its stock"));
        }
        if expedition
            .received_live
            .iter()
            .zip(&expedition.received)
            .any(|(live, total)| live > total)
            || expedition
                .sold
                .iter()
                .zip(&plan.cargo)
                .any(|(sold, original)| sold > original)
        {
            return Err(refuse(
                "its live purchases or sold cargo exceed their recorded totals",
            ));
        }
        for (name, total) in &expedition.received_fleece {
            let Some(good) = rules.goods.iter().position(|item| item.id == *name) else {
                return Err(refuse("received fleece names an unknown species"));
            };
            if species_of(rules, good).is_none()
                || u128::from(*total) > u128::from(expedition.received_live[good]) * 12_000
            {
                return Err(refuse("received fleece exceeds its live animals"));
            }
        }
        if expedition
            .market_packed_cargo
            .iter()
            .zip(&expedition.received)
            .any(|(packed, total)| packed > total)
            || expedition
                .market_packed_supplies
                .iter()
                .zip(&plan.supplies)
                .zip(&expedition.supplies)
                .any(|((packed, original), live)| packed > original || packed < live)
            || (expedition.phase == Phase::Waiting
                && expedition
                    .received_live
                    .iter()
                    .zip(&expedition.market_packed_cargo)
                    .any(|(live, packed)| live > packed))
            || (expedition.phase != Phase::Homeward
                && expedition.market_appended.iter().any(|amount| *amount > 0))
            || expedition
                .market_appended
                .iter()
                .zip(&plan.cargo)
                .zip(&expedition.sold)
                .any(|((appended, original), sold)| *appended > original.saturating_sub(*sold))
        {
            return Err(refuse(
                "its saved market packing exceeds its purchases or supplies",
            ));
        }
        if expedition.phase == Phase::Homeward {
            if expedition
                .market_departure_bought
                .iter()
                .zip(&expedition.market_packed_cargo)
                .zip(&expedition.market_appended)
                .zip(&expedition.homeward_load)
                .any(|(((bought, packed), appended), loaded)| {
                    bought > packed || bought.checked_add(*appended) != Some(*loaded)
                })
                || expedition
                    .market_departure_supplies
                    .iter()
                    .zip(&expedition.market_packed_supplies)
                    .zip(&expedition.supplies)
                    .any(|((then, packed), live)| then > packed || then < live)
            {
                return Err(refuse(
                    "its return packing does not match the departure load",
                ));
            }
        } else if expedition
            .market_departure_bought
            .iter()
            .chain(&expedition.market_departure_supplies)
            .any(|amount| *amount != 0)
        {
            return Err(refuse("a trip has a return packing before departure"));
        }
        let has_received = expedition.received_live.iter().any(|amount| *amount > 0)
            || !expedition.received_fleece.is_empty();
        let ever_received = expedition.received.iter().any(|amount| *amount > 0);
        if expedition.phase != Phase::Waiting && has_received {
            return Err(refuse("only a waiting expedition holds received goods"));
        }
        let ever_sold = expedition.sold.iter().any(|amount| *amount > 0);
        if expedition.phase == Phase::Waiting
            && (ever_received || ever_sold)
            && last_noon_before(now)
                .is_none_or(|noon| expedition.arrived.is_none_or(|arrival| arrival >= noon))
        {
            return Err(refuse(
                "its changed waiting cargo predates its first market noon",
            ));
        }
        for (name, total) in &expedition.fleece {
            let Some(good) = rules.goods.iter().position(|item| item.id == *name) else {
                return Err(refuse("holds fleece of an unknown species"));
            };
            if species_of(rules, good).is_none()
                || u128::from(*total) > u128::from(expedition.cargo[good]) * 12_000
            {
                return Err(refuse("fleece exceeds its live cargo"));
            }
        }
        if !gram_sum(&expedition.cargo)
            || !gram_sum(&expedition.supplies)
            || expedition
                .supplies
                .iter()
                .zip(&plan.supplies)
                .any(|(aboard, planned)| aboard > planned)
        {
            return Err(refuse(
                "holds more supplies than its plan took, or amounts that overflow",
            ));
        }
        if expedition.cargo.iter().enumerate().any(|(good, units)| {
            species_of(rules, good).is_some() && *units > 0 && expedition.supplies[good] > 0
        }) {
            return Err(refuse("holds a live animal as supplies"));
        }
        let way = expedition.way();
        let phase_ok = match expedition.phase {
            // A moving expedition is on a leg of its way: crossing the last one ends the way (it waits, or comes home and is gone),
            // so only a way of no legs is ever stood at its end.
            Phase::Outbound => {
                expedition.arrived.is_none()
                    && !expedition.traded
                    && !ever_received
                    && !ever_sold
                    && ((expedition.leg as usize) < way.len()
                        || (way.is_empty() && expedition.leg == 0))
                    && expedition
                        .cargo
                        .iter()
                        .zip(&plan.cargo)
                        .zip(&expedition.sold)
                        .all(|((live, planned), sold)| *live <= planned.saturating_sub(*sold))
            }
            Phase::Waiting => {
                expedition
                    .arrived
                    .is_some_and(|hour| hour >= expedition.left && hour <= last)
                    && !expedition.traded
                    && expedition.leg as usize == way.len()
                    && expedition
                        .cargo
                        .iter()
                        .zip(&plan.cargo)
                        .zip(&expedition.sold)
                        .all(|((live, planned), sold)| *live <= planned.saturating_sub(*sold))
            }
            Phase::Homeward => {
                expedition
                    .arrived
                    .is_some_and(|hour| hour >= expedition.left && hour <= last)
                    && expedition.traded
                    && expedition
                        .cargo
                        .iter()
                        .zip(&expedition.homeward_load)
                        .zip(&plan.cargo)
                        .zip(&expedition.sold)
                        .zip(&expedition.received)
                        .all(|((((live, loaded), planned), sold), received)| {
                            live <= loaded
                                && *loaded
                                    <= planned.saturating_sub(*sold).saturating_add(*received)
                        })
                    && ((expedition.leg as usize) < way.len()
                        || (way.is_empty() && expedition.leg == 0))
            }
        };
        let in_leg = expedition.done >= whole(0) && expedition.done < whole(1);
        let at_end = expedition.leg as usize >= way.len();
        if !phase_ok || !in_leg || (at_end && expedition.done != whole(0)) {
            return Err(refuse("its phase, position and hours do not agree"));
        }
        if expedition.left > last || expedition.pace_pm == 0 {
            return Err(refuse(
                "has an hour outside the calendar or the saved clock, or no pace",
            ));
        }
        let carried = if expedition.phase == Phase::Homeward {
            &expedition.reckoned_cargo
        } else {
            &plan.cargo
        };
        // What can set its pace is a member it has: a moving vehicle of its own kinds, a species it carries, people on foot or
        // walking beside a vehicle; nothing only where it has no leg to travel.
        let limiter_ok = match expedition.limiter {
            Limiter::Vehicle(kind) => expedition
                .vehicles
                .iter()
                .any(|vehicle| vehicle.kind == kind),
            Limiter::Species(species) => carried.iter().enumerate().any(|(good, units)| {
                *units > 0 && species_of(rules, good) == Some(species as usize)
            }),
            Limiter::Walkers => true,
            Limiter::Nothing => way.is_empty(),
        };
        // The clock marks the next tick, not the last completed one.
        // Clock-unknown validation still checks the food/pace invariant.
        let clock_known = now < trade::last_hour();
        let fed_ok = expedition
            .fed
            .is_none_or(|fed| fed % 24 == super::SUPPER && fed > expedition.left)
            && (!clock_known
                || expedition.fed
                    == last_supper_before(now).filter(|supper| *supper > expedition.left));
        // A departure in a noon's daily step is at noon; and at the very next clock it has moved if it left in that step and has not
        // if it left in the hour's step (which moves the expeditions before it starts the jobs).
        let moved = expedition.leg != 0 || expedition.done != whole(0);
        // One that left in the daily step and stands at its first leg unmoved is valid when that leg is a tidal stretch the tide had
        // shut in the hour it left in (CK-493 rule 8): it is on its way, waiting at the strand, and moves when the stretch is open.
        let shut_at_the_strand = !moved
            && way
                .get(expedition.leg as usize)
                .is_some_and(|leg| leg.tide.is_some() && !gate_open(rules, leg, expedition.left));
        let departure_ok = (!expedition.daily || expedition.left % 24 == NOON)
            && (now != expedition.left + 1
                || expedition.phase != Phase::Outbound
                || expedition.daily == moved
                || (expedition.daily && shut_at_the_strand));
        if !fed_ok || !departure_ok || expedition.gone != expedition.gone_by_feeding(rules) {
            return Err(refuse(
                "its supplies are gone, or not, against what is aboard and when it last ate",
            ));
        }
        if !limiter_ok || !expedition.food.valid_pantry(rules) {
            return Err(refuse(
                "names a limiter that does not exist or holds too much of a day's food",
            ));
        }
        // The pace held is the one the load at its last reckoning gives, for the kind of leg it is on: the supplies then aboard (which only
        // fall afterwards) and the cargo, on the vehicles and people. Anything else is not a pace the simulation produces.
        // The load was packed as `loaded` (all the plan took when it is still on the way out, what it set out with for home after), and
        // the supplies only fall from the packing to the last reckoning and from it to now.
        if expedition.reckoned.len() != goods
            || expedition.reckoned_cargo.len() != goods
            || expedition
                .packed_cargo()
                .iter()
                .zip(&expedition.reckoned_cargo)
                .zip(&expedition.cargo)
                .any(|((packed, then), now)| packed < then || then < now)
            || expedition.loaded.len() != goods
            || expedition
                .loaded
                .iter()
                .zip(&expedition.reckoned)
                .zip(&expedition.supplies)
                .zip(&plan.supplies)
                .any(|(((packed, then), now), took)| packed < then || then < now || packed > took)
            || (expedition.phase != Phase::Homeward && expedition.loaded != plan.supplies)
        {
            return Err(refuse("its pace was reckoned from supplies it never held"));
        }
        if let Some(leg) = way.get(expedition.leg as usize) {
            let reckoned = expedition.reckon_with(
                rules,
                expedition.reckoned_mode,
                &expedition.reckoned,
                &expedition.reckoned_cargo,
            );
            if expedition.reckoned_mode != leg.mode
                || reckoned != Some((expedition.pace_pm, expedition.limiter))
            {
                return Err(refuse("holds a pace its load and crew cannot give"));
            }
        }
        // What it was loaded with can make every kind of leg ahead of it, and what is aboard now is part of that load.
        let ahead = &way[(expedition.leg as usize).min(way.len())..];
        let assigns = [Mode::Land, Mode::Water]
            .into_iter()
            .filter(|mode| ahead.iter().any(|leg| leg.mode == *mode))
            .all(|mode| {
                expedition
                    .assignment_for(rules, &expedition.cargo, &expedition.supplies, mode)
                    .is_some()
            });
        if !assigns {
            return Err(refuse("holds a load its legs ahead cannot carry"));
        }
    }
    // A vehicle is free exactly when no job that is not given up and no expedition holds it (11b.2 rule 5).
    for job in &place.trade.jobs {
        if let JobKind::Trade { plan } = &job.kind
            && job.given_up.is_none()
        {
            for number in &plan.vehicles {
                if !reserved.insert(*number) {
                    return Err(missing_data(
                        format!("places.{}.trade.jobs.{}", place.id, job.number),
                        "reserves a vehicle another job or expedition holds",
                    ));
                }
            }
        }
    }
    for vehicle in &place.trade.vehicles {
        if vehicle.free == reserved.contains(&vehicle.number) {
            return Err(missing_data(
                format!("places.{}.trade.vehicles.{}", place.id, vehicle.number),
                "is free while a job holds it, or held by no job",
            ));
        }
        if !vehicle.free && !vehicle.complete(rules) {
            return Err(missing_data(
                format!("places.{}.trade.vehicles.{}", place.id, vehicle.number),
                "waits for a trip or is on one without its whole team",
            ));
        }
    }
    Ok(())
}

impl crate::EconomyState {
    /// Orders a trade: a job of the pop `pop` of the place `place` to carry out `plan`, made at game hour `now`. The plan is given (by
    /// a test, and by part D's choosing); the job reserves the plan's vehicles from now on (11b.2 rule 5) and takes at once whatever its
    /// trader holds of what it needs (r5 3.4). Returns the job's number.
    ///
    /// # Errors
    /// An unknown place or pop, a plan whose shape is wrong (see the saved-state check), or a vehicle that is not free, leaving the
    /// state unchanged.
    pub fn order_trade(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        plan: Plan,
        now: u64,
    ) -> Result<u64, DataError> {
        self.order_trade_at(rules, place, pop, plan, now, None)
    }

    /// [`Self::order_trade`] at a latitude: the home keeps the food that its orders for the sun there count on.
    pub(crate) fn order_trade_at(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        mut plan: Plan,
        now: u64,
        latitude_e4: Option<i32>,
    ) -> Result<u64, DataError> {
        let entry = || "trade.order_trade".to_owned();
        if now > trade::last_hour() {
            return Err(missing_data(entry(), "the hour is outside the calendar"));
        }
        let number = self
            .trade
            .jobs
            .checked_add(1)
            .ok_or_else(|| missing_data(entry(), "job numbers are used up"))?;
        if place >= self.places.len() || pop >= self.places[place].pops.len() {
            return Err(missing_data(entry(), "place or pop is outside the economy"));
        }
        if plan.back_load.is_none() {
            plan.back_load = Some(plan.wanted.clone());
        }
        validate_plan(rules, self, place, pop, &plan)
            .map_err(|problem| missing_data(entry(), problem))?;
        let state = &mut self.places[place];
        let locks = crate::contracts::PlaceEstateLocks::snapshot(state, &self.contracts)
            .ok_or_else(|| missing_data(entry(), "invalid estate locks"))?;
        if plan.vehicles.iter().any(|number| {
            state.trade.vehicles.iter().any(|vehicle| {
                vehicle.number == *number && !(vehicle.free && vehicle.complete(rules))
            })
        }) {
            return Err(missing_data(
                entry(),
                "a vehicle of the plan is not free or lacks an animal",
            ));
        }
        let (need_goods, need_animals) = job_needs(rules, &plan)
            .ok_or_else(|| missing_data(entry(), "the plan's amounts overflow"))?;
        // The goods leave their stores, and what that earns a workshop is recorded, or the order changes nothing.
        let mut staged = state.clone();
        for vehicle in &mut staged.trade.vehicles {
            if plan.vehicles.contains(&vehicle.number) {
                vehicle.free = false;
            }
        }
        staged.trade.jobs.push(Job {
            number,
            pop: trade::convert(pop),
            kind: JobKind::Trade {
                plan: Box::new(plan),
            },
            made: now,
            need_goods,
            need_animals,
            stock: vec![0; rules.goods.len()],
            animals: vec![0; rules.herd_species.len()],
            fleece: BTreeMap::default(),
            conditions: crate::herd_condition::Conditions::default(),
            hands: None,
            given_up: None,
        });
        let index = staged.trade.jobs.len() - 1;
        let prices = &state.prices_milli;
        let cultures = &self.culture_goods;
        let mut store =
            crate::food_lots::FoodStore::now(rules, state, &locks, prices, cultures, latitude_e4)?;
        trade::fill_job_with_locks(rules, &mut staged, prices, index, &locks, &mut store)?;
        self.supper.interval_flow(
            &staged.id,
            "new job goods collected",
            &staged.trade.jobs[index].stock,
            false,
        )?;
        *state = staged;
        self.trade.jobs = number;
        Ok(number)
    }
}
