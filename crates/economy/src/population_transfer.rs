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
    let _ = count;
    if !from.cells.remove_person(person) || !to.cells.add_person(person) {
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

/// Move one person's cells and memberships now, leaving the pop's body and stores for the movement settlement to blend
/// once for the complete source-to-destination pair (CK-538 rule 11).
pub fn move_one_unblended(
    source: &mut PopState,
    destination: &mut PopState,
    sex: Sex,
    stage: Stage,
) -> bool {
    move_one(source, destination, sex, stage)
}

/// The adults of a pop away with a party, by cell: their people are counted when the party returns, not at a move
/// (CK-538 rule 11).
#[must_use]
pub fn away_counts(place: &crate::PlaceState, pop_index: usize) -> Option<[u64; 10]> {
    let mut away = [0_u64; 10];
    for group in place
        .trade
        .expeditions
        .iter()
        .flat_map(|trip| &trip.groups)
        .filter(|group| group.pop as usize == pop_index)
    {
        for row in &group.rows {
            let cell = DeathPlans::index(row.sex, Stage::Adult);
            away[cell] = away[cell].checked_add(row.count)?;
        }
    }
    Some(away)
}

/// The people of the receiving pop at home and the people arriving, by cell (CK-538 rule 11): the pop's side of every
/// average of its body and stores counts the people at home only, for people away with a party are counted when the
/// party returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Join {
    /// The receiving pop's people at home.
    pub home: [u64; 10],
    /// The people arriving.
    pub arrivals: [u64; 10],
}

/// Blend a fully staged movement pair once, excluding other unsettled arrivals from residents.
/// `residents` and `arrivals` are in death-plan cell order and include only this pair's
/// people; `away` is the receiving pop's adults away with a party, by cell. All people and condition memberships
/// have already been moved.
/// Returns false without mutation if a count, disease schema or average is invalid.
pub fn blend_pair(
    rules: &crate::Rules,
    source: &PopState,
    destination: &mut PopState,
    residents: [u64; 10],
    arrivals: [u64; 10],
    away: [u64; 10],
) -> bool {
    let mut next = destination.clone();
    let mut residents_total = 0_u64;
    let mut arrivals_total = 0_u64;
    let mut home = [0_u64; 10];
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
            home[cell] = residents[cell].saturating_sub(away[cell]);
        }
    }
    let join = Join { home, arrivals };
    if !blend_arrival(
        rules,
        source,
        &mut next,
        residents_total,
        arrivals_total,
        &join,
    ) {
        return false;
    }
    *destination = next;
    true
}

/// Blend pop-wide properties once for an arriving group, leaving the source and its carries unchanged.
/// The destination's existing cold cover remains in force for the arrivals.
/// Returns false without mutation if population sizes or disease schemas are invalid.
#[expect(
    clippy::too_many_lines,
    reason = "One blend averages every pop-wide property of the arrivals once."
)]
pub fn blend_arrival(
    rules: &crate::Rules,
    source: &PopState,
    destination: &mut PopState,
    residents: u64,
    moved: u64,
    join: &Join,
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
    let Some(old_normal) = crate::body::normal_g(rules, &next.genetics, &next.cell_weights, 4)
    else {
        return false;
    };
    let old_strength_baseline = crate::body::genetic_strength_milli(rules, &next.genetics, false);
    if source.consumption.sick_share_millionths > 1_000_000
        || next.consumption.sick_share_millionths > 1_000_000
    {
        return false;
    }
    let sick_share = (u128::from(next.consumption.sick_share_millionths) * u128::from(residents)
        + u128::from(source.consumption.sick_share_millionths) * u128::from(moved))
        / u128::from(total);
    let Ok(sick_share) = u32::try_from(sick_share) else {
        return false;
    };
    next.consumption.sick_share_millionths = sick_share;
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
    if !join_body(
        rules,
        source,
        &mut next,
        join,
        old_normal,
        old_strength_baseline,
    ) {
        return false;
    }
    *destination = next;
    true
}

