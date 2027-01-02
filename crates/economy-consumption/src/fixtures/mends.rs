//! CK-799: a home short of a nutrient orders and pays for the food that has it before the rest.

use crate::culture_goods::CultureGood;
use crate::internal::market::food_lots::HomeFood;
use ck_economy::food_energy::FULL_STORE;
use ck_economy::internal::consumption::TasteSnapshot;
use ck_economy::{PlaceState, Rules};
use std::collections::BTreeMap;

/// One home of a thousand people at 53 degrees north, whose culture knows every good.
pub struct Home {
    pub rules: Rules,
    pub place: PlaceState,
    pub known: Vec<CultureGood>,
    pub present: Vec<bool>,
    pub latitude_e4: Option<i32>,
}

impl Home {
    /// Holds oats for this many days.
    pub fn with_oats_for(days: u64) -> Self {
        Self::of(1, days)
    }

    /// So many homes, each with oats for this many days. The first is the one asked about.
    pub fn of(homes: usize, days: u64) -> Self {
        let rules = ck_economy::fixtures::shipped();
        let mut place = ck_economy::fixtures::place(&rules, homes);
        let burn = crate::food_energy::household_burn(&rules, &place, 0)
            .unwrap()
            .total;
        let oats = ck_economy::fixtures::good(&rules, "oats");
        for pop in &mut place.pops {
            pop.stock[oats] = (burn * days).div_ceil(rules.goods[oats].kcal);
        }
        let known = CultureGood {
            known: true,
            factor_pm: 1000,
            used_year: 0,
            wanted_year: 0,
            arrival: None,
            comparison: None,
            skipped_year: None,
        };
        Self {
            known: vec![known; rules.goods.len()],
            present: vec![true; rules.goods.len()],
            latitude_e4: Some(530_000),
            rules,
            place,
        }
    }

    #[must_use]
    pub fn short_of(mut self, store: usize) -> Self {
        self.place.pops[0].consumption.nutrients.units[store] = FULL_STORE / 2;
        self
    }

    pub fn good(&self, id: &str) -> usize {
        ck_economy::fixtures::good(&self.rules, id)
    }

    #[must_use]
    pub fn holds(mut self, id: &str, units: u64) -> Self {
        let good = self.good(id);
        self.place.pops[0].stock[good] = units;
        self
    }

    pub fn read<T>(&self, read: impl FnOnce(&TasteSnapshot<'_>) -> T) -> T {
        let culture = self.place.pops[0].culture.clone();
        read(&TasteSnapshot {
            cultures: &BTreeMap::from([(culture, self.known.clone())]),
            present: &self.present,
            latitude_e4: self.latitude_e4,
        })
    }

    pub fn food(&self) -> HomeFood {
        let prices = &self.place.prices_milli;
        self.read(|taste| {
            let food = crate::internal::testing::PlaceFood::now(
                &self.rules,
                &self.place,
                prices,
                Some(taste),
            );
            food.unwrap().home(0).unwrap().clone()
        })
    }

    /// Every home's diet asks for oats and nothing else, and they may hold any number of them.
    #[must_use]
    pub fn eating_oats(mut self) -> Self {
        let oats = self.good("oats");
        self.rules.goods[oats].pop_limit_milli = u32::MAX.into();
        let diet = BTreeMap::from([("oats".to_owned(), 1000)]);
        for pop in &self.place.pops {
            let diets = &mut self.rules.diet_profiles;
            diets.insert(pop.kind.clone(), diet.clone());
        }
        self
    }

    /// Its culture has never eaten this, and may try it.
    #[must_use]
    pub fn trying(mut self, id: &str) -> Self {
        let good = self.good(id);
        self.known[good].known = false;
        self
    }

    /// The calories of all that it means to have.
    pub fn planned(&self) -> u128 {
        let goods = self.rules.goods.iter().zip(self.food().targets);
        goods
            .map(|(good, units)| units * u128::from(good.kcal))
            .sum()
    }

    /// The same home where nobody asks what a body lacks.
    #[must_use]
    pub fn as_before(&self) -> Self {
        Self {
            rules: self.rules.clone(),
            place: self.place.clone(),
            known: self.known.clone(),
            present: self.present.clone(),
            latitude_e4: None,
        }
    }
}

pub const VITAMIN_C: usize = 0;

pub const IODINE: usize = 3;
