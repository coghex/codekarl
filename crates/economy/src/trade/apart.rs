//! Taking a vehicle apart when its home has nothing else left to burn or to eat (CK-882).

use ck_sim::{Canonical, CanonicalError, Reader, encode_length};
use std::collections::{BTreeMap, BTreeSet};

use super::{Job, JobKind, TradeCounters, Vehicle, lifecycle::give_up, recovered};
use crate::{
    DataError, PlaceState, Rules,
    herd_condition::{self, Conditions, HerdTransfer},
    missing_data,
};

/// A vehicle that its home took apart, for the panels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakenApart {
    /// The vehicle's number.
    pub number: u64,
    /// Its kind, an index into the rules' vehicles.
    pub kind: u32,
    /// The slot of the pop that had it.
    pub pop: u32,
    /// The hour.
    pub hour: u64,
    /// Whether it was for food. Otherwise it was for the fire.
    pub for_food: bool,
    /// What came back of its parts, as goods and units in the goods' order.
    pub parts: Vec<(u32, u64)>,
}

/// For how many hours a place knows of a vehicle that was taken apart.
const KNOWN_HOURS: u64 = 30 * 24;

impl Canonical for TakenApart {
    fn encode(&self, out: &mut Vec<u8>) -> Result<(), CanonicalError> {
        self.number.encode(out)?;
        self.kind.encode(out)?;
        self.pop.encode(out)?;
        self.hour.encode(out)?;
        self.for_food.encode(out)?;
        encode_length(self.parts.len(), out)?;
        for (good, units) in &self.parts {
            good.encode(out)?;
            units.encode(out)?;
        }
        Ok(())
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, CanonicalError> {
        Ok(Self {
            number: u64::decode(input)?,
            kind: u32::decode(input)?,
            pop: u32::decode(input)?,
            hour: u64::decode(input)?,
            for_food: bool::decode(input)?,
            parts: {
                let parts = 0..input.length()?;
                let part = |_| Ok((u32::decode(input)?, u64::decode(input)?));
                parts.map(part).collect::<Result<_, CanonicalError>>()?
            },
        })
    }
}

/// Whether these can be the vehicles that were taken apart at a place by the hour `now`, of `issued` numbers.
pub(super) fn valid_taken_apart(rules: &Rules, place: &PlaceState, issued: u64, now: u64) -> bool {
    let taken = &place.trade.taken_apart;
    let there = |number| {
        let mut vehicles = place.trade.vehicles.iter();
        vehicles.any(|vehicle| vehicle.number == number)
    };
    let mut numbers = BTreeSet::new();
    taken.windows(2).all(|pair| pair[0].hour <= pair[1].hour)
        && taken.iter().all(|item| {
            let mut goods = item.parts.iter();
            (1..=issued).contains(&item.number)
                && numbers.insert(item.number)
                && !there(item.number)
                && (item.kind as usize) < rules.vehicles.len()
                && (item.pop as usize) < place.pops.len()
                && item.hour <= now
                && item.parts.windows(2).all(|pair| pair[0].0 < pair[1].0)
                && goods.all(|&(good, units)| (good as usize) < rules.goods.len() && units > 0)
        })
}

/// What a home lacks when it takes a vehicle apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need {
    /// Fuel for today's essential fire, in thousandths.
    Fire,
    /// Food for half a day, in kcal.
    Food,
}

/// How much of a need a vehicle covers once it is apart.
fn covers(rules: &Rules, vehicle: &Vehicle, need: Need) -> Result<u128, DataError> {
    let mut all = 0_u128;
    match need {
        Need::Fire => {
            for (good, units) in recovered(rules, &vehicle.parts)?.into_iter().enumerate() {
                all = all.saturating_add(rules.goods[good].category_supplied("fuel", units.into()));
            }
        }
        Need::Food => {
            for (species, animals) in vehicle.clone().take_team(rules)?.iter().enumerate() {
                for (good, units) in herd_condition::carcasses(rules, species, animals)? {
                    let kcal = u128::from(units) * u128::from(rules.goods[good].kcal);
                    all = all.saturating_add(kcal);
                }
            }
        }
    }
    Ok(all)
}

