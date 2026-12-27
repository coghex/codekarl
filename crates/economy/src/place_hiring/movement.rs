//! Live source selection and recruitment movement candidates.

use super::{
    Choice, DataError, Idle, PlaceState, Population, ProductionJob, Quitter, QuitterInputs, Rules,
    Sex, SexCounts, choose, fail, most_idle, quitters, unemployed_pools,
};

/// A movement source already filtered for range, leave, offer and destination eligibility.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovementPool {
    /// Source place index.
    pub source_place: usize,
    /// Source population slot.
    pub source_pop: usize,
    /// All individually eligible original adults by sex.
    pub people: SexCounts,
}

/// The exact source selected for one hire.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HireSource {
    /// A quitter's fixed source job.
    Quitter(Quitter),
    /// An unemployed source pop.
    Unemployed(usize),
    /// A source place and pop for movement.
    Movement {
        /// Source place index.
        source_place: usize,
        /// Source population slot.
        source_pop: usize,
    },
}

/// One choice from the three live hiring sources.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextHire {
    /// Called or fallback sex and the corresponding carry share.
    pub choice: Choice,
    /// The fixed source in the established order.
    pub source: HireSource,
}

/// Inputs for one job's next hire; movement pools are in recruitment order.
pub struct NextInputs<'a> {
    /// Named census in population order.
    pub named: &'a [Population],
    /// Destination eligibility including minimum wage.
    pub eligible: &'a [bool],
    /// Source-pop leave budgets shared by quitting and movement.
    pub leave: &'a [u64],
    /// Already filtered movement candidates in source order.
    pub movement: &'a [MovementPool],
    /// Destination building.
    pub building: usize,
    /// Destination job.
    pub job: &'a ProductionJob,
    /// Job places at the current levels.
    pub places: u64,
    /// Destination committed offer.
    pub offer: u64,
    /// Monthly pass, one or two.
    pub pass: u8,
    /// The job's saved carry before this hire.
    pub carry: &'a crate::population::HireCarry,
}

/// Whether a camp holds its fuel hands: from there up to its places it takes only its own place's people without work (CK-740).
fn has_its_fuel_hands(building: &crate::BuildingState, job: &str) -> Result<bool, DataError> {
    let Some(&hands) = building.fuel_hands.get(job) else {
        return Ok(false);
    };
    let held = building
        .employment
        .iter()
        .map(|entry| entry.jobs.get(job).copied().unwrap_or(0))
        .try_fold(0_u64, u64::checked_add)
        .ok_or_else(fail)?;
    Ok(held >= hands)
}

/// Select the sex across all sources, then select that sex in source order.
/// No carry or population changes until the caller commits the returned hire.
///
/// # Errors
/// Rejects inconsistent input, home rosters or job limits.
#[expect(
    clippy::too_many_lines,
    reason = "The choice combines all source pools, job limits and source order."
)]
pub fn next_hire(
    rules: &Rules,
    place: &PlaceState,
    input: &NextInputs<'_>,
) -> Result<Option<NextHire>, DataError> {
    if input.building >= place.buildings.len()
        || !(1..=2).contains(&input.pass)
        || input.named.len() != place.pops.len()
        || input.eligible.len() != place.pops.len()
        || input.leave.len() != place.pops.len()
    {
        return Err(fail());
    }
    let quitter_input = QuitterInputs {
        named: input.named,
        destination_building: input.building,
        offer: input.offer,
        leave: input.leave,
        eligible: input.eligible,
        pass: input.pass,
    };
    let special = place.buildings[input.building].kind == "storehouse"
        || place.buildings[input.building].storage.is_some()
        || (!input.job.pop_types.is_empty()
            && input.job.pop_types.iter().all(|kind| kind == "clergy"));
    let quitters =
        if special || has_its_fuel_hands(&place.buildings[input.building], &input.job.id)? {
            Vec::new()
        } else {
            quitters(rules, place, &quitter_input)?
        };
    let unemployed = unemployed_pools(rules, place, input.named, input.job, input.eligible)?;
    let mut pools = [
        SexCounts::default(),
        SexCounts::default(),
        SexCounts::default(),
    ];
    for row in &quitters {
        let value = if row.sex == Sex::Man {
            &mut pools[0].men
        } else {
            &mut pools[0].women
        };
        *value = value.saturating_add(row.count);
    }
    for row in &unemployed {
        pools[1].men = pools[1].men.saturating_add(row.people.men);
        pools[1].women = pools[1].women.saturating_add(row.people.women);
    }
    for row in input.movement {
        pools[2].men = pools[2].men.saturating_add(row.people.men);
        pools[2].women = pools[2].women.saturating_add(row.people.women);
    }
    let mut occupied = SexCounts::default();
    for entry in &place.buildings[input.building].employment {
        let count = entry
            .sex_jobs
            .get(&input.job.id)
            .cloned()
            .unwrap_or_default();
        occupied.men = occupied.men.checked_add(count.men).ok_or_else(fail)?;
        occupied.women = occupied.women.checked_add(count.women).ok_or_else(fail)?;
    }
    if occupied.men.checked_add(occupied.women).ok_or_else(fail)? >= input.places {
        return Ok(None);
    }
    let room = SexCounts {
        men: crate::population::sex_capacity(
            input.places,
            input.job.sex_max.as_ref().map_or(1000, |cap| cap.men),
        )
        .ok_or_else(fail)?
        .saturating_sub(occupied.men),
        women: crate::population::sex_capacity(
            input.places,
            input.job.sex_max.as_ref().map_or(1000, |cap| cap.women),
        )
        .ok_or_else(fail)?
        .saturating_sub(occupied.women),
    };
    let Some(choice) = choose(
        input.carry,
        input.job.sex_target.as_ref().map(|target| target.women),
        input.pass,
        &pools,
        &room,
    ) else {
        return Ok(None);
    };
    let has = |people: &SexCounts| people.of(choice.sex) > 0;
    let source = match choice.source {
        0 => HireSource::Quitter(
            quitters
                .into_iter()
                .find(|entry| entry.sex == choice.sex)
                .ok_or_else(fail)?,
        ),
        1 => HireSource::Unemployed(
            most_idle(unemployed.iter().map(|entry| Idle {
                pop: entry.pop,
                kind: &place.pops[entry.pop].kind,
                free: entry.people.of(choice.sex),
                adults: entry.adults.of(choice.sex),
            }))
            .ok_or_else(fail)?,
        ),
        2 => {
            let row = input
                .movement
                .iter()
                .find(|entry| has(&entry.people))
                .ok_or_else(fail)?;
            HireSource::Movement {
                source_place: row.source_place,
                source_pop: row.source_pop,
            }
        }
        _ => return Err(fail()),
    };
    Ok(Some(NextHire { choice, source }))
}

