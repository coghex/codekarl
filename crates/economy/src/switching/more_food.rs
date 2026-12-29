//! What more food is worth where people are hungry (CK-781). The rest of the place eats first, and the food of new levels, or of
//! the levels given up, is worth its price as far as it finds room beside that.

use super::{Counted, Eaters, Fraction, Rules, Wanted, less};
use crate::opening_level_selection::{FoodYear, Room};

/// What a side of a move makes in one way: a yearly output, and what of it is made without the side's levels.
pub(super) struct Making<'a> {
    pub(super) with: &'a [Fraction],
    pub(super) without: Option<&'a [Fraction]>,
    /// What of each of the two is cut from carcasses. It is paid for whether ordered or not (CK-783).
    pub(super) cut: Option<(&'a [Fraction], &'a [Fraction])>,
}

/// How the wants take a side's food of one kind, in kcal.
#[derive(Clone, Default)]
pub(super) struct Asked {
    /// Eaten fresh within its orders in each month.
    pub(super) fresh: [u128; 12],
    /// Ordered by the year, or cut from carcasses and so paid for already.
    pub(super) ordered: u128,
    /// Counted by no want at all.
    pub(super) past: u128,
}

impl Asked {
    /// The part of a side's `food` that the orders count, and the part past them. Food that work wants is in neither. What is
    /// told by the year alone is spread over the months in which the rest of the food comes.
    fn split(&self, food: &FoodYear) -> (FoodYear, FoodYear) {
        let mut ordered = [0; 13];
        for ((ordered, kcal), fresh) in ordered.iter_mut().zip(food).zip(&self.fresh) {
            *ordered = (*kcal).min(*fresh);
        }
        let left: FoodYear = std::array::from_fn(|at| food[at] - ordered[at]);
        let all = left.iter().sum::<u128>();
        if all == 0 {
            return (ordered, left);
        }
        // A side has whole units, so its last part of one is missing from the food past its orders and never from them.
        let by_year = self.ordered.min(all);
        let past = self.past.min(all - by_year);
        for (ordered, left) in ordered.iter_mut().zip(&left) {
            *ordered += left * by_year / all;
        }
        (ordered, left.map(|kcal| kcal * past / all))
    }
}

/// What the people of a place eat of a year's food, by the foods of its [`Eaters`].
pub(super) struct Meals {
    /// The units of each food.
    pub(super) units: Vec<u128>,
    pub(super) eaten: Vec<FoodYear>,
}

impl Meals {
    pub(super) fn kcal(&self) -> u128 {
        self.eaten.iter().flatten().sum()
    }
}

impl Eaters {
    /// The kcal of each food past its orders that a side adds to what the people eat of the `rest`, when the place has `end`
    /// units of each food with that side.
    pub(super) fn more(&self, rest: &Meals, end: &[u128], asked: &[Asked]) -> Vec<u128> {
        let mut room = Room::new(&self.foods, self.need);
        let mut used_up = 0;
        let mut sides = Vec::with_capacity(self.foods.len());
        for (at, food) in self.foods.iter().enumerate() {
            let before = food.year(rest.units[at]);
            let after = food.year(end[at]);
            let eaten = &rest.eaten[at];
            let stays = std::array::from_fn(|slot| eaten[slot].min(after[slot]));
            room.eat(at, &stays);
            used_up += eaten.iter().sum::<u128>() - stays.iter().sum::<u128>();
            let side = std::array::from_fn(|slot| after[slot].saturating_sub(before[slot]));
            sides.push(asked[at].split(&side));
        }
        for (at, (ordered, _)) in sides.iter().enumerate() {
            room.eat(at, ordered);
        }
        let mut more = sides
            .iter()
            .enumerate()
            .map(|(at, (_, past))| room.eat(at, past).iter().sum::<u128>())
            .collect::<Vec<_>>();
        for kcal in more.iter_mut().rev() {
            let off = used_up.min(*kcal);
            *kcal -= off;
            used_up -= off;
        }
        more
    }

    /// The worth of a side's food past its orders: every kcal that it adds to what the people eat of the `rest`, at its price.
    pub(super) fn worth_of_more(
        &self,
        rules: &Rules,
        rest: &Meals,
        end: &[u128],
        makes: &[Making<'_>],
        want: &Wanted,
        prices: &[u64],
    ) -> Fraction {
        let asked = self.asked(rules, makes, want);
        self.foods
            .iter()
            .zip(self.more(rest, end, &asked))
            .filter(|(_, kcal)| *kcal > 0)
            .fold(Fraction::default(), |worth, (food, kcal)| {
                let price = u128::from(prices[food.good]);
                worth.add(&Fraction::ratio(kcal * price, food.kcal))
            })
    }

    fn asked(&self, rules: &Rules, makes: &[Making<'_>], want: &Wanted) -> Vec<Asked> {
        let mut asked = vec![Asked::default(); self.foods.len()];
        let nothing = Counted::default();
        for making in makes {
            let with = want.counted(rules, making.with);
            let without = making.without.map(|made| want.counted(rules, made));
            let made = making.without.map(|without| less(making.with, without));
            let made = made.as_deref().unwrap_or(making.with);
            for (asked, food) in asked.iter_mut().zip(&self.foods) {
                if !made[food.good].positive() {
                    continue;
                }
                let kcal = |units: &Fraction, each: u128| {
                    units
                        .mul(&Fraction::integer(each))
                        .whole()
                        .unwrap_or(u128::MAX)
                };
                let with = &with[food.good];
                let without = without.as_ref().map_or(&nothing, |all| &all[food.good]);
                for ((total, with), without) in
                    asked.fresh.iter_mut().zip(&with.eaten).zip(&without.eaten)
                {
                    *total += kcal(&with.saturating_sub(without), 1);
                }
                asked.ordered += kcal(&with.own.saturating_sub(&without.own), food.kcal);
                let counted = with.units.saturating_sub(&without.units);
                let past = made[food.good].saturating_sub(&counted);
                // Meat past the orders has its price already, so it only takes up room.
                let paid = making.cut.map_or_else(Fraction::default, |(cut, rest)| {
                    let beyond = |cut: &[Fraction], counted: &Counted| {
                        cut[food.good].saturating_sub(&counted.units)
                    };
                    beyond(cut, with)
                        .saturating_sub(&beyond(rest, without))
                        .min(&past)
                });
                asked.ordered += kcal(&paid, food.kcal);
                asked.past += kcal(&past.saturating_sub(&paid), food.kcal);
            }
        }
        asked
    }
}
