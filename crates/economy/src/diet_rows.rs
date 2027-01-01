//! The diet diseases (CK-459 §4): heart disease and stroke, gout and bladder stones.
//!
//! They are non-spreading condition rows. Each noon, after the day's meal, a row's yearly onset for a cell is its
//! authored rate for the stage times factors read from the cell's weight, the pop's meal, work, salt and calcium. Deaths
//! and work penalties follow the same row as every environmental condition.

use ck_sim::exact_ratio::ExactRatio;

use crate::{
    PopState, Rules,
    body::BodyRules,
    food_energy::StaffedActivity,
    population::{Sex, Stage},
};

/// Whether an environmental row's exposure is one of the diet diseases.
#[must_use]
pub fn is_diet_exposure(exposure: &str) -> bool {
    matches!(exposure, "heart_disease" | "gout" | "bladder_stones")
}

fn integer(value: i64) -> ExactRatio {
    ExactRatio::from(value)
}

/// A piecewise-linear factor in per-mille of the pop's share (given in whole millionths), held at the first and last
/// point, as a rational.
#[must_use]
pub fn weight_factor(points: &[[i64; 2]], share_millionths: i64) -> ExactRatio {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return integer(1);
    };
    let weight = integer(share_millionths);
    if weight <= integer(first[0] * 1000) {
        return ExactRatio::from_signed(i128::from(first[1]), 1000);
    }
    if weight >= integer(last[0] * 1000) {
        return ExactRatio::from_signed(i128::from(last[1]), 1000);
    }
    for pair in points.windows(2) {
        let (low, high) = (&pair[0], &pair[1]);
        if weight <= integer(high[0] * 1000) {
            let along = (&weight - integer(low[0] * 1000)) / integer((high[0] - low[0]) * 1000);
            return (integer(low[1]) + along * integer(high[1] - low[1])) / integer(1000);
        }
    }
    ExactRatio::from_signed(i128::from(last[1]), 1000)
}

/// What a cell's diet rows read: its sex and stage, the pop's share of its normal weight and calcium store, and the
/// day's meal and work.
pub struct CellDiet {
    /// The cell's stage.
    pub stage: Stage,
    /// The cell's sex.
    pub sex: Sex,
    /// The pop's weight in whole millionths of its normal weight.
    pub weight_millionths: i64,
    /// Whether fewer than half the cell's people in the feeding cohort do heavy or moderate work.
    pub mostly_idle: bool,
    /// Salt eaten, in thousandths of a gram a person a day (zero until salt is eaten).
    pub salt_milli_g: u64,
    /// The share of the meal's kcal from meat and alcohol in whole millionths, zero on a day nothing is eaten.
    pub meat_alcohol_share_millionths: i64,
    /// The pop's calcium store in whole millionths.
    pub calcium_millionths: i64,
    /// The pop's protein share of kcal in per-mille.
    pub protein_pm: u16,
}

/// A diet row's onset for the cell, per million people a year, as an exact rational: the row's stage rate times the
/// factors of its exposure. `None` for an exposure that is not a diet disease.
#[must_use]
pub fn yearly_ppm(
    rules: &BodyRules,
    exposure: &str,
    base_ppm: u32,
    cell: &CellDiet,
) -> Option<ExactRatio> {
    let base = integer(i64::from(base_ppm));
    let pm = |value: u16| ExactRatio::from_signed(i128::from(value), 1000);
    match exposure {
        "heart_disease" => {
            let mut rate = base * weight_factor(&rules.heart_weight_points, cell.weight_millionths);
            if cell.mostly_idle {
                rate *= pm(rules.heart_idle_pm);
            }
            if cell.salt_milli_g > u64::from(rules.heart_salt_g) * 1000 {
                rate *= pm(rules.heart_salt_pm);
            }
            if cell.sex == Sex::Man {
                rate *= pm(rules.heart_men_pm);
            }
            Some(rate)
        }
        "gout" => {
            let mut rate = base * weight_factor(&rules.gout_weight_points, cell.weight_millionths);
            if cell.sex == Sex::Woman {
                rate *= pm(rules.gout_women_pm);
            }
            rate *= integer(1)
                + ExactRatio::from_signed(
                    i128::from(cell.meat_alcohol_share_millionths),
                    1_000_000,
                ) * pm(rules.gout_meat_alcohol_pm);
            Some(rate)
        }
        "bladder_stones" => {
            let low_calcium = cell.calcium_millionths < i64::from(rules.stones_calcium_pm) * 1000;
            let low_protein = cell.protein_pm < rules.stones_protein_pm;
            Some(if low_calcium && low_protein {
                base * pm(rules.stones_pm)
            } else {
                base
            })
        }
        _ => None,
    }
}

