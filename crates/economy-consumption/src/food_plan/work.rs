//! What a place knows of its homes' food today beside their holdings: the supper already eaten, and the flour that is on its way (CK-894).
//!
//! Every reader of the food ahead takes it from here: the ordinary orders, the hungry line, the alms, the tools and the free grain.

use super::{Delivery, FLOUR, GrainPlace, HomePlan, home::Facts};
pub(crate) use crate::state_records::food::FoodDay;
pub(crate) use crate::state_records::food::HomeWork;
pub(crate) use crate::state_records::food::MilledBefore;
use crate::state_records::food::SEEN;
use crate::state_records::food::Work;
use crate::state_records::food::day_of;
use crate::{
    DataError, PlaceState, Rules,
    contracts::{ContractBook, PlaceEstateLocks},
    food_lots::FoodLots,
    missing_data,
};
use ck_sim::exact_ratio::ExactRatio;
use std::sync::Arc;

/// The flour of the food history in a month for which the deliveries still to come in that month of that year stand: the kcal on its
/// first day, on its other days, and how much the deliveries bring.
pub(crate) fn milled_in(
    work: &HomeWork,
    rules: &Rules,
    now: ck_sim::GameTime,
    month: (u16, u8),
) -> Option<[u64; 3]> {
    let Some(row) = work.milled.iter().find(|row| row.month == month.1) else {
        return Some([0; 3]);
    };
    let covers = covers(rules, day_of(now.hours()), &work.deliveries).ok()?;
    let brings = covers
        .iter()
        .filter(|cover| month_of(cover.1) == Some(month))
        .fold(0_u64, |sum, cover| sum.saturating_add(cover.2));
    Some([row.first, row.other, brings])
}

/// The plan of a home with these facts: the one that is remembered, or else a new one.
pub(super) fn remembered_plan(
    day: &FoodDay,
    pop: usize,
    facts: Facts,
    make: impl FnOnce(Facts) -> Result<HomePlan, DataError>,
) -> Result<Arc<HomePlan>, DataError> {
    let same = |plans: &Vec<Arc<HomePlan>>| {
        let mut plans = plans.iter();
        plans.find(|plan| *plan.facts() == facts).cloned()
    };
    if let Some(plan) = day.seen().homes.get(&pop).and_then(same) {
        return Ok(plan);
    }
    let plan = Arc::new(make(facts)?);
    let mut seen = day.seen();
    let plans = seen.homes.entry(pop).or_default();
    plans.truncate(SEEN - 1);
    plans.insert(0, plan.clone());
    Ok(plan)
}

/// The homes' lots in the buildings of the place as it stands, less what estates and workers held when it was last told. If they no longer
/// find what they held, nobody counts on the buildings until it is told again.
pub(crate) fn lots_of(
    day: &FoodDay,
    rules: &Rules,
    place: &PlaceState,
) -> Result<Arc<FoodLots>, DataError> {
    if let Some((then, locks, lots)) = &day.seen().lots
        && Arc::ptr_eq(locks, &day.locks)
        && **then == *place
    {
        return Ok(lots.clone());
    }
    let whole = day.apart || day.locks.is_empty();
    let view = (!whole).then(|| day.locks.supply_view(place, rules));
    let lots = match &view {
        None => crate::food_lots::divide_lots(rules, place, &place.prices_milli)?,
        Some(Some(view)) => crate::food_lots::divide_lots(rules, view, &view.prices_milli)?,
        Some(None) => FoodLots::empty(place, rules.goods.len()),
    };
    let lots = Arc::new(lots);
    let then = Box::new(place.clone());
    day.seen().lots = Some((then, day.locks.clone(), lots.clone()));
    Ok(lots)
}

/// The year and the month of a day of the calendar.
fn month_of(day: u64) -> Option<(u16, u8)> {
    let date = ck_sim::GameTime::from_hours(day.checked_mul(24)?)
        .date()
        .ok()?;
    Some((date.year, date.month))
}

