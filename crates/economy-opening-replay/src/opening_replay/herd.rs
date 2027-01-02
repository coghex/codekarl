//! Private historical herd quantities and exact recipe work.
use super::{calendar, error};
use crate::{
    BuildingState, BuildingType, DataError, Date, JobPool, LevelRecord, Method, Recipe,
    RecipeInput, Rules,
    grazing::{GrazingAccess, Pasture},
    herd_condition::{self, Conditions, Meal},
    opening_hands::{LevelHands, crew},
};
use ck_sim::exact_ratio::ExactRatio;

pub(super) fn work_budgets(
    def: &BuildingType,
    building: &BuildingState,
    pools: &[JobPool],
    staffed: &[u64],
    manager_pm: u64,
) -> Result<Vec<ExactRatio>, DataError> {
    let manager = ExactRatio::from_unsigned(manager_pm.into(), 1000);
    let mut work = vec![ExactRatio::ZERO; def.methods.len()];
    for pool in pools {
        if !def
            .methods
            .iter()
            .any(|method| method.producer.as_ref() == Some(&pool.job.id))
        {
            continue;
        }
        let days = crate::attributed_job_days(def, building, pools, staffed, &pool.job.id)?;
        for (record, days) in building.level_records.iter().zip(days) {
            let mi = record.method as usize;
            if def.methods[mi].producer.as_ref() == Some(&pool.job.id) {
                work[mi] += days * &manager;
            }
        }
    }
    Ok(work)
}

pub(super) struct HerdState {
    heads: Vec<u64>,
    pub(super) fleece: Vec<u64>,
    pub(super) offtake: Vec<ExactRatio>,
    milk_heads: Vec<ExactRatio>,
    pub(super) carcasses: Vec<Option<Carcass>>,
    /// How the animals stand; they begin the year healthy (CK-886).
    pub(super) conditions: Conditions,
    /// What the ground gives these heads on a day of one month. It stands until the month or the heads change.
    grass: Option<Grass>,
}

/// What the animals of a building find on a day of one month.
struct Grass {
    month: u8,
    /// By species, on the building's own ground and on common ground, in days of one head.
    own: Vec<ExactRatio>,
    common: Vec<ExactRatio>,
    /// The same as their meal, if they eat nothing else.
    meals: Vec<Meal>,
}

impl HerdState {
    pub(super) fn new(
        rules: &Rules,
        building: &BuildingState,
        first_day: Date,
    ) -> Result<Self, DataError> {
        Self::of(
            rules,
            &building.herds,
            building.method_levels.len(),
            first_day.month,
        )
    }

    /// The `animals` of each species as they stand at the start of `month`, in a building with so many `methods`.
    fn of(rules: &Rules, animals: &[u64], methods: usize, month: u8) -> Result<Self, DataError> {
        let heads = (0..rules.herd_species.len())
            .map(|s| animals.get(s).copied().unwrap_or(0))
            .collect::<Vec<_>>();
        let fleece = heads
            .iter()
            .zip(&rules.herd_species)
            .map(|(&heads, species)| {
                crate::herd::opening_fleece(heads, month, &species.shearing_months)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            fleece,
            offtake: vec![ExactRatio::ZERO; heads.len()],
            milk_heads: vec![ExactRatio::ZERO; heads.len()],
            heads,
            carcasses: (0..methods).map(|_| None).collect(),
            conditions: Conditions::default(),
            grass: None,
        })
    }

    pub(super) fn close_month(&mut self, rules: &Rules, month: u8) -> Result<(), DataError> {
        for (s, species) in rules.herd_species.iter().enumerate() {
            let months = &species.shearing_months;
            if months.is_empty() {
                continue;
            }
            if months.last() == Some(&month) {
                self.fleece[s] = 0;
            } else if !months.contains(&month) {
                let heads = u128::from(self.heads[s]);
                let grown = u128::from(self.fleece[s]) + heads * 1000;
                self.fleece[s] = u64::try_from(grown.min(heads * 12_000))
                    .map_err(|_| error("historical fleece exceeds u64"))?;
            }
        }
        Ok(())
    }

