//! Opening population.

use super::{
    BTreeMap, BuildingState, BuildingType, CounterBuckets, DataError, EconomyState, JobPool,
    PopConsumption, PopGenetics, PopState, Rules, births, building_job_pools, clothing, cold,
    deaths, disease, fill_starting_employment, is_workshop_or_camp, level_job_pools, missing_data,
    population, weight,
};

/// The heads (workers and dependents) of every culture with a pop, over all places.
///
/// # Errors
/// Returns an error if the heads overflow.
pub fn culture_populations(state: &EconomyState) -> Result<BTreeMap<String, u64>, DataError> {
    let mut populations = BTreeMap::<String, u64>::new();
    for pop in state.places.iter().flat_map(|place| &place.pops) {
        let heads = pop.workers.checked_add(pop.dependents).ok_or_else(|| {
            missing_data("culture_goods.population".into(), "population overflow")
        })?;
        let count = populations.entry(pop.culture.clone()).or_default();
        *count = count.checked_add(heads).ok_or_else(|| {
            missing_data("culture_goods.population".into(), "population overflow")
        })?;
    }
    Ok(populations)
}

/// The smallest household whose workers, by the labourer type's dependent share, number at least
/// `workers`: the constructor's `h - floor(h * dependent_pm / 1000)` reaches the target.
pub(super) fn labourer_household_heads(rules: &Rules, workers: u64) -> Result<u64, DataError> {
    let pop_type = rules
        .pop_types
        .iter()
        .find(|item| item.id == "labourer")
        .ok_or_else(|| missing_data("pop_types.labourer".to_owned(), "definition is missing"))?;
    if workers > 0 && pop_type.dependent_pm >= 1000 {
        return Err(missing_data(
            "pop_types.labourer".to_owned(),
            "a household with that dependent share has no workers",
        ));
    }
    let mut heads = workers;
    while heads - heads * u64::from(pop_type.dependent_pm) / 1000 < workers {
        heads += 1;
    }
    Ok(heads)
}

/// The jobs of a building's levels that a labourer may hold.
fn labourers_jobs(rules: &Rules, building: &BuildingState) -> Result<Vec<JobPool>, DataError> {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(|| {
            missing_data(format!("buildings.{}", building.kind), "definition missing")
        })?;
    building_job_pools(definition, building).map(for_labourers)
}

/// The jobs that a labourer may hold.
fn for_labourers(mut pools: Vec<JobPool>) -> Vec<JobPool> {
    pools.retain(|pool| pool.job.pop_types.iter().any(|kind| kind == "labourer"));
    pools
}

/// The people of the smallest labourer household with a worker for each place of a demesne's `levels` that a labourer
/// may hold, the managers' left out: the least [`EstateHousehold`] can be.
pub(super) fn demesne_household_heads(
    rules: &Rules,
    demesne: &BuildingType,
    levels: &[u32],
) -> Result<u64, DataError> {
    let mut pools = for_labourers(level_job_pools(demesne, levels)?);
    pools.retain(|pool| !pool.job.manager);
    labourer_household_heads(rules, places_of(&pools)?)
}

fn places_of(pools: &[JobPool]) -> Result<u64, DataError> {
    pools
        .iter()
        .try_fold(0_u64, |sum, pool| sum.checked_add(pool.places))
        .ok_or_else(|| missing_data("nobles.labourers".into(), "job places overflow"))
}

/// The labourer household of a noble's demesne (CK-704): whose it is, and the place's pops without it.
pub(super) struct EstateHousehold<'a> {
    rules: &'a Rules,
    place: &'a str,
    culture: &'a str,
    religion: &'a str,
    others: Vec<PopState>,
    /// The demesne's places a labourer may hold, without the managers'.
    counted: u64,
}

impl<'a> EstateHousehold<'a> {
    /// The household for the levels of `demesne`, or none when they give a labourer no work.
    pub(super) fn new(
        rules: &'a Rules,
        place: &'a str,
        (culture, religion): (&'a str, &'a str),
        others: &[PopState],
        demesne: &BuildingState,
    ) -> Result<Option<Self>, DataError> {
        let mut jobs = labourers_jobs(rules, demesne)?;
        jobs.retain(|pool| !pool.job.manager);
        let counted = places_of(&jobs)?;
        Ok((counted > 0).then(|| Self {
            rules,
            place,
            culture,
            religion,
            others: others.to_vec(),
            counted,
        }))
    }

