//! Peasants without work take the empty labourers' places of a monastery or nunnery, once, just before the replayed year (CK-707).

use super::{
    BTreeMap, BuildingState, DataError, Date, EconomyState, OpeningTurn, PlaceState, PopState,
    Rules, SexCounts, StartLocation, allocate_pop_id, building_job_pools, first_payday_for_start,
    make_pop, missing_data,
    opening_employment::{call_next, opening_space},
    opening_output_for_records,
    population::{PersonCell, Population, Sex, Stage},
    population_moves::append_pop,
    report_unstaffed_shearers, seed_unpaid_work,
    starting_state_builder::{grant_opening_credit, seed_owners_food, settled_month},
    starting_vacancies,
};
use crate::{deaths::DeathPlans, population_transfer};
use std::collections::BTreeSet;

/// The named people of each household in their cells of age and sex, by place and then by the household's slot. A place or a
/// slot that is missing has none.
pub type NamedPeople = BTreeMap<String, Vec<Population>>;

/// What the opening's last hiring needs and the households do not show (CK-707).
#[derive(Clone, Copy, Debug)]
pub struct OpeningPeople<'a> {
    /// The seed of the scenario's start, from which a new household gets its credit.
    pub seed: u64,
    /// The people who are never hired and never moved.
    pub named: &'a NamedPeople,
}

static NOBODY: NamedPeople = BTreeMap::new();

impl OpeningPeople<'_> {
    /// An opening without a named person.
    #[must_use]
    pub const fn unnamed(seed: u64) -> Self {
        Self {
            seed,
            named: &NOBODY,
        }
    }
}

const STAGES: [Stage; 5] = [
    Stage::Infant,
    Stage::Child,
    Stage::Adult,
    Stage::Disabled,
    Stage::Elder,
];

/// A peasant household of the place: its anonymous people, and whom it gives.
struct Giver {
    slot: usize,
    home: Population,
    employed: SexCounts,
    free: SexCounts,
    /// The hired by building and job.
    hired: BTreeMap<(usize, String), SexCounts>,
}

impl Giver {
    fn new(place: &PlaceState, slot: usize, named: Option<&Population>) -> Result<Self, DataError> {
        let pop = &place.pops[slot];
        let refuse = |problem: &str| {
            missing_data(
                format!("places.{}.pops.{slot}.{}", place.id, pop.kind),
                problem,
            )
        };
        let nobody = Population::default();
        let home = pop
            .cells
            .without(named.unwrap_or(&nobody))
            .ok_or_else(|| refuse("a cell holds fewer people than named ones"))?;
        let mut employed = SexCounts::default();
        for counts in place
            .buildings
            .iter()
            .flat_map(|building| building.employment[slot].sex_jobs.values())
        {
            employed.women = employed
                .women
                .checked_add(counts.women)
                .ok_or_else(|| refuse("worker overflow"))?;
            employed.men = employed
                .men
                .checked_add(counts.men)
                .ok_or_else(|| refuse("worker overflow"))?;
        }
        let without_work = |adults: u64, employed: u64| {
            adults
                .checked_sub(employed)
                .ok_or_else(|| refuse("more people of a sex at work than anonymous adults"))
        };
        let free = SexCounts {
            women: without_work(home.women.adults, employed.women)?,
            men: without_work(home.men.adults, employed.men)?,
        };
        Ok(Self {
            slot,
            home,
            employed,
            free,
            hired: BTreeMap::new(),
        })
    }

    /// The hired and the family that goes with them, by cell, reckoned once for all of them by play's own arithmetic.
    fn leaving(&self) -> Option<[u64; 10]> {
        let mut hired = SexCounts::default();
        for counts in self.hired.values() {
            hired.women = hired.women.checked_add(counts.women)?;
            hired.men = hired.men.checked_add(counts.men)?;
        }
        population_transfer::plan_group(&self.home, &self.employed, &hired, &hired)
    }
}

const fn of(counts: &SexCounts, sex: Sex) -> u64 {
    match sex {
        Sex::Woman => counts.women,
        Sex::Man => counts.men,
    }
}

