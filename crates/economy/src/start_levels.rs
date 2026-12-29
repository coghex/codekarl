//! What a place needs and orders for a year, and how the opening fills a building's levels by it.
//!
//! A place has two needs, food and fuel, and a yearly order for every good its people want. A level
//! is given a method by the first rule that gives one: an unmet need, then the empty orders, then
//! one more year of both, then the first food method with room (economy design §3.4).
//!
//! The food need has two halves, calories and the six nutrients of the meal. A food level goes to the
//! method whose level adds most to them for each worker, with fresh food counted only as far as the
//! place's people eat it in the month it arrives (CK-660). Where no level adds to it and the people are
//! still hungry, a building turns to the fresh food that hungry people eat (CK-701).

use std::{cmp::Ordering, collections::BTreeMap};

use super::{
    BuildingType, DataError, FOOD_NEED, FUEL_NEED, Good, Method, PopState, RecipeInput, Rules,
    bigint::product, diet_classes, food_energy, missing_data, production_season, spoilage,
};

pub(crate) mod clothing;
pub(crate) mod keeping;
use keeping::Keeping;

/// The yearly count of days the opening's needs and orders are worked for.
pub(super) const YEAR_DAYS: u128 = 365;

const FOOD: usize = 0;
const FUEL: usize = 1;

/// The nutrients the meal tracks, in its order: vitamin C, vitamin A, iron, iodine, vitamin D and calcium.
const NUTRIENTS: usize = 6;
const VITAMIN_D: usize = 4;

/// The days of each month of the opening's 365-day year.
pub(super) const MONTH_DAYS: [u16; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// A food that keeps fewer days than this is fresh.
pub(crate) const KEEPS_DAYS: u16 = 30;

/// One level's yearly output as the start works it out, by good index, in whole units.
pub(super) type LevelOutput = Vec<(usize, u128)>;

/// A method that has room for the next level, with what that level would make.
#[derive(Clone)]
pub(super) struct Candidate {
    /// Index of the method in its building.
    pub(super) index: usize,
    /// The terrain a land level would use.
    pub(super) terrain: Option<String>,
    /// The level's yearly output.
    pub(super) output: LevelOutput,
    /// Output displaced by this pick's shared processors.
    pub(super) removed: LevelOutput,
    /// Processor methods placed together with this herding pick.
    pub(super) accompanies: Vec<usize>,
    /// The cells of a level that takes ground beyond the place's land.
    pub(super) cut: Option<crate::ore_claims::across_water::CutLevel>,
    /// What a level burns that makes its goods from fuel alone.
    pub(super) burnt: Option<Burnt>,
    /// Set where one of the levels keeps fresh food (CK-775).
    pub(super) keeps: Option<Keeps>,
    /// The people it would have.
    pub(super) crew: crate::opening_hands::Crew,
}

/// A candidate with a level that keeps fresh food: the last of its companions with what it makes and burns, where that one makes another
/// input of the keeping work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Keeps {
    pub(super) supplier: Option<(usize, LevelOutput, Burnt)>,
}

impl Candidate {
    /// Whether somebody would do the work of a food that the level itself gives, if it gives any.
    fn has_hands_for_food(&self, rules: &Rules, method: &Method) -> bool {
        let Some(hands) = self.crew.hands.first() else {
            return true;
        };
        let mut foods = rules
            .goods
            .iter()
            .filter(|good| good.kcal > 0 && method.annual_output.contains_key(&good.id))
            .peekable();
        foods.peek().is_none() || foods.any(|good| hands.making(method, &good.id).0 > 0)
    }
}

/// What a level that works with fuel alone takes in a year (CK-697).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Burnt {
    /// Its fuel and the wood of its containers, in thousandths of a fuel unit.
    pub(super) fuel: u128,
    /// Its containers, in thousandths.
    pub(super) containers: u128,
}

/// Food provided so far, before the rooms and the stores cut it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Food {
    /// Calories and nutrients of what the herds give, and the sun's vitamin D: counted whole.
    kcal: u128,
    nutrients: [u128; NUTRIENTS],
    /// The units of each fresh good arriving in each month, in the order of `Nourishment::fresh`.
    fresh: Vec<[u128; 12]>,
    /// The units of each that keeping work gives besides in each month, eaten after the others of its room (CK-780).
    besides: Vec<[u128; 12]>,
    /// The units of every other good that a level makes, by good index.
    kept: Vec<u128>,
}

/// The calories and nutrients that count towards the food need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counted {
    kcal: u128,
    nutrients: [u128; NUTRIENTS],
}

impl Counted {
    const NOTHING: Self = Self {
        kcal: 0,
        nutrients: [0; NUTRIENTS],
    };

    /// This and `more` together.
    fn with(mut self, more: &Self) -> Self {
        self.kcal = self.kcal.saturating_add(more.kcal);
        for (total, amount) in self.nutrients.iter_mut().zip(more.nutrients) {
            *total = total.saturating_add(amount);
        }
        self
    }

    /// The part of this that comes with `eaten` of its calories, its nutrients in the same proportion.
    fn eaten(self, eaten: u128) -> Self {
        if eaten >= self.kcal {
            return self;
        }
        Self {
            kcal: eaten,
            nutrients: self
                .nutrients
                .map(|amount| amount.saturating_mul(eaten) / self.kcal),
        }
    }
}

/// A building's share of what is left to do: its units left free when its division begins, out of those
/// of the food buildings not yet divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Share {
    free: u128,
    left: u128,
}

impl Share {
    /// The part of `target` the building works to, when the place had `base` of it as its division began.
    fn part(self, base: u128, target: u128) -> u128 {
        let base = base.min(target);
        base + (target - base).saturating_mul(self.free) / self.left.max(1)
    }
}

/// A building's own part of the place's calories and of each order, which it fills before it works for the
/// whole place (CK-669).
#[derive(Clone, Debug, PartialEq, Eq)]
struct OwnPart {
    kcal: u128,
    order: Vec<u128>,
    /// What the keeping levels used of each good when its division began: its order holds that (CK-775).
    used: BTreeMap<usize, u128>,
    /// Its part of one year's calories, whatever raise is in force (CK-701).
    year_kcal: u128,
}

/// The fresh goods, by good index, each with the index of its one room, and the diet entry of each room.
type FreshGoods = (Vec<(usize, usize)>, Vec<String>);

/// The food need as the division of the food work counts it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Nourishment {
    /// The fresh goods, by good index, each with the index of its one room.
    fresh: Vec<(usize, usize)>,
    /// What the place's people eat of each room's diet entry in each month, in kcal.
    rooms: Vec<[u128; 12]>,
    /// The goods whose order a raise leaves alone: table salt and every fresh one, but the meat and milk of the herds only in the
    /// real placing.
    unraised: Vec<usize>,
    /// One year's need of each nutrient, and the need being worked to.
    need: [u128; NUTRIENTS],
    target: [u128; NUTRIENTS],
    /// What the place's people store of each good, by good index, and the years being worked to: a store for each.
    stores: Vec<u128>,
    years: u128,
    /// The vitamin D one year of sun gives.
    sun: u128,
    food: Food,
    /// What was counted of each nutrient, up to its target, when the building's division began, and its share.
    base: [u128; NUTRIENTS],
    share: Share,
}