    pub(super) fn begin_day(&mut self, rules: &Rules, date: Date) {
        for (s, species) in rules.herd_species.iter().enumerate() {
            self.milk_heads[s] = ExactRatio::from(self.heads[s]);
            let net = herd_condition::net_births(species, self.conditions.points(s)).max(0);
            let annual = ExactRatio::from_unsigned(
                net.unsigned_abs() * u128::from(self.heads[s]),
                1_000_000,
            );
            self.offtake[s] = (&self.offtake[s]
                + &annual / ExactRatio::from(calendar::year_days(date.year)))
            .min(annual);
        }
    }

    /// What the building's ground gives the animals today, and then what each species may find on `common` ground.
    fn graze(
        &mut self,
        rules: &Rules,
        building: &BuildingState,
        common: &[ExactRatio],
        month: u8,
    ) -> Result<&Grass, DataError> {
        if self.grass.as_ref().is_none_or(|grass| grass.month != month) {
            let open = GrazingAccess::all_open();
            let own = Pasture::new(rules, month, open, "")?.at_home(building, &self.heads)?;
            let herds = self.heads.iter().zip(&own).enumerate();
            let meals = herds
                .map(|(s, (&heads, own))| herd_condition::meal_of(heads, own, common.get(s), None));
            self.grass = Some(Grass {
                month,
                meals: meals.collect(),
                own,
                common: common.to_vec(),
            });
        }
        Ok(self.grass.as_ref().expect("worked out above"))
    }

    /// The groups that the grass does not feed, as species, heads and what they graze in days of one head.
    pub(super) fn hungry(
        &mut self,
        rules: &Rules,
        building: &BuildingState,
        common: &[ExactRatio],
        month: u8,
    ) -> Result<Vec<(usize, u64, ExactRatio)>, DataError> {
        if self.heads.iter().all(|&heads| heads == 0) {
            return Ok(Vec::new());
        }
        let heads = self.heads.clone();
        let grass = self.graze(rules, building, common, month)?;
        let fed = |s: usize| match grass.common.get(s) {
            Some(common) => &grass.own[s] + common,
            None => grass.own[s].clone(),
        };
        let hungry = heads.into_iter().enumerate();
        let hungry = hungry.filter(|&(s, heads)| heads > 0 && grass.meals[s].fed_pm < 1000);
        Ok(hungry.map(|(s, heads)| (s, heads, fed(s))).collect())
    }

    /// The day's grass feeds the animals, and then what they have out of the stores, by species in days of one head. The weakest starve.
    /// Returns whether any did.
    pub(super) fn feed(
        &mut self,
        rules: &Rules,
        building: &BuildingState,
        common: &[ExactRatio],
        stored: &[(usize, ExactRatio)],
        date: Date,
    ) -> Result<bool, DataError> {
        if self.heads.iter().all(|&heads| heads == 0) {
            return Ok(false);
        }
        let heads = self.heads.clone();
        let grass = self.graze(rules, building, common, date.month)?;
        let mut meals = grass.meals.clone();
        for (s, days) in stored {
            meals[*s] = herd_condition::meal_of(
                heads[*s],
                &grass.own[*s],
                grass.common.get(*s),
                Some(days),
            );
        }
        let mut starved = false;
        for (s, meal) in meals.into_iter().enumerate() {
            let heads = self.heads[s];
            if heads == 0 {
                continue;
            }
            let mut condition = self.conditions.of(s);
            let dead = condition.feed(heads, meal, herd_condition::day_number(date))?;
            self.conditions.set(s, condition);
            if dead > 0 {
                starved = true;
                self.fleece[s] -= crate::herd::fleece_share(self.fleece[s], heads, dead)?;
                self.heads[s] -= dead;
                self.milk_heads[s] = ExactRatio::from(self.heads[s]);
                if self.heads[s] == 0 {
                    self.conditions.emptied(s);
                    self.offtake[s] = ExactRatio::ZERO;
                }
            }
        }
        if starved {
            self.grass = None;
        }
        Ok(starved)
    }

