//! What a home eats on one day (CK-793): fresh food past the diet's shares takes the place of food that keeps, and no need of the body
//! falls by it below its floor.
//!
//! Nothing here knows a store or a home. The year before the start and play both bring the plate, the portions and the needs.

use super::meals_and_nutrients::five_covers;
use crate::{
    Good,
    daily_recipe::keeping::is_fresh,
    diet_classes::{meal_distribution, share_out},
    spoilage,
};
use ck_sim::exact_ratio::ExactRatio;
use num_bigint::BigInt;
use std::{
    cmp::Reverse,
    collections::BTreeMap,
    ops::{Add, Div, Mul, Sub},
};

/// Vitamin C, vitamin A, iron and iodine: the needs that one nutrient fills.
const SINGLE: usize = 4;
const VITAMIN_D: usize = 4;
const CALCIUM: usize = 5;

/// What the rules say of every food, once for all homes.
#[derive(Clone, Debug)]
pub struct Foods {
    /// The parts that a thousandth of a nutrient's unit is counted in, so that every food's content for a calorie is whole.
    parts: u128,
    /// The nutrients in one calorie of each good, in those parts.
    content: Vec<[u128; 6]>,
    /// The days that each good keeps. None for a good that does not spoil, or is no food.
    days: Vec<Option<u16>>,
    fresh: Vec<bool>,
    /// The food that keeps, in the order in which it gives way.
    gives_way: Vec<usize>,
}

impl Foods {
    /// The foods among the goods. None if their common measure overflows.
    pub fn new(goods: &[Good]) -> Option<Self> {
        let parts = goods
            .iter()
            .filter(|good| good.kcal > 0)
            .try_fold(1_u128, |all, good| {
                let kcal = u128::from(good.kcal);
                (all / gcd(all, kcal)).checked_mul(kcal)
            })?;
        let mut foods = Self {
            parts,
            content: Vec::with_capacity(goods.len()),
            days: Vec::with_capacity(goods.len()),
            fresh: goods.iter().map(is_fresh).collect(),
            gives_way: Vec::new(),
        };
        for good in goods {
            let mut content = [0; 6];
            if good.kcal > 0 {
                let of_unit = [
                    good.vitamin_c_mg,
                    good.vitamin_a_ug,
                    good.iron_mg,
                    good.iodine_ug,
                    good.vitamin_d_ug,
                    good.calcium_mg,
                ];
                for (content, unit) in content.iter_mut().zip(of_unit) {
                    *content = (parts / u128::from(good.kcal))
                        .checked_mul(u128::from(unit))?
                        .checked_mul(1000)?;
                }
            }
            foods.content.push(content);
            foods.days.push(spoilage::keep_days(good.spoil_ppm)?);
        }
        foods.gives_way = (0..goods.len())
            .filter(|&good| goods[good].kcal > 0 && !foods.fresh[good])
            .collect();
        foods.gives_way.sort_by_key(|&good| {
            let days = foods.days[good].unwrap_or(u16::MAX);
            (Reverse(days), goods[good].spoil_ppm, good)
        });
        Some(foods)
    }

    /// The nutrients in one calorie of a good, in the foods' parts.
    pub(super) fn content(&self, good: usize) -> [u128; 6] {
        self.content[good]
    }

    /// The days that a food keeps, if that is less than a year.
    pub(crate) fn keeps(&self, good: usize) -> Option<u16> {
        self.days[good].filter(|&days| days < 366)
    }

    /// A day's need of one nutrient, in the foods' parts.
    pub(super) fn need(&self, needs: &Needs, nutrient: usize) -> Option<u128> {
        need(self, needs, nutrient)
    }

    pub(crate) fn are_fresh(&self) -> &[bool] {
        &self.fresh
    }

    /// The fresh foods, by their places among the goods.
    pub fn fresh(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.fresh.len()).filter(|&good| self.fresh[good])
    }

    /// Puts the foods of a diet entry in the order in which they fill it: the one that keeps fewest days first, and those that keep
    /// equally long as they stand.
    pub fn order(&self, members: &mut [usize]) {
        members.sort_by_key(|&good| self.days[good].unwrap_or(u16::MAX));
    }

    /// The part of `kcal` of a fresh food that a home takes as a helping: one part in as many as the food keeps days.
    pub(crate) fn portion(&self, good: usize, kcal: u64) -> u64 {
        kcal / u64::from(self.days[good].unwrap_or(u16::MAX))
    }
}