/// One day's disability from the diet rows (CK-459 §4). For each row with a disability rate, the sick adults of each sex
/// give an expected flow of `sick × rate / 365,000`; each whole person of it moves a sick adult into the disabled stage
/// (only adults not already disabled; elders and the disabled are not in the flow). For infants and children the flow is
/// the disability mark: each whole person is taken from the children sick with the row and marked (joint with
/// phenylketonuria, allocated by the carries), or the event is spent if the allocation gives an already marked child.
/// The flow's carry is spent either way. `named` is the census of named people by pop.
///
/// # Errors
/// Returns an error without changing the place if a census or membership is inconsistent.
pub fn disability_day(
    rules: &Rules,
    place: &mut crate::PlaceState,
    named: &[crate::population::Population],
) -> Result<(), crate::DataError> {
    let mut next = place.clone();
    let _ = disability_day_in_place(rules, &mut next, named)?;
    *place = next;
    Ok(())
}

/// Mutates `place` directly inside a caller-owned transaction. On error `place` may be partially modified.
/// Returns the jobs of those disabled, which the caller settles.
pub(crate) fn disability_day_in_place(
    rules: &Rules,
    next: &mut crate::PlaceState,
    named: &[crate::population::Population],
) -> Result<crate::switching::LostJobs, crate::DataError> {
    use crate::place_deaths::CausePool;
    let mut lost = crate::switching::LostJobs::default();
    let fail = || {
        crate::missing_data(
            "diet.disability".into(),
            "inconsistent census or condition membership",
        )
    };
    for pop_index in 0..next.pops.len() {
        let Some(census) = named.get(pop_index) else {
            return Err(fail());
        };
        for row in &rules.diseases.environmental {
            if !is_diet_exposure(&row.exposure) || row.disability_pm_year == 0 {
                continue;
            }
            for stage in [Stage::Infant, Stage::Child, Stage::Adult] {
                for sex in [Sex::Man, Sex::Woman] {
                    let cell = crate::deaths::DeathPlans::index(sex, stage);
                    let Some(conditions) = next.pops[pop_index].condition_states.as_mut() else {
                        continue;
                    };
                    let Ok(index) = conditions
                        .ids()
                        .binary_search_by(|id| id.as_str().cmp(&row.id))
                    else {
                        continue;
                    };
                    let Some(sick) = conditions
                        .cell(cell)
                        .and_then(|members| members.states().nth(index)?.get(1).copied())
                    else {
                        return Err(fail());
                    };
                    if sick == 0 {
                        continue;
                    }
                    let expected = ExactRatio::from_unsigned(
                        u128::from(sick) * u128::from(row.disability_pm_year),
                        365_000,
                    );
                    let Some(whole) = conditions.disability_flow(cell, &row.id, 1, &expected)
                    else {
                        return Err(fail());
                    };
                    for _ in 0..whole {
                        let fixed = Some(CausePool::Condition(&row.id, 1));
                        if stage == Stage::Adult {
                            lost.add_choice(crate::place_disability::move_adult(
                                rules, next, pop_index, census, sex, fixed,
                            )?);
                        } else {
                            crate::place_disability::mark_child(
                                next, pop_index, census, sex, stage, fixed,
                            )?;
                        }
                    }
                }
            }
        }
    }
    Ok(lost)
}

/// The day's meal and work for a pop.
pub struct DietDay<'a> {
    /// The feeding cohort by cell.
    pub counts: &'a [u64; 10],
    /// Its staffed activities.
    pub jobs: &'a [StaffedActivity],
    /// The share of the meal's kcal from meat and alcohol, in whole millionths.
    pub meat_alcohol_share_millionths: i64,
    /// Salt eaten in thousandths of a gram a person.
    pub salt_milli_g: u64,
}

