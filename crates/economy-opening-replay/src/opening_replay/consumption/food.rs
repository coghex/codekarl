//! The home's meal in the year before: its plate in two parts, with the keeper's work between them (CK-793), and its table salt.
use super::{
    FoodBucket, PopHistory, add_kcal,
    draw::{DayDraw, Order},
    error, people,
};
use crate::{
    DataError, PlaceState, Rules,
    food_energy::{
        self,
        last_helping::if_hungry,
        last_resort::{self, Serving},
        plate::{DietShare, Foods, HomePlate, Needs, usual_plate},
    },
    opening_replay::Holding,
    population::Population,
    spoilage,
};
use std::cmp::Reverse;

/// What a place's homes go by at every meal of the year.
#[derive(Debug)]
pub(in crate::opening_replay) struct Kitchen {
    foods: Foods,
    /// Each home's diet, its foods in the order in which they fill their share.
    diets: Vec<Vec<DietShare>>,
}

impl Kitchen {
    pub(in crate::opening_replay) fn new(
        rules: &Rules,
        place: &PlaceState,
    ) -> Result<Self, DataError> {
        let foods = Foods::new(&rules.goods).ok_or_else(|| error("invalid historical foods"))?;
        let diets = place
            .pops
            .iter()
            .map(|pop| {
                let entries = rules
                    .diet_profiles
                    .get(&pop.kind)
                    .and_then(|profile| crate::diet_classes::profile_weights(rules, profile))
                    .ok_or_else(|| error("invalid historical diet"))?;
                let share = |entry: crate::diet_classes::WeightEntry| {
                    let mut goods = entry.members;
                    goods.sort_by_key(|&good| (Reverse(rules.goods[good].spoil_ppm), good));
                    foods.order(&mut goods);
                    DietShare {
                        weight: entry.share_pm.into(),
                        foods: goods,
                    }
                };
                Ok(entries.into_iter().map(share).collect())
            })
            .collect::<Result<_, DataError>>()?;
        Ok(Self { foods, diets })
    }

    pub(super) fn foods(&self) -> &Foods {
        &self.foods
    }
}

/// The place's latitude in ten-thousandths of a degree, and the month: the sun of a meal's day.
pub(in crate::opening_replay) type Sky = (i32, u8);

/// A home's meal from the first pass to the last.
pub(in crate::opening_replay) struct Meal {
    plate: HomePlate,
    /// What the home burns on the day.
    burn: u64,
}

impl Meal {
    /// The calories of a food on the home's plate.
    pub(in crate::opening_replay) fn on_plate(&self, good: usize) -> u64 {
        self.plate.kcal[good]
    }
}

/// The first pass: the home fills its usual plate, and takes the helpings that a need it falls short of asks for. Its food is brought home.
/// None for a home without people.
pub(in crate::opening_replay) fn begin(
    draw: &mut DayDraw<'_>,
    kitchen: &Kitchen,
    pop: usize,
    history: &mut PopHistory,
    sky: Sky,
) -> Result<Option<Meal>, DataError> {
    let invalid = || error("invalid historical meal");
    let (kcal, needs) = day_needs(draw.rules, draw.place, pop, sky)?;
    if kcal == 0 {
        return Ok(None);
    }
    let stores = draw.sources(pop, Order::Food)?;
    let there = within_reach(draw, pop, &stores, history)?;
    let usual = usual_plate(kcal, &kitchen.diets[pop], &there).ok_or_else(invalid)?;
    let mut plate = HomePlate::new(usual, needs);
    bring(draw, pop, &stores, history, &plate.kcal)?;
    let there = together(&there)?;
    if plate.hungry(&kitchen.foods, &there).ok_or_else(invalid)? {
        bring(draw, pop, &stores, history, &plate.kcal)?;
    }
    eat_of_recipes(draw, pop, history, &mut plate.kcal, kcal)?;
    Ok(Some(Meal { plate, burn: kcal }))
}

/// Fills what the plate lacks of the day's calories from the home's part of the food that its buildings keep for their recipes, in
/// proportion to what there is of each, as in play (CK-795).
fn eat_of_recipes(
    draw: &mut DayDraw<'_>,
    pop: usize,
    history: &mut PopHistory,
    plate: &mut [u64],
    day: u64,
) -> Result<(), DataError> {
    let overflow = || error("historical food overflow");
    let gap = u128::from(day).saturating_sub(plate.iter().map(|&kcal| u128::from(kcal)).sum());
    if gap == 0 {
        return Ok(());
    }
    let open = draw.recipe_food(pop)?;
    if open.is_empty() {
        return Ok(());
    }
    let away = food_energy::open_kcal(draw.rules, &open).ok_or_else(overflow)?;
    let portions = crate::apportion_food(gap.min(away.iter().sum()), &away)?;
    for (g, portion) in portions.into_iter().enumerate() {
        let portion = u64::try_from(portion).map_err(|_| overflow())?;
        if portion == 0 {
            continue;
        }
        plate[g] = plate[g].checked_add(portion).ok_or_else(overflow)?;
        let of_unit = draw.rules.goods[g].kcal;
        for (building, units) in &open {
            let lacks = plate[g].saturating_sub(history.food[g].kcal);
            let units = lacks.div_ceil(of_unit).min(units[g]);
            if units > 0 {
                let age = draw.consume_recipe_food(pop, *building, g, units)?;
                into_pantry(draw, &mut history.food[g], g, units, age)?;
            }
        }
        if history.food[g].kcal < plate[g] {
            return Err(error("a historical plate cannot be filled"));
        }
    }
    Ok(())
}

