//! Atomic cell and condition transfers for selected anonymous people.

use crate::{
    PopState,
    deaths::DeathPlans,
    population::{PersonCell, Sex, Stage},
};

/// Temporary memberships for one monthly source-to-destination pair.
/// These people already count in their destination cells and jobs, but remain
/// outside its original membership pools until all outgoing moves are selected.
#[derive(Clone, Debug)]
pub struct MembershipStage {
    pool: PopState,
}

impl MembershipStage {
    /// Start an empty stage with the destination's population layout.
    #[must_use]
    pub fn new(destination: &PopState) -> Self {
        let mut pool = destination.clone();
        pool.cells = crate::population::Population::default();
        pool.workers = 0;
        pool.dependents = 0;
        pool.condition_states = None;
        pool.disease_state = crate::disease::DiseaseStates::default();
        Self { pool }
    }

    /// Move one original person's cell and memberships into this stage atomically.
    /// Destination cells change immediately, but its existing memberships do not.
    pub fn move_person(
        &mut self,
        source: &mut PopState,
        destination: &mut PopState,
        sex: Sex,
        stage: Stage,
    ) -> bool {
        let mut from = source.clone();
        let mut to = destination.clone();
        let mut staged = self.clone();
        if to.condition_states.is_none() {
            to.condition_states = from
                .condition_states
                .as_ref()
                .and_then(crate::conditions::ConditionStates::empty_like);
        }
        if to.disease_state.diseases.is_empty() {
            to.disease_state = from.disease_state.empty_like();
        }
        let marked = |p: &crate::population::Population| {
            let cells = if sex == Sex::Man { &p.men } else { &p.women };
            match stage {
                Stage::Infant => cells.marked_infants,
                Stage::Child => cells.marked_children,
                _ => 0,
            }
        };
        let previous = marked(&staged.pool.cells);
        if !move_one(&mut from, &mut staged.pool, sex, stage) {
            return false;
        }
        let person = PersonCell {
            sex,
            stage,
            childhood_mark: marked(&staged.pool.cells) > previous,
        };
        if !to.cells.add_person(person) {
            return false;
        }
        to.workers = to.cells.workers();
        to.dependents = to.cells.dependents();
        *source = from;
        *destination = to;
        *self = staged;
        true
    }

    /// Add every staged membership to its destination, preserving destination carries.
    /// Returns false without mutation if the schemas or memberships are inconsistent.
    pub fn merge(&mut self, destination: &mut PopState) -> bool {
        let mut from = self.clone();
        let mut to = destination.clone();
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            for sex in [Sex::Man, Sex::Woman] {
                let cell = DeathPlans::index(sex, stage);
                let count = from.pool.cells.cell_count(sex, stage);
                for _ in 0..count {
                    let (Some(source), Some(target)) = (
                        from.pool.condition_states.as_mut(),
                        to.condition_states.as_mut(),
                    ) else {
                        return false;
                    };
                    let fixed = vec![None; source.ids().len()];
                    if source.transfer_person_to(target, cell, &fixed).is_none()
                        || !from
                            .pool
                            .disease_state
                            .transfer_person_to(&mut to.disease_state, cell)
                    {
                        return false;
                    }
                }
            }
        }
        from.pool.cells = crate::population::Population::default();
        from.pool.workers = 0;
        from.pool.dependents = 0;
        *self = from;
        *destination = to;
        true
    }
}

