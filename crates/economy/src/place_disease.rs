//! Read-only daily infectious expectations for one place.

use crate::{
    DataError, PlaceState, Rules,
    disease::{self, DailyFlows, DiseaseCell},
    lost_jobs::LostJobs,
    missing_data,
    population::{Population, Sex, Stage},
};
use ck_sim::exact_ratio::ExactRatio;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};

fn fail() -> DataError {
    missing_data(
        "disease.snapshot".into(),
        "inconsistent census, disease state, or exposure",
    )
}

/// One disease and cell's exact start-of-day flows and deaths in people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellPlan {
    /// Pop slot.
    pub pop: usize,
    /// Stage-and-sex cell index.
    pub cell: usize,
    /// Disease id in authored table order.
    pub disease: String,
    /// Infections, recoveries, and waning from the start snapshot.
    pub flows: DailyFlows,
    /// Expected disease deaths, not yet removed from infected people.
    pub deaths: ExactRatio,
}

/// Stable inputs for a place's daily seeded reintroduction rolls.
#[derive(Clone, Debug)]
pub struct Reintroduction {
    /// Game master seed.
    pub seed: u64,
    /// Current daily tick.
    pub when: ck_sim::GameTime,
    /// Whether this place has sea access.
    pub sea_access: bool,
}

fn plague_cell(
    pop: &crate::PopState,
    form: usize,
    cell: usize,
    count: u64,
) -> Result<(DiseaseCell, u32), DataError> {
    let source = &pop.disease_state.plague[cell];
    let total = source
        .susceptible
        .checked_add(source.bubonic)
        .and_then(|s| s.checked_add(source.pneumonic))
        .and_then(|s| s.checked_add(source.immune))
        .ok_or_else(fail)?;
    if total != count {
        return Err(fail());
    }
    Ok((
        DiseaseCell::new(
            source.susceptible,
            if form == 0 {
                source.bubonic
            } else {
                source.pneumonic
            },
            source.immune,
        ),
        pop.disease_state.plague_introduction_ppm[form],
    ))
}

fn track_cell(
    track: &disease::DiseaseTrack,
    cell: usize,
    count: u64,
) -> Result<(DiseaseCell, u32), DataError> {
    let source = &track.cells[cell];
    let total = source
        .susceptible
        .checked_add(source.infected)
        .and_then(|s| s.checked_add(source.immune))
        .ok_or_else(fail)?;
    if total != count {
        return Err(fail());
    }
    Ok((source.clone(), track.introduction_ppm))
}

/// Calculate all daily disease expectations without changing the place.
/// `imports` contains effective infected people arriving from other places by disease id.
/// `crowding_pm` is in pop order and includes the current housing fill.
///
/// # Errors
/// Rejects a malformed census, missing disease row, or invalid exposure.
pub fn snapshot(
    rules: &Rules,
    place: &PlaceState,
    named: &[Population],
    month: u8,
    crowding_pm: &[u64],
    imports: &BTreeMap<String, ExactRatio>,
) -> Result<Vec<CellPlan>, DataError> {
    snapshot_with_home(rules, place, named, month, crowding_pm, imports).map(|(plans, _)| plans)
}

