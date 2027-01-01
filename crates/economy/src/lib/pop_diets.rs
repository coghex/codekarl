//! What a pop's diet asks for in a year by its entries (CK-776).

use super::{
    BTreeMap, DataError, PlaceState, PopState, Rules, diet_classes, food_energy, missing_data,
    normalized_diet_shares, projected_orders_with, projected_pop_food_units,
};
use crate::{
    food_energy::{
        mends::{Mend, Plan, short_of},
        plate::{Foods, Needs},
    },
    fractions::Fraction,
    start_formulas::{KEEPS_DAYS, MONTH_DAYS, YEAR_DAYS},
};

/// One entry of a pop's diet: a good, or a class with the goods that fill it, the cheapest first.
struct DietEntry {
    id: String,
    kcal: u128,
    members: Vec<usize>,
}

/// A year of a pop's diet.
pub(super) struct PopDiet {
    entries: Vec<DietEntry>,
    /// Whether an entry names a class, and not every one a good.
    by_class: bool,
    people: u64,
    /// Units of each good that the pop buys before its diet's orders, for what its body is short of (CK-799).
    first: Vec<u128>,
}

/// What a year's forecast needs to know to mend what bodies are short of.
pub struct YearNeeds {
    foods: Foods,
    /// The sun's part of the vitamin D in the mean of the year, in millionths.
    pub(super) sun: i64,
}

impl YearNeeds {
    /// Sets what the sun of a year is worth, for the tests of the crates above.
    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn set_sun(&mut self, sun: i64) {
        self.sun = sun;
    }
}

impl YearNeeds {
    /// At this latitude. None where nobody of the place is short of anything.
    ///
    /// # Errors
    /// Returns an error if the place does not fit the rules, or a total overflows.
    pub fn of(
        rules: &Rules,
        place: &PlaceState,
        latitude_e4: i32,
    ) -> Result<Option<Self>, DataError> {
        let short = |pop: &PopState| short_of(&pop.consumption.nutrients).contains(&true);
        if !place.pops.iter().any(short) {
            return Ok(None);
        }
        let fail = || missing_data("projection".into(), "invalid food or latitude");
        let mut sun = 0_i64;
        for (month, days) in (1_u8..).zip(MONTH_DAYS) {
            let part = food_energy::sun_millionths(&rules.food_energy, latitude_e4, month);
            sun += part.ok_or_else(fail)? * i64::from(days);
        }
        let year = i64::try_from(YEAR_DAYS).map_err(|_| fail())?;
        Ok(Some(Self {
            foods: Foods::new(&rules.goods).ok_or_else(fail)?,
            sun: sun / year,
        }))
    }

    /// What a pop buys first in a year of `kcal` with nothing held, of the food that keeps, at the base prices. A forecast knows no
    /// culture and no market, so every food counts as known and present.
    ///
    /// # Errors
    /// Returns an error if the place does not fit the rules, or a total overflows.
    pub fn mends(
        &self,
        rules: &Rules,
        place: &PlaceState,
        pop_index: usize,
        kcal: u128,
    ) -> Result<Vec<Mend>, DataError> {
        let fail = || missing_data("projection".into(), "invalid need or overflow");
        let pop = &place.pops[pop_index];
        let short = short_of(&pop.consumption.nutrients);
        if !short.contains(&true) {
            return Ok(Vec::new());
        }
        let burn = food_energy::household_burn(rules, place, pop_index).ok_or_else(fail)?;
        let people = pop.workers.checked_add(pop.dependents).ok_or_else(fail)?;
        let live = crate::live_species(rules);
        let keeps = |good| self.foods.keeps(good).is_none_or(|days| days >= KEEPS_DAYS);
        let room = (0..rules.goods.len())
            .map(|good| {
                if rules.goods[good].kcal > 0
                    && crate::food_lots::is_market_food(rules, &live, good)
                    && keeps(good)
                {
                    u128::from(rules.goods[good].pop_limit_milli) * u128::from(people) / 1000
                } else {
                    0
                }
            })
            .collect::<Vec<_>>();
        let prices = rules.goods.iter().map(|good| good.base_price);
        let plan = Plan {
            goods: &rules.goods,
            foods: &self.foods,
            needs: Needs {
                amounts: food_energy::household_needs(&rules.food_energy, &burn)
                    .ok_or_else(fail)?,
                sun: self.sun,
            },
            burn: burn.total,
            kcal,
            short,
            counted: &vec![0; rules.goods.len()],
            room: &room,
            prices: &prices.collect::<Vec<_>>(),
        };
        plan.mends().ok_or_else(fail)
    }
}