/// Transfer one already-selected anonymous person into the same cell of another pop.
/// Source condition membership represents the anonymous at-home pool; the caller
/// fixes employment and mixes pop-wide properties for its complete moving group.
/// Returns false without changing either pop if any membership is unavailable.
pub fn move_one(source: &mut PopState, destination: &mut PopState, sex: Sex, stage: Stage) -> bool {
    let mut from = source.clone();
    let mut to = destination.clone();
    let cell = DeathPlans::index(sex, stage);
    if to.cells.workers() == 0 && to.cells.dependents() == 0 {
        if to.condition_states.is_none() {
            to.condition_states = from
                .condition_states
                .as_ref()
                .and_then(crate::conditions::ConditionStates::empty_like);
        }
        if to.disease_state.diseases.is_empty() {
            to.disease_state = from.disease_state.empty_like();
        }
    }
    let Some(source_conditions) = from.condition_states.as_mut() else {
        return false;
    };
    let Some(target_conditions) = to.condition_states.as_mut() else {
        return false;
    };
    let Ok(mark_index) = source_conditions
        .ids()
        .binary_search_by(|id| id.as_str().cmp("pku_mark"))
    else {
        return false;
    };
    let fixed = vec![None; source_conditions.ids().len()];
    let Some(states) = source_conditions.transfer_person_to(target_conditions, cell, &fixed) else {
        return false;
    };
    let marked =
        matches!(stage, Stage::Infant | Stage::Child) && matches!(states[mark_index], 1 | 2);
    if !from
        .disease_state
        .transfer_person_to(&mut to.disease_state, cell)
    {
        return false;
    }
    let person = PersonCell {
        sex,
        stage,
        childhood_mark: marked,
    };
    let count = to.cells.cell_count(sex, stage);
    if !to.cell_weights.cells[cell].add_person(count, &from.cell_weights.cells[cell])
        || !to.consumption.nutrients[cell].mix(count, &from.consumption.nutrients[cell], 1)
        || !from.cells.remove_person(person)
        || !to.cells.add_person(person)
    {
        return false;
    }
    from.workers = from.cells.workers();
    from.dependents = from.cells.dependents();
    to.workers = to.cells.workers();
    to.dependents = to.cells.dependents();
    *source = from;
    *destination = to;
    true
}

/// Move one person's cells and memberships now while deferring the cell-weight blend.
/// The monthly movement settlement blends the complete source-to-destination pair once.
pub fn move_one_unblended(
    source: &mut PopState,
    destination: &mut PopState,
    sex: Sex,
    stage: Stage,
) -> bool {
    let cell = DeathPlans::index(sex, stage);
    let weight = destination.cell_weights.cells[cell].clone();
    let nutrients = destination.consumption.nutrients[cell].clone();
    if !move_one(source, destination, sex, stage) {
        return false;
    }
    destination.cell_weights.cells[cell] = weight;
    destination.consumption.nutrients[cell] = nutrients;
    true
}

/// Blend a fully staged movement pair once, excluding other unsettled arrivals from residents.
/// `residents` and `arrivals` are in death-plan cell order and include only this pair's
/// people. All people and condition memberships have already been moved.
/// Returns false without mutation if a count, disease schema or average is invalid.
pub fn blend_pair(
    source: &PopState,
    destination: &mut PopState,
    residents: [u64; 10],
    arrivals: [u64; 10],
) -> bool {
    let mut next = destination.clone();
    let mut residents_total = 0_u64;
    let mut arrivals_total = 0_u64;
    for stage in [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ] {
        for sex in [Sex::Man, Sex::Woman] {
            let cell = DeathPlans::index(sex, stage);
            let Some(total) = residents[cell].checked_add(arrivals[cell]) else {
                return false;
            };
            if total > destination.cells.cell_count(sex, stage) {
                return false;
            }
            let Some(r) = residents_total.checked_add(residents[cell]) else {
                return false;
            };
            let Some(a) = arrivals_total.checked_add(arrivals[cell]) else {
                return false;
            };
            residents_total = r;
            arrivals_total = a;
            if arrivals[cell] > 0
                && (!next.cell_weights.cells[cell].mix(
                    residents[cell],
                    &source.cell_weights.cells[cell],
                    arrivals[cell],
                ) || !next.consumption.nutrients[cell].mix(
                    residents[cell],
                    &source.consumption.nutrients[cell],
                    arrivals[cell],
                ))
            {
                return false;
            }
        }
    }
    if !blend_arrival(source, &mut next, residents_total, arrivals_total) {
        return false;
    }
    *destination = next;
    true
}