/// The third pass: second helpings of what will not keep, and the home eats its plate.
pub(in crate::opening_replay) fn finish(
    draw: &mut DayDraw<'_>,
    kitchen: &Kitchen,
    pop: usize,
    history: &mut PopHistory,
    Meal { plate, .. }: &mut Meal,
) -> Result<(), DataError> {
    let stores = draw.sources(pop, Order::Food)?;
    let there = together(&within_reach(draw, pop, &stores, history)?)?;
    let taken = plate.second(&kitchen.foods, &there);
    if taken.ok_or_else(|| error("invalid historical helping"))? {
        bring(draw, pop, &stores, history, &plate.kcal)?;
    }
    for (good, &kcal) in plate.kcal.iter().enumerate().filter(|(_, kcal)| **kcal > 0) {
        eat(&mut history.food[good], kcal)?;
        add_kcal(&mut draw.ledger.food_consumed_kcal[good], kcal.into())?;
    }
    Ok(())
}

/// What would spoil in the buildings until the next morning feeds the homes that are still hungry (CK-832). It goes into no pantry: what the
/// homes leave of the last unit of a food is thrown away. Returns the calories that each home ate that day, by pop.
pub(in crate::opening_replay) fn last_helping(
    draw: &mut DayDraw<'_>,
    kitchen: &Kitchen,
    meals: &[Option<Meal>],
) -> Result<Vec<u64>, DataError> {
    let invalid = || error("invalid historical last helping");
    let sum = |plate: &[u64]| {
        plate
            .iter()
            .try_fold(0_u64, |sum, &kcal| sum.checked_add(kcal))
    };
    let on_plate =
        |meal: &Option<Meal>| meal.as_ref().map_or(Some(0), |meal| sum(&meal.plate.kcal));
    let eaten = meals.iter().map(on_plate).collect::<Option<Vec<_>>>();
    let mut eaten = eaten.ok_or_else(invalid)?;
    let mut hungry = Vec::new();
    for (pop, meal) in meals.iter().enumerate() {
        if let Some(Meal { plate, burn }) = meal {
            let diet = &kitchen.diets[pop];
            if_hungry(&mut hungry, pop, &plate.kcal, *burn, diet).ok_or_else(invalid)?;
        }
    }
    if hungry.is_empty() {
        return Ok(eaten);
    }
    let offers = draw.would_spoil(&kitchen.foods)?;
    let helpings = offers.serve(draw.rules, hungry).ok_or_else(invalid)?;
    let mut opened = vec![0; draw.rules.goods.len()];
    for &(building, g, units) in &helpings.opened {
        draw.open_early(building, g, units)?;
        crate::opening_replay::add(&mut opened[g], units)?;
    }
    if !helpings.balance(draw.rules, &opened) {
        return Err(invalid());
    }
    for (&g, food) in &helpings.foods {
        let kcal = u128::from(opened[g]) * u128::from(draw.rules.goods[g].kcal);
        add_kcal(&mut draw.ledger.opened_food_kcal[g], kcal)?;
        add_kcal(&mut draw.ledger.food_consumed_kcal[g], food.eaten.into())?;
        add_kcal(
            &mut draw.ledger.food_pantry_discarded_kcal[g],
            food.left.into(),
        )?;
    }
    for (&pop, plate) in &helpings.plates {
        let total = sum(plate).and_then(|kcal| eaten[pop].checked_add(kcal));
        eaten[pop] = total.ok_or_else(invalid)?;
    }
    Ok(eaten)
}

/// When nothing else is left, a home that has had less than half of its burn eats grain that should have been milled first, as in play
/// (CK-895). Adds it to what each home ate that day, by pop.
pub(in crate::opening_replay) fn last_resort(
    draw: &mut DayDraw<'_>,
    homes: &mut [PopHistory],
    meals: &[Option<Meal>],
    eaten: &mut [u64],
) -> Result<(), DataError> {
    if !crate::food_plan::milling_active(draw.rules) {
        return Ok(());
    }
    for (pop, meal) in meals.iter().enumerate() {
        let Some(Meal { burn, .. }) = meal else {
            continue;
        };
        let allowance = last_resort::allowance(*burn, eaten[pop]);
        if allowance == 0 {
            continue;
        }
        let bushels = draw.grain(pop)?;
        let history = &mut homes[pop];
        let servings =
            last_resort::servings(draw.rules, allowance, |g| history.food[g].kcal, bushels)
                .ok_or_else(|| error("invalid historical last resort"))?;
        for Serving { good, open, kcal } in servings {
            let bucket = &mut history.food[good];
            if let Some((from, units)) = open {
                let age = draw.consume_grain(pop, from, good, units)?;
                into_pantry(draw, bucket, good, units, age)?;
            }
            eat(bucket, kcal)?;
            add_kcal(&mut draw.ledger.food_consumed_kcal[good], kcal.into())?;
            eaten[pop] += kcal;
        }
    }
    Ok(())
}