/// A home's needs of one day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Needs {
    /// As `household_needs` gives them, in thousandths of each nutrient's unit.
    pub amounts: [u64; 6],
    /// The sun's part of the vitamin D, in millionths.
    pub sun: i64,
}

/// The calories of each good that a home eats on one day.
pub(crate) type Plate = [u64];

/// The usual plate of a home whose diet has these shares, out of the food in `stores`, by good and in the order in which it takes from
/// them.
///
/// Each share is filled from its own foods as they stand in it, store by store. What a share cannot fill comes from the other food, in
/// proportion to what there is of each.
#[must_use]
pub fn usual_plate(kcal: u64, diet: &[DietShare], stores: &[Vec<u64>]) -> Option<Vec<u64>> {
    let goods = stores.first()?.len();
    let mut lots = Vec::new();
    for (store, foods) in stores.iter().enumerate() {
        for (good, &held) in foods.iter().enumerate().filter(|(_, held)| **held > 0) {
            lots.push((store, good, u128::from(held)));
        }
    }
    let held = lots
        .iter()
        .try_fold(0_u128, |sum, lot| sum.checked_add(lot.2))?;
    let weights: Vec<_> = diet.iter().map(|share| share.weight.into()).collect();
    let targets = share_out(kcal.into(), &weights)?;
    let mut left: Vec<_> = lots.iter().map(|lot| lot.2).collect();
    let mut rows = Vec::with_capacity(diet.len());
    let mut members = Vec::with_capacity(diet.len());
    for (share, &target) in diet.iter().zip(&targets) {
        let mut own: Vec<_> = (0..lots.len())
            .filter_map(|lot| {
                let rank = share.foods.iter().position(|&good| good == lots[lot].1)?;
                Some((lots[lot].0, rank, lot))
            })
            .collect();
        own.sort_unstable();
        let own: Vec<_> = own.into_iter().map(|(_, _, lot)| lot).collect();
        let mut row = vec![0; lots.len()];
        let mut lacks = target;
        for &lot in &own {
            row[lot] = left[lot].min(lacks);
            left[lot] -= row[lot];
            lacks -= row[lot];
        }
        rows.push(row);
        members.push(own);
    }
    let kcal = u128::from(kcal).min(held);
    let filled: Vec<_> = rows.iter().map(|row| row.iter().sum()).collect();
    let eaten = meal_distribution(kcal, &filled, &rows, &members, &left)?;
    let mut plate = vec![0_u64; goods];
    for (&(_, good, _), eaten) in lots.iter().zip(eaten) {
        plate[good] = plate[good].checked_add(u64::try_from(eaten).ok()?)?;
    }
    Some(plate)
}

/// An entry of a diet: its part of the plate, and its foods in the order in which they fill it.
#[derive(Clone, Debug)]
pub struct DietShare {
    /// Its weight in the diet.
    pub weight: u32,
    /// The foods that fill it, in order.
    pub foods: Vec<usize>,
}

/// The least that a finished plate must give of each need: all of it, or what the plate at the start gives where that is less.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Floors {
    /// Of the needs that one nutrient fills, in the foods' parts.
    single: [u128; SINGLE],
    /// Of the fifth, as a part of the need. None is all of it.
    fifth: Option<ExactRatio>,
    /// Whether a need is short.
    short: bool,
}

/// A home's plate from the first pass of a meal to the last, and what is remembered of its helpings.
#[derive(Clone, Debug)]
pub struct HomePlate {
    /// The calories of each good.
    pub kcal: Vec<u64>,
    needs: Needs,
    /// What is left of the home's portion of each food of which it took a hungry helping.
    portions: BTreeMap<usize, u64>,
}

impl HomePlate {
    /// A plate that holds these calories of each good, for a home with these needs.
    #[must_use]
    pub fn new(kcal: Vec<u64>, needs: Needs) -> Self {
        Self {
            kcal,
            needs,
            portions: BTreeMap::new(),
        }
    }