const fn of_mut(counts: &mut SexCounts, sex: Sex) -> &mut u64 {
    match sex {
        Sex::Woman => &mut counts.women,
        Sex::Man => &mut counts.men,
    }
}

/// The labourers' places offered: those of the place's monastery and nunnery, and of a noble seat beside one. A manager's place is not
/// a labourer's. The seats come first, and within a building the jobs that may hold the fewest women (CK-704).
fn offered(rules: &Rules, buildings: &[BuildingState]) -> Result<Vec<OpeningTurn>, DataError> {
    let is_house = |kind: &str| matches!(kind, "monastery" | "nunnery");
    if !buildings.iter().any(|building| is_house(&building.kind)) {
        return Ok(Vec::new());
    }
    let of_kind = |wanted: fn(&str) -> bool| {
        buildings
            .iter()
            .enumerate()
            .filter(move |(_, building)| wanted(&building.kind))
    };
    let mut turns = Vec::new();
    for (index, building) in of_kind(|kind| kind == "demesne")
        .chain(of_kind(|kind| matches!(kind, "monastery" | "nunnery")))
    {
        let def = rules
            .buildings
            .iter()
            .find(|def| def.id == building.kind)
            .ok_or_else(|| missing_data("employment".into(), "building missing"))?;
        let mut pools = building_job_pools(def, &building.method_levels)?;
        pools.retain(|pool| {
            !pool.job.manager && pool.job.pop_types.iter().any(|kind| kind == "labourer")
        });
        pools.sort_by_key(|pool| pool.job.sex_max.as_ref().map_or(1000, |max| max.women));
        for pool in pools {
            turns.push(OpeningTurn {
                building: index,
                carry: building
                    .hire_carries
                    .get(&pool.job.id)
                    .cloned()
                    .unwrap_or_default(),
                job: pool.job,
                places: pool.places,
            });
        }
    }
    Ok(turns)
}

/// Choose all the hired, in the two passes of the opening's hiring. Nobody moves yet; the carries of the jobs that hired are saved.
fn choose(place: &mut PlaceState, mut turns: Vec<OpeningTurn>, givers: &mut [Giver]) {
    let mut taken = vec![SexCounts::default(); turns.len()];
    for pass in 0..2 {
        for (turn, taken) in turns.iter_mut().zip(&mut taken) {
            if pass == 0 && turn.job.sex_target.is_none() {
                continue;
            }
            let building = &place.buildings[turn.building];
            let filled: u64 = building
                .employment
                .iter()
                .map(|entry| entry.jobs.get(&turn.job.id).copied().unwrap_or(0))
                .sum();
            while turn.places > filled + taken.women + taken.men {
                let raw = [Sex::Woman, Sex::Man].map(|sex| {
                    givers
                        .iter()
                        .map(|giver| u128::from(of(&giver.free, sex)))
                        .sum()
                });
                let space = [Sex::Woman, Sex::Man]
                    .map(|sex| opening_space(building, turn, sex).saturating_sub(of(taken, sex)));
                let Some(sex) = call_next(turn, pass, raw, space) else {
                    break;
                };
                let giver = givers
                    .iter_mut()
                    .find(|giver| of(&giver.free, sex) > 0)
                    .expect("a called sex has somebody without work");
                *of_mut(&mut giver.free, sex) -= 1;
                *of_mut(taken, sex) += 1;
                let job = (turn.building, turn.job.id.clone());
                *of_mut(giver.hired.entry(job).or_default(), sex) += 1;
            }
        }
    }
    for (turn, taken) in turns.into_iter().zip(taken) {
        if taken != SexCounts::default() {
            place.buildings[turn.building]
                .hire_carries
                .insert(turn.job.id, turn.carry);
        }
    }
}

