//! Housing capacity and the deterministic allocation of people.

use super::{DataError, PlaceState, Rules, largest_remainder, missing_data};

/// One pop's derived allocation across the place's housing classes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PopHousing {
    /// People in basic building housing, including their share of overflow.
    pub basic: u64,
    /// People in makeshift natural shelter, including their share of overflow.
    pub makeshift: u64,
    /// The pop's crowding in per-mille, or `None` when it has no people.
    pub crowding_pm: Option<u64>,
}

/// Recomputed housing allocation; it is deliberately not part of saved state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HousingFill {
    /// Per-pop class allocations in place pop order.
    pub pops: Vec<PopHousing>,
    /// Occupants by building, including attributed basic overflow.
    pub building_occupants: Vec<u64>,
    /// People of each pop housed in each building's basic housing, `housed[pop][building]`:
    /// the workers-first place, the spare place and the overflow, summed. Each building's column
    /// sums to its `building_occupants` entry and each pop's row to its `basic` count. This is what
    /// the rent pass reads to know who lives where.
    pub housed: Vec<Vec<u64>>,
    /// Total basic housing capacity.
    pub basic_capacity: u64,
    /// Natural makeshift shelter capacity.
    pub makeshift_capacity: u64,
    /// People occupying basic housing, including overflow.
    pub basic_occupants: u64,
    /// People occupying makeshift shelter, including overflow.
    pub makeshift_occupants: u64,
    /// Place crowding in per-mille.
    pub crowding_pm: u64,
}

