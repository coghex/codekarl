//! What a place's keeping levels are counted to make in the year before the start (CK-775).
//!
//! A keeping level turns fresh food that would rot into food that keeps. It is counted with what the replayed year can give it: its
//! people's work, what is left in its own building's store of the fresh food, what the levels make of its other inputs beside the homes'
//! own use, and the wood to spare. Who will eat from a store is not known yet, so each store is charged the whole share of everybody who
//! may draw there: the figure errs to less. A herd's milk and meat are such food too, and what a recipe gives besides, as buttermilk, is
//! fresh food of its month that nobody is charged for and no keeping level takes (CK-780). The projection reads the standing levels alone, so their order does not matter, and it
//! changes nothing.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use ck_sim::{Date, exact_ratio::ExactRatio as Q};

use super::{LevelOutput, Nourishment, by_month, job_places};
use crate::{
    BuildingType, DataError, Good, Method, PopState, Recipe, Rules,
    daily_recipe::{keeping::is_keeping, recipe_order},
    missing_data,
    opening_hands::LevelHands,
    opening_replay::year_before,
    ownership_shares::owner_kind,
    recipe_batch,
    storage_capacity::room_by_places,
    supply::Input,
};

mod demand;

/// What the recipes of a keeping method take: the fresh goods, and the goods that serve each other input but fuel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Takes {
    pub(crate) fresh: BTreeSet<usize>,
    pub(crate) made: BTreeSet<BTreeSet<usize>>,
}

/// A whole, in the parts that class supplies are given in.
const MILLION: u128 = 1_000_000;

/// The goods that serve an input, each with what a unit gives of it in millionths.
fn members(rules: &Rules, input: &Input) -> Vec<(usize, u128)> {
    let worth = |index: usize, good: &Good| match input {
        Input::Good(only) => u128::from(*only == index) * MILLION,
        Input::Class { id, quality } => good
            .category_supplied(id, 1)
            .saturating_mul(quality.get(&good.id).copied().unwrap_or(1000).into()),
        Input::BuildingClass(_) => 0,
    };
    rules
        .goods
        .iter()
        .enumerate()
        .map(|(index, good)| (index, worth(index, good)))
        .filter(|(_, worth)| *worth > 0)
        .collect()
}

/// An input of a recipe: what a batch takes of it in millionths, as a ratio, and the goods that give it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Need {
    batch: (u128, u128),
    members: Vec<(usize, u128)>,
    /// The goods that the recipe gives besides for every unit taken of it, each as a ratio (CK-780).
    besides: Vec<(usize, (u128, u128))>,
}

impl Need {
    fn new(rules: &Rules, input: &Input, batch: &Q, recipe: &Recipe) -> Option<Self> {
        let of_this = recipe.physical_byproducts.iter().filter(
            |product| matches!(input, Input::Class { id, .. } if *id == product.input_class),
        );
        let besides = of_this.map(|product| {
            let mut goods = rules.goods.iter();
            let good = goods.position(|good| good.id == product.output_good)?;
            let ratio = &product.quantity;
            (ratio.denominator > 0)
                .then_some((good, (ratio.numerator.into(), ratio.denominator.into())))
        });
        Some(Self {
            batch: (batch * Q::from(MILLION)).unsigned_parts()?,
            members: members(rules, input),
            besides: besides.collect::<Option<_>>()?,
        })
    }

    /// What `held`, thousandths of a unit of each member, gives of the input.
    fn gives(&self, held: &[u128]) -> u128 {
        self.members
            .iter()
            .zip(held)
            .map(|((_, worth), held)| held.saturating_mul(*worth))
            .fold(0, u128::saturating_add)
    }

    /// The most batches, in thousandths, that `held` is enough for.
    fn most(&self, held: &[u128]) -> u128 {
        self.gives(held).saturating_mul(self.batch.1) / self.batch.0.max(1)
    }

