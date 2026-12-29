//! One rational comfort/ticking entitlement per pop and good.
use super::{
    PopHistory,
    draw::{DayDraw, Order},
    error, people,
};
use crate::{DataError, Good, PopType, Rules, church_light::LIGHT, comfort_groups, meal_energy};
use ck_sim::exact_ratio::ExactRatio as Q;

/// The day's use a list of comforts sets for its row `key`, in units of `good`.
fn rate(rules: &Rules, kind: &PopType, key: &str, good: &Good, people: u64) -> Q {
    [
        (
            "niceties",
            kind.niceties_expectation_pm,
            good.niceties_centi,
        ),
        (
            "luxuries",
            kind.luxuries_expectation_pm,
            good.luxuries_centi,
        ),
    ]
    .into_iter()
    .map(|(tier, expectation, value)| {
        let weight = rules
            .comfort_profiles
            .get(&kind.id)
            .and_then(|tiers| tiers.get(tier))
            .and_then(|profile| profile.get(key))
            .copied()
            .unwrap_or(0);
        if value == 0 || expectation == 0 || weight == 0 {
            Q::ZERO
        } else {
            Q::from(people)
                * Q::from_unsigned(
                    u128::from(expectation) * u128::from(weight) * 100,
                    u128::from(value) * 1_000_000,
                )
        }
    })
    .max()
    .unwrap_or(Q::ZERO)
}

pub(in crate::opening_replay) fn consume(
    draw: &mut DayDraw<'_>,
    pop: usize,
    history: &mut PopHistory,
) -> Result<(), DataError> {
    let people = people(draw.place, pop)?;
    let rules = draw.rules;
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == draw.place.pops[pop].kind)
        .ok_or_else(|| error("unknown historical pop type"))?;
    let lists = rules.comfort_profiles.get(&kind.id);
    let listed = lists.into_iter().flat_map(|tiers| tiers.values());
    let classes = rules
        .ticking_rates_million
        .keys()
        .chain(listed.flat_map(|list| comfort_groups::classes(rules, list).map(|(class, _)| class)))
        .filter(|class| !rules.goods.iter().any(|good| good.id == **class))
        .collect::<std::collections::BTreeSet<_>>();
    for &class in &classes {
        let burned = rules
            .ticking_rates_million
            .get(class)
            .and_then(|rates| rates.get(&kind.id))
            .copied()
            .unwrap_or(0);
        let burned = Q::from_unsigned(u128::from(people) * u128::from(burned), 1_000_000);
        // Every member of a listed class is worth the same for a unit of the class (CK-729).
        let wished = rules
            .goods
            .iter()
            .find_map(|good| {
                let supply = good.category_supplied(class, 1);
                (supply > 0).then(|| {
                    rate(rules, kind, class, good, people) * Q::from_unsigned(supply, 1000)
                })
            })
            .unwrap_or(Q::ZERO);
        let order = if wished > Q::ZERO {
            Order::PersonalAccountOwned
        } else {
            Order::Personal
        };
        burn_class(draw, pop, history, class, &burned.max(wished), order)?;
    }
    for (g, good) in rules.goods.iter().enumerate() {
        let comfort = rate(rules, kind, &good.id, good, people);
        let ticking = rules.ticking_rates_million.contains_key(&good.id);
        if !ticking
            && classes
                .iter()
                .any(|class| good.category_supplied(class, 1) > 0)
        {
            // Its class was burned above and keeps its remainder here.
            continue;
        }
        let tick = if ticking && draw.place.pops[pop].stock[g] > 0 {
            let rate = rules
                .ticking_rates_million
                .get(&good.id)
                .and_then(|rates| rates.get(&kind.id))
                .copied()
                .unwrap_or(0);
            Q::from_unsigned(u128::from(people) * u128::from(rate), 1_000_000)
        } else {
            Q::ZERO
        };
        let personal_only = tick > Q::ZERO && tick >= comfort;
        let carry = &mut history.comfort[g];
        *carry += tick.max(comfort);
        if !ticking {
            *carry = (&*carry - Q::from(draw.consumed[pop][g])).max(Q::ZERO);
        }
        let due = u64::try_from(carry.floor().to_integer())
            .map_err(|_| error("historical comfort due exceeds u64"))?;
        *carry -= Q::from(due);
        if due > 0 {
            draw.consume_units(
                pop,
                if personal_only {
                    Order::Personal
                } else {
                    Order::PersonalAccountOwned
                },
                g,
                due,
            )?;
        }
    }
    Ok(())
}

/// Burn a day's amount of a class, as play does: what spoils fastest first, then the order of play at the rules' prices (CK-728). It
/// comes from the home alone, or for a class in the household's list from its account and buildings after the home (CK-729).
fn burn_class(
    draw: &mut DayDraw<'_>,
    pop: usize,
    history: &mut PopHistory,
    class: &str,
    day: &Q,
    order: Order,
) -> Result<(), DataError> {
    let rules = draw.rules;
    let mut members = meal_energy::class_burning_order(rules, class, &draw.prices);
    let Some(anchor) = members.iter().map(|&(g, _)| g).min() else {
        return Ok(());
    };
    members.sort_by_key(|&(g, _)| std::cmp::Reverse(rules.goods[g].spoil_ppm));
    if *day == Q::ZERO {
        history.comfort[anchor] = Q::ZERO;
        return Ok(());
    }
    let sources = draw.sources(pop, order)?;
    let listed = matches!(order, Order::PersonalAccountOwned);
    let holds = |draw: &DayDraw<'_>| {
        sources.iter().any(|&source| {
            members
                .iter()
                .any(|&(g, _)| draw.available(pop, source, g) > 0)
        })
    };
    // A church gives of its month of light only what the home lacks to the near part of its own store (CK-801).
    let near = |draw: &DayDraw<'_>| -> Result<u128, DataError> {
        if !listed || class != LIGHT {
            return Ok(0);
        }
        let groups = comfort_groups::comfort_groups(rules, &draw.place.pops[pop], None, &[])?;
        let Some(group) = comfort_groups::group_of(&groups, anchor) else {
            return Ok(0);
        };
        let near = group.near(rules.comfort_near_pm)?;
        Ok(near.saturating_sub(group.held(draw.place, pop)?))
    };
    if !holds(draw) && (near(draw)? == 0 || !draw.finds_services(pop, &members)?) {
        history.comfort[anchor] = Q::ZERO;
        return Ok(());
    }
    let mut due = &history.comfort[anchor] + day;
    for &source in &sources {
        for &(g, supply) in &members {
            let unit = Q::from_unsigned(supply, 1000);
            let units = u64::try_from((&due / &unit).floor().to_integer())
                .map_err(|_| error("historical class due exceeds u64"))?
                .min(draw.available(pop, source, g));
            if units > 0 {
                draw.consume(pop, source, g, units)?;
                due -= Q::from(units) * unit;
            }
        }
    }
    let short = near(draw)?;
    if short > 0 && draw.finds_services(pop, &members)? {
        let whole = u128::try_from((&due * Q::from(1000_u64)).floor().to_integer())
            .map_err(|_| error("historical class due exceeds u128"))?;
        let light = draw.open_services(pop, &members, whole, short, false)?;
        due -= Q::from_unsigned(light, 1000);
    }
    let left = holds(draw) || (near(draw)? > 0 && draw.finds_services(pop, &members)?);
    history.comfort[anchor] = if left { due } else { Q::ZERO };
    Ok(())
}
