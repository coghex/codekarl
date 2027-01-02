//! The second sharing of a household's budget, among the wishes that somebody can fill (CK-678). What was set aside for a food that
//! nobody sells pays first for the inputs that the household's buildings make it from (CK-789).

use super::{Destination, NEED_TIERS, Want, fund, overflow};
use crate::{DataError, mul_div_floor, supply::StockPlan};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::collections::BTreeMap;

/// A part of an input's worth, with the goods that the work it is ordered for makes.
pub(crate) type InputPart<'a> = (ExactRatio, &'a [usize]);

/// What the second sharing leaves for the day's looks, before any trade. The two do not overlap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct HandedOn {
    /// What is left of the money for each food that nobody sells.
    pub(crate) redirect: BTreeMap<usize, u128>,
    /// What the later steps did not take of the budget less all needs.
    pub(crate) later: u128,
}

/// The rows of which a household can count on fewer units than it asks for, because other uses come first (CK-872, CK-874).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fewer {
    /// The units that it can count on, by the rows' places in the list.
    pub(crate) units: BTreeMap<usize, u128>,
    /// What the first sharing gave the other units of each food.
    pub(crate) unsold: BTreeMap<usize, u128>,
}

/// What an input takes of the money for a food.
struct Draw {
    food: usize,
    due: ExactRatio,
}

/// The worth of a building's order of a good, divided among the recipes it is ordered for as the plan's units are. `of_class` gives
/// the units of the row that are for a class whose order was split by what is on offer (CK-802). What the plan orders for anything
/// else is left out.
pub(crate) fn input_parts<'a>(
    plan: &'a StockPlan,
    good: usize,
    row: &Want,
    of_class: Option<u128>,
) -> Vec<InputPart<'a>> {
    let choice = plan.choices.iter().find_map(|choice| {
        let mut members = choice.members.iter();
        let member = members.find(|member| member.good == good)?;
        Some((member.wanted, &member.makes))
    });
    let ordered = plan.wants[good];
    let wanted = choice.map_or(0, |(wanted, _)| wanted);
    let share = |units: u128, all: u128| {
        if all == 0 {
            ExactRatio::ZERO
        } else {
            ExactRatio::from_unsigned(units, all)
        }
    };
    let of_class = match of_class {
        Some(units) => share(units, row.units),
        None => share(wanted.into(), ordered.into()),
    };
    let worth = ExactRatio::from(row.value);
    let rest = &worth * (ExactRatio::ONE - &of_class);
    let mut parts = Vec::new();
    for lot in plan.lots.iter().filter(|lot| lot.good == good) {
        let part = &rest * share(lot.units.into(), u128::from(ordered - wanted));
        parts.push((part, lot.makes.as_slice()));
    }
    if let Some((_, makes)) = choice {
        parts.push((worth * of_class, makes.as_slice()));
    }
    parts.retain(|(part, makes)| !part.is_zero() && !makes.is_empty());
    parts
}

