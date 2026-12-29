//! Survival/comfort heat and clothing possession and wear.
use super::{
    PopHistory,
    draw::{DayDraw, Order},
    error,
};
use crate::{DataError, Rules, clothing, fuel};
use ck_sim::exact_ratio::ExactRatio as Q;

fn price_per(rules: &Rules, g: usize, supply: u128) -> Q {
    Q::from_unsigned(u128::from(rules.goods[g].base_price), supply)
}

/// The fuels in the order a home burns them for heat: ordinary ones, then manure, then what is also burned for light (CK-739).
pub(in crate::opening_replay) fn fuel_ranking(rules: &Rules) -> Vec<(usize, u128)> {
    let mut ranking = rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(g, good)| {
            let supply = good.category_supplied("fuel", 1);
            (supply > 0).then_some((g, supply))
        })
        .collect::<Vec<_>>();
    ranking.sort_by(|&(a, sa), &(b, sb)| {
        fuel::heat_group(rules, a)
            .cmp(&fuel::heat_group(rules, b))
            .then_with(|| rules.goods[b].spoil_ppm.cmp(&rules.goods[a].spoil_ppm))
            .then_with(|| price_per(rules, a, sa).cmp(&price_per(rules, b, sb)))
            .then_with(|| a.cmp(&b))
    });
    ranking
}

pub(in crate::opening_replay) fn clothing_ranking(rules: &Rules) -> Vec<(usize, u128)> {
    let mut ranking = rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(g, good)| {
            (good.clothing_person_days > 0)
                .then_some((g, u128::from(good.clothing_person_days) * 10))
        })
        .collect::<Vec<_>>();
    ranking.sort_by(|&(a, sa), &(b, sb)| {
        price_per(rules, a, sa)
            .cmp(&price_per(rules, b, sb))
            .then_with(|| a.cmp(&b))
    });
    ranking
}

/// Open fuel for a home's hearth up to `target`. A group of fuels is taken only when neither the home nor its buildings have one of
/// an earlier group (CK-724, CK-739).
fn open_fuel(
    draw: &mut DayDraw<'_>,
    pop: usize,
    ranking: &[(usize, u128)],
    hearth: &mut u128,
    target: u128,
) -> Result<(), DataError> {
    let rules = draw.rules;
    for group in ranking
        .chunk_by(|&(a, _), &(b, _)| fuel::heat_group(rules, a) == fuel::heat_group(rules, b))
    {
        draw.open_into(pop, Order::Fuel, group, hearth, target)?;
    }
    Ok(())
}

/// Burn a home's fuel for the day's need, and then for comfort out of what it has set aside, as in play (CK-757).
pub(in crate::opening_replay) fn burn(
    draw: &mut DayDraw<'_>,
    pop: usize,
    history: &mut PopHistory,
    degree_hours: u64,
    year_days: u64,
    ranking: &[(usize, u128)],
) -> Result<(), DataError> {
    let survival = fuel::fuel_daily_need_at(draw.rules, &draw.place.pops[pop], degree_hours)?;
    let allowance = fuel::comfort_target(draw.rules, draw.place, &draw.place.pops[pop])?
        / u128::from(year_days);
    let hearth =
        |heat: u128| u64::try_from(heat).map_err(|_| error("historical hearth exceeds u64"));
    let home = &draw.place.pops[pop];
    history.set_aside = fuel::comfort_set_aside(
        draw.rules,
        draw.place,
        home,
        &home.stock,
        hearth(history.hearth)?,
        history.set_aside,
    )?;
    open_fuel(draw, pop, ranking, &mut history.hearth, survival)?;
    if history.hearth < survival {
        // Nothing else is left to burn. A church gives of its month of light while the home is short of its near need (CK-801).
        let home = &draw.place.pops[pop];
        let held = fuel::fuel_holding(draw.rules, &home.stock, hearth(history.hearth)?)?
            .saturating_sub(history.set_aside);
        let near = crate::mul_div_floor(
            fuel::fuel_year_target(draw.rules, draw.place, home)?,
            u128::from(draw.rules.fuel_near_pm),
            1000,
        )
        .ok_or_else(|| error("historical near need overflow"))?;
        let due = survival - history.hearth;
        history.hearth += draw.open_services(pop, ranking, due, near.saturating_sub(held), true)?;
        // Homes come before salt: whoever is still cold opens the firewood of a pan that is partly theirs, for today's fire (CK-836).
        draw.open_firewood(pop, &mut history.hearth, survival)?;
    }
    let used = history.hearth.min(survival);
    history.hearth -= used;
    // What the need took from the home's own store is no longer there for comfort.
    let left = fuel::comfort_holding(
        draw.rules,
        &draw.place.pops[pop].stock,
        hearth(history.hearth)?,
    )?;
    history.set_aside = history.set_aside.min(left);
    if used == survival {
        let comfort = allowance.min(history.set_aside);
        let extra = ranking
            .iter()
            .copied()
            .filter(|&(g, _)| fuel::comfort_heat(&draw.rules.goods[g], 1) > 0)
            .collect::<Vec<_>>();
        draw.open_into(pop, Order::Personal, &extra, &mut history.hearth, comfort)?;
        history.hearth -= comfort;
        history.set_aside -= comfort;
    }
    Ok(())
}

pub(in crate::opening_replay) fn wear(
    draw: &mut DayDraw<'_>,
    pop: usize,
    history: &mut PopHistory,
    ranking: &[(usize, u128)],
) -> Result<(), DataError> {
    let need = u128::from(
        clothing::daily_need(&draw.place.pops[pop].cells)
            .ok_or_else(|| error("invalid historical clothing need"))?,
    );
    if need == 0 {
        return Ok(());
    }
    let mut held = clothing::holding(draw.rules, &draw.place.pops[pop].stock, 0)?
        .checked_add(history.clothing)
        .ok_or_else(|| error("historical clothing holding overflow"))?;
    for accounts in draw
        .place
        .buildings
        .iter()
        .filter_map(|building| building.storehouse_accounts.as_ref())
    {
        held = held
            .checked_add(clothing::holding(draw.rules, &accounts.pops[pop], 0)?)
            .ok_or_else(|| error("historical clothing holdings overflow"))?;
    }
    if held < need * 60 {
        redraw(draw, pop, ranking, held, need * 365)?;
    }
    draw.open_into(pop, Order::Personal, ranking, &mut history.clothing, need)?;
    history.clothing = history.clothing.saturating_sub(need);
    Ok(())
}

fn redraw(
    draw: &mut DayDraw<'_>,
    pop: usize,
    ranking: &[(usize, u128)],
    mut held: u128,
    target: u128,
) -> Result<(), DataError> {
    for source in draw.sources(pop, Order::Owned)? {
        for &(g, supply) in ranking {
            let wanted = (target - held)
                .div_ceil(supply)
                .min(u128::from(draw.available(pop, source, g)));
            let units =
                u64::try_from(wanted).map_err(|_| error("historical clothing redraw overflow"))?;
            let moved = draw.redraw(pop, source, g, units)?;
            held = held
                .checked_add(
                    u128::from(moved)
                        .checked_mul(supply)
                        .ok_or_else(|| error("historical clothing redraw overflow"))?,
                )
                .ok_or_else(|| error("historical clothing redraw overflow"))?;
            if held >= target {
                return Ok(());
            }
        }
    }
    Ok(())
}
