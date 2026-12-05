//! Load-time opening prevalence for inherited and environmental conditions.

/// One condition's yearly onset and affected-person death shares by age stage.
/// Values and factors are ratios, not per-mille; this is used only while loading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpeningProfile {
    /// Share affected at birth.
    pub birth_share: f64,
    /// Yearly onset, infant, child, adult and elder.
    pub onset: [f64; 4],
    /// Yearly probability of death among affected, in the same order.
    pub death: [f64; 4],
    /// Stage-specific onset factors in the same order.
    pub factors: [f64; 4],
}

/// Integrate the load-time prevalence monthly and return each stage's mean in millionths.
/// Disabled people use the returned adult share. Returns none for invalid rates.
#[must_use]
pub fn stage_means(profile: &OpeningProfile) -> Option<[u32; 4]> {
    if !profile.birth_share.is_finite()
        || !(0.0..=1.0).contains(&profile.birth_share)
        || profile
            .onset
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
        || profile
            .factors
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
        || profile
            .death
            .iter()
            .any(|value| !value.is_finite() || !(0.0..1.0).contains(value))
    {
        return None;
    }
    let mut p = profile.birth_share;
    let mut result = [0_u32; 4];
    for (stage, months) in [72_u32, 108, 540, 180].into_iter().enumerate() {
        let hazard = -(-profile.death[stage]).ln_1p();
        let onset = profile.onset[stage] * profile.factors[stage];
        if !onset.is_finite() {
            return None;
        }
        let mut total = 0.0;
        for _ in 0..months {
            total += p;
            p = (p + (onset * (1.0 - p) - hazard * p) / 12.0).clamp(0.0, 1.0);
        }
        let ppm = (total / f64::from(months) * 1_000_000.0).round();
        // The mean is bounded to [0, 1], so this rounded value fits in u32.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "The checked prevalence is between zero and one million."
        )]
        {
            result[stage] = ppm as u32;
        }
    }
    Some(result)
}

/// Anonymous home workers in jobs whose pooled death rate is at least one per mille a year.
/// Held hands are excluded, except flagged reservations already removed from employment.
#[must_use]
pub fn heavy_work_at_home(
    rules: &crate::Rules,
    place: &crate::PlaceState,
    pop: usize,
) -> Option<crate::SexCounts> {
    use crate::population::Sex;
    use std::collections::BTreeMap;
    let mut held = BTreeMap::<(u32, String, u8), u64>::new();
    let rows = place
        .trade
        .jobs
        .iter()
        .filter_map(|job| job.hands.as_ref())
        .filter(|hands| hands.pop as usize == pop)
        .flat_map(|hands| &hands.rows)
        .chain(
            place
                .trade
                .expeditions
                .iter()
                .flat_map(|trip| &trip.groups)
                .filter(|group| group.pop as usize == pop)
                .flat_map(|group| &group.rows),
        );
    for row in rows {
        if let (Some(building), Some(job)) = (row.building, &row.job) {
            let value = held
                .entry((building, job.clone(), u8::from(row.sex == Sex::Woman)))
                .or_default();
            *value = value.checked_add(row.count.checked_sub(row.flagged)?)?;
        }
    }
    let mut total = crate::SexCounts::default();
    for (building_index, building) in place.buildings.iter().enumerate() {
        let definition = rules
            .buildings
            .iter()
            .find(|definition| definition.id == building.kind)?;
        let levels = crate::working_method_levels(building).ok()?;
        let employment = building.employment.get(pop)?;
        for (job, counts) in &employment.sex_jobs {
            for sex in [Sex::Man, Sex::Woman] {
                let (rate, _) = rules.causes.work_rate(definition, &levels, job, sex)?;
                if rate < num_rational::BigRational::from_integer(1000.into()) {
                    continue;
                }
                let people = if sex == Sex::Man {
                    counts.men
                } else {
                    counts.women
                };
                let away = held
                    .get(&(
                        u32::try_from(building_index).ok()?,
                        job.clone(),
                        u8::from(sex == Sex::Woman),
                    ))
                    .copied()
                    .unwrap_or(0);
                let home = people.checked_sub(away)?;
                let target = if sex == Sex::Man {
                    &mut total.men
                } else {
                    &mut total.women
                };
                *target = target.checked_add(home)?;
            }
        }
    }
    Some(total)
}