/// The labourers of a peasant household's culture and religion at the place, set up at the end of its households if there are none.
fn joined_household(
    rules: &Rules,
    state: &mut EconomyState,
    place: usize,
    from: usize,
    seed: u64,
) -> Result<usize, DataError> {
    let giver = &state.places[place].pops[from];
    let matches = |pop: &PopState| {
        pop.kind == "labourer" && pop.culture == giver.culture && pop.religion == giver.religion
    };
    let pops = &state.places[place].pops;
    if let Some(slot) = pops
        .iter()
        .position(|pop| matches(pop) && pop.workers + pop.dependents > 0)
        .or_else(|| pops.iter().position(matches))
    {
        return Ok(slot);
    }
    let mut pop = make_pop(rules, "labourer", &giver.culture, &giver.religion, 0)?;
    pop.id = allocate_pop_id(&mut state.next_pop_serial)?;
    grant_opening_credit(
        rules,
        &mut state.contracts,
        seed,
        &state.places[place].id,
        &pop,
    )?;
    let place = &mut state.places[place];
    let slot = append_pop(place, pop);
    // The game has read every household's security once already; the library's own start has not.
    if place.security.snapshot_people.is_some() {
        crate::security::sample_new_pop(rules, place, slot)?;
    }
    Ok(slot)
}

/// Move people between two households before conditions and disease are sown: counts in cells, with the inheritance and the bodies that
/// follow from it.
fn move_cells(
    rules: &Rules,
    from: &mut PopState,
    to: &mut PopState,
    counts: [u64; 10],
) -> Option<()> {
    let residents = to.cells.workers().checked_add(to.cells.dependents())?;
    let mut moved = 0_u64;
    for stage in STAGES {
        for sex in [Sex::Man, Sex::Woman] {
            let count = counts[DeathPlans::index(sex, stage)];
            for _ in 0..count {
                let person = PersonCell {
                    sex,
                    stage,
                    childhood_mark: false,
                };
                if !from.cells.remove_person(person) || !to.cells.add_person(person) {
                    return None;
                }
            }
            moved = moved.checked_add(count)?;
        }
    }
    for pop in [&mut *from, &mut *to] {
        pop.workers = pop.cells.workers();
        pop.dependents = pop.cells.dependents();
    }
    let before = to.genetics.clone();
    to.genetics.blend(residents, &from.genetics, moved).ok()?;
    if to.genetics != before {
        to.cell_weights = crate::weight::CellWeights::at_genetics(rules, &to.genetics)?;
    }
    Some(())
}

/// Move one household's hired people and their family, and give the hired their rows.
fn settle(
    rules: &Rules,
    state: &mut EconomyState,
    place: usize,
    giver: &Giver,
    seed: u64,
) -> Result<(), DataError> {
    let counts = giver
        .leaving()
        .ok_or_else(|| missing_data("opening.hiring".into(), "a family cannot be reckoned"))?;
    let slot = joined_household(rules, state, place, giver.slot, seed)?;
    let place = &mut state.places[place];
    let mut from = place.pops[giver.slot].clone();
    let mut to = place.pops[slot].clone();
    let moved = if from.condition_states.is_some() {
        population_transfer::move_group(rules, &mut from, &mut to, counts, [0; 10])
    } else {
        move_cells(rules, &mut from, &mut to, counts).is_some()
    };
    if !moved {
        return Err(missing_data(
            format!("places.{}.pops.{}", place.id, giver.slot),
            "the hired and their family cannot be moved",
        ));
    }
    place.pops[giver.slot] = from;
    place.pops[slot] = to;
    for ((building, job), hired) in &giver.hired {
        let row = &mut place.buildings[*building].employment[slot];
        for sex in [Sex::Woman, Sex::Man] {
            let count = of(hired, sex);
            if count > 0 && !row.add_sex_job(job, sex, count) {
                return Err(missing_data("employment.jobs".into(), "worker overflow"));
            }
        }
        place.pops[slot].employment[*building] = row.clone();
        place.buildings[*building].abandoned = false;
    }
    Ok(())
}

/// The owners' shares of the buildings whose make a household is forecast to eat from.
fn food_shares(place: &PlaceState) -> Result<Vec<(usize, Vec<u64>)>, DataError> {
    place
        .buildings
        .iter()
        .enumerate()
        .filter(|(_, building)| {
            matches!(
                building.kind.as_str(),
                "monastery" | "nunnery" | "demesne" | "farm"
            )
        })
        .map(|(index, _)| Ok((index, super::owner_shares_readonly(place, index)?.0)))
        .collect()
}