    /// What `batches` thousandths take of each member: of each in proportion to what it gives.
    fn taken(&self, held: &[u128], batches: u128) -> Vec<u128> {
        let all = self.gives(held).saturating_mul(self.batch.1).max(1);
        let needed = batches.saturating_mul(self.batch.0);
        held.iter()
            .map(|held| held.saturating_mul(needed) / all)
            .collect()
    }
}

/// A recipe of a keeping method.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Work {
    method: usize,
    /// The months it is worked in.
    months: [bool; 12],
    /// A batch's work, in thousandths of a day.
    batch: u128,
    fresh: Need,
    /// Its other inputs but fuel.
    made: Vec<Need>,
    /// A batch's fuel with the wood of its containers, and its containers, in thousandths.
    fuel: Q,
    containers: Q,
    /// The goods of a batch, in thousandths.
    kept: Vec<(usize, u128)>,
}

impl Work {
    /// The recipe as keeping work, or None if it is not worked in the evening.
    fn of(
        rules: &Rules,
        method: (usize, &Method),
        recipe: &Recipe,
    ) -> Result<Option<Self>, DataError> {
        let (index, method) = method;
        let fail = |problem: &str| missing_data(format!("methods.{}", method.id), problem);
        if !is_keeping(rules, recipe) {
            return Ok(None);
        }
        let requirements = recipe_batch::requirements(rules, method, recipe)?;
        let Some((first, others)) = requirements.split_first() else {
            return Ok(None);
        };
        let need = |requirement: &recipe_batch::Requirement| {
            Need::new(rules, &requirement.input, &requirement.per_batch, recipe)
                .ok_or_else(|| fail("a recipe's input or what it gives besides is invalid"))
        };
        let mut made = Vec::new();
        let mut fuel = Q::ZERO;
        for requirement in others {
            if matches!(&requirement.input, Input::Class { id, .. } if id == "fuel") {
                fuel += &requirement.per_batch * Q::from(1000_u64);
            } else {
                made.push(need(requirement)?);
            }
        }
        let mut kept = Vec::new();
        let mut containers = Q::ZERO;
        for (id, milli) in &recipe.outputs_milli {
            let good = rules
                .goods
                .iter()
                .position(|good| good.id == *id)
                .ok_or_else(|| fail("a recipe makes an unknown good"))?;
            if let Some(ratio) = method.containers_per_output.get(id) {
                containers += Q::from(*milli)
                    * Q::from_unsigned(ratio.numerator.into(), ratio.denominator.into());
            }
            kept.push((good, u128::from(*milli)));
        }
        fuel += &containers * container_wood(rules);
        let in_season = |month: usize| {
            recipe.season.as_ref().is_none_or(|name| {
                let season = rules.seasons.get(name);
                season.is_some_and(|shares| shares[month] > 0)
            })
        };
        Ok(Some(Self {
            method: index,
            months: std::array::from_fn(in_season),
            batch: u128::from(recipe.work_milli).max(1),
            fresh: need(first)?,
            made,
            fuel,
            containers,
            kept,
        }))
    }
}

/// The most fuel that a container's worth of any good gives: the wood of a container is wood that is not burnt at home (CK-697).
pub(crate) fn container_wood(rules: &Rules) -> Q {
    rules
        .goods
        .iter()
        .filter(|good| good.category_supplied("container", 1) > 0)
        .map(|good| {
            Q::from_unsigned(
                good.category_supplied("fuel", 1),
                good.category_supplied("container", 1),
            )
        })
        .max()
        .unwrap_or(Q::ZERO)
}

/// The recipes of a keeping method in the order in which the replay works them, or none if it is not one: each of its recipes takes fresh food.
fn works_of(rules: &Rules, method: (usize, &Method)) -> Result<Vec<Work>, DataError> {
    let (index, of) = method;
    if of.resource != "none"
        || of.herding.is_some()
        || of.dug_by_the_day.is_some()
        || !crate::to_order::judged(of)
    {
        return Ok(Vec::new());
    }
    let mut works = Vec::new();
    for recipe in &of.recipes {
        let Some(work) = Work::of(rules, (index, of), recipe)? else {
            return Ok(Vec::new());
        };
        works.push(work);
    }
    let prices = rules.goods.iter().map(|good| good.base_price);
    let order = recipe_order(rules, &prices.collect::<Vec<_>>(), of)?;
    Ok(order
        .into_iter()
        .map(|recipe| works[recipe].clone())
        .collect())
}