/// Blend pop-wide properties once for an arriving group, leaving the source and its carries unchanged.
/// The destination's existing cold cover remains in force for the arrivals.
/// Returns false without mutation if population sizes or disease schemas are invalid.
pub fn blend_arrival(
    source: &PopState,
    destination: &mut PopState,
    residents: u64,
    moved: u64,
) -> bool {
    if moved == 0 {
        return true;
    }
    let Some(total) = residents.checked_add(moved) else {
        return false;
    };
    if source
        .disease_state
        .diseases
        .keys()
        .ne(destination.disease_state.diseases.keys())
    {
        return false;
    }
    let mut next = destination.clone();
    if next
        .genetics
        .blend(residents, &source.genetics, moved)
        .is_err()
    {
        return false;
    }
    let average = |a, b| crate::weighted_average(a, residents, b, moved).ok();
    let Some(literacy) = average(next.literacy_pm, source.literacy_pm) else {
        return false;
    };
    let Some(necessities) = average(
        next.consumption.necessities_pm,
        source.consumption.necessities_pm,
    ) else {
        return false;
    };
    let Some(niceties) = average(next.consumption.niceties_pm, source.consumption.niceties_pm)
    else {
        return false;
    };
    let Some(luxuries) = average(next.consumption.luxuries_pm, source.consumption.luxuries_pm)
    else {
        return false;
    };
    let Some(clothing) = average(
        next.clothing_state.condition_pm,
        source.clothing_state.condition_pm,
    ) else {
        return false;
    };
    let satisfaction = (i128::from(next.consumption.satisfaction) * i128::from(residents)
        + i128::from(source.consumption.satisfaction) * i128::from(moved))
        / i128::from(total);
    let Ok(satisfaction) = i16::try_from(satisfaction) else {
        return false;
    };
    next.literacy_pm = literacy;
    next.consumption.necessities_pm = necessities;
    next.consumption.niceties_pm = niceties;
    next.consumption.luxuries_pm = luxuries;
    next.consumption.satisfaction = satisfaction;
    next.clothing_state.condition_pm = clothing;
    for (id, track) in &mut next.disease_state.diseases {
        let Some(incoming) = source.disease_state.diseases.get(id) else {
            return false;
        };
        let Some(blended) = crate::disease::blend_introduction(
            track.introduction_ppm,
            residents,
            incoming.introduction_ppm,
            moved,
        ) else {
            return false;
        };
        track.introduction_ppm = blended;
    }
    for index in 0..2 {
        let Some(blended) = crate::disease::blend_introduction(
            next.disease_state.plague_introduction_ppm[index],
            residents,
            source.disease_state.plague_introduction_ppm[index],
            moved,
        ) else {
            return false;
        };
        next.disease_state.plague_introduction_ppm[index] = blended;
    }
    *destination = next;
    true
}

/// Transfer a selected group by cell, then blend pop-wide properties once.
/// Employment, goods and account transfers are fixed by the calling movement turn.
/// Returns false without changing either pop if any selected person is unavailable.
pub fn move_group(source: &mut PopState, destination: &mut PopState, counts: [u64; 10]) -> bool {
    let Some(moved) = counts.into_iter().try_fold(0_u64, u64::checked_add) else {
        return false;
    };
    if moved == 0 {
        return true;
    }
    let Some(residents) = destination
        .cells
        .workers()
        .checked_add(destination.cells.dependents())
    else {
        return false;
    };
    let origin = source.clone();
    let mut from = source.clone();
    let mut to = destination.clone();
    for stage in [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ] {
        for sex in [Sex::Man, Sex::Woman] {
            let cell = DeathPlans::index(sex, stage);
            for _ in 0..counts[cell] {
                if !move_one(&mut from, &mut to, sex, stage) {
                    return false;
                }
            }
        }
    }
    for stage in [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ] {
        for sex in [Sex::Man, Sex::Woman] {
            let cell = DeathPlans::index(sex, stage);
            if counts[cell] == 0 {
                continue;
            }
            let mut weight = destination.cell_weights.cells[cell].clone();
            if !weight.mix(
                destination.cells.cell_count(sex, stage),
                &origin.cell_weights.cells[cell],
                counts[cell],
            ) {
                return false;
            }
            to.cell_weights.cells[cell] = weight;
            let mut nutrients = destination.consumption.nutrients[cell].clone();
            if !nutrients.mix(
                destination.cells.cell_count(sex, stage),
                &origin.consumption.nutrients[cell],
                counts[cell],
            ) {
                return false;
            }
            to.consumption.nutrients[cell] = nutrients;
        }
    }
    if !blend_arrival(&origin, &mut to, residents, moved) {
        return false;
    }
    *source = from;
    *destination = to;
    true
}