fn nutrients_of(good: &Good) -> [u64; NUTRIENTS] {
    [
        good.vitamin_c_mg,
        good.vitamin_a_ug,
        good.iron_mg,
        good.iodine_ug,
        good.vitamin_d_ug,
        good.calcium_mg,
    ]
}

/// The part of a year that falls in a month, counted from 0, and the whole it is a part of: by the season of that name, else
/// by the days.
pub(super) fn month_part(rules: &Rules, season: &str, month: usize) -> (u128, u128) {
    match rules.seasons.get(season) {
        Some(shares) => (u128::from(shares[month]), 1000),
        None => (u128::from(MONTH_DAYS[month]), YEAR_DAYS),
    }
}

/// The part of a year's `units` that arrives in each month: by the season of that name, else evenly by the days.
pub(super) fn by_month(rules: &Rules, season: &str, units: u128) -> [u128; 12] {
    std::array::from_fn(|month| {
        let (part, whole) = month_part(rules, season, month);
        units.saturating_mul(part) / whole
    })
}

/// The calories and nutrients of `units` of a good.
fn food_of(good: &Good, units: u128) -> Counted {
    Counted {
        kcal: units.saturating_mul(u128::from(good.kcal)),
        nutrients: nutrients_of(good).map(|each| units.saturating_mul(u128::from(each))),
    }
}

/// A gain in millionths of one year's need, rounded towards minus infinity.
fn share(before: u128, after: u128, cap: u128, need: u128) -> i128 {
    if need == 0 {
        return 0;
    }
    let capped = |amount: u128| i128::try_from(amount.min(cap)).unwrap_or(i128::MAX);
    (capped(after) - capped(before))
        .saturating_mul(1_000_000)
        .div_euclid(i128::try_from(need).unwrap_or(i128::MAX))
}

/// The fresh goods with their rooms, and the diet entry of each room. A good's room is the entry
/// that names it, else the first class entry by id that holds it.
pub(super) fn fresh_goods(rules: &Rules) -> Result<FreshGoods, DataError> {
    let mut entry_of = vec![None::<(bool, String)>; rules.goods.len()];
    for (kind, profile) in &rules.diet_profiles {
        let invalid = || missing_data(format!("diet_profiles.{kind}"), "invalid entry");
        let order = diet_classes::profile_order(rules, profile).ok_or_else(invalid)?;
        let weights = diet_classes::profile_weights(rules, profile).ok_or_else(invalid)?;
        for (entry, weight) in order.into_iter().zip(weights) {
            for good in weight.members {
                let found = (entry.class, entry.id.clone());
                if entry_of[good].as_ref().is_none_or(|held| found < *held) {
                    entry_of[good] = Some(found);
                }
            }
        }
    }
    let mut fresh = Vec::new();
    let mut entries = Vec::<String>::new();
    for (index, (good, entry)) in rules.goods.iter().zip(entry_of).enumerate() {
        let Some((_, entry)) = entry else { continue };
        let keeps = spoilage::keep_days(good.spoil_ppm)
            .ok_or_else(|| missing_data(format!("goods.{}.spoil_ppm", good.id), "invalid rate"))?;
        if good.kcal == 0 || keeps.is_none_or(|days| days >= KEEPS_DAYS) {
            continue;
        }
        let room = entries.iter().position(|held| *held == entry);
        fresh.push((index, room.unwrap_or(entries.len())));
        if room.is_none() {
            entries.push(entry);
        }
    }
    Ok((fresh, entries))
}

impl Nourishment {
    /// The nutrition need, the rooms for fresh food and the sun's vitamin D of `pops` at a latitude.
    fn new(rules: &Rules, pops: &[PopState], latitude_e4: i32) -> Result<Self, DataError> {
        let overflow = || missing_data("projection".to_owned(), "nutrition need overflow");
        let (fresh, entries) = fresh_goods(rules)?;
        let mut rooms = vec![[0_u128; 12]; entries.len()];
        for shares in Self::shares_by_kind(rules, pops)?.values() {
            for (room, share) in rooms.iter_mut().zip(shares) {
                for (total, kcal) in room.iter_mut().zip(share) {
                    *total = total.checked_add(*kcal).ok_or_else(overflow)?;
                }
            }
        }
        let everyone = pops
            .iter()
            .map(|pop| u128::from(pop.workers) + u128::from(pop.dependents))
            .sum::<u128>();
        let mut need = [0; NUTRIENTS];
        for (need, reference) in need.iter_mut().zip(rules.food_energy.nutrient_reference) {
            *need = everyone
                .checked_mul(u128::from(reference) * YEAR_DAYS)
                .ok_or_else(overflow)?;
        }
        let mut sun = 0_u128;
        for (month, days) in (1_u8..).zip(MONTH_DAYS) {
            let part = food_energy::sun_millionths(&rules.food_energy, latitude_e4, month)
                .and_then(|part| u128::try_from(part).ok())
                .ok_or_else(|| missing_data("latitude_e4".to_owned(), "no sun at this latitude"))?;
            sun += everyone
                .checked_mul(
                    u128::from(rules.food_energy.nutrient_reference[VITAMIN_D]) * u128::from(days),
                )
                .and_then(|daily| daily.checked_mul(part))
                .ok_or_else(overflow)?
                / 1_000_000;
        }
        let unraised = fresh
            .iter()
            .map(|(good, _)| *good)
            .filter(|good| !from_herds(rules, &rules.goods[*good].id))
            .chain(rules.goods.iter().position(food_energy::is_table_salt))
            .collect();
        let mut nutrients = [0; NUTRIENTS];
        nutrients[VITAMIN_D] = sun;
        let stores = rules
            .goods
            .iter()
            .map(|good| {
                everyone
                    .checked_mul(u128::from(good.pop_limit_milli))
                    .map(|milli| milli / 1000)
                    .ok_or_else(overflow)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            food: Food {
                kcal: 0,
                nutrients,
                fresh: vec![[0; 12]; fresh.len()],
                besides: vec![[0; 12]; fresh.len()],
                kept: vec![0; rules.goods.len()],
            },
            fresh,
            rooms,
            unraised,
            need,
            target: need,
            stores,
            years: 1,
            sun,
            base: [0; NUTRIENTS],
            share: Share { free: 1, left: 1 },
        })
    }

