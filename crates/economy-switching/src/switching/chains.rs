//! The levels of a new kind of work together with the levels that feed it (CK-776 slice 2).

use super::{
    BTreeMap, BuildingState, BuildingType, DataError, ExactRatio, Fraction, JointProjection,
    LandCounts, LevelRecord, Method, PlaceState, RecipeYield, Rules, SignedFraction, Usage,
    capacity_grounds, claims_after, goods_made, has_some, held_free, level_job_pools,
    look_month_output, missing_data, new_level, supplied,
};
use crate::ore_claims::{OreClaim, OreHolder};
use crate::supply::Input;

/// The kinds of work that one move may take up.
const MOST_KINDS: usize = 3;
/// The sets that are settled on the ground for one start and count.
const MOST_SETTLED: usize = 12;

/// New levels of one method in a move, with the ground and the claim planned for each.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(any(test, feature = "test-fixtures")),
    expect(unreachable_pub, reason = "open to the tests of whole days alone")
)]
pub struct LevelGroup {
    /// Their method.
    pub(super) method: usize,
    /// The ground of each.
    pub(super) grounds: Vec<Option<String>>,
    /// The ore of each that claims any.
    pub(super) ore_claims: Vec<OreClaim>,
}

impl LevelGroup {
    /// New levels that claim no ore, for the tests of whole days.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn without_ore(method: usize, grounds: Vec<Option<String>>) -> Self {
        Self {
            method,
            grounds,
            ore_claims: Vec::new(),
        }
    }
}

impl LevelGroup {
    /// The group as a plan keeps it.
    pub(super) fn saved(&self) -> Result<crate::PlannedLevels, DataError> {
        Ok(crate::PlannedLevels {
            method: u32::try_from(self.method)
                .map_err(|_| missing_data("switch.method".into(), "method index exceeds u32"))?,
            grounds: self.grounds.clone(),
            ore_claims: self
                .ore_claims
                .iter()
                .map(OreClaim::saved)
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| missing_data("switch.ore_claim".into(), "cell index exceeds u32"))?,
        })
    }
}

/// A candidate for one start and count: the levels given up and the new ones, those that feed the target first, in the order
/// they were added, and the target's own last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WorkSet<'a> {
    pub(super) sources: Vec<&'a LevelRecord>,
    pub(super) groups: Vec<LevelGroup>,
}

/// One recipe of a method, by the year of one fully staffed level that gives it all its work.
struct RecipeYear {
    /// The species whose herd the recipe needs.
    herd: Option<usize>,
    /// The goods and classes it uses, in units and class units.
    inputs: Vec<(Input, Fraction)>,
    made: Vec<(usize, Fraction)>,
}

/// A way to feed an input: levels of a method, by one of its recipes if it has any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Way {
    method: usize,
    recipe: Option<usize>,
}

/// Which input of which recipe a choice feeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Need {
    user: Way,
    input: usize,
}

/// The levels of a feeder in a set, and what it is asked for in the year of each good or class it feeds.
#[derive(Clone)]
struct Feeder {
    way: Way,
    levels: u64,
    asked: BTreeMap<String, Fraction>,
}

/// The choices made while a set is reckoned, in the order the needs came up, each with the way taken (none when the need is not
/// fed) and whether another is left to try.
#[derive(Default)]
struct Choices {
    /// How many ways of each need are passed over, as far as the last need that is turned.
    turned: Vec<usize>,
    made: Vec<(Need, Option<Way>, bool)>,
}

impl Choices {
    /// The next choice in the enumeration of the sets.
    fn take(&mut self, need: Need, ways: &[(Way, Fraction)]) -> Option<(Way, Fraction)> {
        let at = self.made.len();
        if at == self.turned.len() {
            self.turned.push(0);
        }
        let chosen = self.turned[at];
        let way = ways.get(chosen).cloned();
        self.made
            .push((need, way.as_ref().map(|(way, _)| *way), chosen < ways.len()));
        way
    }

    /// Turn to the next set: the last need's choices first. False when every set has been reckoned.
    fn turn(&mut self) -> bool {
        self.turned.truncate(self.made.len());
        while let Some((_, _, more)) = self.made.pop() {
            if more {
                self.turned[self.made.len()] += 1;
                self.made.clear();
                return true;
            }
            self.turned.pop();
        }
        false
    }
}