/// Apply the day's clinical haemochromatosis onset to two-copy anonymous adults at home.
///
/// # Errors
/// Returns a data error for an invalid saved condition or arithmetic.
pub fn apply_genetic_onsets(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
) -> Result<(), crate::DataError> {
    use crate::population::{Sex, Stage};
    use num_bigint::BigInt;
    use num_rational::BigRational;
    let fail = || {
        crate::missing_data(
            "genetic.onset".into(),
            "inconsistent condition or arithmetic",
        )
    };
    let mut updated = Vec::with_capacity(place.pops.len());
    for pop in &place.pops {
        let Some(original) = &pop.condition_states else {
            updated.push(None);
            continue;
        };
        let Ok(index) = original
            .ids()
            .binary_search_by(|id| id.as_str().cmp("haemochromatosis"))
        else {
            updated.push(None);
            continue;
        };
        let mut next = original.clone();
        for stage in [Stage::Adult, Stage::Disabled, Stage::Elder] {
            for sex in [Sex::Man, Sex::Woman] {
                let cell = crate::deaths::DeathPlans::index(sex, stage);
                let copies = *original
                    .cell(cell)
                    .and_then(|members| members.states().nth(index))
                    .and_then(|states| states.get(1))
                    .ok_or_else(fail)?;
                let rate =
                    rules.diseases.haemochromatosis_onset_ppm_year[usize::from(sex == Sex::Woman)];
                let expected =
                    BigRational::new(BigInt::from(copies) * rate, BigInt::from(365_000_000_u64));
                next.onset(cell, "haemochromatosis", 1, 2, &expected)
                    .ok_or_else(fail)?;
            }
        }
        updated.push(Some(next));
    }
    for (pop, next) in place.pops.iter_mut().zip(updated) {
        if let Some(next) = next {
            pop.condition_states = Some(next);
        }
    }
    Ok(())
}

/// Apply one day's environmental onsets to anonymous people at home.
/// The place is unchanged if any roster, condition or arithmetic is inconsistent.
///
/// # Errors
/// Returns a data error for an invalid saved condition or employment roster.
pub fn apply_environmental_onsets(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
) -> Result<(), crate::DataError> {
    use crate::population::{Sex, Stage};
    let fail = || {
        crate::missing_data(
            "environmental.onset".into(),
            "inconsistent home condition or work roster",
        )
    };
    let mut updated = Vec::with_capacity(place.pops.len());
    for (pop_index, pop) in place.pops.iter().enumerate() {
        let Some(original) = &pop.condition_states else {
            updated.push(None);
            continue;
        };
        let has_joints = original
            .ids()
            .binary_search_by(|id| id.as_str().cmp("worn_joints"))
            .is_ok();
        let heavy = if has_joints {
            heavy_work_at_home(rules, place, pop_index).ok_or_else(fail)?
        } else {
            crate::SexCounts::default()
        };
        let mut next = original.clone();
        for stage in [
            Stage::Infant,
            Stage::Child,
            Stage::Adult,
            Stage::Disabled,
            Stage::Elder,
        ] {
            for sex in [Sex::Man, Sex::Woman] {
                let cell = crate::deaths::DeathPlans::index(sex, stage);
                let adult_cell = crate::deaths::DeathPlans::index(sex, Stage::Adult);
                let adults = original.cell(adult_cell).ok_or_else(fail)?.people();
                let workers = if sex == Sex::Man {
                    heavy.men
                } else {
                    heavy.women
                };
                for row in &rules.diseases.environmental {
                    let Ok(index) = original
                        .ids()
                        .binary_search_by(|id| id.as_str().cmp(&row.id))
                    else {
                        continue;
                    };
                    let healthy = *original
                        .cell(cell)
                        .and_then(|members| members.states().nth(index))
                        .and_then(|states| states.first())
                        .ok_or_else(fail)?;
                    let expected =
                        environmental_onset(row, stage, sex, healthy, true, workers, adults)
                            .ok_or_else(fail)?;
                    next.onset(cell, &row.id, 0, 1, &expected)
                        .ok_or_else(fail)?;
                }
            }
        }
        updated.push(Some(next));
    }
    for (pop, next) in place.pops.iter_mut().zip(updated) {
        if let Some(next) = next {
            pop.condition_states = Some(next);
        }
    }
    Ok(())
}