/// The days of one month that lie together in the replayed year, and that month's days in the whole of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    month: usize,
    days: u128,
    of: u128,
}

fn parts(start: Date) -> Result<Vec<Part>, DataError> {
    let mut parts = Vec::<Part>::new();
    let mut whole = [0_u128; 12];
    for day in year_before(start)? {
        let month = usize::from(day.month) - 1;
        whole[month] += 1;
        match parts.last_mut() {
            Some(part) if part.month == month => part.days += 1,
            _ => parts.push(Part {
                month,
                days: 1,
                of: 0,
            }),
        }
    }
    for part in &mut parts {
        part.of = whole[part.month];
    }
    Ok(parts)
}

/// A building of the place with its levels placed so far.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Standing {
    /// Its index in the rules, and by method its levels and the people at the work of their recipes.
    building: usize,
    levels: Vec<u32>,
    producers: Vec<u64>,
    /// What its levels make of each fresh good in each month, in the order of `Nourishment::fresh`.
    fresh: Vec<[u128; 12]>,
}

/// What the keeping levels of one building make in the year.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Made {
    /// The goods kept with what their recipes give besides, and the fresh goods used for them.
    pub(crate) kept: BTreeMap<usize, u128>,
    pub(crate) taken: BTreeMap<usize, u128>,
    /// The keeping methods with a level and no work.
    pub(crate) idle: Vec<usize>,
}

/// What the keeping levels of the place make and use in the year, in whole units; the wood in thousandths.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Projection {
    pub(super) kept: BTreeMap<usize, u128>,
    /// The fresh goods used by month, in the order of `Nourishment::fresh`.
    pub(super) taken: Vec<[u128; 12]>,
    /// The fresh goods that the recipes give besides, by month, in the same order.
    pub(super) besides: Vec<[u128; 12]>,
    /// The other inputs used but fuel.
    pub(super) used: BTreeMap<usize, u128>,
    /// What is left of these at the end of the year, beside the homes' own use, in thousandths.
    pub(super) spare: BTreeMap<usize, u128>,
    pub(super) fuel: u128,
    pub(super) containers: u128,
    pub(super) buildings: Vec<Made>,
}

/// What the place has for its keeping levels.
pub(super) struct Supply<'a> {
    /// One year's food need, in kcal.
    pub(super) need: u128,
    /// What the homes of the place order of each good for a year.
    pub(super) homes_order: &'a [u128],
    /// The fuel and the containers beyond all other needs, in thousandths.
    pub(super) fuel: u128,
    pub(super) containers: u128,
}

/// An input that levels make, in thousandths of a unit.
#[derive(Clone, Copy, Debug, Default)]
struct Pool {
    carried: u128,
    made: u128,
    /// What may be used in the part.
    open: u128,
    used: u128,
}

/// What a place's keeping work is reckoned from, whatever levels stand.
#[derive(Debug, PartialEq, Eq)]
struct Plan {
    parts: Vec<Part>,
    /// The days of each month in the replayed year.
    days: [u128; 12],
    /// The keeping recipes of each kind of building.
    works: BTreeMap<usize, Vec<Work>>,
    /// What all the people of each kind eat of each room's diet entry in each month, in kcal.
    shares: BTreeMap<String, Vec<[u128; 12]>>,
}

/// The keeping work of a place while its levels are placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Keeping {
    plan: Arc<Plan>,
    /// The goods that keeping work takes beside fresh food and fuel, with what the place's levels make of them in each month.
    supplies: BTreeMap<usize, [u128; 12]>,
    standing: Vec<Standing>,
    /// The building whose levels are being placed.
    at: usize,
    pub(super) made: Projection,
}