    /// What the people of each kind among `pops` eat of each room's diet entry in each month, in kcal.
    fn shares_by_kind(
        rules: &Rules,
        pops: &[PopState],
    ) -> Result<BTreeMap<String, Vec<[u128; 12]>>, DataError> {
        let overflow = || missing_data("projection".to_owned(), "nutrition need overflow");
        let (_, entries) = fresh_goods(rules)?;
        let mut kinds = BTreeMap::<String, Vec<[u128; 12]>>::new();
        for pop in pops {
            let people = u128::from(pop.workers) + u128::from(pop.dependents);
            let profile = rules.diet_profiles.get(&pop.kind).ok_or_else(|| {
                missing_data(format!("diet_profiles.{}", pop.kind), "profile is missing")
            })?;
            let rooms = kinds
                .entry(pop.kind.clone())
                .or_insert_with(|| vec![[0; 12]; entries.len()]);
            for (room, entry) in rooms.iter_mut().zip(&entries) {
                let weight = u128::from(profile.get(entry).copied().unwrap_or(0));
                for (kcal, days) in room.iter_mut().zip(MONTH_DAYS) {
                    let eaten = people
                        .checked_mul(2400 * u128::from(days) * weight)
                        .ok_or_else(overflow)?
                        / 1000;
                    *kcal = kcal.checked_add(eaten).ok_or_else(overflow)?;
                }
            }
        }
        Ok(kinds)
    }

    /// Add `output` to `food`, or take it away. What `method` makes is kept by good, its fresh goods by the
    /// month they arrive; without a method everything is counted whole, as a herd's output is in the trials that fix the herds.
    fn change(
        &self,
        rules: &Rules,
        food: &mut Food,
        method: Option<&Method>,
        output: &LevelOutput,
        add: bool,
    ) {
        let apply = |total: &mut u128, amount: u128| {
            *total = if add {
                total.saturating_add(amount)
            } else {
                total.saturating_sub(amount)
            };
        };
        for (good_index, units) in output {
            let good = &rules.goods[*good_index];
            let Some(method) = method else {
                apply(&mut food.kcal, units.saturating_mul(u128::from(good.kcal)));
                for (total, each) in food.nutrients.iter_mut().zip(nutrients_of(good)) {
                    apply(total, units.saturating_mul(u128::from(each)));
                }
                continue;
            };
            let fresh = self.fresh.iter().position(|(good, _)| good == good_index);
            if let Some(fresh) = fresh {
                let months = by_month(rules, production_season(method, &good.id), *units);
                for (total, units) in food.fresh[fresh].iter_mut().zip(months) {
                    apply(total, units);
                }
            } else {
                apply(&mut food.kept[*good_index], *units);
            }
        }
    }

    /// What of `food` counts: the whole of what was provided without a method, each month's fresh food up to its room,
    /// with its nutrients in the same proportion, and every other food up to the people's stores of it.
    fn count(&self, rules: &Rules, food: &Food) -> Counted {
        self.count_for_years(rules, food, self.years)
    }

    /// As `count`, with the stores of `years`.
    fn count_for_years(&self, rules: &Rules, food: &Food, years: u128) -> Counted {
        let mut counted = Counted {
            kcal: food.kcal,
            nutrients: food.nutrients,
        };
        for ((good, units), store) in rules.goods.iter().zip(&food.kept).zip(&self.stores) {
            let units = (*units).min(store.saturating_mul(years));
            counted = counted.with(&food_of(good, units));
        }
        for (room, months) in self.rooms.iter().enumerate() {
            for (month, room_kcal) in months.iter().enumerate() {
                let (eaten, _) = self.shared_out(rules, food, (room, *room_kcal), month);
                counted = counted.with(&eaten);
            }
        }
        counted
    }

    /// What is eaten of the fresh food of a room of so many kcal in a month, and what is past it. What keeping work gives besides comes
    /// after the rest.
    fn shared_out(
        &self,
        rules: &Rules,
        food: &Food,
        (room, kcal): (usize, u128),
        month: usize,
    ) -> (Counted, Counted) {
        let first = self.arriving(rules, &food.fresh, room, month);
        let then = self.arriving(rules, &food.besides, room, month);
        let eaten = first.eaten(kcal);
        let eaten = eaten.with(&then.eaten(kcal - eaten.kcal));
        let mut past = first.with(&then);
        past.kcal -= eaten.kcal;
        for (total, eaten) in past.nutrients.iter_mut().zip(eaten.nutrients) {
            *total -= eaten;
        }
        (eaten, past)
    }

    /// The food of one room among these `units` of each fresh good that arrives in a month.
    fn arriving(&self, rules: &Rules, units: &[[u128; 12]], room: usize, month: usize) -> Counted {
        self.fresh
            .iter()
            .zip(units)
            .filter(|((_, held), _)| *held == room)
            .fold(Counted::NOTHING, |total, ((good, _), units)| {
                total.with(&food_of(&rules.goods[*good], units[month]))
            })
    }

    /// The calories of `food` that people who need `need` of them a year eat in a year, and what of the fresh food
    /// among them is past its room (CK-701). It is reckoned for one year, whatever raise is in force: the
    /// hunger is what the year's counted food leaves of the need, and each month has its days' part of it.
    fn eaten_by_the_hungry(&self, rules: &Rules, food: &Food, need: u128) -> (u128, Counted) {
        let year = self.count_for_years(rules, food, 1).kcal;
        let extra = self
            .past_the_rooms(rules, food, need)
            .iter()
            .fold(Counted::NOTHING, Counted::with);
        (year.saturating_add(extra.kcal), extra)
    }

    /// What the hungry eat in each month of the fresh food of `food` that is past its room.
    fn past_the_rooms(&self, rules: &Rules, food: &Food, need: u128) -> [Counted; 12] {
        let hunger = need.saturating_sub(self.count_for_years(rules, food, 1).kcal);
        std::array::from_fn(|month| {
            let of_the_month =
                |yearly: u128| yearly.saturating_mul(MONTH_DAYS[month].into()) / YEAR_DAYS;
            let mut in_rooms = 0_u128;
            let mut excess = Counted::NOTHING;
            for (room, months) in self.rooms.iter().enumerate() {
                let (eaten, past) = self.shared_out(rules, food, (room, months[month]), month);
                in_rooms = in_rooms.saturating_add(eaten.kcal);
                excess = excess.with(&past);
            }
            let room = of_the_month(need).saturating_sub(in_rooms);
            excess.eaten(of_the_month(hunger).min(room))
        })
    }

    /// The food with a level of `candidate` placed.
    fn after(&self, rules: &Rules, building: &BuildingType, candidate: &Candidate) -> Food {
        let method = Some(&building.methods[candidate.index]);
        let mut trial = self.food.clone();
        self.change(rules, &mut trial, method, &candidate.removed, false);
        self.change(rules, &mut trial, method, &candidate.output, true);
        trial
    }

    /// Leave the order of every fresh good alone in a raise, a herd's too.
    fn raise_no_fresh_food(&mut self) {
        for (good, _) in &self.fresh {
            if !self.unraised.contains(good) {
                self.unraised.push(*good);
            }
        }
    }

    /// How much of a nutrient the building being divided counts.
    fn part(&self, nutrient: usize) -> u128 {
        self.share.part(self.base[nutrient], self.target[nutrient])
    }
}

