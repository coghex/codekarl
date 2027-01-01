//! Body-weight energy burn, cohort staffing, and household burn.

use super::{FoodEnergyRules, Sex, Stage};

/// `numerator / denominator` to the nearest whole number, halves away from zero, or none for a denominator that is not
/// positive (CK-538 rule 2: one rounding, never wrapped).
#[must_use]
pub fn nearest(numerator: i128, denominator: i128) -> Option<i128> {
    (denominator > 0).then(|| crate::genetics::round_div(numerator, denominator))
}

/// `numerator / denominator` rounded down.
pub(crate) fn floor_div(numerator: i128, denominator: i128) -> Option<i128> {
    (denominator > 0).then(|| numerator.div_euclid(denominator))
}

/// `numerator / denominator` rounded up.
pub(crate) fn ceil_div(numerator: i128, denominator: i128) -> Option<i128> {
    (denominator > 0).then(|| -((-numerator).div_euclid(denominator)))
}

/// What a person burns in a day, in whole kcal (CK-538 rule 12): `(slope / 10 x kg + intercept) x basal_pm / 1000 +
/// (MET - 1) x kg x hours` on the person's weight in grams, with the job's activity kept as its whole sum over its
/// whole count of places and rounded once.
#[must_use]
pub fn daily_burn(
    rules: &FoodEnergyRules,
    stage: Stage,
    sex: Sex,
    grams: i64,
    activity: crate::body::Activity,
    hours: u32,
) -> Option<i64> {
    if !rules.valid() || grams < 0 || activity.places == 0 || activity.sum < activity.places {
        return None;
    }
    let age = match stage {
        Stage::Infant => return None,
        Stage::Child => 0,
        Stage::Adult | Stage::Disabled => 1,
        Stage::Elder => 2,
    };
    let sex_index = usize::from(sex == Sex::Woman);
    let [slope, intercept] = rules.basal[age][sex_index];
    let grams = i128::from(grams);
    let places = i128::from(activity.places);
    let basal = (i128::from(slope)
        .checked_mul(grams)?
        .checked_add(i128::from(intercept) * 10_000)?)
    .checked_mul(i128::from(rules.basal_pm))?
    .checked_mul(places)?;
    let work = (i128::from(activity.sum) - places)
        .checked_mul(grams)?
        .checked_mul(i128::from(hours))?
        .checked_mul(10_000)?;
    i64::try_from(nearest(
        basal.checked_add(work)?,
        10_000_000_i128.checked_mul(places)?,
    )?)
    .ok()
}

/// The kcal a household asks for, from the food it can count on by its leanest day, the days to that day and its daily burn (CK-538
/// rule 14, CK-786). Its figure is `food / (burn x days)`. The share asked for is that figure, at least a half, below one, and above
/// one half of the way from one to it, at most two, times the burn. Rounded once to whole kcal. `None` denotes a zero-burn
/// household, for which the figure is undefined.
#[must_use]
pub fn requested_intake(rules: &FoodEnergyRules, burn: u64, food: u128, days: u64) -> Option<u64> {
    if !rules.valid() || burn == 0 || days == 0 {
        return None;
    }
    let burn = i128::from(burn);
    let food = i128::try_from(food).ok()?;
    let days = i128::from(days);
    // Below one: max(food / days, burn / 2) = max(2 x food, burn x days) / (2 x days).
    // At one and above: min((burn x days + food) / (2 x days), 2 x burn).
    let need = burn.checked_mul(days)?;
    let requested = if food >= need {
        nearest(need.checked_add(food)?, days.checked_mul(2)?)?.min(burn * 2)
    } else {
        nearest(food.checked_mul(2)?.max(need), days.checked_mul(2)?)?
    };
    u64::try_from(requested).ok()
}

/// How well the food a household can count on covers what it burns in the same days, in whole millionths (CK-538 rule 14). Both are
/// wide because a place's are the sums of its households' (CK-641).
#[must_use]
pub fn sustainability(food: u128, need: u128) -> Option<u128> {
    u128::try_from(nearest(
        i128::try_from(food).ok()?.checked_mul(1_000_000)?,
        i128::try_from(need).ok()?,
    )?)
    .ok()
}