#[expect(
    clippy::too_many_lines,
    reason = "Computes disease pressure and per-cell expectations once alongside home totals."
)]
fn snapshot_with_home(
    rules: &Rules,
    place: &PlaceState,
    named: &[Population],
    month: u8,
    crowding_pm: &[u64],
    imports: &BTreeMap<String, ExactRatio>,
) -> Result<(Vec<CellPlan>, Vec<u64>), DataError> {
    if named.len() != place.pops.len()
        || crowding_pm.len() != place.pops.len()
        || imports.values().any(|value| value < &ExactRatio::ZERO)
    {
        return Err(fail());
    }
    let home = place
        .pops
        .iter()
        .zip(named)
        .enumerate()
        .map(|(index, (pop, census))| {
            place
                .trade
                .anonymous_at_home(index, &pop.cells, census)
                .ok_or_else(fail)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let stages = [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ];
    let mut home_totals = Vec::with_capacity(home.len());
    let mut people = 0_u64;
    for pop in &home {
        let mut pop_total = 0_u64;
        for &stage in &stages {
            for sex in [Sex::Man, Sex::Woman] {
                pop_total = pop_total
                    .checked_add(pop.cell_count(sex, stage))
                    .ok_or_else(fail)?;
            }
        }
        people = people.checked_add(pop_total).ok_or_else(fail)?;
        home_totals.push(pop_total);
    }
    let mut pop_shares: Vec<Option<i64>> = vec![None; place.pops.len()];
    let mut result = Vec::with_capacity(rules.diseases.disease.len() * place.pops.len() * 10);
    for row in &rules.diseases.disease {
        let plague = row.id == "plague_bubonic" || row.id == "plague_pneumonic";
        let form = usize::from(row.id == "plague_pneumonic");
        let mut pressure = imports.get(&row.id).cloned().unwrap_or(ExactRatio::ZERO);
        let mut local_infected = 0_u128;
        for pop in &place.pops {
            if plague {
                for cell in &pop.disease_state.plague {
                    local_infected += u128::from(if form == 0 {
                        cell.bubonic
                    } else {
                        cell.pneumonic
                    });
                }
            } else {
                let track = pop.disease_state.diseases.get(&row.id).ok_or_else(fail)?;
                for cell in &track.cells {
                    local_infected += u128::from(cell.infected);
                }
            }
        }
        if local_infected > 0 {
            pressure += ExactRatio::from(local_infected);
        }
        for (pop_index, pop) in place.pops.iter().enumerate() {
            let track = if plague {
                None
            } else {
                Some(pop.disease_state.diseases.get(&row.id).ok_or_else(fail)?)
            };
            for stage in stages {
                for sex in [Sex::Man, Sex::Woman] {
                    let cell_index = crate::deaths::DeathPlans::index(sex, stage);
                    let count = home[pop_index].cell_count(sex, stage);
                    let (cell, introduction) = match track {
                        Some(track) => track_cell(track, cell_index, count)?,
                        None => plague_cell(pop, form, cell_index, count)?,
                    };
                    let share = if let Some(cached) = pop_shares[pop_index] {
                        cached
                    } else {
                        let computed =
                            crate::body::share_billionths(rules, &pop.genetics, &pop.cell_weights)
                                .ok_or_else(fail)?;
                        pop_shares[pop_index] = Some(computed);
                        computed
                    };
                    let factors = disease::daily_factors_precise(
                        &rules.diseases,
                        row,
                        month,
                        sex,
                        stage,
                        share,
                        introduction,
                        crowding_pm[pop_index],
                        &pop.cold_state.cold_day,
                    )
                    .ok_or_else(fail)?;
                    let (mut flows, deaths) =
                        disease::expectations(&cell, &factors, &pressure, people)
                            .ok_or_else(fail)?;
                    flows.recoveries =
                        crate::food_energy::saved_millionths(&flows.recoveries).ok_or_else(fail)?;
                    result.push(CellPlan {
                        pop: pop_index,
                        cell: cell_index,
                        disease: row.id.clone(),
                        flows,
                        deaths,
                    });
                }
            }
        }
    }
    // The snapshot is built disease-first for pressure, but commits run pop then cell;
    // stable sorting keeps authored disease order within each cell.
    result.sort_by_key(|entry| (entry.pop, entry.cell));
    Ok((result, home_totals))
}

fn cell_parts(cell: usize) -> Option<(Sex, Stage)> {
    let stage = *[
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ]
    .get(cell / 2)?;
    Some((
        if cell.is_multiple_of(2) {
            Sex::Man
        } else {
            Sex::Woman
        },
        stage,
    ))
}

fn regular(
    place: &mut PlaceState,
    rules: &Rules,
    named: &[Population],
    plan: &CellPlan,
    row: &crate::disease_data::Disease,
    lost: &mut LostJobs,
) -> Result<u64, DataError> {
    let (sex, stage) = cell_parts(plan.cell).ok_or_else(fail)?;
    let (infections, survivors, disabled) = {
        let cell = place
            .pops
            .get_mut(plan.pop)
            .and_then(|pop| pop.disease_state.diseases.get_mut(&plan.disease))
            .and_then(|track| track.cells.get_mut(plan.cell))
            .ok_or_else(fail)?;
        let infections = cell
            .commit_infections(&plan.flows.infections)
            .ok_or_else(fail)?;
        let survivors = cell
            .reserve_recoveries(&plan.flows.recoveries)
            .ok_or_else(fail)?;
        let disabled = if matches!(stage, Stage::Infant | Stage::Child | Stage::Adult) {
            cell.survivor_disabilities(survivors, survivors, row.disability_pm)
                .ok_or_else(fail)?
        } else {
            0
        };
        (infections, survivors, disabled)
    };
    for _ in 0..disabled {
        let fixed = Some(crate::place_deaths::CausePool::Disease(&plan.disease, 1));
        let target = if stage == Stage::Adult {
            lost.add_choice(crate::place_disability::move_adult(
                rules,
                place,
                plan.pop,
                &named[plan.pop],
                sex,
                fixed,
            )?);
            crate::deaths::DeathPlans::index(sex, Stage::Disabled)
        } else {
            crate::place_disability::mark_child(
                place,
                plan.pop,
                &named[plan.pop],
                sex,
                stage,
                fixed,
            )?;
            plan.cell
        };
        let cell = &mut place.pops[plan.pop]
            .disease_state
            .diseases
            .get_mut(&plan.disease)
            .ok_or_else(fail)?
            .cells[target];
        if !cell.recover_fixed(1, plan.flows.immunity) {
            return Err(fail());
        }
    }
    let cell = &mut place.pops[plan.pop]
        .disease_state
        .diseases
        .get_mut(&plan.disease)
        .ok_or_else(fail)?
        .cells[plan.cell];
    if !cell.recover_fixed(survivors - disabled, plan.flows.immunity)
        || cell.commit_waning(&plan.flows.waning).is_none()
    {
        return Err(fail());
    }
    Ok(infections)
}

fn plague(
    place: &mut PlaceState,
    bubo: &CellPlan,
    pneumo: &CellPlan,
    row: &crate::disease_data::Disease,
) -> Result<(u64, u64), DataError> {
    if bubo.pop != pneumo.pop
        || bubo.cell != pneumo.cell
        || bubo.disease != "plague_bubonic"
        || pneumo.disease != "plague_pneumonic"
        || row.disability_pm != 0
    {
        return Err(fail());
    }
    let cell = place
        .pops
        .get_mut(bubo.pop)
        .and_then(|pop| pop.disease_state.plague.get_mut(bubo.cell))
        .ok_or_else(fail)?;
    let first = cell
        .commit(
            disease::PlagueTransition::BubonicInfection,
            &bubo.flows.infections,
        )
        .ok_or_else(fail)?;
    let second = cell
        .commit(
            disease::PlagueTransition::PneumonicInfection,
            &pneumo.flows.infections,
        )
        .ok_or_else(fail)?;
    let survivors = cell
        .reserve_bubonic_survivors(&bubo.flows.recoveries)
        .ok_or_else(fail)?;
    let turn = cell
        .survivor_turnings(survivors, row.turn_pm)
        .ok_or_else(fail)?;
    if !cell.turn_fixed(turn) || !cell.recover_bubonic_fixed(survivors - turn) {
        return Err(fail());
    }
    cell.commit(
        disease::PlagueTransition::PneumonicRecovery,
        &pneumo.flows.recoveries,
    )
    .ok_or_else(fail)?;
    cell.commit(disease::PlagueTransition::Waning, &bubo.flows.waning)
        .ok_or_else(fail)?;
    Ok((first, second))
}

fn reintroduce(
    rules: &Rules,
    place: &mut PlaceState,
    options: &Reintroduction,
    infections: &mut BTreeMap<(usize, String), u64>,
) -> Result<(), DataError> {
    let men = crate::deaths::DeathPlans::index(Sex::Man, Stage::Adult);
    let women = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
    for row in &rules.diseases.disease {
        if row.reintroduction_years == 0 || (row.reintroduction_sea_only && !options.sea_access) {
            continue;
        }
        if row.id == "plague_pneumonic" {
            return Err(fail());
        }
        let mut stream = ck_sim::Stream::new(
            options.seed,
            format!("disease.reintroduction:{}:{}", place.id, row.id),
            options.when,
        );
        if stream
            .below(u64::from(row.reintroduction_years) * 365)
            .map_err(|_| fail())?
            != 0
        {
            continue;
        }
        let mut selected = None::<(usize, u64, u64)>;
        for (index, pop) in place.pops.iter().enumerate() {
            let (male, female) = if row.id == "plague_bubonic" {
                (
                    pop.disease_state.plague[men].susceptible,
                    pop.disease_state.plague[women].susceptible,
                )
            } else {
                let track = pop.disease_state.diseases.get(&row.id).ok_or_else(fail)?;
                (track.cells[men].susceptible, track.cells[women].susceptible)
            };
            let total = male.checked_add(female).ok_or_else(fail)?;
            if total > 0 && selected.is_none_or(|(_, m, f)| total > m + f) {
                selected = Some((index, male, female));
            }
        }
        let Some((pop_index, male, female)) = selected else {
            continue;
        };
        let total = male.checked_add(female).ok_or_else(fail)?;
        let cell = if stream.below(total).map_err(|_| fail())? < male {
            men
        } else {
            women
        };
        let states = &mut place.pops[pop_index].disease_state;
        let ok = if row.id == "plague_bubonic" {
            let plague = &mut states.plague[cell];
            plague.take_membership(Some(0)) == Some(0) && plague.put_membership(1)
        } else {
            let disease = &mut states.diseases.get_mut(&row.id).ok_or_else(fail)?.cells[cell];
            disease.take_membership(Some(0)) == Some(0) && disease.put_membership(1)
        };
        if !ok {
            return Err(fail());
        }
        let total = infections.entry((pop_index, row.id.clone())).or_default();
        *total = total.checked_add(1).ok_or_else(fail)?;
    }
    Ok(())
}

/// Commit a place's daily infectious flows from a single start-of-day snapshot.
/// Returns the snapshot's disease death expectations for the daily death plan.
///
/// # Errors
/// Leaves the place unchanged if any census, disease, membership, or arithmetic is invalid.
pub fn apply(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    month: u8,
    crowding_pm: &[u64],
    imports: &BTreeMap<String, ExactRatio>,
) -> Result<Vec<CellPlan>, DataError> {
    apply_inner(rules, place, named, month, crowding_pm, imports, None)
}

/// Commit daily flows and seeded reintroductions before updating introduction.
///
/// # Errors
/// Leaves the place unchanged if any census, disease, membership, or arithmetic is invalid.
pub fn apply_with_reintroduction(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    month: u8,
    crowding_pm: &[u64],
    imports: &BTreeMap<String, ExactRatio>,
    options: &Reintroduction,
) -> Result<Vec<CellPlan>, DataError> {
    apply_inner(
        rules,
        place,
        named,
        month,
        crowding_pm,
        imports,
        Some(options),
    )
}

fn apply_inner(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
    month: u8,
    crowding_pm: &[u64],
    imports: &BTreeMap<String, ExactRatio>,
    options: Option<&Reintroduction>,
) -> Result<Vec<CellPlan>, DataError> {
    let mut next = place.clone();
    let plans = apply_inner_in_place(
        rules,
        &mut next,
        named,
        month,
        crowding_pm,
        imports,
        options,
        &mut LostJobs::default(),
    )?;
    *place = next;
    Ok(plans)
}

/// Mutates `next` directly inside a caller-owned transaction; on error the caller must discard `next`.
/// The jobs of those disabled join `lost`, which the caller settles.
#[expect(
    clippy::too_many_arguments,
    reason = "The day's inputs, with the jobs that it leaves without their worker."
)]
pub(crate) fn apply_inner_in_place(
    rules: &Rules,
    next: &mut PlaceState,
    named: &[Population],
    month: u8,
    crowding_pm: &[u64],
    imports: &BTreeMap<String, ExactRatio>,
    options: Option<&Reintroduction>,
    lost: &mut LostJobs,
) -> Result<Vec<CellPlan>, DataError> {
    let (plans, home) = snapshot_with_home(rules, next, named, month, crowding_pm, imports)?;
    let mut disease_rows = HashMap::<&str, &crate::disease_data::Disease>::new();
    for row in &rules.diseases.disease {
        disease_rows.entry(row.id.as_str()).or_insert(row);
    }
    let mut infected = BTreeMap::<(usize, String), u64>::new();
    let mut index = 0;
    while index < plans.len() {
        let plan = &plans[index];
        let row = *disease_rows.get(plan.disease.as_str()).ok_or_else(fail)?;
        let mut add = |pop: usize, id: &str, count: u64| -> Result<(), DataError> {
            let total = infected.entry((pop, id.to_owned())).or_default();
            *total = total.checked_add(count).ok_or_else(fail)?;
            Ok(())
        };
        if plan.disease == "plague_bubonic" {
            let second = plans.get(index + 1).ok_or_else(fail)?;
            let (bubo, pneumo) = plague(next, plan, second, row)?;
            add(plan.pop, &plan.disease, bubo)?;
            add(second.pop, &second.disease, pneumo)?;
            index += 2;
        } else if plan.disease == "plague_pneumonic" {
            return Err(fail());
        } else {
            let count = regular(next, rules, named, plan, row, lost)?;
            add(plan.pop, &plan.disease, count)?;
            index += 1;
        }
    }
    if let Some(options) = options {
        reintroduce(rules, next, options, &mut infected)?;
    }
    for ((pop, id), infections) in infected {
        let states = &mut next.pops[pop].disease_state;
        let introduction = if id == "plague_bubonic" {
            &mut states.plague_introduction_ppm[0]
        } else if id == "plague_pneumonic" {
            &mut states.plague_introduction_ppm[1]
        } else {
            &mut states
                .diseases
                .get_mut(&id)
                .ok_or_else(fail)?
                .introduction_ppm
        };
        *introduction =
            disease::introduction_after_infections(*introduction, infections, home[pop])
                .ok_or_else(fail)?;
    }
    for pop in &mut next.pops {
        pop.cold_state.take_day();
    }
    Ok(plans)
}