/// Recompute one place's housing without changing or retaining any saved state.
///
/// `shelter` is derived from the scenario catchment and is not serialized.
///
/// # Errors
/// Returns a named data error for malformed housing rules, inconsistent employment, or arithmetic overflow.
#[expect(
    clippy::too_many_lines,
    reason = "The numbered allocation phases mirror the approved housing-fill spec and keep its conservation invariants visible in order."
)]
pub fn housing_fill(
    rules: &Rules,
    place: &PlaceState,
    shelter: u64,
) -> Result<HousingFill, DataError> {
    let pop_count = place.pops.len();
    let building_count = place.buildings.len();
    let mut building_capacity = Vec::with_capacity(building_count);
    let mut capacities = [0_u64; 2]; // basic, makeshift
    for building in &place.buildings {
        let class = rules.housing_class.get(&building.kind).ok_or_else(|| {
            missing_data(
                format!("housing_class.{}", building.kind),
                "housing class is missing",
            )
        })?;
        if class != "basic" {
            return Err(missing_data(
                format!("housing_class.{}", building.kind),
                "this slice supports only basic building housing",
            ));
        }
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .ok_or_else(|| {
                missing_data(format!("buildings.{}", building.kind), "definition missing")
            })?;
        let raw_milli = if definition.methods.is_empty() {
            let per_level = rules.housing_per_level.get(&building.kind).ok_or_else(|| {
                missing_data(
                    format!("housing_per_level.{}", building.kind),
                    "housing capacity is missing",
                )
            })?;
            u128::from(building.levels) * u128::from(*per_level) * 1000
        } else {
            let per_unit = rules
                .housing_milli_per_unit
                .get(&building.kind)
                .ok_or_else(|| {
                    missing_data(
                        format!("housing_milli_per_unit.{}", building.kind),
                        "housing capacity is missing",
                    )
                })?;
            u128::from(building.units) * u128::from(*per_unit)
        };
        if building.condition.value > 120_000 {
            return Err(missing_data(
                "housing.condition".into(),
                "condition exceeds full",
            ));
        }
        let capacity = u64::try_from(
            raw_milli * u128::from(building.condition.value.min(60_000)) / 60_000 / 1000,
        )
        .map_err(|_| missing_data("housing.basic".into(), "capacity overflow"))?;
        capacities[0] = capacities[0]
            .checked_add(capacity)
            .ok_or_else(|| missing_data("housing.basic".to_owned(), "capacity overflow"))?;
        building_capacity.push(capacity);
    }
    capacities[1] = shelter;

    let mut sizes = Vec::with_capacity(pop_count);
    let mut employed_by_building = vec![vec![0_u64; pop_count]; building_count];
    for (building_index, building) in place.buildings.iter().enumerate() {
        if building.employment.len() != pop_count {
            return Err(missing_data(
                format!("places.{}.buildings.{}.employment", place.id, building.kind),
                "employment dimensions do not match place pops",
            ));
        }
        for (pop_index, employment) in building.employment.iter().enumerate() {
            employed_by_building[building_index][pop_index] = employment.workers;
        }
    }
    let mut claims = vec![vec![0_u64; pop_count]; building_count];
    let mut sizes_again = Vec::with_capacity(pop_count);
    for (pop_index, pop) in place.pops.iter().enumerate() {
        if pop.employment.len() != building_count {
            return Err(missing_data(
                format!("places.{}.pops[{pop_index}].employment", place.id),
                "employment dimensions do not match place buildings",
            ));
        }
        let size = pop
            .workers
            .checked_add(pop.dependents)
            .ok_or_else(|| missing_data("housing.population".to_owned(), "pop size overflow"))?;
        sizes.push(size);
        sizes_again.push(size);
        let mut employed = 0_u64;
        let mut weights = Vec::with_capacity(building_count);
        for (building_index, building_employment) in employed_by_building.iter().enumerate() {
            let employment = building_employment[pop_index];
            employed = employed.checked_add(employment).ok_or_else(|| {
                missing_data("housing.employment".to_owned(), "pop employment overflow")
            })?;
            let mirrored = pop.employment[building_index].workers;
            if mirrored != employment {
                return Err(missing_data(
                    format!("places.{}.pops[{pop_index}].employment", place.id),
                    "pop and building employment disagree",
                ));
            }
            weights.push(employment);
        }
        if employed > pop.workers {
            return Err(missing_data(
                format!("places.{}.pops[{pop_index}].employment", place.id),
                "employed heads exceed pop workers",
            ));
        }
        let claim_total = if pop.workers == 0 {
            0
        } else {
            let numerator = u128::from(employed)
                .checked_mul(u128::from(size))
                .ok_or_else(|| missing_data("housing.claim".to_owned(), "claim overflow"))?;
            u64::try_from(numerator / u128::from(pop.workers))
                .map_err(|_| missing_data("housing.claim".to_owned(), "claim exceeds u64"))?
        };
        let split = largest_remainder(claim_total, &weights)
            .map_err(|problem| missing_data("housing.claim".to_owned(), problem))?;
        for (building_index, claim) in split.into_iter().enumerate() {
            claims[building_index][pop_index] = claim;
        }
    }

    let mut pop_basic = vec![0_u64; pop_count];
    let mut housed = vec![vec![0_u64; building_count]; pop_count];
    let mut occupants = vec![0_u64; building_count];
    let mut spare = Vec::with_capacity(building_count);
    for building_index in 0..building_count {
        let awards = give(building_capacity[building_index], &claims[building_index])?;
        for (pop_index, award) in awards.into_iter().enumerate() {
            housed[pop_index][building_index] = award;
            pop_basic[pop_index] = pop_basic[pop_index]
                .checked_add(award)
                .ok_or_else(|| missing_data("housing.awards".to_owned(), "award overflow"))?;
            occupants[building_index] =
                occupants[building_index]
                    .checked_add(award)
                    .ok_or_else(|| {
                        missing_data("housing.occupancy".to_owned(), "occupancy overflow")
                    })?;
        }
        spare.push(building_capacity[building_index] - occupants[building_index]);
    }

    let mut unhoused = sizes
        .iter()
        .zip(&pop_basic)
        .map(|(size, basic)| {
            size.checked_sub(*basic)
                .ok_or_else(|| missing_data("housing.awards".to_owned(), "awards exceed pop"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let basic_spare = spare.iter().try_fold(0_u64, |sum, value| {
        sum.checked_add(*value)
            .ok_or_else(|| missing_data("housing.basic".to_owned(), "spare capacity overflow"))
    })?;
    // A pop that was short on last month's rent is housed last: the spare places go first to the
    // pops that are not flagged, by the usual largest-remainder award among them, and what is left
    // goes to the flagged pops by the same award. With no flagged pop this is the plain award.
    let flagged = place
        .pops
        .iter()
        .map(|pop| pop.housed_last)
        .collect::<Vec<_>>();
    let pop_order = (0..pop_count)
        .filter(|index| !flagged[*index])
        .chain((0..pop_count).filter(|index| flagged[*index]))
        .collect::<Vec<_>>();
    let masked = |wanted: bool| -> Vec<u64> {
        unhoused
            .iter()
            .zip(&flagged)
            .map(|(count, flag)| if *flag == wanted { *count } else { 0 })
            .collect()
    };
    let first = give(basic_spare, &masked(false))?;
    let first_total = first.iter().try_fold(0_u64, |sum, value| {
        sum.checked_add(*value)
            .ok_or_else(|| missing_data("housing.basic".to_owned(), "pooled total overflow"))
    })?;
    let second = give(basic_spare - first_total, &masked(true))?;
    let pooled = first
        .iter()
        .zip(&second)
        .map(|(first, second)| first + second)
        .collect::<Vec<_>>();
    for (pop_index, amount) in pooled.iter().copied().enumerate() {
        pop_basic[pop_index] = pop_basic[pop_index]
            .checked_add(amount)
            .ok_or_else(|| missing_data("housing.basic".to_owned(), "pop allocation overflow"))?;
        unhoused[pop_index] -= amount;
    }
    let pooled_total = pooled.iter().try_fold(0_u64, |sum, value| {
        sum.checked_add(*value)
            .ok_or_else(|| missing_data("housing.basic".to_owned(), "pooled total overflow"))
    })?;
    let pooled_by_building = largest_remainder(pooled_total, &spare)
        .map_err(|problem| missing_data("housing.basic".to_owned(), problem))?;
    let spare_cells = allocate_people(&pooled, &pooled_by_building, &pop_order)?;
    for (pop_index, row) in spare_cells.into_iter().enumerate() {
        for (building_index, amount) in row.into_iter().enumerate() {
            housed[pop_index][building_index] += amount;
        }
    }
    for (building_index, amount) in pooled_by_building.into_iter().enumerate() {
        occupants[building_index] = occupants[building_index]
            .checked_add(amount)
            .ok_or_else(|| missing_data("housing.occupancy".to_owned(), "occupancy overflow"))?;
        spare[building_index] -= amount;
    }

    let makeshift = give(shelter, &unhoused)?;
    let mut pop_makeshift = makeshift;
    for (pop_index, amount) in pop_makeshift.iter().copied().enumerate() {
        unhoused[pop_index] -= amount;
    }
    let remaining = unhoused.iter().try_fold(0_u64, |sum, value| {
        sum.checked_add(*value)
            .ok_or_else(|| missing_data("housing.overflow".to_owned(), "overflow total overflow"))
    })?;
    let total_capacity = capacities[0]
        .checked_add(capacities[1])
        .ok_or_else(|| missing_data("housing.capacity".to_owned(), "total capacity overflow"))?;
    if remaining > 0 && total_capacity > 0 {
        let overflow_by_class = largest_remainder(remaining, &capacities)
            .map_err(|problem| missing_data("housing.overflow".to_owned(), problem))?;
        let basic_overflow = largest_remainder(overflow_by_class[0], &unhoused)
            .map_err(|problem| missing_data("housing.overflow".to_owned(), problem))?;
        for (pop_index, amount) in basic_overflow.iter().copied().enumerate() {
            pop_basic[pop_index] = pop_basic[pop_index].checked_add(amount).ok_or_else(|| {
                missing_data(
                    "housing.overflow".to_owned(),
                    "basic overflow allocation overflow",
                )
            })?;
            unhoused[pop_index] -= amount;
        }
        let makeshift_overflow = largest_remainder(overflow_by_class[1], &unhoused)
            .map_err(|problem| missing_data("housing.overflow".to_owned(), problem))?;
        for (pop_index, amount) in makeshift_overflow.iter().copied().enumerate() {
            pop_makeshift[pop_index] =
                pop_makeshift[pop_index]
                    .checked_add(amount)
                    .ok_or_else(|| {
                        missing_data(
                            "housing.overflow".to_owned(),
                            "makeshift overflow allocation overflow",
                        )
                    })?;
            unhoused[pop_index] -= amount;
        }
        let building_overflow = largest_remainder(overflow_by_class[0], &building_capacity)
            .map_err(|problem| missing_data("housing.overflow".to_owned(), problem))?;
        let overflow_cells = allocate_people(&basic_overflow, &building_overflow, &pop_order)?;
        for (pop_index, row) in overflow_cells.into_iter().enumerate() {
            for (building_index, amount) in row.into_iter().enumerate() {
                housed[pop_index][building_index] += amount;
            }
        }
        for (building_index, amount) in building_overflow.into_iter().enumerate() {
            occupants[building_index] =
                occupants[building_index]
                    .checked_add(amount)
                    .ok_or_else(|| {
                        missing_data(
                            "housing.occupancy".to_owned(),
                            "overflow occupancy overflow",
                        )
                    })?;
        }
    }

    let basic_occupants = pop_basic.iter().try_fold(0_u64, |sum, value| {
        sum.checked_add(*value)
            .ok_or_else(|| missing_data("housing.basic".to_owned(), "occupant total overflow"))
    })?;
    let makeshift_occupants = pop_makeshift.iter().try_fold(0_u64, |sum, value| {
        sum.checked_add(*value)
            .ok_or_else(|| missing_data("housing.makeshift".to_owned(), "occupant total overflow"))
    })?;
    let class_crowding = |occupants: u64, capacity: u64| -> Result<u64, DataError> {
        if capacity == 0 {
            return Ok(0);
        }
        let value = u128::from(occupants)
            .checked_mul(1000)
            .ok_or_else(|| missing_data("housing.crowding".to_owned(), "crowding overflow"))?
            / u128::from(capacity);
        u64::try_from(value)
            .map_err(|_| missing_data("housing.crowding".to_owned(), "crowding exceeds u64"))
    };
    let basic_crowding = class_crowding(basic_occupants, capacities[0])?;
    let makeshift_crowding = class_crowding(makeshift_occupants, capacities[1])?;
    let total_people = sizes_again.iter().try_fold(0_u64, |sum, value| {
        sum.checked_add(*value).ok_or_else(|| {
            missing_data("housing.population".to_owned(), "place population overflow")
        })
    })?;
    let total_capacity = capacities[0]
        .checked_add(capacities[1])
        .ok_or_else(|| missing_data("housing.capacity".to_owned(), "total capacity overflow"))?;
    let crowding_pm = if total_capacity == 0 {
        if total_people == 0 { 0 } else { 2000 }
    } else {
        u64::try_from(u128::from(total_people) * 1000 / u128::from(total_capacity)).map_err(
            |_| missing_data("housing.crowding".to_owned(), "place crowding exceeds u64"),
        )?
    };
    let pops = sizes_again
        .into_iter()
        .zip(pop_basic)
        .zip(pop_makeshift)
        .map(|((size, basic), makeshift)| {
            let crowding_pm = if size == 0 {
                None
            } else if total_capacity == 0 {
                Some(2000)
            } else {
                let weighted = u128::from(basic)
                    .checked_mul(u128::from(basic_crowding))
                    .and_then(|basic| {
                        u128::from(makeshift)
                            .checked_mul(u128::from(makeshift_crowding))
                            .and_then(|makeshift| basic.checked_add(makeshift))
                    })
                    .ok_or_else(|| {
                        missing_data("housing.crowding".to_owned(), "pop crowding overflow")
                    })?;
                Some(u64::try_from(weighted / u128::from(size)).map_err(|_| {
                    missing_data("housing.crowding".to_owned(), "pop crowding exceeds u64")
                })?)
            };
            Ok(PopHousing {
                basic,
                makeshift,
                crowding_pm,
            })
        })
        .collect::<Result<Vec<_>, DataError>>()?;
    Ok(HousingFill {
        pops,
        building_occupants: occupants,
        housed,
        basic_capacity: capacities[0],
        makeshift_capacity: capacities[1],
        basic_occupants,
        makeshift_occupants,
        crowding_pm,
    })
}

/// Split each pop's people across buildings as one integer pop × building table that conserves
/// both totals: `people[pop]` is each row's sum and `places[building]` each column's.
///
/// Each cell starts at its proportional floor, `people × places / total`. The units still to place
/// go one at a time to the cells with the largest remainders, ties broken by `pop_order` and then
/// by building order, a unit going to a cell only while its pop and its building both still have
/// units to place. Any unit left after that pass goes to the first building, in building order,
/// that still has room, for the first pop, in `pop_order`, that still has people.
pub(super) fn allocate_people(
    people: &[u64],
    places: &[u64],
    pop_order: &[usize],
) -> Result<Vec<Vec<u64>>, DataError> {
    let refuse = |problem: &'static str| missing_data("housing.allocation".to_owned(), problem);
    let total = places.iter().try_fold(0_u128, |sum, value| {
        sum.checked_add(u128::from(*value))
            .ok_or_else(|| refuse("place total overflow"))
    })?;
    let people_total = people.iter().try_fold(0_u128, |sum, value| {
        sum.checked_add(u128::from(*value))
            .ok_or_else(|| refuse("people total overflow"))
    })?;
    if total != people_total {
        return Err(refuse("people and places do not balance"));
    }
    let mut cells = vec![vec![0_u64; places.len()]; people.len()];
    if total == 0 {
        return Ok(cells);
    }
    let mut people_left = people.to_vec();
    let mut places_left = places.to_vec();
    let mut remainders = Vec::with_capacity(people.len() * places.len());
    for (rank, pop_index) in pop_order.iter().copied().enumerate() {
        for (building_index, place_count) in places.iter().copied().enumerate() {
            let product = u128::from(people[pop_index])
                .checked_mul(u128::from(place_count))
                .ok_or_else(|| refuse("cell product overflow"))?;
            let floor = u64::try_from(product / total).map_err(|_| refuse("cell exceeds u64"))?;
            cells[pop_index][building_index] = floor;
            people_left[pop_index] -= floor;
            places_left[building_index] -= floor;
            remainders.push((product % total, rank, building_index, pop_index));
        }
    }
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for (_, _, building_index, pop_index) in remainders {
        if people_left[pop_index] > 0 && places_left[building_index] > 0 {
            cells[pop_index][building_index] += 1;
            people_left[pop_index] -= 1;
            places_left[building_index] -= 1;
        }
    }
    while let Some(building_index) = places_left.iter().position(|left| *left > 0) {
        let Some(pop_index) = pop_order
            .iter()
            .copied()
            .find(|index| people_left[*index] > 0)
        else {
            return Err(refuse("places remain with no people to place"));
        };
        let amount = people_left[pop_index].min(places_left[building_index]);
        cells[pop_index][building_index] += amount;
        people_left[pop_index] -= amount;
        places_left[building_index] -= amount;
    }
    Ok(cells)
}

/// Divide `capacity` among the demands, in whole units and by largest remainder.
///
/// # Errors
/// Returns an error if a total overflows.
pub fn give(capacity: u64, demands: &[u64]) -> Result<Vec<u64>, DataError> {
    let total = demands.iter().try_fold(0_u64, |sum, value| {
        sum.checked_add(*value)
            .ok_or_else(|| missing_data("housing.demands".to_owned(), "demand total overflow"))
    })?;
    if total <= capacity {
        return Ok(demands.to_vec());
    }
    largest_remainder(capacity, demands)
        .map_err(|problem| missing_data("housing.allocation".to_owned(), problem))
}