    /// `pops` and a household with `workers`.
    fn beside(&self, mut pops: Vec<PopState>, workers: u64) -> Result<Vec<PopState>, DataError> {
        let heads = labourer_household_heads(self.rules, workers)?;
        let household = make_pop(self.rules, "labourer", self.culture, self.religion, heads)?;
        merge_into_cohort(&mut pops, household)?;
        Ok(pops)
    }

    /// The place's pops with one worker for each counted place, which is the least the household can be.
    pub(super) fn at_least(&self) -> Result<Vec<PopState>, DataError> {
        self.beside(self.others.clone(), self.counted)
    }

    /// The place's pops with the smallest household that leaves no counted place empty when `buildings` hire as the
    /// opening does. Beside a monastery or nunnery that house and its own labourers are left out of the trial. So are the workshops and
    /// camps, which hire labourers only after the demesne (CK-821).
    pub(super) fn fitted(&self, buildings: &[BuildingState]) -> Result<Vec<PopState>, DataError> {
        let religious =
            |building: &BuildingState| ["monastery", "nunnery"].contains(&building.kind.as_str());
        let mut others = self.others.clone();
        if buildings.iter().any(religious) {
            for pop in others.iter_mut().filter(|pop| pop.kind == "labourer") {
                pop.workers = 0;
                pop.dependents = 0;
                pop.cells = population::Population::default();
            }
        }
        let mut hiring = buildings
            .iter()
            .filter(|building| !religious(building) && !is_workshop_or_camp(&building.kind))
            .cloned()
            .collect::<Vec<_>>();
        let demesne = hiring
            .iter()
            .position(|building| building.kind == "demesne")
            .ok_or_else(|| missing_data("nobles.labourers".into(), "demesne missing"))?;
        let mut jobs = labourers_jobs(self.rules, &hiring[demesne])?;
        jobs.retain(|pool| !pool.job.manager);
        let never_filled = |pool: &JobPool| {
            missing_data(
                format!("places.{}.demesne.{}", self.place, pool.job.id),
                "no labourer household fills every place of this job",
            )
        };
        for pool in &jobs {
            let most = |share| population::sex_capacity(pool.places, share);
            let admitted = pool
                .job
                .sex_max
                .as_ref()
                .map_or(Some(pool.places), |shares| {
                    most(shares.women)?.checked_add(most(shares.men)?)
                });
            if admitted.is_none_or(|admitted| admitted < pool.places) {
                return Err(never_filled(pool));
            }
        }
        // With a man and a woman for every place a labourer may hold, a place still empty is one the limits forbid.
        let mut most = 0_u64;
        for building in &hiring {
            most = places_of(&labourers_jobs(self.rules, building)?)?
                .checked_mul(2)
                .and_then(|places| most.checked_add(places))
                .ok_or_else(|| missing_data("nobles.labourers".into(), "job places overflow"))?;
        }
        for workers in self.counted..=most {
            let mut pops = self.beside(others.clone(), workers)?;
            fill_starting_employment(self.rules, &mut pops, &mut hiring);
            let empty = jobs.iter().find(|pool| {
                let filled = hiring[demesne]
                    .employment
                    .iter()
                    .filter_map(|entry| entry.jobs.get(&pool.job.id))
                    .sum::<u64>();
                filled < pool.places
            });
            match empty {
                None => return self.beside(self.others.clone(), workers),
                Some(pool) if workers == most => return Err(never_filled(pool)),
                Some(_) => {}
            }
        }
        Err(missing_data(
            "nobles.labourers".into(),
            "no household was tried",
        ))
    }
}

