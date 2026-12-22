//! Exact food pantry opening/eating and daily household salt.
use super::{
    FoodBucket, PopHistory, add_kcal, daily_kcal,
    draw::{DayDraw, Order},
    error, people,
};
use crate::{DataError, Rules, spoilage};

pub(in crate::opening_replay) fn ranking(rules: &Rules) -> Vec<usize> {
    let mut goods = rules
        .goods
        .iter()
        .enumerate()
        .filter_map(|(g, good)| (good.kcal > 0).then_some(g))
        .collect::<Vec<_>>();
    goods.sort_by_key(|&g| (std::cmp::Reverse(rules.goods[g].spoil_ppm), g));
    goods
}

fn eat(bucket: &mut FoodBucket, remaining: &mut u64) -> Result<u64, DataError> {
    let used = bucket.kcal.min(*remaining);
    let age = spoilage::moved_remainder(bucket.kcal, bucket.age, used)
        .ok_or_else(|| error("invalid historical food age"))?;
    bucket.kcal -= used;
    bucket.age -= age;
    *remaining -= used;
    Ok(used)
}

pub(in crate::opening_replay) fn food(
    draw: &mut DayDraw<'_>,
    pop: usize,
    history: &mut PopHistory,
    ranking: &[usize],
    mut need: u64,
) -> Result<(), DataError> {
    for &g in ranking {
        if need == 0 {
            return Ok(());
        }
        let used = eat(&mut history.food[g], &mut need)?;
        add_kcal(&mut draw.ledger.food_consumed_kcal[g], u128::from(used))?;
    }
    if need == 0 {
        return Ok(());
    }
    for source in draw.sources(pop, Order::Food)? {
        for &g in ranking {
            let mut available = draw.available(pop, source, g);
            let kcal = draw.rules.goods[g].kcal;
            let bucket = &mut history.food[g];
            while available > 0 && need > 0 {
                let age = draw.consume(pop, source, g, 1)?;
                let (_, after) =
                    spoilage::transfer_remainders((1, age), (bucket.kcal, bucket.age), 1, kcal)
                        .ok_or_else(|| error("invalid historical food pantry opening"))?;
                bucket.age = after;
                bucket.kcal = bucket
                    .kcal
                    .checked_add(kcal)
                    .ok_or_else(|| error("historical food pantry overflow"))?;
                add_kcal(&mut draw.ledger.opened_food_kcal[g], u128::from(kcal))?;
                let used = eat(bucket, &mut need)?;
                add_kcal(&mut draw.ledger.food_consumed_kcal[g], u128::from(used))?;
                available -= 1;
            }
            if need == 0 {
                return Ok(());
            }
        }
    }
    Ok(())
}

pub(in crate::opening_replay) fn salt(
    draw: &mut DayDraw<'_>,
    pop: usize,
    history: &mut PopHistory,
) -> Result<(), DataError> {
    let need = u128::from(people(draw.place, pop)?) * 25;
    if let Some(g) = draw
        .rules
        .goods
        .iter()
        .position(|good| good.id == "sea_salt")
    {
        draw.open_into(
            pop,
            Order::PersonalAccountOwned,
            &[(g, 1000)],
            &mut history.salt,
            need,
        )?;
    }
    history.salt = history.salt.saturating_sub(need);
    Ok(())
}

pub(in crate::opening_replay) fn eat_and_salt(
    draw: &mut DayDraw<'_>,
    pop: usize,
    history: &mut PopHistory,
    ranking: &[usize],
) -> Result<(), DataError> {
    let need = daily_kcal(draw.rules, draw.place, pop)?;
    food(draw, pop, history, ranking, need)?;
    salt(draw, pop, history)
}
