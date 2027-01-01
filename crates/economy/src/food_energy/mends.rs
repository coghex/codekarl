//! What a home whose body is short of a nutrient buys before the rest of its diet (CK-799): the food that mends it, the cheapest mend
//! first.
//!
//! Nothing here knows a market. The caller brings the plan, what is counted towards it, and what the home may buy.

use super::{
    meals_and_nutrients::five_covers,
    plate::{Foods, Needs},
    rules_and_ledgers::FULL_STORE,
};
use crate::{Good, food_energy::NutrientStatus, spoilage};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::cmp::Ordering;

#[cfg(test)]
#[path = "mends_tests.rs"]
mod tests;

/// The body's stores: vitamin C, vitamin A, iron, iodine, and the one that vitamin D and calcium fill together.
const STORES: usize = 5;
const FIFTH: usize = 4;
const VITAMIN_D: usize = 4;
const CALCIUM: usize = 5;
const MILLION: u128 = 1_000_000;

/// A home's food plan, and what it may buy for it.
#[derive(Clone, Copy)]
pub(crate) struct Plan<'a> {
    pub(crate) goods: &'a [Good],
    pub(crate) foods: &'a Foods,
    /// The needs of one day, with the sun of the place and month.
    pub(crate) needs: Needs,
    /// The calories burned in that day.
    pub(crate) burn: u64,
    /// The calories of the plan.
    pub(crate) kcal: u128,
    /// Which of the body's stores are below full.
    pub(crate) short: [bool; STORES],
    /// The calories of each good that the home counts on.
    pub(crate) counted: &'a [u128],
    /// The most units of each good that it may still take. None of what its culture does not know or its place does not have.
    pub(crate) room: &'a [u128],
    pub(crate) prices: &'a [u64],
}

/// Which of a body's stores are below full.
pub(crate) fn short_of(body: &NutrientStatus) -> [bool; STORES] {
    std::array::from_fn(|store| body.millionths(store) < i64::from(FULL_STORE))
}

/// Units of a food that the home buys before the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mend {
    /// The food.
    pub(crate) good: usize,
    /// How many.
    pub(crate) units: u128,
    /// Its place in the order. Foods that mend equally for their price have the same.
    pub(crate) rank: usize,
}

impl Mend {
    /// The good that mends, for the tests of the crates above.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn good(&self) -> usize {
        self.good
    }
}

/// One food in the complete rule 4d order, with its tie rank from gain per price.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RankedFood {
    pub(crate) good: usize,
    pub(crate) rank: usize,
}

/// A helping, before the order is made.
struct Helping {
    good: usize,
    units: u128,
    worth: ExactRatio,
    /// What it mends for its price. None if it costs nothing, which is the most.
    for_price: Option<ExactRatio>,
    kcal: u128,
}

/// The food counted towards the plan, in calories by good, and its nutrients.
struct Held {
    kcal: Vec<u128>,
    amounts: Amounts,
}

/// What a home holds of one food, which more of it joins as one lot, and the nutrients of all its other food.
struct Lot {
    others: Amounts,
    kcal: u128,
    units: u128,
    /// Half the days that it has to keep. None if it keeps.
    half: Option<u64>,
}

/// Amounts of the six nutrients, in the foods' parts.
type Amounts = [u128; 6];

/// The least of each nutrient that fills its need, vitamin D with the sun's part. None where no number does.
type Enough = [Option<u128>; 6];

/// Plan-invariant values hoisted once per [`Plan::mends_inner`] or [`Plan::mends_on_offer`] call.
struct PlanCache {
    days: ExactRatio,
    sun: ExactRatio,
    needs: [u128; 6],
}