/// Plan primary adults and their household from a home's anonymous people.
/// `employed` is the pre-move roster; `unemployed_primaries` is the subset
/// of primary movers whose new hire makes them earners.
#[must_use]
pub fn plan_group(
    home: &crate::population::Population,
    employed: &crate::SexCounts,
    primaries: &crate::SexCounts,
    unemployed_primaries: &crate::SexCounts,
) -> Option<[u64; 10]> {
    let mut nonworking = [0_u64; 10];
    let mut count = [0_u64; 10];
    let mut able_adults = 0_u64;
    let mut moved = 0_u64;
    for sex in [Sex::Man, Sex::Woman] {
        let index = DeathPlans::index(sex, Stage::Adult);
        let workers = home.cell_count(sex, Stage::Adult);
        let working = if sex == Sex::Man {
            employed.men
        } else {
            employed.women
        };
        let primary = if sex == Sex::Man {
            primaries.men
        } else {
            primaries.women
        };
        let unemployed_primary = if sex == Sex::Man {
            unemployed_primaries.men
        } else {
            unemployed_primaries.women
        };
        let unemployed = workers.checked_sub(working)?;
        let employed_primary = primary.checked_sub(unemployed_primary)?;
        if unemployed_primary > unemployed || employed_primary > working {
            return None;
        }
        able_adults = able_adults.checked_add(workers)?;
        moved = moved.checked_add(primary)?;
        nonworking[index] = unemployed - unemployed_primary;
        count[index] = primary;
        for stage in [Stage::Infant, Stage::Child, Stage::Disabled, Stage::Elder] {
            nonworking[DeathPlans::index(sex, stage)] = home.cell_count(sex, stage);
        }
    }
    let household = household(nonworking, moved, able_adults)?;
    for index in 0..10 {
        count[index] = count[index].checked_add(household[index])?;
    }
    Some(count)
}

/// Allocate a moving household over the ten nonworking home cells.
/// `earners` is the pre-move anonymous able-adult count at home (employed and unemployed).
/// `nonworking` is measured after the primary movers have left.
#[must_use]
pub fn household(nonworking: [u64; 10], primaries: u64, earners: u64) -> Option<[u64; 10]> {
    if primaries > earners {
        return None;
    }
    if earners == 0 {
        return Some([0; 10]);
    }
    let denominator = u128::from(earners);
    let mut counts = [0_u64; 10];
    let mut remainders = [0_u128; 10];
    let mut total_numerator = 0_u128;
    let mut assigned = 0_u64;
    for (index, people) in nonworking.into_iter().enumerate() {
        let numerator = u128::from(people).checked_mul(u128::from(primaries))?;
        total_numerator = total_numerator.checked_add(numerator)?;
        counts[index] = u64::try_from(numerator / denominator).ok()?.min(people);
        remainders[index] = numerator % denominator;
        assigned = assigned.checked_add(counts[index])?;
    }
    let rounded =
        u64::try_from(total_numerator.checked_add(denominator / 2)? / denominator).ok()?;
    let mut remainder_places = rounded.checked_sub(assigned)?;
    let mut order: Vec<_> = (0..10).collect();
    order.sort_by(|&a, &b| {
        remainders[b]
            .cmp(&remainders[a])
            .then((a / 2).cmp(&(b / 2)))
            .then((b % 2).cmp(&(a % 2)))
    });
    for index in order {
        if remainder_places == 0 {
            break;
        }
        if counts[index] < nonworking[index] {
            counts[index] += 1;
        }
        remainder_places -= 1;
    }
    Some(counts)
}