/// Staffed adults at one activity level, in men/women order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaffedActivity {
    /// The job's places-weighted MET, as a whole sum over a whole count of places.
    pub activity: crate::body::Activity,
    /// People in each adult cell who worked this job.
    pub people: [u64; 2],
}

/// One feeding cohort group's people and the whole kcal they burn together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedingCell {
    /// People in this group who are fed at home, including build hands.
    pub people: u64,
    /// The group's burn in whole kcal: the sum over its people of what each burns (CK-538 rule 13).
    pub burn: u64,
}

/// A household's burn, by group and in all (CK-538 rule 13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HouseholdBurn {
    /// The ten groups in death-plan order.
    pub cells: Vec<FeedingCell>,
    /// The household's burn, the sum of its groups'.
    pub total: u64,
}

impl HouseholdBurn {
    /// The people fed.
    #[must_use]
    pub fn people(&self) -> u64 {
        self.cells.iter().map(|cell| cell.people).sum()
    }

    /// The infants fed, of either sex.
    #[must_use]
    pub fn infants(&self) -> u64 {
        self.cells[0].people + self.cells[1].people
    }
}

/// Calculate food burn for a cohort in death-plan cell order (CK-538 rules 12 and 13). `counts` includes build hands
/// and excludes expedition members. `grams` are what a person of each group weighs; an infant's burn is the authored
/// nursing and weaned energy, not weight-based.
#[must_use]
pub fn cohort_burn(
    rules: &FoodEnergyRules,
    counts: [u64; 10],
    grams: &[i64; 10],
    jobs: &[StaffedActivity],
) -> Option<HouseholdBurn> {
    use crate::body::Activity;
    if !rules.valid() || grams.iter().any(|&g| g < 0) {
        return None;
    }
    let mut cells = Vec::with_capacity(10);
    let mut total = 0_u64;
    for stage in [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ] {
        for sex in [Sex::Man, Sex::Woman] {
            let index = crate::deaths::DeathPlans::index(sex, stage);
            let people = counts[index];
            let burn = if stage == Stage::Infant {
                let each = i128::from(rules.nursing_kcal)
                    + i128::from(rules.nursing_fraction_denominator - 1)
                        * i128::from(rules.weaned_kcal);
                u64::try_from(nearest(
                    i128::from(people).checked_mul(each)?,
                    i128::from(rules.nursing_fraction_denominator),
                )?)
                .ok()?
            } else if people == 0 {
                0
            } else {
                let (half_met, hours) = match stage {
                    Stage::Child => (rules.nonjob_activity_half_met[0], rules.activity_hours[0]),
                    Stage::Adult => (rules.nonjob_activity_half_met[1], rules.activity_hours[1]),
                    _ => (rules.nonjob_activity_half_met[2], rules.activity_hours[2]),
                };
                let unstaffed = daily_burn(
                    rules,
                    stage,
                    sex,
                    grams[index],
                    Activity {
                        sum: u64::from(half_met),
                        places: 2,
                    },
                    u32::from(hours),
                )?;
                let mut staffed = 0_u64;
                let mut burn = 0_i128;
                if stage == Stage::Adult {
                    for job in jobs {
                        let count = job.people[usize::from(sex == Sex::Woman)];
                        staffed = staffed.checked_add(count)?;
                        if job.activity.sum < job.activity.places || staffed > people {
                            return None;
                        }
                        if count == 0 {
                            continue;
                        }
                        let employed = daily_burn(
                            rules,
                            stage,
                            sex,
                            grams[index],
                            job.activity,
                            u32::from(rules.activity_hours[3]),
                        )?;
                        burn = burn.checked_add(i128::from(employed) * i128::from(count))?;
                    }
                }
                burn = burn.checked_add(i128::from(unstaffed) * i128::from(people - staffed))?;
                u64::try_from(burn).ok()?
            };
            total = total.checked_add(burn)?;
            cells.push(FeedingCell { people, burn });
        }
    }
    Some(HouseholdBurn { cells, total })
}