    /// Takes the hungry helpings of the first pass. `there` holds the calories of each good that the home has or may still take, what is
    /// on its plate among them. Returns whether the plate changed.
    pub fn hungry(&mut self, foods: &Foods, there: &[u64]) -> Option<bool> {
        let mut offered = Vec::new();
        for good in foods.fresh() {
            let past = there[good].checked_sub(self.kcal[good])?;
            offered.push((good, foods.portion(good, past)));
        }
        let taken = hungry_helpings(foods, &self.needs, &mut self.kcal, &offered)?;
        for &(good, kcal) in &taken {
            let portion = offered.iter().find(|row| row.0 == good)?.1;
            self.portions.insert(good, portion - kcal);
        }
        Some(!taken.is_empty())
    }

    /// Takes the second helpings of the third pass, of what is there then. Returns whether the plate changed.
    pub fn second(&mut self, foods: &Foods, there: &[u64]) -> Option<bool> {
        let mut offered = Vec::new();
        for good in foods.fresh() {
            let past = there[good].checked_sub(self.kcal[good])?;
            let portion = match self.portions.get(&good) {
                Some(&left) => left.min(past),
                None => foods.portion(good, past),
            };
            if portion > 0 {
                offered.push((good, portion));
            }
        }
        let taken = second_helpings(foods, &self.needs, &mut self.kcal, &offered)?;
        Some(!taken.is_empty())
    }
}

/// How far a plate fills each of the body's five needs, as a part of the need and past all of it too. The last is the store that calcium
/// fills, or vitamin D with the sun, by the better of the two. A home that needs nothing of a nutrient has all of it.
fn covers(foods: &Foods, needs: &Needs, plate: &Plate) -> Option<[ExactRatio; SINGLE + 1]> {
    let held = amounts(foods, plate)?;
    let part = |nutrient: usize| {
        let need = need(foods, needs, nutrient)?;
        Some(if need == 0 {
            ExactRatio::ONE
        } else {
            ExactRatio::from_unsigned(held[nutrient], need)
        })
    };
    let parts = [part(0)?, part(1)?, part(2)?, part(3)?, part(4)?, part(5)?];
    let sun = ExactRatio::from_signed(needs.sun.into(), 1_000_000);
    Some(five_covers(parts, sun))
}

fn amounts(foods: &Foods, plate: &Plate) -> Option<[u128; 6]> {
    let mut held = [0_u128; 6];
    for (&kcal, content) in plate.iter().zip(&foods.content) {
        if kcal > 0 {
            for (held, content) in held.iter_mut().zip(content) {
                *held = held.checked_add(content.checked_mul(kcal.into())?)?;
            }
        }
    }
    Some(held)
}

/// A need of one nutrient in the foods' parts.
fn need(foods: &Foods, needs: &Needs, nutrient: usize) -> Option<u128> {
    u128::from(needs.amounts[nutrient]).checked_mul(foods.parts)
}

fn floors(foods: &Foods, needs: &Needs, plate: &Plate) -> Option<Floors> {
    let held = amounts(foods, plate)?;
    let mut floors = Floors {
        single: [0; SINGLE],
        fifth: None,
        short: false,
    };
    for (nutrient, floor) in floors.single.iter_mut().enumerate() {
        let need = need(foods, needs, nutrient)?;
        *floor = need.min(held[nutrient]);
        floors.short |= held[nutrient] < need;
    }
    // Mostly the calcium is enough, and nothing else has to be reckoned.
    if held[CALCIUM] < need(foods, needs, CALCIUM)? {
        let [.., fifth] = covers(foods, needs, plate)?;
        if fifth < ExactRatio::ONE {
            floors.fifth = Some(fifth);
            floors.short = true;
        }
    }
    Some(floors)
}