/// Limit each requested household cell to its free at-home people, without shifting a shortfall.
#[must_use]
pub fn cap_household(requested: [u64; 10], free: [u64; 10]) -> [u64; 10] {
    std::array::from_fn(|index| requested[index].min(free[index]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_plan_uses_home_employment_and_keeps_unemployed_as_household() {
        use crate::population::Population;
        let mut home = Population::default();
        home.men.adults = 8;
        home.women.adults = 4;
        home.men.children = 3;
        let employed = crate::SexCounts { men: 6, women: 4 };
        let primary = crate::SexCounts { men: 2, women: 0 };
        let unemployed = crate::SexCounts::default();
        let counts = plan_group(&home, &employed, &primary, &unemployed).unwrap();
        assert_eq!(counts[DeathPlans::index(Sex::Man, Stage::Adult)], 2);
        assert_eq!(counts[DeathPlans::index(Sex::Man, Stage::Child)], 1);
        assert_eq!(counts.iter().sum::<u64>(), 3);
        let unemployed = crate::SexCounts { men: 1, women: 0 };
        let counts = plan_group(&home, &employed, &primary, &unemployed).unwrap();
        assert_eq!(counts.iter().sum::<u64>(), 3);
        assert_eq!(counts[DeathPlans::index(Sex::Man, Stage::Child)], 1);
        let invalid = crate::SexCounts { men: 3, women: 0 };
        assert!(plan_group(&home, &employed, &primary, &invalid).is_none());
    }

    #[test]
    fn ck456_household_shortfall_does_not_move_another_cell_or_away_people() {
        let child = DeathPlans::index(Sex::Man, Stage::Child);
        let other = DeathPlans::index(Sex::Woman, Stage::Child);
        let mut requested = [0; 10];
        requested[child] = 2;
        // The second child is away: only one in this cell is free, while the other cell has spare people.
        let mut free_at_home = [0; 10];
        free_at_home[child] = 1;
        free_at_home[other] = 5;
        let actual = cap_household(requested, free_at_home);
        assert_eq!(actual[child], 1);
        assert_eq!(actual[other], 0);
        assert_eq!(actual.iter().sum::<u64>(), 1);
    }

    #[test]
    fn ck456_household_uses_whole_total_rounding_and_stage_sex_ties() {
        let man = DeathPlans::index(Sex::Man, Stage::Adult);
        let woman = DeathPlans::index(Sex::Woman, Stage::Adult);
        let boy = DeathPlans::index(Sex::Man, Stage::Child);
        let girl = DeathPlans::index(Sex::Woman, Stage::Child);
        let mut free = [0; 10];
        free[man] = 499;
        free[woman] = 500;
        free[boy] = 200;
        free[girl] = 200;
        let result = household(free, 1, 1000).unwrap();
        assert_eq!(result.iter().sum::<u64>(), 1);
        assert_eq!(result[woman], 1);
        free = [0; 10];
        free[boy] = 2;
        free[girl] = 2;
        let result = household(free, 2, 10).unwrap();
        assert_eq!(result.iter().sum::<u64>(), 1);
        assert_eq!(result[girl], 1);
        free[girl] = 0;
        assert_eq!(household(free, 2, 10).unwrap(), [0; 10]);
        assert_eq!(household(free, 10, 10).unwrap(), free);
    }

    #[test]
    fn household_uses_premove_earners_and_largest_remainders() {
        let mut people = [0; 10];
        people[0] = 3;
        people[3] = 2;
        let moved = household(people, 2, 10).unwrap();
        assert_eq!(moved[0], 1);
        assert_eq!(moved.iter().sum::<u64>(), 1);
        let mut tied = [0; 10];
        tied[0] = 1;
        tied[1] = 1;
        tied[2] = 1;
        let moved = household(tied, 1, 2).unwrap();
        assert_eq!(&moved[..3], &[1, 1, 0]);
        assert_eq!(household(tied, 0, 0), Some([0; 10]));
        assert_eq!(household(tied, 1, 0), None);
        assert_eq!(household(tied, 3, 2), None);
    }
}