/// What deliveries bring, by home and day of the calendar.
fn covers(
    rules: &Rules,
    today: u64,
    rows: &[Delivery],
) -> Result<Vec<(usize, u64, u64)>, DataError> {
    let cover = |row: &Delivery| {
        let kcal = rules.goods.get(row.good)?.kcal.checked_mul(row.bags)?;
        Some((row.pop, today.checked_add(row.by.into())?, kcal))
    };
    let rows = rows
        .iter()
        .map(|row| cover(row).ok_or_else(|| refuse("too much flour")));
    rows.collect()
}

fn refuse(problem: &str) -> DataError {
    missing_data("food_plan.deliveries".into(), problem)
}

/// Checks that a delivery brings flour to its own home, ground from as much grain as a recipe takes for it.
fn check(rules: &Rules, place: &PlaceState, delivery: &Delivery) -> Result<(), DataError> {
    if delivery.pop >= place.pops.len() {
        return Err(refuse("a delivery must come to a home of the place"));
    }
    let flour = rules.goods.get(delivery.good);
    let flour = flour.filter(|good| good.kcal > 0 && good.category_supplied(FLOUR, 1) > 0);
    let flour = flour.ok_or_else(|| refuse("a delivery must bring flour"))?;
    let Some(first) = delivery.grain.first().filter(|_| delivery.bags > 0) else {
        return Err(refuse(
            "a delivery must bring whole bags and name their grain",
        ));
    };
    let grain = rules
        .goods
        .get(first.source.good)
        .filter(|good| good.is_unmilled());
    let grain = grain.ok_or_else(|| refuse("flour must be ground from unmilled grain"))?;
    let mut units = ExactRatio::ZERO;
    for (at, used) in delivery.grain.iter().enumerate() {
        let source = used.source;
        if source.pop != delivery.pop || source.good != first.source.good {
            return Err(refuse(
                "a delivery must be ground from one grain of its own home",
            ));
        }
        if delivery.grain[..at]
            .iter()
            .any(|other| other.source == source)
        {
            return Err(refuse("a delivery must name each of its sources once"));
        }
        let there = match source.at {
            GrainPlace::Store => true,
            GrainPlace::Share(building) => building < place.buildings.len(),
            GrainPlace::Account(building) => {
                let accounts = place.buildings.get(building);
                let accounts = accounts.and_then(|it| it.storehouse_accounts.as_ref());
                accounts.is_some_and(|accounts| source.pop < accounts.pops.len())
            }
        };
        if !there {
            return Err(refuse(
                "a delivery names a building or an account that is not there",
            ));
        }
        if used.units <= ExactRatio::ZERO {
            return Err(refuse("each source of a delivery must give some grain"));
        }
        units = &units + &used.units;
    }
    let methods = rules.buildings.iter().flat_map(|kind| &kind.methods);
    let mut recipes = methods.flat_map(|method| &method.recipes);
    let fits = recipes.any(|recipe| {
        let makes = recipe.outputs_milli.get(&flour.id).copied().unwrap_or(0);
        // So many batches make the bags, and each takes the same grain.
        let batches = |makes| ExactRatio::from_unsigned(u128::from(delivery.bags) * 1000, makes);
        let takes = ExactRatio::from_unsigned(
            recipe.input_units.into(),
            recipe.input_denominator.max(1).into(),
        );
        matches!(&recipe.input, crate::RecipeInput::Good(id) if *id == grain.id)
            && makes > 0
            && batches(makes.into()) * takes == units
    });
    if fits {
        Ok(())
    } else {
        Err(refuse("no recipe makes these bags of this much grain"))
    }
}