impl Keeping {
    /// Nothing placed yet, for the people `pops` of a game that begins at `start`.
    pub(super) fn new(rules: &Rules, pops: &[PopState], start: Date) -> Result<Self, DataError> {
        let mut works = BTreeMap::new();
        for (index, building) in rules.buildings.iter().enumerate() {
            let mut found = Vec::new();
            for method in building.methods.iter().enumerate() {
                found.extend(works_of(rules, method)?);
            }
            if !found.is_empty() {
                works.insert(index, found);
            }
        }
        let supplies = works
            .values()
            .flatten()
            .flat_map(|work| &work.made)
            .flat_map(|need| &need.members)
            .map(|(good, _)| (*good, [0; 12]))
            .collect();
        let parts = parts(start)?;
        let mut days = [0; 12];
        for part in &parts {
            days[part.month] = part.of;
        }
        Ok(Self {
            plan: Arc::new(Plan {
                parts,
                days,
                works,
                shares: Nourishment::shares_by_kind(rules, pops)?,
            }),
            supplies,
            standing: Vec::new(),
            at: 0,
            made: Projection::default(),
        })
    }

    /// Begin the division of a place with these buildings, none of them with a level.
    pub(super) fn begin<'a>(
        &mut self,
        rules: &Rules,
        buildings: impl Iterator<Item = &'a BuildingType>,
        fresh: usize,
    ) {
        for months in self.supplies.values_mut() {
            *months = [0; 12];
        }
        let index = |of: &BuildingType| rules.buildings.iter().position(|kind| kind.id == of.id);
        self.standing = buildings
            .map(|building| Standing {
                building: index(building).unwrap_or(usize::MAX),
                levels: vec![0; building.methods.len()],
                producers: vec![0; building.methods.len()],
                fresh: vec![[0; 12]; fresh],
            })
            .collect();
        self.at = 0;
    }

    /// The levels placed from here on are those of the place's building `index`.
    pub(super) fn turn_to(&mut self, index: usize) {
        self.at = index;
    }

    /// Whether any keeping level stands.
    pub(super) fn stands(&self) -> bool {
        self.standing.iter().any(|standing| {
            self.plan
                .works
                .get(&standing.building)
                .is_some_and(|works| works.iter().any(|work| standing.levels[work.method] > 0))
        })
    }

    /// Whether there is anything to reckon: a keeping level, or a good that one could take.
    fn has_work(&self) -> bool {
        self.stands() || self.supplies.values().flatten().any(|units| *units > 0)
    }

    /// One more level of `method` with these people in the building being placed.
    pub(super) fn add_level(&mut self, method: (usize, &Method), hands: Option<&LevelHands>) {
        if let Some(standing) = self.standing.get_mut(self.at) {
            standing.levels[method.0] += 1;
            standing.producers[method.0] += hands.map_or(0, |hands| hands.producing(method.1).0);
        }
    }

    /// The levels of the building being placed as they stand, in the order of its methods, and the people at the work of each.
    pub(super) fn set_levels<'a>(
        &mut self,
        building: &BuildingType,
        levels: impl Iterator<Item = (usize, &'a LevelHands)>,
    ) {
        if let Some(standing) = self.standing.get_mut(self.at) {
            standing.levels.fill(0);
            standing.producers.fill(0);
            for (method, hands) in levels {
                standing.levels[method] += 1;
                standing.producers[method] += hands.producing(&building.methods[method]).0;
            }
        }
    }

    /// Count what a level of `method` makes, or no longer makes, in the building being placed.
    pub(super) fn count(
        &mut self,
        rules: &Rules,
        fresh: &[(usize, usize)],
        method: &Method,
        output: &LevelOutput,
        add: bool,
    ) {
        let Some(standing) = self.standing.get_mut(self.at) else {
            return;
        };
        for (good, units) in output {
            let position = fresh.iter().position(|(fresh, _)| fresh == good);
            let (months, season) = if let Some(position) = position {
                let id = &rules.goods[*good].id;
                (
                    &mut standing.fresh[position],
                    super::production_season(method, id),
                )
            } else if let Some(months) = self.supplies.get_mut(good) {
                (months, recipe_season(rules, method, *good))
            } else {
                continue;
            };
            for (total, units) in months.iter_mut().zip(by_month(rules, season, *units)) {
                *total = if add {
                    total.saturating_add(units)
                } else {
                    total.saturating_sub(units)
                };
            }
        }
    }

    /// Put these months of the fresh good at `position` in the store of the building being placed. Returns what it held.
    fn replace_store(&mut self, position: usize, months: [u128; 12]) -> Option<[u128; 12]> {
        let store = self.standing.get_mut(self.at)?.fresh.get_mut(position)?;
        Some(std::mem::replace(store, months))
    }

    /// Whether the levels counted in the building being placed make one of these fresh goods, whatever method they are of: a herd's milk is
    /// its milkers', and is counted with the herd (CK-780).
    pub(super) fn has_here(&self, fresh: &[(usize, usize)], goods: &BTreeSet<usize>) -> bool {
        self.standing.get(self.at).is_some_and(|standing| {
            fresh
                .iter()
                .zip(&standing.fresh)
                .any(|((good, _), months)| {
                    goods.contains(good) && months.iter().any(|units| *units > 0)
                })
        })
    }

    /// The keeping methods of `building`, each with what it takes.
    pub(super) fn methods(&self, rules: &Rules, building: &BuildingType) -> BTreeMap<usize, Takes> {
        let mut found = BTreeMap::<usize, Takes>::new();
        let index = rules
            .buildings
            .iter()
            .position(|kind| kind.id == building.id);
        for work in index
            .and_then(|index| self.plan.works.get(&index))
            .into_iter()
            .flatten()
        {
            let goods = |need: &Need| need.members.iter().map(|(good, _)| *good).collect();
            let takes = found.entry(work.method).or_default();
            takes.fresh.append(&mut goods(&work.fresh));
            takes.made.extend(work.made.iter().map(goods));
        }
        found
    }

    /// What the standing keeping levels make in the year of `supply`, beside the raw make that `nourishment` holds.
    pub(super) fn project(
        &self,
        rules: &Rules,
        nourishment: &Nourishment,
        supply: &Supply,
    ) -> Projection {
        let mut year = Year::new(self, rules, nourishment, supply);
        for part in &self.plan.parts {
            year.open(part, supply);
            for building in 0..self.standing.len() {
                year.work(building, part);
            }
            year.close();
        }
        year.end()
    }
}