    pub(super) fn heads(&self) -> &[u64] {
        &self.heads
    }

    pub(super) fn run(
        &mut self,
        context: &HerdMethod<'_>,
        mi: usize,
        work: &mut ExactRatio,
        output: &mut [ExactRatio],
    ) -> Result<(), DataError> {
        if work.is_zero() {
            return Ok(());
        }
        let candidates = context.candidates(self)?;
        let month_days = u64::from(calendar::month_days(context.date.year, context.date.month));
        for candidate in &candidates.milk {
            self.milk(candidate, month_days, work, output);
        }
        for candidate in &candidates.shear {
            self.shear(candidate, work, output)?;
        }
        self.slaughter(context.rules, mi, &candidates.butcher, work, output);
        Ok(())
    }

    fn milk(
        &mut self,
        candidate: &Candidate<'_>,
        month_days: u64,
        work: &mut ExactRatio,
        output: &mut [ExactRatio],
    ) {
        let recipe = candidate.recipe;
        let h =
            ExactRatio::from_unsigned(recipe.input_units.into(), recipe.input_denominator.into());
        let w_head =
            ExactRatio::from_unsigned(recipe.work_milli.into(), (1000 * month_days).into()) / &h;
        let head_budget = &mut self.milk_heads[candidate.species];
        let worked = (&*work / &w_head).min(head_budget.clone());
        *head_budget -= &worked;
        *work -= &worked * w_head;
        let gives = herd_condition::share_pm(
            self.conditions.points(candidate.species),
            herd_condition::Give::Milk,
        );
        let scale = worked
            * ExactRatio::from_unsigned(
                u128::from(candidate.season_pm) * u128::from(gives),
                u128::from(1_000_000_000 * month_days),
            )
            / h;
        for &(g, amount) in &candidate.outputs {
            output[g] += &scale * ExactRatio::from(amount);
        }
    }

    fn shear(
        &mut self,
        candidate: &Candidate<'_>,
        work: &mut ExactRatio,
        output: &mut [ExactRatio],
    ) -> Result<(), DataError> {
        let present = &mut self.fleece[candidate.species];
        if *present == 0 {
            return Ok(());
        }
        let full_work = ExactRatio::from_unsigned(
            u128::from(self.heads[candidate.species]) * u128::from(candidate.recipe.work_milli),
            1000,
        );
        let drain = (&*work * ExactRatio::from(*present) / &full_work)
            .floor()
            .min(ExactRatio::from(*present));
        let drained = u64::try_from(drain.to_integer())
            .map_err(|_| error("invalid historical fleece drain"))?;
        *work -= full_work * ExactRatio::from_unsigned(drained.into(), (*present).into());
        *present -= drained;
        for &(g, amount) in &candidate.outputs {
            output[g] +=
                ExactRatio::from_unsigned(u128::from(amount) * u128::from(drained), 12_000_000);
        }
        Ok(())
    }