/// Whether a herd gives the good: butchering or milking an animal makes it.
pub(super) fn from_herds(rules: &Rules, good: &str) -> bool {
    rules
        .buildings
        .iter()
        .flat_map(|building| &building.methods)
        .flat_map(|method| &method.recipes)
        .any(|recipe| {
            matches!(recipe.input, RecipeInput::Butcher(_) | RecipeInput::Milk(_))
                && recipe.outputs_milli.contains_key(good)
        })
}

/// The job places of one level of `method`.
fn job_places(method: &Method) -> u64 {
    method.jobs.iter().map(|job| u64::from(job.places)).sum()
}

/// A place's needs and orders, what its levels provide so far, and the amounts being worked to.
///
/// The counts carry from building to building: they belong to the place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StartDemand {
    /// One year's need: food in kcal, fuel in thousandths of a fuel unit.
    need: [u128; 2],
    /// One year's order for each good, in whole units.
    order: Vec<u128>,
    /// The part of the orders that the homes of the place use themselves: without what other places ask for (CK-787).
    homes_order: Vec<u128>,
    /// What the levels are working to meet: the needs and orders, raised by whole years.
    target_need: [u128; 2],
    target_order: Vec<u128>,
    /// What the levels placed so far provide.
    provided_need: [u128; 2],
    provided_goods: Vec<u128>,
    /// The food need by what each level adds to it. Without it food is counted whole and the levels
    /// are shared evenly, as the first placing that fixes the herds and shearers does.
    nourishment: Option<Nourishment>,
    /// The part of the building being divided, until it goes on to the whole place.
    own: Option<OwnPart>,
    /// The containers, in thousandths, of the levels placed that burn only fuel. Without it none is placed, as in the
    /// trials that fix the herds and shearers (CK-697).
    filled_containers: Option<u128>,
    /// Whether a kept herd's food is counted by the month. The trials that fix the herds count it whole (CK-779).
    herds_by_month: bool,
    /// What the camps give that stand before the buildings pick, until it is credited (CK-777).
    held: Vec<LevelOutput>,
    /// The place's keeping levels and what they are counted to make. Without it none is placed, as in the trials that fix the herds
    /// (CK-775).
    keeping: Option<Keeping>,
}

/// The targets of a place before a raise, kept so a raise that ends in a cut can be undone.
pub(super) struct Targets {
    need: [u128; 2],
    order: Vec<u128>,
    nutrients: Option<[u128; NUTRIENTS]>,
}

fn need_index(serves: &str) -> Option<usize> {
    match serves {
        FOOD_NEED => Some(FOOD),
        FUEL_NEED => Some(FUEL),
        _ => None,
    }
}

impl StartDemand {
    /// The needs and orders of `pops` in mid Ireland, with no fuel climate.
    #[cfg(test)]
    pub(super) fn new(rules: &Rules, pops: &[PopState]) -> Result<Self, DataError> {
        Self::with_fuel_climate(rules, pops, 365, 0, 530_000)
    }

    /// The needs and orders of `pops`, the people the start counts when it places levels.
    pub(super) fn with_fuel_climate(
        rules: &Rules,
        pops: &[PopState],
        days: u64,
        degree_hours: u64,
        latitude_e4: i32,
    ) -> Result<Self, DataError> {
        let mut need = [0_u128; 2];
        let mut order = vec![0_u128; rules.goods.len()];
        for pop in pops {
            let people = u128::from(pop.workers)
                .checked_add(u128::from(pop.dependents))
                .ok_or_else(|| missing_data("projection".to_owned(), "population sum overflow"))?;
            let year_days = YEAR_DAYS;
            let food = people
                .checked_mul(year_days * 2400)
                .ok_or_else(|| missing_data("projection".to_owned(), "food need overflow"))?;
            let fuel = super::fuel::fuel_year_need(rules, pop, days, degree_hours)?;
            need[FOOD] = need[FOOD]
                .checked_add(food)
                .ok_or_else(|| missing_data("projection".to_owned(), "food need sum overflow"))?;
            need[FUEL] = need[FUEL]
                .checked_add(fuel)
                .ok_or_else(|| missing_data("projection".to_owned(), "fuel need sum overflow"))?;
            let pop_orders = super::projected_pop_orders(rules, pop)?;
            for (good_index, total) in order.iter_mut().enumerate() {
                // Fuel has no order here: the fuel need is what it is bought for, and the needs step fills it.
                if rules.goods[good_index].tags.iter().any(|tag| tag == "fuel") {
                    continue;
                }
                let salt = food_energy::table_salt_for_a_year(
                    &rules.goods[good_index],
                    u64::try_from(people).unwrap_or(u64::MAX),
                );
                *total = total
                    .checked_add(pop_orders[good_index].max(salt))
                    .ok_or_else(|| missing_data("projection".to_owned(), "order sum overflow"))?;
            }
        }
        Ok(Self {
            target_need: need,
            target_order: order.clone(),
            homes_order: order.clone(),
            need,
            order,
            provided_need: [0; 2],
            provided_goods: vec![0; rules.goods.len()],
            nourishment: Some(Nourishment::new(rules, pops, latitude_e4)?),
            own: None,
            filled_containers: None,
            herds_by_month: false,
            held: Vec::new(),
            keeping: None,
        })
    }

    /// Raise the order for table salt by what other places ask for (CK-787). The homes here use no more for it, and a curer finds as much
    /// salt as without it.
    pub(super) fn ask_for_salt(&mut self, rules: &Rules, asked: u128) -> Result<(), DataError> {
        let Some(salt) = rules.goods.iter().position(food_energy::is_table_salt) else {
            return Ok(());
        };
        for order in [&mut self.order[salt], &mut self.target_order[salt]] {
            *order = order
                .checked_add(asked)
                .ok_or_else(|| missing_data("projection".to_owned(), "order sum overflow"))?;
        }
        Ok(())
    }

    /// Let levels that burn only fuel be placed from here on: the placing is the real one (CK-697).
    pub(super) fn allow_salt_pans(&mut self) {
        self.filled_containers = Some(0);
    }

    /// Count what the kept herds give by the month from here on, as every other level's food: the herds are fixed (CK-779).
    pub(super) fn count_herds_by_month(&mut self) {
        self.herds_by_month = true;
        if let Some(nourishment) = &mut self.nourishment {
            nourishment.raise_no_fresh_food();
        }
    }

    /// Whether levels that burn only fuel may be placed.
    pub(super) fn has_salt_pans(&self) -> bool {
        self.filled_containers.is_some()
    }

    /// The calories counted of the food provided, with one year's stores.
    pub(super) fn year_kcal(&self, rules: &Rules) -> u128 {
        self.nourishment
            .as_ref()
            .map_or(self.provided_need[FOOD], |nourishment| {
                nourishment
                    .count_for_years(rules, &self.food(nourishment), 1)
                    .kcal
            })
    }

    /// Whether a level that burns `burnt` may be placed: the place's calories cover its year or the building works to the
    /// whole place, and the levels placed so far give its fuel and containers beside all that they are already wanted for. Wood that could still be fetched does
    /// not count (CK-697).
    fn may_burn(&self, rules: &Rules, burnt: &Burnt) -> bool {
        (self.own.is_none() || self.year_kcal(rules) >= self.need[FOOD])
            && self.has_wood_for(rules, burnt)
    }