/// The season that a level of `method` makes the good in by its recipe.
fn recipe_season<'a>(rules: &'a Rules, method: &'a Method, good: usize) -> &'a str {
    let id = &rules.goods[good].id;
    method
        .recipes
        .iter()
        .find(|recipe| recipe.outputs_milli.contains_key(id))
        .and_then(|recipe| recipe.season.as_deref())
        .unwrap_or_else(|| super::production_season(method, id))
}

/// What is left in each building's store of each fresh good in each month, in thousandths of a unit, in the order of
/// `Nourishment::fresh`: what the store has room for by the day, less the whole share of all who may draw there, less its part of what the
/// place's hungry eat past their shares.
fn left_in_stores(
    keeping: &Keeping,
    rules: &Rules,
    nourishment: &Nourishment,
    need: u128,
) -> Vec<Vec<[u128; 12]>> {
    let fresh = nourishment.fresh.len();
    let mut left = vec![vec![[0; 12]; fresh]; keeping.standing.len()];
    // What is left in all the stores in each month, in thousandths of a kcal.
    let mut all = [0_u128; 12];
    let kcal = |position: usize| u128::from(rules.goods[nourishment.fresh[position].0].kcal);
    for (standing, left) in keeping.standing.iter().zip(&mut left) {
        let Some(kind) = rules.buildings.get(standing.building) else {
            continue;
        };
        let shares = keeping.shares_at(kind, &standing.levels, nourishment.rooms.len());
        let places = kind
            .methods
            .iter()
            .zip(&standing.levels)
            .map(|(method, levels)| u128::from(job_places(method)) * u128::from(*levels))
            .sum();
        for (position, (good, _)) in nourishment.fresh.iter().enumerate() {
            let room = room_by_places(&kind.id, &rules.goods[*good], places).unwrap_or(0);
            for (month, days) in keeping.plan.days.iter().enumerate() {
                let made = standing.fresh[position][month] * 1000;
                left[position][month] = made.min(u128::from(room) * 1000 * days);
            }
        }
        for (room, shares) in shares.iter().enumerate() {
            let goods = (0..fresh).filter(|position| nourishment.fresh[*position].1 == room);
            for (month, share) in shares.iter().enumerate() {
                let held = goods
                    .clone()
                    .map(|position| left[position][month] * kcal(position))
                    .sum::<u128>();
                let rests = held.saturating_sub(share * 1000);
                for position in goods.clone() {
                    let units = &mut left[position][month];
                    *units = units.saturating_mul(rests) / held.max(1);
                }
                all[month] += rests;
            }
        }
    }
    let hungry = nourishment.past_the_rooms(rules, &nourishment.food, need);
    for months in left.iter_mut().flatten() {
        for (units, (all, hungry)) in months.iter_mut().zip(all.iter().zip(&hungry)) {
            let rests = all.saturating_sub(hungry.kcal * 1000);
            *units = units.saturating_mul(rests) / (*all).max(1);
        }
    }
    left
}