impl PopDiet {
    /// With `needs`, the pop first buys what mends its body, and its diet has the calories that are left.
    pub(super) fn new(
        rules: &Rules,
        place: &PlaceState,
        pop_index: usize,
        needs: Option<&YearNeeds>,
    ) -> Result<Self, DataError> {
        let fail = || missing_data("projection".into(), "invalid diet or overflow");
        let pop = &place.pops[pop_index];
        let mut first = vec![0; rules.goods.len()];
        let people = pop.workers.checked_add(pop.dependents).ok_or_else(fail)?;
        let profile = rules
            .diet_profiles
            .get(&pop.kind)
            .ok_or_else(|| missing_data(format!("diet_profiles.{}", pop.kind), "no profile"))?;
        let by_class = profile
            .keys()
            .any(|id| !rules.goods.iter().any(|good| &good.id == id));
        let entries = if by_class {
            let order = diet_classes::profile_order(rules, profile).ok_or_else(fail)?;
            let mut year = diet_kcal(people, 365)?;
            let mends = match needs {
                Some(needs) => needs.mends(rules, place, pop_index, year)?,
                None => Vec::new(),
            };
            for mend in mends {
                first[mend.good] = mend.units;
                let kcal = mend.units.checked_mul(rules.goods[mend.good].kcal.into());
                year = kcal
                    .and_then(|kcal| year.checked_sub(kcal))
                    .ok_or_else(fail)?;
            }
            order
                .into_iter()
                .zip(class_diet(rules, profile, year)?)
                .map(|(named, entry)| DietEntry {
                    id: named.id,
                    kcal: entry.shortfall,
                    members: entry.members,
                })
                .collect()
        } else {
            let year = u128::from(people) * 365 * 2400;
            rules
                .goods
                .iter()
                .zip(normalized_diet_shares(rules, profile)?)
                .enumerate()
                .filter(|(_, (good, share))| *share > 0 && good.kcal > 0)
                .map(|(index, (good, share))| DietEntry {
                    id: good.id.clone(),
                    kcal: year * u128::from(share) / 1000,
                    members: vec![index],
                })
                .collect()
        };
        Ok(Self {
            entries,
            by_class,
            people,
            first,
        })
    }

    /// What the pop eats in a year of the diet entry `id`.
    pub(super) fn kcal_of(&self, id: &str) -> u128 {
        self.entries
            .iter()
            .filter(|entry| entry.id == id)
            .map(|entry| entry.kcal)
            .sum()
    }

    /// The pop's yearly orders beside the fresh food it eats in its months, which `is_fresh` tells. `left` holds, for an entry
    /// with such food, what the place's people still want of it after that, and what they eat of it in all.
    pub(super) fn orders(
        &self,
        rules: &Rules,
        pop: &PopState,
        left: &BTreeMap<&str, (Fraction, u128)>,
        is_fresh: impl Fn(usize) -> bool,
    ) -> Result<Vec<u128>, DataError> {
        if !self.by_class {
            return projected_orders_with(rules, pop, |good| {
                if is_fresh(good) {
                    Ok(0)
                } else {
                    projected_pop_food_units(rules, pop, good)
                }
            });
        }
        let overflow = || missing_data("projection".into(), "diet demand overflow");
        let mut entries = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let mut shortfall = entry.kcal;
            if let Some((rest, all)) = left.get(entry.id.as_str())
                && *all > 0
            {
                let part = Fraction::ratio(entry.kcal, *all).mul(rest);
                shortfall = part.whole().ok_or_else(overflow)?;
            }
            entries.push(diet_classes::Entry {
                shortfall,
                share_ppm: 0,
                members: entry
                    .members
                    .iter()
                    .copied()
                    .filter(|good| !is_fresh(*good))
                    .collect(),
            });
        }
        let food = class_orders(rules, self.people, &entries, &self.first)?;
        projected_orders_with(rules, pop, |good| Ok(food[good] + self.first[good]))
    }
}

/// The units that fill the entries of `people`'s diet, the cheapest member first, each up to what they may hold beside the units of
/// it that they buy `first`.
pub(super) fn class_orders(
    rules: &Rules,
    people: u64,
    entries: &[diet_classes::Entry],
    first: &[u128],
) -> Result<Vec<u128>, DataError> {
    let kcal = rules.goods.iter().map(|good| good.kcal).collect::<Vec<_>>();
    let limits = rules
        .goods
        .iter()
        .enumerate()
        .map(|(index, good)| {
            let limit = u128::from(good.pop_limit_milli) * u128::from(people) / 1000;
            limit.saturating_sub(first.get(index).copied().unwrap_or(0))
        })
        .collect::<Vec<_>>();
    diet_classes::orders_without_trials(&kcal, &limits, entries)
        .ok_or_else(|| missing_data("market.food".into(), "invalid class projection or overflow"))
}

/// What `people` eat in `days` by the diets' figure, in kcal.
pub(super) fn diet_kcal(people: u64, days: u64) -> Result<u128, DataError> {
    u128::from(people)
        .checked_mul(u128::from(days))
        .and_then(|kcal| kcal.checked_mul(2400))
        .ok_or_else(|| missing_data("market.food".into(), "invalid class projection or overflow"))
}

/// What people with this diet eat of each of its entries in `total` kcal when they know every good, the goods of each in the order
/// to buy them at the base prices.
pub(super) fn class_diet(
    rules: &Rules,
    profile: &BTreeMap<String, u16>,
    total: u128,
) -> Result<Vec<diet_classes::Entry>, DataError> {
    let fail = || missing_data("market.food".into(), "invalid class projection or overflow");
    let knowledge = vec![
        diet_classes::Knowledge {
            known: true,
            present: false,
            factor_pm: 1000
        };
        rules.goods.len()
    ];
    let of_goods = |read: fn(&crate::Good) -> u64| rules.goods.iter().map(read).collect::<Vec<_>>();
    let prices = of_goods(|good| good.base_price);
    let kcal = of_goods(|good| good.kcal);
    let rates: Vec<_> = rules.goods.iter().map(|good| good.spoil_ppm).collect();
    let diet = diet_classes::prepare_diet(rules, profile, &knowledge, &prices, total, 0, 1000)
        .ok_or_else(fail)?;
    let buying = diet.to_buy(&kcal, &rates, &prices).ok_or_else(fail)?;
    let entries = diet.entries.into_iter().zip(buying);
    Ok(entries
        .map(|(entry, buy)| diet_classes::Entry {
            members: buy.members,
            ..entry
        })
        .collect())
}
