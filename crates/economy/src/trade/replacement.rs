//! Animals for a team that has lost some, and what ends when a vehicle can no longer go (CK-882).

use super::{Job, JobKind, lifecycle::give_up, vehicle::Vehicle};
use crate::{DataError, EconomyState, PlaceState, Rules, missing_data};

/// Whether a job waits for a vehicle that cannot go: a trip with a team that is not complete, or animals for a team that needs none or
/// that is its trader's no more.
fn is_stale(rules: &Rules, place: &PlaceState, job: &Job) -> bool {
    let of = |number: u64| {
        let vehicles = place.trade.vehicles.iter();
        let mut own = vehicles.filter(|vehicle| vehicle.pop == job.pop);
        own.find(|vehicle| vehicle.number == number)
    };
    job.waiting()
        && match &job.kind {
            JobKind::Trade { plan } => plan
                .vehicles
                .iter()
                .any(|&number| of(number).is_some_and(|vehicle| !vehicle.complete(rules))),
            JobKind::Replace { vehicle, .. } => {
                of(*vehicle).is_none_or(|vehicle| vehicle.complete(rules))
            }
            JobKind::Build { .. } | JobKind::Held { .. } => false,
        }
}

/// Whether any job at the place has to be given up because of its vehicle.
pub(super) fn any_stale(rules: &Rules, place: &PlaceState) -> bool {
    let mut jobs = place.trade.jobs.iter();
    jobs.any(|job| is_stale(rules, place, job))
}

/// Gives up the jobs whose vehicle cannot go. What they hold goes back as it does for any other.
pub(super) fn give_up_stale(
    rules: &Rules,
    place: &mut PlaceState,
    now: u64,
) -> Result<(), DataError> {
    for index in 0..place.trade.jobs.len() {
        if is_stale(rules, place, &place.trade.jobs[index]) {
            give_up(rules, place, index, now)?;
        }
    }
    Ok(())
}

/// Puts the animals of a ready job to the vehicle that lacks them, and ends the job. Returns whether it did.
pub(super) fn put_to(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
    number: u64,
) -> Result<bool, DataError> {
    let job = &place.trade.jobs[index];
    let (pop, trader) = (job.pop, job.pop as usize);
    let mine = |vehicle: &&mut Vehicle| vehicle.number == number && vehicle.pop == pop;
    let Some(vehicle) = place.trade.vehicles.iter_mut().find(mine) else {
        return Ok(false);
    };
    let missing = vehicle.missing(rules);
    if job
        .animals
        .iter()
        .zip(&missing)
        .any(|(have, lack)| have > lack)
    {
        return Ok(false);
    }
    let mut job = place.trade.jobs.remove(index);
    place.trade.job_spoilage.remove(&job.number);
    let mut starved = vec![0; missing.len()];
    for (species, starved) in starved.iter_mut().enumerate() {
        let heads = job.animals[species];
        let arriving = job.herd(rules, species).take(heads)?;
        *starved = vehicle.herd(rules, species).put(arriving)?;
    }
    for (species, dead) in starved.into_iter().enumerate() {
        crate::herd_condition::record_starved(rules, place, Some(trader), species, dead)?;
    }
    Ok(true)
}

impl EconomyState {
    /// Orders the animals that the teams of a pop's vehicles at home lack, where none are on order yet. Returns whether it ordered any.
    ///
    /// # Errors
    /// Job numbers used up, or a place whose stores or herds do not match the rules.
    pub(crate) fn order_replacements(
        &mut self,
        rules: &Rules,
        place: usize,
        pop: usize,
        now: u64,
        latitude_e4: Option<i32>,
    ) -> Result<bool, DataError> {
        let trade = &self.places[place].trade;
        let ordered = |number: u64| {
            let mut jobs = trade.jobs.iter().filter(|job| job.given_up.is_none());
            jobs.any(
                |job| matches!(job.kind, JobKind::Replace { vehicle, .. } if vehicle == number),
            )
        };
        let own = trade.vehicles.iter().filter(|vehicle| {
            vehicle.pop as usize == pop && !vehicle.complete(rules) && !ordered(vehicle.number)
        });
        let wanted = own.map(|vehicle| (vehicle.number, vehicle.kind, vehicle.missing(rules)));
        let wanted = wanted.collect::<Vec<_>>();
        for &(vehicle, of, ref missing) in &wanted {
            let number = self
                .trade
                .jobs
                .checked_add(1)
                .ok_or_else(|| missing_data("trade.jobs".into(), "job numbers are used up"))?;
            let job = Job {
                number,
                pop: super::convert(pop),
                kind: JobKind::Replace { vehicle, of },
                made: now,
                need_goods: vec![0; rules.goods.len()],
                need_animals: missing.clone(),
                stock: vec![0; rules.goods.len()],
                animals: vec![0; missing.len()],
                fleece: std::collections::BTreeMap::default(),
                conditions: crate::herd_condition::Conditions::default(),
                hands: None,
                given_up: None,
            };
            self.place_order(rules, place, job, latitude_e4)?;
        }
        Ok(!wanted.is_empty())
    }
}
