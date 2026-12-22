//! Opening population.

use super::{
    BTreeMap, CounterBuckets, DataError, EconomyState, PopConsumption, PopGenetics, PopState,
    Rules, births, clothing, cold, deaths, disease, missing_data, population, weight,
};

/// The heads (workers and dependents) of every culture with a pop, over all places.
pub(super) fn culture_populations(
    state: &EconomyState,
) -> Result<BTreeMap<String, u64>, DataError> {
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