    fn slaughter(
        &mut self,
        rules: &Rules,
        mi: usize,
        candidates: &[Candidate<'_>],
        work: &mut ExactRatio,
        output: &mut [ExactRatio],
    ) {
        let carcass = &mut self.carcasses[mi];
        while !work.is_zero() {
            if carcass.is_none() {
                let Some(candidate) = candidates
                    .iter()
                    .find(|c| self.offtake[c.species] >= ExactRatio::from(1_u64))
                else {
                    break;
                };
                self.offtake[candidate.species] -= ExactRatio::from(1_u64);
                let points = self.conditions.points(candidate.species);
                *carcass = Some(Carcass::new(rules, candidate, points));
            }
            let active = carcass.as_mut().expect("active carcass");
            active.spend(work, output);
            if active.remaining_work_milli.is_zero() {
                *carcass = None;
            }
        }
    }
}

/// The whole pounds of wool that the shearers among these levels take from the flocks of `heads` in the year from `calendar`, by good: the
/// year before the start works it out in the same way (CK-816).
///
/// # Errors
/// Returns an error for a state that does not fit the rules.
///
/// # Panics
/// Panics for an input that the rules do not allow.
pub fn year_clip(
    rules: &Rules,
    definition: &BuildingType,
    (records, hands): (&[LevelRecord], Option<&[LevelHands]>),
    heads: &[u64],
    culture: Option<&str>,
    (year, month): (u16, u8),
) -> Result<Vec<u64>, DataError> {
    let mut output = vec![ExactRatio::ZERO; rules.goods.len()];
    let mut workers = vec![0_u64; definition.methods.len()];
    for (number, record) in records.iter().enumerate() {
        let index = record.method as usize;
        let method = &definition.methods[index];
        let shears = |recipe: &Recipe| matches!(recipe.input, RecipeInput::Shear(_));
        if method.recipes.is_empty() || !method.recipes.iter().all(shears) {
            continue;
        }
        let hands = hands.and_then(|hands| hands.get(number)).cloned();
        let hands = hands.unwrap_or_else(|| crew(&mut None, method, Some(record)));
        workers[index] += hands.producing(method).0;
    }
    if workers.iter().all(|workers| *workers == 0) {
        return Ok(vec![0; rules.goods.len()]);
    }
    let mut herd = HerdState::of(rules, heads, definition.methods.len(), month)?;
    for offset in 0..12_u16 {
        let of_all = u16::from(month - 1) + offset;
        let date = Date {
            year: year
                .checked_add(of_all / 12)
                .ok_or_else(|| error("historical calendar overflow"))?,
            month: u8::try_from(of_all % 12 + 1).expect("a month fits"),
            day: 1,
            hour: 0,
        };
        let days = u64::from(calendar::month_days(date.year, date.month));
        for (index, method) in definition.methods.iter().enumerate() {
            let context = HerdMethod {
                rules,
                method,
                culture,
                date,
            };
            let mut work = ExactRatio::from(workers[index] * days);
            herd.run(&context, index, &mut work, &mut output)?;
        }
        herd.close_month(rules, date.month)?;
    }
    output
        .into_iter()
        .map(|units| {
            u64::try_from(units.to_integer()).map_err(|_| error("historical clip exceeds u64"))
        })
        .collect()
}

pub(super) struct HerdMethod<'a> {
    pub(super) rules: &'a Rules,
    pub(super) method: &'a Method,
    pub(super) culture: Option<&'a str>,
    pub(super) date: Date,
}

struct Candidate<'a> {
    recipe: &'a Recipe,
    species: usize,
    outputs: Vec<(usize, u64)>,
    season_pm: u16,
    priority: ExactRatio,
}

#[derive(Default)]
struct Candidates<'a> {
    milk: Vec<Candidate<'a>>,
    shear: Vec<Candidate<'a>>,
    butcher: Vec<Candidate<'a>>,
}

