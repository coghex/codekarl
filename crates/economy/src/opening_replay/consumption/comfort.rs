//! One rational comfort/ticking entitlement per pop and good.
use super::{
    PopHistory,
    draw::{DayDraw, Order},
    error, people,
};
use crate::{DataError, Good, PopType, Rules};
use ck_sim::exact_ratio::ExactRatio as Q;

fn rate(rules: &Rules, kind: &PopType, good: &Good, people: u64) -> Q {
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
            .and_then(|profile| profile.get(&good.id))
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
    for (g, good) in rules.goods.iter().enumerate() {
        let comfort = rate(rules, kind, good, people);
        let ticking = rules.ticking_rates_million.contains_key(&good.id);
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