/// Compute effective imported infections by disease from nearby places.
/// Road and sea distances are separate; a pair on both links counts once.
///
/// # Errors
/// Rejects unknown places, invalid travel classes, or inconsistent disease state.
pub fn imports(
    rules: &Rules,
    economy: &crate::EconomyState,
    destination: &str,
    roads: &[crate::NearbyPlace],
    seas: &[crate::NearbyPlace],
    land: &BTreeMap<String, crate::LandCounts>,
) -> Result<BTreeMap<String, ExactRatio>, DataError> {
    if !economy.places.iter().any(|place| place.id == destination) {
        return Err(fail());
    }
    let sea_here = land.get(destination).is_some_and(|counts| counts.sea > 0);
    let mut pairs = BTreeMap::<&str, (bool, bool)>::new();
    for neighbour in roads {
        if neighbour.id != destination && neighbour.distance_m <= 30_000 {
            pairs.entry(&neighbour.id).or_default().0 = true;
        }
    }
    for neighbour in seas {
        if neighbour.id != destination && neighbour.distance_m <= 200_000 {
            pairs.entry(&neighbour.id).or_default().1 = true;
        }
    }
    let mut result = rules
        .diseases
        .disease
        .iter()
        .map(|row| (row.id.clone(), ExactRatio::ZERO))
        .collect::<BTreeMap<_, _>>();
    for (id, (road, sea_link)) in pairs {
        let source = economy
            .places
            .iter()
            .find(|place| place.id == id)
            .ok_or_else(fail)?;
        let sea = sea_link && sea_here && land.get(id).is_some_and(|counts| counts.sea > 0);
        for row in &rules.diseases.disease {
            let (share, eligible) = match row.travel.as_str() {
                "local" => (0_u32, false),
                "slow" => (1, road),
                "fast" => (20, road),
                "road_port" | "trade_port_ship" => (5, road || sea),
                _ => return Err(fail()),
            };
            if !eligible {
                continue;
            }
            let mut people = 0_u64;
            for pop in &source.pops {
                let count = if row.id == "plague_bubonic" {
                    pop.disease_state
                        .plague
                        .iter()
                        .try_fold(0_u64, |sum, cell| sum.checked_add(cell.bubonic))
                } else if row.id == "plague_pneumonic" {
                    pop.disease_state
                        .plague
                        .iter()
                        .try_fold(0_u64, |sum, cell| sum.checked_add(cell.pneumonic))
                } else {
                    pop.disease_state.diseases.get(&row.id).and_then(|track| {
                        track
                            .cells
                            .iter()
                            .try_fold(0_u64, |sum, cell| sum.checked_add(cell.infected))
                    })
                }
                .ok_or_else(fail)?;
                people = people.checked_add(count).ok_or_else(fail)?;
            }
            let entry = result.get_mut(&row.id).ok_or_else(fail)?;
            if people > 0 {
                *entry += ExactRatio::from_signed(i128::from(people) * i128::from(share), 1000);
            }
        }
    }
    Ok(result)
}