/// Average an employment pool's MET across active method places, kept as a whole sum over a whole count (CK-538
/// rule 12).
#[must_use]
pub fn pooled_activity(
    building: &crate::BuildingType,
    state: &crate::BuildingState,
    job: &str,
) -> Option<crate::body::Activity> {
    let levels = crate::working_method_levels(state).ok()?;
    if !building.methods.is_empty() && levels.len() != building.methods.len() {
        return None;
    }
    let entries: Vec<(&[crate::ProductionJob], u64)> = if building.methods.is_empty() {
        vec![(
            &building.jobs,
            levels
                .iter()
                .try_fold(0_u64, |sum, &n| sum.checked_add(u64::from(n)))?,
        )]
    } else {
        building
            .methods
            .iter()
            .zip(&levels)
            .map(|(method, &n)| (method.jobs.as_slice(), u64::from(n)))
            .collect()
    };
    let mut places = 0_u64;
    let mut sum = 0_u64;
    for (method, (jobs, levels)) in entries.into_iter().enumerate() {
        for row in jobs.iter().filter(|row| row.id == job) {
            let count = u64::from(row.places)
                .checked_mul(levels)?
                .checked_sub(crate::idle_places(state, method, row.places))?;
            places = places.checked_add(count)?;
            sum = sum.checked_add(count.checked_mul(u64::from(row.activity))?)?;
        }
    }
    (places > 0).then_some(crate::body::Activity { sum, places })
}

/// Derive the household feeding cohort from the saved pop and away records.
/// Build hands remain in the household; expedition members do not.
#[must_use]
pub fn household_staffing(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
) -> Option<([u64; 10], Vec<StaffedActivity>)> {
    household_staffing_with(rules, place, pop_index, true)
}

fn household_staffing_with(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
    include_expeditions: bool,
) -> Option<([u64; 10], Vec<StaffedActivity>)> {
    use std::collections::BTreeMap;
    let pop = place.pops.get(pop_index)?;
    let mut counts = [0_u64; 10];
    for stage in [
        Stage::Infant,
        Stage::Child,
        Stage::Adult,
        Stage::Disabled,
        Stage::Elder,
    ] {
        for sex in [Sex::Man, Sex::Woman] {
            counts[crate::deaths::DeathPlans::index(sex, stage)] = pop.cells.cell_count(sex, stage);
        }
    }
    let mut away_jobs = BTreeMap::<(u32, String, usize), u64>::new();
    if include_expeditions {
        for group in place
            .trade
            .expeditions
            .iter()
            .flat_map(|trip| &trip.groups)
            .chain(&place.trade.staged_away)
            .filter(|group| group.pop as usize == pop_index)
        {
            let mut total = 0_u64;
            for row in &group.rows {
                if row.flagged > row.count {
                    return None;
                }
                let sex = usize::from(row.sex == Sex::Woman);
                let cell = crate::deaths::DeathPlans::index(row.sex, Stage::Adult);
                counts[cell] = counts[cell].checked_sub(row.count)?;
                total = total.checked_add(row.count)?;
                if let (Some(building), Some(job)) = (row.building, &row.job) {
                    let entry = away_jobs.entry((building, job.clone(), sex)).or_default();
                    *entry = entry.checked_add(row.count - row.flagged)?;
                }
            }
            if total != group.count {
                return None;
            }
        }
    }
    let mut job_counts = BTreeMap::<(u32, String), [u64; 2]>::new();
    for (building_index, building) in place.buildings.iter().enumerate() {
        let employment = building.employment.get(pop_index)?;
        for (id, sex_counts) in &employment.sex_jobs {
            let key = (u32::try_from(building_index).ok()?, id.clone());
            let mut counts = [sex_counts.men, sex_counts.women];
            for (sex, count) in counts.iter_mut().enumerate() {
                *count = count
                    .checked_sub(away_jobs.remove(&(key.0, key.1.clone(), sex)).unwrap_or(0))?;
            }
            job_counts.insert(key, counts);
        }
    }
    if away_jobs.values().any(|&n| n > 0) {
        return None;
    }
    for hands in place
        .trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .filter(|hands| hands.pop as usize == pop_index)
    {
        for row in &hands.rows {
            if row.flagged > row.count {
                return None;
            }
            if row.flagged > 0
                && let (Some(building), Some(job)) = (row.building, &row.job)
            {
                let entry = job_counts.entry((building, job.clone())).or_default();
                let sex = usize::from(row.sex == Sex::Woman);
                entry[sex] = entry[sex].checked_add(row.flagged)?;
            }
        }
    }
    let mut jobs = Vec::new();
    for ((building, id), people) in job_counts {
        if people == [0, 0] {
            continue;
        }
        let state = place.buildings.get(building as usize)?;
        let definition = rules.buildings.iter().find(|item| item.id == state.kind)?;
        let Some(activity) = pooled_activity(definition, state, &id) else {
            if definition
                .jobs
                .iter()
                .chain(definition.methods.iter().flat_map(|m| &m.jobs))
                .any(|job| job.id == id)
            {
                continue;
            }
            return None;
        };
        jobs.push(StaffedActivity { activity, people });
    }
    Some((counts, jobs))
}