/// Add `household` to the place's pop of the same type, culture and religion, or as a new pop
/// when there is none (what `ensure_pop` does for movers).
pub(super) fn merge_into_cohort(
    pops: &mut Vec<PopState>,
    household: PopState,
) -> Result<(), DataError> {
    let Some(cohort) = pops.iter_mut().find(|pop| {
        pop.kind == household.kind
            && pop.culture == household.culture
            && pop.religion == household.religion
    }) else {
        pops.push(household);
        return Ok(());
    };
    let before = (cohort.workers, cohort.dependents);
    cohort.workers = cohort
        .workers
        .checked_add(household.workers)
        .ok_or_else(|| missing_data("start.household".to_owned(), "worker count overflow"))?;
    cohort.dependents = cohort
        .dependents
        .checked_add(household.dependents)
        .ok_or_else(|| missing_data("start.household".to_owned(), "dependent count overflow"))?;
    cohort.cells =
        population::Population::opening(cohort.workers, cohort.dependents, cohort.kind == "clergy");
    for (stock, added) in cohort.stock.iter_mut().zip(&household.stock) {
        *stock = stock
            .checked_add(*added)
            .ok_or_else(|| missing_data("start.household".to_owned(), "stock overflow"))?;
    }
    // The merged heads join the cohort, so its genetic state is the people-weighted average (a household of the same
    // culture carries the same seeded state, which this leaves unchanged). It runs after the count checks above, so
    // their named refusals come first.
    let heads = |workers: u64, dependents: u64| {
        workers
            .checked_add(dependents)
            .ok_or_else(|| missing_data("start.household".to_owned(), "head count overflow"))
    };
    let (own, added) = (
        heads(before.0, before.1)?,
        heads(household.workers, household.dependents)?,
    );
    cohort
        .genetics
        .blend(own, &household.genetics, added)
        .map_err(|error| missing_data("start.household".to_owned(), &error.to_string()))?;
    cohort.leave_carry =
        u16::try_from((u32::from(cohort.leave_carry) + u32::from(household.leave_carry)) % 1000)
            .expect("remainder is below 1000");
    Ok(())
}

fn seed_genetics(rules: &Rules, culture: &str) -> Result<PopGenetics, DataError> {
    if rules.genetics.is_empty() {
        // Rules built without genetic data (unit fixtures) leave the state unseeded.
        return Ok(PopGenetics::default());
    }
    rules.genetics.seed_pop(culture).ok_or_else(|| {
        missing_data(
            format!("culture_start.{culture}"),
            "culture has no genetic start set",
        )
    })
}

pub(super) fn make_pop(
    rules: &Rules,
    kind: &str,
    culture: &str,
    religion: &str,
    people: u64,
) -> Result<PopState, DataError> {
    let pop_type = rules
        .pop_types
        .iter()
        .find(|item| item.id == kind)
        .ok_or_else(|| missing_data(format!("pop_types.{kind}"), "definition is missing"))?;
    let dependents = u64::from(pop_type.dependent_pm)
        .checked_mul(people)
        .ok_or_else(|| missing_data(format!("pop_types.{kind}"), "starting population overflow"))?
        / 1000;
    let workers = people - dependents;
    let starting_needs = rules
        .starting_needs_pm
        .get(kind)
        .ok_or_else(|| missing_data(format!("starting_needs_pm.{kind}"), "value is missing"))?;
    let genetics = seed_genetics(rules, culture)?;
    // Every cell starts at the pop's genetic height, strength and baseline mass (CK-459 §1.3, §2.1).
    let cell_weights = weight::CellWeights::at_genetics(rules, &genetics)
        .ok_or_else(|| missing_data(format!("pops.{kind}.body"), "invalid starting body"))?;
    Ok(PopState {
        delivery_plan: births::DeliveryPlan::default(),
        leave_carry: 0,
        ageing: population::Ageing::default(),
        employment_allocations: Default::default(),
        condition_states: None,
        cell_weights,
        cold_state: cold::ColdState::default(),
        clothing_state: clothing::ClothingState::default(),
        disease_state: disease::DiseaseStates::default(),
        death_plans: deaths::DeathPlans::default(),
        demography: deaths::DemographyCounters::default(),
        cells: population::Population::opening(workers, dependents, kind == "clergy"),
        id: 0,
        kind: kind.to_owned(),
        culture: culture.to_owned(),
        religion: religion.to_owned(),
        literacy_pm: 0,
        workers,
        dependents,
        employment: Vec::new(),
        stock: vec![0; rules.goods.len()],
        consumption: PopConsumption {
            pantry_kcal: vec![0; rules.goods.len()],
            ticking_carries: vec![0; rules.goods.len()],
            food_part_pm: starting_needs[0],
            necessities_pm: starting_needs[0],
            niceties_pm: starting_needs[1],
            luxuries_pm: starting_needs[2],
            ..PopConsumption::default()
        },
        counters: CounterBuckets::default(),
        short_on_rent: false,
        housed_last: false,
        genetics,
        pending_births: 0,
        pending_deaths: 0,
    })
}