impl Plan<'_> {
    /// What the home buys first, in the order in which it buys. Empty if nothing is lacking.
    pub(crate) fn mends(&self) -> Option<Vec<Mend>> {
        self.mends_inner(false).map(|(mends, _)| mends)
    }

    /// What the home buys first together with the complete rule 4d ranking, including foods passed
    /// over after earlier ones fill the need and preserving equal-price ranks (CK-834).
    pub(crate) fn mends_and_ranking(&self) -> Option<(Vec<Mend>, Vec<RankedFood>)> {
        self.mends_inner(true)
    }

    fn mends_inner(&self, keep_ranking: bool) -> Option<(Vec<Mend>, Vec<RankedFood>)> {
        let Some((mut held, enough, mut covers, lacking, cache)) = self.initial_state()? else {
            return Some((Vec::new(), Vec::new()));
        };
        let mut helpings = Vec::new();
        for good in 0..self.goods.len() {
            if let Some((units, worth)) =
                self.helping_cached(&held, &covers, &enough, lacking, good, self.kcal, &cache)?
            {
                let price = units.checked_mul(self.prices[good].into())?;
                helpings.push(Helping {
                    good,
                    units,
                    for_price: (price > 0)
                        .then(|| worth.clone() * ExactRatio::from_unsigned(1, price)),
                    worth,
                    kcal: units.checked_mul(self.goods[good].kcal.into())?,
                });
            }
        }
        helpings.sort_by(|a, b| {
            for_price(a, b)
                .then_with(|| for_calories(a, b))
                .then(a.good.cmp(&b.good))
        });
        let mut ranking = Vec::with_capacity(if keep_ranking { helpings.len() } else { 0 });
        let mut rank = 0;
        let mut buys = Vec::new();
        let mut left = self.kcal;
        let mut filled = false;
        for (index, helping) in helpings.iter().enumerate() {
            if index > 0 && for_price(&helpings[index - 1], helping) != Ordering::Equal {
                rank += 1;
            }
            if keep_ranking {
                ranking.push(RankedFood {
                    good: helping.good,
                    rank,
                });
            }
            if filled {
                continue;
            }
            let good = helping.good;
            // Nothing is bought before the first, so it stands as it was reckoned.
            let units = if index == 0 {
                helping.units
            } else {
                match self.helping_cached(&held, &covers, &enough, lacking, good, left, &cache)? {
                    Some((units, _)) => units,
                    None => continue,
                }
            };
            let kcal = units.checked_mul(self.goods[good].kcal.into())?;
            held.amounts = self.with(&self.lot(&held, good)?, good, units)?;
            held.kcal[good] += kcal;
            left -= kcal;
            covers = covers_cached(&held.amounts, self.short, &cache);
            buys.push(Mend { good, units, rank });
            filled = !covers
                .iter()
                .enumerate()
                .any(|(store, cover)| lacking[store] && *cover < ExactRatio::ONE);
            if filled && !keep_ranking {
                break;
            }
        }
        Some((buys, ranking))
    }

    /// Walks the existing rule 4d `ranking` once from the original holdings, bounding each food by
    /// what is on offer at the live exchange (CK-834).
    pub(crate) fn mends_on_offer(
        &self,
        ranking: &[RankedFood],
        offered: &[u128],
    ) -> Option<Vec<Mend>> {
        if ranking.is_empty() {
            return Some(Vec::new());
        }
        let Some((mut held, enough, mut covers, lacking, cache)) = self.initial_state()? else {
            return Some(Vec::new());
        };
        let mut buys = Vec::new();
        let mut left = self.kcal;
        for &RankedFood { good, rank } in ranking {
            if !covers
                .iter()
                .enumerate()
                .any(|(store, cover)| lacking[store] && *cover < ExactRatio::ONE)
            {
                break;
            }
            if offered[good] == 0 {
                continue;
            }
            let Some((units, _)) = self.helping_with_limit(
                &held,
                &covers,
                &enough,
                lacking,
                good,
                left,
                Some(offered[good]),
                &cache,
            )?
            else {
                continue;
            };
            let kcal = units.checked_mul(self.goods[good].kcal.into())?;
            held.amounts = self.with(&self.lot(&held, good)?, good, units)?;
            held.kcal[good] += kcal;
            left -= kcal;
            covers = covers_cached(&held.amounts, self.short, &cache);
            buys.push(Mend { good, units, rank });
        }
        Some(buys)
    }

    #[expect(
        clippy::type_complexity,
        reason = "Returns initial held state, target totals, coverages, missing-nutrient flags, and hoisted plan constants."
    )]
    fn initial_state(
        &self,
    ) -> Option<
        Option<(
            Held,
            Enough,
            [ExactRatio; STORES],
            [bool; STORES],
            PlanCache,
        )>,
    > {
        if self.burn == 0 || self.kcal == 0 || !self.short.contains(&true) {
            return Some(None);
        }
        let cache = self.build_cache()?;
        let held = Held {
            amounts: self.amounts(self.counted)?,
            kcal: self.counted.to_vec(),
        };
        let enough = self.enough_cached(&cache.needs);
        let covers = covers_cached(&held.amounts, self.short, &cache);
        let mut lacking = [false; STORES];
        for (store, lacks) in lacking.iter_mut().enumerate() {
            *lacks = self.short[store] && covers[store] < ExactRatio::ONE;
        }
        if !lacking.contains(&true) {
            return Some(None);
        }
        Some(Some((held, enough, covers, lacking, cache)))
    }

    /// The fewest units of a food that bring all that the home lacks and the food has to the plan's need, or all that the home may take
    /// where no number does, and what they add to the plan's ratios. None if they add nothing.
    #[cfg(test)]
    #[expect(
        clippy::option_option,
        reason = "The outer option is failed arithmetic; the inner one is a food that mends nothing."
    )]
    fn helping(
        &self,
        held: &Held,
        covers: &[ExactRatio; STORES],
        enough: &Enough,
        lacking: [bool; STORES],
        good: usize,
        left: u128,
    ) -> Option<Option<(u128, ExactRatio)>> {
        let cache = self.build_cache()?;
        self.helping_with_limit(held, covers, enough, lacking, good, left, None, &cache)
    }

    #[cfg(test)]
    fn covers(&self, amounts: &Amounts, stores: [bool; STORES]) -> Option<[ExactRatio; STORES]> {
        let cache = self.build_cache()?;
        Some(covers_cached(amounts, stores, &cache))
    }

    #[cfg(test)]
    fn enough(&self) -> Option<Enough> {
        let cache = self.build_cache()?;
        Some(self.enough_cached(&cache.needs))
    }

    #[cfg(test)]
    fn enough_for(&self, days: u16) -> Option<Enough> {
        let cache = self.build_cache()?;
        self.enough_for_cached(days, &cache.needs)
    }

    fn build_cache(&self) -> Option<PlanCache> {
        let mut needs = [0_u128; 6];
        for (nutrient, slot) in needs.iter_mut().enumerate() {
            *slot = self.foods.need(&self.needs, nutrient)?;
        }
        Some(PlanCache {
            days: ExactRatio::from_unsigned(u128::from(self.burn), self.kcal),
            sun: ExactRatio::from_signed(self.needs.sun.into(), 1_000_000),
            needs,
        })
    }

    #[expect(
        clippy::option_option,
        clippy::too_many_arguments,
        reason = "The outer option is failed arithmetic; the inner one is a food that mends nothing."
    )]
    fn helping_cached(
        &self,
        held: &Held,
        covers: &[ExactRatio; STORES],
        enough: &Enough,
        lacking: [bool; STORES],
        good: usize,
        left: u128,
        cache: &PlanCache,
    ) -> Option<Option<(u128, ExactRatio)>> {
        self.helping_with_limit(held, covers, enough, lacking, good, left, None, cache)
    }

    #[expect(
        clippy::option_option,
        clippy::too_many_arguments,
        reason = "Shared rule 4b sizing helper optionally bounded by live exchange offers."
    )]
    fn helping_with_limit(
        &self,
        held: &Held,
        covers: &[ExactRatio; STORES],
        enough: &Enough,
        lacking: [bool; STORES],
        good: usize,
        left: u128,
        offer_limit: Option<u128>,
        cache: &PlanCache,
    ) -> Option<Option<(u128, ExactRatio)>> {
        let kcal = u128::from(self.goods[good].kcal);
        if kcal == 0 || self.room[good] == 0 {
            return Some(None);
        }
        let mut feeds = self.feeds(good, &cache.needs)?;
        for (store, feeds) in feeds.iter_mut().enumerate() {
            *feeds &= lacking[store] && covers[store] < ExactRatio::ONE;
        }
        if !feeds.contains(&true) {
            return Some(None);
        }
        let mut most = self.room[good]
            .min(offer_limit.unwrap_or(u128::MAX))
            .min(left / kcal);
        if let Some(days) = self.foods.keeps(good) {
            let burned = u128::from(self.burn).checked_mul(days.into())?;
            if burned < self.kcal {
                most = most.min(burned / kcal);
                // What fills the need of the days that it keeps, by itself.
                let enough = self.enough_for_cached(days, &cache.needs)?;
                most = match fewest_linear(
                    most,
                    &[0; 6],
                    &self.foods.content(good),
                    kcal,
                    &enough,
                    feeds,
                ) {
                    Some(units) => units,
                    None => fewest(most, |units| {
                        let mut alone = [0; 6];
                        self.add(&mut alone, good, units.checked_mul(kcal)?)?;
                        Some(filled(&alone, &enough, feeds))
                    })?,
                };
            }
        }
        if most == 0 {
            return Some(None);
        }
        let lot = self.lot(held, good)?;
        let units = if lot.half.is_none() {
            let content = self.foods.content(good);
            let mut base = lot.others;
            let linear = self
                .add(&mut base, good, lot.kcal)
                .and_then(|()| fewest_linear(most, &base, &content, kcal, enough, feeds));
            match linear {
                Some(units) => units,
                None => fewest(most, |units| {
                    Some(filled(&self.with(&lot, good, units)?, enough, feeds))
                })?,
            }
        } else {
            fewest(most, |units| {
                Some(filled(&self.with(&lot, good, units)?, enough, feeds))
            })?
        };
        let after = covers_cached(&self.with(&lot, good, units)?, feeds, cache);
        let mut worth = ExactRatio::ZERO;
        for (store, after) in after.into_iter().enumerate() {
            if feeds[store] {
                worth = worth + after.min(ExactRatio::ONE) - covers[store].clone();
            }
        }
        Some((worth > ExactRatio::ZERO).then_some((units, worth)))
    }

    /// The calories of a food that will still be good. One that will not keep is one lot of whole units, as it would be left half-way
    /// through the days it is for.
    fn good_kcal(&self, good: usize, kcal: u128) -> Option<u128> {
        let Some(days) = self.foods.keeps(good) else {
            return Some(kcal);
        };
        self.good_units(
            good,
            kcal / u128::from(self.goods[good].kcal),
            self.half(days)?,
        )
    }

    /// Half the days that a food which will not keep has to keep in the plan.
    fn half(&self, days: u16) -> Option<u64> {
        let plan = self.kcal / u128::from(self.burn);
        u64::try_from(plan.min(days.into()) / 2).ok()
    }

    /// The calories of a lot of units that will still be good after `half` the days.
    fn good_units(&self, good: usize, units: u128, half: u64) -> Option<u128> {
        let units = u64::try_from(units).ok()?;
        let (left, _) = spoilage::forecast_survivors(units, 0, self.goods[good].spoil_ppm, half)?;
        Some(u128::from(left) * u128::from(self.goods[good].kcal))
    }

    /// The nutrients of these calories, by good.
    fn amounts(&self, held: &[u128]) -> Option<Amounts> {
        let mut amounts = [0; 6];
        for (good, &kcal) in held.iter().enumerate().filter(|(_, kcal)| **kcal > 0) {
            self.add(&mut amounts, good, self.good_kcal(good, kcal)?)?;
        }
        Some(amounts)
    }

    /// What the home holds of a food, apart from the rest.
    fn lot(&self, held: &Held, good: usize) -> Option<Lot> {
        let kcal = held.kcal[good];
        let mut others = held.amounts;
        let good_kcal = self.good_kcal(good, kcal)?;
        for (amount, content) in others.iter_mut().zip(self.foods.content(good)) {
            *amount -= content * good_kcal;
        }
        let half = match self.foods.keeps(good) {
            Some(days) => Some(self.half(days)?),
            None => None,
        };
        Some(Lot {
            others,
            kcal,
            units: kcal / u128::from(self.goods[good].kcal),
            half,
        })
    }

    /// The nutrients that the home has with `more` units of a food. They are one lot with what it holds of it.
    fn with(&self, lot: &Lot, good: usize, more: u128) -> Option<Amounts> {
        let kcal = if let Some(half) = lot.half {
            self.good_units(good, lot.units.checked_add(more)?, half)?
        } else {
            let more = more.checked_mul(self.goods[good].kcal.into())?;
            lot.kcal.checked_add(more)?
        };
        let mut amounts = lot.others;
        self.add(&mut amounts, good, kcal)?;
        Some(amounts)
    }

    fn add(&self, amounts: &mut Amounts, good: usize, kcal: u128) -> Option<()> {
        for (amount, content) in amounts.iter_mut().zip(self.foods.content(good)) {
            *amount = amount.checked_add(content.checked_mul(kcal)?)?;
        }
        Some(())
    }

    /// The least of each nutrient that fills the plan's need.
    fn enough_cached(&self, needs: &[u128; 6]) -> Enough {
        let mut enough = [None; 6];
        let of_u128 = u128::from(self.burn) * MILLION;
        for (nutrient, slot) in enough.iter_mut().enumerate() {
            let need = needs[nutrient];
            let part = self.without_sun(nutrient);
            if let Some(days) = need
                .checked_mul(self.kcal)
                .and_then(|v| v.checked_mul(part))
            {
                *slot = Some(days.div_ceil(of_u128));
            } else {
                let days = BigInt::from(need) * BigInt::from(self.kcal) * BigInt::from(part);
                let of = BigInt::from(of_u128);
                // Rounded up.
                let least: BigInt = (days + &of - 1_u8) / of;
                *slot = u128::try_from(least).ok();
            }
        }
        enough
    }

    /// The least of each nutrient that fills the need of this many days.
    fn enough_for_cached(&self, days: u16, needs: &[u128; 6]) -> Option<Enough> {
        let mut enough = [None; 6];
        for (nutrient, slot) in enough.iter_mut().enumerate() {
            let need = needs[nutrient].checked_mul(days.into())?;
            let part = self.without_sun(nutrient);
            let rest = (need % MILLION * part).div_ceil(MILLION);
            *slot = Some(need / MILLION * part + rest);
        }
        Some(enough)
    }

    /// The part of a need, in millionths, that food has to fill.
    fn without_sun(&self, nutrient: usize) -> u128 {
        let sun = u128::try_from(self.needs.sun).unwrap_or(0);
        if nutrient == VITAMIN_D {
            MILLION.saturating_sub(sun)
        } else {
            MILLION
        }
    }

    /// The stores that a food can fill: a calorie of it has at least what the home needs of the nutrient for each calorie that it burns.
    /// Of any other food it could eat its fill and still be short. The sun is left out of the need of vitamin D.
    fn feeds(&self, good: usize, needs: &[u128; 6]) -> Option<[bool; STORES]> {
        let content = self.foods.content(good);
        let mut rich = [false; 6];
        for (nutrient, rich) in rich.iter_mut().enumerate() {
            let of_a_day = content[nutrient].checked_mul(self.burn.into())?;
            *rich = of_a_day >= needs[nutrient];
        }
        let [vitamin_c, vitamin_a, iron, iodine, vitamin_d, calcium] = rich;
        Some([vitamin_c, vitamin_a, iron, iodine, vitamin_d || calcium])
    }
}