/// The least of vitamin D or calcium, by itself, that fills the floor of the fifth need, in parts of `by` calories.
fn fifth_floor(
    foods: &Foods,
    needs: &Needs,
    floors: &Floors,
    nutrient: usize,
    by: u64,
) -> Option<BigInt> {
    let whole = BigInt::from(need(foods, needs, nutrient)?) * by;
    let sun = if nutrient == VITAMIN_D { needs.sun } else { 0 };
    if let Some(part) = &floors.fifth {
        let part = part.clone() - ExactRatio::from_signed(sun.into(), 1_000_000);
        return Some((part * ExactRatio::from_integer(whole)).ceil().to_integer());
    }
    let parts = whole * (1_000_000 - sun).max(0);
    Some((parts + 999_999) / 1_000_000)
}

/// The hungry helpings of the first pass (rule 6): of the fresh food in `portions`, what helps the home with a need that its usual plate
/// leaves short, the best for its calories first, each fitted to the plate as the one before left it.
///
/// Changes the plate and returns the calories taken, by good.
fn hungry_helpings(
    foods: &Foods,
    needs: &Needs,
    plate: &mut Plate,
    portions: &[(usize, u64)],
) -> Option<Vec<(usize, u64)>> {
    let floors = floors(foods, needs, plate)?;
    if !floors.short {
        return Some(Vec::new());
    }
    let mut ranked = Vec::new();
    for &(good, kcal) in portions {
        let mut trial = plate.to_vec();
        if let Some((_, worth)) = helping(foods, needs, &floors, &mut trial, good, kcal)? {
            ranked.push((Reverse(worth), foods.days[good], good, kcal));
        }
    }
    ranked.sort();
    let mut taken = Vec::new();
    for (_, _, good, kcal) in ranked {
        let mut trial = plate.to_vec();
        if let Some((kcal, _)) = helping(foods, needs, &floors, &mut trial, good, kcal)? {
            plate.copy_from_slice(&trial);
            taken.push((good, kcal));
        }
    }
    Some(taken)
}

/// One hungry helping on a plate: its calories, and what it adds to the short needs for each of them. None if it adds nothing.
#[expect(
    clippy::option_option,
    reason = "The outer option is failed arithmetic; the inner one is a helping that is not worth taking."
)]
fn helping(
    foods: &Foods,
    needs: &Needs,
    floors: &Floors,
    plate: &mut Plate,
    good: usize,
    kcal: u64,
) -> Option<Option<(u64, ExactRatio)>> {
    let before = covers(foods, needs, plate)?;
    let taken = fit(foods, needs, floors, plate, &[(good, kcal)], kcal)?;
    if taken == 0 {
        return Some(None);
    }
    let after = covers(foods, needs, plate)?;
    let mut gain = ExactRatio::ZERO;
    for (before, after) in before.into_iter().zip(after) {
        gain = gain + after.min(ExactRatio::ONE) - before.min(ExactRatio::ONE);
    }
    Some((gain > ExactRatio::ZERO).then(|| (taken, gain / ExactRatio::from(taken))))
}

/// The food that a home has at home for a gap on its plate, by good.
pub(crate) struct Larder {
    /// What no entry of its diet has claimed.
    pub(crate) unclaimed: Vec<u128>,
    /// What the entries have left of theirs.
    pub(crate) spare: Vec<u128>,
}

/// Fills `gap` calories that the entries of a plate lack, as far as the plate is short of a need and a food at home has it (CK-797): the
/// best for its calories first, each as far as it still helps. What no entry has claimed of a food goes first.
///
/// Changes the plate and the larder, and returns the calories taken.
pub(crate) fn mend_gap(
    foods: &Foods,
    needs: &Needs,
    plate: &mut Plate,
    larder: &mut Larder,
    gap: u64,
) -> Option<u64> {
    if gap == 0
        || covers(foods, needs, plate)?
            .iter()
            .all(|part| *part >= ExactRatio::ONE)
    {
        return Some(0);
    }
    let mut ranked = Vec::new();
    for good in 0..plate.len() {
        let there = larder.unclaimed[good].checked_add(larder.spare[good])?;
        let most = u64::try_from(there).unwrap_or(u64::MAX).min(gap);
        if let Some((_, worth)) = mending(foods, needs, plate, good, most)? {
            let days = foods.days[good].unwrap_or(u16::MAX);
            ranked.push((Reverse(worth), days, good, most));
        }
    }
    ranked.sort();
    let mut left = gap;
    for (_, _, good, most) in ranked {
        let Some((kcal, _)) = mending(foods, needs, plate, good, most.min(left))? else {
            continue;
        };
        plate[good] = plate[good].checked_add(kcal)?;
        left -= kcal;
        let first = larder.unclaimed[good].min(kcal.into());
        larder.unclaimed[good] -= first;
        larder.spare[good] -= u128::from(kcal) - first;
    }
    Some(gap - left)
}

