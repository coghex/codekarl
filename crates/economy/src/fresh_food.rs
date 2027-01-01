//! Fresh food that levels give by the year, counted in the month it comes (CK-776 slice 4).

use std::{collections::BTreeMap, sync::Arc};

use crate::{DataError, PlaceState, Rules, fractions::Fraction, missing_data};
use crate::{
    pop_diets::{PopDiet, YearNeeds},
    start_formulas::{KEEPS_DAYS, MONTH_DAYS, YEAR_DAYS, fresh_goods, from_herds, month_part},
};

/// Fresh food that a level gives by the year.
struct FreshGood {
    /// The room of its diet entry, if it has one.
    room: Option<usize>,
    kcal: Fraction,
    /// The part of a year's units that comes in each month.
    parts: [Fraction; 12],
}

/// What the households can eat of fresh food in each month, in kcal.
#[derive(Clone, Default)]
pub struct FreshWants {
    /// The fresh goods, by good index. They have no yearly food order.
    goods: Arc<Vec<Option<FreshGood>>>,
    /// What is left of each diet entry's months.
    rooms: Vec<[Fraction; 12]>,
}

fn months(year: u128) -> [Fraction; 12] {
    MONTH_DAYS.map(|days| Fraction::ratio(year * u128::from(days), YEAR_DAYS))
}

fn take(from: &mut Fraction, amount: &Fraction) -> Fraction {
    let taken = amount.min(from);
    *from = from.saturating_sub(&taken);
    taken
}

impl FreshWants {
    /// Take what is eaten of a year's `quantity` of `good` in the months it comes, and return those units and their kcal by the
    /// month.
    pub(crate) fn eat(&mut self, good: usize, quantity: &Fraction) -> (Fraction, [Fraction; 12]) {
        let mut months = <[Fraction; 12]>::default();
        let goods = Arc::clone(&self.goods);
        let Some(Some(fresh)) = goods.get(good) else {
            return (Fraction::default(), months);
        };
        let Some(room) = fresh.room else {
            return (Fraction::default(), months);
        };
        let kcal = quantity.mul(&fresh.kcal);
        let mut eaten = Fraction::default();
        let rooms = self.rooms[room].iter_mut().zip(&fresh.parts);
        for (month, (left, part)) in months.iter_mut().zip(rooms) {
            *month = take(left, &kcal.mul(part));
            eaten = eaten.add(month);
        }
        (eaten.div(&fresh.kcal), months)
    }
}

/// The fresh goods that levels give by the year, and the diet entry of each room. What herds and recipes give is counted by the
/// year.
fn fresh_by_good(rules: &Rules) -> Result<(Vec<Option<FreshGood>>, Vec<String>), DataError> {
    let (rooms, entries) = fresh_goods(rules)?;
    let mut goods = Vec::with_capacity(rules.goods.len());
    for (index, good) in rules.goods.iter().enumerate() {
        let keeps = crate::spoilage::keep_days(good.spoil_ppm)
            .ok_or_else(|| missing_data(format!("goods.{}.spoil_ppm", good.id), "invalid rate"))?;
        let by_levels = rules
            .buildings
            .iter()
            .flat_map(|building| &building.methods)
            .any(|method| {
                method.annual_output.contains_key(&good.id)
                    || method.byproducts.contains_key(&good.id)
            });
        if good.kcal == 0
            || keeps.is_none_or(|days| days >= KEEPS_DAYS)
            || !by_levels
            || from_herds(rules, &good.id)
        {
            goods.push(None);
            continue;
        }
        let room = rooms.iter().find(|(fresh, _)| *fresh == index);
        goods.push(Some(FreshGood {
            room: room.map(|(_, room)| *room),
            kcal: Fraction::integer(u128::from(good.kcal)),
            parts: std::array::from_fn(|month| {
                let (part, whole) = month_part(rules, &good.id, month);
                Fraction::ratio(part, whole)
            }),
        }));
    }
    Ok((goods, entries))
}

/// What the households order for a year of each good, and what they can eat of fresh food by the month, in a place whose levels
/// and herds make `produced` a year as it stands.
///
/// With a latitude, a pop whose body is short of a nutrient first buys what mends it (CK-799). Without one it orders by its diet alone.
///
/// The fresh food of a diet entry is eaten first, in its months. The goods of the entry that keep are ordered for the rest.
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
pub fn household_wants(
    rules: &Rules,
    place: &PlaceState,
    produced: &[Fraction],
    latitude_e4: Option<i32>,
) -> Result<(Vec<u128>, FreshWants), DataError> {
    let (goods, entries) = fresh_by_good(rules)?;
    let needs = match latitude_e4 {
        Some(latitude) => YearNeeds::of(rules, place, latitude)?,
        None => None,
    };
    let diets = (0..place.pops.len())
        .map(|pop| PopDiet::new(rules, place, pop, needs.as_ref()))
        .collect::<Result<Vec<_>, _>>()?;
    let years = entries
        .iter()
        .map(|entry| diets.iter().map(|diet| diet.kcal_of(entry)).sum::<u128>())
        .collect::<Vec<_>>();
    let fresh = FreshWants {
        goods: Arc::new(goods),
        rooms: years.iter().map(|year| months(*year)).collect(),
    };
    let mut standing = fresh.clone();
    for (good, units) in produced.iter().enumerate() {
        if units.positive() {
            standing.eat(good, units);
        }
    }
    let mut left = BTreeMap::new();
    for ((entry, year), rooms) in entries.iter().zip(&years).zip(&standing.rooms) {
        let kcal = rooms
            .iter()
            .fold(Fraction::default(), |sum, month| sum.add(month));
        left.insert(entry.as_str(), (kcal, *year));
    }
    let mut orders = vec![0_u128; rules.goods.len()];
    for (pop, diet) in place.pops.iter().zip(&diets) {
        let wanted = diet.orders(rules, pop, &left, |good| fresh.goods[good].is_some())?;
        for (total, units) in orders.iter_mut().zip(wanted) {
            *total += units;
        }
    }
    Ok((orders, fresh))
}
