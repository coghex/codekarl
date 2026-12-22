//! Introduction, exact factors, expectations and work share.

use super::*;

#[test]
fn introduction_uses_millionths_without_a_carry_and_blends_movers() {
    assert_eq!(introduction_after_infections(0, 1, 10_000), Some(200));
    assert_eq!(introduction_after_infections(0, 2, 2), Some(1_000_000));
    assert_eq!(introduction_after_infections(123, 0, 0), Some(123));
    assert_eq!(blend_introduction(100, 1, 201, 1), Some(151));
    assert_eq!(blend_introduction(100, 0, 201, 2), Some(201));
    assert_eq!(blend_introduction(1_000_001, 1, 0, 1), None);
    let mut states = DiseaseStates::default();
    states.diseases.insert(
        "smallpox".into(),
        DiseaseTrack {
            introduction_ppm: 900_123,
            cells: std::array::from_fn(|_| DiseaseCell::default()),
        },
    );
    states.plague_introduction_ppm = [123_456, 999_999];
    let mut bytes = Vec::new();
    states.encode(&mut bytes).unwrap();
    let restored = DiseaseStates::decode(&mut Reader::new(&bytes)).unwrap();
    assert_eq!(restored, states);
}

#[test]
fn daily_disease_factors_follow_weight_introduction_season_crowding_and_cold() {
    use crate::population::{Sex, Stage};
    let rules = crate::disease_data::Diseases::parse(include_str!(
        "../../../../../assets/game/diseases.toml"
    ))
    .unwrap();
    let pneumonia = rules
        .disease
        .iter()
        .find(|row| row.id == "pneumonia")
        .unwrap();
    let factors = daily_factors(
        &rules,
        pneumonia,
        1,
        Sex::Woman,
        Stage::Adult,
        800_000,
        1_000_000,
        1500,
        &q(1, 2),
    )
    .unwrap();
    assert_eq!(factors.beta, q(1, 15));
    assert_eq!(factors.exposure, q(27, 8));
    assert_eq!(factors.fatal_share, q(81, 200));
    assert_eq!(factors.duration, q(15, 1));
    assert!(!factors.immunity);
    let severe = daily_factors(
        &rules,
        pneumonia,
        1,
        Sex::Man,
        Stage::Elder,
        0,
        0,
        0,
        &q(0, 1),
    )
    .unwrap();
    assert_eq!(severe.exposure, q(9, 10));
    assert_eq!(severe.fatal_share, q(1, 1));
    let fractional = daily_factors(
        &rules,
        pneumonia,
        1,
        Sex::Man,
        Stage::Adult,
        1_000_000,
        500_001,
        1000,
        &q(0, 1),
    )
    .unwrap();
    assert_eq!(fractional.fatal_share, q(28_499_997, 200_000_000));
    let sub_millionth_weight = daily_factors_precise(
        &rules,
        pneumonia,
        1,
        Sex::Man,
        Stage::Adult,
        999_999_999,
        500_001,
        1000,
        &q(0, 1),
    )
    .unwrap();
    assert!(sub_millionth_weight.fatal_share > fractional.fatal_share);
    assert!(
        daily_factors(
            &rules,
            pneumonia,
            0,
            Sex::Woman,
            Stage::Adult,
            800_000,
            1_000_000,
            1500,
            &q(1, 2)
        )
        .is_none()
    );
}

#[test]
fn scaled_cold_factor_matches_the_original_exact_sum() {
    let values = [
        q(0, 1),
        q(1, 1),
        q(1, 24),
        q(999, 1000),
        q(3_000_000, 1),
        q(-1, 3),
        ExactRatio::from_signed(2, 4),
        ExactRatio::from_signed(0, 7),
        ExactRatio::new(BigInt::from(1_u8) << 200, 3.into()),
        ExactRatio::new(1.into(), BigInt::from(1_u8) << 200),
    ];
    for value in &values {
        for factor in [0, 1, 500, 1000, u16::MAX] {
            let reference =
                ExactRatio::ONE + value * ExactRatio::from_signed(i128::from(factor), 1000);
            let actual = one_plus_scaled(value, factor);
            assert_eq!(actual, reference, "value={value} factor={factor}");
            assert_eq!(
                (actual.numer(), actual.denom()),
                (reference.numer(), reference.denom())
            );
        }
    }
}

#[test]
fn fatal_share_matches_the_original_exact_product() {
    let factors = [q(0, 1), q(1, 1), q(1, 2), q(3, 2), q(999, 1000)];
    for fatal in [0, 1, 500, 999, 1000] {
        for hunger in &factors {
            for protection in &factors {
                for sex_factor in &factors {
                    let reference = (ExactRatio::from_signed(i128::from(fatal), 1000)
                        * hunger
                        * protection
                        * sex_factor)
                        .min(ExactRatio::ONE);
                    assert_eq!(
                        exact_fatal_share(fatal, hunger, protection, sex_factor),
                        reference
                    );
                }
            }
        }
    }
}