    /// The part of `may_burn` that asks for the wood.
    pub(super) fn has_wood_for(&self, rules: &Rules, burnt: &Burnt) -> bool {
        let (held_fuel, held_containers) = self.held_supply(rules);
        let containers = self.containers(rules).saturating_add(held_containers);
        let fuel = self.provided_need[FUEL].saturating_add(held_fuel);
        fuel >= self.fuel_target().saturating_add(burnt.fuel)
            && self
                .containers_filled()
                .is_some_and(|filled| containers >= filled.saturating_add(burnt.containers))
    }

    /// The containers that the wood credited so far would make, in thousandths.
    fn containers(&self, rules: &Rules) -> u128 {
        self.provided_goods
            .iter()
            .zip(&rules.goods)
            .map(|(units, good)| good.category_supplied("container", *units))
            .fold(0, u128::saturating_add)
    }

    /// Hold the output of a camp level that stands before the buildings pick. Only a level that burns fuel reads it: every
    /// other pick reads the needs as they are without the camp (CK-777).
    pub(super) fn hold(&mut self, output: LevelOutput) {
        self.held.push(output);
    }

    /// The fuel and the containers of what is held, in thousandths.
    fn held_supply(&self, rules: &Rules) -> (u128, u128) {
        let containers = self
            .held
            .iter()
            .flatten()
            .map(|(good, units)| rules.goods[*good].category_supplied("container", *units))
            .fold(0, u128::saturating_add);
        let fuel = self
            .held
            .iter()
            .map(|output| Self::fuel_credit(rules, output))
            .fold(0, u128::saturating_add);
        (fuel, containers)
    }

    /// What the place takes of what is held, each beside all that is held of it: the fuel still lacking, and the containers
    /// filled that no other wood makes.
    pub(super) fn held_shares(&self, rules: &Rules) -> [(u128, u128); 2] {
        let (fuel, containers) = self.held_supply(rules);
        let filled = self.containers_filled().unwrap_or(0);
        [
            (self.fuel_lacking(), fuel),
            (filled.saturating_sub(self.containers(rules)), containers),
        ]
    }

    /// Credit what was held, now that every building has picked.
    pub(super) fn credit_held(&mut self, rules: &Rules) {
        for output in std::mem::take(&mut self.held) {
            self.provide(rules, &output);
        }
        self.settle(rules);
    }

    /// Count a placed level that burns only fuel: its goods towards the orders and not as food, and what it burns towards
    /// the place's fuel need.
    pub(super) fn provide_by_burning(&mut self, output: &LevelOutput, burnt: &Burnt) {
        for (good_index, units) in output {
            let total = &mut self.provided_goods[*good_index];
            *total = total.saturating_add(*units);
        }
        for need in [&mut self.need, &mut self.target_need] {
            need[FUEL] = need[FUEL].saturating_add(burnt.fuel);
        }
        if let Some(filled) = &mut self.filled_containers {
            *filled = filled.saturating_add(burnt.containers);
        }
    }

    /// The same demand under the rule the herds and shearers are fixed by: food counted whole, and every need's
    /// levels shared evenly among its methods.
    pub(super) fn shared_evenly(&self, rules: &Rules) -> Self {
        let mut even = self.clone();
        even.nourishment = None;
        even.keeping = None;
        even.own = None;
        even.provided_need[FOOD] = self
            .provided_goods
            .iter()
            .zip(&rules.goods)
            .map(|(units, good)| units.saturating_mul(u128::from(good.kcal)))
            .fold(0, u128::saturating_add);
        even
    }

    /// Begin the division of a building with `free` units left, of the `left` that it and the food buildings
    /// after it have: it works to its part of what the place lacks now of the calories, each order and each
    /// nutrient.
    pub(super) fn begin_building(&mut self, rules: &Rules, free: u64, left: u64) {
        let share = Share {
            free: free.into(),
            left: left.into(),
        };
        let year = self.year_kcal(rules);
        self.own = Some(OwnPart {
            kcal: share.part(self.provided_need[FOOD], self.target_need[FOOD]),
            year_kcal: share.part(year, self.need[FOOD]),
            order: self
                .provided_goods
                .iter()
                .zip(&self.target_order)
                .enumerate()
                .map(|(good, (provided, target))| {
                    share.part(*provided, target.saturating_add(self.used(good)))
                })
                .collect(),
            used: self
                .kept_food()
                .map_or_else(BTreeMap::new, |made| made.used.clone()),
        });
        let counted = self
            .nourishment
            .as_ref()
            .map(|nourishment| nourishment.count(rules, &self.food(nourishment)).nutrients);
        if let (Some(nourishment), Some(mut base)) = (&mut self.nourishment, counted) {
            for (base, target) in base.iter_mut().zip(nourishment.target) {
                *base = (*base).min(target);
            }
            nourishment.base = base;
            nourishment.share = share;
        }
    }

    /// Leave the building's own part for the whole place's needs and orders. False when it had left it before.
    pub(super) fn go_to_whole(&mut self) -> bool {
        self.own.take().is_some()
    }

    /// The need being worked to: for the calories the building's own part, until it leaves it.
    fn limit(&self, need: usize) -> u128 {
        match &self.own {
            Some(own) if need == FOOD => own.kcal,
            _ if need == FUEL => self.fuel_target(),
            _ => self.target_need[need],
        }
    }

    #[cfg(test)]
    pub(super) fn fixture(rules: &Rules, food: u128, fuel: u128) -> Self {
        let need = [food, fuel];
        let order = vec![0; rules.goods.len()];
        // The need is given without people, so nothing limits what they store.
        let mut nourishment = Nourishment::new(rules, &[], 530_000).unwrap();
        nourishment.stores.fill(u128::MAX);
        Self {
            need,
            target_need: need,
            target_order: order.clone(),
            homes_order: order.clone(),
            order,
            provided_need: [0; 2],
            provided_goods: vec![0; rules.goods.len()],
            nourishment: Some(nourishment),
            own: None,
            filled_containers: None,
            herds_by_month: false,
            held: Vec::new(),
            keeping: None,
        }
    }

    /// As `fixture`, with an order of `order` for the year for every good: a food candidate always has an empty order to fill.
    #[cfg(test)]
    pub(super) fn fixture_ordering(rules: &Rules, food: u128, fuel: u128, order: u128) -> Self {
        let mut demand = Self::fixture(rules, food, fuel);
        demand.order = vec![order; rules.goods.len()];
        demand.target_order = demand.order.clone();
        demand.homes_order = demand.order.clone();
        demand
    }

    /// Order so many more units of a good for the year.
    #[cfg(test)]
    pub(super) fn order_more(&mut self, good: usize, units: u128) {
        self.order[good] += units;
        self.target_order[good] += units;
    }

    /// One year's food need, in kcal.
    #[cfg(test)]
    pub(super) fn food_need(&self) -> u128 {
        self.need[FOOD]
    }

