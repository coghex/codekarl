//! Opening population.

use super::{
    BuildingState, BuildingType, DataError, JobPool, PopState, Rules, building_job_pools,
    fill_starting_employment, is_workshop_or_camp, level_job_pools, make_pop, merge_into_cohort,
    missing_data, population,
};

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