/// How the need in hand is fed: by the next choice of the enumeration, or as in a set already reckoned.
enum Chooser<'c> {
    Next(&'c mut Choices),
    As(&'c [(Need, Option<Way>, bool)]),
}

impl Chooser<'_> {
    /// The way to feed `need`, or `Err` when the way taken before is no longer open.
    fn choose(
        &mut self,
        need: Need,
        ways: &[(Way, Fraction)],
    ) -> Result<Option<(Way, Fraction)>, NoSet> {
        match self {
            Self::Next(choices) => Ok(choices.take(need, ways)),
            Self::As(made) => match made.iter().find(|(before, ..)| *before == need) {
                Some((_, None, _)) => Ok(None),
                Some((_, Some(taken), _)) => ways
                    .iter()
                    .find(|(way, _)| way == taken)
                    .map(|way| Some(way.clone()))
                    .ok_or(NoSet),
                None => Ok(ways.first().cloned()),
            },
        }
    }
}

/// The choices made lead to no set: too many kinds of work, or work that feeds itself.
struct NoSet;

/// What the sets of one building are reckoned from.
pub(super) struct Chains<'a> {
    rules: &'a Rules,
    place: &'a PlaceState,
    land: &'a LandCounts,
    building_index: usize,
    building: &'a BuildingState,
    def: &'a BuildingType,
    quality: &'a crate::FarmlandQuality,
    usage: &'a Usage,
    year: u16,
    month: u8,
    free: u64,
    /// What the store holds free of its reserves.
    store: Vec<Fraction>,
    /// The standing yearly output of each level by itself, in record order.
    by_record: Vec<Vec<Fraction>>,
    /// What the other buildings have to spare.
    spare: &'a [Fraction],
    forecast: Option<&'a JointProjection>,
    recipes: Vec<Vec<RecipeYear>>,
    /// What the building has of each good once the sources are gone, by the sources' numbers.
    had: BTreeMap<Vec<u32>, Vec<Fraction>>,
    /// The yearly make of one full level of a method without recipes, on the ground it would take once the sources are gone.
    plans: BTreeMap<(Vec<u32>, usize), Option<Vec<Fraction>>>,
}

fn magnitude(value: &ExactRatio) -> Fraction {
    SignedFraction::from_rational(value).magnitude
}

fn species(rules: &Rules, id: &str) -> Result<usize, DataError> {
    rules
        .herd_species
        .iter()
        .position(|species| species.animal == *id)
        .ok_or_else(|| missing_data(format!("herd_species.{id}"), "missing species"))
}

fn recipe_year(
    rules: &Rules,
    method: &Method,
    recipe: &crate::Recipe,
    year: u16,
) -> Result<RecipeYear, DataError> {
    let batches = crate::supply::yearly_batches(rules, method, recipe, 1, year)?;
    let herd = match &recipe.input {
        crate::RecipeInput::Milk(id)
        | crate::RecipeInput::Butcher(id)
        | crate::RecipeInput::Shear(id) => Some(species(rules, id)?),
        crate::RecipeInput::Good(_) | crate::RecipeInput::Class(_) => None,
    };
    // A herd's recipe has no other input.
    let inputs = if herd.is_some() {
        Vec::new()
    } else {
        crate::recipe_batch::requirements(rules, method, recipe)?
            .into_iter()
            .map(|item| (item.input, magnitude(&(item.per_batch * &batches))))
            .collect()
    };
    let good_at = |id: &String| {
        rules
            .goods
            .iter()
            .position(|good| good.id == *id)
            .ok_or_else(|| missing_data(format!("goods.{id}"), "missing good"))
    };
    let mut made = Vec::new();
    for (id, milli) in &recipe.outputs_milli {
        made.push((
            good_at(id)?,
            magnitude(&(&batches * ExactRatio::from_signed(i128::from(*milli), 1000))),
        ));
    }
    for product in &recipe.physical_byproducts {
        let used = inputs
            .iter()
            .filter(
                |(input, _)| matches!(input, Input::Class { id, .. } if *id == product.input_class),
            )
            .fold(Fraction::default(), |sum, (_, amount)| sum.add(amount));
        made.push((
            good_at(&product.output_good)?,
            used.mul(&Fraction::ratio(
                product.quantity.numerator.into(),
                product.quantity.denominator.into(),
            )),
        ));
    }
    Ok(RecipeYear { herd, inputs, made })
}

