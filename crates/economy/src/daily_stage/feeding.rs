//! The day's feeding, between the choice of the animals to cut up and all that the others give (CK-886).

use super::BuildingMorning;
use crate::{
    DataError, Rules, daily_recipe::MilkLot, fractions::Fraction, grazing::Grass, herd_condition,
    stored_feed,
};

fn fail() -> DataError {
    crate::missing_data(
        "production.feeding".into(),
        "invalid herds or morning plans",
    )
}

/// The feeding of a place, and the contracts on its animals if hunger took any that they held.
pub struct FedPlace {
    /// What the feeding moved.
    pub ledger: crate::PlaceProductionLedger,
    /// The contracts as hunger left them, if it changed them.
    pub book: Option<crate::contracts::ContractBook>,
    /// The whole units of feed that were opened, by good.
    pub opened: Vec<u64>,
    /// The herds that lost heads, as building and species.
    pub herds: Vec<(usize, usize)>,
}

/// Set feed from the stores aside for the animals that the grass does not feed. Take those chosen for the butchers out of the herds, feed
/// the others and let the weakest starve. The plans' milk is then what the animals left give in the condition they are in.
///
/// `reserved` is what the buildings' work has bound of their stock today, and no animal eats of it.
///
/// # Errors
/// Returns an error for plans or grass of another place, impossible herds or contracts.
pub fn feed_place(
    rules: &Rules,
    place: &mut crate::PlaceState,
    plans: &mut [BuildingMorning],
    mut grass: Grass,
    (date, prices): (ck_sim::Date, &[u64]),
    contracts: &crate::contracts::ContractBook,
    reserved: &[Vec<u64>],
) -> Result<FedPlace, DataError> {
    if plans.len() != place.buildings.len() {
        return Err(fail());
    }
    let stores = set_aside(rules, place, &grass, prices, contracts, reserved)?;
    let species = rules.herd_species.len();
    let mut ledger = crate::PlaceProductionLedger::new(&place.id, rules.goods.len(), species);
    ledger.herds_before = crate::total_herds(place, species)?;
    for (plan, building) in plans.iter_mut().zip(&mut place.buildings) {
        plan.take_carcasses(building, &mut ledger)?;
    }
    let mut opened = vec![0; rules.goods.len()];
    if let Some((feed, locks)) = stores {
        let heads = |place: &crate::PlaceState, eater: &stored_feed::Eater| match eater.home {
            stored_feed::Home::Building(at) => place.buildings[at].herds[eater.species],
            stored_feed::Home::Lot { job, .. } => place.trade.jobs[job].animals[eater.species],
            stored_feed::Home::Team { vehicle, .. } => {
                place.trade.vehicles[vehicle].animals[eater.species]
            }
        };
        let take = |place: &mut crate::PlaceState, building, good, units| {
            stored_feed::take_free(place, &locks, building, good, units)
        };
        let used = feed.eat(rules, place, heads, take)?;
        grass.add_stored(used.meals);
        opened = used.opened;
    }
    // The raw work that follows counts the opened feed with the other goods that were opened before it.
    ledger.stock_before = crate::total_stored_goods(rules, place)?;
    ledger.stock_after.clone_from(&ledger.stock_before);
    let hunger = crate::grazing::feed(rules, place, &grass, date)?;
    ledger.herd_starved = hunger.starved;
    ledger.held_starved = hunger.held;
    ledger.herds_after = crate::total_herds(place, species)?;
    for (plan, building) in plans.iter_mut().zip(&place.buildings) {
        plan.fit_milk(building)?;
    }
    let book = if hunger.herds.is_empty() {
        None
    } else {
        let mut book = contracts.clone();
        release_starved(&mut book, place, &hunger.herds)?;
        Some(book)
    };
    Ok(FedPlace {
        ledger,
        book,
        opened,
        herds: hunger.herds,
    })
}