/// Place-indexed inputs for an atomic world-wide disease day.
pub struct WorldInputs<'a> {
    /// Named-character census in each place's pop order.
    pub named: &'a BTreeMap<String, Vec<Population>>,
    /// Housing crowding in each place's pop order.
    pub crowding_pm: &'a BTreeMap<String, Vec<u64>>,
    /// Ground-distance neighbours through 30 km.
    pub neighbours: &'a BTreeMap<String, Vec<crate::NearbyPlace>>,
    /// Ground-distance neighbours between authored positions through 200 km.
    pub sea_neighbours: &'a BTreeMap<String, Vec<crate::NearbyPlace>>,
    /// Land and sea access for each place.
    pub land: &'a BTreeMap<String, crate::LandCounts>,
    /// Game master seed.
    pub seed: u64,
    /// Current daily tick.
    pub when: ck_sim::GameTime,
    /// Current month, one through twelve.
    pub month: u8,
}

/// Apply a disease day atomically across all places, freezing imports first.
/// Returns each place's start-of-day disease death expectations.
///
/// # Errors
/// Leaves the economy unchanged if any place input, census, or disease state is invalid.
pub fn apply_world(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    inputs: &WorldInputs<'_>,
) -> Result<BTreeMap<String, Vec<CellPlan>>, DataError> {
    let imported = freeze_imports(rules, economy, inputs)?;
    let mut next = economy.clone();
    let result = apply_imported(rules, &mut next, inputs, imported)?;
    *economy = next;
    let plans = result.into_iter().map(|(id, (plans, _))| (id, plans));
    Ok(plans.collect())
}