fn input_id(rules: &Rules, input: &Input) -> String {
    match input {
        Input::Good(good) => format!("good {}", rules.goods[*good].id),
        Input::Class { id, .. } | Input::BuildingClass(id) => id.clone(),
    }
}

/// The least whole number of `part`s that make up `amount`.
fn levels_for(amount: &Fraction, part: &Fraction) -> Option<u64> {
    let exact = amount.div(part);
    let (whole, rest) = exact.numerator.divmod(&exact.denominator);
    let whole = u64::try_from(whole.to_u128()?).ok()?;
    whole.checked_add(u64::from(!rest.is_zero()))
}

impl<'a> Chains<'a> {
    #[expect(
        clippy::too_many_arguments,
        reason = "The sets of a building are reckoned from the look's own inputs."
    )]
    pub(super) fn new(
        rules: &'a Rules,
        place: &'a PlaceState,
        land: &'a LandCounts,
        building_index: usize,
        def: &'a BuildingType,
        quality: &'a crate::FarmlandQuality,
        usage: &'a Usage,
        year: u16,
        month: u8,
        free: u64,
        reserved: &[u64],
        spare: &'a [Fraction],
        forecast: Option<&'a JointProjection>,
    ) -> Result<Self, DataError> {
        let building = &place.buildings[building_index];
        let mut by_record = Vec::with_capacity(building.level_records.len());
        for (index, record) in building.level_records.iter().enumerate() {
            let method = &def.methods[record.method as usize];
            let mut made = if record.paused {
                vec![Fraction::default(); rules.goods.len()]
            } else {
                super::output(
                    rules,
                    place,
                    building,
                    def,
                    method,
                    record.ground.as_deref(),
                    record.paydays,
                    month,
                    quality,
                    false,
                    None,
                    Some(record),
                )?
            };
            if let Some(forecast) = forecast {
                for (amount, loss) in made.iter_mut().zip(&forecast.lost_ramped_by_level[index]) {
                    *amount = amount.saturating_sub(loss);
                }
            }
            by_record.push(made);
        }
        let recipes = def
            .methods
            .iter()
            .map(|method| {
                method
                    .recipes
                    .iter()
                    .map(|recipe| recipe_year(rules, method, recipe, year))
                    .collect()
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            rules,
            place,
            land,
            building_index,
            building,
            def,
            quality,
            usage,
            year,
            month,
            free,
            store: held_free(rules, building, reserved)?
                .into_iter()
                .map(|milli| Fraction::ratio(milli, 1000))
                .collect(),
            by_record,
            spare,
            forecast,
            recipes,
            had: BTreeMap::new(),
            plans: BTreeMap::new(),
        })
    }

    fn staying<'s>(
        &'s self,
        sources: &'s [&LevelRecord],
    ) -> impl Iterator<Item = (&'s LevelRecord, &'s Vec<Fraction>)> {
        self.building
            .level_records
            .iter()
            .zip(&self.by_record)
            .filter(|(record, _)| {
                !record.paused && !sources.iter().any(|source| source.number == record.number)
            })
    }

    /// Whether an input of a method is the fire that burns only what the homes can spare (CK-809), or the tallow of soap (CK-820).
    fn own_fire(&self, method: usize, input: &Input) -> bool {
        crate::fuel::is_zero_procurement_input(self.rules, &self.def.methods[method], input)
    }

    /// [`supplied`] for an input of the building's method of this number.
    fn gives(&self, method: usize, input: &Input, good: usize) -> Fraction {
        supplied(self.rules, &self.def.methods[method], input, good)
    }

    /// Which methods run among the levels that stay and the new levels of `added`. It begins with what the store, the other
    /// buildings and the levels without a recipe give, and adds the recipes that have something of each input until nothing
    /// more is added, so two levels that only feed each other do not run. A fire that burns only what the homes can spare is not
    /// lit with what comes from outside the building (CK-809).
    fn running(&self, sources: &[&LevelRecord], added: &[usize]) -> Vec<bool> {
        let mut at_hand = self
            .store
            .iter()
            .zip(self.spare)
            .map(|(held, spare)| held.positive() || spare.positive())
            .collect::<Vec<_>>();
        let mut own = self
            .store
            .iter()
            .map(Fraction::positive)
            .collect::<Vec<_>>();
        let mut stands = vec![false; self.def.methods.len()];
        for (record, made) in self.staying(sources) {
            stands[record.method as usize] = true;
            for ((held, own), amount) in at_hand.iter_mut().zip(&mut own).zip(made) {
                *held |= amount.positive();
                *own |= amount.positive();
            }
        }
        for method in added {
            stands[*method] = true;
            if let Some(made) = self.plan_of(sources, *method) {
                for ((held, own), amount) in at_hand.iter_mut().zip(&mut own).zip(made) {
                    *held |= amount.positive();
                    *own |= amount.positive();
                }
            }
        }
        let mut runs = stands
            .iter()
            .zip(&self.recipes)
            .zip(&self.def.methods)
            .map(|((stands, recipes), method)| {
                let of_its_own = !method.annual_output.is_empty() || !method.byproducts.is_empty();
                *stands && (recipes.is_empty() || of_its_own)
            })
            .collect::<Vec<_>>();
        loop {
            let mut more = false;
            for (method, recipes) in self.recipes.iter().enumerate() {
                if !stands[method] {
                    continue;
                }
                for recipe in recipes {
                    let fed = recipe.herd.is_none_or(|herd| {
                        self.building
                            .herds
                            .get(herd)
                            .is_some_and(|heads| *heads > 0)
                    }) && recipe.inputs.iter().all(|(input, _)| {
                        let own_fire = self.own_fire(method, input);
                        let from = if own_fire { &own } else { &at_hand };
                        has_some(self.rules, &self.def.methods[method], input, from)
                    });
                    if !fed {
                        continue;
                    }
                    more |= !runs[method];
                    runs[method] = true;
                    for (good, amount) in &recipe.made {
                        more |= amount.positive() && !at_hand[*good];
                        at_hand[*good] |= amount.positive();
                        own[*good] |= amount.positive();
                    }
                }
            }
            if !more {
                return runs;
            }
        }
    }

    /// What the building has of each good for the year once the sources are gone: its store, what the others have to spare, the
    /// yearly output of the levels that stay, and of its standing forecast the share of the makers that stay and run.
    pub(super) fn has(&self, sources: &[&LevelRecord]) -> Vec<Fraction> {
        let mut has = self.store.clone();
        super::add_quantities(&mut has, self.spare);
        for (_, made) in self.staying(sources) {
            for (total, amount) in has.iter_mut().zip(made) {
                *total = total.add(amount);
            }
        }
        super::add_quantities(&mut has, &self.recipes_without(sources).output);
        has
    }

    /// What the standing forecast makes and uses a year by the recipes of the levels that stay and run once the sources are
    /// gone: of each good the share of its makers and of its users.
    pub(super) fn recipes_without(&self, sources: &[&LevelRecord]) -> RecipeYield {
        let goods = self.rules.goods.len();
        let mut left = RecipeYield::nothing(self.rules);
        let Some(forecast) = self.forecast else {
            return left;
        };
        let runs = self.running(sources, &[]);
        let share = |takes_part: &dyn Fn(&Method, &RecipeYear) -> bool| {
            let part = |record: &LevelRecord| {
                let method = record.method as usize;
                let mut recipes = self.recipes[method].iter();
                recipes.any(|recipe| takes_part(&self.def.methods[method], recipe))
            };
            let all = self.staying(&[]).filter(|(record, _)| part(record));
            let staying = self
                .staying(sources)
                .filter(|(record, _)| part(record) && runs[record.method as usize])
                .count();
            (staying > 0).then(|| Fraction::ratio(staying as u128, all.count() as u128))
        };
        for (good, amount) in forecast.output.iter().enumerate() {
            if amount.positive()
                && let Some(part) =
                    share(&|_, recipe| recipe.made.iter().any(|(made, _)| *made == good))
            {
                left.output[good] = amount.mul(&part);
                left.cut[good] = forecast.cut[good].mul(&part);
            }
        }
        for (good, units) in forecast
            .used
            .iter()
            .enumerate()
            .filter(|(_, units)| **units > 0)
        {
            let mut this = vec![false; goods];
            this[good] = true;
            let uses = |method: &Method, recipe: &RecipeYear| {
                let mut inputs = recipe.inputs.iter();
                inputs.any(|(input, _)| has_some(self.rules, method, input, &this))
            };
            if let Some(part) = share(&uses) {
                let units = Fraction::integer(u128::from(*units));
                left.used[good] = units.mul(&part).whole().unwrap_or(u128::MAX);
            }
        }
        left
    }

    /// Reckon the yearly make of a level without recipes on the ground it would take, if there is any.
    fn plan(&mut self, sources: &[&LevelRecord], method: usize) -> Result<(), DataError> {
        let key = (numbers(sources), method);
        if self.plans.contains_key(&key) {
            return Ok(());
        }
        let target = &self.def.methods[method];
        let ground = capacity_grounds(
            self.rules,
            self.def,
            self.land,
            self.quality,
            self.usage,
            sources,
            target,
            1,
        );
        let claims = claims_after(
            self.rules, self.def, self.land, self.usage, sources, target, 1,
        );
        let plan = if let (Some(ground), Some(claims)) = (ground.first(), claims) {
            let record = new_level(
                self.rules,
                self.def,
                method,
                ground.clone(),
                claims.first(),
                (self.year, self.month),
            )?;
            let mut levels = vec![0; self.def.methods.len()];
            levels[method] = 1;
            let pools = level_job_pools(self.def, &levels)?;
            let staffed = pools
                .iter()
                .map(|pool| ExactRatio::from(pool.places))
                .collect::<Vec<_>>();
            let mut year = vec![Fraction::default(); self.rules.goods.len()];
            for month in 1..=12 {
                let made = look_month_output(
                    self.rules,
                    self.place,
                    self.def,
                    &record,
                    &pools,
                    &staffed,
                    1000,
                    month,
                    self.quality,
                    13,
                )?;
                super::add_quantities(&mut year, &made);
            }
            Some(year)
        } else {
            None
        };
        self.plans.insert(key, plan);
        Ok(())
    }

    fn plan_of(&self, sources: &[&LevelRecord], method: usize) -> Option<&Vec<Fraction>> {
        self.plans.get(&(numbers(sources), method))?.as_ref()
    }

    /// The ways to feed an input of `user`, in method and recipe order, each with what one level is planned to make of it.
    fn ways(
        &mut self,
        sources: &[&LevelRecord],
        target: usize,
        user: usize,
        input: &Input,
    ) -> Result<Vec<(Way, Fraction)>, DataError> {
        let mut ways = Vec::new();
        for (method, feeder) in self.def.methods.iter().enumerate() {
            if method == target
                || feeder.dug_by_the_day.is_some()
                || feeder.size_units == 0
                || self.recipes[method]
                    .iter()
                    .any(|recipe| recipe.herd.is_some())
                || !goods_made(self.rules, feeder)?
                    .iter()
                    .any(|good| self.gives(user, input, *good).positive())
            {
                continue;
            }
            self.plan(sources, method)?;
            // A method with recipes needs its water and its ground as any other.
            let Some(by_level) = self.plan_of(sources, method) else {
                continue;
            };
            let total = |made: &mut dyn Iterator<Item = (usize, &Fraction)>| {
                made.fold(Fraction::default(), |sum, (good, units)| {
                    sum.add(&units.mul(&self.gives(user, input, good)))
                })
            };
            let recipe = None;
            ways.push((
                Way { method, recipe },
                total(&mut by_level.iter().enumerate()),
            ));
            for (index, recipe) in self.recipes[method].iter().enumerate() {
                let recipe_index = Some(index);
                ways.push((
                    Way {
                        method,
                        recipe: recipe_index,
                    },
                    total(&mut recipe.made.iter().map(|(good, units)| (*good, units))),
                ));
            }
        }
        ways.retain(|(_, plan)| plan.positive());
        Ok(ways)
    }

    /// Feed `levels` more levels of `user`, which take first from what is `left` of the building's own. The lacks are reckoned
    /// for every input before the first is fed.
    #[expect(
        clippy::too_many_arguments,
        reason = "Each feeder is fed in turn from the same sources, store and choices."
    )]
    fn feed(
        &mut self,
        sources: &[&LevelRecord],
        target: usize,
        user: Way,
        levels: u64,
        left: &mut [Fraction],
        feeders: &mut Vec<Feeder>,
        chain: &mut Vec<usize>,
        chooser: &mut Chooser<'_>,
    ) -> Result<Result<(), NoSet>, DataError> {
        let Some(recipe) = user.recipe else {
            return Ok(Ok(()));
        };
        let mut lacks = Vec::new();
        for (index, (input, yearly)) in self.recipes[user.method][recipe].inputs.iter().enumerate()
        {
            let mut lack = yearly.mul(&Fraction::integer(u128::from(levels)));
            let own_fire = self.own_fire(user.method, input);
            for (good, held) in left.iter_mut().enumerate() {
                let supply = self.gives(user.method, input, good);
                let free = if own_fire {
                    held.saturating_sub(&self.spare[good])
                } else {
                    held.clone()
                };
                if !lack.positive() || !free.positive() || !supply.positive() {
                    continue;
                }
                let taken = free.min(&lack.div(&supply));
                *held = held.saturating_sub(&taken);
                lack = lack.saturating_sub(&taken.mul(&supply));
            }
            if lack.positive() {
                lacks.push((index, input.clone(), lack));
            }
        }
        chain.push(user.method);
        for (input_index, input, lack) in lacks {
            let ways = self.ways(sources, target, user.method, &input)?;
            let need = Need {
                user,
                input: input_index,
            };
            let (way, plan) = match chooser.choose(need, &ways) {
                Err(none) => return Ok(Err(none)),
                Ok(None) => continue,
                Ok(Some(way)) => way,
            };
            if chain.contains(&way.method) {
                return Ok(Err(NoSet));
            }
            let id = input_id(self.rules, &input);
            let at = feeders
                .iter()
                .position(|feeder| feeder.way.method == way.method);
            let at = match at {
                Some(at) if feeders[at].way != way => return Ok(Err(NoSet)),
                Some(at) => at,
                None if feeders.len() + 2 > MOST_KINDS => return Ok(Err(NoSet)),
                None => {
                    feeders.push(Feeder {
                        way,
                        levels: 0,
                        asked: BTreeMap::new(),
                    });
                    feeders.len() - 1
                }
            };
            let feeder = &mut feeders[at];
            // A feeder of several users has the fewest levels whose plan covers all that it is asked for.
            let asked = feeder.asked.entry(id).or_default();
            *asked = asked.add(&lack);
            let asked = asked.clone();
            let Some(needed) = levels_for(&asked, &plan) else {
                return Ok(Err(NoSet));
            };
            let more = needed.saturating_sub(feeder.levels);
            feeder.levels += more;
            if more > 0
                && let Err(none) =
                    self.feed(sources, target, way, more, left, feeders, chain, chooser)?
            {
                return Ok(Err(none));
            }
        }
        chain.pop();
        Ok(Ok(()))
    }

    fn reckon(
        &mut self,
        sources: &[&LevelRecord],
        target: Way,
        count: u64,
        chooser: &mut Chooser<'_>,
    ) -> Result<Option<Vec<Feeder>>, DataError> {
        let key = numbers(sources);
        let mut left = if let Some(has) = self.had.get(&key) {
            has.clone()
        } else {
            let has = self.has(sources);
            self.had.insert(key, has.clone());
            has
        };
        let mut feeders = Vec::new();
        let reckoned = self.feed(
            sources,
            target.method,
            target,
            count,
            &mut left,
            &mut feeders,
            &mut Vec::new(),
            chooser,
        )?;
        Ok(reckoned.is_ok().then_some(feeders))
    }

    fn units(&self, target: usize, count: u64, feeders: &[Feeder]) -> u64 {
        feeders
            .iter()
            .map(|feeder| (feeder.way.method, feeder.levels))
            .chain([(target, count)])
            .fold(0, |sum: u64, (method, levels)| {
                let size = u64::from(self.def.methods[method].size_units);
                sum.saturating_add(size.saturating_mul(levels))
            })
    }

    fn released(&self, sources: &[&LevelRecord]) -> u64 {
        sources.iter().fold(self.free, |sum, record| {
            sum.saturating_add(u64::from(
                self.def.methods[record.method as usize].size_units,
            ))
        })
    }

    /// Give every new level its ground and claim as any new level has them, the feeders first.
    fn place(
        &self,
        sources: &[&LevelRecord],
        groups: &[(usize, u64)],
    ) -> Result<Option<Vec<LevelGroup>>, DataError> {
        let mut usage = self.usage.clone();
        let mut land = std::borrow::Cow::Borrowed(self.land);
        let mut placed = Vec::<LevelGroup>::with_capacity(groups.len());
        for (method_index, count) in groups {
            let method = &self.def.methods[*method_index];
            let grounds = capacity_grounds(
                self.rules,
                self.def,
                &land,
                self.quality,
                &usage,
                sources,
                method,
                *count,
            );
            if grounds.len() as u64 != *count {
                return Ok(None);
            }
            let claims = claims_after(
                self.rules,
                self.def,
                &land,
                &usage,
                sources,
                method,
                grounds.len(),
            );
            let Some(ore_claims) = claims else {
                return Ok(None);
            };
            // A cell that a source gives back is open to every group, so no cell may be chosen twice.
            let taken = |cell: &u32| {
                placed
                    .iter()
                    .flat_map(|group| &group.ore_claims)
                    .any(|claim| {
                        claim
                            .saved()
                            .is_some_and(|claim| claim.cells.contains(cell))
                    })
            };
            if ore_claims.iter().any(|claim| {
                claim
                    .saved()
                    .is_none_or(|claim| claim.cells.iter().any(taken))
            }) {
                return Ok(None);
            }
            for (index, ground) in grounds.iter().enumerate() {
                let record = new_level(
                    self.rules,
                    self.def,
                    *method_index,
                    ground.clone(),
                    ore_claims.get(index),
                    (self.year, self.month),
                )?;
                usage.add(self.def, method, &record);
                if let Some(claim) = record.ore_claim.filter(|claim| !claim.cells.is_empty())
                    && let Some(reach) = &mut land.to_mut().ore_reach
                {
                    let holder = OreHolder {
                        place: reach.place,
                        building: self.building_index,
                        level: u32::MAX,
                    };
                    let holders = std::sync::Arc::make_mut(&mut reach.holders);
                    holders
                        .cells
                        .extend(claim.cells.into_iter().map(|cell| (cell, holder)));
                }
            }
            placed.push(LevelGroup {
                method: *method_index,
                grounds,
                ore_claims,
            });
        }
        Ok(Some(placed))
    }

    /// The first set for `count` levels of `target` that fits and can run, from the levels `start` that are given up. When a set
    /// needs more units than they free, `again` chooses levels of the same method for all of the set's units.
    pub(super) fn complete<'r>(
        &mut self,
        start: &[&'r LevelRecord],
        target: usize,
        count: u64,
        mut again: impl FnMut(u32, u64) -> Result<Option<Vec<&'r LevelRecord>>, DataError>,
    ) -> Result<Option<WorkSet<'r>>, DataError> {
        let mut settled = 0;
        for recipe in 0..self.recipes[target].len() {
            let way = Way {
                method: target,
                recipe: Some(recipe),
            };
            let mut choices = Choices::default();
            loop {
                let mut sources = start.to_vec();
                let mut set =
                    self.reckon(&sources, way, count, &mut Chooser::Next(&mut choices))?;
                if let Some(feeders) = &set
                    && self.units(target, count, feeders) > self.released(&sources)
                {
                    let units = self.units(target, count, feeders);
                    set = None;
                    if let Some(first) = start.first()
                        && let Some(more) = again(first.method, units)?
                    {
                        sources = more;
                        set = self.reckon(&sources, way, count, &mut Chooser::As(&choices.made))?;
                        set = set.filter(|feeders| {
                            self.units(target, count, feeders) <= self.released(&sources)
                        });
                    }
                }
                if let Some(feeders) = set {
                    let mut added = feeders
                        .iter()
                        .map(|feeder| feeder.way.method)
                        .collect::<Vec<_>>();
                    added.push(target);
                    settled += 1;
                    if self.running(&sources, &added)[target] {
                        let groups = feeders
                            .iter()
                            .map(|feeder| (feeder.way.method, feeder.levels))
                            .chain([(target, count)])
                            .collect::<Vec<_>>();
                        if let Some(groups) = self.place(&sources, &groups)? {
                            return Ok(Some(WorkSet { sources, groups }));
                        }
                    }
                }
                if settled == MOST_SETTLED {
                    return Ok(None);
                }
                if !choices.turn() {
                    break;
                }
            }
        }
        Ok(None)
    }
}

fn numbers(sources: &[&LevelRecord]) -> Vec<u32> {
    sources.iter().map(|record| record.number).collect()
}
