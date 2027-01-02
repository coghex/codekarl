//! Goods that find no room, sent on by the alms of the day.

use crate::bigint;
use crate::building_records::{BuildingState, StorehouseAccounts};
use crate::core_errors::DataError;
use crate::counter_records::{add_counter_units, record_loss};
use crate::economy_state::PlaceState;
use crate::last_person_assets::nobody_left;
use crate::ledger_ops::night_soil::{Loads, output, overflow, whole_units};
use crate::overflow_routes::{
    Reckoned, Rooms, alms_order, is_church, open_to_surplus, route_past_account,
    route_pop_surplus_aged, storehouse_accounts,
};
use crate::overflow_settlement::settle_own_output;
use crate::ownership_shares::{resolve_owner_shares_for, resolved_owner_shares_readonly};
use crate::production_ledgers::PlaceProductionLedger;
use crate::rules_data::{Rules, missing_data};
use crate::state_records::fuel::{Origin, SurplusDay};
use crate::state_records::moves::CreditLot;
use crate::state_records::spoilage::Ages;
use crate::stock_receipts::{
    HomeSize, building_room, pop_occupied_stock, pop_store_accepts, receive_pop, storehouse_room,
};
use crate::storage_capacity::LiveCaps;

/// The stores of a live place, as they stand.
pub(crate) struct StandingRooms<'a> {
    pub(super) rules: &'a Rules,
    pub(super) place: &'a PlaceState,
    pub(super) good: usize,
}

impl Rooms for StandingRooms<'_> {
    fn rules(&self) -> &Rules {
        self.rules
    }

    fn buildings(&self) -> &[BuildingState] {
        &self.place.buildings
    }

    fn home(&self, pop: usize) -> Result<u64, DataError> {
        let pop = &self.place.pops[pop];
        let home = HomeSize::of(self.rules, pop)?;
        let stock = pop_occupied_stock(self.rules, pop)?;
        pop_store_accepts(self.rules, home, &stock, self.good, u64::MAX)
    }

    fn building(&self, index: usize) -> Result<u64, DataError> {
        let building = &self.place.buildings[index];
        let offered = open_to_surplus(
            self.rules,
            building,
            &building.stock,
            self.good,
            u64::MAX,
            &LiveCaps,
        )?;
        building_room(self.rules, building, self.good, offered, &LiveCaps)
    }

    fn storehouse(&self, index: usize, account: Option<usize>) -> Result<u64, DataError> {
        storehouse_room(self.rules, &self.place.buildings[index], account, self.good)
    }

    fn alms_order(&self, given: &StorehouseAccounts) -> Result<Vec<usize>, DataError> {
        let mut accounts = storehouse_accounts(&self.place.buildings);
        accounts.push(given);
        alms_order(
            self.rules,
            &crate::food_plan::alms::alms_day_of(self.rules, self.place)?,
            &self.place.pops,
            &accounts,
        )
    }
}