/// Inputs for the movement sources available to a job's next hire.
pub struct MovementInputs<'a> {
    /// Named census by place and population.
    pub named: &'a [Vec<Population>],
    /// Remaining shared leave budgets by place and population.
    pub leave: &'a [Vec<u64>],
    /// Neighbouring places in nearest-first order.
    pub nearby: &'a std::collections::BTreeMap<String, Vec<crate::NearbyPlace>>,
    /// Monthly snapshots and staged arrivals.
    pub ledger: &'a crate::place_movement::StagedLedger,
    /// Destination place index.
    pub destination_place: usize,
    /// Destination building index.
    pub destination_building: usize,
    /// Job receiving the recruit.
    pub job: &'a ProductionJob,
    /// Destination committed offer.
    pub offer: u64,
}

/// Find eligible movement sources in local then nearest-neighbour order.
/// Counts are the individual next-hire pool, not capped by shared leave slots.
/// A camp that holds its fuel hands is offered only its own place's people without work.
///
/// # Errors
/// Rejects inconsistent place data, wages, ranges, leave budgets or censuses.
pub fn movement_candidates(
    rules: &Rules,
    economy: &crate::EconomyState,
    input: &MovementInputs<'_>,
) -> Result<Vec<MovementPool>, DataError> {
    let destination = economy
        .places
        .get(input.destination_place)
        .ok_or_else(fail)?;
    let building = destination
        .buildings
        .get(input.destination_building)
        .ok_or_else(fail)?;
    if input.named.len() != economy.places.len() || input.leave.len() != economy.places.len() {
        return Err(fail());
    }
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .ok_or_else(fail)?;
    let Some(kind) = input
        .job
        .pop_types
        .iter()
        .find(|kind| kind.as_str() == "clergy" || kind.as_str() == "labourer")
    else {
        return Ok(Vec::new());
    };
    let range = definition.recruit_range_m.ok_or_else(fail)?;
    let mut locations = vec![input.destination_place];
    let only_idle = has_its_fuel_hands(building, &input.job.id)?;
    if let Some(nearby) = input.nearby.get(&destination.id)
        && !only_idle
    {
        for neighbour in nearby {
            if neighbour.distance_m > range {
                continue;
            }
            if let Some(index) = economy
                .places
                .iter()
                .position(|place| place.id == neighbour.id)
                && !locations.contains(&index)
            {
                locations.push(index);
            }
        }
    }
    let mut result = Vec::new();
    for source_place in locations {
        let place = &economy.places[source_place];
        if input.leave[source_place].len() != place.pops.len()
            || input.named[source_place].len() != place.pops.len()
        {
            return Err(fail());
        }
        for source_pop in
            crate::source_order(rules, place, kind, input.offer, &input.leave[source_place])?
        {
            let pop = &place.pops[source_pop];
            let minimum =
                crate::wages::pop_minimum_wage(rules, &destination.prices_milli, pop, kind)
                    .ok_or_else(fail)?;
            if minimum > input.offer {
                continue;
            }
            let people = crate::place_movement::movement_pool(
                rules,
                place,
                source_place,
                source_pop,
                &input.named[source_place][source_pop],
                input.ledger,
                only_idle,
            )?;
            if people.men > 0 || people.women > 0 {
                result.push(MovementPool {
                    source_place,
                    source_pop,
                    people,
                });
            }
        }
    }
    Ok(result)
}