/// How far these nutrients fill the plan's need of `stores`, and past all of it too. The other stores have no figure.
fn covers_cached(
    amounts: &Amounts,
    stores: [bool; STORES],
    cache: &PlanCache,
) -> [ExactRatio; STORES] {
    // The two are divided apart: together the counts of a great home pass 128 bits.
    let part = |nutrient: usize| {
        if !stores[nutrient.min(FIFTH)] {
            return ExactRatio::ZERO;
        }
        let need = cache.needs[nutrient];
        if need == 0 {
            ExactRatio::ONE
        } else {
            ExactRatio::from_unsigned(amounts[nutrient], need) * cache.days.clone()
        }
    };
    let parts = [part(0), part(1), part(2), part(3), part(4), part(5)];
    five_covers(parts, cache.sun.clone())
}

/// Exact closed-form counterpart of [`fewest`] for linear (non-spoiling) nutrient accumulation
/// `amounts[n] = base[n] + content[n] * (units * kcal)`. Returns `None` on `u128` overflow so the
/// caller falls back to binary-search [`fewest`].
fn fewest_linear(
    most: u128,
    base: &Amounts,
    content: &Amounts,
    kcal: u128,
    enough: &Enough,
    feeds: [bool; STORES],
) -> Option<u128> {
    if most == 0 {
        return Some(0);
    }
    let mut steps = [0_u128; 6];
    for nutrient in 0..6 {
        let step = content[nutrient].checked_mul(kcal)?;
        // Verify that `base + most * step` fits in `u128` so overflow behavior matches `with`.
        base[nutrient].checked_add(step.checked_mul(most)?)?;
        steps[nutrient] = step;
    }
    let units_for = |nutrient: usize| -> Option<u128> {
        let target = enough[nutrient]?;
        let deficit = target.saturating_sub(base[nutrient]);
        if deficit == 0 {
            return Some(0);
        }
        let step = steps[nutrient];
        (step > 0).then(|| deficit.div_ceil(step))
    };
    let mut needed = 0_u128;
    for (store, &fed) in feeds.iter().enumerate() {
        if !fed {
            continue;
        }
        let req = if store == FIFTH {
            match (units_for(VITAMIN_D), units_for(CALCIUM)) {
                (Some(d), Some(c)) => d.min(c),
                (Some(d), None) => d,
                (None, Some(c)) => c,
                (None, None) => return Some(most),
            }
        } else {
            match units_for(store) {
                Some(u) => u,
                None => return Some(most),
            }
        };
        if req >= most {
            return Some(most);
        }
        needed = needed.max(req);
    }
    Some(needed)
}

