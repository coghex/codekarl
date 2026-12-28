//! What each pop asks for (design §8.2, systems 1 to 3): food, comforts, sea salt and ticking goods against its trader's view; the
//! heat its fuel must supply; and the person-days its clothing must cover.

use std::{cmp::Ordering, collections::BTreeMap};

use super::ship::{Ask, Who, ship};
use super::{Home, Run, error};
use crate::choose::Ways;
use crate::expedition::species_of;
use crate::food_energy::{is_table_salt, table_salt_for_a_year};
use crate::meal_energy::class_burning_order;
use crate::salt_asks::salt_reach;
use crate::{DataError, EconomyState, Rules, clothing, fuel, swap};

/// The pops of one place, in index order, through the three systems each.
pub(super) fn ask(
    run: &mut Run<'_>,
    home: &mut Home,
    state: &mut EconomyState,
    ways: &mut dyn Ways,
) -> Result<(), DataError> {
    for pop in 0..state.places[home.place].pops.len() {
        let kind = &state.places[home.place].pops[pop].kind;
        let limit = run.rules.expedition.limit_hours.get(kind).copied();
        food_and_comforts(run, home, state, ways, pop, limit)?;
        let Some(limit) = limit else {
            continue;
        };
        heat(run, home, state, ways, pop, limit)?;
        clothing_days(run, home, state, ways, pop, limit)?;
    }
    Ok(())
}

fn clamp(units: u128) -> u64 {
    u64::try_from(units).unwrap_or(u64::MAX)
}

/// The trader's view of a pop on its current holdings, built as the opening gives goods today.
fn view_of(
    rules: &Rules,
    state: &EconomyState,
    place: usize,
    pop: usize,
) -> Result<swap::TraderView, DataError> {
    let current = &state.places[place];
    let day = crate::choose::look_taste(rules, state, current)?;
    let taste = day.as_ref().map(crate::choose::LookTaste::snapshot);
    swap::trader_view_with_taste(rules, current, pop, taste.as_ref())
}

/// What a pop holds of a good, in its own store and in its account at the storehouse.
fn held(state: &EconomyState, place: usize, pop: usize, good: usize) -> u128 {
    let place = &state.places[place];
    let account = place
        .buildings
        .iter()
        .find_map(|building| building.storehouse_accounts.as_ref())
        .and_then(|accounts| accounts.pops.get(pop))
        .and_then(|account| account.get(good))
        .copied()
        .unwrap_or(0);
    u128::from(place.pops[pop].stock[good]) + u128::from(account)
}

/// A good that only fuels or clothes: systems 2 and 3 ask for it, not system 1.
fn pure_fuel_or_clothing(good: &crate::Good) -> bool {
    good.kcal == 0 && (good.category_supplied("fuel", 1) > 0 || good.clothing_person_days > 0)
}

/// System 1: the target and deficit of a good a pop is asked to be given, or none. Of table salt it is a year (CK-787).
fn food_need(
    rules: &Rules,
    state: &EconomyState,
    (place, pop): (usize, usize),
    view: &swap::TraderView,
    good: usize,
) -> (u128, u128) {
    let item = &rules.goods[good];
    let days = u128::from(rules.expedition.opening.target_days);
    let current = &state.places[place].pops[pop];
    let people = u128::from(current.workers) + u128::from(current.dependents);
    if is_table_salt(item) {
        let year = table_salt_for_a_year(item, clamp(people));
        return (year, year.saturating_sub(held(state, place, pop, good)));
    }
    let (target, deficit) = (view.target[good], view.deficit[good]);
    let burned = |rates: &BTreeMap<String, u64>| {
        people * u128::from(rates.get(&current.kind).copied().unwrap_or(0)) * days
    };
    if let Some((class, rates)) = rules
        .ticking_rates_million
        .iter()
        .find(|(class, _)| **class != item.id && item.category_supplied(class, 1) > 0)
    {
        let members = class_burning_order(rules, class, &[]);
        // One member is asked for the whole class: the first in the order of burning that these imports may bring.
        let asked = members
            .iter()
            .find(|&&(member, _)| !pure_fuel_or_clothing(&rules.goods[member]));
        let Some(&(_, supply)) = asked.filter(|&&(member, _)| member == good) else {
            return (target, deficit);
        };
        // Supplies are thousandths of the class's unit, the amount millionths.
        let unit = supply * 1000;
        let have = members
            .iter()
            .map(|&(member, supply)| held(state, place, pop, member) * supply * 1000)
            .sum();
        let amount = burned(rates);
        return (
            target.max(amount.div_ceil(unit)),
            deficit.max(amount.saturating_sub(have).div_ceil(unit)),
        );
    }
    let wanted = rules
        .ticking_rates_million
        .get(&item.id)
        .map(|rates| burned(rates).div_ceil(1_000_000));
    match wanted {
        Some(tick) => (
            target.max(tick),
            deficit.max(tick.saturating_sub(held(state, place, pop, good))),
        ),
        None => (target, deficit),
    }
}

