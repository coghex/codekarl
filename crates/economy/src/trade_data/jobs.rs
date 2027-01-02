//! What the jobs of a place lack and hold, and how one is given up or ended.

use super::{Job, JobKind};
use crate::{
    DataError, PlaceState, Rules, herd_condition::HerdTransfer, herd_maximums, herd_rooms,
    herd_standard_level, missing_data, receive_pop, resolve_owner_shares,
};

/// The place's whole lacks, as `(goods by pop, animals by pop)`: what the pops' waiting jobs want and have not got, which is added to
/// their buy orders (r5 3.4) and to what they seek in the exchange.
pub fn lacks(rules: &Rules, place: &PlaceState) -> (Vec<Vec<u64>>, Vec<Vec<u64>>) {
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
pub fn lack_of(place: &PlaceState, pop: usize, good: usize) -> u64 {
    place
        .trade
        .jobs
        .iter()
        .filter(|job| job.pop as usize == pop)
        .fold(0, |sum, job| sum.saturating_add(job.lack(good)))
}

/// Delivers goods a pop received for its jobs straight into the oldest of its jobs that lack them, never through its store, and
/// returns how many units went in (r5 3.4: goods got for a job go to the job).
pub fn deliver_good(place: &mut PlaceState, pop: usize, good: usize, units: u64) -> u64 {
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
/// maximum. Returns the heads that found no place.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn place_head(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    species: usize,
    mut arriving: HerdTransfer,
) -> Result<HerdTransfer, DataError> {
    let mut starved = 0;
    for job in &mut place.trade.jobs {
        let take = job.animal_lack(species).min(arriving.heads);
        if job.pop as usize == pop && take > 0 {
            starved += crate::herd_condition::herd_of_job(job, rules, species)
                .put(arriving.split(take)?)?;
        }
    }
    let ownership = (0..place.buildings.len())
        .map(|index| resolve_owner_shares(place, index))
        .collect::<Result<Vec<_>, _>>()?;
    // What goes to one herd goes there at once, whether below its standard level or above it.
    let mut coming = vec![HerdTransfer::default(); place.buildings.len()];
    for to_standard in [true, false] {
        for (index, building) in place.buildings.iter().enumerate() {
            if arriving.heads == 0 {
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
            let room = limit.saturating_sub(building.herds[species] + coming[index].heads);
            let taken = room.min(arriving.heads);
            coming[index].join(arriving.split(taken)?)?;
        }
    }
    for (building, coming) in place.buildings.iter_mut().zip(coming) {
        if coming.heads > 0 {
            starved += crate::herd_condition::put_heads(building, rules, species, coming)?;
        }
    }
    crate::herd_condition::record_starved(rules, place, Some(pop), species, starved)?;
    Ok(arriving)
}

/// The heads of a species each household has in harness: the living teams of its vehicles, at home or away, and the animals that its
/// standing orders hold for a vehicle (CK-731, CK-882).
pub fn in_harness(place: &PlaceState, species: usize) -> Vec<u64> {
    let mut heads = vec![0_u64; place.pops.len()];
    let vehicles = place.trade.vehicles.iter();
    let built = vehicles.map(|vehicle| (vehicle.pop, &vehicle.animals));
    let orders = place.trade.jobs.iter().filter(|job| job.for_harness());
    let ordered = orders.map(|job| (job.pop, &job.animals));
    for (pop, animals) in built.chain(ordered) {
        if let Some(sum) = heads.get_mut(pop as usize) {
            *sum = sum.saturating_add(animals.get(species).copied().unwrap_or(0));
        }
    }
    heads
}

/// Gives up a job that was not started in time: it holds no people, a live animal goes back as 11b.1 says and the rest stays with it
/// and is on offer, and its goods go back to the trader as room allows (r5 3.4).
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn give_up(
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
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn place_held_animals(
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
        let arriving = crate::herd_condition::herd_of_job(job, rules, species).take(held)?;
        let left = place_head(rules, place, pop, species, arriving)?;
        crate::herd_condition::herd_of_job(&mut place.trade.jobs[index], rules, species)
            .put(left)?;
    }
    Ok(())
}

/// Moves what a job holds of goods, with their age, to its trader's store: as its room allows, or `whole` whatever its room. Returns
/// what the store took.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn return_goods(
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
///
/// # Errors
/// Returns an error for a place that does not fit the rules.
pub fn end_unstarted_jobs(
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

/// Turns the animals a job holds into what they give in its stock.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn slaughter_held(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
) -> Result<(), DataError> {
    let job = &mut place.trade.jobs[index];
    for species in 0..rules.herd_species.len() {
        let heads = job.animals[species];
        let animals = crate::herd_condition::herd_of_job(job, rules, species).take(heads)?;
        for (good, units) in crate::herd_condition::carcasses(rules, species, &animals)? {
            job.stock[good] = job.stock[good]
                .checked_add(units)
                .ok_or_else(|| missing_data("trade.slaughter".to_owned(), "yield overflow"))?;
        }
    }
    job.fleece.clear();
    Ok(())
}