/// Whether every store that a food feeds has enough.
fn filled(amounts: &Amounts, enough: &Enough, feeds: [bool; STORES]) -> bool {
    let has = |nutrient: usize| enough[nutrient].is_some_and(|enough| amounts[nutrient] >= enough);
    (0..STORES).all(|store| {
        !feeds[store]
            || if store == FIFTH {
                has(VITAMIN_D) || has(CALCIUM)
            } else {
                has(store)
            }
    })
}

/// The fewest units up to `most` that are enough, or `most` where none are.
fn fewest(most: u128, enough: impl Fn(u128) -> Option<bool>) -> Option<u128> {
    let (mut low, mut high) = (0, most);
    while low < high {
        let middle = low + (high - low) / 2;
        if enough(middle)? {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    Some(low)
}

/// Which of two helpings mends more for a unit of its price, the greater first.
fn for_price(a: &Helping, b: &Helping) -> Ordering {
    match (&a.for_price, &b.for_price) {
        (Some(a), Some(b)) => b.cmp(a),
        (a, b) => a.is_some().cmp(&b.is_some()),
    }
}

/// Which of two helpings mends more for a calorie, the greater first.
fn for_calories(a: &Helping, b: &Helping) -> Ordering {
    if let (Some((an, ad)), Some((bn, bd))) = (a.worth.unsigned_parts(), b.worth.unsigned_parts())
        && let (Some(lhs), Some(rhs)) = (
            bn.checked_mul(a.kcal).and_then(|v| v.checked_mul(ad)),
            an.checked_mul(b.kcal).and_then(|v| v.checked_mul(bd)),
        )
    {
        return lhs.cmp(&rhs);
    }
    let of = |one: &Helping, other: &Helping| {
        one.worth.clone() * ExactRatio::from_unsigned(other.kcal, 1)
    };
    of(b, a).cmp(&of(a, b))
}
