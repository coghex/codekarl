//! The people a place has for its levels when the start gives each building its work (CK-815).
//!
//! It counts adults by kind alone, and only to choose levels. Who is really hired is decided afterwards.

use ck_sim::exact_ratio::ExactRatio;

use crate::{
    BTreeMap, BuildingType, DataError, LevelRecord, Method, PopState, Rules, opening_recipes,
    start_formulas::LevelOutput,
};

/// The adults of a place that no level has taken yet, by kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FreeHands {
    free: BTreeMap<String, u64>,
}

/// The people one level has for one job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobHands {
    pub(crate) places: u64,
    /// How many of its places have somebody.
    pub filled: u64,
    /// Whom it took, in the order of the job's kinds.
    taken: Vec<(String, u64)>,
}

/// The people of one level, for each job of its method in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelHands {
    /// The people of each job, in the order of the method.
    pub jobs: Vec<JobHands>,
}

impl FreeHands {
    /// The adults of these pops, by kind.
    #[must_use]
    pub fn of(pops: &[PopState]) -> Self {
        let mut free = BTreeMap::new();
        for pop in pops {
            let adults: &mut u64 = free.entry(pop.kind.clone()).or_default();
            *adults = adults.saturating_add(pop.workers);
        }
        Self { free }
    }

    /// Take up to `places` people of the `kinds`, each kind to its last before the next.
    pub fn take(&mut self, kinds: &[String], places: u64) -> JobHands {
        let mut open = places;
        let mut taken = Vec::new();
        for kind in kinds {
            let Some(free) = self.free.get_mut(kind) else {
                continue;
            };
            let hands = open.min(*free);
            if hands > 0 {
                *free -= hands;
                open -= hands;
                taken.push((kind.clone(), hands));
            }
        }
        JobHands {
            places,
            filled: places - open,
            taken,
        }
    }

    /// Give back the people of a level that makes way for another.
    pub fn give_back(&mut self, level: LevelHands) {
        for (kind, hands) in level.jobs.into_iter().flat_map(|job| job.taken) {
            *self.free.entry(kind).or_default() += hands;
        }
    }

    /// Take the people a trial gave a level, who are all still here.
    pub fn spend(&mut self, level: &LevelHands) {
        for (kind, hands) in level.jobs.iter().flat_map(|job| &job.taken) {
            if let Some(free) = self.free.get_mut(kind) {
                *free = free.saturating_sub(*hands);
            }
        }
    }
}

impl JobHands {
    /// Whether somebody of the `kinds` has the job.
    #[must_use]
    pub fn has(&self, kinds: &[String]) -> bool {
        self.taken.iter().any(|(kind, _)| kinds.contains(kind))
    }

    /// Give up one person of the `kinds`, the last taken first. Returns whether there was one.
    pub fn give_one(&mut self, kinds: &[String]) -> bool {
        let Some(index) = self
            .taken
            .iter()
            .rposition(|(kind, _)| kinds.contains(kind))
        else {
            return false;
        };
        self.filled -= 1;
        self.taken[index].1 -= 1;
        if self.taken[index].1 == 0 {
            self.taken.remove(index);
        }
        true
    }
}

impl LevelHands {
    /// Whether somebody does the work of the level: a manager alone does not.
    #[must_use]
    pub fn works(&self, method: &Method) -> bool {
        let mut jobs = method.jobs.iter().zip(&self.jobs);
        jobs.any(|(job, hands)| !job.manager && hands.filled > 0)
    }

    /// Whether as many are at each piece of the work as `before`.
    #[must_use]
    pub fn works_as(&self, before: &Self, method: &Method) -> bool {
        let mut jobs = method.jobs.iter().zip(self.jobs.iter().zip(&before.jobs));
        jobs.all(|(job, (now, before))| job.manager || now.filled >= before.filled)
    }

    /// The filled and all places of the jobs that make `good`, as `good_staffing` picks them.
    #[must_use]
    pub fn making(&self, method: &Method, good: &str) -> (u64, u64) {
        let maker = method.made_by.get(good);
        self.sum(method, |job| maker.map_or(!job.manager, |id| job.id == *id))
    }

    /// The filled and all places of the job that works the method's recipes.
    #[must_use]
    pub fn producing(&self, method: &Method) -> (u64, u64) {
        self.sum(method, |job| Some(&job.id) == method.producer.as_ref())
    }

    /// The filled and all places of the work itself, without the managers.
    #[must_use]
    pub fn working(&self, method: &Method) -> (u64, u64) {
        self.sum(method, |job| !job.manager)
    }

    fn sum(&self, method: &Method, counts: impl Fn(&crate::ProductionJob) -> bool) -> (u64, u64) {
        let jobs = method.jobs.iter().zip(&self.jobs);
        jobs.filter(|(job, _)| counts(job))
            .fold((0, 0), |(filled, places), (_, hands)| {
                (filled + hands.filled, places + hands.places)
            })
    }
}