/// A helping of one food for a gap on a plate, of no more than `most` calories: the fewest that bring to the need all that the plate lacks
/// and the food has, and what each of them adds to those needs. None if it adds nothing.
#[expect(
    clippy::option_option,
    reason = "The outer option is failed arithmetic; the inner one is a helping that is not worth taking."
)]
fn mending(
    foods: &Foods,
    needs: &Needs,
    plate: &Plate,
    good: usize,
    most: u64,
) -> Option<Option<(u64, ExactRatio)>> {
    let content = &foods.content[good];
    if most == 0 || content.iter().all(|&content| content == 0) {
        return Some(None);
    }
    let before = covers(foods, needs, plate)?;
    let held = amounts(foods, plate)?;
    let mut wanted = 0;
    for nutrient in 0..SINGLE {
        if before[nutrient] < ExactRatio::ONE && content[nutrient] > 0 {
            let lacks = need(foods, needs, nutrient)?.checked_sub(held[nutrient])?;
            wanted = wanted.max(lacks.div_ceil(content[nutrient]));
        }
    }
    if before[SINGLE] < ExactRatio::ONE {
        // By whichever of its two ways takes fewer calories.
        let whole = Floors {
            single: [0; SINGLE],
            fifth: None,
            short: true,
        };
        let mut fewest = None;
        for nutrient in [VITAMIN_D, CALCIUM] {
            if content[nutrient] > 0 {
                let floor = fifth_floor(foods, needs, &whole, nutrient, 1)?;
                let lacks = u128::try_from(floor).ok()?.checked_sub(held[nutrient])?;
                let kcal = lacks.div_ceil(content[nutrient]);
                fewest = Some(fewest.map_or(kcal, |fewest: u128| fewest.min(kcal)));
            }
        }
        wanted = wanted.max(fewest.unwrap_or(0));
    }
    let kcal = u64::try_from(wanted).unwrap_or(u64::MAX).min(most);
    if kcal == 0 {
        return Some(None);
    }
    let mut fuller = plate.to_vec();
    fuller[good] = fuller[good].checked_add(kcal)?;
    let mut gain = ExactRatio::ZERO;
    for (before, after) in before.into_iter().zip(covers(foods, needs, &fuller)?) {
        gain = gain + after.min(ExactRatio::ONE) - before.min(ExactRatio::ONE);
    }
    Some((gain > ExactRatio::ZERO).then(|| (kcal, gain / ExactRatio::from(kcal))))
}

/// The second helpings of the third pass (rules 4 and 5), which count together as one food. What the plate gives now is their floor.
///
/// Changes the plate and returns the calories taken, by good: of each portion the same part. Each is a whole number of calories, so the
/// plate is weighed again with them on it, and where a floor is missed by that, fewer are asked for: first by ever larger steps, and then
/// by halves back towards the fewest that missed it.
///
/// So the helpings are the largest that fit to within the rounding, and not always the very largest: a somewhat larger one may hold the
/// floors where one between them does not. This is a named exception to CK-793 rule 5e. It costs no home a nutrient or a meal, and the
/// search for the very largest would take time at every supper.
fn second_helpings(
    foods: &Foods,
    needs: &Needs,
    plate: &mut Plate,
    portions: &[(usize, u64)],
) -> Option<Vec<(usize, u64)>> {
    let floors = floors(foods, needs, plate)?;
    let before = plate.to_vec();
    let weights: Vec<_> = portions.iter().map(|&(_, kcal)| kcal.into()).collect();
    let asked = asked(portions)?;
    // The calories of at most `most` that find room, the plate with them, and whether it has every floor.
    let serve = |most| {
        let mut fuller = before.clone();
        let taken = fit(foods, needs, &floors, &mut fuller, portions, most)?;
        for (&(good, _), share) in portions.iter().zip(share_out(taken.into(), &weights)?) {
            fuller[good] = before[good].checked_add(u64::try_from(share).ok()?)?;
        }
        // None, all that was asked, or one food alone is whole by itself.
        let whole = taken == 0
            || taken == asked
            || portions.len() == 1
            || holds(foods, needs, &floors, &fuller)?;
        Some((taken, fuller, whole))
    };
    let (mut taken, mut fullest, mut whole) = serve(asked)?;
    let mut missed = taken;
    let mut fewer = 1_u64;
    while !whole {
        missed = taken;
        (taken, fullest, whole) = serve(taken.saturating_sub(fewer))?;
        fewer = fewer.saturating_mul(2);
    }
    while missed - taken > 1 {
        let half = taken + (missed - taken) / 2;
        match serve(half)? {
            (more, fuller, true) if more > taken => (taken, fullest) = (more, fuller),
            _ => missed = half,
        }
    }
    plate.copy_from_slice(&fullest);
    let helpings = portions
        .iter()
        .map(|&(good, _)| (good, plate[good] - before[good]));
    Some(helpings.filter(|&(_, kcal)| kcal > 0).collect())
}