/// Takes deliveries into a place beside those already accepted, and gives back all that stand now, in the order of their days.
///
/// The earlier meal comes first, whenever its delivery is named: each is cut to the whole bags for which there is grain beside what the home
/// needs before they come, and one that has none left is dropped with all that it claimed. So is one that comes after the plan's last day.
/// `milled` is the flour in the food histories for which the new deliveries stand.
///
/// # Errors
/// Refuses deliveries that no mill could make, and more flour of a month than its history holds or its deliveries bring. The place is then
/// as it was.
pub(crate) fn accept(
    rules: &Rules,
    place: &mut PlaceState,
    locks: &PlaceEstateLocks,
    new: &[Delivery],
    milled: &[MilledBefore],
) -> Result<Vec<Delivery>, DataError> {
    for delivery in new {
        check(rules, place, delivery)?;
    }
    let today = day_of(place.now.hours());
    let mut all: Vec<Delivery> = place.food_day.deliveries(place.now).collect();
    all.extend_from_slice(new);
    all.sort_by_key(|delivery| delivery.by);
    let named = covers(rules, today, &all)?;
    let old = place.food_day.work.as_ref();
    let mut before = old.map_or_else(Vec::new, |work| work.milled.clone());
    for row in milled {
        if !(1..=12).contains(&row.month)
            || before
                .iter()
                .any(|old| (old.pop, old.month) == (row.pop, row.month))
            || !crate::food_energy::holds_milled(rules, place, row)
        {
            return Err(refuse("the food history does not hold this flour"));
        }
        let flour = row.first.checked_add(row.other);
        if flour.is_none_or(|flour| flour > most_in(&named, row)) {
            return Err(refuse(
                "the deliveries do not bring the flour that they stand for",
            ));
        }
        before.push(*row);
    }
    let mut work = Work {
        day: today,
        deliveries: all,
        milled: before,
    };
    // Each home's plan says what of it stands, as it does for every reader from now on.
    let mut view = place.clone();
    view.food_day.work = Some(Arc::new(work.clone()));
    view.food_day.tell_locks(locks.clone());
    let mut homes: Vec<usize> = work.deliveries.iter().map(|row| row.pop).collect();
    homes.sort_unstable();
    homes.dedup();
    let mut taken = Vec::with_capacity(work.deliveries.len());
    for pop in homes {
        if let Some(plan) = crate::food_plan::home::plan_of_all(rules, &view, pop, None, None)? {
            taken.extend_from_slice(&plan.work().deliveries);
        }
    }
    taken.sort_by_key(|delivery| delivery.by);
    let covers = covers(rules, today, &taken)?;
    // History for which no delivery stands any more is simply history again.
    work.milled.retain(|row| most_in(&covers, row) > 0);
    work.deliveries.clone_from(&taken);
    place.food_day.locks = view.food_day.locks;
    place.food_day.work = (!taken.is_empty()).then(|| Arc::new(work));
    Ok(taken)
}

/// The most kcal that flour brings in any one year in the home and the month of a row.
fn most_in(covers: &[(usize, u64, u64)], row: &MilledBefore) -> u64 {
    let mut years = std::collections::BTreeMap::new();
    for &(pop, day, kcal) in covers {
        if let Some((year, month)) = month_of(day)
            && (pop, month) == (row.pop, row.month)
        {
            let sum: &mut u64 = years.entry(year).or_default();
            *sum = sum.saturating_add(kcal);
        }
    }
    years.into_values().max().unwrap_or(0)
}

/// Tells a place what a step of the day finds held in it, before the step asks for its homes' food. Nothing where no grain must be milled.
pub fn tell(rules: &Rules, place: &mut PlaceState, locks: &PlaceEstateLocks) {
    if crate::food_plan::milling_active(rules) {
        place.food_day.tell_locks(locks.clone());
    }
}

/// Tells a place what its estates hold in `book`, and takes the accepted deliveries again, so that none is left standing whose grain is gone.
///
/// # Errors
/// Returns an error if the deliveries cannot be reckoned.
pub fn renew(rules: &Rules, place: &mut PlaceState, book: &ContractBook) -> Result<(), DataError> {
    if !crate::food_plan::milling_active(rules) {
        return Ok(());
    }
    let locks = PlaceEstateLocks::snapshot(place, book);
    let locks = locks.ok_or_else(|| refuse("invalid estate locks"))?;
    if place.food_day.has_work() {
        accept(rules, place, &locks, &[], &[])?;
    } else {
        place.food_day.tell_locks(locks);
    }
    Ok(())
}