    /// One year's fuel need, in thousandths of a fuel unit.
    #[cfg(test)]
    pub(super) fn fuel_need(&self) -> u128 {
        self.need[FUEL]
    }

    /// What the levels placed so far provide of the food and fuel needs.
    #[cfg(test)]
    pub(super) fn provided_need(&self) -> (u128, u128) {
        (self.provided_need[FOOD], self.provided_need[FUEL])
    }

    /// The food and fuel needs the levels are working to.
    #[cfg(test)]
    pub(super) fn target_need(&self) -> (u128, u128) {
        (self.target_need[FOOD], self.target_need[FUEL])
    }

    /// Need so much more fuel for the year.
    #[cfg(test)]
    pub(super) fn burn(&mut self, fuel: u128) {
        self.need[FUEL] += fuel;
        self.target_need[FUEL] += fuel;
    }

    /// Let no level that burns only fuel be placed, as in a first division.
    #[cfg(test)]
    pub(super) fn forget_pans(&mut self) {
        self.filled_containers = None;
    }

    /// One year's order for each good, in rules good order.
    #[cfg(test)]
    pub(super) fn orders(&self) -> &[u128] {
        &self.order
    }

    /// What the levels placed so far provide of each good, in rules good order.
    #[cfg(test)]
    pub(super) fn provided_goods(&self) -> &[u128] {
        &self.provided_goods
    }

    /// What a level with `output` provides towards a need.
    fn contribution(rules: &Rules, need: usize, output: &LevelOutput) -> u128 {
        output
            .iter()
            .map(|(good_index, units)| {
                let good = &rules.goods[*good_index];
                if need == FOOD {
                    units.saturating_mul(u128::from(good.kcal))
                } else {
                    good.category_supplied("fuel", *units)
                }
            })
            .fold(0_u128, u128::saturating_add)
    }

    /// Calories contributed by the opening's expected annual output.
    pub(super) fn food_credit(rules: &Rules, output: &LevelOutput) -> u128 {
        Self::contribution(rules, FOOD, output)
    }

    /// Fuel contributed by the opening's expected annual output.
    pub(super) fn fuel_credit(rules: &Rules, output: &LevelOutput) -> u128 {
        Self::contribution(rules, FUEL, output)
    }

    /// What the levels placed so far give beyond one year's fuel; none where that is not met (CK-794).
    pub(super) fn fuel_to_spare(&self) -> Option<u128> {
        self.provided_need[FUEL].checked_sub(self.need[FUEL])
    }

    /// The part of one year's fuel that the levels placed so far do not give, whatever raise is in force (CK-735).
    pub(super) fn fuel_lacking(&self) -> u128 {
        self.need[FUEL]
            .saturating_add(self.kept_food().map_or(0, |made| made.fuel))
            .saturating_sub(self.provided_need[FUEL])
    }

    /// The needs not yet met, the least covered first and food when they are equally covered.
    ///
    /// The shares are compared exactly, as products of amounts that may each be near the limit of `u128`: `Big` does not overflow.
    fn unmet_needs(&self) -> Vec<usize> {
        let mut unmet = (0..2)
            .filter(|need| self.provided_need[*need] < self.limit(*need))
            .collect::<Vec<_>>();
        if unmet.len() == 2 && self.fuel_is_less_covered(self.provided_need[FOOD]) {
            unmet.swap(0, 1);
        }
        unmet
    }

    /// Whether fuel is less covered than food is by `kcal`.
    fn fuel_is_less_covered(&self, kcal: u128) -> bool {
        let food = product(&[kcal, self.fuel_target()]);
        let fuel = product(&[self.provided_need[FUEL], self.target_need[FOOD]]);
        fuel.cmp(&food) == Ordering::Less
    }

    /// The value, at base prices, of the part of the empty orders that `output` would fill.
    fn empty_order_value(&self, rules: &Rules, output: &LevelOutput) -> u128 {
        // What the keeping levels use is no part of the homes' year: it follows them, beside the building's part of that.
        let order = |good: usize| match &self.own {
            Some(own) => (own.order[good] + self.used(good))
                .saturating_sub(own.used.get(&good).copied().unwrap_or(0)),
            None => self.target_order[good].saturating_add(self.used(good)),
        };
        output
            .iter()
            .map(|(good_index, units)| {
                let empty = order(*good_index).saturating_sub(self.provided_goods[*good_index]);
                (*units).min(empty) * u128::from(rules.goods[*good_index].base_price)
            })
            .fold(0_u128, u128::saturating_add)
    }

    /// The score of a candidate: what the place would count of the food need after the level less what
    /// it counts now, in millionths of a year's need, the six nutrients together weighing as much as
    /// the calories. The trial is worked on a copy.
    fn score(&self, rules: &Rules, building: &BuildingType, candidate: &Candidate) -> i128 {
        self.nourishment.as_ref().map_or(0, |nourishment| {
            let trial = self.food_with(rules, nourishment, building, candidate);
            self.gain(rules, nourishment, &trial)
        })
    }

    /// What the place would count of the food need with `after` provided less what it counts now, as `score` weighs it.
    fn gain(&self, rules: &Rules, nourishment: &Nourishment, after: &Food) -> i128 {
        let before = nourishment.count(rules, &self.food(nourishment));
        let after = nourishment.count(rules, after);
        self.weigh(nourishment, &before, &after)
    }

    /// What `after` counts more of the food need than `before`, as `score` weighs it.
    fn weigh(&self, nourishment: &Nourishment, before: &Counted, after: &Counted) -> i128 {
        let nutrients = (0..NUTRIENTS)
            .map(|nutrient| {
                share(
                    before.nutrients[nutrient],
                    after.nutrients[nutrient],
                    nourishment.part(nutrient),
                    nourishment.need[nutrient],
                )
            })
            .sum::<i128>();
        share(
            before.kcal,
            after.kcal,
            self.target_need[FOOD],
            self.need[FOOD],
        ) + nutrients.div_euclid(6)
    }

    /// The gain of all that `after`, a copy with more levels placed, provides more than this.
    pub(super) fn gain_to(&self, rules: &Rules, after: &Self) -> i128 {
        match (&self.nourishment, &after.nourishment) {
            (Some(now), Some(then)) => self.gain(rules, now, &after.food(then)),
            _ => 0,
        }
    }

    /// The candidate that adds most to the food need for each worker, among those `allowed` lets through
    /// that add to it, while the calories are not met. On a tie the method holding fewer units goes first,
    /// then the earlier one.
    pub(super) fn best_food(
        &self,
        rules: &Rules,
        building: &BuildingType,
        candidates: &[Candidate],
        units: &[u32],
        allowed: impl Fn(&Candidate) -> bool,
    ) -> Option<usize> {
        if self.nourishment.is_none() || self.provided_need[FOOD] >= self.limit(FOOD) {
            return None;
        }
        let may = |candidate: &Candidate| self.may_add_food(rules, candidate) && allowed(candidate);
        Self::most_for_each_worker(building, candidates, units, may, |candidate| {
            self.score(rules, building, candidate)
        })
    }