/// Feed out of the stores for the animals that the grass does not feed, with all that is held for another use.
fn set_aside(
    rules: &Rules,
    place: &crate::PlaceState,
    grass: &Grass,
    prices: &[u64],
    contracts: &crate::contracts::ContractBook,
    reserved: &[Vec<u64>],
) -> Result<Option<(stored_feed::Reserved, crate::contracts::PlaceEstateLocks)>, DataError> {
    let eaters = grass.eaters(place);
    if eaters.is_empty() || !stored_feed::any(rules, place)? {
        return Ok(None);
    }
    let mut locks = super::raw_place::held_for_work(rules, place, contracts, reserved)?;
    locks.hold_parts(place, reserved).ok_or_else(fail)?;
    let view = locks.supply_view(place, rules).ok_or_else(fail)?;
    let free = stored_feed::live_free(rules, &view, prices)?;
    let feed = stored_feed::reserve(rules, &view, eaters, prices, &free, true)?;
    Ok(feed.map(|feed| (feed, locks)))
}

/// No contract holds more animals of a herd than hunger has left.
///
/// # Errors
/// Returns an error if the held animals do not fit the herd.
pub fn release_starved(
    book: &mut crate::contracts::ContractBook,
    place: &crate::PlaceState,
    herds: &[(usize, usize)],
) -> Result<(), DataError> {
    for &(building, species) in herds {
        book.reconcile_herd_locks(
            &place.id,
            u32::try_from(building).map_err(|_| fail())?,
            u32::try_from(species).map_err(|_| fail())?,
            place.buildings[building].herds[species],
        )
        .map_err(|problem| crate::missing_data("herds.starved".into(), problem))?;
    }
    Ok(())
}

impl BuildingMorning {
    /// The animals that the final plan has cut up leave the herd, once.
    fn take_carcasses(
        &mut self,
        building: &mut crate::BuildingState,
        ledger: &mut crate::PlaceProductionLedger,
    ) -> Result<(), DataError> {
        if self.herds_settled {
            return Err(fail());
        }
        self.herds_settled = true;
        let Some(preview) = &self.herd_preview else {
            return Ok(());
        };
        settle_herds(building, preview);
        for (total, &cut) in ledger.herd_slaughter.iter_mut().zip(&self.slaughtered) {
            *total = total.checked_add(cut).ok_or_else(fail)?;
        }
        Ok(())
    }

    /// Only the animals still there are milked, and they give what their condition allows.
    fn fit_milk(&mut self, building: &crate::BuildingState) -> Result<(), DataError> {
        if self.milk_lots.is_empty() {
            return Ok(());
        }
        let nothing = Fraction::integer(0);
        let mut left = Vec::with_capacity(building.herds.len());
        let mut healthy = true;
        for (species, &heads) in building.herds.iter().enumerate() {
            let lots = self.milk_lots.iter().filter(|lot| lot.species == species);
            let milked = lots.fold(nothing.clone(), |sum, lot| sum.add(&lot.milked));
            let points = building.recipe_state.conditions.points(species);
            let gives = herd_condition::share_pm(points, herd_condition::Give::Milk);
            let mut share = Fraction::ratio(gives.into(), 1000);
            let heads = Fraction::integer(heads.into());
            if milked.cmp(&heads) == std::cmp::Ordering::Greater {
                share = share.mul(&heads.div(&milked));
            }
            healthy &= milked == nothing || share == Fraction::integer(1);
            left.push(share);
        }
        if healthy {
            return Ok(());
        }
        for levels in &mut self.milk_nominal {
            levels.clear();
        }
        for MilkLot {
            method,
            species,
            nominal,
            ..
        } in &self.milk_lots
        {
            let share = left.get(*species).ok_or_else(fail)?;
            let levels = self.milk_nominal.get_mut(*method).ok_or_else(fail)?;
            for (level, goods) in nominal {
                let level = levels.entry(*level).or_default();
                for (id, amount) in goods {
                    let prior = level.remove(id).unwrap_or_default();
                    level.insert(id.clone(), prior.add(&amount.mul(share)));
                }
            }
        }
        Ok(())
    }
}

/// Leave a building with the herds of its plan.
pub(super) fn settle_herds(building: &mut crate::BuildingState, plan: &crate::BuildingState) {
    let (state, planned) = (&mut building.recipe_state, &plan.recipe_state);
    building.herds.clone_from(&plan.herds);
    state.fleece.clone_from(&planned.fleece);
    state.conditions.clone_from(&planned.conditions);
    for species in 0..building.herds.len() {
        herd_condition::clear_empty_herd(building, species);
    }
}