/// Average the body, the stores and the childhood record of arrivals into the pop's people at home by head count, each
/// value rounded (CK-538 rule 11). The weight is averaged as a share and set on the receiving pop's normal weight, and
/// the strength as a gap from the pop's own baseline and set on the receiving pop's baseline, so that a move between
/// pops of different inheritance makes nobody thin, weak or strong. A pop with nobody at home takes the arrivals'.
/// The pop's genetics have already been blended; `old_normal` and `old_strength_baseline` are the pop's before.
fn join_body(
    rules: &crate::Rules,
    source: &PopState,
    destination: &mut PopState,
    join: &Join,
    old_normal: i64,
    old_strength_baseline: i64,
) -> bool {
    let Some(home) = join
        .home
        .iter()
        .try_fold(0_u64, |sum, &n| sum.checked_add(n))
    else {
        return false;
    };
    let Some(arriving) = join
        .arrivals
        .iter()
        .try_fold(0_u64, |sum, &n| sum.checked_add(n))
    else {
        return false;
    };
    if arriving == 0 {
        return true;
    }
    let adults = |counts: &[u64; 10]| counts[4..].iter().sum::<u64>();
    let (home_adults, arriving_adults) = (adults(&join.home), adults(&join.arrivals));
    let Some(source_normal) =
        crate::body::normal_g(rules, &source.genetics, &source.cell_weights, 4)
    else {
        return false;
    };
    if old_normal <= 0 || source_normal <= 0 {
        return false;
    }
    let source_strength_baseline =
        crate::body::genetic_strength_milli(rules, &source.genetics, false);
    let own_gap = i128::from(destination.cell_weights.strength_units)
        - i128::from(old_strength_baseline) * i128::from(crate::weight::STRENGTH_UNITS);
    let incoming_gap = i128::from(source.cell_weights.strength_units)
        - i128::from(source_strength_baseline) * i128::from(crate::weight::STRENGTH_UNITS);
    // The stores and the record.
    if !destination
        .consumption
        .nutrients
        .mix(home, &source.consumption.nutrients, arriving)
    {
        return false;
    }
    let Some(record) =
        destination
            .cell_weights
            .childhood
            .blend(home, &source.cell_weights.childhood, arriving)
    else {
        return false;
    };
    destination.cell_weights.childhood = record;
    // The weight: the mean of the two shares, set on the receiving pop's normal weight of the day.
    let Some(new_normal) =
        crate::body::normal_g(rules, &destination.genetics, &destination.cell_weights, 4)
    else {
        return false;
    };
    let Some(grams) = crate::body::joined_grams(
        new_normal,
        (home, destination.cell_weights.grams, old_normal),
        (arriving, source.cell_weights.grams, source_normal),
    ) else {
        return false;
    };
    destination.cell_weights.grams = grams;
    // The strength: the mean of the two gaps over the adults, disabled and elders, set on the pop's baseline.
    if arriving_adults > 0 {
        let people = i128::from(home_adults) + i128::from(arriving_adults);
        let Some(gap) = crate::food_energy::nearest(
            own_gap * i128::from(home_adults) + incoming_gap * i128::from(arriving_adults),
            people,
        ) else {
            return false;
        };
        let baseline = crate::body::genetic_strength_milli(rules, &destination.genetics, false);
        let Some(strength) = i128::from(baseline)
            .checked_mul(i128::from(crate::weight::STRENGTH_UNITS))
            .and_then(|units| units.checked_add(gap))
            .and_then(|units| i64::try_from(units).ok())
        else {
            return false;
        };
        destination.cell_weights.strength_units = strength;
    } else {
        // Nobody joins the strength's pool: it keeps its own gap on its own, possibly moved, baseline.
        let baseline = crate::body::genetic_strength_milli(rules, &destination.genetics, false);
        destination.cell_weights.strength_units =
            (i128::from(baseline) * i128::from(crate::weight::STRENGTH_UNITS) + own_gap)
                .try_into()
                .unwrap_or(destination.cell_weights.strength_units);
    }
    true
}

/// Settle the body and stores of a pop that one head joins from another pop, with the pop's genetics already blended
/// (CK-538 rule 11): the head is averaged in by head count among the people at home (`away` are the adults away with a
/// party, who are not counted), exactly as a group arriving is. Returns the destination's body and stores after the
/// move, changing nothing, or none if a blend does not fit. `aggregate` counts the people at home by the pop's workers
/// and dependents, for a pop whose cells are not yet built.
#[must_use]
pub(crate) fn settle_head(
    rules: &crate::Rules,
    source: &PopState,
    destination: &PopState,
    genetics: &crate::PopGenetics,
    away: [u64; 10],
    arrival_cell: usize,
    aggregate: bool,
) -> Option<(
    crate::weight::CellWeights,
    crate::food_energy::NutrientStatus,
)> {
    let old_normal =
        crate::body::normal_g(rules, &destination.genetics, &destination.cell_weights, 4)?;
    let old_strength_baseline =
        crate::body::genetic_strength_milli(rules, &destination.genetics, false);
    let mut next = destination.clone();
    next.genetics = genetics.clone();
    let mut home = [0_u64; 10];
    for stage in [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ] {
        for sex in [Sex::Man, Sex::Woman] {
            let cell = DeathPlans::index(sex, stage);
            home[cell] = destination
                .cells
                .cell_count(sex, stage)
                .saturating_sub(away[cell]);
        }
    }
    if aggregate {
        // Before the opening's cells are built the aggregate counts are the people at home: workers are adults and
        // dependents children.
        home = [0; 10];
        home[4] = destination.workers;
        home[2] = destination.dependents;
    }
    let mut arrivals = [0_u64; 10];
    *arrivals.get_mut(arrival_cell)? = 1;
    let join = Join { home, arrivals };
    join_body(
        rules,
        source,
        &mut next,
        &join,
        old_normal,
        old_strength_baseline,
    )
    .then_some((next.cell_weights, next.consumption.nutrients))
}

/// Transfer a selected group by cell, then blend pop-wide properties once.
/// Employment, goods and account transfers are fixed by the calling movement turn.
/// Returns false without changing either pop if any selected person is unavailable.
pub fn move_group(
    rules: &crate::Rules,
    source: &mut PopState,
    destination: &mut PopState,
    counts: [u64; 10],
    away: [u64; 10],
) -> bool {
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
    // The destination's people at home, before the move.
    let mut home = [0_u64; 10];
    for stage in [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ] {
        for sex in [Sex::Man, Sex::Woman] {
            let cell = DeathPlans::index(sex, stage);
            home[cell] = destination
                .cells
                .cell_count(sex, stage)
                .saturating_sub(away[cell]);
        }
    }
    let join = Join {
        home,
        arrivals: counts,
    };
    if !blend_arrival(rules, &origin, &mut to, residents, moved, &join) {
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