/// What a person of each group weighs, in whole grams, from the pop's one body (CK-538 rule 5).
pub(crate) fn pop_grams(rules: &crate::Rules, pop: &crate::PopState) -> Option<[i64; 10]> {
    let mut grams = [0_i64; 10];
    for (cell, value) in grams.iter_mut().enumerate() {
        *value = crate::body::group_grams(rules, &pop.genetics, &pop.cell_weights, cell)?;
    }
    Some(grams)
}

/// A household's burn, from its feeding cohort and the pop's body (CK-538 rule 13).
#[must_use]
pub fn household_burn(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop_index: usize,
) -> Option<HouseholdBurn> {
    let (counts, jobs) = household_staffing(rules, place, pop_index)?;
    let pop = place.pops.get(pop_index)?;
    cohort_burn(&rules.food_energy, counts, &pop_grams(rules, pop)?, &jobs)
}

/// Burn to reserve for a household whose expedition members return.
#[must_use]
pub fn all_home_burn(rules: &crate::Rules, place: &crate::PlaceState, pop: usize) -> Option<u64> {
    let (counts, jobs) = household_staffing_with(rules, place, pop, false)?;
    let pop = place.pops.get(pop)?;
    Some(cohort_burn(&rules.food_energy, counts, &pop_grams(rules, pop)?, &jobs)?.total)
}

/// Move the man's weight by the whole balance of a day (CK-538 rule 15). The balance is the kcal carried plus the kcal
/// eaten less the kcal burned; the change in his grams is `balance x 1000 x normal weight / (kcal per kilogram x normal
/// mass)` rounded toward nothing, where the normal mass is that of the people fed; the kcal those grams are worth,
/// rounded, leave the balance and the rest is carried. A loss stops at the floor, and then nothing is carried.
/// Returns none, changing nothing, for unusable inputs or overflow.
#[must_use]
pub fn apply_weight(
    rules: &crate::Rules,
    pop: &mut crate::PopState,
    burn: &HouseholdBurn,
    eaten: u64,
) -> Option<()> {
    let body = &pop.cell_weights;
    let man = i128::from(crate::body::normal_g(rules, &pop.genetics, body, 4)?);
    let mut mass = 0_i128;
    for (cell, group) in burn.cells.iter().enumerate() {
        if group.people > 0 {
            mass = mass.checked_add(i128::from(group.people).checked_mul(i128::from(
                crate::body::normal_g(rules, &pop.genetics, body, cell)?,
            ))?)?;
        }
    }
    if man <= 0 || mass <= 0 {
        return None;
    }
    let balance = i128::from(body.carry_kcal)
        .checked_add(i128::from(eaten))?
        .checked_sub(i128::from(burn.total))?;
    let per_kg = i128::from(rules.food_energy.weight_kcal_per_kg[usize::from(balance >= 0)]);
    let denominator = per_kg.checked_mul(mass)?;
    // Rounded towards nothing.
    let change = balance.checked_mul(1000)?.checked_mul(man)? / denominator;
    let worth = nearest(
        change.checked_mul(per_kg)?.checked_mul(mass)?,
        man.checked_mul(1000)?,
    )?;
    let floor = i128::from(crate::body::floor_g(rules, &pop.genetics, body)?);
    let grams = i128::from(body.grams);
    let moved = grams.checked_add(change)?;
    let (next, carry) = if change < 0 && moved < floor.min(grams) {
        (floor.min(grams), 0)
    } else {
        (moved, balance.checked_sub(worth)?)
    };
    pop.cell_weights.grams = i64::try_from(next).ok()?;
    pop.cell_weights.carry_kcal = i64::try_from(carry).ok()?;
    Some(())
}