    /// The food candidate with the highest `score` for each worker, among those `allowed` lets through that
    /// score above nothing, with the ties of `best_food`.
    fn most_for_each_worker(
        building: &BuildingType,
        candidates: &[Candidate],
        units: &[u32],
        allowed: impl Fn(&Candidate) -> bool,
        score: impl Fn(&Candidate) -> i128,
    ) -> Option<usize> {
        let mut best: Option<(u128, u128, u32, usize)> = None;
        for (position, candidate) in candidates.iter().enumerate() {
            if need_index(&building.methods[candidate.index].serves) != Some(FOOD)
                || !allowed(candidate)
            {
                continue;
            }
            let score = match u128::try_from(score(candidate)) {
                Ok(score) if score > 0 => score,
                _ => continue,
            };
            let workers = std::iter::once(&candidate.index)
                .chain(&candidate.accompanies)
                .map(|method| u128::from(job_places(&building.methods[*method])))
                .sum::<u128>()
                .max(1);
            let held = units[candidate.index];
            let better = best.is_none_or(|(most, most_workers, least, _)| {
                product(&[score, most_workers])
                    .cmp(&product(&[most, workers]))
                    .then(least.cmp(&held))
                    == Ordering::Greater
            });
            if better {
                best = Some((score, workers, held, position));
            }
        }
        best.map(|(_, _, _, position)| position)
    }

    /// Steps one and two: the candidate for the next level by an unmet need, else by the empty
    /// orders. `levels` is the building's count of levels on each of its methods so far.
    pub(super) fn choose(
        &self,
        rules: &Rules,
        building: &BuildingType,
        candidates: &[Candidate],
        levels: &[u32],
    ) -> Option<usize> {
        self.by_need(rules, building, candidates, levels)
            .or_else(|| Some(self.by_order(rules, building, candidates)?.1))
    }

    /// Step one: the candidate for an unmet need.
    fn by_need(
        &self,
        rules: &Rules,
        building: &BuildingType,
        candidates: &[Candidate],
        levels: &[u32],
    ) -> Option<usize> {
        let unmet = self.unmet_needs();
        let mut fuel_waits = unmet.contains(&FUEL);
        for need in unmet {
            let chosen = if need == FOOD && self.nourishment.is_some() {
                let best = self.best_food(rules, building, candidates, levels, |_| true);
                // A field that scores keeps the choice as it is; the others are weighed by what the hungry eat.
                let field_scores = best.is_some()
                    && self
                        .best_food(rules, building, candidates, levels, |candidate| {
                            let method = &building.methods[candidate.index];
                            method.resource == "usable_land" && method.herding.is_none()
                        })
                        .is_some();
                if field_scores {
                    best
                } else {
                    self.for_the_hungry(rules, building, candidates, levels, &mut fuel_waits)
                        .or(best)
                }
            } else if need == FUEL && !std::mem::take(&mut fuel_waits) {
                None
            } else {
                Self::fewest_levels(rules, need, building, candidates, levels)
            };
            if chosen.is_some() {
                return chosen;
            }
        }
        None
    }

    /// Step two: the candidate that fills most of the empty orders, after the value of what it fills.
    fn by_order(
        &self,
        rules: &Rules,
        building: &BuildingType,
        candidates: &[Candidate],
    ) -> Option<(u128, usize)> {
        let mut best: Option<(u128, usize)> = None;
        for (position, candidate) in candidates.iter().enumerate() {
            if need_index(&building.methods[candidate.index].serves) != Some(FOOD)
                || candidate.keeps.is_some()
                || candidate
                    .burnt
                    .is_some_and(|burnt| !self.may_burn(rules, &burnt))
            {
                continue;
            }
            let value = self.empty_order_value(rules, &candidate.output);
            if value > 0 && best.is_none_or(|(most, _)| value > most) {
                best = Some((value, position));
            }
        }
        best
    }