impl Keeping {
    /// What all the people who may draw on a store of this kind with these `levels` eat of each of the `rooms` in each month: the kind that
    /// owns it, but for a farm's owners, who are those hired there, and every kind that one of its jobs takes.
    fn shares_at(&self, kind: &BuildingType, levels: &[u32], rooms: usize) -> Vec<[u128; 12]> {
        let standing = kind.methods.iter().zip(levels);
        let jobs = standing
            .filter(|(_, levels)| **levels > 0)
            .flat_map(|(method, _)| &method.jobs)
            .map(|job| &job.pop_types)
            .collect::<Vec<_>>();
        let owner = owner_kind(&kind.id).filter(|_| !crate::is_farm_like(&kind.id));
        let mut total = vec![[0_u128; 12]; rooms];
        for (pop, shares) in &self.plan.shares {
            let draws = owner == Some(pop)
                || jobs
                    .iter()
                    .any(|kinds| kinds.is_empty() || kinds.contains(pop));
            if !draws {
                continue;
            }
            for (total, share) in total.iter_mut().zip(shares) {
                for (total, share) in total.iter_mut().zip(share) {
                    *total = total.saturating_add(*share);
                }
            }
        }
        total
    }
}

/// The projection while the parts of the year go by. Units are in thousandths.
struct Year<'a> {
    keeping: &'a Keeping,
    nourishment: &'a Nourishment,
    /// What is left in each building's store of each fresh good in each month.
    left: Vec<Vec<[u128; 12]>>,
    pools: BTreeMap<usize, Pool>,
    /// The wood to spare that is left, and what the work has used, as fuel and as containers.
    spare: [Q; 2],
    wood: [Q; 2],
    kept: Vec<BTreeMap<usize, u128>>,
    taken: Vec<Vec<[u128; 12]>>,
    /// What the place's keeping work gives besides of each fresh good in each month.
    besides: Vec<[u128; 12]>,
    used: BTreeMap<usize, u128>,
    worked: BTreeSet<(usize, usize)>,
    window_days: u128,
}