/// Apply world disease to a private transaction. If any operation fails,
/// the caller must discard the whole target, which may be partly changed.
/// With each place's plans come the jobs of those disabled, which the caller settles.
pub(crate) fn apply_world_in_transaction(
    rules: &Rules,
    economy: &mut crate::EconomyState,
    inputs: &WorldInputs<'_>,
) -> Result<BTreeMap<String, (Vec<CellPlan>, LostJobs)>, DataError> {
    let imported = freeze_imports(rules, economy, inputs)?;
    apply_imported(rules, economy, inputs, imported)
}

fn freeze_imports(
    rules: &Rules,
    economy: &crate::EconomyState,
    inputs: &WorldInputs<'_>,
) -> Result<Vec<BTreeMap<String, ExactRatio>>, DataError> {
    let outcomes: Vec<Result<_, DataError>> = economy
        .places
        .par_iter()
        .map(|place| {
            let neighbours = inputs.neighbours.get(&place.id).ok_or_else(fail)?;
            let seas = inputs.sea_neighbours.get(&place.id).ok_or_else(fail)?;
            imports(rules, economy, &place.id, neighbours, seas, inputs.land)
        })
        .collect();
    let mut imported = Vec::with_capacity(outcomes.len());
    for outcome in outcomes {
        imported.push(outcome?);
    }
    Ok(imported)
}