/// One noon's diet-disease onsets for a pop: each row moves its expected new sick from each cell's healthy people.
/// Returns false without change for an inconsistent condition table.
#[must_use]
pub fn onsets(rules: &Rules, pop: &mut PopState, day: &DietDay<'_>) -> bool {
    let Some(original) = pop.condition_states.clone() else {
        return true;
    };
    let Some(share) = crate::body::share_millionths(rules, &pop.genetics, &pop.cell_weights) else {
        return false;
    };
    let mut next = original.clone();
    for row in &rules.diseases.environmental {
        if !is_diet_exposure(&row.exposure) {
            continue;
        }
        let Ok(index) = original
            .ids()
            .binary_search_by(|id| id.as_str().cmp(&row.id))
        else {
            continue;
        };
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            for sex in [Sex::Man, Sex::Woman] {
                let cell = crate::deaths::DeathPlans::index(sex, stage);
                let Some(healthy) = original
                    .cell(cell)
                    .and_then(|members| members.states().nth(index))
                    .and_then(|states| states.first().copied())
                else {
                    return false;
                };
                if healthy == 0 {
                    continue;
                }
                let stage_index = match stage {
                    Stage::Infant => 0,
                    Stage::Child => 1,
                    Stage::Adult | Stage::Disabled => 2,
                    Stage::Elder => 3,
                };
                let people = day.counts[cell];
                let working = if stage == Stage::Adult {
                    let side = usize::from(sex == Sex::Woman);
                    day.jobs
                        .iter()
                        .filter(|job| {
                            u128::from(job.activity.sum)
                                >= u128::from(rules.body.moderate_met)
                                    * u128::from(job.activity.places)
                        })
                        .map(|job| job.people[side])
                        .sum::<u64>()
                } else {
                    0
                };
                let diet = CellDiet {
                    stage,
                    sex,
                    weight_millionths: share,
                    mostly_idle: working.saturating_mul(2) < people || people == 0,
                    salt_milli_g: day.salt_milli_g,
                    meat_alcohol_share_millionths: day.meat_alcohol_share_millionths,
                    calcium_millionths: pop.consumption.nutrients.millionths(5),
                    protein_pm: pop.consumption.protein_pm,
                };
                let Some(yearly) = yearly_ppm(
                    &rules.body,
                    &row.exposure,
                    row.onset_ppm_year[stage_index],
                    &diet,
                ) else {
                    return false;
                };
                let expected = ExactRatio::from_signed(i128::from(healthy), 365_000_000) * yearly;
                if next.onset(cell, &row.id, 0, 1, &expected).is_none() {
                    return false;
                }
            }
        }
    }
    pop.condition_states = Some(next);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(n: i64, d: i64) -> ExactRatio {
        ExactRatio::from_signed(i128::from(n), i128::from(d))
    }

    struct Fixture {
        weight: i64,
        salt: u64,
        share: i64,
        calcium: i64,
    }

    impl Fixture {
        /// A pop at `weight` per-mille of its normal weight, eating no salt or meat, with a full calcium store.
        fn new(weight: i64) -> Self {
            Self {
                weight: weight * 1000,
                salt: 0,
                share: 0,
                calcium: 1_000_000,
            }
        }

        fn cell(&self, stage: Stage, sex: Sex, idle: bool, protein_pm: u16) -> CellDiet {
            CellDiet {
                stage,
                sex,
                weight_millionths: self.weight,
                mostly_idle: idle,
                salt_milli_g: self.salt,
                meat_alcohol_share_millionths: self.share,
                calcium_millionths: self.calcium,
                protein_pm,
            }
        }
    }

    fn heart(fixture: &Fixture, stage: Stage, base: u32, idle: bool) -> ExactRatio {
        yearly_ppm(
            &BodyRules::default(),
            "heart_disease",
            base,
            &fixture.cell(stage, Sex::Man, idle, 100),
        )
        .unwrap()
    }

    /// The diet rows: curves, rates and the disability flow, kept in one test to stay under the harness table cap.
    #[test]
    fn the_diet_rows_hold() {
        the_weight_curve_and_unrelated_exposures_hold();
        heart_disease_witnesses_for_men_a_year();
        gout_rises_with_the_meat_and_alcohol_share_and_weight();
        stones_need_both_low_calcium_and_low_protein();
        a_tenth_of_the_sick_adults_become_disabled_a_year_and_a_reload_changes_nothing();
        a_child_sick_with_stones_takes_a_mark_and_a_marked_child_spends_the_event();
    }

    /// The weight curve and the unrelated-exposure checks, kept in one test to stay under the harness table cap.
    fn the_weight_curve_and_unrelated_exposures_hold() {
        the_weight_curve_is_linear_from_a_thousand_and_held_outside();
        an_unrelated_exposure_has_no_diet_rate();
    }

    fn the_weight_curve_is_linear_from_a_thousand_and_held_outside() {
        let rules = BodyRules::default();
        let at = |points: &[[i64; 2]], w: i64| weight_factor(points, w * 1000);
        assert_eq!(at(&rules.heart_weight_points, 900), q(1, 1));
        assert_eq!(at(&rules.heart_weight_points, 1000), q(1, 1));
        assert_eq!(at(&rules.heart_weight_points, 1100), q(5, 4));
        assert_eq!(at(&rules.heart_weight_points, 1200), q(3, 2));
        assert_eq!(at(&rules.heart_weight_points, 1300), q(2, 1));
        assert_eq!(at(&rules.heart_weight_points, 1400), q(5, 2));
        assert_eq!(at(&rules.heart_weight_points, 1600), q(5, 2));
        assert_eq!(at(&rules.gout_weight_points, 1200), q(3, 2));
        assert_eq!(at(&rules.gout_weight_points, 1500), q(3, 2));
        assert_eq!(weight_factor(&[], 1_000_000), q(1, 1));
    }

    fn heart_disease_witnesses_for_men_a_year() {
        // A working adult on a heavy job at 950, no salt: 0.5 per mille × 1.5 = 0.75 per mille (750 ppm).
        assert_eq!(
            heart(&Fixture::new(950), Stage::Adult, 500, false),
            q(750, 1)
        );
        // A sedentary adult noble at 1400 eating 20 g of salt: 0.5 × 2.5 × 1.3 × 1.3 × 1.5 per mille.
        let mut noble = Fixture::new(1400);
        noble.salt = 20_000;
        assert_eq!(
            heart(&noble, Stage::Adult, 500, true),
            q(500, 1) * q(5, 2) * q(13, 10) * q(13, 10) * q(3, 2)
        );
        assert_eq!(heart(&noble, Stage::Adult, 500, true), q(1_267_500, 400));
        // An elder noble (elders hold no jobs, so the idle factor): 4 per mille × the same factors, about 25 per mille.
        assert_eq!(heart(&noble, Stage::Elder, 4000, true), q(25_350, 1));
        // An elder peasant at 950, no salt: 4 per mille × 1.3 × 1.5 = 7.8 per mille.
        assert_eq!(
            heart(&Fixture::new(950), Stage::Elder, 4000, true),
            q(7_800, 1)
        );
        // Salt at exactly 15 g is not above it.
        let mut salted = Fixture::new(1000);
        salted.salt = 15_000;
        assert_eq!(heart(&salted, Stage::Adult, 500, false), q(750, 1));
        salted.salt = 15_100;
        assert_eq!(
            heart(&salted, Stage::Adult, 500, false),
            q(750, 1) * q(13, 10)
        );
        // Women have no men's factor.
        let woman = yearly_ppm(
            &BodyRules::default(),
            "heart_disease",
            500,
            &Fixture::new(1000).cell(Stage::Adult, Sex::Woman, false, 100),
        )
        .unwrap();
        assert_eq!(woman, q(500, 1));
    }

    fn gout_rises_with_the_meat_and_alcohol_share_and_weight() {
        let rules = BodyRules::default();
        let gout = |fixture: &Fixture, sex: Sex, base: u32| {
            yearly_ppm(
                &rules,
                "gout",
                base,
                &fixture.cell(Stage::Adult, sex, false, 100),
            )
            .unwrap()
        };
        let mut fixture = Fixture::new(1000);
        // Nothing eaten: the share is zero and the factor one.
        assert_eq!(gout(&fixture, Sex::Man, 500), q(500, 1));
        // Half the meal from meat and ale: 1 + 3 × 1/2 = 2.5.
        fixture.share = 500_000;
        assert_eq!(gout(&fixture, Sex::Man, 500), q(1250, 1));
        // A whole meal of it, at 1200: 4 × 1.5.
        fixture.share = 1_000_000;
        fixture.weight = 1_200_000;
        assert_eq!(gout(&fixture, Sex::Man, 500), q(500 * 6, 1));
        // Women have a fifth.
        assert_eq!(gout(&fixture, Sex::Woman, 500), q(600, 1));
    }

    fn stones_need_both_low_calcium_and_low_protein() {
        let rules = BodyRules::default();
        let stones = |calcium: i64, protein: u16| {
            let mut fixture = Fixture::new(1000);
            fixture.calcium = calcium * 1000;
            yearly_ppm(
                &rules,
                "bladder_stones",
                1000,
                &fixture.cell(Stage::Child, Sex::Man, true, protein),
            )
            .unwrap()
        };
        assert_eq!(stones(1000, 150), q(1000, 1));
        assert_eq!(stones(399, 150), q(1000, 1));
        assert_eq!(stones(1000, 79), q(1000, 1));
        assert_eq!(stones(399, 79), q(3000, 1));
        // The edges: calcium at 400 and protein at 80 are not below.
        assert_eq!(stones(400, 79), q(1000, 1));
        assert_eq!(stones(399, 80), q(1000, 1));
        // A sunny child with vitamin D full but calcium at 200 and protein 70 has the factor.
        assert_eq!(stones(200, 70), q(3000, 1));
    }

    fn an_unrelated_exposure_has_no_diet_rate() {
        assert_eq!(
            yearly_ppm(
                &BodyRules::default(),
                "heavy_work",
                1,
                &Fixture::new(1000).cell(Stage::Adult, Sex::Man, false, 100)
            ),
            None
        );
        assert!(is_diet_exposure("gout") && !is_diet_exposure("hearth_smoke"));
    }

    /// A shipped-rules place with one pop of `adults` men and `children` boys, each cell's heart disease and stones sick
    /// as given, and no child marked unless `marked` say so.
    fn sick_place(
        row: &str,
        adults: u64,
        sick_adults: u64,
        children: u64,
        sick_children: u64,
        marked_children: u64,
    ) -> (Rules, crate::PlaceState, Vec<crate::population::Population>) {
        use crate::population::{Memberships, Population};
        let rules = crate::fixtures::shipped();
        let mut place = crate::fixtures::place(&rules, 1);
        let pop = &mut place.pops[0];
        pop.cells = Population::default();
        pop.cells.men.adults = adults;
        pop.cells.men.children = children;
        pop.cells.men.marked_children = marked_children;
        pop.workers = adults;
        pop.dependents = children;
        let cells = std::array::from_fn(|cell| {
            let (people, sick) = match cell {
                4 => (adults, sick_adults),
                2 => (children, sick_children),
                _ => (0, 0),
            };
            let marked = if cell == 2 { marked_children } else { 0 };
            Memberships::new(
                people,
                vec![
                    vec![people - sick, sick],
                    vec![people - marked, marked, 0, 0],
                ],
            )
            .unwrap()
        });
        // The disease census matches the people, as a real pop's does.
        pop.disease_state.plague[4] = crate::disease::PlagueCell::new(adults, 0, 0, 0);
        pop.disease_state.plague[2] = crate::disease::PlagueCell::new(children, 0, 0, 0);
        let mut tracks = std::array::from_fn(|_| crate::disease::DiseaseCell::default());
        tracks[4] = crate::disease::DiseaseCell::new(adults, 0, 0);
        tracks[2] = crate::disease::DiseaseCell::new(children, 0, 0);
        pop.disease_state.diseases.insert(
            "smallpox".into(),
            crate::disease::DiseaseTrack {
                introduction_ppm: 0,
                cells: tracks,
            },
        );
        // The ids are sorted: the diet row sorts before pku_mark.
        pop.condition_states = Some(
            crate::conditions::ConditionStates::new(vec![row.into(), "pku_mark".into()], cells)
                .unwrap(),
        );
        let named = vec![Population::default()];
        (rules, place, named)
    }

    fn sick_in(place: &crate::PlaceState, cell: usize, row: usize) -> Vec<u64> {
        place.pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(cell)
            .unwrap()
            .states()
            .nth(row)
            .unwrap()
            .to_vec()
    }

    fn a_tenth_of_the_sick_adults_become_disabled_a_year_and_a_reload_changes_nothing() {
        use ck_sim::Canonical;
        let (rules, mut place, named) = sick_place("heart_disease", 1000, 500, 0, 0, 0);
        let mut other = place.clone();
        for day in 0..365 {
            disability_day(&rules, &mut place, &named).unwrap();
            disability_day(&rules, &mut other, &named).unwrap();
            if day == 100 {
                // The table, with its onset, recovery and disability carries, is what a save keeps.
                let mut bytes = Vec::new();
                other.pops[0]
                    .condition_states
                    .as_ref()
                    .unwrap()
                    .encode(&mut bytes)
                    .unwrap();
                other.pops[0].condition_states = Some(
                    crate::conditions::ConditionStates::decode(&mut ck_sim::Reader::new(&bytes))
                        .unwrap(),
                );
            }
        }
        assert_eq!(place, other, "a reload mid-year changes nothing");
        // The sick keep the row as they move: the disabled cell holds exactly those who left, and the adult cell
        // is left with the rest. About a tenth of a year's sick, a little less as the sick leave the pool.
        let disabled = place.pops[0].cells.men.disabled;
        assert!((45..=50).contains(&disabled), "{disabled} disabled");
        assert_eq!(place.pops[0].cells.men.adults, 1000 - disabled);
        assert_eq!(sick_in(&place, 4, 0), vec![500, 500 - disabled]);
        assert_eq!(sick_in(&place, 6, 0), vec![0, disabled]);
        // Nobody who was not sick is disabled by the row, and workers and dependents follow the move.
        assert_eq!(place.pops[0].workers, 1000 - disabled);
        assert_eq!(place.pops[0].dependents, disabled);
    }

    fn a_child_sick_with_stones_takes_a_mark_and_a_marked_child_spends_the_event() {
        // A thousand sick boys, none marked: about 5 per cent a year meet a flow event; each marks one child or is
        // spent on a child already marked (the allocation chooses), and the sick boys stay children.
        let (rules, mut place, named) = sick_place("bladder_stones", 0, 0, 1000, 1000, 0);
        for _ in 0..365 {
            disability_day(&rules, &mut place, &named).unwrap();
        }
        let marked = place.pops[0].cells.men.marked_children;
        assert!((35..=50).contains(&marked), "{marked} marked");
        assert_eq!(place.pops[0].cells.men.children, 1000);
        assert_eq!(sick_in(&place, 2, 0), vec![0, 1000]);
        let states = sick_in(&place, 2, 1);
        assert_eq!(states.iter().sum::<u64>(), 1000);
        assert_eq!(states[1] + states[2], marked);
        // Everyone already marked: the events are spent and nobody is newly marked or lost.
        let (rules, mut place, named) = sick_place("bladder_stones", 0, 0, 1000, 1000, 1000);
        // Every child is in the marked state alone.
        for _ in 0..365 {
            disability_day(&rules, &mut place, &named).unwrap();
        }
        assert_eq!(place.pops[0].cells.men.marked_children, 1000);
        assert_eq!(place.pops[0].cells.men.children, 1000);
    }

    #[test]
    fn disability_day_rolls_back_first_pop_when_second_pop_lacks_census() {
        let (rules, mut place, named) = sick_place("heart_disease", 1000, 500, 0, 0, 0);
        // Add a second pop with no matching entry in `named` so pop 0 mutates first and pop 1 fails.
        let second = place.pops[0].clone();
        place.pops.push(second);
        let before = place.clone();
        assert!(disability_day(&rules, &mut place, &named).is_err());
        assert_eq!(place, before);
    }
}