#[cfg(test)]
std::thread_local! {
    /// How often this thread has looked for the room past a building's store.
    pub(crate) static ROOM_PAST_STORE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How much of `units` of a building's own make past its store would find room now, as [`super::settle_own_output`] sends it (CK-822).
/// Nothing is changed or booked.
pub(crate) fn room_past_store(
    rules: &Rules,
    place: &PlaceState,
    source: usize,
    good: usize,
    units: u64,
) -> Result<u64, DataError> {
    #[cfg(test)]
    ROOM_PAST_STORE_READS.with(|reads| reads.set(reads.get() + 1));
    let shares = (0..place.buildings.len())
        .map(|index| resolved_owner_shares_readonly(place, index).map(|(shares, _)| shares))
        .collect::<Result<Vec<_>, _>>()?;
    let rooms = StandingRooms { rules, place, good };
    let lost = Reckoned::new(&rooms, good, units).past_store(source, &shares, &LiveCaps)?;
    Ok(units - lost)
}

/// Route daily raw output through its source, the homes' need of fuel and then its owners' stores (CK-661).
/// Units retained at their source become make; food credits follow where units land.
///
/// # Errors
/// Returns an error for invalid dimensions, overflowing food credit or failed routing.
pub fn route_daily_raw(
    rules: &Rules,
    place: &mut PlaceState,
    source: usize,
    output: &[u64],
    date: ck_sim::Date,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    if output.len() != rules.goods.len() || source >= place.buildings.len() {
        return Err(missing_data(
            "production.raw".into(),
            "invalid output dimensions",
        ));
    }
    let day = SurplusDay {
        origin: Origin::Raw,
        date,
        anchor: date.month,
        degree_hours: &place.dh_months,
        days: &place.dh_month_days,
    };
    let alms = crate::food_plan::alms::alms_day_of(rules, place)?;
    for (good, &units) in output.iter().enumerate() {
        if units == 0 {
            continue;
        }
        let lot = CreditLot {
            units,
            per_unit: rules.goods[good].kcal,
            extra: 0,
            spoilage_age: 0,
            owner_move: None,
            own_make: true,
        };
        settle_own_output(
            rules,
            &alms,
            &LiveCaps,
            &mut place.pops,
            &mut place.buildings,
            source,
            good,
            &[(None, lot)],
            &mut place.counters,
            ledger,
            true,
            Some(&day),
        )?;
    }
    Ok(())
}

/// Route daily recipe output with the building kind's exact CK-517 gain rate.
/// Retained units join the month's make and food credit follows the landing.
///
/// # Errors
/// Returns an error for invalid dimensions, rates or overflowing credit.
pub fn route_daily_recipe(
    rules: &Rules,
    place: &mut PlaceState,
    source: usize,
    output: &[u64],
    rates: &[Option<crate::fractions::Fraction>],
    date: ck_sim::Date,
    ledger: &mut PlaceProductionLedger,
) -> Result<(), DataError> {
    let fail = || {
        missing_data(
            "production.recipe".into(),
            "invalid recipe output or credit",
        )
    };
    if output.len() != rules.goods.len()
        || rates.len() != output.len()
        || source >= place.buildings.len()
    {
        return Err(fail());
    }
    let day = SurplusDay {
        origin: Origin::Recipe,
        date,
        anchor: date.month,
        degree_hours: &place.dh_months,
        days: &place.dh_month_days,
    };
    let alms = crate::food_plan::alms::alms_day_of(rules, place)?;
    for (good, &units) in output.iter().enumerate() {
        if units == 0 {
            continue;
        }
        let kcal = if let Some(rate) = &rates[good] {
            if rate.denominator == bigint::Big::default() {
                return Err(fail());
            }
            let total = rate
                .numerator
                .mul(&bigint::Big::new(u128::from(units)))
                .divmod(&rate.denominator)
                .0
                .to_u128()
                .ok_or_else(fail)?;
            u64::try_from(total).map_err(|_| fail())?
        } else {
            0
        };
        let mut lot = CreditLot::new(units, kcal).ok_or_else(fail)?;
        lot.own_make = true;
        settle_own_output(
            rules,
            &alms,
            &LiveCaps,
            &mut place.pops,
            &mut place.buildings,
            source,
            good,
            &[(None, lot)],
            &mut place.counters,
            ledger,
            true,
            Some(&day),
        )?;
    }
    Ok(())
}

/// The living peasant and labourer pops of a place, in alms order.
///
/// # Errors
/// Refuses a place whose day of alms or order of alms cannot be found.
pub fn alms_receivers(rules: &Rules, place: &PlaceState) -> Result<Vec<usize>, &'static str> {
    let mut order = alms_order(
        rules,
        &crate::food_plan::alms::alms_day_of(rules, place)
            .map_err(|_| "estate alms day invalid")?,
        &place.pops,
        &storehouse_accounts(&place.buildings),
    )
    .map_err(|_| "estate alms order invalid")?;
    order.retain(|&index| {
        let pop = &place.pops[index];
        matches!(pop.kind.as_str(), "peasant" | "labourer")
            && (pop.workers > 0 || pop.dependents > 0)
    });
    Ok(order)
}

/// Pass the free vehicles of a released estate, or of any pop with nobody left, to the largest living owner of the place's first
/// owned church, else to the first pop that alms reach. With neither they stay with the dead pop's slot, as does a vehicle that the
/// plan of a job it still holds names: a saved plan's vehicles are its trader's.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn release_vehicles(
    rules: &Rules,
    place: &mut PlaceState,
    dead: usize,
) -> Result<(), &'static str> {
    let slot = u32::try_from(dead).map_err(|_| "estate pop invalid")?;
    let mut passed: std::collections::BTreeSet<_> = place
        .trade
        .vehicles
        .iter()
        .filter(|vehicle| vehicle.pop == slot && vehicle.free)
        .map(|vehicle| vehicle.number)
        .collect();
    for job in place.trade.jobs.iter().filter(|job| job.pop == slot) {
        if let crate::trade_data::JobKind::Trade { plan } = &job.kind {
            passed.retain(|number| !plan.vehicles.contains(number));
        }
    }
    if passed.is_empty() {
        return Ok(());
    }
    // Reading the owners settles the buildings' records, so it is done on a copy.
    let mut buildings = place.buildings.clone();
    let mut receiver = None;
    for index in 0..buildings.len() {
        if !is_church(rules, &buildings[index]) {
            continue;
        }
        let shares = resolve_owner_shares_for(&place.pops, &mut buildings, index)
            .map_err(|_| "estate church owners invalid")?;
        receiver = (0..shares.len())
            .filter(|&pop| {
                shares[pop] > 0 && (place.pops[pop].workers > 0 || place.pops[pop].dependents > 0)
            })
            .max_by_key(|&pop| (shares[pop], std::cmp::Reverse(pop)));
        if receiver.is_some() {
            break;
        }
    }
    if receiver.is_none() {
        receiver = alms_receivers(rules, place)?.first().copied();
    }
    let Some(receiver) = receiver else {
        return Ok(());
    };
    let receiver = u32::try_from(receiver).map_err(|_| "estate pop invalid")?;
    for vehicle in &mut place.trade.vehicles {
        if passed.contains(&vehicle.number) {
            vehicle.pop = receiver;
        }
    }
    Ok(())
}

