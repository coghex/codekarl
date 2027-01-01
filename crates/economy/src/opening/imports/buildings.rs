//! What each building asks for (design §8.2, system 4): the inputs of its recipes, structure and upkeep, purpose by purpose over
//! one walk of its stock in which each unit serves at most one purpose.

use super::ship::{Ask, Who, ship};
use super::{Home, Run, error};
use crate::choose::Ways;
use crate::{
    BuildingState, DataError, EconomyState, Rules,
    building_records::unclaimed,
    opening_replay::{seen_by, without_pans},
    spoilage, supply,
};
use ck_sim::exact_ratio::ExactRatio;

/// The buildings of one place, in index order.
pub(super) fn ask(
    run: &mut Run<'_>,
    home: &mut Home,
    state: &mut EconomyState,
    ways: &mut dyn Ways,
    limits: &[Option<u64>],
) -> Result<(), DataError> {
    for (index, limit) in limits.iter().enumerate() {
        if let Some(limit) = *limit {
            building(run, home, state, ways, index, limit)?;
        }
    }
    Ok(())
}

/// The stock the building's purposes are walked over: a storehouse's communal account, else its stock.
fn walked_stock(building: &BuildingState) -> &[u64] {
    building
        .storehouse_accounts
        .as_ref()
        .map_or(&building.stock, |accounts| &accounts.communal)
}

/// The building's effective spoilage rate for a good, and whether it keeps for less than a year at it.
fn keeping(rules: &Rules, building: &BuildingState, good: usize) -> Result<(u32, bool), DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| error("unknown building"))?;
    let item = &rules.goods[good];
    let modifier = spoilage::multiplier(&definition.spoil_pm, item)
        .map_err(|problem| crate::missing_data("opening.imports".into(), &problem))?;
    let rate = spoilage::effective_rate(item.spoil_ppm, modifier, building.condition.value)
        .ok_or_else(|| error("invalid effective spoilage rate"))?;
    let short = matches!(spoilage::keep_days(rate), Some(Some(days)) if days < 366);
    Ok((rate, short))
}

/// The room a building's own stock leaves a good before its ceiling.
fn ceiling_room(rules: &Rules, building: &BuildingState, good: usize) -> Result<u64, DataError> {
    // A salt pan makes no room for anything that gives heat (CK-697).
    let building = &*seen_by(rules, building, good)?;
    let cap = if building.storehouse_accounts.is_some() {
        if crate::storehouse_group(&rules.goods[good].id).is_none()
            && crate::building_target_cap(rules, building, good)? == 0
        {
            return Ok(0);
        }
        crate::storehouse_good_cap(rules, building, good)?
    } else {
        crate::building_good_cap(rules, building, good)?
    };
    Ok(cap.saturating_sub(building.stock[good]))
}

fn whole(value: &ExactRatio) -> Result<u128, DataError> {
    u128::try_from(value.ceil().to_integer()).map_err(|_| error("amount overflow"))
}

fn building(
    run: &mut Run<'_>,
    home: &mut Home,
    state: &mut EconomyState,
    ways: &mut dyn Ways,
    index: usize,
    limit: u64,
) -> Result<(), DataError> {
    let rules = run.rules;
    let place = &state.places[home.place];
    let walk = |building| {
        supply::walk_purposes(
            rules,
            building,
            place.supply_year,
            &run.prices,
            walked_stock(&place.buildings[index]),
        )
    };
    let mut walked = walk(&place.buildings[index])?;
    // What gives heat is asked for as if the building had no salt pan (CK-697).
    if let Some(bare) = without_pans(rules, &place.buildings[index])? {
        let burns = |item: &supply::Walked| {
            let mut members = item.members.iter();
            members.any(|&(good, _)| unclaimed(&rules.goods[good]))
        };
        walked.retain(|item| !burns(item));
        walked.extend(walk(&bare)?.into_iter().filter(burns));
    }
    let days = u128::from(rules.expedition.opening.target_days);
    for item in walked {
        let mut remaining = item.assignment.shortfall.clone();
        if remaining <= ExactRatio::ZERO {
            continue;
        }
        let annual = item.purpose.target.clone();
        let daily = item
            .purpose
            .daily_use
            .clone()
            .unwrap_or_else(|| &annual / num_bigint::BigInt::from(365));
        // What this purpose itself holds of the goods that spoil within the year, in its own units.
        let mut perishable = ExactRatio::ZERO;
        for (good, contribution) in &item.members {
            let (_, short) = keeping(rules, &state.places[home.place].buildings[index], *good)?;
            if short {
                perishable += (ExactRatio::from(item.assignment.stock[*good])
                    + &item.assignment.pantry[*good])
                    * contribution;
            }
        }
        for (good, contribution) in &item.members {
            if remaining <= ExactRatio::ZERO {
                break;
            }
            let current = &state.places[home.place].buildings[index];
            let (rate, short) = keeping(rules, current, *good)?;
            let allowed =
                spoilage::member_allowance(&remaining, &daily, &perishable, contribution, rate)
                    .ok_or_else(|| error("invalid purpose allowance"))?;
            let wanted = allowed.min(ceiling_room(rules, current, *good)?);
            if wanted == 0 {
                continue;
            }
            let asked = Ask {
                who: Who::Building(index),
                limit,
                good: *good,
                target: whole(&(&annual / contribution))? * days / 365,
                deficit: wanted,
            };
            let accepted = ship(run, home, state, ways, &asked)?;
            let supplied = ExactRatio::from(accepted) * contribution;
            remaining = (remaining - &supplied).max(ExactRatio::ZERO);
            if short {
                perishable += supplied;
            }
        }
    }
    Ok(())
}