impl<'a> Year<'a> {
    fn new(
        keeping: &'a Keeping,
        rules: &'a Rules,
        nourishment: &'a Nourishment,
        supply: &Supply,
    ) -> Self {
        let buildings = keeping.standing.len();
        Self {
            keeping,
            nourishment,
            left: if keeping.stands() {
                left_in_stores(keeping, rules, nourishment, supply.need)
            } else {
                vec![Vec::new(); buildings]
            },
            pools: keeping
                .supplies
                .keys()
                .map(|good| (*good, Pool::default()))
                .collect(),
            spare: [supply.fuel.into(), supply.containers.into()],
            wood: [Q::ZERO, Q::ZERO],
            kept: vec![BTreeMap::new(); buildings],
            taken: vec![vec![[0; 12]; nourishment.fresh.len()]; buildings],
            besides: vec![[0; 12]; nourishment.fresh.len()],
            used: BTreeMap::new(),
            worked: BTreeSet::new(),
            window_days: keeping.plan.parts.iter().map(|part| part.days).sum(),
        }
    }

    /// Open the made inputs of a part: what was carried into it and its make, less the homes' own use. Its recipe is worked at noon and
    /// the keeper in the evening, so a day's make is there the same day.
    fn open(&mut self, part: &Part, supply: &Supply) {
        for (good, pool) in &mut self.pools {
            let month = self.keeping.supplies[good][part.month] * 1000;
            pool.made = month * part.days / part.of;
            let table = supply.homes_order[*good] * 1000 * part.days / self.window_days;
            pool.used = table.min(pool.carried + pool.made);
            pool.open = pool.carried + pool.made - pool.used;
        }
    }

    fn close(&mut self) {
        for pool in self.pools.values_mut() {
            pool.carried = (pool.carried + pool.made).saturating_sub(pool.used);
        }
    }

