//! Hourly travel and unloading, supper feeding, and test opening advancement.

use super::{
    BTreeMap, DataError, Expedition, Job, JobKind, PlaceState, Rules, TradeCounters, missing_data,
    slaughter_yield, species_of, trade,
};
use crate::herd_condition::{Conditions, Group, HerdTransfer};
use crate::last_person_assets::nobody_left;
use crate::receive_goods;

#[cfg(any(test, feature = "test-fixtures"))]
use super::{SUPPER, dispatch_and_returns::count_people, step};
#[cfg(any(test, feature = "test-fixtures"))]
use crate::{food_expedition::feed_one, trade_data::expedition::ratio};

/// Unloads an expedition that has come home, in the hour it arrives (r134): what it brings goes to its trader's store and accounts by
/// the ordinary rules of receipt and, beyond them, the general overflow rule (CK-403); a live animal goes where an arriving head goes
/// (11b.1 rule 1); its people are home and its vehicles free, and it is gone. For a trader pop with nobody left, the animals that find no
/// place are slaughtered at once, their yield received as the goods are, and the vehicles pass on as an estate's do.
/// Returns the units received and lost, by good, the yield among them.
#[expect(
    clippy::too_many_lines,
    reason = "All return holdings and their spoilage ages must move together. "
)]
pub(super) fn unload(
    rules: &Rules,
    place: &mut PlaceState,
    counters: &mut TradeCounters,
    expedition: &Expedition,
    now: u64,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(Vec<u64>, Vec<u64>), DataError> {
    let mut received = vec![0; rules.goods.len()];
    let mut lost = vec![0; rules.goods.len()];
    let trader = expedition.trader as usize;
    let nobody = nobody_left(&place.pops[trader]);
    let consumption = &mut place.pops[trader].consumption;
    let pantry = &mut consumption.pantry_kcal;
    if pantry.is_empty() {
        *pantry = vec![0; rules.goods.len()];
    }
    if pantry.len() != rules.goods.len()
        || (!expedition.food.pantry_kcal.is_empty()
            && expedition.food.pantry_kcal.len() != rules.goods.len())
    {
        return Err(missing_data(
            "trade.pantry".into(),
            "invalid pantry dimensions",
        ));
    }
    let mut returning_age = expedition.food.pantry_spoilage.clone();
    for (good, (target, &amount)) in pantry
        .iter_mut()
        .zip(&expedition.food.pantry_kcal)
        .enumerate()
    {
        let key = u32::try_from(good)
            .map_err(|_| missing_data("trade.pantry".into(), "good index overflow"))?;
        returning_age
            .transfer(
                &mut consumption.pantry_spoilage,
                key,
                amount,
                amount,
                *target,
                1,
            )
            .ok_or_else(|| missing_data("trade.pantry".into(), "invalid returning pantry age"))?;
        *target = target
            .checked_add(amount)
            .ok_or_else(|| missing_data("trade.pantry".into(), "pantry overflow"))?;
    }
    let mut cargo_age = expedition.cargo_spoilage.clone();
    let mut supply_age = expedition.food.supply_spoilage.clone();
    let mut animals = (
        expedition.cargo.clone(),
        expedition.fleece.clone(),
        expedition.conditions.clone(),
    );
    let mut held = vec![HerdTransfer::default(); rules.herd_species.len()];
    let mut unloaded_animals = vec![false; rules.herd_species.len()];
    for good in 0..rules.goods.len() {
        let units = expedition.cargo[good]
            .checked_add(expedition.supplies[good])
            .ok_or_else(|| missing_data("trade.unload".to_owned(), "unloaded units overflow"))?;
        if units == 0 {
            continue;
        }
        if let Some(species) = species_of(rules, good) {
            unloaded_animals[species] = true;
            let carried = expedition.cargo[good];
            let mut arriving = Group {
                species,
                name: &rules.herd_species[species].animal,
                heads: &mut animals.0[good],
                fleece: &mut animals.1,
                conditions: &mut animals.2,
            }
            .take(carried)?;
            arriving.join(HerdTransfer::healthy(units - carried, 0))?;
            held[species] = trade::place_head(rules, place, trader, species, arriving)?;
            continue;
        }
        let key = u32::try_from(good)
            .map_err(|_| missing_data("trade.unload".into(), "good index overflow"))?;
        let mut age = crate::spoilage::Ages::default();
        cargo_age
            .transfer(
                &mut age,
                key,
                expedition.cargo[good],
                expedition.cargo[good],
                0,
                1,
            )
            .ok_or_else(|| missing_data("trade.unload".into(), "invalid cargo age"))?;
        supply_age
            .transfer(
                &mut age,
                key,
                expedition.supplies[good],
                expedition.supplies[good],
                expedition.cargo[good],
                1,
            )
            .ok_or_else(|| missing_data("trade.unload".into(), "invalid supply age"))?;
        let left = receive_goods(rules, place, trader, good, units, &mut age)?;
        received[good] = units;
        lost[good] = left;
        if left < units {
            mark_unloaded_market(rules, place, good)?;
        }
    }
    if nobody {
        let slaughtered = std::mem::replace(
            &mut held,
            vec![HerdTransfer::default(); rules.herd_species.len()],
        );
        let overflow = || missing_data("trade.slaughter".to_owned(), "yield overflow");
        for good in 0..rules.goods.len() {
            let units = slaughter_yield(rules, &slaughtered, good).ok_or_else(overflow)?;
            if units == 0 {
                continue;
            }
            let mut age = crate::spoilage::Ages::default();
            let left = receive_goods(rules, place, trader, good, units, &mut age)?;
            received[good] = received[good].checked_add(units).ok_or_else(overflow)?;
            lost[good] = lost[good].checked_add(left).ok_or_else(overflow)?;
            if left < units {
                mark_unloaded_market(rules, place, good)?;
            }
        }
    }
    let mut held_on_offer = held.iter().map(|held| held.heads).collect::<Vec<_>>();
    // A head no job wanted and no herd had room for stays with the trader on offer at the place, slaughtered after the set time.
    if held.iter().any(|held| held.heads > 0) {
        let number = counters
            .jobs
            .checked_add(1)
            .ok_or_else(|| missing_data("trade.jobs".to_owned(), "job numbers are used up"))?;
        counters.jobs = number;
        let mut job = Job {
            number,
            pop: expedition.trader,
            kind: JobKind::Held {
                origin: held_on_offer.clone(),
            },
            made: now,
            need_goods: vec![0; rules.goods.len()],
            need_animals: vec![0; rules.herd_species.len()],
            stock: vec![0; rules.goods.len()],
            animals: vec![0; rules.herd_species.len()],
            fleece: BTreeMap::new(),
            conditions: Conditions::default(),
            hands: None,
            given_up: Some(now),
        };
        for (species, held) in held.into_iter().enumerate() {
            let starved = crate::herd_condition::herd_of_job(&mut job, rules, species).put(held)?;
            crate::herd_condition::record_starved(rules, place, None, species, starved)?;
        }
        held_on_offer.clone_from(&job.animals);
        place.trade.jobs.push(job);
    }
    mark_unloaded_animals(rules, place, &unloaded_animals, held_on_offer, locks)?;
    for vehicle in &expedition.vehicles {
        if let Some(home) = place
            .trade
            .vehicles
            .iter_mut()
            .find(|home| home.number == vehicle.number)
        {
            home.back_home();
        }
    }
    if nobody {
        crate::contracts::release_vehicles(rules, place, trader)
            .map_err(|problem| missing_data("trade.unload".to_owned(), problem))?;
        return Ok((received, lost));
    }
    // Its trader looks again after the rest (r158): one pending look, at the earlier of this one and any already pending (11b.4 rule 16).
    let rest = now.saturating_add(rules.expedition.rest_hours);
    let look = place
        .trade
        .looks
        .entry(expedition.trader)
        .or_insert(trade::Look {
            last: expedition.left.min(now),
            rest: None,
            rotation: None,
        });
    look.rest = Some(look.rest.map_or(rest, |pending| pending.min(rest)));
    Ok((received, lost))
}

fn mark_unloaded_animals(
    rules: &Rules,
    place: &mut PlaceState,
    unloaded: &[bool],
    mut offered: Vec<u64>,
    locks: &crate::contracts::PlaceEstateLocks,
) -> Result<(), DataError> {
    if !unloaded.iter().any(|&item| item) {
        return Ok(());
    }
    let plan = crate::status::herd_plan_with_locks(rules, place, locks, true)
        .ok_or_else(|| missing_data("trade.unload".into(), "invalid status herd plan"))?;
    let view = if locks.is_empty() {
        None
    } else {
        Some(
            locks
                .supply_view(place, rules)
                .ok_or_else(|| missing_data("trade.unload".into(), "invalid estate locks"))?,
        )
    };
    for (index, building) in place.buildings.iter().enumerate() {
        let building = view
            .as_ref()
            .map_or(building, |view| &view.buildings[index]);
        for (species, (total, (surplus, _))) in offered
            .iter_mut()
            .zip(crate::herd_levels(rules, building)?)
            .enumerate()
        {
            let free = building
                .herds
                .get(species)
                .copied()
                .unwrap_or(0)
                .saturating_sub(plan.reserve[index][species]);
            *total = total.saturating_add(surplus.min(free));
        }
    }
    for (species, &item) in unloaded.iter().enumerate() {
        if item && offered[species] > 0 {
            let id = &rules.herd_species[species].animal;
            let good = rules
                .goods
                .iter()
                .position(|good| good.id == *id)
                .ok_or_else(|| missing_data("market.good".into(), "animal good is missing"))?;
            mark_unloaded_market(rules, place, good)?;
        }
    }
    Ok(())
}

fn mark_unloaded_market(
    rules: &Rules,
    place: &mut PlaceState,
    good: usize,
) -> Result<(), DataError> {
    let key =
        u32::try_from(good).map_err(|_| missing_data("market.good".into(), "index overflow"))?;
    let was_present = place.market.0.contains_key(&key);
    let base = rules.goods[good]
        .base_price
        .checked_mul(1000)
        .ok_or_else(|| missing_data("market.price".into(), "base price overflow"))?;
    place.market.enter(key, base);
    if let Some(entry) = place.market.0.get_mut(&key) {
        entry.absent_days = 0;
    }
    if !was_present {
        *place
            .prices_milli
            .get_mut(good)
            .ok_or_else(|| missing_data("market.price".into(), "good dimension mismatch"))? = base;
        *place
            .price_drift_carries
            .get_mut(good)
            .ok_or_else(|| missing_data("market.price".into(), "good dimension mismatch"))? = 0;
        if let Some(opening) = place.month_opening_prices_milli.get_mut(good) {
            *opening = base;
        }
    }
    Ok(())
}

/// The noon daily step still records attendance and processes spoilage.
pub(super) const NOON: u64 = 12;

/// The latest noon whose daily step has run when the saved clock reads `now`.
pub(super) fn last_noon_before(now: u64) -> Option<u64> {
    now.checked_sub(NOON + 1)
        .map(|from| from - from % 24 + NOON)
}

/// Puts the expedition numbered `number`, which has just been started in `now` (the hour before the first tick) and not moved, part way
/// along its way out (r135, 11b.6 rule 24): `draw` in per-mille of its outbound hours, rounded down to whole hours, so a trip of an hour or
/// less stays at 0 and none is at its arrival. What the ticks of those hours would have done is done for them, in the order a game runs
/// them (the noon attendance and spoilage, and supper at 18 before that hour's travel): the travel, its wear, the meals from its
/// supplies. Its departure hour is moved back by the hours. Returns the hours it has travelled.
///
/// # Errors
/// An expedition that cannot be found or cannot be moved.
#[cfg(any(test, feature = "test-fixtures"))]
pub fn advance_opening(
    rules: &Rules,
    place: &mut PlaceState,
    number: u64,
    draw: u64,
    now: u64,
) -> Result<u64, DataError> {
    let entry = || format!("trade.opening.{number}");
    let index = place
        .trade
        .expeditions
        .iter()
        .position(|expedition| expedition.number == number)
        .ok_or_else(|| missing_data(entry(), "the expedition to place is not there"))?;
    let expedition = &mut place.trade.expeditions[index];
    let ahead = expedition
        .remaining_hours(rules)
        .ok_or_else(|| missing_data(entry(), "a leg cannot be made with what it holds"))?;
    let along = (ahead * ratio(u128::from(draw), 1000)).floor().to_integer();
    let hours = u64::try_from(along)
        .map_err(|_| missing_data(entry(), "the hours along its way are not a count"))?;
    let departure = now
        .checked_sub(hours)
        .ok_or_else(|| missing_data(entry(), "the departure hour is before the calendar"))?;
    let mut spent = Vec::new();
    expedition.left = departure;
    for hour in departure..=now {
        if hour % 24 == NOON {
            spent.push(expedition.groups.clone());
            if hour > departure {
                crate::spoilage::spoil_expedition(rules, expedition)?;
            }
        }
        if hour > departure {
            if hour % 24 == SUPPER {
                feed_one(rules, expedition, hour)?;
            }
            step(rules, expedition, hour)?;
        }
    }
    for groups in &spent {
        count_people(place, groups, &mut BTreeMap::new());
    }
    Ok(hours)
}