/// Apply scurvy onset and recovery after the day's nutrient status update.
/// Returns an error without changing the place on inconsistent memberships.
/// # Errors
/// Returns an error if the food-driven condition memberships cannot be applied.
pub fn apply_food_onsets(
    rules: &crate::Rules,
    place: &mut crate::PlaceState,
) -> Result<(), crate::DataError> {
    use num_bigint::BigInt;
    use num_rational::BigRational;
    let fail = || {
        crate::missing_data(
            "scurvy.onset".into(),
            "inconsistent scurvy membership or nutrient status",
        )
    };
    let mut updated = Vec::with_capacity(place.pops.len());
    for pop in &place.pops {
        let Some(original) = &pop.condition_states else {
            updated.push(None);
            continue;
        };
        let Ok(index) = original
            .ids()
            .binary_search_by(|id| id.as_str().cmp("scurvy"))
        else {
            updated.push(None);
            continue;
        };
        let mut next = original.clone();
        for cell in 0..10 {
            let row = original
                .cell(cell)
                .and_then(|members| members.states().nth(index))
                .ok_or_else(fail)?;
            if row.len() != 2 {
                return Err(fail());
            }
            let status = &pop.consumption.nutrients[cell].values[0];
            let rate =
                crate::food_energy::scurvy_onset(&rules.food_energy, status).ok_or_else(fail)?;
            let onset = crate::food_energy::saved_millionths(
                &(rate * BigInt::from(row[0]) / BigInt::from(30)),
            )
            .ok_or_else(fail)?;
            next.onset(cell, "scurvy", 0, 1, &onset).ok_or_else(fail)?;
            if status
                > &BigRational::from_integer(rules.food_energy.scurvy_recovery_threshold_pm.into())
            {
                let recover = BigRational::new(
                    (u128::from(row[1]) * u128::from(rules.food_energy.scurvy_recovery_pm_month))
                        .into(),
                    30_000.into(),
                );
                next.recover(cell, "scurvy", 1, 0, &recover)
                    .ok_or_else(fail)?;
            }
        }
        if let Ok(rickets) = original
            .ids()
            .binary_search_by(|id| id.as_str().cmp("rickets"))
        {
            for cell in 0..4 {
                let status = &pop.consumption.nutrients[cell].values[4];
                if status
                    >= &BigRational::from_integer(rules.food_energy.rickets_threshold_pm.into())
                {
                    continue;
                }
                let row = original
                    .cell(cell)
                    .and_then(|members| members.states().nth(rickets))
                    .ok_or_else(fail)?;
                if row.len() != 2 {
                    return Err(fail());
                }
                let expected = BigRational::new(
                    (u128::from(row[0]) * u128::from(rules.food_energy.rickets_onset_pm_month))
                        .into(),
                    30_000.into(),
                );
                if cell % 2 == 1 {
                    next.onset_with_mark(cell, "rickets", "pelvis_mark", &expected)
                        .ok_or_else(fail)?;
                } else {
                    next.onset(cell, "rickets", 0, 1, &expected)
                        .ok_or_else(fail)?;
                }
            }
        }
        updated.push(Some(next));
    }
    for (pop, state) in place.pops.iter_mut().zip(updated) {
        if let Some(state) = state {
            pop.condition_states = Some(state);
        }
    }
    Ok(())
}