impl HerdMethod<'_> {
    fn candidates(&self, herd: &HerdState) -> Result<Candidates<'_>, DataError> {
        let mut result = Candidates::default();
        for recipe in &self.method.recipes {
            let animal = match &recipe.input {
                RecipeInput::Milk(animal)
                | RecipeInput::Shear(animal)
                | RecipeInput::Butcher(animal) => animal,
                RecipeInput::Good(_) | RecipeInput::Class(_) => continue,
            };
            let season_pm = self.season(recipe)?;
            if season_pm == 0 {
                continue;
            }
            let species = self
                .rules
                .herd_species
                .iter()
                .position(|s| &s.animal == animal)
                .ok_or_else(|| error("unknown historical herd species"))?;
            let heads = herd.heads[species];
            if heads == 0 {
                continue;
            }
            let (outputs, value) = self.valued_outputs(recipe)?;
            let per_work = value.clone() / ExactRatio::from(recipe.work_milli);
            let (list, priority) = match &recipe.input {
                RecipeInput::Milk(_)
                    if self
                        .culture
                        .is_some_and(|culture| self.rules.peoples.milks(culture, animal)) =>
                {
                    (&mut result.milk, per_work * ExactRatio::from(season_pm))
                }
                RecipeInput::Shear(_)
                    if self.rules.herd_species[species]
                        .shearing_months
                        .contains(&self.date.month)
                        && herd.fleece[species] > 0 =>
                {
                    (
                        &mut result.shear,
                        per_work
                            * ExactRatio::from_unsigned(herd.fleece[species].into(), heads.into()),
                    )
                }
                RecipeInput::Butcher(_)
                    if self
                        .culture
                        .is_some_and(|culture| self.rules.peoples.eats(culture, animal)) =>
                {
                    let price = self
                        .rules
                        .goods
                        .iter()
                        .find(|g| &g.id == animal)
                        .ok_or_else(|| error("unknown historical animal good"))?
                        .base_price;
                    if value <= ExactRatio::from(u128::from(price) * 1000) {
                        continue;
                    }
                    (&mut result.butcher, per_work)
                }
                _ => continue,
            };
            list.push(Candidate {
                recipe,
                species,
                outputs,
                season_pm,
                priority,
            });
        }
        for list in [&mut result.milk, &mut result.shear, &mut result.butcher] {
            // Stable sorting preserves recipe declaration order on exact ties.
            list.sort_by(|a, b| b.priority.cmp(&a.priority));
        }
        Ok(result)
    }

    fn season(&self, recipe: &Recipe) -> Result<u16, DataError> {
        recipe.season.as_ref().map_or(Ok(1000), |key| {
            self.rules
                .seasons
                .get(key)
                .and_then(|months| months.get(usize::from(self.date.month - 1)))
                .copied()
                .ok_or_else(|| error("unknown historical recipe season"))
        })
    }

    fn valued_outputs(
        &self,
        recipe: &Recipe,
    ) -> Result<(Vec<(usize, u64)>, ExactRatio), DataError> {
        let mut outputs = Vec::new();
        let mut value = ExactRatio::ZERO;
        for (id, &amount) in &recipe.outputs_milli {
            let g = self
                .rules
                .goods
                .iter()
                .position(|g| &g.id == id)
                .ok_or_else(|| error("unknown historical recipe good"))?;
            value +=
                ExactRatio::from(u128::from(amount) * u128::from(self.rules.goods[g].base_price));
            if crate::trade_data::expedition::species_of(self.rules, g).is_none() {
                outputs.push((g, amount));
            }
        }
        Ok((outputs, value))
    }
}

pub(super) struct Carcass {
    remaining_work_milli: ExactRatio,
    remaining_outputs_milli: Vec<(usize, ExactRatio)>,
}

impl Carcass {
    /// The carcass of an animal in the condition of its herd: what it gives is settled now (CK-886).
    fn new(rules: &Rules, candidate: &Candidate<'_>, points: u32) -> Self {
        Self {
            remaining_work_milli: ExactRatio::from(candidate.recipe.work_milli),
            remaining_outputs_milli: candidate
                .outputs
                .iter()
                .map(|&(g, amount)| {
                    let share = herd_condition::carcass_pm(rules, &rules.goods[g].id, points);
                    let amount = u128::from(amount) * u128::from(share) / 1000;
                    (g, ExactRatio::from(amount))
                })
                .collect(),
        }
    }

    fn spend(&mut self, work: &mut ExactRatio, output: &mut [ExactRatio]) {
        let thousand = ExactRatio::from(1000_u64);
        let spent = (&*work * &thousand).min(self.remaining_work_milli.clone());
        let fraction = &spent / &self.remaining_work_milli;
        for (g, remaining) in &mut self.remaining_outputs_milli {
            let produced = &*remaining * &fraction;
            *remaining -= &produced;
            output[*g] += produced / &thousand;
        }
        self.remaining_work_milli -= &spent;
        *work -= spent / thousand;
    }
}