// All imports come from the same unmodified world, before any of these
// indexed mutable passes starts.
fn apply_imported(
    rules: &Rules,
    next: &mut crate::EconomyState,
    inputs: &WorldInputs<'_>,
    imported: Vec<BTreeMap<String, ExactRatio>>,
) -> Result<BTreeMap<String, (Vec<CellPlan>, LostJobs)>, DataError> {
    let mut result = BTreeMap::new();
    let outcomes: Vec<Result<_, DataError>> = next
        .places
        .par_iter_mut()
        .zip(imported)
        .map(|(place, imports)| {
            let named = inputs.named.get(&place.id).ok_or_else(fail)?;
            let crowding = inputs.crowding_pm.get(&place.id).ok_or_else(fail)?;
            let options = Reintroduction {
                seed: inputs.seed,
                when: inputs.when,
                sea_access: inputs.land.get(&place.id).is_some_and(|land| land.sea > 0),
            };
            let mut lost = LostJobs::default();
            let plans = apply_inner_in_place(
                rules,
                place,
                named,
                inputs.month,
                crowding,
                &imports,
                Some(&options),
                &mut lost,
            )?;
            Ok((place.id.clone(), (plans, lost)))
        })
        .collect();
    for outcome in outcomes {
        let (id, plans) = outcome?;
        if result.insert(id, plans).is_some() {
            return Err(fail());
        }
    }
    Ok(result)
}