/// Exact daily environmental onset for one home cell.
/// `heavy_workers` and `home_adults` count the cell's sex; only able adults use them.
#[must_use]
pub fn environmental_onset(
    row: &crate::disease_data::Environmental,
    stage: crate::population::Stage,
    sex: crate::population::Sex,
    healthy: u64,
    open_hearth: bool,
    heavy_workers: u64,
    home_adults: u64,
) -> Option<num_rational::BigRational> {
    use crate::population::{Sex, Stage};
    use num_bigint::BigInt;
    use num_rational::BigRational;
    let stage_index = match stage {
        Stage::Infant => 0,
        Stage::Child => 1,
        Stage::Adult | Stage::Disabled => 2,
        Stage::Elder => 3,
    };
    let mut amount = BigRational::new(
        BigInt::from(healthy) * row.onset_ppm_year[stage_index],
        BigInt::from(365_000_000_u64),
    );
    let indoor = sex == Sex::Woman || stage != Stage::Adult;
    match row.exposure.as_str() {
        "hearth_cancer" => {
            if !open_hearth {
                return Some(BigRational::from_integer(0.into()));
            }
            if indoor {
                amount *= BigRational::new(6.into(), 5.into());
            }
        }
        "hearth_smoke" => {
            if !open_hearth {
                return Some(BigRational::from_integer(0.into()));
            }
            if indoor {
                amount *= BigInt::from(2);
            }
        }
        "heavy_work" => {
            if stage == Stage::Adult {
                if heavy_workers > home_adults {
                    return None;
                }
                if home_adults > 0 {
                    amount *= BigRational::new(
                        BigInt::from(home_adults) + heavy_workers,
                        home_adults.into(),
                    );
                }
            }
            if stage == Stage::Elder && sex == Sex::Woman {
                amount *= BigRational::new(3.into(), 2.into());
            }
        }
        _ => return None,
    }
    Some(amount)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rickets_marks_the_same_girl_at_threshold_crossing() {
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        let mut cells = std::array::from_fn(|_| {
            crate::population::Memberships::new(0, vec![vec![0, 0]; 3]).unwrap()
        });
        cells[1] = crate::population::Memberships::new(600, vec![vec![600, 0]; 3]).unwrap();
        place.pops[0].condition_states = Some(
            crate::conditions::ConditionStates::new(
                vec!["pelvis_mark".into(), "rickets".into(), "scurvy".into()],
                cells,
            )
            .unwrap(),
        );
        place.pops[0].consumption.nutrients[1].values[4] =
            num_rational::BigRational::from_integer(399.into());
        apply_food_onsets(&rules, &mut place).unwrap();
        let rows = place.pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(1)
            .unwrap()
            .states()
            .collect::<Vec<_>>();
        assert_eq!(rows[0], [599, 1]);
        assert_eq!(rows[1], [599, 1]);
    }

    #[test]
    fn scurvy_uses_todays_status_and_recovers_after_reload() {
        use ck_sim::Canonical;
        let rules = crate::fixtures::rules();
        let mut place = crate::fixtures::place(&rules, 1);
        let mut cells = std::array::from_fn(|_| {
            crate::population::Memberships::new(0, vec![vec![0, 0]]).unwrap()
        });
        cells[0] = crate::population::Memberships::new(30, vec![vec![30, 0]]).unwrap();
        place.pops[0].condition_states =
            Some(crate::conditions::ConditionStates::new(vec!["scurvy".into()], cells).unwrap());
        place.pops[0].consumption.nutrients[0].values[0] =
            num_rational::BigRational::from_integer(0.into());
        apply_food_onsets(&rules, &mut place).unwrap();
        assert_eq!(
            place.pops[0]
                .condition_states
                .as_ref()
                .unwrap()
                .cell(0)
                .unwrap()
                .states()
                .next()
                .unwrap(),
            [29, 1]
        );
        let mut bytes = Vec::new();
        place.pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .encode(&mut bytes)
            .unwrap();
        place.pops[0].condition_states = Some(
            crate::conditions::ConditionStates::decode(&mut ck_sim::Reader::new(&bytes)).unwrap(),
        );
        place.pops[0].consumption.nutrients[0].values[0] =
            num_rational::BigRational::from_integer(1000.into());
        for _ in 0..120 {
            apply_food_onsets(&rules, &mut place).unwrap();
        }
        assert_eq!(
            place.pops[0]
                .condition_states
                .as_ref()
                .unwrap()
                .cell(0)
                .unwrap()
                .states()
                .next()
                .unwrap(),
            [30, 0]
        );
    }

    #[test]
    fn r8_scurvy_recovery_uses_strict_millionth_threshold() {
        let rules = crate::fixtures::rules();
        for (status, expected) in [(500_000, [0, 240]), (500_001, [2, 238])] {
            let mut place = crate::fixtures::place(&rules, 1);
            let mut cells = std::array::from_fn(|_| {
                crate::population::Memberships::new(0, vec![vec![0, 0]]).unwrap()
            });
            cells[0] = crate::population::Memberships::new(240, vec![vec![0, 240]]).unwrap();
            place.pops[0].condition_states = Some(
                crate::conditions::ConditionStates::new(vec!["scurvy".into()], cells).unwrap(),
            );
            place.pops[0].consumption.nutrients[0].values[0] =
                num_rational::BigRational::new(status.into(), 1000.into());
            apply_food_onsets(&rules, &mut place).unwrap();
            assert_eq!(
                place.pops[0]
                    .condition_states
                    .as_ref()
                    .unwrap()
                    .cell(0)
                    .unwrap()
                    .states()
                    .next()
                    .unwrap(),
                expected
            );
        }
    }

    #[test]
    fn environmental_onset_uses_exact_sex_age_hearth_and_work_factors() {
        use crate::population::{Sex, Stage};
        use num_rational::BigRational;
        let data = crate::disease_data::Diseases::parse(include_str!(
            "../../../assets/game/diseases.toml"
        ))
        .unwrap();
        let row = |id| data.environmental.iter().find(|row| row.id == id).unwrap();
        let q = |n: i64, d: i64| BigRational::new(n.into(), d.into());
        assert_eq!(
            environmental_onset(row("cancer"), Stage::Child, Sex::Man, 365_000, true, 0, 0),
            Some(q(9, 50))
        );
        assert_eq!(
            environmental_onset(
                row("smoke_lung"),
                Stage::Adult,
                Sex::Woman,
                365_000,
                false,
                0,
                0
            ),
            Some(q(0, 1))
        );
        assert_eq!(
            environmental_onset(
                row("smoke_lung"),
                Stage::Disabled,
                Sex::Man,
                365_000,
                true,
                0,
                0
            ),
            Some(q(1, 1))
        );
        assert_eq!(
            environmental_onset(
                row("worn_joints"),
                Stage::Adult,
                Sex::Man,
                365_000,
                true,
                25,
                100
            ),
            Some(q(5, 2))
        );
        assert_eq!(
            environmental_onset(
                row("worn_joints"),
                Stage::Elder,
                Sex::Woman,
                365_000,
                true,
                0,
                0
            ),
            Some(q(15, 1))
        );
        assert_eq!(
            environmental_onset(row("worn_joints"), Stage::Adult, Sex::Woman, 1, true, 2, 1),
            None
        );
    }

    #[test]
    fn specified_opening_prevalences_follow_monthly_age_integration() {
        let cf = OpeningProfile {
            birth_share: 0.0004,
            onset: [0.0; 4],
            death: [0.6, 0.3, 0.0, 0.0],
            factors: [1.0; 4],
        };
        assert_eq!(stage_means(&cf).unwrap(), [73, 0, 0, 0]);
        let cancer = OpeningProfile {
            birth_share: 0.0,
            onset: [0.00015, 0.00015, 0.001, 0.008],
            death: [0.5; 4],
            factors: [1.2, 1.2, 1.0, 1.2],
        };
        let values = stage_means(&cancer).unwrap();
        assert!((1390..=1410).contains(&values[2]));
        assert!((12_400..=12_700).contains(&values[3]));
        let smoke = OpeningProfile {
            birth_share: 0.0,
            onset: [0.0, 0.0, 0.0005, 0.003],
            death: [0.1; 4],
            factors: [2.0; 4],
        };
        let values = stage_means(&smoke).unwrap();
        assert!((7400..=7500).contains(&values[2]));
        assert!((32_000..=32_400).contains(&values[3]));
        let joints = OpeningProfile {
            birth_share: 0.0,
            onset: [0.0, 0.0, 0.002, 0.010],
            death: [0.0; 4],
            factors: [1.0; 4],
        };
        let men = stage_means(&joints).unwrap();
        let women = stage_means(&OpeningProfile {
            factors: [1.0, 1.0, 1.0, 1.5],
            ..joints
        })
        .unwrap();
        assert!((150_000..=152_000).contains(&men[3]));
        assert!((180_000..=183_000).contains(&women[3]));
        // Clinical onset is conditional on already having two copies.
        let onset = OpeningProfile {
            birth_share: 0.0,
            onset: [0.0, 0.0, 0.006, 0.006],
            death: [0.0, 0.0, 0.1, 0.1],
            factors: [1.0; 4],
        };
        let clinical = stage_means(&onset).unwrap();
        assert!((43_000..=43_400).contains(&clinical[2]));
        assert!((53_500..=54_500).contains(&clinical[3]));
    }

    #[test]
    fn invalid_or_nonfinite_inputs_are_refused() {
        let valid = OpeningProfile {
            birth_share: 0.0,
            onset: [0.0; 4],
            death: [0.0; 4],
            factors: [1.0; 4],
        };
        assert!(
            stage_means(&OpeningProfile {
                death: [1.0; 4],
                ..valid
            })
            .is_none()
        );
        assert!(
            stage_means(&OpeningProfile {
                birth_share: f64::NAN,
                ..valid
            })
            .is_none()
        );
        assert!(
            stage_means(&OpeningProfile {
                onset: [-1.0; 4],
                ..valid
            })
            .is_none()
        );
    }
}