fn food_and_comforts(
    run: &mut Run<'_>,
    home: &mut Home,
    state: &mut EconomyState,
    ways: &mut dyn Ways,
    pop: usize,
    limit: Option<u64>,
) -> Result<(), DataError> {
    let rules = run.rules;
    let mut view = view_of(rules, state, home.place, pop)?;
    for good in 0..rules.goods.len() {
        if species_of(rules, good).is_some() || pure_fuel_or_clothing(&rules.goods[good]) {
            continue;
        }
        let salt = is_table_salt(&rules.goods[good]);
        let Some(limit) = (if salt { salt_reach(rules) } else { limit }) else {
            continue;
        };
        let (target, deficit) = food_need(rules, state, (home.place, pop), &view, good);
        if deficit == 0 {
            continue;
        }
        let asked = Ask {
            who: Who::Pop(pop),
            limit,
            good,
            target,
            deficit: clamp(deficit),
        };
        // A receipt changes what the pop holds, and so its trader's view for the goods after it.
        if ship(run, home, state, ways, &asked)? > 0 {
            view = view_of(rules, state, home.place, pop)?;
        }
    }
    Ok(())
}

/// The goods that supply `supply` per unit, cheapest base price per unit supplied first, the lower good index first on a tie.
fn cheapest(rules: &Rules, supply: &[u128]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..rules.goods.len())
        .filter(|&good| supply[good] > 0)
        .collect();
    order.sort_by(|&a, &b| {
        let left = u128::from(rules.goods[a].base_price) * supply[b];
        let right = u128::from(rules.goods[b].base_price) * supply[a];
        match left.cmp(&right) {
            Ordering::Equal => a.cmp(&b),
            other => other,
        }
    });
    order
}

/// Ask for one pooled need, member by member in the order given: each a whole number of units for what is still short.
#[expect(
    clippy::too_many_arguments,
    reason = "A pooled need is its place and pop, its goods in order, the two figures and the limit."
)]
fn pooled(
    run: &mut Run<'_>,
    home: &mut Home,
    state: &mut EconomyState,
    ways: &mut dyn Ways,
    pop: usize,
    limit: u64,
    members: (&[usize], &[u128]),
    figures: (u128, u128),
) -> Result<(), DataError> {
    let (order, supply) = members;
    let (target, mut deficit) = figures;
    let days = u128::from(run.rules.expedition.opening.target_days);
    for &good in order {
        if deficit == 0 {
            break;
        }
        let per = supply[good];
        let asked = Ask {
            who: Who::Pop(pop),
            limit,
            good,
            target: target.div_ceil(per) * days / 365,
            deficit: clamp(deficit.div_ceil(per)),
        };
        let accepted = ship(run, home, state, ways, &asked)?;
        deficit = deficit.saturating_sub(u128::from(accepted) * per);
    }
    Ok(())
}

/// System 2: the heat a year's fuel and comfort need, less what the pop's fuel and hearth hold.
fn heat(
    run: &mut Run<'_>,
    home: &mut Home,
    state: &mut EconomyState,
    ways: &mut dyn Ways,
    pop: usize,
    limit: u64,
) -> Result<(), DataError> {
    let rules = run.rules;
    let place = &state.places[home.place];
    let current = &place.pops[pop];
    let target = fuel::fuel_year_target(rules, place, current)?
        .checked_add(fuel::comfort_target(rules, place, current)?)
        .ok_or_else(|| error("heat target overflow"))?;
    let holding = fuel::fuel_holding(rules, &current.stock, current.consumption.hearth_milli)?;
    let supply: Vec<u128> = rules
        .goods
        .iter()
        .map(|good| good.category_supplied("fuel", 1))
        .collect();
    let order = cheapest(rules, &supply);
    pooled(
        run,
        home,
        state,
        ways,
        pop,
        limit,
        (&order, &supply),
        (target, target.saturating_sub(holding)),
    )
}

/// System 3: a year's wear in tenths of a person-day, less what the pop's clothing and balance hold.
fn clothing_days(
    run: &mut Run<'_>,
    home: &mut Home,
    state: &mut EconomyState,
    ways: &mut dyn Ways,
    pop: usize,
    limit: u64,
) -> Result<(), DataError> {
    let rules = run.rules;
    let place = &state.places[home.place];
    let daily = clothing::daily_need(&place.pops[pop].cells)
        .ok_or_else(|| error("clothing need overflow"))?;
    let target = 365 * u128::from(daily);
    let holding = clothing::holding_with_accounts(rules, place, pop)?;
    let supply: Vec<u128> = rules
        .goods
        .iter()
        .map(|good| u128::from(good.clothing_person_days) * 10)
        .collect();
    let order = cheapest(rules, &supply);
    pooled(
        run,
        home,
        state,
        ways,
        pop,
        limit,
        (&order, &supply),
        (target, target.saturating_sub(holding)),
    )
}
