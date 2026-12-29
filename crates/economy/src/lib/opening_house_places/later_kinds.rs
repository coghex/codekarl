//! The places that the opening offers to the later kinds of a job (CK-818): labourers and the peasants who become labourers had their
//! turn first, so what is still empty goes to the monks and nuns without work.

use super::{
    BTreeSet, BuildingState, DataError, Giver, OpeningTurn, PlaceState, PopState, Population,
    Rules, Sex, SexCounts, call_next, employ, empty_places, job_pools, next_giver, of, of_mut,
    opening_space, turn_for,
};

/// The jobs of all buildings that ask labourers first and others after them, in the order of the opening's hiring: the seats come first,
/// and within a building the managers and then the jobs that may hold the fewest women.
pub(super) fn offered(
    rules: &Rules,
    buildings: &[BuildingState],
) -> Result<Vec<OpeningTurn>, DataError> {
    let is_seat = |index: &usize| buildings[*index].kind == "demesne";
    let seats = (0..buildings.len()).filter(is_seat);
    let others = (0..buildings.len()).filter(|index| !is_seat(index));
    let mut turns = Vec::new();
    for index in seats.chain(others) {
        let building = &buildings[index];
        let mut pools = job_pools(rules, building)?;
        pools.retain(|pool| pool.job.asks_peasants_second());
        pools.sort_by_key(|pool| {
            let women = pool.job.sex_max.as_ref().map_or(1000, |most| most.women);
            (!pool.job.manager, women)
        });
        turns.extend(
            pools
                .into_iter()
                .map(|pool| turn_for(index, building, pool)),
        );
    }
    Ok(turns)
}

/// The first later kind that has somebody for the job's next place: with a target of the sex it calls, and only in a pass that may swap,
/// and where no kind has anybody of that sex, of the other.
fn asked(
    turn: &OpeningTurn,
    may_swap: bool,
    homes: &[Giver],
    pops: &[PopState],
    space: [u64; 2],
) -> Option<String> {
    let first = |sexes: &[Sex]| {
        let has = |home: &Giver, sex: Sex| {
            of(&home.free, sex).min(space[usize::from(sex == Sex::Man)]) > 0
        };
        turn.job.later_kinds().iter().find(|kind| {
            homes
                .iter()
                .filter(|home| pops[home.slot].kind == **kind)
                .any(|home| sexes.iter().any(|&sex| has(home, sex)))
        })
    };
    let Some(target) = &turn.job.sex_target else {
        return first(&[Sex::Woman, Sex::Man]).cloned();
    };
    let (called, other) = match turn.carry.called(target.women)? {
        Sex::Woman => (Sex::Woman, Sex::Man),
        Sex::Man => (Sex::Man, Sex::Woman),
    };
    first(&[called])
        .or_else(|| first(&[other]).filter(|_| may_swap))
        .cloned()
}

/// Fill the places still empty with people of the later kinds who have no work, in the three passes of the opening's hiring. Names the
/// buildings that hired.
pub(super) fn hire(
    rules: &Rules,
    place: &mut PlaceState,
    named: &[Population],
) -> Result<BTreeSet<usize>, DataError> {
    let mut turns = offered(rules, &place.buildings)?;
    let mut hired = BTreeSet::new();
    if turns.is_empty() {
        return Ok(hired);
    }
    let mut homes = (0..place.pops.len())
        .map(|slot| Giver::new(place, slot, named.get(slot)))
        .collect::<Result<Vec<_>, _>>()?;
    for pass in 0..3 {
        for turn in &mut turns {
            if turn.sits_out(pass) {
                continue;
            }
            // The places above a camp's fuel hands wait for the third pass (CK-740).
            let kept = turn.places - turn.most(pass);
            while empty_places(&place.buildings[turn.building], turn) > kept {
                let space = [Sex::Woman, Sex::Man]
                    .map(|sex| opening_space(&place.buildings[turn.building], turn, sex));
                let Some(kind) = asked(turn, pass > 0, &homes, &place.pops, space) else {
                    break;
                };
                let raw = [Sex::Woman, Sex::Man].map(|sex| {
                    homes
                        .iter()
                        .filter(|home| place.pops[home.slot].kind == kind)
                        .map(|home| u128::from(of(&home.free, sex)))
                        .sum()
                });
                let Some(sex) = call_next(turn, pass.min(1), raw, space) else {
                    break;
                };
                let home = next_giver(&mut homes, &place.pops, &kind, sex);
                *of_mut(&mut home.free, sex) -= 1;
                let mut one = SexCounts::default();
                *of_mut(&mut one, sex) = 1;
                employ(place, home.slot, (turn.building, &turn.job.id), &one)?;
                place.buildings[turn.building]
                    .hire_carries
                    .insert(turn.job.id.clone(), turn.carry.clone());
                hired.insert(turn.building);
            }
        }
    }
    Ok(hired)
}