fn reference_disease_expectations(
    cell: &DiseaseCell,
    factors: &DailyFactors,
    effective_infected: &ExactRatio,
    place_people: u64,
) -> Option<(DailyFlows, ExactRatio)> {
    let zero = ExactRatio::ZERO;
    let one = ExactRatio::ONE;
    if factors.beta < zero
        || factors.susceptibility < zero
        || factors.exposure < zero
        || factors.duration <= zero
        || factors.fatal_share < zero
        || factors.fatal_share > one
        || effective_infected < &zero
        || factors.wane_days.as_ref().is_some_and(|days| days <= &zero)
    {
        return None;
    }
    let infection = if place_people == 0 {
        zero.clone()
    } else {
        ExactRatio::from(cell.susceptible)
            * &factors.susceptibility
            * &factors.beta
            * &factors.exposure
            * effective_infected
            / BigInt::from(place_people)
    };
    let exits = ExactRatio::from(cell.infected) / &factors.duration;
    let deaths = &exits * &factors.fatal_share;
    let recoveries = exits * (&one - &factors.fatal_share);
    let waning = factors
        .wane_days
        .as_ref()
        .map_or(zero, |days| ExactRatio::from(cell.immune) / days);
    Some((
        DailyFlows {
            infections: infection,
            recoveries,
            waning,
            immunity: factors.immunity,
        },
        deaths,
    ))
}

#[test]
fn disease_flows_match_the_original_exact_calculation() {
    let factors = DailyFactors {
        beta: q(1, 15),
        susceptibility: q(1, 1),
        exposure: q(3, 2),
        duration: q(30, 1),
        fatal_share: q(1, 5),
        wane_days: Some(q(90, 1)),
        immunity: true,
    };
    let mut bad_duration = factors.clone();
    bad_duration.duration = q(0, 1);
    let mut bad_fatal = factors.clone();
    bad_fatal.fatal_share = q(2, 1);
    let mut without_waning = factors.clone();
    without_waning.wane_days = None;
    for susceptible in [0, 1, 100, u64::MAX] {
        for infected in [0, 1, 10, u64::MAX] {
            for immune in [0, 1, 10, u64::MAX] {
                let cell = DiseaseCell {
                    susceptible,
                    infected,
                    immune,
                    ..DiseaseCell::default()
                };
                for selected in [&factors, &bad_duration, &bad_fatal, &without_waning] {
                    for pressure in [
                        q(-1, 1),
                        q(0, 1),
                        q(1, 7),
                        q(30, 1),
                        ExactRatio::from_signed(0, 7),
                        ExactRatio::from_signed(2, 4),
                    ] {
                        for people in [0, 1, u64::MAX] {
                            let actual = expectations(&cell, selected, &pressure, people);
                            let reference =
                                reference_disease_expectations(&cell, selected, &pressure, people);
                            assert_eq!(actual, reference);
                            if let (Some((a, ad)), Some((b, bd))) = (actual, reference) {
                                for (left, right) in [
                                    (&a.infections, &b.infections),
                                    (&a.recoveries, &b.recoveries),
                                    (&a.waning, &b.waning),
                                    (&ad, &bd),
                                ] {
                                    assert_eq!(
                                        (left.numer(), left.denom()),
                                        (right.numer(), right.denom())
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn expectations_use_snapshot_pressure_and_split_fatal_exits_exactly() {
    let cell = DiseaseCell {
        susceptible: 100,
        infected: 15,
        immune: 9,
        ..DiseaseCell::default()
    };
    let factors = DailyFactors {
        beta: q(1, 15),
        susceptibility: q(1, 1),
        exposure: q(1, 1),
        duration: q(30, 1),
        fatal_share: q(1, 5),
        wane_days: Some(q(90, 1)),
        immunity: true,
    };
    let (flows, deaths) = expectations(&cell, &factors, &q(30, 1), 300).unwrap();
    assert_eq!(flows.infections, q(2, 3));
    assert_eq!(flows.recoveries, q(2, 5));
    assert_eq!(flows.waning, q(1, 10));
    assert_eq!(deaths, q(1, 10));
    assert_eq!(
        expectations(&cell, &factors, &q(30, 1), 0)
            .unwrap()
            .0
            .infections,
        q(0, 1)
    );
}

#[test]
fn sick_work_uses_rounded_independent_factors_in_table_order() {
    assert_eq!(work_share_ppm(100, &[(50, 500), (20, 500)]), Some(675_000));
    assert_eq!(work_share_ppm(3, &[(1, 500), (1, 500)]), Some(694_444));
    assert_eq!(work_share_ppm(100, &[]), Some(1_000_000));
    assert_eq!(work_share_ppm(0, &[(0, 1000)]), Some(1_000_000));
    assert_eq!(work_share_ppm(100, &[(101, 500)]), None);
    assert_eq!(work_share_ppm(100, &[(50, 1001)]), None);
}