fn asked(helpings: &[(usize, u64)]) -> Option<u64> {
    helpings
        .iter()
        .try_fold(0_u64, |sum, &(_, kcal)| sum.checked_add(kcal))
}

/// Whether a finished plate has every floor.
fn holds(foods: &Foods, needs: &Needs, floors: &Floors, plate: &Plate) -> Option<bool> {
    let held = amounts(foods, plate)?;
    if held
        .iter()
        .zip(&floors.single)
        .any(|(held, floor)| held < floor)
    {
        return Some(false);
    }
    if held[CALCIUM] >= need(foods, needs, CALCIUM)? {
        return Some(true);
    }
    let [.., fifth] = covers(foods, needs, plate)?;
    Some(fifth >= *floors.fifth.as_ref().unwrap_or(&ExactRatio::ONE))
}

/// Lets the food that keeps give way to `helpings`, taken together, for at most `most` of their calories and as far as the finished plate
/// has every floor.
///
/// Returns how many of their calories find room. A single helping is put on the plate; several are left to the caller to share out.
fn fit(
    foods: &Foods,
    needs: &Needs,
    floors: &Floors,
    plate: &mut Plate,
    helpings: &[(usize, u64)],
    most: u64,
) -> Option<u64> {
    let asked = asked(helpings)?;
    if asked == 0 || most == 0 {
        return Some(0);
    }
    // The largest sum that can come up: the plate and all helpings of the richest food, by the calories of the helpings.
    let eaten = plate
        .iter()
        .try_fold(asked, |sum, &kcal| sum.checked_add(kcal))?;
    let richest = foods.content.iter().flatten().max().copied().unwrap_or(0);
    let needed = u128::from(needs.amounts.into_iter().max()?).checked_mul(foods.parts)?;
    let small = richest
        .checked_mul(eaten.into())
        .map(|sum| sum.max(needed))
        .and_then(|sum| sum.checked_mul(asked.into()))
        .and_then(|sum| sum.checked_mul(4))
        .is_some_and(|sum| i128::try_from(sum).is_ok());
    let taken = if small {
        give_way::<i128>(foods, needs, floors, plate, helpings, (asked, most))?
    } else {
        give_way::<BigInt>(foods, needs, floors, plate, helpings, (asked, most))?
    };
    if let [(good, _)] = helpings {
        plate[*good] = plate[*good].checked_add(taken)?;
    }
    Some(taken)
}

/// A whole number of the fitting: as a rule the machine's, and one without bounds for homes too large for that.
trait Whole:
    Clone
    + Ord
    + From<u64>
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
{
    fn of(value: u128) -> Option<Self>;
    fn of_big(value: BigInt) -> Option<Self>;
    fn to_kcal(&self) -> Option<u64>;
}

impl Whole for i128 {
    fn of(value: u128) -> Option<Self> {
        value.try_into().ok()
    }
    fn of_big(value: BigInt) -> Option<Self> {
        value.try_into().ok()
    }
    fn to_kcal(&self) -> Option<u64> {
        u64::try_from(*self).ok()
    }
}