    /// The work of a building's keeping levels in one part.
    fn work(&mut self, building: usize, part: &Part) {
        let keeping = self.keeping;
        let standing = &keeping.standing[building];
        let mut hands: Option<(usize, u128)> = None;
        // What its keeping levels have used in this part, by fresh good.
        let mut gone = vec![0_u128; self.nourishment.fresh.len()];
        for work in keeping
            .plan
            .works
            .get(&standing.building)
            .into_iter()
            .flatten()
        {
            let levels = u128::from(standing.levels[work.method]);
            if levels == 0 || !work.months[part.month] {
                continue;
            }
            // In millionths of a day. A method's recipes share the hands of its levels.
            let left = match hands {
                Some((method, left)) if method == work.method => left,
                _ => u128::MAX,
            };
            let left =
                left.min(u128::from(standing.producers[work.method]) * part.days * 1_000_000);
            let fresh = work
                .fresh
                .members
                .iter()
                .map(|(good, _)| self.fresh(building, part, *good, &gone))
                .collect::<Vec<_>>();
            let made = work
                .made
                .iter()
                .map(|need| {
                    need.members
                        .iter()
                        .map(|(good, _)| self.pools[good].open)
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            let batches = work
                .made
                .iter()
                .zip(&made)
                .map(|(need, held)| need.most(held))
                .chain([
                    left / work.batch,
                    work.fresh.most(&fresh),
                    most(&self.spare[0], &work.fuel),
                    most(&self.spare[1], &work.containers),
                ])
                .min()
                .unwrap_or(0);
            hands = Some((work.method, left - batches * work.batch));
            if batches == 0 {
                continue;
            }
            self.worked.insert((building, work.method));
            let thousandths = Q::from_unsigned(batches, 1000);
            for (wood, each) in [&work.fuel, &work.containers].into_iter().enumerate() {
                let used = each * &thousandths;
                self.spare[wood] -= &used;
                self.wood[wood] += used;
            }
            for (need, held) in work.made.iter().zip(&made) {
                let taken = need.taken(held, batches);
                self.give_besides(building, part, need, taken.iter().sum());
                for ((good, _), taken) in need.members.iter().zip(taken) {
                    let pool = self.pools.entry(*good).or_default();
                    pool.open -= taken;
                    pool.used += taken;
                    *self.used.entry(*good).or_default() += taken;
                }
            }
            let taken = work.fresh.taken(&fresh, batches);
            self.give_besides(building, part, &work.fresh, taken.iter().sum());
            for ((good, _), taken) in work.fresh.members.iter().zip(taken) {
                if let Some(position) = self.position(*good) {
                    gone[position] += taken;
                    self.taken[building][position][part.month] += taken;
                }
            }
            for (good, milli) in &work.kept {
                *self.kept[building].entry(*good).or_default() += batches * milli / 1000;
            }
        }
    }

    /// Count what a recipe gives besides for `taken` thousandths of a unit of this input: a good that does not keep comes in the month.
    fn give_besides(&mut self, building: usize, part: &Part, need: &Need, taken: u128) {
        for (good, (numerator, denominator)) in &need.besides {
            let given = taken.saturating_mul(*numerator) / denominator;
            *self.kept[building].entry(*good).or_default() += given;
            if let Some(position) = self.position(*good) {
                self.besides[position][part.month] += given;
            }
        }
    }

    fn position(&self, good: usize) -> Option<usize> {
        self.nourishment
            .fresh
            .iter()
            .position(|(fresh, _)| *fresh == good)
    }

    /// What a building's keeping levels may still use of a fresh good in a part, beside what those before them have used in it.
    fn fresh(&self, building: usize, part: &Part, good: usize, gone: &[u128]) -> u128 {
        self.position(good).map_or(0, |position| {
            let left = self.left[building][position][part.month] * part.days / part.of;
            left.saturating_sub(gone[position])
        })
    }

    /// The year's sums, each rounded down once.
    fn end(self) -> Projection {
        let whole = |milli: &BTreeMap<usize, u128>| {
            milli
                .iter()
                .map(|(good, milli)| (*good, milli / 1000))
                .filter(|(_, units)| *units > 0)
                .collect::<BTreeMap<_, _>>()
        };
        let mut kept = BTreeMap::<usize, u128>::new();
        for (good, milli) in self.kept.iter().flatten() {
            if self.position(*good).is_none() {
                *kept.entry(*good).or_default() += milli;
            }
        }
        let besides = self
            .besides
            .iter()
            .map(|months| months.map(|milli| milli / 1000));
        let taken = (0..self.nourishment.fresh.len()).map(|fresh| {
            std::array::from_fn(|month| {
                self.taken.iter().map(|of| of[fresh][month]).sum::<u128>() / 1000
            })
        });
        let buildings = self
            .kept
            .iter()
            .zip(&self.taken)
            .zip(&self.keeping.standing)
            .enumerate();
        let buildings = buildings
            .map(|(building, ((kept, taken), standing))| {
                let year = taken
                    .iter()
                    .enumerate()
                    .map(|(fresh, months)| (self.nourishment.fresh[fresh].0, months.iter().sum()));
                let methods = self
                    .keeping
                    .plan
                    .works
                    .get(&standing.building)
                    .into_iter()
                    .flatten()
                    .map(|work| work.method);
                let idle = methods.filter(|method| {
                    standing.levels[*method] > 0 && !self.worked.contains(&(building, *method))
                });
                Made {
                    kept: whole(kept),
                    taken: whole(&year.collect()),
                    idle: idle.collect::<BTreeSet<_>>().into_iter().collect(),
                }
            })
            .collect();
        Projection {
            kept: whole(&kept),
            taken: taken.collect(),
            besides: besides.collect(),
            used: whole(&self.used),
            spare: self
                .pools
                .iter()
                .map(|(good, pool)| (*good, pool.carried))
                .collect(),
            fuel: whole_of(&self.wood[0]),
            containers: whole_of(&self.wood[1]),
            buildings,
        }
    }
}

/// The most batches, in thousandths, that `held` is enough for at `each` a batch.
fn most(held: &Q, each: &Q) -> u128 {
    if each.is_zero() {
        return u128::MAX;
    }
    whole_of(&(held * Q::from(1000_u64) / each))
}

fn whole_of(amount: &Q) -> u128 {
    amount
        .floor()
        .unsigned_parts()
        .map_or(0, |(units, _)| units)
}

#[cfg(test)]
mod tests;