/// Brings units of a good from outside a pop to its store and, beyond its room, on by the overflow route with the pop as giver, past
/// its own account when nobody is left in it. Returns the units that nothing took, recorded as lost.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn receive_goods(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    good: usize,
    units: u64,
    age: &mut Ages,
) -> Result<u64, DataError> {
    let key = u32::try_from(good)
        .map_err(|_| missing_data("trade.unload".into(), "good index overflow"))?;
    let held = place.pops[pop].stock[good];
    let mut left = receive_pop(rules, &mut place.pops[pop], good, units)?;
    age.transfer(
        &mut place.pops[pop].consumption.stock_spoilage,
        key,
        units,
        units - left,
        held,
        1,
    )
    .ok_or_else(|| missing_data("trade.unload".into(), "invalid returning stock age"))?;
    left = if nobody_left(&place.pops[pop]) {
        route_past_account(
            rules,
            &crate::food_plan::alms::alms_day_of(rules, place)?,
            &LiveCaps,
            &mut place.pops,
            &mut place.buildings,
            pop,
            good,
            left,
            age,
        )?
    } else {
        route_pop_surplus_aged(
            rules,
            &crate::food_plan::alms::alms_day_of(rules, place)?,
            &LiveCaps,
            &mut place.pops,
            &mut place.buildings,
            pop,
            good,
            left,
            age,
        )?
    };
    record_loss(rules, place, pop, good, left)?;
    Ok(left)
}

/// Adds calories to a pop's remainder. The whole loads go to its own store, then by the overflow route, and the rest is lost. The place
/// counts all of them as made.
pub(crate) fn add_kcal(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    kcal: u64,
    (good, per_unit): (usize, u64),
) -> Result<Loads, DataError> {
    let remainder = &mut place.pops[pop].consumption.night_soil_kcal;
    let made = whole_units(remainder, kcal, per_unit)?;
    if made == 0 {
        return Ok(Loads::default());
    }
    add_counter_units(
        &mut place.counters.current.produced,
        rules.goods.len(),
        good,
        made,
        "counters.produced",
    )?;
    let lost = receive_goods(rules, place, pop, good, made, &mut Ages::default())?;
    Ok(Loads { made, lost })
}

/// Gives a pop the remainder that people brought from another. Returns the units made and lost, by good.
///
/// # Errors
/// Returns an error for an overflowing amount or invalid stores.
pub fn arrive(
    rules: &Rules,
    place: &mut PlaceState,
    pop: usize,
    kcal: u64,
) -> Result<[Vec<u64>; 2], DataError> {
    let mut rows = [vec![0; rules.goods.len()], vec![0; rules.goods.len()]];
    if kcal > 0 {
        let output = output(rules).ok_or_else(overflow)?;
        let loads = add_kcal(rules, place, pop, kcal, output)?;
        rows[0][output.0] = loads.made;
        rows[1][output.0] = loads.lost;
    }
    Ok(rows)
}

/// Settles what each home of a place ate today, once all its meals are final.
///
/// # Errors
/// Returns an error for an overflowing amount or invalid stores.
pub fn settle_day(
    rules: &Rules,
    place: &mut PlaceState,
) -> Result<Option<(usize, Loads)>, DataError> {
    let Some(output) = output(rules) else {
        return Ok(None);
    };
    let mut loads = Loads::default();
    for pop in 0..place.pops.len() {
        let eaten = place.pops[pop].consumption.last_food_eaten;
        loads.add(add_kcal(rules, place, pop, eaten, output)?)?;
    }
    Ok(Some((output.0, loads)))
}