/// The vehicle that a pop takes apart for `gap` of a need, of those that it has at home: one that covers it all, with the least cost of
/// another like it, else the one that covers most. Equal ones go by cost and then by number. Nothing if none helps.
///
/// # Errors
/// Returns an error for vehicles that do not fit the rules.
pub(crate) fn to_take_apart(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    need: Need,
    gap: u128,
) -> Result<Option<usize>, DataError> {
    if !place
        .trade
        .vehicles
        .iter()
        .any(|item| item.pop as usize == pop)
    {
        return Ok(None);
    }
    let mut best = None;
    let vehicles = place.trade.vehicles.iter().zip(place.trade.at_home());
    for (index, (vehicle, at_home)) in vehicles.enumerate() {
        if vehicle.pop as usize != pop || !at_home {
            continue;
        }
        let lacks = gap.saturating_sub(covers(rules, vehicle, need)?);
        if lacks == gap {
            continue;
        }
        let cost = crate::choose::vehicle_price(rules, place, vehicle.kind as usize)?;
        let rank = (lacks, cost, vehicle.number);
        if best.is_none_or(|(least, _)| rank < least) {
            best = Some((rank, index));
        }
    }
    Ok(best.map(|(_, index)| index))
}

/// Takes the vehicle at `index` apart for `need`. A trip or a replacement that waits for it is given up. What comes back of its parts joins its
/// owner's store, whatever the room there. Returns those parts by good, and the living team by species.
///
/// # Errors
/// Returns an error for a vehicle that does not fit the rules.
pub(crate) fn take_apart(
    rules: &Rules,
    place: &mut PlaceState,
    index: usize,
    need: Need,
    now: u64,
) -> Result<(Vec<u64>, Vec<HerdTransfer>), DataError> {
    let number = place.trade.vehicles[index].number;
    for job in 0..place.trade.jobs.len() {
        let waits = place.trade.jobs[job].waiting()
            && match &place.trade.jobs[job].kind {
                JobKind::Trade { plan } => plan.vehicles.contains(&number),
                JobKind::Replace { vehicle, .. } => *vehicle == number,
                JobKind::Build { .. } | JobKind::Held { .. } => false,
            };
        if waits {
            give_up(rules, place, job, now)?;
        }
    }
    let mut vehicle = place.trade.vehicles.remove(index);
    let parts = recovered(rules, &vehicle.parts)?;
    let stock = &mut place.pops[vehicle.pop as usize].stock;
    for (stock, units) in stock.iter_mut().zip(&parts) {
        *stock = stock
            .checked_add(*units)
            .ok_or_else(|| missing_data("trade.vehicles.parts".into(), "stock overflow"))?;
    }
    let team = vehicle.take_team(rules)?;
    let back = parts.iter().enumerate().filter(|(_, units)| **units > 0);
    let taken = &mut place.trade.taken_apart;
    taken.retain(|item| item.hour.saturating_add(KNOWN_HOURS) > now);
    taken.push(TakenApart {
        number,
        kind: vehicle.kind,
        pop: vehicle.pop,
        hour: now,
        for_food: need == Need::Food,
        parts: back
            .map(|(good, units)| (super::convert(good), *units))
            .collect(),
    });
    Ok((parts, team))
}

/// Lets a team go: to its owner's jobs and herds as an arriving head goes, and what finds no room there is held on offer. That job gets
/// its number from [`number_held`], once the step that made it stands.
///
/// # Errors
/// Returns an error for jobs or herds that do not fit the rules.
pub(crate) fn let_go(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    team: Vec<HerdTransfer>,
    now: u64,
) -> Result<(), DataError> {
    let mut left = Vec::with_capacity(team.len());
    for (species, animals) in team.into_iter().enumerate() {
        left.push(if animals.heads == 0 {
            animals
        } else {
            super::place_head(rules, place, pop, species, animals)?
        });
    }
    if left.iter().all(|animals| animals.heads == 0) {
        return Ok(());
    }
    let none = vec![0; rules.herd_species.len()];
    let mut job = Job {
        number: 0,
        pop: super::convert(pop),
        kind: JobKind::Held {
            origin: left.iter().map(|animals| animals.heads).collect(),
        },
        made: now,
        need_goods: vec![0; rules.goods.len()],
        need_animals: none.clone(),
        stock: vec![0; rules.goods.len()],
        animals: none,
        fleece: BTreeMap::new(),
        conditions: Conditions::default(),
        hands: None,
        given_up: Some(now),
    };
    for (species, animals) in left.into_iter().enumerate() {
        let starved = job.herd(rules, species).put(animals)?;
        herd_condition::record_starved(rules, place, Some(pop), species, starved)?;
    }
    place.trade.unnumbered.push(job);
    Ok(())
}

/// Gives the held jobs that a step made at its places their numbers, place by place.
///
/// # Errors
/// Job numbers used up.
pub(crate) fn number_held(
    places: &mut [PlaceState],
    counters: &mut TradeCounters,
) -> Result<(), DataError> {
    for place in places {
        for mut job in std::mem::take(&mut place.trade.unnumbered) {
            job.number = counters
                .jobs
                .checked_add(1)
                .ok_or_else(|| missing_data("trade.jobs".into(), "job numbers are used up"))?;
            counters.jobs = job.number;
            place.trade.jobs.push(job);
        }
    }
    Ok(())
}