/// Shares out the budget again among the wishes that somebody can fill (CK-678). A wish that nobody can fill keeps what `fund` gave
/// it, and what later steps get is only what all needs, also those nobody can fill, leave over. A list as `fund` left it stays if
/// all of it is on offer. One with a `changed` order is shared out in any case.
///
/// Of a row in `fewer` only the units that the household can count on are paid for, and the row keeps its whole wish. The parts of such
/// an input are those of the units it can count on. The other units of a food are food that nobody sells.
///
/// `inputs` are the rows that the money for foods nobody sells may pay for, in the order of the list, with their parts (CK-789).
pub(crate) fn fund_again(
    rows: &mut [Want],
    budget: u128,
    changed: bool,
    fewer: &Fewer,
    inputs: &[(usize, Vec<InputPart<'_>>)],
    on_offer: impl Fn(Destination) -> bool,
) -> Result<HandedOn, DataError> {
    let needs = rows
        .iter()
        .filter(|row| row.tier < NEED_TIERS)
        .try_fold(0_u128, |sum, row| sum.checked_add(row.value))
        .ok_or_else(overflow)?;
    let later = budget.saturating_sub(needs);
    let mut wishes = Vec::with_capacity(fewer.units.len());
    for (&at, &units) in &fewer.units {
        wishes.push((at, rows[at].units, rows[at].value));
        rows[at] = up_to(&rows[at], units)?;
    }
    let unsold = (changed || !fewer.units.is_empty()).then_some(&fewer.unsold);
    let handed_on = share_again(rows, (budget, later), unsold, inputs, on_offer)?;
    for (at, units, value) in wishes {
        (rows[at].units, rows[at].value) = (units, value);
    }
    Ok(handed_on)
}

/// A wish for no more than this many of its units, at what they are worth.
pub(crate) fn up_to(row: &Want, units: u128) -> Result<Want, DataError> {
    let units = units.min(row.units);
    let value = mul_div_floor(row.value, units, row.units.max(1)).ok_or_else(overflow)?;
    Ok(Want {
        units,
        value,
        ..*row
    })
}

/// The same with the rows cut to what can be counted on. `later` is what all needs leave of the budget. `unsold` has the money for the
/// units of foods that were cut, if anything changed.
fn share_again(
    rows: &mut [Want],
    (budget, mut later): (u128, u128),
    unsold: Option<&BTreeMap<usize, u128>>,
    inputs: &[(usize, Vec<InputPart<'_>>)],
    on_offer: impl Fn(Destination) -> bool,
) -> Result<HandedOn, DataError> {
    let offered: Vec<bool> = rows.iter().map(|row| on_offer(row.destination)).collect();
    let mut money = BTreeMap::new();
    if unsold.is_some() || offered.contains(&false) {
        money = unsold_food(rows, &offered)?;
        for (&food, &more) in unsold.into_iter().flatten() {
            let sum = money.entry(food).or_default();
            *sum = sum.checked_add(more).ok_or_else(overflow)?;
        }
        let draws = draw(&money, inputs);
        share(rows, &offered, NEED_TIERS..usize::MAX, later, &draws)?;
        let mut paid = 0_u128;
        for (row, draws) in draws {
            let award = rows[row].funded_value;
            let from_foods = pay(&mut rows[row], &draws, award, &mut money)?;
            paid = paid.checked_add(from_foods).ok_or_else(overflow)?;
            // What the later steps gave the row is no part of what the foods paid.
            later = later.checked_add(from_foods).ok_or_else(overflow)?;
        }
        let left = budget.checked_sub(paid).ok_or_else(overflow)?;
        share(rows, &offered, 0..NEED_TIERS, left, &[])?;
    }
    for (row, _) in rows.iter().zip(&offered).filter(|(_, offered)| **offered) {
        if row.tier >= NEED_TIERS {
            later = later.saturating_sub(row.funded_value);
        }
    }
    Ok(HandedOn {
        redirect: money,
        later,
    })
}

/// Shares out `money` among the rows of these steps that are on offer, each at its worth less what the foods are to pay of it.
fn share(
    rows: &mut [Want],
    offered: &[bool],
    tiers: std::ops::Range<usize>,
    money: u128,
    draws: &[(usize, Vec<Draw>)],
) -> Result<(), DataError> {
    let chosen: Vec<usize> = (0..rows.len())
        .filter(|&index| offered[index] && tiers.contains(&rows[index].tier))
        .collect();
    let mut wishes = Vec::with_capacity(chosen.len());
    for &index in &chosen {
        let mut value = rows[index].value;
        if let Some((_, draws)) = draws.iter().find(|(row, _)| *row == index) {
            let owed: ExactRatio = draws.iter().map(|draw| &draw.due).sum();
            value -= whole(&owed)?;
        }
        wishes.push(Want {
            value,
            funded: 0,
            funded_value: 0,
            ..rows[index]
        });
    }
    fund(&mut wishes, money)?;
    for (index, wish) in chosen.into_iter().zip(wishes) {
        rows[index].funded = wish.funded;
        rows[index].funded_value = wish.funded_value;
    }
    Ok(())
}

/// What the first sharing gave the needs of each food that nobody sells.
fn unsold_food(rows: &[Want], offered: &[bool]) -> Result<BTreeMap<usize, u128>, DataError> {
    let mut money = BTreeMap::<usize, u128>::new();
    for (row, _) in rows.iter().zip(offered).filter(|(_, offered)| !**offered) {
        if row.tier < NEED_TIERS
            && let Destination::Household(good) | Destination::Mend { good, .. } = row.destination
        {
            let sum = money.entry(good).or_default();
            *sum = sum.checked_add(row.funded_value).ok_or_else(overflow)?;
        }
    }
    Ok(money)
}

/// What each input takes of that money, one part after another, each from the foods its work makes and for its own worth.
fn draw(
    money: &BTreeMap<usize, u128>,
    inputs: &[(usize, Vec<InputPart<'_>>)],
) -> Vec<(usize, Vec<Draw>)> {
    let mut left: BTreeMap<usize, ExactRatio> = money
        .iter()
        .filter(|(_, money)| **money > 0)
        .map(|(&food, &money)| (food, money.into()))
        .collect();
    let mut found = Vec::new();
    for (row, parts) in inputs {
        let mut draws = Vec::new();
        for (part, makes) in parts {
            let mut lacks = part.clone();
            for food in *makes {
                let Some(left) = left.get_mut(food) else {
                    continue;
                };
                let due = lacks.clone().min(left.clone());
                if due.is_zero() {
                    continue;
                }
                *left -= &due;
                lacks -= &due;
                draws.push(Draw { food: *food, due });
            }
        }
        if !draws.is_empty() {
            found.push((*row, draws));
        }
    }
    found
}

/// Funds an input for the whole units that its draws and its step's `award` buy, and takes from the foods' `money` what they pay of
/// it. The draws pay first, in their order, and the award only what is then missing. Returns what the foods paid.
fn pay(
    row: &mut Want,
    draws: &[Draw],
    award: u128,
    money: &mut BTreeMap<usize, u128>,
) -> Result<u128, DataError> {
    let owed: ExactRatio = draws.iter().map(|draw| &draw.due).sum();
    let means = whole(&owed)?.checked_add(award).ok_or_else(overflow)?;
    let units = mul_div_floor(row.units, means, row.value).ok_or_else(overflow)?;
    let mut units = units.min(row.units);
    loop {
        let cost = mul_div_floor(row.value, units, row.units).ok_or_else(overflow)?;
        let (paid, sum) = whole_draws(draws, cost, money)?;
        // Rounding may leave a food a thousandth short of its draws. Then a unit less is funded.
        if cost - sum <= award {
            for (draw, paid) in draws.iter().zip(paid) {
                *money.entry(draw.food).or_default() -= paid;
            }
            row.funded = units;
            row.funded_value = cost;
            return Ok(sum);
        }
        units -= 1;
    }
}

/// What each draw pays of `cost` in whole numbers, and the sum: the whole number at or below its due, and then one more each in
/// their order until the whole of the dues is paid. No food pays more than the `money` it has.
fn whole_draws(
    draws: &[Draw],
    cost: u128,
    money: &BTreeMap<usize, u128>,
) -> Result<(Vec<u128>, u128), DataError> {
    let mut open = ExactRatio::from(cost);
    let mut dues = ExactRatio::ZERO;
    let mut paid = Vec::with_capacity(draws.len());
    let mut left = money.clone();
    for draw in draws {
        let due = draw.due.clone().min(open.clone());
        open -= &due;
        dues += &due;
        let food = left.entry(draw.food).or_default();
        let floor = whole(&due)?.min(*food);
        *food -= floor;
        paid.push(floor);
    }
    let mut sum = paid.iter().sum::<u128>();
    let dues = whole(&dues)?;
    for (draw, paid) in draws.iter().zip(&mut paid) {
        let food = left.entry(draw.food).or_default();
        if sum < dues && *food > 0 {
            *food -= 1;
            *paid += 1;
            sum += 1;
        }
    }
    Ok((paid, sum))
}

/// The whole number at or below `amount`.
fn whole(amount: &ExactRatio) -> Result<u128, DataError> {
    let floor: BigInt = amount.floor().to_integer();
    u128::try_from(floor).map_err(|_| overflow())
}
