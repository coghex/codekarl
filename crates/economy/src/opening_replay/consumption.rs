//! Step 6: private, exact historical household and building consumption.

pub(super) mod comfort;
pub(super) mod draw;
pub(super) mod food;
pub(super) mod heat_and_clothing;
pub(super) mod upkeep;

use super::{PlaceLedger, calendar, error};
use crate::{DataError, Date, PlaceState, Rules, food_energy, spoilage};
use ck_sim::exact_ratio::ExactRatio as Q;
use draw::DayDraw;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FoodBucket {
    pub(super) kcal: u64,
    pub(super) age: u128,
}

/// The live saved consumption fields remain untouched until the later handoff.
pub(super) struct PopHistory {
    pub(super) food: Vec<FoodBucket>,
    pub(super) salt: u128,
    pub(super) hearth: u128,
    /// The heat the home keeps for an extra fire, out of what it holds beyond a year's need. It is not handed to the start (CK-757).
    pub(super) set_aside: u128,
    pub(super) clothing: u128,
    pub(super) comfort: Vec<Q>,
}

pub(super) struct Households {
    pub(super) pops: Vec<PopHistory>,
    pub(super) upkeep: upkeep::Upkeep,
}

impl Households {
    pub(super) fn new(rules: &Rules, place: &PlaceState) -> Self {
        let goods = rules.goods.len();
        Self {
            pops: place
                .pops
                .iter()
                .map(|_| PopHistory {
                    food: vec![FoodBucket::default(); goods],
                    salt: 0,
                    hearth: 0,
                    set_aside: 0,
                    clothing: 0,
                    comfort: vec![Q::ZERO; goods],
                })
                .collect(),
            upkeep: upkeep::Upkeep::default(),
        }
    }

    pub(super) fn food_rows(&self) -> Vec<Vec<u64>> {
        self.pops
            .iter()
            .map(|pop| pop.food.iter().map(|bucket| bucket.kcal).collect())
            .collect()
    }

    pub(super) fn remaining_food(&self, goods: usize) -> Result<Vec<u128>, DataError> {
        let mut totals = vec![0_u128; goods];
        for pop in &self.pops {
            for (total, bucket) in totals.iter_mut().zip(&pop.food) {
                add_kcal(total, u128::from(bucket.kcal))?;
            }
        }
        Ok(totals)
    }

    pub(super) fn spoil_food(
        &mut self,
        rules: &Rules,
        ledger: &mut PlaceLedger,
    ) -> Result<(), DataError> {
        for pop in &mut self.pops {
            for (g, bucket) in pop
                .food
                .iter_mut()
                .enumerate()
                .filter(|(_, bucket)| bucket.kcal > 0)
            {
                let (lost, age) =
                    spoilage::daily_loss(bucket.kcal, bucket.age, rules.goods[g].spoil_ppm)
                        .ok_or_else(|| error("invalid historical food pantry age"))?;
                bucket.kcal -= lost;
                bucket.age = age;
                add_kcal(&mut ledger.food_pantry_spoiled_kcal[g], u128::from(lost))?;
            }
        }
        Ok(())
    }

    pub(super) fn day(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        monthly_make: &mut super::make::MonthMake,
        ledger: &mut PlaceLedger,
        day: Date,
        degree_hours: u64,
    ) -> Result<(), DataError> {
        let mut draw = DayDraw::new(rules, place, monthly_make, ledger)?;
        self.passes(&mut draw, day, degree_hours)?;
        self.upkeep.day(&mut draw, day.year)
    }

    /// The day's four passes over the households in the place's order: eating, burning, clothing and comforts.
    pub(super) fn passes(
        &mut self,
        draw: &mut DayDraw<'_>,
        day: Date,
        degree_hours: u64,
    ) -> Result<(), DataError> {
        let rules = draw.rules;
        let food = food::ranking(rules);
        for (index, history) in self.pops.iter_mut().enumerate() {
            draw.begin_turn(index);
            food::eat_and_salt(draw, index, history, &food)?;
        }
        let heat = heat_and_clothing::fuel_ranking(rules);
        for (index, history) in self.pops.iter_mut().enumerate() {
            draw.begin_turn(index);
            heat_and_clothing::burn(
                draw,
                index,
                history,
                degree_hours,
                calendar::year_days(day.year),
                &heat,
            )?;
        }
        let clothing = heat_and_clothing::clothing_ranking(rules);
        for (index, history) in self.pops.iter_mut().enumerate() {
            draw.begin_turn(index);
            heat_and_clothing::wear(draw, index, history, &clothing)?;
        }
        for (index, history) in self.pops.iter_mut().enumerate() {
            draw.begin_turn(index);
            comfort::consume(draw, index, history)?;
        }
        Ok(())
    }
}

pub(super) fn people(place: &PlaceState, pop: usize) -> Result<u64, DataError> {
    place.pops[pop]
        .workers
        .checked_add(place.pops[pop].dependents)
        .ok_or_else(|| error("historical population overflow"))
}

pub(super) fn daily_kcal(rules: &Rules, place: &PlaceState, pop: usize) -> Result<u64, DataError> {
    if place.pops[pop].cells == crate::population::Population::default() {
        people(place, pop)?
            .checked_mul(2400)
            .ok_or_else(|| error("historical household kcal overflow"))
    } else {
        food_energy::household_burn(rules, place, pop)
            .map(|burn| burn.total)
            .ok_or_else(|| error("invalid historical household energy need"))
    }
}

pub(super) fn add_kcal(total: &mut u128, amount: u128) -> Result<(), DataError> {
    *total = total
        .checked_add(amount)
        .ok_or_else(|| error("historical calorie ledger overflow"))?;
    Ok(())
}