    /// The candidate that serves `need` and adds to it, on the method with the fewest levels.
    fn fewest_levels(
        rules: &Rules,
        need: usize,
        building: &BuildingType,
        candidates: &[Candidate],
        levels: &[u32],
    ) -> Option<usize> {
        candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| {
                need_index(&building.methods[candidate.index].serves) == Some(need)
                    && candidate.keeps.is_none()
                    && Self::contribution(rules, need, &candidate.output)
                        > Self::contribution(rules, need, &candidate.removed)
            })
            .min_by_key(|(_, candidate)| (levels[candidate.index], candidate.index))
            .map(|(position, _)| position)
    }

    /// The candidate for a building whose own part of the calories is unmet, with no field that adds to it, while the
    /// place's people eat less in a year than its part of the year (CK-701). Hungry people eat fresh food past its
    /// room. If fuel is the less covered need with that food counted and `fuel_waits` for its turn, it goes first;
    /// otherwise the food that adds most for each worker by what hungry people eat.
    fn for_the_hungry(
        &self,
        rules: &Rules,
        building: &BuildingType,
        candidates: &[Candidate],
        levels: &[u32],
        fuel_waits: &mut bool,
    ) -> Option<usize> {
        let (own, nourishment) = (self.own.as_ref()?, self.nourishment.as_ref()?);
        let year = self.need[FOOD];
        let food = self.food(nourishment);
        let (eaten, extra) = nourishment.eaten_by_the_hungry(rules, &food, year);
        if eaten >= own.year_kcal {
            return None;
        }
        let kcal = self.provided_need[FOOD].saturating_add(extra.kcal);
        if *fuel_waits && self.fuel_is_less_covered(kcal) {
            *fuel_waits = false;
            let fuel = Self::fewest_levels(rules, FUEL, building, candidates, levels);
            if fuel.is_some() {
                return fuel;
            }
        }
        let before = nourishment.count(rules, &food).with(&extra);
        Self::most_for_each_worker(
            building,
            candidates,
            levels,
            |candidate| self.may_add_food(rules, candidate),
            |candidate| {
                let food = self.food_with(rules, nourishment, building, candidate);
                let (_, extra) = nourishment.eaten_by_the_hungry(rules, &food, year);
                let after = nourishment.count(rules, &food).with(&extra);
                self.weigh(nourishment, &before, &after)
            },
        )
    }

    /// The first candidate in method order that serves food: where an empty place's levels go. A level with people for its other goods
    /// alone does not serve it (CK-815).
    pub(super) fn fallback(
        rules: &Rules,
        building: &BuildingType,
        candidates: &[Candidate],
    ) -> Option<usize> {
        candidates.iter().position(|candidate| {
            need_index(&building.methods[candidate.index].serves) == Some(FOOD)
                && candidate.burnt.is_none()
                && candidate.keeps.is_none()
                && candidate.has_hands_for_food(rules, &building.methods[candidate.index])
                && (building.methods[candidate.index].herding.is_none()
                    || Self::contribution(rules, FOOD, &candidate.output)
                        > Self::contribution(rules, FOOD, &candidate.removed))
        })
    }

    /// Count the whole of a placed level's output as provided.
    pub(super) fn provide(&mut self, rules: &Rules, output: &LevelOutput) {
        self.change(rules, None, output, true);
    }

    /// Count a kept herd level of `method`, less what it displaces: whole while the herds are being fixed, then by the month.
    pub(super) fn provide_herd(
        &mut self,
        rules: &Rules,
        method: &Method,
        output: &LevelOutput,
        removed: &LevelOutput,
    ) {
        if self.herds_by_month {
            self.provide_by_month(rules, method, output, removed);
        } else {
            self.withdraw(rules, removed);
            self.provide(rules, output);
        }
        if let (Some(keeping), Some(nourishment)) = (&mut self.keeping, &self.nourishment) {
            keeping.count(rules, &nourishment.fresh, method, removed, false);
            keeping.count(rules, &nourishment.fresh, method, output, true);
        }
    }

    /// Take away the whole of what a placed level displaces.
    fn withdraw(&mut self, rules: &Rules, output: &LevelOutput) {
        self.change(rules, None, output, false);
    }

    /// Count a placed level of `method`, less what it displaces, its fresh goods in the months they arrive.
    pub(super) fn provide_by_month(
        &mut self,
        rules: &Rules,
        method: &Method,
        output: &LevelOutput,
        removed: &LevelOutput,
    ) {
        self.change(rules, Some(method), removed, false);
        self.change(rules, Some(method), output, true);
    }

    fn change(&mut self, rules: &Rules, method: Option<&Method>, output: &LevelOutput, add: bool) {
        let apply = |total: &mut u128, amount: u128| {
            *total = if add {
                total.saturating_add(amount)
            } else {
                total.saturating_sub(amount)
            };
        };
        for need in [FOOD, FUEL] {
            apply(
                &mut self.provided_need[need],
                Self::contribution(rules, need, output),
            );
        }
        for (good_index, units) in output {
            apply(&mut self.provided_goods[*good_index], *units);
        }
        if let Some(nourishment) = &mut self.nourishment {
            let mut food = nourishment.food.clone();
            nourishment.change(rules, &mut food, method, output, add);
            nourishment.food = food;
        }
        self.recount(rules);
    }

    /// Raise the needs and orders being worked to by one more year; the targets before are returned.
    ///
    /// The rooms are not raised, nor the orders of table salt and of fresh food: nobody eats a second year's fish, and it does not
    /// keep. In the trials that fix the herds their milk and meat are raised (CK-779). The sun gives its vitamin D once for each year, and the people
    /// store the food that keeps once for each.
    pub(super) fn raise(&mut self, rules: &Rules) -> Targets {
        let before = Targets {
            need: self.target_need,
            order: self.target_order.clone(),
            nutrients: self
                .nourishment
                .as_ref()
                .map(|nourishment| nourishment.target),
        };
        for need in [FOOD, FUEL] {
            self.target_need[need] = self.target_need[need].saturating_add(self.need[need]);
        }
        for (good, (target, year)) in self.target_order.iter_mut().zip(&self.order).enumerate() {
            let kept_down = self
                .nourishment
                .as_ref()
                .is_some_and(|nourishment| nourishment.unraised.contains(&good));
            if !kept_down {
                *target = target.saturating_add(*year);
            }
        }
        if let Some(nourishment) = &mut self.nourishment {
            for (target, year) in nourishment.target.iter_mut().zip(nourishment.need) {
                *target = target.saturating_add(year);
            }
            let counted = &mut nourishment.food.nutrients[VITAMIN_D];
            *counted = counted.saturating_add(nourishment.sun);
            nourishment.years += 1;
        }
        self.recount(rules);
        before
    }

    /// The next level where neither a need nor an order gives one: by one more year of both, else the first food method. A raise that
    /// gives none is undone.
    pub(super) fn choose_with_a_raise(
        &mut self,
        rules: &Rules,
        building: &BuildingType,
        candidates: &[Candidate],
        levels: &[u32],
    ) -> Option<usize> {
        let before = self.raise(rules);
        let chosen = self
            .choose(rules, building, candidates, levels)
            .or_else(|| Self::fallback(rules, building, candidates));
        if chosen.is_none() {
            self.undo(rules, before);
        }
        chosen
    }

    /// Undo a raise that ended in a cut.
    pub(super) fn undo(&mut self, rules: &Rules, before: Targets) {
        self.target_need = before.need;
        self.target_order = before.order;
        if let (Some(nourishment), Some(nutrients)) = (&mut self.nourishment, before.nutrients) {
            nourishment.target = nutrients;
            let counted = &mut nourishment.food.nutrients[VITAMIN_D];
            *counted = counted.saturating_sub(nourishment.sun);
            nourishment.years -= 1;
        }
        self.recount(rules);
    }
}

#[cfg(test)]
mod herd_month_tests;
#[cfg(test)]
mod need_tests;
#[cfg(test)]
mod salt_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn demand(provided: [u128; 2], target: [u128; 2]) -> StartDemand {
        StartDemand {
            need: target,
            order: Vec::new(),
            homes_order: Vec::new(),
            target_need: target,
            target_order: Vec::new(),
            provided_need: provided,
            provided_goods: Vec::new(),
            nourishment: None,
            own: None,
            filled_containers: None,
            herds_by_month: false,
            held: Vec::new(),
            keeping: None,
        }
    }

    #[test]
    fn the_less_covered_need_goes_first() {
        // Food a quarter covered, fuel three quarters.
        assert_eq!(demand([25, 75], [100, 100]).unmet_needs(), [FOOD, FUEL]);
        assert_eq!(demand([75, 25], [100, 100]).unmet_needs(), [FUEL, FOOD]);
    }

    #[test]
    fn covered_shares_are_compared_exactly_not_by_rounding() {
        // 1 - 1/F against 1 - 1/U: the fuel gap is the larger by a trillionth of a trillionth,
        // which no float or per-mille rounding shows, so fuel is the less covered.
        let food = 1_000_000_000_000_u128;
        let fuel = 999_999_999_999_u128;
        let unmet = demand([food - 1, fuel - 1], [food, fuel]).unmet_needs();
        assert_eq!(unmet, [FUEL, FOOD]);
        // And with the amounts the other way round, food is.
        let unmet = demand([fuel - 1, food - 1], [fuel, food]).unmet_needs();
        assert_eq!(unmet, [FOOD, FUEL]);
    }

    #[test]
    fn equal_shares_give_food_first_and_a_met_need_is_not_listed() {
        assert_eq!(demand([1, 2], [2, 4]).unmet_needs(), [FOOD, FUEL]);
        assert_eq!(demand([0, 0], [10, 10]).unmet_needs(), [FOOD, FUEL]);
        assert_eq!(demand([10, 3], [10, 10]).unmet_needs(), [FUEL]);
        assert_eq!(
            demand([10, 10], [10, 10]).unmet_needs(),
            Vec::<usize>::new()
        );
        // A need of nothing is met.
        assert_eq!(demand([0, 0], [0, 0]).unmet_needs(), Vec::<usize>::new());
    }
}