/// The calories of a home's day, and its need of each nutrient. A home without cohorts has the reference need for its calories.
fn day_needs(
    rules: &Rules,
    place: &PlaceState,
    pop: usize,
    (latitude, month): Sky,
) -> Result<(u64, Needs), DataError> {
    let invalid = || error("invalid historical household energy need");
    let energy = &rules.food_energy;
    let sun = food_energy::sun_millionths(energy, latitude, month).ok_or_else(invalid)?;
    let (kcal, amounts) = if place.pops[pop].cells == Population::default() {
        let kcal = super::daily_kcal(rules, place, pop)?;
        let mut amounts = [0; 6];
        for (amount, reference) in amounts.iter_mut().zip(energy.nutrient_reference) {
            let whole = i128::from(kcal) * i128::from(reference) * 1000;
            *amount = food_energy::nearest(whole, energy.nutrient_reference_kcal.into())
                .and_then(|amount| u64::try_from(amount).ok())
                .ok_or_else(invalid)?;
        }
        (kcal, amounts)
    } else {
        let burn = food_energy::household_burn(rules, place, pop).ok_or_else(invalid)?;
        let amounts = food_energy::household_needs(energy, &burn).ok_or_else(invalid)?;
        (burn.total, amounts)
    };
    Ok((kcal, Needs { amounts, sun }))
}

/// The calories of each good that the home holds, its pantry with it, and then those it may take from each store.
fn within_reach(
    draw: &DayDraw<'_>,
    pop: usize,
    stores: &[Holding],
    history: &PopHistory,
) -> Result<Vec<Vec<u64>>, DataError> {
    let goods = &draw.rules.goods;
    let mut there = Vec::with_capacity(stores.len());
    for &store in stores {
        let own = matches!(store, Holding::Pop(_));
        let mut row = vec![0; goods.len()];
        for (g, good) in goods.iter().enumerate().filter(|(_, good)| good.kcal > 0) {
            let pantry = if own { history.food[g].kcal } else { 0 };
            row[g] = draw
                .available(pop, store, g)
                .checked_mul(good.kcal)
                .and_then(|kcal| kcal.checked_add(pantry))
                .ok_or_else(|| error("historical food overflow"))?;
        }
        there.push(row);
    }
    Ok(there)
}

fn together(there: &[Vec<u64>]) -> Result<Vec<u64>, DataError> {
    let mut sum = vec![0; there.first().map_or(0, Vec::len)];
    for row in there {
        crate::opening_replay::add_stock(&mut sum, row)?;
    }
    Ok(sum)
}

/// Opens as few whole units as the plate needs beyond the pantry, from the stores in their order. They leave their store with their age.
fn bring(
    draw: &mut DayDraw<'_>,
    pop: usize,
    stores: &[Holding],
    history: &mut PopHistory,
    plate: &[u64],
) -> Result<(), DataError> {
    for (g, &kcal) in plate.iter().enumerate() {
        let of_unit = draw.rules.goods[g].kcal;
        let bucket = &mut history.food[g];
        for &store in stores {
            if bucket.kcal >= kcal {
                break;
            }
            let units = (kcal - bucket.kcal)
                .div_ceil(of_unit)
                .min(draw.available(pop, store, g));
            if units == 0 {
                continue;
            }
            let age = draw.consume(pop, store, g, units)?;
            into_pantry(draw, bucket, g, units, age)?;
        }
        if bucket.kcal < kcal {
            return Err(error("a historical plate cannot be filled"));
        }
    }
    Ok(())
}

/// Opens units that have left their store with this age into the home's pantry.
fn into_pantry(
    draw: &mut DayDraw<'_>,
    bucket: &mut FoodBucket,
    g: usize,
    units: u64,
    age: u128,
) -> Result<(), DataError> {
    let of_unit = draw.rules.goods[g].food_value();
    let (_, after) =
        spoilage::transfer_remainders((units, age), (bucket.kcal, bucket.age), units, of_unit)
            .ok_or_else(|| error("invalid historical food pantry opening"))?;
    let opened = units
        .checked_mul(of_unit)
        .ok_or_else(|| error("historical food pantry overflow"))?;
    bucket.age = after;
    bucket.kcal = bucket
        .kcal
        .checked_add(opened)
        .ok_or_else(|| error("historical food pantry overflow"))?;
    add_kcal(&mut draw.ledger.opened_food_kcal[g], opened.into())
}

fn eat(bucket: &mut FoodBucket, kcal: u64) -> Result<(), DataError> {
    let age = spoilage::moved_remainder(bucket.kcal, bucket.age, kcal)
        .ok_or_else(|| error("invalid historical food age"))?;
    bucket.kcal -= kcal;
    bucket.age -= age;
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
