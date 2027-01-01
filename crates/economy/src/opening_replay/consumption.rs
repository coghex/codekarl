//! Step 6: private, exact historical household and building consumption.

pub(super) mod comfort;
pub(super) mod draw;
pub(super) mod food;
pub(super) mod heat_and_clothing;
pub(super) mod upkeep;

use super::{
    PlaceLedger, Receipts, add, calendar, caps::CapTable, error, make::MonthMake,
    receipts::owners_of, surplus::Lot,
};
use crate::{DataError, Date, PlaceState, Rules, food_energy, night_soil, spoilage};
use ck_sim::exact_ratio::ExactRatio as Q;
use draw::DayDraw;
use std::rc::Rc;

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
    /// The calories eaten that have not yet made a whole load of night soil (CK-875).
    pub(super) night_soil: u64,
}

/// What works in the evening between the homes' plates and their second helpings. It returns what it put into each building's store. The last
/// figure is the salted meat on all the plates, in calories.
pub(super) type Keeper<'a> = dyn FnMut(
        &Households,
        &mut PlaceState,
        &mut MonthMake,
        &mut PlaceLedger,
        u128,
    ) -> Result<Vec<Vec<u64>>, DataError>
    + 'a;

/// The homes of a place through the replayed year.
pub struct Households {
    pub(super) kitchen: food::Kitchen,
    pub(super) pops: Vec<PopHistory>,
    pub(super) upkeep: upkeep::Upkeep,
}

impl Households {
    pub(super) fn new(rules: &Rules, place: &PlaceState) -> Result<Self, DataError> {
        let goods = rules.goods.len();
        Ok(Self {
            kitchen: food::Kitchen::new(rules, place)?,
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
                    night_soil: 0,
                })
                .collect(),
            upkeep: upkeep::Upkeep::default(),
        })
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

    /// The homes' day. Returns the calories that each ate.
    pub(super) fn day(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        monthly_make: &mut MonthMake,
        ledger: &mut PlaceLedger,
        (day, latitude, degree_hours): (Date, i32, u64),
        keeper: &mut Keeper<'_>,
    ) -> Result<Vec<u64>, DataError> {
        let mut draw = DayDraw::new(rules, place, monthly_make, ledger, day.year)?;
        let eaten = self.meal(&mut draw, (latitude, day.month), keeper)?;
        self.passes(&mut draw, day, degree_hours)?;
        self.upkeep.day(&mut draw, day.year)?;
        draw.light_services(day.month)?;
        Ok(eaten)
    }

    /// The day's meal, over the households in the place's order (CK-793): each fills its plate, and salts it; then the keeper works on what
    /// they left; then come the second helpings of what will not keep, and each eats its plate; then the hungry eat what would spoil in
    /// the buildings (CK-832), and last those with the least eat unmilled grain (CK-895). Returns the calories that each household ate.
    pub(super) fn meal(
        &mut self,
        draw: &mut DayDraw<'_>,
        sky: food::Sky,
        keeper: &mut Keeper<'_>,
    ) -> Result<Vec<u64>, DataError> {
        let eats = (0..self.pops.len())
            .map(|pop| Ok(people(draw.place, pop)? > 0))
            .collect::<Result<Vec<_>, DataError>>()?;
        draw.begin_meal(self.kitchen.foods(), &eats)?;
        let mut meals = Vec::with_capacity(self.pops.len());
        for (index, history) in self.pops.iter_mut().enumerate() {
            draw.begin_turn(index);
            meals.push(food::begin(draw, &self.kitchen, index, history, sky)?);
            food::salt(draw, index, history)?;
        }
        let salted = crate::salting::good(draw.rules).map_or(0, |good| {
            let plates = meals.iter().flatten();
            plates.map(|meal| u128::from(meal.on_plate(good))).sum()
        });
        let made = keeper(self, draw.place, draw.make, draw.ledger, salted)?;
        draw.resume_meal(&made, &eats)?;
        for (index, (history, meal)) in self.pops.iter_mut().zip(&mut meals).enumerate() {
            if let Some(meal) = meal {
                food::finish(draw, &self.kitchen, index, history, meal)?;
            }
        }
        let mut eaten = food::last_helping(draw, &self.kitchen, &meals)?;
        food::last_resort(draw, &mut self.pops, &meals, &mut eaten)?;
        draw.end_meal();
        Ok(eaten)
    }

    /// Makes night soil of what the homes ate today, in the place's order: into each home's store, then by the overflow route (CK-875).
    pub(super) fn make_night_soil(
        &mut self,
        rules: &Rules,
        place: &mut PlaceState,
        eaten: &[u64],
        caps: &Rc<CapTable>,
        ledger: &mut PlaceLedger,
    ) -> Result<(), DataError> {
        let Some((good, per_unit)) = night_soil::output(rules) else {
            return Ok(());
        };
        for (pop, &kcal) in eaten.iter().enumerate() {
            let units = night_soil::whole_units(&mut self.pops[pop].night_soil, kcal, per_unit)?;
            if units == 0 {
                continue;
            }
            add(&mut ledger.gross_produced[good], units)?;
            add(&mut ledger.gross_raw[good], units)?;
            let mut loads = Lot::fresh(good, units)?;
            loads.receive_pop(rules, &mut place.pops[pop])?;
            if loads.is_placed() {
                continue;
            }
            let receipts = Receipts::with_food_and_caps(rules, place, self, caps.clone());
            let owners = owners_of(place)?;
            let lost = loads.route(rules, place, &owners, pop, &receipts)?;
            add(&mut ledger.overflow_loss[good], lost)?;
        }
        Ok(())
    }

    /// The day's other passes over the households in the place's order: burning, clothing and comforts.
    pub(super) fn passes(
        &mut self,
        draw: &mut DayDraw<'_>,
        day: Date,
        degree_hours: u64,
    ) -> Result<(), DataError> {
        let rules = draw.rules;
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