/// The part of the places that is filled: work without places needs nobody.
pub(crate) fn share((filled, places): (u64, u64)) -> ExactRatio {
    if places == 0 {
        return ExactRatio::from(1_u64);
    }
    ExactRatio::from_signed(filled.into(), places.into())
}

/// What the people there make of `units` that all places would make, in whole units. Work without places needs nobody.
pub(crate) fn worked(units: u128, (filled, places): (u64, u64)) -> u128 {
    if places == 0 {
        return units;
    }
    units.saturating_mul(filled.into()) / u128::from(places)
}

/// The people a level of `method` gets from `free`: everybody it can use where nobody is counted, as at a demesne, which finds its
/// people afterwards (CK-704). A `record` across the water has the places its boat can keep busy.
pub fn crew(
    free: &mut Option<FreeHands>,
    method: &Method,
    record: Option<&LevelRecord>,
) -> LevelHands {
    let jobs = method.jobs.iter().map(|job| {
        let places = record.map_or(job.places.into(), |record| record.places_of(job.places));
        match free {
            Some(free) => free.take(&job.pop_types, places),
            None => JobHands {
                places,
                filled: places,
                taken: Vec::new(),
            },
        }
    });
    LevelHands {
        jobs: jobs.collect(),
    }
}

/// As `crew`, but none and nobody taken where nobody would do the work.
pub fn working_crew(
    free: &mut Option<FreeHands>,
    method: &Method,
    record: Option<&LevelRecord>,
) -> Option<LevelHands> {
    let mut left = free.clone();
    let hands = crew(&mut left, method, record);
    if free.is_some() && !hands.works(method) {
        return None;
    }
    *free = left;
    Some(hands)
}

/// Leave of the `output` of a level what its people make of it: each good by the job that makes it, and what comes with their harvest by
/// weight.
pub fn work_output(rules: &Rules, method: &Method, hands: &LevelHands, output: &mut LevelOutput) {
    for (good, units) in output.iter_mut() {
        *units = worked(*units, hands.making(method, &rules.goods[*good].id));
    }
    let harvest = |id: &str| {
        let of_it = output
            .iter()
            .filter(|(good, _)| rules.goods[*good].id == id);
        of_it.map(|(_, units)| *units).sum()
    };
    let byproducts = weight_byproducts(rules, method, harvest);
    output.extend(byproducts);
}

/// What comes by weight with a level's `harvest` of each good, as straw with the grain: what its people did harvest, before anything is
/// brewed of it.
pub(crate) fn weight_byproducts(
    rules: &Rules,
    method: &Method,
    harvest: impl Fn(&str) -> u128,
) -> LevelOutput {
    let index = |id: &str| rules.goods.iter().position(|good| good.id == id);
    let weight = |good: usize| u128::from(rules.goods[good].weight_g);
    let mut byproducts = LevelOutput::new();
    for byproduct in &method.weight_byproducts {
        let Some(made) = index(&byproduct.good).filter(|made| weight(*made) > 0) else {
            continue;
        };
        let grams = byproduct
            .from
            .iter()
            .filter_map(|id| Some(harvest(id).saturating_mul(weight(index(id)?))))
            .fold(0, u128::saturating_add);
        let units = grams.saturating_mul(byproduct.ratio_pm.into()) / (1000 * weight(made));
        if units > 0 {
            byproducts.push((made, units));
        }
    }
    byproducts
}

/// The people a candidate would have, for its level and then each one placed with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Crew {
    /// The people of each level.
    pub hands: Vec<LevelHands>,
    /// The methods left out of it because nobody was left to work them.
    pub without: Vec<usize>,
}

/// Levels of a building, each with the people it has.
#[derive(Clone, Default)]
pub struct Levels {
    /// The levels.
    pub records: Vec<LevelRecord>,
    /// The people of each level, in the order of `records`.
    pub hands: Vec<LevelHands>,
}

impl Levels {
    /// The `records` with every place filled.
    #[must_use]
    pub fn full(building: &BuildingType, records: &[LevelRecord]) -> Self {
        let full = |record: &LevelRecord| {
            let method = &building.methods[record.method as usize];
            crew(&mut None, method, Some(record))
        };
        Self {
            records: records.to_vec(),
            hands: records.iter().map(full).collect(),
        }
    }

    /// Add a level with its people.
    pub fn push(&mut self, record: LevelRecord, hands: LevelHands) {
        self.records.push(record);
        self.hands.push(hands);
    }

    /// What the herds of these levels and the work on them make in a year.
    ///
    /// # Errors
    /// Returns an error when the building does not fit the rules or an amount overflows.
    pub fn project(
        &self,
        rules: &Rules,
        building: &BuildingType,
        culture: &str,
        calendar: (u16, u8),
    ) -> Result<Vec<ExactRatio>, DataError> {
        let levels = (&self.records[..], Some(&self.hands[..]));
        opening_recipes::project_herds(rules, building, levels, None, culture, calendar)
    }
}