/// Forecast the food of every household again from what its buildings are projected to make, as the builder did.
fn reckon_owners_food(
    rules: &Rules,
    place: &mut PlaceState,
    calendar: (u16, u8),
    quality: &crate::FarmlandQuality,
) -> Result<(), DataError> {
    let mut forecasts = Vec::new();
    for (building, _) in food_shares(place)? {
        let state = &place.buildings[building];
        let def = rules
            .buildings
            .iter()
            .find(|def| def.id == state.kind)
            .ok_or_else(|| missing_data("food.forecast".into(), "building missing"))?;
        let output = opening_output_for_records(
            rules,
            def,
            &state.level_records,
            state.recipe_state.culture.as_deref(),
            calendar,
            quality,
        )?;
        forecasts.push((building, output));
    }
    seed_owners_food(rules, &mut place.pops, &mut place.buildings, forecasts)
}

/// The one more turn of hiring. All the hired are chosen first; then each family goes once; then what the opening reckoned from the
/// hands is reckoned again from the final ones.
pub(super) fn fill_house_places(
    rules: &Rules,
    locations: &[StartLocation],
    start: Date,
    people: &OpeningPeople<'_>,
    state: &mut EconomyState,
) -> Result<(), DataError> {
    let first_payday = first_payday_for_start(start);
    for (index, location) in locations.iter().enumerate().take(state.places.len()) {
        let place = &mut state.places[index];
        let turns = offered(rules, &place.buildings)?;
        if turns.is_empty() {
            continue;
        }
        let named = people.named.get(&place.id).map_or(&[][..], Vec::as_slice);
        let mut givers = (0..place.pops.len())
            .filter(|&slot| place.pops[slot].kind == "peasant")
            .map(|slot| Giver::new(place, slot, named.get(slot)))
            .collect::<Result<Vec<_>, _>>()?;
        choose(place, turns, &mut givers);
        let shares = food_shares(place)?;
        let mut changed = BTreeSet::new();
        for giver in givers.iter().filter(|giver| !giver.hired.is_empty()) {
            changed.extend(giver.hired.keys().map(|(building, _)| *building));
            settle(rules, state, index, giver, people.seed)?;
        }
        let place = &mut state.places[index];
        let quality = crate::FarmlandQuality::of(&location.land)?;
        for building in changed {
            let building = &mut place.buildings[building];
            for account in building
                .level_records
                .iter_mut()
                .flat_map(|record| record.unpaid_work.values_mut())
            {
                *account = super::bigint::Big::default();
            }
            seed_unpaid_work(
                rules,
                &place.pops,
                std::slice::from_mut(building),
                &quality,
                first_payday,
            )?;
        }
        // A new household at the end owns nothing, so only a share that differs counts as a change.
        let now = food_shares(place)?;
        let changed = shares.iter().zip(&now).any(|((_, before), (_, after))| {
            !after.starts_with(before) || after[before.len()..].iter().any(|&share| share > 0)
        });
        if changed {
            let calendar = settled_month(first_payday, start.year, start.month);
            reckon_owners_food(rules, place, calendar, &quality)?;
        }
    }
    Ok(())
}

/// The reports that depend on the hands: every job with empty places, and every shearing level without a shearer, place by place.
///
/// # Errors
/// Refuses buildings that the rules do not know and counts that overflow.
pub fn opening_staffing_report(
    rules: &Rules,
    state: &EconomyState,
) -> Result<Vec<String>, DataError> {
    let mut report = Vec::new();
    for place in &state.places {
        report.extend(place_staffing_report(rules, &place.id, &place.buildings)?);
    }
    Ok(report)
}

/// The same for one place.
pub(super) fn place_staffing_report(
    rules: &Rules,
    place: &str,
    buildings: &[BuildingState],
) -> Result<Vec<String>, DataError> {
    let mut report = starting_vacancies(rules, buildings)?
        .into_iter()
        .map(|vacancy| format!("{place}: {vacancy}"))
        .collect();
    report_unstaffed_shearers(rules, place, buildings, &mut report);
    Ok(report)
}

#[cfg(test)]
#[path = "opening_house_places/tests.rs"]
mod tests;