impl Whole for BigInt {
    fn of(value: u128) -> Option<Self> {
        Some(value.into())
    }
    fn of_big(value: BigInt) -> Option<Self> {
        Some(value)
    }
    fn to_kcal(&self) -> Option<u64> {
        u64::try_from(self).ok()
    }
}

/// One nutrient of the plate while food gives way, counted in parts of a helping's calories.
struct Line<N> {
    nutrient: usize,
    held: N,
    /// The least that fills the floor, or None where nothing is needed of it.
    floor: Option<N>,
    /// What the helpings give for each of their calories.
    helping: N,
}

impl<N: Whole> Line<N> {
    /// What the plate gains for each calorie of `content` that gives way. It is less than nothing where that food is the richer.
    fn gain(&self, content: &N, asked: &N) -> N {
        self.helping.clone() - content.clone() * asked.clone()
    }

    /// The most of `most` calories that may give way with the floor held at the end, or None if no amount holds it.
    fn most(&self, gain: &N, most: u64) -> Option<u64> {
        let Some(floor) = &self.floor else {
            return Some(most);
        };
        let nothing = N::from(0);
        let short = *floor > self.held;
        if *gain >= nothing {
            // More and more of it: where the floor is not held now, all that may give way is the likeliest to hold it.
            let end = self.held.clone() + gain.clone() * N::from(most);
            return (!short || end >= *floor).then_some(most);
        }
        if short {
            return None;
        }
        let room = (self.held.clone() - floor.clone()) / (nothing - gain.clone());
        // More room than calories asked is all of them.
        Some(room.to_kcal().map_or(most, |room| room.min(most)))
    }
}

fn give_way<N: Whole>(
    foods: &Foods,
    needs: &Needs,
    floors: &Floors,
    plate: &mut Plate,
    helpings: &[(usize, u64)],
    (asked, most): (u64, u64),
) -> Option<u64> {
    // One helping is its own food. Several are one food whose content is reckoned for all their calories.
    let by = if helpings.len() == 1 { 1 } else { asked };
    let held = amounts(foods, plate)?;
    let mut lines = Vec::with_capacity(6);
    for (nutrient, &held) in held.iter().enumerate() {
        let floor = if needs.amounts[nutrient] == 0 {
            None
        } else if nutrient < SINGLE {
            Some(N::of(floors.single[nutrient])? * N::from(by))
        } else {
            Some(N::of_big(fifth_floor(foods, needs, floors, nutrient, by)?)?)
        };
        let mut helping = N::from(0);
        for &(good, kcal) in helpings {
            let weight = if helpings.len() == 1 { 1 } else { kcal };
            helping = helping + N::of(foods.content[good][nutrient])? * N::from(weight);
        }
        lines.push(Line {
            nutrient,
            held: N::of(held)? * N::from(by),
            floor,
            helping,
        });
    }
    let by = N::from(by);
    let mut left = most;
    for &good in &foods.gives_way {
        if left == 0 {
            break;
        }
        let most = plate[good].min(left);
        if most == 0 {
            continue;
        }
        let gains = lines
            .iter()
            .map(|line| Some(line.gain(&N::of(foods.content[good][line.nutrient])?, &by)))
            .collect::<Option<Vec<_>>>()?;
        let mut rows = lines.iter().zip(&gains);
        let singles = rows
            .by_ref()
            .take(SINGLE)
            .try_fold(most, |most, (line, gain)| line.most(gain, most));
        // The fifth need is reckoned once by each of the two that may fill it, and the larger amount is taken.
        let gives =
            singles.and_then(|most| rows.filter_map(|(line, gain)| line.most(gain, most)).max());
        let Some(gives) = gives.filter(|&gives| gives > 0) else {
            continue;
        };
        for (line, gain) in lines.iter_mut().zip(gains) {
            line.held = line.held.clone() + gain * N::from(gives);
        }
        plate[good] -= gives;
        left -= gives;
    }
    Some(most - left)
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[cfg(test)]
#[path = "plate_tests.rs"]
mod tests;
